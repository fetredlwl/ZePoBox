//! Eltern-Seite: die Folgen einer Sendung ansehen, auf der Box spielen, auf der Karte behalten oder löschen.

use super::*;
use crate::episodes::{self, Show};

#[derive(Deserialize)]
pub struct FolgenQuery {
    id: String,
}

/// Eintrag und seine Folgen, neueste zuerst
async fn sendung(web: &Web, id: &str) -> Result<(MediaItem, Show), String> {
    let media = MediaList::load(&web.config.media_file()).map_err(|_| "Die Bibliothek ist gerade nicht lesbar.".to_string())?;
    let item = media.item(id).cloned().ok_or("Diesen Eintrag gibt es nicht mehr.")?;
    let show = laden(web, &item.source).await?;
    Ok((item, show))
}

async fn laden(web: &Web, source: &Source) -> Result<Show, String> {
    let (http, cache) = (&web.http, &web.config.cache_dir);
    let show = match source {
        Source::Podcast { feed } => episodes::load_podcast(http, feed, cache).await,
        Source::Ard { show } => episodes::load_ard(http, show, cache).await,
        Source::Spotify { .. } => {
            let show = source.show_id().ok_or("Dieser Eintrag hat keine Folgen.")?;
            let keys = crate::spotify_search::load(&web.config.spotify.search_file).ok_or("Die Spotify-Suche ist noch nicht eingerichtet (Einstellungen › Spotify).")?;
            episodes::load_spotify(http, &keys, show, cache).await
        }
        Source::Radio { .. } => return Err("Dieser Eintrag hat keine Folgen.".into()),
    };
    show.map_err(|e| {
        log::info!("Folgen für die Eltern-Seite: {e:#}");
        "Die Folgen ließen sich nicht laden. Ist die Box mit dem Internet verbunden?".into()
    })
}

pub async fn liste(State(web): Ctx, headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<FolgenQuery>) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let (item, show) = match sendung(&web, &q.id).await {
        Ok(x) => x,
        Err(e) => return bad(&e),
    };
    let offline = &web.suche.offline;
    let gehoert = crate::state::State::load(&web.config.state_file()).episodes;
    let folgen: Vec<Value> = show.episodes[item.options.pick_range(show.episodes.len())]
        .iter()
        .map(|e| {
            let m = gehoert.get(&crate::state::State::episode_key(&item.id, &e.id));
            json!({
                "id": e.id, "title": e.title, "date": e.date, "duration": e.duration, "cover": e.image,
                "saved": offline.datei(&e.url).is_some(), "queued": offline.wartet(&e.url), "saveable": crate::offline::ladbar(e).is_some(),
                "done": m.is_some_and(|m| m.done), "position": m.map_or(0, |m| m.position_ms / 1000),
            })
        })
        .collect();
    Json(json!({ "episodes": folgen, "offline": offline.status(Some(&item.source.ident())) })).into_response()
}

#[derive(Deserialize)]
pub struct ProbeBody {
    source: Source,
}

/// So viele der neuesten Folgen gibt es zum Reinhören
const PROBE: usize = 50;

/// Reinhören, bevor eine Sendung auf die Box kommt: ihre neuesten Folgen mit Adresse. Abgespielt wird am Handy;
/// Box, Verlauf und Spielzeit merken davon nichts.
pub async fn probe(State(web): Ctx, headers: HeaderMap, Json(b): Json<ProbeBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if !b.source.has_episodes() || !check_source(&b.source, web.config.simulate) {
        return bad("Hier gibt es keine Folgen zum Reinhören.");
    }
    let show = match laden(&web, &b.source).await {
        Ok(x) => x,
        Err(e) => return bad(&e),
    };
    let folgen: Vec<Value> = show.episodes.iter().take(PROBE).map(|e| {
        let url = if is_web_url(&e.url) { e.url.as_str() } else { "" };
        json!({ "title": e.title, "date": e.date, "duration": e.duration, "url": url })
    }).collect();
    Json(json!({ "episodes": folgen, "total": show.episodes.len() })).into_response()
}

#[derive(Deserialize)]
pub struct FolgenBody {
    id: String,
    episode: String,
    /// `play`, `keep` oder `delete`
    action: String,
}

pub async fn aktion(State(web): Ctx, headers: HeaderMap, Json(b): Json<FolgenBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let (item, show) = match sendung(&web, &b.id).await {
        Ok(x) => x,
        Err(e) => return bad(&e),
    };
    let Some(e) = show.episodes.iter().find(|e| e.id == b.episode) else { return bad("Diese Folge gibt es nicht mehr.") };
    let offline = &web.suche.offline;
    match b.action.as_str() {
        "play" => {
            let _ = web.remote.send(Remote::PlayEpisode { item: item.id.clone(), show: show.title.clone(), episode: Box::new(e.clone()) });
        }
        "keep" => {
            if let Err(why) = offline.behalten(&item.source.ident(), e, true) {
                return bad(why);
            }
        }
        "delete" => offline.loeschen(&e.url),
        _ => return bad("Unbekannt"),
    }
    Json(json!({ "offline": offline.status(Some(&item.source.ident())) })).into_response()
}

/// Geschützte Folgen löschen (lagen da, als die Liste unlesbar war; sie gehören zu keiner Sendung mehr)
pub async fn geschuetzte_loeschen(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    match web.suche.offline.geschuetzte_loeschen() {
        Ok(_) => Json(web.suche.offline.status(None)).into_response(),
        Err(e) => internal(e),
    }
}

/// Was insgesamt auf der Karte liegt (Zustand der Box)
pub async fn offline(State(web): Ctx, headers: HeaderMap) -> Response {
    match guard(&web, &headers, false) {
        Ok(_) => Json(web.suche.offline.status(None)).into_response(),
        Err(r) => r,
    }
}
