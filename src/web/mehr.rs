//! Eltern-App: Sprachausgabe (Stimmen), eigene Cover, Bild vom Display, angemeldete Geräte, Protokolle, Zurücksetzen.

use std::collections::HashMap;
use std::path::Path as FsPath;

use base64::Engine;

use super::*;

// ---------- Sprachausgabe ----------

/// Texte ab Werk; die Einstellungen selbst stehen in `/api/settings`
pub async fn get_speech(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let texts = crate::config::SpeechConfig::default();
    Json(json!({
        "displayTexts": crate::config::DisplayTexts::standard(),
        "standard": { "rest": crate::config::SpeechConfig::REST, "bedtime": crate::config::SpeechConfig::BEDTIME, "sleep": crate::config::SpeechConfig::SLEEP, "hint": crate::config::SpeechConfig::HINT, "templates": texts.templates },
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct SpeechBody {
    text: String,
}

/// Probe auf der Box
pub async fn try_speech(State(web): Ctx, headers: HeaderMap, Json(b): Json<SpeechBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let text = crate::ha::clean_text(&b.text, 300, false);
    if text.is_empty() {
        return bad("Bitte einen Text eingeben.");
    }
    if crate::sprache::speaking() {
        return fail(StatusCode::CONFLICT, "Die Box spricht gerade. Gleich noch einmal versuchen.");
    }
    let simulated = web.config.simulate;
    if let Err(e) = crate::sprache::prepare(&web.http, &text, simulated).await {
        return fail(StatusCode::BAD_GATEWAY, e);
    }
    let http = web.http.clone();
    tokio::spawn(async move { crate::sprache::say(&http, &text, false, simulated, crate::sprache::Gilt::immer("Hörprobe")).await });
    ok()
}

// ---------- Eigene Cover ----------

/// Ein Bild vom Handy: verkleinern, ablegen; die Antwort ist die Angabe für das Feld „Cover“
pub async fn put_cover(State(web): Ctx, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    keep_cover(&web, body.to_vec()).await
}

/// Verkleinern und zu den eigenen Bildern legen
async fn keep_cover(web: &Web, body: Vec<u8>) -> Response {
    let dir = web.config.own_cover_dir();
    let saved = tokio::task::spawn_blocking(move || bild_ablegen(&dir, &body)).await;
    match saved {
        Ok(Some(Ok(name))) => Json(json!({ "cover": format!("{}{name}", crate::covers::OWN) })).into_response(),
        Ok(Some(Err(e))) => internal(e),
        Ok(None) => bad("Das Bild lässt sich nicht lesen (JPG, PNG oder WebP, höchstens 8000 Pixel breit)."),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize)]
pub struct CoverSearch {
    q: String,
}

/// Cover im Internet suchen (iTunes, Deezer, Spotify)
pub async fn search_cover(State(web): Ctx, headers: HeaderMap, Json(b): Json<CoverSearch>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let keys = crate::spotify_search::load(&web.config.spotify.search_file);
    match crate::cover_suche::search(&web.http, keys, &b.q).await {
        Ok(found) => Json(json!({ "found": found })).into_response(),
        Err(e) => bad(&e),
    }
}

#[derive(Deserialize)]
pub struct CoverTake {
    image: String,
}

/// Ein gefundenes Cover übernehmen: wie ein eigenes Bild auf der Box ablegen
pub async fn take_cover(State(web): Ctx, headers: HeaderMap, Json(b): Json<CoverTake>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    match crate::cover_suche::fetch(&b.image).await {
        Ok(bytes) => keep_cover(&web, bytes).await,
        Err(e) => bad(&e),
    }
}

pub async fn get_cover(State(web): Ctx, headers: HeaderMap, Path(name): Path<String>) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let source = format!("{}{name}", crate::covers::OWN);
    let Some(name) = crate::covers::own_name(&source) else { return fail(StatusCode::NOT_FOUND, "Kein Bild") };
    let kind = if name.ends_with("png") { "image/png" } else { "image/jpeg" };
    match tokio::fs::read(web.config.own_cover_dir().join(name)).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, kind)], bytes).into_response(),
        Err(_) => fail(StatusCode::NOT_FOUND, "Kein Bild"),
    }
}

/// Ein eigenes Bild verkleinern und ablegen: sein Dateiname (None: kein lesbares Bild)
pub fn bild_ablegen(dir: &FsPath, bytes: &[u8]) -> Option<std::io::Result<String>> {
    let (bytes, ext) = crate::covers::shrink(bytes)?;
    let name = format!("{}.{ext}", &auth::hex(&<sha2::Sha256 as sha2::Digest>::digest(&bytes))[..16]);
    Some(std::fs::create_dir_all(dir).and_then(|_| std::fs::write(dir.join(&name), &bytes)).map(|_| name))
}

pub fn own_files(dir: &FsPath) -> Vec<(String, std::path::PathBuf)> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    files
        .filter_map(|f| f.file_name().into_string().ok().map(|n| (n, f.path())))
        .filter(|(n, _)| crate::covers::own_name(&format!("{}{n}", crate::covers::OWN)).is_some())
        .collect()
}

/// Bilder, die kein Eintrag mehr nutzt, nach einem Tag löschen (so lange kann ein Formular offen sein)
pub fn sweep_covers(dir: &FsPath, list: &MediaList) {
    for (name, path) in own_files(dir) {
        let source = format!("{}{name}", crate::covers::OWN);
        let used = list.items.iter().any(|i| i.cover == source || i.options.artist_cover == source);
        let old = path.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > Duration::from_secs(86400));
        if !used && old {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub fn backup_covers(dir: &FsPath) -> HashMap<String, String> {
    let encode = |b: Vec<u8>| base64::engine::general_purpose::STANDARD.encode(b);
    own_files(dir).into_iter().filter_map(|(n, p)| Some((n, encode(std::fs::read(p).ok()?)))).collect()
}

/// Bilder aus einem Backup: jedes wird neu gelesen und geschrieben, nie ungeprüft abgelegt
pub fn restore_covers(dir: &FsPath, covers: &HashMap<String, String>) -> Result<(), &'static str> {
    for (name, text) in covers {
        let source = format!("{}{name}", crate::covers::OWN);
        let name = crate::covers::own_name(&source).ok_or("Ein Cover im Backup hat einen falschen Namen.")?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(text).map_err(|_| "Ein Cover im Backup ist beschädigt.")?;
        let (bytes, _) = crate::covers::shrink(&bytes).ok_or("Ein Cover im Backup ist beschädigt.")?;
        crate::state::write_atomic(&dir.join(name), &bytes).map_err(|_| "Die Cover ließen sich nicht speichern.")?;
    }
    Ok(())
}

// ---------- Anmeldung ----------

pub async fn get_sessions(State(web): Ctx, headers: HeaderMap) -> Response {
    match guard(&web, &headers, false) {
        Ok(token) => Json(json!({ "devices": web.auth.devices(&token), "loginRequired": !web.auth.is_open(), "hasPassword": web.auth.has_password() })).into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
pub struct SessionBody {
    id: String,
}

pub async fn end_session(State(web): Ctx, headers: HeaderMap, Json(b): Json<SessionBody>) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    match web.auth.logout_device(&b.id) {
        Ok(true) => ok(),
        Ok(false) => fail(StatusCode::NOT_FOUND, "Dieses Gerät ist nicht mehr angemeldet."),
        Err(e) => nicht_gespeichert(e, "Abgemeldet, aber nicht gespeichert. Nach einem Neustart könnte das Gerät wieder angemeldet sein. Vielleicht ist die Speicherkarte voll oder defekt."),
    }
}

#[derive(Deserialize)]
pub struct LoginRequiredBody {
    required: bool,
    #[serde(default)]
    confirmed: bool,
}

/// „Anmeldung verlangen“; ausschalten nur mit der Bestätigung „Verstanden“ und nur von einem angemeldeten Gerät
pub async fn set_login_required(State(web): Ctx, headers: HeaderMap, Json(b): Json<LoginRequiredBody>) -> Response {
    // (einschalten darf auch ein Gast: Danach kommt nur noch hinein, wer sich anmeldet)
    let darf = if b.required { guard(&web, &headers, true) } else { guard_eltern(&web, &headers) };
    let token = match darf {
        Ok(t) => t,
        Err(r) => return r,
    };
    if !b.required && !b.confirmed {
        return bad("Bitte erst „Verstanden“ einschalten.");
    }
    if !b.required && !web.auth.devices(&token).iter().any(|d| d.current) {
        return fail(StatusCode::FORBIDDEN, "Dafür bitte erst anmelden.");
    }
    if let Err(e) = web.auth.set_open(!b.required) {
        return nicht_gespeichert(
            e,
            if b.required {
                "Eingeschaltet, aber nicht gespeichert. Nach einem Neustart könnte die Anmeldung wieder ausgeschaltet sein. Vielleicht ist die Speicherkarte voll oder defekt."
            } else {
                "Nicht gespeichert. Die Anmeldung bleibt eingeschaltet. Vielleicht ist die Speicherkarte voll oder defekt."
            },
        );
    }
    log::warn!("Eltern-App: Anmeldung {}", if b.required { "nötig" } else { "ausgeschaltet" });
    ok()
}

// ---------- Protokolle ----------

/// Dienste, deren Protokoll die Eltern-App zeigt: Kennung → Argumente für journalctl
const LOGS: &[(&str, &[&str])] = &[
    ("box", &["-u", "zepobox"]),
    ("update", &["-u", "zepobox-update"]),
    ("wlan", &["-u", "NetworkManager", "-u", "wpa_supplicant"]),
    ("bluetooth", &["-u", "bluetooth"]),
    // (PipeWire läuft als Dienst des Benutzers zepobox)
    ("ton", &["_SYSTEMD_USER_UNIT=pipewire.service", "+", "_SYSTEMD_USER_UNIT=wireplumber.service", "+", "_SYSTEMD_USER_UNIT=pipewire-pulse.service"]),
    ("system", &["-k"]),
];

#[derive(Deserialize)]
pub struct LogQuery {
    #[serde(default)]
    dienst: String,
    #[serde(default)]
    suche: String,
}

pub async fn get_logs(State(web): Ctx, headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<LogQuery>) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let args = LOGS.iter().find(|(k, _)| *k == q.dienst).unwrap_or(&LOGS[0]).1;
    let needle = q.suche.trim().to_lowercase();
    // (gesucht wird in mehr Zeilen, gezeigt werden höchstens 300)
    // (bei Bluetooth sind fast alle Zeilen Rauschen, das erst danach wegfällt: 20 000 reichen rund 20 Stunden zurück)
    let lines = match (q.dienst.as_str(), needle.is_empty()) {
        ("bluetooth", _) => "20000",
        (_, true) => "300",
        _ => "5000",
    };
    let out = tokio::process::Command::new("journalctl").args(args).args(["-n", lines, "--no-pager", "--no-hostname", "-o", "short-iso"]).output().await;
    let text = match out {
        // (erst schwärzen, dann suchen: sonst verriete die Suche, ob es eine Adresse gibt)
        Ok(o) => {
            let roh = String::from_utf8_lossy(&o.stdout);
            // (zuerst weglassen: Alles Weitere arbeitet dann mit wenig Text)
            let roh = if q.dienst == "bluetooth" { ohne_rauschen(&roh).into() } else { roh };
            let roh = schwaerzen(&roh);
            let roh = eine_uhrzeit(&ohne_rechnername(&roh, &crate::net::hostname()));
            let roh = match args {
                ["-u", "zepobox"] => letzte_starts(&roh),
                _ if q.dienst == "ton" => ton_klartext(&roh),
                _ => roh,
            };
            filter_lines(&roh, &needle, 300)
        }
        Err(_) => "Kein Protokoll (journalctl fehlt).".into(),
    };
    // (der Zustand steht unten: Dort öffnet die Seite das Protokoll)
    let text = if q.dienst == "ton" && needle.is_empty() { format!("{text}\n\n{}", ohne_rechnername(&schwaerzen(&ton_zustand().await), &crate::net::hostname())) } else { text };
    let debug = if log::max_level() >= log::LevelFilter::Debug { "1" } else { "0" };
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::HeaderName::from_static("x-ausfuehrlich"), debug)], text).into_response()
}

/// Protokoll des Tons: was dort „Fehler“ heißt, aber keiner ist.
/// Geht ein Kopfhörer aus oder außer Reichweite, schreiben PipeWire und WirePlumber vier Fehlerzeilen (16 und 24 sind
/// SPA_IO_HUP: die Gegenseite hat aufgelegt); daraus wird eine verständliche. UPower (Akkustand eines Laptops, den
/// PipeWire dem Kopfhörer weitergäbe) gibt es auf der Box nicht, und abschalten lässt sich die Frage danach nicht.
fn ton_klartext(text: &str) -> String {
    let aufgelegt = |z: &str| z.contains("spa.bluez5.sink.media: ") && (z.ends_with(": error 16") || z.ends_with(": error 24"));
    let folge = |z: &str| z.contains("pw.node: (bluez_output.") && z.contains("running -> error");
    let mut out = String::new();
    for z in text.lines() {
        if aufgelegt(z) || folge(z) || z.contains("Failed to get percentage from UPower") {
            continue;
        }
        match z.split_once("spa.bluez5: Failure in Bluetooth audio transport") {
            Some((davor, _)) => out.push_str(&format!("{davor}Bluetooth: Die Verbindung zum Kopfhörer ist abgerissen (ausgeschaltet oder zu weit weg?)")),
            None => out.push_str(z),
        }
        out.push('\n');
    }
    out
}

/// Wohin der Ton gerade geht und ob das Tongerät läuft (hängt der Ausgang, melden PipeWire und Kernel oft nichts)
async fn ton_zustand() -> String {
    let wpctl = async |args: &[&str]| {
        let mut befehl = tokio::process::Command::new("wpctl");
        let lauf = befehl.args(args).stderr(std::process::Stdio::null()).kill_on_drop(true).output();
        let out = tokio::time::timeout(std::time::Duration::from_secs(3), lauf).await.ok()?.ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let ausgang = wpctl(&["inspect", "@DEFAULT_AUDIO_SINK@"]).await.and_then(|t| ausgang_name(&t));
    let lautstaerke = wpctl(&["get-volume", "@DEFAULT_AUDIO_SINK@"]).await;
    let mut out = format!(
        "== Zustand um {}\nAusgang: {}\nLautstärke: {}\n",
        chrono::Local::now().format("%H:%M:%S"),
        ausgang.as_deref().unwrap_or("unbekannt"),
        lautstaerke.as_deref().map_or("unbekannt", str::trim),
    );
    let geraete = tongeraete(FsPath::new("/proc/asound"));
    out.push_str(if geraete.is_empty() { "Tongerät: keines gefunden" } else { &geraete });
    out
}

/// Technischer Name des Ausgangs aus `wpctl inspect` (nicht der Anzeigename: Kopfhörer heißen oft wie ihr Besitzer)
fn ausgang_name(text: &str) -> Option<String> {
    let zeile = text.lines().find(|l| l.contains("node.name = "))?;
    zeile.split('"').nth(1).map(str::to_string)
}

/// Je Wiedergabe-Kanal: Zustand, Abtastrate und wie weit das Gerät gespielt hat (steht `hw_ptr` still, hängt es)
fn tongeraete(asound: &FsPath) -> String {
    let ordner = |p: &FsPath, passt: &dyn Fn(&str) -> bool| {
        let mut v: Vec<_> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(passt)).collect();
        v.sort();
        v
    };
    let mut out = Vec::new();
    for karte in ordner(asound, &|n| n.strip_prefix("card").is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))) {
        let id = std::fs::read_to_string(karte.join("id")).unwrap_or_default();
        for sub in ordner(&karte, &|n| n.starts_with("pcm") && n.ends_with('p')).iter().flat_map(|pcm| ordner(pcm, &|n| n.starts_with("sub"))) {
            let mut werte: Vec<String> = ["status", "hw_params"]
                .iter()
                .flat_map(|f| std::fs::read_to_string(sub.join(f)).unwrap_or_default().lines().map(str::to_string).collect::<Vec<_>>())
                .filter(|l| l == "closed" || ["state", "hw_ptr", "rate", "format"].iter().any(|k| l.split(':').next().is_some_and(|n| n.trim() == *k)))
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                .collect();
            werte.dedup();
            out.push(format!("Tongerät {}: {}", id.trim(), werte.join(", ")));
        }
    }
    out.join("\n")
}

/// Geräte-Adressen (MAC, auch in Bluetooth-Namen wie `dev_AA_BB_…`) und IP-Adressen ersetzen. Aus der Adresse eines
/// WLAN-Routers lässt sich sein Standort ablesen, und Protokolle werden zur Fehlersuche weitergegeben.
fn schwaerzen(text: &str) -> String {
    let b = text.as_bytes();
    // Ab hier sechs Paare aus Hexziffern mit demselben Trennzeichen?
    let mac = |i: usize| {
        let Some(teil) = b.get(i..i + 17) else { return false };
        matches!(teil[2], b':' | b'_' | b'-')
            && teil.iter().enumerate().all(|(n, c)| if n % 3 == 2 { *c == teil[2] } else { c.is_ascii_hexdigit() })
            && (i == 0 || !b[i - 1].is_ascii_alphanumeric())
            && !b.get(i + 17).is_some_and(u8::is_ascii_alphanumeric)
    };
    let mut ohne_mac = String::with_capacity(text.len());
    let (mut i, mut ab) = (0, 0);
    while i < b.len() {
        if mac(i) {
            ohne_mac.push_str(&text[ab..i]);
            ohne_mac.push_str("xx:xx:xx:xx:xx:xx");
            i += 17;
            ab = i;
        } else {
            i += 1;
        }
    }
    ohne_mac.push_str(&text[ab..]);

    let mut out = String::with_capacity(ohne_mac.len());
    let im_wort = |c: char| c.is_ascii_alphanumeric() || matches!(c, ':' | '.');
    let mut rest = ohne_mac.as_str();
    while let Some(c) = rest.chars().next() {
        let ende = rest.find(|x: char| im_wort(x) != im_wort(c)).unwrap_or(rest.len());
        let (wort, danach) = rest.split_at(ende);
        out.push_str(&if im_wort(c) { ohne_ip(wort) } else { wort.into() });
        rest = danach;
    }
    out
}

/// Ein Wort, das eine IP-Adresse ist (auch mit Port oder Satzzeichen dahinter). Die eigene Box (127.0.0.1) darf bleiben.
fn ohne_ip(wort: &str) -> std::borrow::Cow<'_, str> {
    use std::net::IpAddr;
    let ip = |t: &str| t.parse::<IpAddr>().is_ok_and(|a| !a.is_loopback() && !a.is_unspecified());
    let kurz = wort.trim_end_matches(['.', ':']);
    if ip(wort) {
        return "x.x.x.x".into();
    }
    if ip(kurz) {
        return format!("x.x.x.x{}", &wort[kurz.len()..]).into();
    }
    match wort.split_once(':') {
        Some((vorn, port)) if vorn.contains('.') && ip(vorn) => format!("x.x.x.x:{port}").into(),
        _ => wort.into(),
    }
}

/// Name des Rechners auch im Text einer Zeile schwärzen (etwa im Kernelprotokoll): Er kann einen Vornamen enthalten.
/// Die üblichen Namen bleiben, sie verraten nichts, und „zepobox“ steht in fast jeder Zeile.
fn ohne_rechnername(text: &str, name: &str) -> String {
    let gesucht = name.to_ascii_lowercase();
    if ["", "zepobox", "raspberrypi", "localhost"].contains(&gesucht.as_str()) {
        return text.to_string();
    }
    // (klein geschrieben bleiben alle Stellen, wo sie sind: nur ASCII wird geändert)
    let klein = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut ab = 0;
    for (i, _) in klein.match_indices(&gesucht) {
        let ende = i + gesucht.len();
        if !text[..i].ends_with(char::is_alphanumeric) && !text[ende..].starts_with(char::is_alphanumeric) {
            out.push_str(&text[ab..i]);
            out.push_str("Box");
            ab = ende;
        }
    }
    out.push_str(&text[ab..]);
    out
}

/// `2026-12-31T09:34:07`, was danach kommt, bleibt außen vor
fn ist_zeit(t: &str) -> bool {
    const MUSTER: &[u8] = b"0000-00-00T00:00:00";
    t.len() >= MUSTER.len() && t.bytes().zip(MUSTER).all(|(c, &m)| if m == b'0' { c.is_ascii_digit() } else { c == m })
}

/// Je Zeile nur eine Uhrzeit: die von journalctl (Ortszeit) kurz als „31.12. 09:34:07“, die zweite, die das Programm
/// selbst in Weltzeit davorschreibt, fällt weg. Nur in der Anzeige; das Protokoll auf der Box bleibt, wie es ist.
fn eine_uhrzeit(text: &str) -> String {
    let zeile = |z: &str| match z.split_once(' ') {
        Some((t, rest)) if ist_zeit(t) => {
            // (die erste Klammer ist meist die Prozessnummer: gesucht ist die, hinter der eine Zeit steht)
            let weg = rest.match_indices('[').filter_map(|(i, _)| rest.get(i + 1..i + 22)).find(|t| ist_zeit(t) && &t[19..] == "Z ");
            let rest = weg.map_or_else(|| rest.to_string(), |t| rest.replacen(t, "", 1));
            format!("{}.{}. {} {rest}", &t[8..10], &t[5..7], &t[11..19])
        }
        _ => z.to_string(),
    };
    text.lines().map(zeile).collect::<Vec<_>>().join("\n")
}

/// Die Box schreibt bei jedem Start rund 19 lange Zeilen über frühere Starts (`starts.rs`): je Block reichen die
/// letzten drei.
fn letzte_starts(text: &str) -> String {
    const WOVON: &str = "Ausgang bei früherem Start: ";
    let zeilen: Vec<&str> = text.lines().collect();
    let frueher = |i: usize| zeilen.get(i).is_some_and(|z| z.contains(WOVON));
    let bleibt = (0..zeilen.len()).filter(|&i| !(frueher(i) && (1..=3).all(|n| frueher(i + n))));
    bleibt.map(|i| zeilen[i]).collect::<Vec<_>>().join("\n")
}

/// Meldungen von bluetoothd, die nur von den eigenen Abfragen der Box kommen (vier Aufrufe von `bluetoothctl` je
/// Abfrage, rund 16 Zeilen je Minute): Sie verdrängten alles Wichtige
fn ohne_rauschen(text: &str) -> String {
    let nummer = |n: &str| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit() || c == b'.');
    let rauschen = |z: &str| {
        let Some((vorn, meldung)) = z.split_once("]: ") else { return false };
        let weg = meldung.strip_prefix("Path / reserved for Adv Monitor app :");
        let ab = meldung.strip_prefix("Adv Monitor app :").and_then(|r| r.strip_suffix(" disconnected from D-Bus"));
        vorn.contains(" bluetoothd[") && weg.or(ab).is_some_and(nummer)
    };
    text.lines().filter(|z| !rauschen(z)).collect::<Vec<_>>().join("\n")
}

/// Die letzten `max` Zeilen, in denen `needle` (klein geschrieben) vorkommt
fn filter_lines(text: &str, needle: &str, max: usize) -> String {
    let found: Vec<&str> = text.lines().filter(|l| needle.is_empty() || l.to_lowercase().contains(needle)).collect();
    found[found.len().saturating_sub(max)..].join("\n")
}

#[derive(Deserialize)]
pub struct DebugBody {
    an: bool,
}

/// Ausführliches Protokoll (bis zum nächsten Neustart)
pub async fn set_debug(State(web): Ctx, headers: HeaderMap, Json(b): Json<DebugBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    log::set_max_level(if b.an { log::LevelFilter::Debug } else { log::LevelFilter::Info });
    ok()
}

// ---------- Zurücksetzen ----------

#[derive(Deserialize)]
pub struct ResetBody {
    what: String,
}

/// Einstellungen oder Bibliothek auf den Stand ab Werk (Spotify, WLAN, Name und Passwort bleiben)
pub async fn reset(State(web): Ctx, headers: HeaderMap, Json(b): Json<ResetBody>) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    let _lock = web.media_lock.lock().await;
    let _schreibt = crate::diagnose::startseite::Schreibt::neu(&web.config, crate::diagnose::ereignis::Ausloeser::Zuruecksetzen);
    let result = match b.what.as_str() {
        "settings" => {
            let mut config = web.config.clone();
            config.apply_parent_settings();
            // (die Antwort auf die Frage nach den Fehlerberichten bleibt)
            let fresh = ParentSettings { diagnose_senden: config.diagnose.senden, diagnose_gefragt: config.diagnose.gefragt, ..ParentSettings::default() }.clamped();
            state::write_atomic(&web.config.parent_settings_file(), &serde_json::to_vec_pretty(&fresh).unwrap_or_default())
        }
        "library" => state::write_atomic(&web.config.media_file(), &serde_json::to_vec_pretty(&MediaList::default()).unwrap_or_default()),
        _ => return bad("Unbekannt"),
    };
    if let Err(e) = result {
        return internal(e);
    }
    // (sonst käme mit der Kopie zurück, was gerade weg sollte)
    use crate::kopien::Was;
    let kopien = if b.what == "library" { &[Was::Bibliothek, Was::Abos][..] } else { &[Was::Einstellungen] };
    for was in kopien {
        if let Err(e) = crate::kopien::weg(&web.config, *was) {
            log::warn!("Kopie nicht gelöscht: {e}");
        }
    }
    let _ = web.remote.send(Remote::Reload);
    ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_lines() {
        let text = "eins\nZwei WLAN\ndrei\nvier wlan";
        assert_eq!(filter_lines(text, "wlan", 300), "Zwei WLAN\nvier wlan");
        assert_eq!(filter_lines(text, "", 2), "drei\nvier wlan");
        assert_eq!(filter_lines("", "x", 2), "");
    }

    // (Namen sind erfunden)
    #[test]
    fn protokoll_ohne_rechnernamen() {
        let text = "Hostname set to <zepobox-fantasia>.\nRegistering ZePoBox-Fantasia.local\nzepobox-fantasiax bleibt, [INFO  zepobox::web] auch";
        assert_eq!(ohne_rechnername(text, "zepobox-fantasia"), "Hostname set to <Box>.\nRegistering Box.local\nzepobox-fantasiax bleibt, [INFO  zepobox::web] auch");
        // Umlaute daneben und mehrfach in einer Zeile
        assert_eq!(ohne_rechnername("für Blubb: blubb blubb", "blubb"), "für Box: Box Box");
        // die üblichen Namen sind keine Namen, und „zepobox“ steht in jeder Zeile
        for name in ["zepobox", "raspberrypi", "localhost", ""] {
            let text = "raspberrypi localhost zepobox[12]: zepobox::web";
            assert_eq!(ohne_rechnername(text, name), text);
        }
    }

    #[test]
    fn protokoll_mit_einer_uhrzeit() {
        for (roh, soll) in [
            ("2026-12-31T09:34:07+01:00 zepobox[12]: [2026-12-31T08:34:07Z INFO  zepobox::web] bereit [1]", "31.12. 09:34:07 zepobox[12]: [INFO  zepobox::web] bereit [1]"),
            ("2026-01-02T00:00:59+0100 kernel: usb 1-1: neu", "02.01. 00:00:59 kernel: usb 1-1: neu"),
            ("2026-12-31T09:34:07+01:00 zepobox[12]: thread 'main' panicked", "31.12. 09:34:07 zepobox[12]: thread 'main' panicked"),
            ("-- Boot 0123 --", "-- Boot 0123 --"),
            ("    zweite Zeile mit [2026-12-31T08:34:07Z im Text]", "    zweite Zeile mit [2026-12-31T08:34:07Z im Text]"),
            ("ä", "ä"),
        ] {
            assert_eq!(eine_uhrzeit(roh), soll);
        }
    }

    #[test]
    fn protokoll_nur_die_letzten_starts() {
        let start = |n: usize| format!("x [INFO  zepobox::starts] Ausgang bei früherem Start: {n}");
        let block: Vec<String> = (1..=19).map(start).collect();
        let text = format!("vorher\n{}\ndanach\n{}\n{}", block.join("\n"), start(20), start(21));
        assert_eq!(letzte_starts(&text), format!("vorher\n{}\n{}\n{}\ndanach\n{}\n{}", start(17), start(18), start(19), start(20), start(21)));
    }

    #[test]
    fn protokoll_bluetooth_ohne_rauschen() {
        let vor = "2026-12-31T09:34:07+01:00 bluetoothd[640]: ";
        let mut text = format!("{vor}Endpoint registered: sender=:1.5\n");
        for n in 0..2000 {
            text.push_str(&format!("{vor}Adv Monitor app :1.{n} disconnected from D-Bus\n{vor}Path / reserved for Adv Monitor app :1.{n}\n"));
        }
        let sichtbar = filter_lines(&ohne_rauschen(&text), "", 300);
        assert_eq!(sichtbar, format!("{vor}Endpoint registered: sender=:1.5"));
        // nur genau diese beiden Arten, alles andere bleibt
        for bleibt in ["Adv Monitor Manager created", "Adv Monitor app :1.7 added", "Path /org/x reserved for Adv Monitor app :1.7", "Adv Monitor app :1.7 disconnected from D-Bus, error"] {
            assert_eq!(ohne_rauschen(&format!("{vor}{bleibt}")), format!("{vor}{bleibt}"));
        }
    }

    #[test]
    fn protokoll_ohne_adressen() {
        for (roh, soll) in [
            ("wlan1: authenticate with 02:00:5e:10:20:30 (local address=02:00:5E:AA:BB:CC)", "wlan1: authenticate with xx:xx:xx:xx:xx:xx (local address=xx:xx:xx:xx:xx:xx)"),
            ("/org/bluez/hci0/dev_02_00_5E_10_20_30/fd1", "/org/bluez/hci0/dev_xx:xx:xx:xx:xx:xx/fd1"),
            ("bluez_output.02_00_5E_10_20_30.1", "bluez_output.xx:xx:xx:xx:xx:xx.1"),
            ("dhcp: address=192.0.2.17, server 192.0.2.1:67.", "dhcp: address=x.x.x.x, server x.x.x.x:67."),
            ("Netz 192.0.2.0/24 über [2001:db8::1:2]:443 und fe80::1.", "Netz x.x.x.x/24 über [x.x.x.x]:443 und x.x.x.x."),
        ] {
            assert_eq!(schwaerzen(roh), soll);
        }
        // Zeiten, Versionen, Programmteile und die Box selbst bleiben lesbar
        for text in ["2026-12-23T17:19:06+01:00 zepobox zepobox[1108]: [WARN  zepobox::mpv::real] mpv: Größe 1.2.3", "usb 1-1.2: 6.18.65+rpt", "http://127.0.0.1:80/ und 0.0.0.0", "„Hörspiel“ läuft …", ""] {
            assert_eq!(schwaerzen(text), text);
        }
    }

    #[test]
    fn ton_ausgang_und_geraet() {
        let inspect = "id 52, type PipeWire:Interface:Node\n    node.description = \"Kopfhörer von Erfunden\"\n  * node.name = \"alsa_output.platform-soc_sound.stereo-fallback\"\n";
        assert_eq!(ausgang_name(inspect).as_deref(), Some("alsa_output.platform-soc_sound.stereo-fallback"));
        assert_eq!(ausgang_name("nichts"), None);
        let dir = std::env::temp_dir().join(format!("zepobox-ton-test-{}", crate::auth::random_token()));
        let sub = dir.join("card0/pcm0p/sub0");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(dir.join("cards")).unwrap();
        std::fs::write(dir.join("card0/id"), "MAX98357A\n").unwrap();
        for f in ["status", "hw_params"] {
            std::fs::write(sub.join(f), "closed\n").unwrap();
        }
        assert_eq!(tongeraete(&dir), "Tongerät MAX98357A: closed");
        std::fs::write(sub.join("status"), "state: RUNNING\nowner_pid   : 700\nhw_ptr      : 4096\nappl_ptr    : 5120\n").unwrap();
        std::fs::write(sub.join("hw_params"), "access: MMAP_INTERLEAVED\nformat: S32_LE\nrate: 48000 (48000/1)\n").unwrap();
        assert_eq!(tongeraete(&dir), "Tongerät MAX98357A: state: RUNNING, hw_ptr : 4096, format: S32_LE, rate: 48000 (48000/1)");
        assert_eq!(tongeraete(&dir.join("fehlt")), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn covers_in_backup() {
        let dir = std::env::temp_dir().join(format!("zepobox-cover-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(300, 300, image::Rgb([9, 90, 200]))).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let text = base64::engine::general_purpose::STANDARD.encode(png.get_ref());
        let one = |name: &str, text: &str| HashMap::from([(name.to_string(), text.to_string())]);
        assert!(restore_covers(&dir, &one("../boese.jpg", &text)).is_err());
        assert!(restore_covers(&dir, &one("0123456789abcdef.jpg", "kein Bild")).is_err());
        restore_covers(&dir, &one("0123456789abcdef.jpg", &text)).unwrap();
        assert_eq!(backup_covers(&dir).len(), 1);
        // frisch hochgeladen bleibt es, auch wenn noch kein Eintrag es nutzt
        sweep_covers(&dir, &MediaList::default());
        assert_eq!(own_files(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn protokoll_des_tons_verstaendlich() {
        let text = "12:00 zepobox wireplumber[9]: spa.bluez5.sink.media: 0x5578d508d8: error 24\n\
            12:00 zepobox wireplumber[9]: pw.node: (bluez_output.xx:xx.1-77) running -> error (Received error event)\n\
            12:00 zepobox wireplumber[9]: spa.bluez5: Failure in Bluetooth audio transport /org/bluez/hci0/dev_xx/fd6\n\
            12:01 zepobox wireplumber[9]: default: Failed to get percentage from UPower: org.freedesktop.DBus.Error.NameHasNoOwner\n\
            12:02 zepobox pipewire[8]: spa.alsa: hw:0: Broken pipe\n\
            12:03 zepobox wireplumber[9]: spa.bluez5.sink.media: 0x1: error 8\n";
        let neu = ton_klartext(text);
        let zeilen: Vec<&str> = neu.lines().collect();
        assert_eq!(zeilen.len(), 3, "{neu}");
        assert!(zeilen[0].starts_with("12:00 zepobox wireplumber[9]: Bluetooth: Die Verbindung zum Kopfhörer ist abgerissen"));
        // (echte Fehler bleiben, wie sie sind)
        assert!(zeilen[1].ends_with("Broken pipe") && zeilen[2].ends_with("error 8"));
    }

    /// WirePlumber sucht auf der Box keine Kameras und keine Rechte-Abfrage
    #[test]
    fn ton_ohne_desktop_teile() {
        let skript = include_str!("../../packaging/install.sh");
        for teil in ["monitor.v4l2", "monitor.libcamera", "support.portal-permissionstore", "script.client.access-portal"] {
            assert!(skript.contains(&format!("    {teil} = disabled")), "{teil}");
        }
    }
}
