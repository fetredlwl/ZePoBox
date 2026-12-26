//! Eltern-App: „Suche am Display“ (Schalter), „Für die Suche freigegeben“ (Vorrat), „Wünsche“.

use super::*;
use crate::suche::{Ding, Fehler, Grund, Put};

fn problem(e: &Fehler) -> Response {
    bad(&e.text())
}

pub async fn get_suche(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let settings = web.suche.settings();
    let konto = crate::spotify_konto::load(&web.config.spotify.konto_file);
    let on_box = web.suche.on_box();
    let pool: Vec<Value> = web
        .suche
        .pool()
        .iter()
        .map(|p| {
            json!({ "id": p.id, "art": p.ding.art, "name": p.ding.name, "artist": p.ding.artist, "cover": p.ding.cover, "added": p.added, "own": p.own,
                    "albums": p.albums.as_ref().map(Vec::len), "ident": p.ding.ident(), "there": on_box.has(&p.ding.ident()) })
        })
        .collect();
    let (wishes, archive) = web.suche.wishes();
    Json(json!({
        "settings": settings,
        "keys": crate::spotify_search::load(&web.config.spotify.search_file).is_some(),
        "konto": konto.is_some(),
        "missing": konto.as_ref().is_some_and(|k| crate::spotify_konto::missing(k, &settings)),
        "blocked_until": crate::spotify_api::gesperrt_bis(),
        "pool": pool, "kid": web.suche.own(), "wishes": wishes, "archive": archive,
    }))
    .into_response()
}

/// Die Schalter der Suche (die übrigen Einstellungen bleiben, wie sie sind)
/// Such-Einstellungen ändern: nur die Änderung, eingearbeitet in den aktuellen Stand (wie `put_settings`)
pub async fn set_settings(State(web): Ctx, headers: HeaderMap, Json(change): Json<Value>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if !change.is_object() {
        return bad("Ungültige Einstellungen");
    }
    let all = {
        let _sperre = super::EINSTELLUNGEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut config = web.config.clone();
        config.apply_parent_settings();
        let mut stand = serde_json::to_value(&config.search).unwrap_or_default();
        super::einarbeiten(&mut stand, change);
        config.search = match serde_json::from_value::<crate::config::SearchConfig>(stand) {
            Ok(s) => s.clamped(),
            Err(e) => {
                log::info!("Such-Einstellungen: {e}");
                return bad("Ungültige Einstellungen");
            }
        };
        let all = ParentSettings::from_config(&config).clamped();
        if let Err(e) = state::write_atomic(&web.config.parent_settings_file(), &serde_json::to_vec_pretty(&all).unwrap_or_default()) {
            return internal(e);
        }
        all
    };
    let _ = web.remote.send(Remote::Reload);
    let konto = crate::spotify_konto::load(&web.config.spotify.konto_file);
    Json(json!({ "settings": all.search, "missing": konto.is_some_and(|k| crate::spotify_konto::missing(&k, &all.search)) })).into_response()
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum VorratBody {
    Add {
        title: String,
        #[serde(default)]
        artist: String,
        #[serde(default)]
        cover: String,
        source: Source,
    },
    Remove {
        id: String,
    },
    Clear,
    /// was das Kind geholt hat, wieder von der Startseite nehmen
    RemoveOwn {
        ident: String,
    },
}

/// Gelungen heißt auch: gespeichert
fn auch_gespeichert(web: &Web, r: Response, grund: Grund) -> Response {
    if !r.status().is_success() || !web.suche.ungespeichert().contains(&grund) {
        return r;
    }
    nicht_gespeichert("Wünsche oder Vorrat nicht geschrieben", &grund.text())
}

pub async fn vorrat(State(web): Ctx, headers: HeaderMap, Json(b): Json<VorratBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let r = vorrat_aendern(&web, b).await;
    auch_gespeichert(&web, r, Grund::Freigabe)
}

async fn vorrat_aendern(web: &Web, b: VorratBody) -> Response {
    match b {
        VorratBody::Add { title, artist, cover, source } => {
            let cover = if cover.starts_with("https://") { cover } else { String::new() };
            let ding = Ding::from_source(&source, title.trim(), artist.trim(), &cover).filter(crate::suche::valid);
            let Some(ding) = ding else { return bad("Das lässt sich nicht für die Suche freigeben.") };
            match web.suche.pool_add(ding) {
                Ok(r) => Json(json!({ "ok": true, "already": r == Put::Already })).into_response(),
                Err(e) => problem(&e),
            }
        }
        VorratBody::Remove { id } => {
            if web.suche.pool_remove(&id) {
                ok()
            } else {
                fail(StatusCode::NOT_FOUND, "Das ist schon nicht mehr freigegeben.")
            }
        }
        VorratBody::RemoveOwn { ident } => match web.suche.remove_own(&ident, false).await {
            Ok(true) => ok(),
            Ok(false) => fail(StatusCode::NOT_FOUND, "Das steht schon nicht mehr auf der Startseite."),
            Err(e) => problem(&e),
        },
        VorratBody::Clear => {
            web.suche.pool_clear();
            ok()
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum WunschBody {
    Approve { id: String },
    Reject { id: String },
    /// alle offenen freigeben
    All,
    Revoke { id: String },
    /// `decided`, `rejected` oder die Nummer eines Wunsches
    Forget { what: String },
}

pub async fn wuensche(State(web): Ctx, headers: HeaderMap, Json(b): Json<WunschBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let grund = match b {
        WunschBody::Approve { .. } | WunschBody::Reject { .. } | WunschBody::All => Grund::Entscheidung,
        WunschBody::Revoke { .. } => Grund::Zurueck,
        WunschBody::Forget { .. } => Grund::Aufraeumen,
    };
    let r = wunsch_aendern(&web, b).await;
    auch_gespeichert(&web, r, grund)
}

async fn wunsch_aendern(web: &Web, b: WunschBody) -> Response {
    let done = match b {
        WunschBody::Approve { id } => web.suche.decide(&id, true).await,
        WunschBody::Reject { id } => web.suche.decide(&id, false).await,
        WunschBody::Revoke { id } => web.suche.revoke(&id).await,
        WunschBody::All => {
            let (approved, problem) = web.suche.approve_all().await;
            return Json(json!({ "ok": true, "approved": approved, "open": web.suche.open_wishes(), "problem": problem })).into_response();
        }
        WunschBody::Forget { what } => return Json(json!({ "ok": true, "count": web.suche.forget(&what) })).into_response(),
    };
    match done {
        Ok(()) => ok(),
        Err(e) => problem(&e),
    }
}

/// „Meine Playlists“ des verbundenen Kontos (zum Hinzufügen oder Freigeben)
pub async fn playlists(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    match web.suche.my_playlists().await {
        Ok(list) => Json(json!({ "playlists": list })).into_response(),
        Err(e) => problem(&e),
    }
}
