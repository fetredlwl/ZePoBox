//! Backup einspielen und das Hin und Her mit einer MuPiBox (übersetzt wird in mupibox.rs).

use super::*;
use crate::mupibox::{self, Rest, Stand};
use crate::spotify_sync::SyncSettings;

/// Bibliothek, Einstellungen und alles Weitere durch die aus einem Backup ersetzen
pub async fn einspielen(
    web: &Web,
    media: &MediaList,
    settings: ParentSettings,
    suche: Option<Value>,
    sync: Option<SyncSettings>,
    state: Option<BoxState>,
    playtime: Option<crate::playtime::Rules>,
) -> Result<(), Response> {
    let _lock = web.media_lock.lock().await;
    // (zuerst, was abgelehnt werden kann: dann bleibt alles, wie es war)
    if let Some(v) = suche {
        web.suche.restore(&v).map_err(|e| bad(&e))?;
    }
    let media = serde_json::to_vec_pretty(media).unwrap_or_default();
    let settings = serde_json::to_vec_pretty(&settings.clamped()).unwrap_or_default();
    // Schreiben; klappt ein späterer Teil nicht, muss die Box trotzdem neu laden, was schon ersetzt ist (sonst zeigte
    // sie bis zum Neustart den alten Stand, obwohl Bibliothek und Einstellungen schon neu sind)
    // (Err mit true: die Bibliothek ist schon ersetzt)
    let geschrieben = state::write_atomic(&web.config.media_file(), &media)
        .map_err(|e| (e.to_string(), false))
        .and_then(|()| state::write_atomic(&web.config.parent_settings_file(), &settings).map_err(|e| (e.to_string(), true)))
        .and_then(|()| match sync {
            Some(sync) => sync.clamped().save(&web.config.spotify.sync_file).map(|()| crate::spotify_sync::trigger()).map_err(|e| (e.to_string(), true)),
            None => Ok(()),
        });
    let teilweise = matches!(geschrieben, Err((_, true)));
    if let Err((e, _)) = &geschrieben
        && !teilweise
    {
        // (nichts ersetzt: alles bleibt, wie es war)
        return Err(internal(e));
    }
    web.suche.offline.abgleichen();
    let _ = web.remote.send(match state {
        Some(st) if !teilweise => Remote::RestoreState(Box::new(st)),
        _ => Remote::Reload,
    });
    if let Err((e, _)) = geschrieben {
        return Err(internal(format!("Backup nur zum Teil eingespielt: {e}")));
    }
    // (die Spielzeit-Regeln speichert der Kern: auf seine Antwort warten, sonst meldete das Einspielen Erfolg, auch
    // wenn sie nicht gespeichert sind)
    if let Some(rules) = playtime {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let gesendet = web.remote.send(Remote::Playtime(PlaytimeCmd::Rules(Box::new(rules)), tx)).is_ok();
        match tokio::time::timeout(std::time::Duration::from_secs(5), rx).await {
            Ok(Ok(Ok(()))) if gesendet => {}
            Ok(Ok(Err(e))) => return Err(internal(format!("Backup eingespielt, aber die Spielzeit-Regeln nicht: {e}"))),
            _ => return Err(internal("Backup eingespielt, aber die Spielzeit-Regeln nicht (der Kern antwortet nicht)")),
        }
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
    if let Err(r) = guard(&web, &headers, true) {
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
    let rest = serde_json::to_vec(&neu.rest).unwrap_or_default();
    if let Err(e) = state::write_private(&web.config.mupibox_rest_file(), &rest) {
        return internal(e);
    }
    // Der Spotify-Zugang kommt nur mit, wenn die Box noch keinen hat (ein verbundenes Konto bleibt)
    let sp = &web.config.spotify;
    let mut spotify = if crate::spotify_search::load(&sp.search_file).is_some() { "bleibt" } else { "fehlt" };
    if spotify == "fehlt"
        && let Some(keys) = &neu.keys
    {
        if let Err(e) = state::write_private(&sp.search_file, &serde_json::to_vec_pretty(keys).unwrap_or_default()) {
            return internal(e);
        }
        spotify = "neu";
        crate::spotify_search::forget_token();
        if let Some(konto) = neu.konto.as_ref().filter(|_| crate::spotify_konto::load(&sp.konto_file).is_none()) {
            if let Err(e) = state::write_private(&sp.konto_file, &serde_json::to_vec_pretty(konto).unwrap_or_default()) {
                return internal(e);
            }
            crate::spotify_konto::forget_token();
        }
    }
    if let Some(foto) = foto {
        let dir = web.config.bilder_dir();
        match tokio::task::spawn_blocking(move || crate::bilder::foto_speichern(&dir, &foto)).await {
            Ok(Ok(())) => drop(web.remote.send(Remote::StartPicture)),
            _ => neu.settings.display.start_picture = crate::bilder::ZUFALL.into(),
        }
    }
    if let Err(r) = einspielen(&web, &neu.media, neu.settings, Some(neu.suche), Some(neu.sync), None, Some(neu.playtime)).await {
        return r;
    }
    let skipped: Vec<Value> = neu.ausgelassen.into_iter().map(|(what, n)| json!({ "what": what, "count": n })).collect();
    Json(json!({ "ok": true, "items": neu.media.items.len(), "skipped": skipped, "notes": neu.hinweise, "spotify": spotify })).into_response()
}
