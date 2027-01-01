//! Backup einspielen und das Hin und Her mit einer MuPiBox (übersetzt wird in mupibox.rs).

use super::*;
use crate::mupibox::{self, Rest, Stand};
use crate::spotify_sync::SyncSettings;

const UNVERAENDERT: &str = "Backup nicht eingespielt. Auf der Box ist alles wie vorher. Vielleicht ist die Speicherkarte voll oder defekt.";
const TEILWEISE: &str = "Backup nur zum Teil eingespielt. Bitte starte die Box neu und spiele das Backup noch einmal ein. Klappt es wieder nicht, ist vielleicht die Speicherkarte defekt.";
const OHNE_SPIELZEIT: &str = "Das Backup ist eingespielt, nur die Spielzeit-Regeln vielleicht nicht. Bitte unter „Spielzeit“ nachsehen.";

/// Der Stand vor dem Einspielen: Geht mittendrin etwas schief, kommt er zurück. Von jeder Datei liegt so lange eine
/// Kopie daneben (`….vorher`): Zurückholen ist dann nur ein Umbenennen und geht auch, wenn die Karte voll ist.
#[derive(Default)]
pub struct Vorher(Vec<(std::path::PathBuf, bool)>);

fn kopie(datei: &std::path::Path) -> std::path::PathBuf {
    datei.with_file_name(format!("{}.vorher", datei.file_name().unwrap_or_default().to_string_lossy()))
}

impl Vorher {
    /// Diese Dateien sichern (vor dem ersten Schreiben)
    pub fn merken(&mut self, dateien: impl IntoIterator<Item = std::path::PathBuf>) -> std::io::Result<()> {
        for datei in dateien {
            let da = match std::fs::read(&datei) {
                // (nur für den Benutzer der Box lesbar: Zugangsdaten können dabei sein)
                Ok(b) => state::write_private(&kopie(&datei), &b).map(|()| true)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(e) => return Err(e),
            };
            self.0.push((datei, da));
        }
        Ok(())
    }

    /// Alles wie vorher (false: ging nicht ganz)
    fn zurueck(&self) -> bool {
        let mut alles = true;
        for (datei, da) in &self.0 {
            let r = if *da { std::fs::rename(kopie(datei), datei) } else { std::fs::remove_file(datei) };
            match r {
                Err(e) if *da || e.kind() != std::io::ErrorKind::NotFound => {
                    log::error!("Backup: {} nicht wie vorher: {e}", datei.display());
                    alles = false;
                }
                _ => {}
            }
        }
        alles
    }

    /// Nicht eingespielt: alles zurück und sagen, was nun gilt
    pub fn abbrechen(&self, web: &Web, e: impl std::fmt::Display) -> Response {
        let alles = self.zurueck();
        if alles {
            web.suche.steht_auf_der_karte();
        }
        crate::spotify_search::forget_token();
        crate::spotify_konto::forget_token();
        if !alles {
            // (ein Teil ist schon neu: Die Box zeigt, was nun da ist)
            let _ = web.remote.send(Remote::Reload);
        }
        nicht_gespeichert(format!("Backup: {e}"), if alles { UNVERAENDERT } else { TEILWEISE })
    }
}

impl Drop for Vorher {
    fn drop(&mut self) {
        for (datei, _) in &self.0 {
            let _ = std::fs::remove_file(kopie(datei));
        }
    }
}

/// Bibliothek, Einstellungen und alles Weitere durch die aus einem Backup ersetzen: ganz oder gar nicht. `vorher`: was
/// der Aufrufer schon geschrieben hat, geht bei einem Fehler mit zurück.
#[allow(clippy::too_many_arguments)]
pub async fn einspielen(
    web: &Web,
    mut vorher: Vorher,
    media: &MediaList,
    settings: ParentSettings,
    suche: Option<Value>,
    sync: Option<SyncSettings>,
    state: Option<BoxState>,
    playtime: Option<crate::playtime::Rules>,
) -> Result<(), Response> {
    let _lock = web.media_lock.lock().await;
    let _schreibt = crate::diagnose::startseite::Schreibt::neu(&web.config, crate::diagnose::ereignis::Ausloeser::Backup);
    let c = &web.config;
    // (nichts Eingereihtes darf das Zurückgespielte überschreiben, und die Sicherung braucht den neuesten Stand)
    crate::schreiber::abwarten().await;
    if let Err(e) = vorher.merken([c.media_file(), c.parent_settings_file(), c.spotify.sync_file.clone(), c.state_file()].into_iter().chain(web.suche.dateien())) {
        return Err(vorher.abbrechen(web, e));
    }
    let suche_vorher = suche.is_some().then(|| web.suche.backup());
    let zurueck = |e: String| {
        if let Some(alt) = &suche_vorher {
            let _ = web.suche.restore(alt);
        }
        Err(vorher.abbrechen(web, e))
    };
    // (zuerst, was abgelehnt werden kann)
    if let Some(v) = suche {
        match web.suche.restore(&v) {
            Ok(true) => {}
            Ok(false) => return zurueck("Suche nicht geschrieben".into()),
            Err(e) => {
                vorher.zurueck();
                return Err(bad(&e));
            }
        }
    }
    let neu_abgleichen = sync.is_some();
    let media_vorher = MediaList::load(&c.media_file()).unwrap_or_default();
    let geschrieben = serde_json::to_vec_pretty(media)
        .map_err(std::io::Error::other)
        .and_then(|b| state::write_atomic(&c.media_file(), &b))
        .and_then(|()| serde_json::to_vec_pretty(&settings.clamped()).map_err(std::io::Error::other))
        .and_then(|b| state::write_atomic(&c.parent_settings_file(), &b))
        .and_then(|()| sync.map_or(Ok(()), |s| s.clamped().save(&c.spotify.sync_file)))
        // (der Kern schreibt sie gleich noch einmal; hier zeigt sich, ob es geht)
        .and_then(|()| state.as_ref().map_or(Ok(()), |s| s.save(&c.state_file())));
    if let Err(e) = geschrieben {
        return zurueck(e.to_string());
    }
    // (die Spielzeit-Regeln speichert der Kern: auf seine Antwort warten, sonst meldete das Einspielen Erfolg, auch
    // wenn sie nicht gespeichert sind)
    let mut ohne_antwort = false;
    let mit_spielzeit = playtime.is_some();
    if let Some(rules) = playtime {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let gesendet = web.remote.send(Remote::Playtime(PlaytimeCmd::Rules(Box::new(rules)), tx)).is_ok();
        match tokio::time::timeout(std::time::Duration::from_secs(5), rx).await {
            Ok(Ok(Ok(()))) if gesendet => {}
            Ok(Ok(Err(e))) => return zurueck(format!("Spielzeit-Regeln: {e}")),
            // (der Auftrag kann noch ankommen: nichts zurücknehmen, aber sagen)
            _ => ohne_antwort = true,
        }
    }
    crate::diagnose::vom_kind_backup(&media_vorher, media);
    if neu_abgleichen {
        crate::spotify_sync::trigger_leise();
    }
    web.suche.offline.abgleichen();
    // (wieder da: Hinweise auf beschädigte Dateien haben sich erledigt)
    for (was, dabei) in [("einstellungen", true), ("spielzeit", mit_spielzeit && !ohne_antwort), ("hoerstaende", state.is_some())] {
        if dabei {
            let _ = crate::schaden::gesehen(c, was);
        }
    }
    let _ = web.remote.send(match state {
        Some(st) => Remote::RestoreState(Box::new(st)),
        None => Remote::Reload,
    });
    if ohne_antwort {
        return Err(nicht_gespeichert("Backup eingespielt, aber der Kern antwortet nicht zu den Spielzeit-Regeln", OHNE_SPIELZEIT));
    }
    Ok(())
}

fn rest(web: &Web) -> Rest {
    std::fs::read(web.config.mupibox_rest_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Das eigene Startbild als PNG in der Größe des Displays, dazu seine mittlere Farbe (für den Rand)
fn startbild(jpeg: &[u8]) -> Option<(Vec<u8>, String)> {
    let bild = image::load_from_memory(jpeg).ok()?.resize_to_fill(800, 480, image::imageops::FilterType::Triangle).to_rgb8();
    let mitte = image::imageops::thumbnail(&bild, 1, 1).get_pixel(0, 0).0;
    let mut png = std::io::Cursor::new(Vec::new());
    bild.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some((png.into_inner(), auth::hex(&mitte)))
}

/// Backup dieser Box, das eine MuPiBox einspielen kann
pub async fn fuer_mupibox(State(web): Ctx, headers: HeaderMap) -> Response {
    let token = match guard(&web, &headers, false) {
        Ok(t) => t,
        Err(r) => return r,
    };
    // (darin stehen Zugangsdaten: nichts für jeden im Heimnetz, wenn „Anmeldung verlangen“ aus ist)
    if !web.auth.devices(&token).iter().any(|d| d.current) {
        return fail(StatusCode::FORBIDDEN, "Dafür bitte erst anmelden.");
    }
    let media = match MediaList::load(&web.config.media_file()) {
        Ok(m) => m,
        Err(e) => return internal(e),
    };
    let name = web.shared.read().map(|s| s.box_name.clone()).unwrap_or_default();
    let suche = web.suche.backup();
    let config = web.config.clone();
    let rest = rest(&web);
    let fertig = tokio::task::spawn_blocking(move || {
        let mut now = config.clone();
        now.apply_parent_settings();
        let settings = ParentSettings::from_config(&now);
        let genutzt = |n: &str| media.items.iter().any(|i| [&i.cover, &i.options.artist_cover].iter().any(|c| crate::covers::own_name(c) == Some(n)));
        let covers = mehr::own_files(&config.own_cover_dir()).into_iter().filter(|(n, _)| genutzt(n)).filter_map(|(n, p)| Some((n, std::fs::read(p).ok()?))).collect();
        let playtime = crate::playtime::Rules::load(&config.playtime_file());
        let sync = SyncSettings::load(&config.spotify.sync_file).clamped();
        let keys = crate::spotify_search::load(&config.spotify.search_file);
        let konto = crate::spotify_konto::load(&config.spotify.konto_file);
        let stand = Stand {
            media: &media,
            settings: &settings,
            playtime: &playtime,
            sync: &sync,
            suche: &suche,
            keys: keys.as_ref(),
            konto: konto.as_ref(),
            name: &name,
            mupihat: crate::config::mupihat(),
            covers,
            startbild: (settings.display.start_picture == crate::bilder::EIGENES).then(|| crate::bilder::foto_lesen(&config.bilder_dir())).flatten().and_then(|j| startbild(&j)),
        };
        mupibox::schreiben(&stand, &rest)
    })
    .await;
    match fertig {
        Ok(Ok((zip, fehlen))) => {
            if fehlen > 0 {
                log::info!("Backup für eine MuPiBox: {fehlen} Einträge gibt es dort nicht");
            }
            let name = format!("mupibox_config_backup_{}.zip", chrono_day());
            ([(header::CONTENT_TYPE, "application/zip".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))], zip).into_response()
        }
        Ok(Err(e)) => internal(e),
        Err(e) => internal(e),
    }
}

/// Backup einer MuPiBox (ZIP) einspielen: ersetzt Bibliothek und Einstellungen dieser Box
pub async fn von_mupibox(State(web): Ctx, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    let dir = web.config.own_cover_dir();
    let gelesen = tokio::task::spawn_blocking(move || {
        let mut backup = mupibox::lesen(&body)?;
        let startbild = backup.startbild.clone();
        // (ein unlesbares Startbild ist kein Grund, eines einzustellen)
        backup.startbild = startbild.filter(|b| image::guess_format(b).is_ok());
        let foto = backup.startbild.clone();
        Ok::<_, String>((mupibox::uebernehmen(backup, |b| mehr::bild_ablegen(&dir, b)?.ok().map(|n| format!("{}{n}", crate::covers::OWN))), foto))
    })
    .await;
    let (mut neu, foto) = match gelesen {
        Ok(Ok(x)) => x,
        Ok(Err(e)) => return bad(&e),
        Err(e) => return internal(e),
    };
    let vorher = neu.media.items.len();
    neu.media.items.retain(|i| check_item(i, false).is_ok());
    if vorher > neu.media.items.len() {
        neu.ausgelassen.insert("unvollständige Einträge", vorher - neu.media.items.len());
    }
    if let Err(e) = check_media(&neu.media, false) {
        return bad(&e);
    }
    // Was es auf der MuPiBox nicht gibt oder nur diese Box betrifft, bleibt
    let mut jetzt = web.config.clone();
    jetzt.apply_parent_settings();
    neu.settings.diagnose_senden = jetzt.diagnose.senden;
    neu.settings.diagnose_gefragt = jetzt.diagnose.gefragt;
    neu.settings.bt_auto = jetzt.bt_auto;
    neu.settings.display.simple_view = jetzt.display.simple_view;
    let sp = &web.config.spotify;
    let mut alt = Vorher::default();
    if let Err(e) = alt.merken([web.config.mupibox_rest_file(), sp.search_file.clone(), sp.konto_file.clone(), crate::bilder::foto_datei(&web.config.bilder_dir())]) {
        return alt.abbrechen(&web, e);
    }
    let rest = serde_json::to_vec(&neu.rest).unwrap_or_default();
    if let Err(e) = state::write_private(&web.config.mupibox_rest_file(), &rest) {
        return alt.abbrechen(&web, e);
    }
    // Der Spotify-Zugang kommt nur mit, wenn die Box noch keinen hat (ein verbundenes Konto bleibt)
    let mut spotify = if crate::spotify_search::load(&sp.search_file).is_some() { "bleibt" } else { "fehlt" };
    if spotify == "fehlt"
        && let Some(keys) = &neu.keys
    {
        if let Err(e) = state::write_private(&sp.search_file, &serde_json::to_vec_pretty(keys).unwrap_or_default()) {
            return alt.abbrechen(&web, e);
        }
        spotify = "neu";
        crate::spotify_search::forget_token();
        if let Some(konto) = neu.konto.as_ref().filter(|_| crate::spotify_konto::load(&sp.konto_file).is_none()) {
            if let Err(e) = state::write_private(&sp.konto_file, &serde_json::to_vec_pretty(konto).unwrap_or_default()) {
                return alt.abbrechen(&web, e);
            }
            crate::spotify_konto::forget_token();
        }
    }
    let foto_neu = foto.is_some();
    if let Some(foto) = foto {
        let dir = web.config.bilder_dir();
        match tokio::task::spawn_blocking(move || crate::bilder::foto_speichern(&dir, &foto)).await {
            Ok(Ok(())) => drop(web.remote.send(Remote::StartPicture)),
            _ => neu.settings.display.start_picture = crate::bilder::ZUFALL.into(),
        }
    }
    if let Err(r) = einspielen(&web, alt, &neu.media, neu.settings, Some(neu.suche), Some(neu.sync), None, Some(neu.playtime)).await {
        if foto_neu {
            let _ = web.remote.send(Remote::StartPicture);
        }
        return r;
    }
    let skipped: Vec<Value> = neu.ausgelassen.into_iter().map(|(what, n)| json!({ "what": what, "count": n })).collect();
    Json(json!({ "ok": true, "items": neu.media.items.len(), "skipped": skipped, "notes": neu.hinweise, "spotify": spotify })).into_response()
}
