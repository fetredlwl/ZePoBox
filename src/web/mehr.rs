//! Eltern-Seite: Sprachausgabe (Stimmen), eigene Cover, Bild vom Display, angemeldete Geräte, Protokolle, Zurücksetzen.

use std::collections::HashMap;
use std::path::Path as FsPath;

use base64::Engine;

use super::*;

// ---------- Sprachausgabe ----------

/// Stimmen (und welche geladen sind); die Einstellungen selbst stehen in `/api/settings`
pub async fn get_speech(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let dir = web.config.voice_dir();
    let voices: Vec<Value> = crate::sprache::VOICES
        .iter()
        .map(|v| {
            let mut out = serde_json::to_value(v).unwrap_or_default();
            out["installed"] = json!(crate::sprache::installed(&dir, v.key));
            out
        })
        .collect();
    let texts = crate::config::SpeechConfig::default();
    Json(json!({
        "voices": voices,
        "job": crate::sprache::job(),
        "displayTexts": crate::config::DisplayTexts::standard(),
        "standard": { "rest": crate::config::SpeechConfig::REST, "bedtime": crate::config::SpeechConfig::BEDTIME, "sleep": crate::config::SpeechConfig::SLEEP, "templates": texts.templates },
    }))
    .into_response()
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum SpeechBody {
    Load { voice: String },
    Remove { voice: String },
    /// Hörprobe auf der Box (`voice` leer: die eingebaute Stimme, fehlt sie: die eingestellte)
    Try {
        text: String,
        #[serde(default)]
        voice: Option<String>,
    },
}

pub async fn speech_action(State(web): Ctx, headers: HeaderMap, Json(b): Json<SpeechBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let dir = web.config.voice_dir();
    match b {
        SpeechBody::Load { voice } => match crate::sprache::load(web.http.clone(), dir, &voice, web.config.simulate) {
            Ok(()) => ok(),
            Err(e) => fail(StatusCode::CONFLICT, e),
        },
        SpeechBody::Remove { voice } => {
            if crate::sprache::speaking() {
                return fail(StatusCode::CONFLICT, "Die Box spricht gerade. Gleich noch einmal versuchen.");
            }
            if crate::sprache::remove(&dir, &voice) { ok() } else { fail(StatusCode::NOT_FOUND, "Diese Stimme ist nicht geladen.") }
        }
        SpeechBody::Try { text, voice } => {
            let text = crate::ha::clean_text(&text, 300, false);
            if text.is_empty() {
                return bad("Bitte einen Text eingeben.");
            }
            if voice.as_deref().is_some_and(|v| !v.is_empty() && !crate::sprache::installed(&dir, v)) {
                return bad("Diese Stimme ist nicht geladen.");
            }
            if crate::sprache::speaking() {
                return fail(StatusCode::CONFLICT, "Die Box spricht gerade. Gleich noch einmal versuchen.");
            }
            let simulated = web.config.simulate;
            tokio::spawn(async move { crate::sprache::say(&text, false, voice.as_deref(), simulated).await });
            ok()
        }
    }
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
    let saved = tokio::task::spawn_blocking(move || {
        let (bytes, ext) = crate::covers::shrink(&body)?;
        let name = format!("{}.{ext}", &auth::hex(&<sha2::Sha256 as sha2::Digest>::digest(&bytes))[..16]);
        Some(std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join(&name), &bytes)).map(|_| name))
    })
    .await;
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

fn own_files(dir: &FsPath) -> Vec<(String, std::path::PathBuf)> {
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
        std::fs::create_dir_all(dir).and_then(|_| std::fs::write(dir.join(name), bytes)).map_err(|_| "Die Cover ließen sich nicht speichern.")?;
    }
    Ok(())
}

// ---------- Bild vom Display ----------

/// Was das Display gerade zeigt; nie, solange dort ein Code, ein QR-Code oder ein WLAN-Passwort steht
pub async fn display_picture(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    match web.ha.picture().await {
        Ok(png) => ([(header::CONTENT_TYPE, "image/png")], png.to_vec()).into_response(),
        Err(true) => fail(StatusCode::CONFLICT, "Das Display zeigt gerade einen Code oder ein Passwort. Dann gibt es kein Bild."),
        Err(false) => fail(StatusCode::NOT_FOUND, "Gerade gibt es kein Bild vom Display."),
    }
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
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if web.auth.logout_device(&b.id) { ok() } else { fail(StatusCode::NOT_FOUND, "Dieses Gerät ist nicht mehr angemeldet.") }
}

#[derive(Deserialize)]
pub struct LoginRequiredBody {
    required: bool,
    #[serde(default)]
    confirmed: bool,
}

/// „Anmeldung verlangen“; ausschalten nur mit der Bestätigung „Verstanden“ und nur von einem angemeldeten Gerät
pub async fn set_login_required(State(web): Ctx, headers: HeaderMap, Json(b): Json<LoginRequiredBody>) -> Response {
    let token = match guard(&web, &headers, true) {
        Ok(t) => t,
        Err(r) => return r,
    };
    if !b.required && !b.confirmed {
        return bad("Bitte erst „Verstanden“ einschalten.");
    }
    if !b.required && !web.auth.devices(&token).iter().any(|d| d.current) {
        return fail(StatusCode::FORBIDDEN, "Dafür bitte erst anmelden.");
    }
    log::warn!("Eltern-Seite: Anmeldung {}", if b.required { "nötig" } else { "ausgeschaltet" });
    web.auth.set_open(!b.required);
    ok()
}

// ---------- Protokolle ----------

/// Dienste, deren Protokoll die Eltern-Seite zeigt: Kennung → Argumente für journalctl
const LOGS: &[(&str, &[&str])] = &[
    ("box", &["-u", "zepobox"]),
    ("update", &["-u", "zepobox-update"]),
    ("wlan", &["-u", "NetworkManager", "-u", "wpa_supplicant"]),
    ("bluetooth", &["-u", "bluetooth"]),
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
    let lines = if needle.is_empty() { "300" } else { "5000" };
    let out = tokio::process::Command::new("journalctl").args(args).args(["-n", lines, "--no-pager", "-o", "short-iso"]).output().await;
    let text = match out {
        Ok(o) => filter_lines(&String::from_utf8_lossy(&o.stdout), &needle, 300),
        Err(_) => "Kein Protokoll (journalctl fehlt).".into(),
    };
    let debug = if log::max_level() >= log::LevelFilter::Debug { "1" } else { "0" };
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::HeaderName::from_static("x-ausfuehrlich"), debug)], text).into_response()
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
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let _lock = web.media_lock.lock().await;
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
}
