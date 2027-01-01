//! Die Eltern-App: eine kleine Web-App (Aussehen wie die Eltern-App des MuPiBox-Forks), ausgeliefert von der Box.
//!
//! Sicherheit (siehe auch `auth.rs`):
//! - Anmelden nur mit dem Einmal-Link vom Display oder mit dem Passwort der Eltern; kein Standard-Passwort.
//! - Sitzungs-Cookie `HttpOnly; SameSite=Strict`; jede Änderung braucht zusätzlich das CSRF-Token der Sitzung.
//! - Nur Aufrufe an die Box selbst (IP-Adresse, `*.local`, Name der Box): schützt vor DNS-Rebinding.
//! - Jede Eingabe wird geprüft (Länge, Zeichen, Art der Adresse), Anfragen sind klein begrenzt.
//! - Strenge Content-Security-Policy: nur eigene Skripte und Stile, keine fremden Seiten im Rahmen.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;

use crate::auth::{self, Auth, LoginError};
use crate::bt::{self, Bt};
use crate::config::{Config, ParentSettings};
use crate::media::{CATEGORIES, MediaItem, MediaList, Source};
use crate::net::{self, Net};
use crate::remote::{PlaytimeCmd, Remote, Shared};
use crate::state::{self, State as BoxState};

mod backup;
mod bilder;
pub(crate) mod entwickler;
#[cfg(feature = "poweruser")]
mod poweruser;
mod folgen;
mod mehr;
mod suche;
mod tls;

const COOKIE: &str = "zepobox";
/// Mit „Nur sichere Verbindung“: Dieses Cookie schickt der Browser nie unverschlüsselt
const COOKIE_SECURE: &str = "__Host-zepobox";
const COOKIE_WEG: &str = "zepobox=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0";
const COOKIE_SECURE_WEG: &str = "__Host-zepobox=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0";
const SESSION_MAX_AGE: u64 = 180 * 86400;
const MAX_ITEMS: usize = 2000;
pub const REPO: &str = "fetredlwl/ZePoBox";

pub struct Web {
    pub auth: Auth,
    pub shared: Shared,
    pub remote: UnboundedSender<Remote>,
    pub config: Config,
    pub net: Net,
    pub bt: Bt,
    pub http: reqwest::Client,
    /// Nur eine Änderung der Medienliste zur Zeit
    pub media_lock: Arc<tokio::sync::Mutex<()>>,
    /// Suche am Display: Vorrat, Wünsche, Playlists des Kindes
    pub suche: Arc<crate::suche::Suche>,
    pub ha: Arc<crate::ha::Ha>,
    pub https: Arc<crate::https::Https>,
}

type Ctx = State<Arc<Web>>;

// ---------- Antworten ----------

fn fail(status: StatusCode, text: &str) -> Response {
    (status, Json(json!({ "error": text }))).into_response()
}

fn bad(text: &str) -> Response {
    fail(StatusCode::BAD_REQUEST, text)
}

fn ok() -> Response {
    Json(json!({ "ok": true })).into_response()
}

fn internal(e: impl std::fmt::Display) -> Response {
    log::warn!("Eltern-App: {e}");
    crate::diagnose::seite_fehler(crate::diagnose::ereignis::Stelle::Server, None);
    fail(StatusCode::INTERNAL_SERVER_ERROR, "Das hat nicht geklappt.")
}

/// Die Karte nimmt nichts an: sagen, was nun gilt
fn nicht_gespeichert(e: impl std::fmt::Display, text: &str) -> Response {
    internal(e);
    fail(StatusCode::INTERNAL_SERVER_ERROR, text)
}

const NICHT_ABGEMELDET: &str = "Abgemeldet, aber nicht gespeichert. Nach einem Neustart könnten die Geräte wieder angemeldet sein. Vielleicht ist die Speicherkarte voll oder defekt.";

// ---------- Anmeldung ----------

/// Alle Sitzungs-Cookies der Anfrage (nach dem Umschalten auf „Nur sichere Verbindung“ können es zwei sein)
fn cookie_tokens(headers: &HeaderMap) -> impl Iterator<Item = String> {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).filter_map(|part| {
        let (name, value) = part.trim().split_once('=')?;
        ((name == COOKIE || name == COOKIE_SECURE) && value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())).then(|| value.to_string())
    })
}

/// Die Sitzung dieser Anfrage. Sind es zwei, zählt die Anmeldung der Eltern und nicht der Gast: Wer nach „Nur sichere
/// Verbindung“ kurz über http da war, hat dort eine Gast-Sitzung bekommen
fn session_token(web: &Web, headers: &HeaderMap) -> Option<String> {
    let gueltig = || cookie_tokens(headers).filter(|t| web.auth.check(t));
    gueltig().find(|t| web.auth.angemeldet(t)).or_else(|| gueltig().next())
}

/// Angemeldet? Bei Änderungen (`write`) muss auch das CSRF-Token stimmen.
fn guard(web: &Web, headers: &HeaderMap, write: bool) -> Result<String, Response> {
    let Some(token) = session_token(web, headers) else {
        return Err(fail(StatusCode::UNAUTHORIZED, "Bitte anmelden."));
    };
    if write {
        let sent = headers.get("x-csrf").and_then(|v| v.to_str().ok()).unwrap_or_default();
        if !auth::same(sent, &auth::csrf_of(&token)) {
            return Err(fail(StatusCode::FORBIDDEN, "Bitte die Seite neu laden."));
        }
    }
    Ok(token)
}

/// Heikles, womit ein Besucher die Eltern aussperren oder die Box verstellen könnte (Passwort, Zugänge, Backup, Updates,
/// Zurücksetzen): nur mit Anmeldung, auch wenn „Anmeldung verlangen“ aus ist
fn guard_eltern(web: &Web, headers: &HeaderMap) -> Result<String, Response> {
    guard_eltern_weil(web, headers, "Dafür musst du dich anmelden. So kann das niemand sonst im Heimnetz ändern.")
}

fn guard_eltern_weil(web: &Web, headers: &HeaderMap, text: &str) -> Result<String, Response> {
    let token = guard(web, headers, true)?;
    if web.auth.angemeldet(&token) {
        return Ok(token);
    }
    Err((StatusCode::FORBIDDEN, Json(json!({ "error": text, "anmelden": true }))).into_response())
}

fn session_cookie(token: &str, secure: bool) -> HeaderValue {
    let (name, flag) = if secure { (COOKIE_SECURE, " Secure;") } else { (COOKIE, "") };
    HeaderValue::from_str(&format!("{name}={token}; Path=/;{flag} HttpOnly; SameSite=Strict; Max-Age={SESSION_MAX_AGE}")).expect("Cookie")
}

/// Sitzungs-Cookies löschen
fn clear_cookies(res: &mut Response) {
    for weg in [COOKIE_WEG, COOKIE_SECURE_WEG] {
        res.headers_mut().append(header::SET_COOKIE, HeaderValue::from_static(weg));
    }
}

/// Das Cookie, das zu „Nur sichere Verbindung“ passt, und das andere weg: So bleibt angemeldet, wer umschaltet. Nur für
/// Anfragen über https, über http darf der Browser das sichere nicht anfassen
fn cookie_tauschen(res: &mut Response, token: &str, only: bool) {
    let weg = if only { COOKIE_WEG } else { COOKIE_SECURE_WEG };
    res.headers_mut().insert(header::SET_COOKIE, session_cookie(token, only));
    res.headers_mut().append(header::SET_COOKIE, HeaderValue::from_static(weg));
}

/// Schickt dieses Gerät noch das Cookie von „Nur sichere Verbindung“?
fn sicheres_cookie(headers: &HeaderMap) -> bool {
    let teile = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';'));
    teile.filter_map(|t| t.trim().split_once('=')).any(|(name, _)| name == COOKIE_SECURE)
}

fn logged_in(token: String, web: &Web, headers: &HeaderMap) -> Response {
    let agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or_default();
    web.auth.set_device(&token, agent);
    let body = Json(json!({ "ok": true, "csrf": auth::csrf_of(&token), "hasPassword": web.auth.has_password() }));
    let mut res = body.into_response();
    res.headers_mut().insert(header::SET_COOKIE, session_cookie(&token, web.https.only()));
    res
}

async fn session(State(web): Ctx, headers: HeaderMap) -> Response {
    match session_token(&web, &headers) {
        Some(token) => {
            let mut res = Json(json!({ "loggedIn": true, "guest": !web.auth.angemeldet(&token), "csrf": auth::csrf_of(&token), "hasPassword": web.auth.has_password() })).into_response();
            // „Nur sichere Verbindung“ ist an: das bisherige Cookie gegen eines tauschen, das nur verschlüsselt mitgeht.
            // Wieder aus: zurücktauschen, sonst wären die Eltern über http nicht mehr angemeldet
            if web.https.only() || sicheres_cookie(&headers) {
                cookie_tauschen(&mut res, &token, web.https.only());
            }
            res
        }
        // („Anmeldung verlangen“ ist aus: jeder im Heimnetz bekommt eine Sitzung)
        None => match web.auth.guest() {
            Some(token) => {
                let body = json!({ "loggedIn": true, "guest": true, "csrf": auth::csrf_of(&token), "hasPassword": web.auth.has_password() });
                let mut res = Json(body).into_response();
                res.headers_mut().insert(header::SET_COOKIE, session_cookie(&token, web.https.only()));
                res
            }
            None => Json(json!({ "loggedIn": false, "hasPassword": web.auth.has_password(), "beschaedigt": crate::schaden::offen(&web.config).iter().any(|x| x == "anmeldung") })).into_response(),
        },
    }
}

#[derive(Deserialize)]
struct LinkBody {
    token: String,
}

async fn login_link(State(web): Ctx, headers: HeaderMap, Json(b): Json<LinkBody>) -> Response {
    if b.token.len() != 64 {
        return fail(StatusCode::UNAUTHORIZED, "Der Link ist abgelaufen.");
    }
    match web.auth.redeem(&b.token) {
        Some(token) => {
            let _ = web.remote.send(Remote::LinkUsed);
            logged_in(token, &web, &headers)
        }
        None => fail(StatusCode::UNAUTHORIZED, "Der Link ist abgelaufen. Am Display einen neuen QR-Code öffnen."),
    }
}

#[derive(Deserialize)]
struct CodeBody {
    code: String,
}

/// Anmelden mit dem Code vom Display (Handy ohne QR-Scanner)
async fn login_code(State(web): Ctx, headers: HeaderMap, Json(b): Json<CodeBody>) -> Response {
    if b.code.len() > 20 {
        return fail(StatusCode::UNAUTHORIZED, "Der Code stimmt nicht.");
    }
    match web.auth.login_code(&b.code) {
        Ok(token) => {
            let _ = web.remote.send(Remote::LinkUsed);
            logged_in(token, &web, &headers)
        }
        Err(LoginError::Wait(s)) => fail(StatusCode::TOO_MANY_REQUESTS, &format!("Zu viele Versuche. Bitte {s} Sekunden warten.")),
        Err(_) => fail(StatusCode::UNAUTHORIZED, "Der Code stimmt nicht oder ist abgelaufen. Am Display steht der aktuelle."),
    }
}

#[derive(Deserialize)]
struct PasswordBody {
    password: String,
}

async fn login_password(State(web): Ctx, headers: HeaderMap, Json(b): Json<PasswordBody>) -> Response {
    if b.password.len() > 200 {
        return fail(StatusCode::UNAUTHORIZED, "Das Passwort stimmt nicht.");
    }
    let auth = web.auth.clone();
    let dran = auth.dran().await;
    let result = tokio::task::spawn_blocking(move || {
        // (bis zum Ende der Prüfung, auch wenn der Browser die Verbindung vorher trennt)
        let _dran = dran;
        auth.login(&b.password)
    })
    .await;
    match result {
        Ok(Ok(token)) => logged_in(token, &web, &headers),
        Ok(Err(LoginError::Wrong)) => fail(StatusCode::UNAUTHORIZED, "Das Passwort stimmt nicht."),
        Ok(Err(LoginError::NoPassword)) => fail(StatusCode::UNAUTHORIZED, "Es gibt noch kein Passwort. Bitte über den QR-Code am Display anmelden."),
        Ok(Err(LoginError::Wait(s))) => fail(StatusCode::TOO_MANY_REQUESTS, &format!("Zu viele Versuche. Bitte {s} Sekunden warten.")),
        Err(e) => internal(e),
    }
}

async fn logout(State(web): Ctx, headers: HeaderMap) -> Response {
    let token = match guard(&web, &headers, true) {
        Ok(t) => t,
        Err(r) => return r,
    };
    web.auth.logout(&token);
    let mut res = ok();
    clear_cookies(&mut res);
    res
}

async fn set_password(State(web): Ctx, headers: HeaderMap, Json(b): Json<PasswordBody>) -> Response {
    let token = match guard_eltern_weil(&web, &headers, "Dafür musst du dich anmelden. So kann niemand sonst im Heimnetz das Passwort ändern.") {
        Ok(t) => t,
        Err(r) => return r,
    };
    let auth = web.auth.clone();
    let weiter = match (web.auth.has_password(), b.password.is_empty()) {
        (true, false) => "Nicht gespeichert. Es gilt weiter das bisherige Passwort. Vielleicht ist die Speicherkarte voll oder defekt.",
        (true, true) => "Nicht gespeichert. Das Passwort gilt weiter. Vielleicht ist die Speicherkarte voll oder defekt.",
        (false, _) => "Nicht gespeichert. Die Box hat weiter kein Passwort. Vielleicht ist die Speicherkarte voll oder defekt.",
    };
    let dran = auth.dran().await;
    let gesetzt = tokio::task::spawn_blocking(move || {
        let _dran = dran;
        auth.set_password(&b.password, &token)
    });
    match gesetzt.await {
        Ok(Ok(())) => ok(),
        Ok(Err(e)) if e.is::<auth::NichtGespeichert>() => nicht_gespeichert(e, weiter),
        Ok(Err(e)) => bad(&e.to_string()),
        Err(e) => internal(e),
    }
}

async fn logout_others(State(web): Ctx, headers: HeaderMap) -> Response {
    match guard_eltern(&web, &headers) {
        Ok(token) => match web.auth.logout_others(&token) {
            Ok(()) => ok(),
            Err(e) => nicht_gespeichert(e, NICHT_ABGEMELDET),
        },
        Err(r) => r,
    }
}

// ---------- Zustand und Steuerung ----------

async fn get_state(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let snapshot = web.shared.read().map(|s| s.clone()).unwrap_or_default();
    let mut state = serde_json::to_value(&snapshot).unwrap_or_default();
    state["wishes_open"] = json!(web.suche.open_wishes());
    state["tls_warning"] = json!(web.https.warning());
    state["nicht_gespeichert"] = json!(web.suche.ungespeichert().iter().map(|g| json!({ "was": g, "text": g.text() })).collect::<Vec<_>>());
    state["schaden"] = json!(crate::schaden::offen(&web.config));
    // (nur wenn die Eltern etwas tun müssen)
    state["spotify_blocked_until"] = json!(crate::spotify_api::gesperrt_bis().unwrap_or(0));
    state["spotify_pausen"] = pausen();
    state["spotify_login"] = json!(crate::spotify_konto::load(&web.config.spotify.konto_file).map(|k| crate::spotify_konto::anmeldung(&k, crate::spotify_konto::jetzt())).filter(|a| a.state != "ok"));
    Json(state).into_response()
}

#[derive(Deserialize)]
struct SchadenBody {
    was: String,
}

/// Der Hinweis auf eine beschädigte Datei oder auf nicht Gespeichertes ist angetippt: nicht mehr zeigen
async fn schaden_gesehen(State(web): Ctx, headers: HeaderMap, Json(b): Json<SchadenBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if web.suche.hinweis_gesehen(&b.was) {
        return ok();
    }
    match crate::schaden::gesehen(&web.config, &b.was) {
        Ok(()) => ok(),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize)]
struct ControlBody {
    action: String,
    #[serde(default)]
    value: Option<i64>,
    #[serde(default)]
    id: Option<String>,
}

async fn control(State(web): Ctx, headers: HeaderMap, Json(b): Json<ControlBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let cmd = match b.action.as_str() {
        "toggle" => Remote::TogglePlay,
        "stop" => Remote::Stop,
        "next" => Remote::Next,
        "prev" => Remote::Prev,
        "volume" => Remote::Volume(b.value.unwrap_or(0).clamp(0, 100) as u8),
        "sleep" => Remote::Sleep(b.value.unwrap_or(0).clamp(0, 600) as u32),
        "play" => match b.id {
            Some(id) if valid_id(&id) => {
                // mit Antwort: die Seite meldet nur „Läuft auf der Box“, wenn wirklich etwas startet
                let (tx, rx) = tokio::sync::oneshot::channel();
                if web.remote.send(Remote::PlayAnswer(id, tx)).is_err() {
                    return internal("Kern antwortet nicht");
                }
                return match tokio::time::timeout(Duration::from_secs(5), rx).await {
                    Ok(Ok(Ok(()))) => ok(),
                    Ok(Ok(Err(e))) => fail(StatusCode::CONFLICT, &e),
                    _ => internal("Kern antwortet nicht"),
                };
            }
            _ => return bad("Unbekannter Eintrag"),
        },
        "reboot" => Remote::Power(true),
        "poweroff" => Remote::Power(false),
        "restart_spotify" => Remote::RestartSpotify(crate::diagnose::ereignis::Neustart::Eltern),
        "restart_app" => Remote::RestartApp,
        _ => return bad("Unbekannter Befehl"),
    };
    let _ = web.remote.send(cmd);
    ok()
}

// ---------- Medienliste ----------

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn is_web_url(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && url.len() <= 2000
        && reqwest::Url::parse(url).is_ok_and(|u| u.host_str().is_some_and(|h| !h.is_empty()))
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Spotify-Adresse `spotify:album:…` (album, playlist, track, episode, show, artist)
pub fn valid_spotify_uri(uri: &str) -> bool {
    if uri.starts_with("spotify:search:") {
        return Source::Spotify { uri: uri.to_string() }.search_term().is_some();
    }
    let parts: Vec<&str> = uri.split(':').collect();
    parts.len() == 3
        && parts[0] == "spotify"
        && ["album", "playlist", "track", "episode", "show", "artist"].contains(&parts[1])
        && (1..=64).contains(&parts[2].len())
        && parts[2].bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Ein Pfad zu einer Beispieldatei (nur am PC, für die erfundenen Beispiele)
pub fn is_local_example(path: &str) -> bool {
    !path.is_empty() && !path.starts_with('/') && !path.starts_with('\\') && !path.contains("..") && !path.contains(':')
}

/// Prüft einen Eintrag, wie er von der Eltern-App kommt
pub fn check_item(item: &MediaItem, allow_local: bool) -> Result<(), String> {
    let text_ok = |t: &str, max: usize| t.chars().count() <= max && !t.chars().any(char::is_control);
    if !valid_id(&item.id) {
        return Err("Ungültige Nummer".into());
    }
    if item.title.trim().is_empty() || !text_ok(&item.title, 200) {
        return Err("Bitte einen Namen eingeben (höchstens 200 Zeichen).".into());
    }
    if !text_ok(&item.artist, 200) {
        return Err("Der Künstler ist zu lang.".into());
    }
    if !CATEGORIES.contains(&item.category.as_str()) {
        return Err("Unbekannte Kategorie".into());
    }
    if !item.sync.is_empty() && item.sync != crate::spotify_sync::MARK {
        return Err("Unbekannte Herkunft".into());
    }
    if item.kid.as_ref().is_some_and(|k| !text_ok(&k.pool, 64)) {
        return Err("Unbekannte Herkunft".into());
    }
    let local = |p: &str| allow_local && is_local_example(p);
    let own = |c: &str| crate::covers::own_name(c).is_some();
    if !item.cover.is_empty() && !is_web_url(&item.cover) && !local(&item.cover) && !own(&item.cover) {
        return Err("Das Cover muss eine Internet-Adresse sein (https://…).".into());
    }
    if !item.options.artist_cover.is_empty() && !is_web_url(&item.options.artist_cover) && !local(&item.options.artist_cover) && !own(&item.options.artist_cover) {
        return Err("Das Bild des Künstlers muss eine Internet-Adresse sein (https://…).".into());
    }
    if !item.options.valid() {
        return Err(format!("Die Auswahl der Folgen von „{}“ passt nicht.", item.title));
    }
    if !check_source(&item.source, allow_local) {
        return Err(format!("Die Quelle von „{}“ passt nicht.", item.title));
    }
    Ok(())
}

/// Nur Quellen, die es geben kann (keine Dateien der Box)
fn check_source(source: &Source, allow_local: bool) -> bool {
    match source {
        Source::Spotify { uri } => valid_spotify_uri(uri),
        Source::Podcast { feed } => is_web_url(feed) || (allow_local && is_local_example(feed)),
        Source::Ard { show } => (1..=64).contains(&show.len()) && show.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        Source::Radio { stream } => is_web_url(stream),
    }
}

pub fn check_media(list: &MediaList, allow_local: bool) -> Result<(), String> {
    if list.items.len() > MAX_ITEMS {
        return Err(format!("Höchstens {MAX_ITEMS} Einträge"));
    }
    let mut ids = std::collections::HashSet::new();
    for item in &list.items {
        check_item(item, allow_local)?;
        if !ids.insert(item.id.as_str()) {
            return Err("Ein Eintrag steht doppelt in der Liste.".into());
        }
    }
    Ok(())
}

/// Stand der Medienliste: ändert sich mit jedem Speichern (auch durch den Spotify-Abgleich)
fn media_version(path: &std::path::Path) -> String {
    let text = std::fs::read(path).unwrap_or_default();
    format!("{:016x}", crate::episodes::fnv1a(&String::from_utf8_lossy(&text)))
}

async fn get_media(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let path = web.config.media_file();
    match MediaList::load(&path) {
        Ok(list) => Json(json!({ "items": list.items, "version": media_version(&path) })).into_response(),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize)]
struct PutMediaBody {
    #[serde(default)]
    items: Vec<MediaItem>,
    /// Stand, auf dem die Änderung beruht: passt er nicht mehr, hat inzwischen jemand anderes gespeichert
    #[serde(default)]
    version: Option<String>,
}

async fn put_media(State(web): Ctx, headers: HeaderMap, Json(b): Json<PutMediaBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let list = MediaList { items: b.items, ..MediaList::default() };
    if let Err(e) = check_media(&list, web.config.simulate) {
        return bad(&e);
    }
    let _lock = web.media_lock.lock().await;
    let _schreibt = crate::diagnose::startseite::Schreibt::neu(&web.config, crate::diagnose::ereignis::Ausloeser::ElternApp);
    let path = web.config.media_file();
    if b.version.is_some_and(|v| v != media_version(&path)) {
        return fail(StatusCode::CONFLICT, "Die Bibliothek hat sich gerade geändert (neu von Spotify). Bitte noch einmal versuchen.");
    }
    let offline = |l: &MediaList| l.items.iter().filter(|i| i.source.has_episodes()).map(|i| (i.source.ident(), i.options.offline, i.options.pick.clone())).collect::<Vec<_>>();
    let before = MediaList::load(&path).map(|l| offline(&l)).unwrap_or_default();
    let text = match serde_json::to_vec_pretty(&list) {
        Ok(t) => t,
        Err(e) => return internal(e),
    };
    if let Err(e) = state::write_atomic(&path, &text) {
        return internal(e);
    }
    mehr::sweep_covers(&web.config.own_cover_dir(), &list);
    if before != offline(&list) {
        web.suche.offline.abgleichen();
    }
    let _ = web.remote.send(Remote::Reload);
    Json(json!({ "ok": true, "version": media_version(&path) })).into_response()
}

#[derive(Deserialize)]
struct ResolveBody {
    #[serde(default)]
    link: String,
    /// Statt eines Links: fester Suchbegriff für eine Kachel „Spotify-Suche“
    #[serde(default)]
    query: String,
}

/// Was steckt hinter einem eingefügten Link? Vorschlag für einen neuen Eintrag.
async fn resolve(State(web): Ctx, headers: HeaderMap, Json(b): Json<ResolveBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let link = b.link.trim();
    let found = if b.query.trim().is_empty() { resolve_link(&web, link).await } else { resolve_query(&web, &b.query).await };
    match found {
        Ok(v) => Json(v).into_response(),
        Err(e) => bad(&e),
    }
}

#[derive(Deserialize)]
struct SearchBody {
    kind: crate::search::Kind,
    q: String,
    /// Nur Inhalte für Kinder (Vorgabe, wie in der MuPiBox)
    #[serde(default = "yes")]
    kids: bool,
    /// Nur bei Spotify: `artist`, `album`, `playlist`, `show` oder `track` (leer: alles)
    #[serde(default)]
    only: String,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct SuggestBody {
    kind: crate::search::Kind,
}

/// Vorschläge für Kinder, ohne Suchbegriff (Bibliothek › Hinzufügen › Podcast bzw. Radio)
async fn suggest_media(State(web): Ctx, headers: HeaderMap, Json(b): Json<SuggestBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    match crate::search::suggestions(&web.http, b.kind).await {
        Ok(hits) => Json(json!({ "hits": hits })).into_response(),
        Err(e) => bad(&e),
    }
}

/// Podcasts, ARD-Sendungen und Radiosender suchen (Bibliothek › Hinzufügen)
async fn search_media(State(web): Ctx, headers: HeaderMap, Json(b): Json<SearchBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if b.kind == crate::search::Kind::Spotify {
        let Some(keys) = crate::spotify_search::load(&web.config.spotify.search_file) else {
            return bad("Die Spotify-Suche ist noch nicht eingerichtet.");
        };
        let term = crate::search::clean(&b.q, 100);
        if term.chars().count() < 2 {
            return bad("Bitte mindestens zwei Buchstaben eingeben.");
        }
        return match crate::spotify_search::search(&web.http, &keys, &term, &b.only).await {
            Ok(found) => Json(found).into_response(),
            Err(e) => bad(&e),
        };
    }
    match crate::search::search(&web.http, b.kind, &b.q, b.kids).await {
        Ok(hits) => Json(json!({ "hits": hits })).into_response(),
        Err(e) => bad(&e),
    }
}

/// Spotify-Link oder -Adresse → `spotify:art:id`
pub fn spotify_uri_from(link: &str) -> Option<String> {
    if valid_spotify_uri(link) {
        return Some(link.to_string());
    }
    let url = reqwest::Url::parse(link).ok()?;
    if url.host_str()? != "open.spotify.com" {
        return None;
    }
    let parts: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty() && !s.starts_with("intl-")).collect();
    let uri = format!("spotify:{}:{}", parts.first()?, parts.get(1)?);
    valid_spotify_uri(&uri).then_some(uri)
}

/// ARD-Audiothek-Link → Nummer der Sendung (`…/sendung/name/12345678/`)
/// Sendung hinter einem Link von ARD Sounds (früher ARD Audiothek): Sendungsnummer oder Kennung „urn:ard:show:…“.
/// Nur diese beiden Adressen und ihre Unterdomains (nicht etwa „xardaudiothek.de“).
pub fn ard_show_from(link: &str) -> Option<String> {
    let url = reqwest::Url::parse(link.trim()).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    if url.scheme() != "https" || !["ardaudiothek.de", "ardsounds.de"].iter().any(|d| host == *d || host.ends_with(&format!(".{d}"))) {
        return None;
    }
    let parts: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    let at = parts.iter().position(|p| *p == "sendung")?;
    let id = parts.get(at + 2).or(parts.get(at + 1))?;
    let id = id.replace("%3A", ":").replace("%3a", ":");
    if crate::episodes::ard_urn(&id) {
        return Some(id);
    }
    (id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then_some(id)
}

/// Kachel „Spotify-Suche“: Gibt es zu dem Suchbegriff überhaupt Alben?
async fn resolve_query(web: &Web, query: &str) -> Result<Value, String> {
    let uri = Source::search_uri(query).ok_or("Bitte einen Suchbegriff mit 2 bis 200 Zeichen eingeben.")?;
    let keys = crate::spotify_search::load(&web.config.spotify.search_file).ok_or("Die Spotify-Suche ist noch nicht eingerichtet (Einstellungen › Spotify).")?;
    let source = Source::Spotify { uri };
    let woher = crate::kuenstler::Woher::von(&source).ok_or("Der Suchbegriff passt nicht.")?;
    let liste = crate::kuenstler::oeffnen(&web.http, &keys, &web.config.cache_dir, &woher).await.map_err(|e| e.text())?;
    let alben = &liste.alben;
    if alben.is_empty() {
        return Err("Zu diesem Suchbegriff findet Spotify keine Alben.".into());
    }
    Ok(json!({ "source": source, "count": liste.gesamt.min(crate::kuenstler::MAX_TREFFER), "cover": alben.iter().map(|a| a.cover.as_str()).find(|c| !c.is_empty()).unwrap_or_default() }))
}

async fn resolve_link(web: &Web, link: &str) -> Result<Value, String> {
    if let Some(uri) = spotify_uri_from(link) {
        let kind = uri.split(':').nth(1).unwrap_or_default().to_string();
        let page = format!("https://open.spotify.com/{}/{}", kind, uri.rsplit(':').next().unwrap_or_default());
        let info: Value = async { web.http.get("https://open.spotify.com/oembed").query(&[("url", page.as_str())]).send().await?.json().await }
            .await
            .unwrap_or(Value::Null);
        let category = if ["playlist", "track", "artist"].contains(&kind.as_str()) { "music" } else { "audiobook" };
        return Ok(json!({
            "title": info["title"].as_str().unwrap_or(""),
            "cover": info["thumbnail_url"].as_str().unwrap_or(""),
            "category": category,
            "source": { "kind": "spotify", "uri": uri },
        }));
    }
    if let Some(show) = ard_show_from(link) {
        let show = if crate::episodes::ard_urn(&show) {
            crate::episodes::ard_id_from_urn(&web.http, &show).await.map_err(|_| "Diese Sendung kennt ARD Sounds nicht.".to_string())?
        } else {
            show
        };
        let found = crate::episodes::load_ard(&web.http, &show, &web.config.cache_dir).await.map_err(|_| "Diese ARD-Sendung lässt sich nicht laden.".to_string())?;
        let cover = if found.image.starts_with("https://") { found.image.clone() } else { String::new() };
        return Ok(json!({ "title": found.title, "cover": cover, "category": "other", "source": { "kind": "ard", "show": show } }));
    }
    if !is_web_url(link) {
        return Err("Bitte einen Link einfügen (Spotify, ARD Sounds (früher Audiothek), Podcast-Feed oder Radio-Stream).".into());
    }
    // Podcast-Feed oder Radio-Stream? Nur die Kopfzeilen lesen (ein Stream endet nie)
    let res = web.http.get(link).timeout(Duration::from_secs(10)).send().await.map_err(|_| "Der Link ist nicht erreichbar.".to_string())?;
    let ctype = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_lowercase();
    let host = res.url().host_str().unwrap_or_default().to_string();
    let audio = ctype.starts_with("audio/") || ctype.contains("mpegurl") || ctype.contains("scpls") || ctype.contains("ogg");
    drop(res);
    if audio {
        return Ok(json!({ "title": host, "cover": "", "category": "other", "source": { "kind": "radio", "stream": link } }));
    }
    let show = crate::episodes::load_podcast(&web.http, link, &web.config.cache_dir)
        .await
        .map_err(|_| "Das ist weder ein Podcast-Feed noch ein Radio-Stream.".to_string())?;
    Ok(json!({ "title": show.title, "cover": show.image, "category": "other", "source": { "kind": "podcast", "feed": link } }))
}

// ---------- Einstellungen ----------

async fn get_settings(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let mut config = web.config.clone();
    config.apply_parent_settings();
    Json(ParentSettings::from_config(&config)).into_response()
}

/// Nur die geänderten Felder kommen an und werden unter einer Sperre in den aktuellen Stand eingearbeitet: Zwei
/// Handys, die gleichzeitig verschiedene Seiten offen haben, überschreiben sich so nichts.
async fn put_settings(State(web): Ctx, headers: HeaderMap, Json(change): Json<Value>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if !change.is_object() {
        return bad("Ungültige Einstellungen");
    }
    let s = {
        let _sperre = EINSTELLUNGEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut config = web.config.clone();
        config.apply_parent_settings();
        let mut stand = serde_json::to_value(ParentSettings::from_config(&config)).unwrap_or_default();
        einarbeiten(&mut stand, change);
        let s = match serde_json::from_value::<ParentSettings>(stand) {
            Ok(s) => s.clamped(),
            Err(e) => {
                log::info!("Einstellungen: {e}");
                return bad("Ungültige Einstellungen");
            }
        };
        let text = serde_json::to_vec_pretty(&s).unwrap_or_default();
        if let Err(e) = state::write_atomic(&web.config.parent_settings_file(), &text) {
            return internal(e);
        }
        s
    };
    crate::diagnose::senden_einstellen(s.diagnose_senden);
    let _ = web.remote.send(Remote::Reload);
    Json(s).into_response()
}

/// Änderung in einen JSON-Stand einarbeiten: Objekte Feld für Feld, alles andere (Zahlen, Listen, null) ersetzt
pub(super) fn einarbeiten(stand: &mut Value, change: Value) {
    match (stand, change) {
        (Value::Object(stand), Value::Object(change)) => {
            for (k, v) in change {
                einarbeiten(stand.entry(k).or_insert(Value::Null), v);
            }
        }
        // Einzelne Stellen einer Liste ({"1": 33}: der Dienstag), damit zwei Handys verschiedene Tage ändern können
        (Value::Array(stand), Value::Object(change)) if change.keys().all(|k| k.parse::<usize>().is_ok_and(|i| i < stand.len())) => {
            for (k, v) in change {
                if let Ok(i) = k.parse::<usize>() {
                    einarbeiten(&mut stand[i], v);
                }
            }
        }
        (stand, change) => *stand = change,
    }
}

/// Eine Sperre für alle, die die Einstellungen der Eltern (eine Datei) lesen, ändern und schreiben
pub(super) static EINSTELLUNGEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Diagnose: Ampel, Befunde der letzten 7 Tage, Einstellung „Fehlerberichte senden“
async fn get_diagnose(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let mut config = web.config.clone();
    config.apply_parent_settings();
    let v = tokio::task::spawn_blocking(move || crate::diagnose::uebersicht(&config)).await.unwrap_or_default();
    Json(v).into_response()
}

/// Eltern melden ein akutes Problem: Diagnose einmal sofort senden (auch wenn das automatische Senden aus ist)
async fn post_diagnose_senden(State(web): Ctx, headers: HeaderMap, Json(v): Json<Value>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let Ok(bereich) = serde_json::from_value::<crate::diagnose::ereignis::Bereich>(v["bereich"].clone()) else {
        return bad("Bitte auswählen, wo es hakt.");
    };
    // (am PC und im automatischen Test nie senden: der Empfang bekäme erfundene Berichte)
    if web.config.simulate {
        return fail(StatusCode::SERVICE_UNAVAILABLE, "Am PC (Simulation) sendet die Box keine Berichte.");
    }
    match crate::diagnose::problem_melden(bereich).await {
        Ok(()) => ok(),
        Err(text) => fail(StatusCode::SERVICE_UNAVAILABLE, text),
    }
}

#[derive(Deserialize)]
struct SeiteBody {
    datei: String,
    zeile: u32,
}

/// Programmfehler in der Eltern-App: nur welche Datei und Zeile, nie die Meldung (darin könnte ein Titel stehen)
async fn post_diagnose_seite(State(web): Ctx, headers: HeaderMap, Json(b): Json<SeiteBody>) -> Response {
    use crate::diagnose::ereignis::Stelle;
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let stelle = match b.datei.as_str() {
        "app" => Stelle::App,
        "suche" => Stelle::Suche,
        "mehr" => Stelle::Mehr,
        "https" => Stelle::Https,
        "icons" => Stelle::Icons,
        "bibliothek" => Stelle::Bibliothek,
        _ => Stelle::Sonstige,
    };
    let zeile = Some(b.zeile).filter(|z| (1..100_000).contains(z));
    log::warn!("Eltern-App: Programmfehler in {stelle:?}, Zeile {}", zeile.unwrap_or(0));
    crate::diagnose::seite_fehler(stelle, zeile);
    ok()
}

/// Diagnose-Datei (7 Tage) zum Herunterladen: genau das, was auch gesendet würde (unverschlüsselt)
async fn get_diagnose_datei(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let text = tokio::task::spawn_blocking(crate::diagnose::datei_text).await.unwrap_or_default();
    (
        [
            (header::CONTENT_TYPE, "application/x-ndjson; charset=utf-8"),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"zepobox-diagnose.jsonl\""),
        ],
        text,
    )
        .into_response()
}

/// Die Themes des Displays für die Auswahl (Farben für die Vorschau)
async fn get_themes(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let hex = |c: u32| format!("#{:06X}", c & 0xFF_FFFF);
    let list: Vec<Value> = crate::themes::THEMES
        .iter()
        .map(|t| {
            let c = &t.colors;
            json!({
                "id": t.id, "label": t.label, "light": t.light, "picture": crate::themes::background(t.id).is_some(),
                "bg": hex(c.night), "band": hex(if t.legacy { c.band } else { c.night_2 }), "onBand": hex(c.on_band),
                "card": hex(c.cream), "ink": hex(c.ink), "accent": hex(c.apricot), "btn": hex(c.btn),
            })
        })
        .collect();
    Json(list).into_response()
}

/// Hintergrundbild eines Themes für die Vorschau (nur die eingebauten Bilder)
async fn get_theme_background(State(web): Ctx, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    match crate::themes::background(&id) {
        Some(svg) => ([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "private, max-age=86400")], svg).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct AnnounceBody {
    text: String,
}

/// Durchsage (Startseite › Sofort-Aktionen): die Box sagt einen Text laut, wie die Ansage von Home Assistant
async fn announce(State(web): Ctx, headers: HeaderMap, Json(b): Json<AnnounceBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let text = crate::ha::clean_text(&b.text, 1000, false);
    if text.is_empty() {
        return bad("Bitte einen Text eingeben.");
    }
    if text.chars().count() > 300 {
        return bad("Höchstens 300 Zeichen.");
    }
    let mut config = web.config.clone();
    config.apply_parent_settings();
    if !config.speech.on || !config.speech.parents {
        return fail(StatusCode::CONFLICT, "Durchsagen sind ausgeschaltet (Einstellungen › Ansagen).");
    }
    if crate::sprache::speaking() {
        return fail(StatusCode::CONFLICT, "Die Box spricht gerade. Gleich noch einmal versuchen.");
    }
    if let Err(e) = crate::sprache::prepare(&web.http, &text, web.config.simulate).await {
        return fail(StatusCode::BAD_GATEWAY, e);
    }
    log::info!("Eltern-App: Durchsage ({} Zeichen)", text.chars().count());
    let _ = web.remote.send(Remote::Say(text));
    ok()
}

// ---------- Spotify ----------

/// Soloist-Schlüssel: 8–512 sichtbare Zeichen ohne Leerzeichen (Leerzeichen und Umbrüche vom Kopieren fallen weg)
pub fn clean_key(key: &str) -> Option<String> {
    let key: String = key.chars().filter(|c| !c.is_whitespace()).collect();
    ((8..=512).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())).then_some(key)
}

/// Welche Bereiche bei Spotify gerade einzeln ruhen und bis wann
fn pausen() -> Value {
    crate::spotify_api::pausen().into_iter().map(|(was, bis)| json!({ "was": was, "bis": bis })).collect()
}

async fn get_spotify(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let s = web.shared.read().map(|s| s.clone()).unwrap_or_default();
    let has_key = std::fs::read_to_string(&web.config.spotify.api_key_file).is_ok_and(|k| !k.trim().is_empty());
    let search = crate::spotify_search::load(&web.config.spotify.search_file).is_some();
    let konto = crate::spotify_konto::load(&web.config.spotify.konto_file).map(|k| json!({ "name": k.name, "since": k.verbunden, "login": crate::spotify_konto::anmeldung(&k, crate::spotify_konto::jetzt()) }));
    let (redirect, changed) = tls::redirect(&web, &headers);
    let sync = crate::spotify_sync::SyncSettings::load(&web.config.spotify.sync_file).clamped();
    let list = MediaList::load(&web.config.media_file()).unwrap_or_default();
    let synced = list.items.iter().filter(|i| i.sync == crate::spotify_sync::MARK).count();
    let status = crate::spotify_sync::status();
    let conflicts = if konto.is_some() { crate::spotify_sync::konflikte(&list, &sync, &status.herkunft) } else { Vec::new() };
    Json(json!({
        "state": s.spotify, "detail": s.spotify_detail, "hasKey": has_key, "search": search, "deviceName": s.box_name,
        "konto": konto, "redirect": redirect, "redirectChanged": changed,
        "sync": { "enabled": sync.enabled, "prefix": sync.anfang(&s.box_name), "earlier": sync.frueher, "interval": sync.interval, "abos": sync.abos, "hidden": sync.hidden.len(), "items": synced },
        "status": status, "conflicts": conflicts,
        // (Spotify nimmt bis dahin keine Anfragen an; Sekunden seit 1970, 0: frei)
        "blocked_until": crate::spotify_api::gesperrt_bis().unwrap_or(0),
        // (ruhen nur einzelne Bereiche: welche; leer: alles oder nichts)
        "pausen": pausen(),
        // (wie viele Anfragen es waren und was der jüngsten Pause vorausging: nur Art, Anlass, Anzahl)
        "anfragen": crate::spotify_anfragen::uebersicht(web.suche.freigegebene_kuenstler()),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct KontoStartBody {
    /// Von „Suche am Display“ aus gestartet: danach dorthin zurück
    #[serde(default)]
    suche: bool,
}

/// Spotify-Konto verbinden, Schritt 1: Adresse der Spotify-Seite „Zustimmen“
async fn spotify_konto_start(State(web): Ctx, headers: HeaderMap, Json(b): Json<KontoStartBody>) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    let Some(keys) = crate::spotify_search::load(&web.config.spotify.search_file) else {
        return bad("Zuerst Client ID und Client Secret eintragen (Karte „Suchen“).");
    };
    let scopes = crate::spotify_konto::scopes_for(&web.suche.settings());
    if !web.https.listening() {
        return fail(StatusCode::CONFLICT, "HTTPS läuft auf der Box gerade nicht. Bitte die Box neu starten.");
    }
    match crate::spotify_konto::start(&keys, &tls::redirect(&web, &headers).0, &scopes, if b.suche { "suche" } else { "" }) {
        Ok(url) => Json(json!({ "url": url })).into_response(),
        Err(e) => bad(&e),
    }
}

#[derive(Deserialize)]
struct KontoFinishBody {
    /// Alles nach dem „?“ der Rücksprung-Adresse oder die ganze Adresse
    back: String,
}

/// Spotify-Konto verbinden, Schritt 2: Rückkehr von Spotify
async fn spotify_konto_finish(State(web): Ctx, headers: HeaderMap, Json(b): Json<KontoFinishBody>) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    if b.back.len() > 4096 {
        return bad("Die Adresse ist zu lang.");
    }
    if b.back.contains("error=access_denied") {
        return bad("Bei Spotify wurde „Abbrechen“ gewählt. Das Konto ist nicht verbunden.");
    }
    let Some((code, state)) = crate::spotify_konto::parse_return(&b.back) else {
        return bad("In der Adresse fehlt die Antwort von Spotify. Bitte die ganze Adresse kopieren.");
    };
    let Some(keys) = crate::spotify_search::load(&web.config.spotify.search_file) else {
        return bad("Zuerst Client ID und Client Secret eintragen (Karte „Suchen“).");
    };
    let konto = match crate::spotify_konto::finish(&web.http, &keys, &code, &state).await {
        Ok(k) => k,
        Err(e) => return bad(&e),
    };
    let data = serde_json::to_vec_pretty(&konto).unwrap_or_default();
    if let Err(e) = state::write_private(&web.config.spotify.konto_file, &data) {
        return internal(e);
    }
    log::info!("Spotify-Konto verbunden");
    crate::spotify_sync::trigger();
    Json(json!({ "ok": true, "name": konto.name })).into_response()
}

/// Spotify-Konto trennen (Smart-Sync hört auf; die abgeglichenen Einträge gehen beim nächsten Abgleich)
async fn spotify_konto_end(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    forget_konto(&web);
    // (auch die Kopie der Player-Anmeldung, die beim Erneuern von Soloist gesichert wird)
    crate::soloist::anmeldung_vergessen(&web.config.spotify.soloist_path);
    crate::spotify_sync::trigger();
    ok()
}

fn forget_konto(web: &Web) {
    if std::fs::remove_file(&web.config.spotify.konto_file).is_ok() {
        log::info!("Spotify-Konto getrennt");
    }
    crate::spotify_konto::forget_token();
}

#[derive(Deserialize)]
struct SyncBody {
    enabled: bool,
    prefix: String,
    interval: u32,
}

/// Smart-Sync einstellen
const ABOS_UNLESBAR: &str = "Nicht gespeichert. Die Abos lassen sich gerade nicht lesen. Bitte starte die Box neu.";

async fn set_spotify_sync(State(web): Ctx, headers: HeaderMap, Json(b): Json<SyncBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if b.prefix.trim().chars().count() < 2 {
        return bad("Die Wörter am Anfang brauchen mindestens zwei Zeichen.");
    }
    let _lock = web.media_lock.lock().await;
    let file = &web.config.spotify.sync_file;
    let mut s = match crate::spotify_sync::SyncSettings::lesen(file) {
        Ok(s) => s,
        Err(e) => return nicht_gespeichert(e, ABOS_UNLESBAR),
    };
    s.enabled = b.enabled;
    s = s.clamped();
    s.setze_anfang(&b.prefix, &web.shared.read().map(|s| s.box_name.clone()).unwrap_or_default());
    s.interval = b.interval;
    if let Err(e) = s.clamped().save(file) {
        return internal(e);
    }
    crate::spotify_sync::trigger();
    ok()
}

#[derive(Deserialize)]
struct SyncActionBody {
    action: String,
    #[serde(default)]
    abo: Option<crate::spotify_sync::Abo>,
    /// Bei „adopt“: Spotify-Adresse des Eintrags
    #[serde(default)]
    uri: String,
}

#[derive(Deserialize)]
struct ArtistBody {
    id: String,
    /// Für die Künstler-Kachel: alles, was sie am Display zeigt (auch Singles), mit Cover
    #[serde(default)]
    tile: bool,
    /// Für das Abo: auch Singles und EPs
    #[serde(default)]
    singles: bool,
    /// Beim Suchen: die gemerkten Alben, sonst nur die Seite ab dieser Stelle (jede Seite ist eine Anfrage an Spotify)
    #[serde(default)]
    from: Option<usize>,
}

/// Alben eines Künstlers mit Nummer (Künstler-Abo: Folge von–bis wählen)
async fn spotify_artist(State(web): Ctx, headers: HeaderMap, Json(b): Json<ArtistBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let Some(keys) = crate::spotify_search::load(&web.config.spotify.search_file) else {
        return bad("Zuerst Client ID und Client Secret eintragen (Karte „Suchen“).");
    };
    if let Some(from) = b.from {
        return match crate::kuenstler::seite_ab(&web.http, &keys, &web.config.cache_dir, &b.id, from).await {
            Ok((list, total, complete)) => Json(json!({ "albums": list, "total": total, "complete": complete })).into_response(),
            Err(e) => bad(&e.text()),
        };
    }
    if b.tile {
        return match crate::kuenstler::oeffnen(&web.http, &keys, &web.config.cache_dir, &crate::kuenstler::Woher::Kuenstler(b.id.clone())).await {
            Ok(l) => Json(json!({ "albums": l.alben, "total": l.gesamt, "complete": l.alle })).into_response(),
            Err(e) => bad(&e.text()),
        };
    }
    match crate::spotify_sync::artist_albums(&web.http, &keys, &web.config.cache_dir, &b.id, b.singles).await {
        Ok(Ok(list)) => Json(json!({ "albums": list, "complete": true })).into_response(),
        // (die Nummern stimmen erst, wenn alle da sind)
        Ok(Err((da, gesamt))) => Json(json!({ "albums": [], "complete": false, "loaded": da, "total": gesamt })).into_response(),
        Err(e) => bad(&e),
    }
}

/// Abo in einem anderen Reiter: was der Abgleich von diesem Künstler schon gebracht hat, zieht mit um
fn change_category(path: &std::path::Path, artist: &str, category: &str) {
    let Ok(mut list) = MediaList::load(path) else { return };
    if !CATEGORIES.contains(&category) || artist.is_empty() {
        return;
    }
    for i in list.items.iter_mut().filter(|i| i.sync == crate::spotify_sync::MARK && i.artist == artist) {
        i.category = category.to_string();
    }
    if let Err(e) = serde_json::to_vec_pretty(&list).map_err(std::io::Error::other).and_then(|t| state::write_atomic(path, &t)) {
        log::warn!("Abo in anderem Reiter: {e}");
    }
}

/// Jetzt abgleichen, Künstler abonnieren/abbestellen, Ausgeblendete zurückholen
async fn spotify_sync_action(State(web): Ctx, headers: HeaderMap, Json(b): Json<SyncActionBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let _lock = web.media_lock.lock().await;
    let file = &web.config.spotify.sync_file;
    let mut s = match crate::spotify_sync::SyncSettings::lesen(file) {
        Ok(s) => s,
        Err(e) => return nicht_gespeichert(e, ABOS_UNLESBAR),
    };
    let _schreibt = crate::diagnose::startseite::Schreibt::neu(&web.config, crate::diagnose::ereignis::Ausloeser::ElternApp);
    let mut abo_id = String::new();
    match (b.action.as_str(), b.abo) {
        ("now", _) => {}
        ("unhide", _) => s.hidden.clear(),
        ("adopt", _) => {
            let mut list = match MediaList::load(&web.config.media_file()) {
                Ok(l) => l,
                Err(e) => return internal(e),
            };
            if !crate::spotify_sync::uebergeben(&mut list, &mut s, &b.uri) {
                return bad("Diesen Eintrag gibt es nicht mehr. Bitte die Seite neu laden.");
            }
            if let Err(e) = state::write_atomic(&web.config.media_file(), &serde_json::to_vec_pretty(&list).unwrap_or_default()) {
                return internal(e);
            }
            let _ = web.remote.send(Remote::Reload);
        }
        ("abo", Some(abo)) => {
            abo_id = abo.id.clone();
            if !crate::spotify_sync::valid_spotify_id(&abo.id) {
                return bad("Unbekannter Künstler");
            }
            if crate::spotify_search::load(&web.config.spotify.search_file).is_none() {
                return bad("Zuerst Client ID und Client Secret eintragen (Karte „Suchen“).");
            }
            if abo.to > 0 && abo.to < abo.from {
                return bad("„Bis“ muss größer sein als „von“.");
            }
            let count = s.abos.len();
            match s.abos.iter_mut().find(|a| a.id == abo.id) {
                // (vom Kind geholt bleibt vom Kind geholt)
                Some(a) => {
                    if a.category != abo.category {
                        change_category(&web.config.media_file(), &a.name, &abo.category);
                        let _ = web.remote.send(Remote::Reload);
                    }
                    *a = crate::spotify_sync::Abo { kid: a.kid.take(), ..abo };
                }
                None if count >= 50 => return bad("Höchstens 50 Künstler-Abos"),
                None => s.abos.push(abo),
            }
        }
        ("unabo", Some(abo)) => s.abos.retain(|a| a.id != abo.id),
        _ => return bad("Unbekannte Aktion"),
    }
    if let Err(e) = s.clamped().save(file) {
        return internal(e);
    }
    crate::spotify_sync::trigger();
    if abo_id.is_empty() {
        return ok();
    }
    // (kennt die Box noch nicht alle Alben, wartet „Folge von–bis“; ohne Spotify zu fragen)
    let alle = crate::kuenstler::bekannt(&web.config.cache_dir, &crate::kuenstler::Woher::Kuenstler(abo_id)).is_some_and(|l| l.alle && l.arten);
    Json(json!({ "ok": true, "complete": alle })).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchKeysBody {
    client_id: String,
    client_secret: String,
}

/// Client ID und Secret für die Spotify-Suche: erst bei Spotify ausprobieren, dann speichern.
/// Beide leer: Suche wieder ausschalten
async fn set_spotify_search(State(web): Ctx, headers: HeaderMap, Json(b): Json<SearchKeysBody>) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    let file = &web.config.spotify.search_file;
    if b.client_id.trim().is_empty() && b.client_secret.trim().is_empty() {
        let _ = std::fs::remove_file(file);
        // (der Zugang des Kontos gehört zu diesen Zugangsdaten)
        forget_konto(&web);
        crate::spotify_sync::trigger();
        log::info!("Spotify-Suche ausgeschaltet");
        return ok();
    }
    let Some(client_id) = crate::spotify_search::clean_part(&b.client_id) else {
        return bad("Die Client ID sieht nicht richtig aus. Bitte sie ganz kopieren (32 Zeichen).");
    };
    let Some(client_secret) = crate::spotify_search::clean_part(&b.client_secret) else {
        return bad("Das Client Secret sieht nicht richtig aus. Erst „View client secret“ antippen, dann kopieren.");
    };
    if client_id == client_secret {
        return bad("Client ID und Client Secret sind gleich. Bitte beim zweiten Feld das Secret einfügen.");
    }
    let keys = crate::spotify_search::Keys { client_id, client_secret, redirect_host: tls::redirect_host(&web, &headers) };
    if !web.config.simulate
        && let Err(e) = crate::spotify_search::check(&web.http, &keys).await
    {
        return bad(&e);
    }
    if crate::spotify_search::load(file).is_some_and(|old| old.client_id != keys.client_id) {
        forget_konto(&web);
    }
    let data = serde_json::to_vec_pretty(&keys).unwrap_or_default();
    if let Err(e) = state::write_private(file, &data) {
        return internal(e);
    }
    crate::spotify_search::forget_token();
    log::info!("Spotify-Suche eingerichtet");
    ok()
}

#[derive(Deserialize)]
struct KeyBody {
    key: String,
}

async fn set_spotify_key(State(web): Ctx, headers: HeaderMap, Json(b): Json<KeyBody>) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    let Some(key) = clean_key(&b.key) else {
        return bad("Das sieht nicht wie ein Schlüssel aus. Bitte den ganzen Schlüssel kopieren.");
    };
    if let Err(e) = state::write_private(&web.config.spotify.api_key_file, format!("{key}\n").as_bytes()) {
        return internal(e);
    }
    log::info!("Neuer Soloist-Schlüssel gespeichert");
    let _ = web.remote.send(Remote::RestartSpotify(crate::diagnose::ereignis::Neustart::NeuerSchluessel));
    ok()
}

// ---------- WLAN und Bluetooth ----------

async fn get_wifi(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let status = web.net.status().await;
    let networks = web.net.networks(false).await.unwrap_or_default();
    let (onboard, stick) = web.net.onboard_info().await;
    Json(json!({
        "ssid": status.ssid, "ip": status.ip, "gateway": status.gateway, "host": status.host,
        "onboard": onboard, "stick": stick, "onboardOff": web.config.onboard_wifi_off_file().exists(),
        "networks": networks.iter().map(|n| json!({
            "ssid": n.ssid, "signal": n.signal, "secured": n.secured, "current": n.current, "saved": n.saved,
        })).collect::<Vec<_>>(),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct OnboardBody {
    off: bool,
}

/// Eingebautes WLAN aus- oder einschalten (gilt sofort, bleibt über Neustarts)
async fn set_onboard_wifi(State(web): Ctx, headers: HeaderMap, Json(b): Json<OnboardBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let file = web.config.onboard_wifi_off_file();
    let result = if b.off { std::fs::write(&file, b"aus\n") } else { std::fs::remove_file(&file).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) };
    if let Err(e) = result {
        return internal(e);
    }
    log::info!("Eingebautes WLAN: {}", if b.off { "aus, solange ein Stick steckt" } else { "an" });
    web.net.apply_onboard(b.off).await;
    ok()
}

#[derive(Deserialize)]
struct WifiBody {
    ssid: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    secured: bool,
    #[serde(default)]
    saved: Option<String>,
}

async fn wifi_connect(State(web): Ctx, headers: HeaderMap, Json(b): Json<WifiBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if !net::valid_ssid(&b.ssid) || !net::valid_password(&b.password, b.secured) {
        return bad("Name oder Passwort passen nicht (Passwort: 8 bis 63 Zeichen).");
    }
    if b.saved.as_ref().is_some_and(|s| !net::valid_ssid(s)) {
        return bad("Unbekanntes Netz");
    }
    match web.net.connect(&b.ssid, &b.password, b.secured, b.saved.as_deref()).await {
        Ok(()) => ok(),
        Err(e) => {
            log::warn!("WLAN (Eltern-App): {e:#}");
            bad(&net::connect_error_text(&format!("{e:#}"), &b.ssid, b.secured).replace('\n', " "))
        }
    }
}

#[derive(Deserialize)]
struct NameBody {
    name: String,
}

/// WLAN neu starten (wie im Fork): Die Verbindung ist für einen Moment weg, dann kommt sie von selbst wieder
async fn wifi_restart(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    // (erst antworten: danach ist auch das Handy kurz getrennt)
    let net = web.net.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(1)).await;
        net.restart().await;
    });
    ok()
}

/// WPS wie am Display: Die Box wartet 2 Minuten auf die Taste am Router (das Display zählt herunter)
async fn wifi_wps(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if web.remote.send(Remote::Wps).is_err() {
        return internal("Box antwortet nicht");
    }
    ok()
}

async fn wifi_forget(State(web): Ctx, headers: HeaderMap, Json(b): Json<NameBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if !net::valid_ssid(&b.name) {
        return bad("Unbekanntes Netz");
    }
    match web.net.forget(&b.name).await {
        Ok(()) => ok(),
        Err(e) => internal(e),
    }
}

fn bt_json(s: &bt::BtStatus) -> Value {
    json!({
        // (false: keine Antwort, der Rest ist der letzte bekannte Stand)
        "antwort": s.antwort,
        "powered": s.powered,
        "paired": s.paired.iter().map(|d| json!({ "mac": d.mac, "name": d.name, "connected": d.connected, "battery": d.battery })).collect::<Vec<_>>(),
    })
}

async fn get_bt(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    Json(bt_json(&web.bt.status().await)).into_response()
}

#[derive(Deserialize)]
struct BtBody {
    action: String,
    #[serde(default)]
    mac: String,
}

async fn bt_action(State(web): Ctx, headers: HeaderMap, Json(b): Json<BtBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let needs_mac = ["pair", "remove", "connect", "disconnect"].contains(&b.action.as_str());
    if needs_mac && !bt::valid_mac(&b.mac) {
        return bad("Unbekanntes Gerät");
    }
    let result = match b.action.as_str() {
        "on" => web.bt.set_power(true).await,
        "off" => web.bt.set_power(false).await,
        "scan" => {
            return match web.bt.scan().await {
                Ok(found) => Json(json!({ "found": found.iter().map(|d| json!({ "mac": d.mac, "name": d.name })).collect::<Vec<_>>() })).into_response(),
                Err(e) => internal(e),
            };
        }
        "pair" => web.bt.pair(&b.mac).await.map(|_| ()),
        "remove" => web.bt.remove(&b.mac).await,
        "connect" => web.bt.connect(&b.mac).await,
        "disconnect" => web.bt.disconnect(&b.mac).await,
        _ => return bad("Unbekannter Befehl"),
    };
    match result {
        Ok(()) => Json(bt_json(&web.bt.status().await)).into_response(),
        Err(e) => {
            log::warn!("Bluetooth (Eltern-App): {e:#}");
            bad(if b.action == "pair" { "Koppeln hat nicht geklappt. Blinkt der Kopfhörer?" } else { "Das hat nicht geklappt." })
        }
    }
}

// ---------- System: Über, Updates, Backup, Protokoll ----------

/// Name der installierten Version, wie die Eltern ihn sehen: `dev-0.0.1`, `v1.0`; aus „Entwicklung“ ohne Namen
fn version_name() -> String {
    let w = crate::kanal::installiert();
    if w.name.is_empty() { "Entwicklung".into() } else { w.name }
}

pub fn installed_version() -> String {
    std::fs::read_to_string("/opt/zepobox/VERSION").map(|s| s.trim().to_string()).unwrap_or_else(|_| "Entwicklung".into())
}

/// Von wann die installierte Version ist (Zeitpunkt des Commits, beim Bauen eingesetzt); leer: unbekannt.
/// Steht im Programm selbst: So stimmt es auch, wenn update.sh die vorige Version zurückholt.
pub fn installed_date() -> &'static str {
    option_env!("ZEPOBOX_STAND").unwrap_or_default()
}

/// Eine Version, die auf dieser Box nicht lief (update.sh hat die vorige zurückgeholt); leer: keine
pub fn broken_version() -> String {
    let text = std::fs::read_to_string("/opt/zepobox/VERSION.fehlerhaft").unwrap_or_default();
    text.trim().chars().take(7).filter(char::is_ascii_hexdigit).collect()
}

async fn get_info(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let s = web.shared.read().map(|s| s.clone()).unwrap_or_default();
    let host = rechnername(&web);
    let im_netz = if web.config.simulate { None } else { crate::adresse::im_netz().await };
    Json(json!({
        "name": s.box_name,
        // (gibt es die Adresse im Netz schon, ist die Box unter einer anderen erreichbar; sonst leer)
        "host_im_netz": im_netz.filter(|n| !n.eq_ignore_ascii_case(&host)).unwrap_or_default(),
        "version": version_name(),
        "build": installed_version(),
        "date": installed_date(),
        "host": host,
        "ip": s.ip,
        "ssid": s.ssid,
        "sessions": web.auth.session_count(),
        "storage": crate::system::storage(web.config.simulate).await,
    }))
    .into_response()
}

/// Wie das letzte Update ausging (Wort aus update.sh) und wann (Sekunden der Box; 0 = noch keins)
fn update_result() -> (String, u64) {
    ergebnis_in(std::path::Path::new("/opt/zepobox"))
}

fn ergebnis_in(ordner: &std::path::Path) -> (String, u64) {
    let (datei, version) = (ordner.join("update-ergebnis"), ordner.join("VERSION"));
    let geaendert = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let zeit = geaendert(&datei);
    // Startet die Box mit neuen Boot-Einstellungen neu, fehlt das Wort zum letzten Update. Ist die installierte Version
    // jünger als das Ergebnis, gehört es zu einem früheren: Es gälte sonst als gescheitert, obwohl es gelang
    let veraltet = matches!((geaendert(&version), zeit), (Some(v), Some(z)) if v > z);
    let wort = if veraltet { String::new() } else { std::fs::read_to_string(&datei).unwrap_or_default().trim().to_string() };
    (wort, zeit.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()))
}

#[derive(Deserialize, Default)]
struct UpdateQuery {
    /// Nur nachsehen, ob das laufende Update fertig ist (ohne GitHub zu fragen)
    #[serde(default)]
    stand: Option<String>,
}

async fn get_update(State(web): Ctx, headers: HeaderMap, query: axum::extract::Query<UpdateQuery>) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let installed = installed_version();
    let (ergebnis, ergebnis_zeit) = update_result();
    if query.stand.is_some() {
        return Json(json!({ "installed": installed, "result": ergebnis, "result_time": ergebnis_zeit })).into_response();
    }
    // (im Poweruser-Modus führt das Update zurück; dafür braucht es kein Internet)
    let testmodus = self::entwickler::testmodus();
    let (eigener, nur_stabil) = (crate::kanal::eigener(), crate::kanal::nur_stabil());
    let found = crate::kanal::auf_github(&web.http, crate::kanal::FRISCH).await;
    let reachable = found.is_ok();
    let blocked_until = match found {
        Err(crate::kanal::Fehler::Gebremst(bis)) => bis,
        _ => 0,
    };
    let crate::kanal::Angebot { neueste: kanaele, vorige, neu } = found.unwrap_or_default();
    // (ein Hinweis kommt nur für den Kanal, aus dem die Box ihre Updates bekommt)
    let own = kanaele.iter().find(|v| v.kanal == eigener);
    let published = own.map(|v| v.datum.as_str()).unwrap_or_default();
    let latest = own.map(|v| v.version.as_str()).unwrap_or_default();
    Json(json!({
        "installed": installed,
        "installed_date": if installed_date().is_empty() && installed == latest { published } else { installed_date() },
        "installed_from": crate::kanal::installiert(),
        "channel": eigener,
        "only_stable": nur_stabil,
        "latest": latest,
        "latest_name": own.map(|v| v.name.as_str()).unwrap_or_default(),
        "published": published,
        "available": testmodus || (!latest.is_empty() && latest != installed),
        "testmodus": testmodus,
        "reachable": reachable,
        // (GitHub bremst: Sekunden seit 1970, ab dann geht es wieder; 0: nicht gebremst)
        "blocked_until": blocked_until,
        // (liefen hier schon einmal nicht: die Seite rät dann, auf die nächste zu warten)
        "broken": !latest.is_empty() && broken_version() == latest,
        "broken_version": broken_version(),
        // (von ihr sind die Eltern gerade zurückgegangen: nicht gleich wieder anbieten)
        "left": own.is_some_and(crate::kanal::verlassen),
        "channels": kanaele,
        // (der Rückweg, wenn die installierte nichts taugt; null: keine ältere)
        "previous": vorige,
        // („Was ist neu?“: vor dem Update, was es bringt, danach, was es gebracht hat)
        "news": neu,
        "result": ergebnis,
        "result_time": ergebnis_zeit,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct UpdateBody {
    /// stabil, dev oder tag
    channel: String,
    /// Name der Version darin (v1.0, dev-2026-12-23)
    #[serde(default)]
    name: String,
}

async fn start_update(State(web): Ctx, headers: HeaderMap, Json(b): Json<UpdateBody>) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    let Some(wahl) = crate::kanal::Wahl::lesen(&b.channel, &b.name) else {
        return bad("Diese Version gibt es nicht.");
    };
    // (update.sh wartete sonst stumm auf dieselbe Sperre)
    if crate::system_update::laeuft(&web.config).await {
        return bad("Das System wird gerade aktualisiert. Bitte in ein paar Minuten noch einmal.");
    }
    // (im Poweruser-Modus holt das Update nichts, es führt zurück)
    if !self::entwickler::testmodus() && crate::kanal::nur_stabil() && wahl.kanal != crate::kanal::Kanal::Stabil {
        return bad("Diese Box nimmt nur stabile Versionen.");
    }
    if web.config.simulate {
        log::warn!("Update würde jetzt starten (Ersatz): {wahl:?}");
        let _ = web.remote.send(Remote::Updating);
        return ok();
    }
    match crate::kanal::starten(&web.config.update_wish_file(), &wahl).await {
        Ok(()) => {
            let _ = web.remote.send(Remote::Updating);
            ok()
        }
        Err(e) => internal(e),
    }
}

async fn get_system_update(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    Json(crate::system_update::stand(&web.config).await).into_response()
}

async fn start_system_update(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    if self::entwickler::testmodus() {
        return bad("Im Testmodus wird das Betriebssystem nicht aktualisiert.");
    }
    // (läuft es schon, gibt es nichts anzustoßen)
    if crate::system_update::laeuft(&web.config).await {
        return ok();
    }
    // (die Box startet gleich; läuft ein Update der ZePoBox, direkt danach)
    match crate::system_update::vormerken(&web.config.data_dir) {
        Ok(()) => ok(),
        Err(e) => internal(e),
    }
}

async fn get_backup(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    // (lieber kein Backup als eines ohne Bibliothek)
    let media = match MediaList::load(&web.config.media_file()) {
        Ok(m) => m,
        Err(e) => return internal(e),
    };
    let mut config = web.config.clone();
    config.apply_parent_settings();
    crate::schreiber::abwarten().await;
    let state = BoxState::load(&web.config.state_file());
    let playtime = crate::playtime::Rules::load(&web.config.playtime_file());
    // (Smart-Sync und Künstler-Abos ja, Zugangsdaten nie)
    let sync = crate::spotify_sync::SyncSettings::load(&web.config.spotify.sync_file);
    let body = json!({ "format": "zepobox-backup-1", "media": media, "settings": ParentSettings::from_config(&config), "state": state, "playtime": playtime, "spotifySync": sync, "suche": web.suche.backup(), "covers": mehr::backup_covers(&web.config.own_cover_dir()) });
    let name = format!("zepobox-backup-{}.json", chrono_day());
    (
        [
            (header::CONTENT_TYPE, "application/json".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
        ],
        serde_json::to_string_pretty(&body).unwrap_or_default(),
    )
        .into_response()
}

fn chrono_day() -> String {
    // Tage seit 1970 → Jahr-Monat-Tag (ohne eigene Datums-Bibliothek)
    let days = (state::now_secs() / 86400) as i64;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Kalenderdatum aus Tagen seit 1970-01-01 (Algorithmus von H. Hinnant)
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[derive(Deserialize)]
struct Backup {
    format: String,
    media: MediaList,
    settings: ParentSettings,
    #[serde(default)]
    state: Option<BoxState>,
    #[serde(default)]
    playtime: Option<crate::playtime::Rules>,
    #[serde(default, rename = "spotifySync")]
    spotify_sync: Option<crate::spotify_sync::SyncSettings>,
    #[serde(default)]
    suche: Option<Value>,
    #[serde(default)]
    covers: std::collections::HashMap<String, String>,
}

async fn restore(State(web): Ctx, headers: HeaderMap, Json(b): Json<Backup>) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    if b.format != "zepobox-backup-1" {
        return bad("Das ist kein Backup einer ZePoBox.");
    }
    if let Err(e) = check_media(&b.media, web.config.simulate) {
        return bad(&e);
    }
    let playtime = match b.playtime.map(crate::playtime::Rules::checked).transpose() {
        Ok(p) => p,
        Err(e) => return bad(&e),
    };
    if let Err(e) = mehr::restore_covers(&web.config.own_cover_dir(), &b.covers) {
        return bad(e);
    }
    let state = b.state.map(|s| s.nur_internet(web.config.simulate));
    match backup::einspielen(&web, backup::Vorher::default(), &b.media, b.settings, b.suche, b.spotify_sync, state, playtime).await {
        Ok(()) => ok(),
        Err(r) => r,
    }
}

// ---------- Einrichtung einer neuen Box ----------

async fn get_setup(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let s = web.shared.read().map(|s| s.clone()).unwrap_or_default();
    Json(json!({ "done": s.setup.is_empty(), "step": s.setup })).into_response()
}

/// Rechnername der Box (am PC nicht den des Rechners zeigen, sondern den erfundenen)
fn rechnername(web: &Web) -> String {
    if !web.config.simulate {
        return net::hostname();
    }
    std::fs::read_to_string(web.config.adresse_file()).ok().and_then(|t| crate::adresse::gueltig(&t)).unwrap_or_else(|| "zepobox".into())
}

#[derive(Deserialize)]
struct AdresseBody {
    adresse: String,
}

/// Neue Adresse im Heimnetz; der Name der Box bleibt. Danach startet das Programm neu (Zertifikat, Home Assistant)
async fn set_adresse(State(web): Ctx, headers: HeaderMap, Json(body): Json<AdresseBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let Some(neu) = crate::adresse::gueltig(&body.adresse) else {
        return bad("Die Adresse braucht 2 bis 30 Zeichen: Buchstaben a–z, Ziffern und Bindestrich, keine Umlaute oder Leerzeichen.");
    };
    let alt = rechnername(&web);
    if neu == alt {
        return bad("Das ist schon die Adresse der Box.");
    }
    if !web.config.simulate && crate::adresse::im_netz().await.as_deref() != Some(neu.as_str()) && crate::adresse::vergeben(&neu).await {
        return fail(StatusCode::CONFLICT, &format!("Unter {neu}.local meldet sich schon ein anderes Gerät in deinem Netz. Bitte eine andere Adresse wählen."));
    }
    if let Err(e) = crate::adresse::setzen(&web.config.adresse_file(), &neu, web.config.simulate).await {
        return fail(StatusCode::INTERNAL_SERVER_ERROR, &e);
    }
    log::info!("Neue Adresse der Box");
    if web.https.settings().link_host.eq_ignore_ascii_case(&format!("{alt}.local")) {
        let _ = web.https.set_link_host(&format!("{neu}.local"));
    }
    let _ = web.remote.send(Remote::RestartApp);
    Json(json!({ "ok": true, "host": neu })).into_response()
}

/// Neuer Name der Box: Spotify, Home Assistant, Display und Eltern-App; die Box startet dafür kurz neu
async fn set_name(State(web): Ctx, headers: HeaderMap, Json(body): Json<NameBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let Some(name) = crate::setup::clean_name(&body.name) else {
        return bad("Der Name braucht 1 bis 30 Zeichen (ohne \" \\ < >).");
    };
    let _ = web.remote.send(Remote::Rename(name));
    Json(json!({ "ok": true, "restart": !web.config.simulate })).into_response()
}

async fn setup_done(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let _ = web.remote.send(Remote::SetupDone);
    ok()
}

#[derive(Deserialize)]
struct ImportBody {
    /// Inhalt der data.json einer MuPiBox
    data: String,
}

/// Kacheln aus einer MuPiBox übernehmen: neue kommen dazu, vorhandene (gleiche Quelle) bleiben, wie sie sind
async fn import_mupibox(State(web): Ctx, headers: HeaderMap, Json(b): Json<ImportBody>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    let (imported, skipped) = match crate::import::convert(&b.data) {
        Ok(x) => x,
        Err(e) => {
            log::info!("MuPiBox-Übernahme: {e}");
            return bad("Das ist keine data.json einer MuPiBox.");
        }
    };
    let _lock = web.media_lock.lock().await;
    let _schreibt = crate::diagnose::startseite::Schreibt::neu(&web.config, crate::diagnose::ereignis::Ausloeser::MupiboxImport);
    let mut list = match MediaList::load(&web.config.media_file()) {
        Ok(l) => l,
        Err(e) => return internal(e),
    };
    let vorher = list.clone();
    let mut added = 0;
    let mut known = 0;
    for item in imported.items {
        if list.items.iter().any(|i| i.source == item.source || i.id == item.id) {
            known += 1;
            continue;
        }
        list.items.push(item);
        added += 1;
    }
    if let Err(e) = check_media(&list, web.config.simulate) {
        return bad(&e);
    }
    if added > 0 {
        let text = match serde_json::to_vec_pretty(&list) {
            Ok(t) => t,
            Err(e) => return internal(e),
        };
        if let Err(e) = state::write_atomic(&web.config.media_file(), &text) {
            return internal(e);
        }
        crate::diagnose::vom_kind_backup(&vorher, &list);
        let _ = web.remote.send(Remote::Reload);
    }
    let skipped: Vec<Value> = skipped.into_iter().map(|(what, n)| json!({ "what": what, "count": n })).collect();
    Json(json!({ "added": added, "known": known, "skipped": skipped })).into_response()
}

// ---------- Hör-Verlauf ----------

async fn get_history(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    // (erst den Stand der letzten Sekunden sichern lassen; antwortet der Kern nicht, eben der letzte gesicherte)
    let (tx, rx) = tokio::sync::oneshot::channel();
    if web.remote.send(Remote::SaveHistory(tx)).is_ok() {
        let _ = tokio::time::timeout(Duration::from_secs(2), rx).await;
    }
    let history = crate::history::History::load(&web.config.history_file());
    let week = crate::history::last_week(chrono::Local::now().date_naive());
    Json(history.report(&week)).into_response()
}

// ---------- Spielzeit ----------

async fn get_playtime(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let rules = crate::playtime::Rules::load(&web.config.playtime_file());
    let status = web.shared.read().map(|s| s.playtime.clone()).unwrap_or_default();
    // („Ruhe bis morgen früh“; stimmt die Uhr der Box vielleicht nicht, gibt es das nicht)
    let morgen = status.clock_synced.then(|| crate::playtime::bis_sieben(&chrono::Local::now())).map(|(minuten, heute)| json!({ "minuten": minuten, "heute": heute }));
    Json(json!({ "rules": rules, "status": status, "morgen": morgen })).into_response()
}

/// Ein Befehl an den Kern, mit Antwort
async fn playtime_send(web: &Web, cmd: PlaytimeCmd) -> Response {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if web.remote.send(Remote::Playtime(cmd, tx)).is_err() {
        return internal("Kern antwortet nicht");
    }
    match tokio::time::timeout(Duration::from_secs(5), rx).await {
        Ok(Ok(Ok(()))) => {
            // (der neue Stand, wie ihn der Kern gerade abgelegt hat)
            let status = web.shared.read().map(|s| s.playtime.clone()).unwrap_or_default();
            Json(json!({ "ok": true, "status": status })).into_response()
        }
        Ok(Ok(Err(e))) => internal(e),
        _ => internal("Kern antwortet nicht"),
    }
}

/// Spielzeit-Regeln ändern: Die Seite schickt nur, was sich geändert hat; es kommt in den aktuellen Stand (zwei Handys
/// überschreiben sich so nicht). Ein ganzes Regelwerk geht weiter.
async fn put_playtime(State(web): Ctx, headers: HeaderMap, Json(change): Json<Value>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if !change.is_object() {
        return bad("Ungültige Regeln");
    }
    // (bis der Kern gespeichert hat: sonst arbeitet ein zweites Handy in einen veralteten Stand ein)
    static SPERRE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _sperre = SPERRE.lock().await;
    let mut stand = serde_json::to_value(crate::playtime::Rules::load(&web.config.playtime_file())).unwrap_or_default();
    einarbeiten(&mut stand, change);
    let rules = match serde_json::from_value::<crate::playtime::Rules>(stand) {
        Ok(r) => r,
        Err(e) => {
            log::info!("Spielzeit-Regeln: {e}");
            return bad("Ungültige Regeln");
        }
    };
    match rules.checked() {
        Ok(rules) => {
            let r = playtime_send(&web, PlaytimeCmd::Rules(Box::new(rules))).await;
            if r.status().is_success() {
                // (neu eingestellt: der Hinweis auf verlorene Regeln hat sich erledigt)
                let _ = crate::schaden::gesehen(&web.config, "spielzeit");
            }
            r
        }
        Err(e) => bad(&e),
    }
}

#[derive(Deserialize)]
struct PlaytimeAction {
    action: String,
    #[serde(default)]
    minutes: u32,
}

async fn playtime_action(State(web): Ctx, headers: HeaderMap, Json(b): Json<PlaytimeAction>) -> Response {
    if let Err(r) = guard(&web, &headers, true) {
        return r;
    }
    if b.action != "clear" && !(1..=1440).contains(&b.minutes) {
        return bad("Minuten von 1 bis 1440");
    }
    let cmd = match b.action.as_str() {
        "bonus" => PlaytimeCmd::Bonus(b.minutes),
        "allow" => PlaytimeCmd::Allow(b.minutes),
        "quiet" => PlaytimeCmd::Quiet(b.minutes),
        "clear" => PlaytimeCmd::Clear,
        _ => return bad("Unbekannter Befehl"),
    };
    playtime_send(&web, cmd).await
}

// ---------- Seite ----------

macro_rules! asset {
    ($name:ident, $file:literal, $ctype:literal) => {
        async fn $name() -> Response {
            ([(header::CONTENT_TYPE, $ctype), (header::CACHE_CONTROL, "no-cache")], include_bytes!(concat!("../web/", $file)).as_slice()).into_response()
        }
    };
}

asset!(index_html, "index.html", "text/html; charset=utf-8");
asset!(app_js, "app.js", "text/javascript; charset=utf-8");
asset!(icons_js, "icons.js", "text/javascript; charset=utf-8");
asset!(suche_js, "suche.js", "text/javascript; charset=utf-8");
asset!(mehr_js, "mehr.js", "text/javascript; charset=utf-8");
asset!(bibliothek_js, "bibliothek.js", "text/javascript; charset=utf-8");
asset!(handbuch_js, "handbuch.js", "text/javascript; charset=utf-8");
asset!(https_js, "https.js", "text/javascript; charset=utf-8");
asset!(app_css, "app.css", "text/css; charset=utf-8");
asset!(tokens_css, "tokens.css", "text/css; charset=utf-8");
asset!(fonts_css, "fonts.css", "text/css; charset=utf-8");
asset!(logo_svg, "logo.svg", "image/svg+xml");
asset!(manifest, "manifest.webmanifest", "application/manifest+json");
asset!(font_fredoka, "fonts/fredoka-latin-wght-normal.woff2", "font/woff2");
asset!(font_fredoka_ext, "fonts/fredoka-latin-ext-wght-normal.woff2", "font/woff2");
asset!(font_nunito, "fonts/nunito-sans-latin-wght-normal.woff2", "font/woff2");
asset!(font_nunito_ext, "fonts/nunito-sans-latin-ext-wght-normal.woff2", "font/woff2");

/// Kennung der Eltern-App in diesem Programm (Kopfzeile `x-seite`). Ändert sie sich nach einem Update, lädt sich
/// eine noch offene ältere Seite selbst neu, statt der Box Anfragen zu schicken, die sie nicht mehr versteht.
fn seiten_kennung() -> &'static HeaderValue {
    static KENNUNG: std::sync::OnceLock<HeaderValue> = std::sync::OnceLock::new();
    KENNUNG.get_or_init(|| {
        let alles = concat!(
            include_str!("../web/index.html"),
            include_str!("../web/app.js"),
            include_str!("../web/icons.js"),
            include_str!("../web/suche.js"),
            include_str!("../web/mehr.js"),
            include_str!("../web/bibliothek.js"),
            include_str!("../web/handbuch.js"),
            include_str!("../web/https.js"),
            include_str!("../web/app.css"),
            include_str!("../web/tokens.css"),
        );
        HeaderValue::from_str(&format!("{:016x}", crate::episodes::fnv1a(alles))).expect("Kennung")
    })
}

// ---------- Home Assistant (Einstellungen › Home Assistant) ----------

async fn get_ha(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&web, &headers, false) {
        return r;
    }
    let ha = &web.ha;
    let listening = ha.listening().await;
    let clients: Vec<Value> = ha
        .clients()
        .iter()
        .map(|c| json!({ "client_id": c.client_id, "client_name": c.client_name, "scopes": c.scopes, "paired_at": c.paired_at }))
        .collect();
    Json(json!({
        "enabled": ha.enabled(),
        "listening": listening,
        "port": crate::ha::PORT,
        "fingerprint": if listening { ha.fingerprint() } else { None },
        "pairing_left": ha.pairing_left(),
        "clients": clients,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct OnBody {
    on: bool,
}

async fn set_ha(State(web): Ctx, headers: HeaderMap, Json(b): Json<OnBody>) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    match web.ha.set_enabled(b.on).await {
        Ok(listening) => Json(json!({ "ok": true, "listening": listening })).into_response(),
        Err(e) => {
            log::warn!("Home Assistant: {e:#}");
            fail(StatusCode::INTERNAL_SERVER_ERROR, "Home Assistant lässt sich gerade nicht einschalten. Ein Neustart der Box hilft meist.")
        }
    }
}

async fn ha_pair_open(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    if !web.ha.listening().await {
        return bad("Home Assistant ist aus.");
    }
    match web.ha.open_window() {
        Ok(secs) => Json(json!({ "ok": true, "expires_in": secs })).into_response(),
        Err(_) => fail(StatusCode::CONFLICT, "Eine Kopplung läuft schon – am Display abbrechen oder warten."),
    }
}

async fn ha_pair_end(State(web): Ctx, headers: HeaderMap) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    web.ha.end_pairing();
    ok()
}

async fn ha_remove(State(web): Ctx, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Err(r) = guard_eltern(&web, &headers) {
        return r;
    }
    match web.ha.remove_client(&id) {
        Ok(true) => {
            log::info!("Home Assistant: eine Kopplung wurde in der Eltern-App entfernt");
            ok()
        }
        Ok(false) => fail(StatusCode::NOT_FOUND, "Diese Kopplung gibt es nicht."),
        Err(e) => internal(e),
    }
}

/// Die Schnittstelle für Home Assistant gibt es nur verschlüsselt
async fn ha_plain() -> Response {
    (
        StatusCode::UPGRADE_REQUIRED,
        Json(json!({ "success": false, "error": "https_required", "message": format!("The Home Assistant API is at https://<box>:{}/api/ha/v1", crate::ha::PORT) })),
    )
        .into_response()
}

// ---------- Schutz für alle Anfragen ----------

/// Nur Aufrufe an die Box selbst: IP-Adresse, `localhost`, `*.local` oder ihr Name
pub fn allowed_host(host: &str, hostname: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    // (Port abschneiden; IPv6 steht in Klammern)
    let name = if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().is_some_and(|ip| ip.parse::<std::net::Ipv6Addr>().is_ok());
    } else {
        host.rsplit_once(':').map_or(host.as_str(), |(h, p)| if p.bytes().all(|b| b.is_ascii_digit()) { h } else { host.as_str() })
    };
    let hostname = hostname.to_ascii_lowercase();
    name.parse::<std::net::Ipv4Addr>().is_ok()
        || name == "localhost"
        || name == hostname
        || name == format!("{hostname}.local")
        || (name.ends_with(".local") && name.len() > 6 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
}

/// Nur aus dem Heimnetz: private, lokale und Link-Adressen (kein Zugriff aus dem Internet, auch wenn ein Router
/// den Port weiterleiten würde)
pub fn local_peer(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => local_peer(std::net::IpAddr::V4(v4)),
            // ::1, fe80::/10 (Link), fc00::/7 (eigenes Netz)
            None => v6.is_loopback() || (v6.segments()[0] & 0xffc0) == 0xfe80 || (v6.segments()[0] & 0xfe00) == 0xfc00,
        },
    }
}

/// Adressen unter /api, die ohne Anmeldung gehen: Anmelden selbst, der Stand der Anmeldung und das Zertifikat der Box
/// (ein neues Gerät braucht es, bevor es sich anmelden kann). Home Assistant (/api/ha/v1) prüft sein eigenes Token.
const OFFEN: &[&str] = &["/api/session", "/api/login/link", "/api/login/password", "/api/login/code", "/api/tls/ca.crt"];

async fn protect(State(web): Ctx, req: Request, next: Next) -> Response {
    if let Some(ConnectInfo(peer)) = req.extensions().get::<ConnectInfo<SocketAddr>>()
        && !local_peer(peer.ip())
    {
        log::warn!("Eltern-App: Anfrage von außerhalb des Heimnetzes abgewiesen");
        return fail(StatusCode::FORBIDDEN, "Nur im Heimnetz");
    }
    let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let name = tls::host_name(req.headers());
    if !allowed_host(&host, &net::hostname()) && !web.https.knows(&name) {
        return fail(StatusCode::MISDIRECTED_REQUEST, "Unbekannte Adresse");
    }
    let path = req.uri().path();
    let api = path.starts_with("/api/");
    let secure = req.extensions().get::<crate::https::Secure>().is_some();
    // „Nur sichere Verbindung“ (das Zertifikat der Box muss ein neues Gerät trotzdem laden können)
    if !secure && web.https.only() && path != "/api/tls/ca.crt" && !path.starts_with("/api/ha/v1") {
        if api {
            return fail(StatusCode::FORBIDDEN, "Die Eltern-App geht nur noch über https.");
        }
        let target = format!("{}{}", web.https.https_url(&name), req.uri().path_and_query().map_or("/", |p| p.as_str()));
        return match HeaderValue::from_str(&target) {
            Ok(v) => (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, v)]).into_response(),
            Err(_) => bad("Ungültige Adresse"),
        };
    }
    // Anmeldung und CSRF-Token schon hier, vor dem Lesen des Inhalts: So antwortet jede Adresse gleich (401/403),
    // auch eine, deren Inhalt nicht passt. Die Prüfung in den Adressen selbst (guard) bleibt als zweite Sicherung.
    if api && !OFFEN.contains(&path) && !path.starts_with("/api/ha/v1") {
        let Some(token) = session_token(&web, req.headers()) else {
            return fail(StatusCode::UNAUTHORIZED, "Bitte anmelden.");
        };
        let liest = matches!(*req.method(), axum::http::Method::GET | axum::http::Method::HEAD);
        let gesendet = req.headers().get("x-csrf").and_then(|v| v.to_str().ok()).unwrap_or_default();
        if !liest && !auth::same(gesendet, &auth::csrf_of(&token)) {
            return fail(StatusCode::FORBIDDEN, "Bitte die Seite neu laden.");
        }
    }
    // (über http prüft die Seite, ob dieses Gerät der Box schon über https vertraut)
    let link = web.https.settings().link_host;
    let also = [name, link].iter().filter(|n| crate::https::valid_name(n)).map(|n| format!(" {}", web.https.https_url(n))).collect::<String>();
    let csp = format!(
        "default-src 'self'; img-src 'self' https: data:; style-src 'self'; script-src 'self'; connect-src 'self'{also}; \
         media-src 'self' https: http:; \
         font-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"
    );
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&csp) {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    if api {
        h.insert(header::HeaderName::from_static("x-seite"), seiten_kennung().clone());
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}

pub fn router(web: Arc<Web>) -> Router {
    let router = Router::new();
    #[cfg(feature = "poweruser")]
    let router = router.route("/api/poweruser", get(poweruser::stand).post(poweruser::befehl));
    router
        .route("/", get(index_html))
        .route("/app.js", get(app_js))
        .route("/icons.js", get(icons_js))
        .route("/suche.js", get(suche_js))
        .route("/mehr.js", get(mehr_js))
        .route("/bibliothek.js", get(bibliothek_js))
        .route("/https.js", get(https_js))
        .route("/handbuch.js", get(handbuch_js))
        .route("/app.css", get(app_css))
        .route("/tokens.css", get(tokens_css))
        .route("/fonts.css", get(fonts_css))
        .route("/logo.svg", get(logo_svg))
        .route("/manifest.webmanifest", get(manifest))
        .route("/fonts/fredoka-latin-wght-normal.woff2", get(font_fredoka))
        .route("/fonts/fredoka-latin-ext-wght-normal.woff2", get(font_fredoka_ext))
        .route("/fonts/nunito-sans-latin-wght-normal.woff2", get(font_nunito))
        .route("/fonts/nunito-sans-latin-ext-wght-normal.woff2", get(font_nunito_ext))
        .route("/spotify-callback", get(tls::spotify_callback))
        .route("/api/tls", get(tls::get_tls).post(tls::set_tls))
        .route("/api/tls/ca.crt", get(tls::ca))
        .route("/api/session", get(session))
        .route("/api/login/link", post(login_link))
        .route("/api/login/password", post(login_password))
        .route("/api/login/code", post(login_code))
        .route("/api/logout", post(logout))
        .route("/api/password", post(set_password))
        .route("/api/logout-others", post(logout_others))
        .route("/api/state", get(get_state))
        .route("/api/control", post(control))
        .route("/api/media", get(get_media).put(put_media))
        .route("/api/media/resolve", post(resolve))
        .route("/api/episodes", get(folgen::liste).post(folgen::aktion))
        .route("/api/episodes/probe", post(folgen::probe))
        .route("/api/offline", get(folgen::offline).delete(folgen::geschuetzte_loeschen))
        .route("/api/media/import-mupibox", post(import_mupibox))
        .route("/api/setup", get(get_setup))
        .route("/api/setup/done", post(setup_done))
        .route("/api/media/search", post(search_media))
        .route("/api/media/suggest", post(suggest_media))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/themes", get(get_themes))
        .route("/api/themes/{id}/background", get(get_theme_background))
        .route("/api/playtime", get(get_playtime).put(put_playtime))
        .route("/api/history", get(get_history))
        .route("/api/playtime/action", post(playtime_action))
        .route("/api/announce", post(announce))
        .route("/api/spotify", get(get_spotify))
        .route("/api/spotify/key", post(set_spotify_key))
        .route("/api/spotify/search", post(set_spotify_search))
        .route("/api/spotify/konto/start", post(spotify_konto_start))
        .route("/api/spotify/konto/finish", post(spotify_konto_finish))
        .route("/api/spotify/konto/end", post(spotify_konto_end))
        .route("/api/spotify/sync", post(set_spotify_sync))
        .route("/api/spotify/sync/action", post(spotify_sync_action))
        .route("/api/spotify/artist", post(spotify_artist))
        .route("/api/suche", get(suche::get_suche))
        .route("/api/suche/settings", post(suche::set_settings))
        .route("/api/startseite", get(suche::get_reihenfolge).post(suche::set_reihenfolge))
        .route("/api/suche/vorrat", post(suche::vorrat))
        .route("/api/suche/wuensche", post(suche::wuensche))
        .route("/api/suche/playlists", get(suche::playlists))
        .route("/api/wifi/onboard", post(set_onboard_wifi))
        .route("/api/wifi", get(get_wifi))
        .route("/api/wifi/connect", post(wifi_connect))
        .route("/api/wifi/forget", post(wifi_forget))
        .route("/api/wifi/restart", post(wifi_restart))
        .route("/api/wifi/wps", post(wifi_wps))
        .route("/api/bt", get(get_bt).post(bt_action))
        .route("/api/info", get(get_info))
        .route("/api/name", post(set_name))
        .route("/api/adresse", post(set_adresse))
        .route("/api/update", get(get_update).post(start_update))
        .route("/api/entwickler/anfrage", post(entwickler::stand))
        .route("/api/entwickler/freigabe", post(entwickler::einschalten))
        .route("/api/system-update", get(get_system_update).post(start_system_update))
        .route("/api/logs", get(mehr::get_logs).post(mehr::set_debug))
        .route("/api/speech", get(mehr::get_speech).post(mehr::try_speech))
        .route("/api/cover", post(mehr::put_cover).layer(DefaultBodyLimit::max(12 * 1024 * 1024)))
        .route("/api/cover/{name}", get(mehr::get_cover))
        .route("/api/bilder", get(bilder::liste))
        .route("/api/bilder/{name}", get(bilder::datei))
        .route("/api/bilder-vorschau", get(bilder::vorschau))
        .route("/api/bilder-foto", post(bilder::foto_neu).delete(bilder::foto_weg).layer(DefaultBodyLimit::max(12 * 1024 * 1024)))
        .route("/api/cover-suche", post(mehr::search_cover))
        .route("/api/cover-holen", post(mehr::take_cover))
        .route("/api/sessions", get(mehr::get_sessions).post(mehr::end_session))
        .route("/api/schaden", post(schaden_gesehen))
        .route("/api/login-required", post(mehr::set_login_required))
        .route("/api/reset", post(mehr::reset))
        .route("/api/diagnose", get(get_diagnose))
        .route("/api/diagnose/datei", get(get_diagnose_datei))
        .route("/api/diagnose/senden", post(post_diagnose_senden))
        .route("/api/diagnose/seite", post(post_diagnose_seite))
        .route("/api/backup", get(get_backup))
        .route("/api/backup/mupibox", get(backup::fuer_mupibox))
        .route("/api/restore/mupibox", post(backup::von_mupibox).layer(DefaultBodyLimit::max(100 * 1024 * 1024)))
        .route("/api/restore", post(restore).layer(DefaultBodyLimit::max(32 * 1024 * 1024)))
        .route("/api/ha", get(get_ha))
        .route("/api/ha/enabled", post(set_ha))
        .route("/api/ha/pairing", post(ha_pair_open).delete(ha_pair_end))
        .route("/api/ha/clients/{id}", axum::routing::delete(ha_remove))
        .route("/api/ha/v1", any(ha_plain))
        .route("/api/ha/v1/{*rest}", any(ha_plain))
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(web.clone(), protect))
        .with_state(web)
}

/// Startet die Eltern-App (läuft, bis die Box ausgeht)
pub async fn serve(web: Arc<Web>, port: u16) {
    let listener = match tokio::net::TcpListener::bind(net::listen_on(port)).await {
        Ok(l) => l,
        Err(e) => {
            log::error!("Eltern-App: Port {port} geht nicht ({e})");
            return;
        }
    };
    log::info!("Eltern-App auf Port {port}");
    if let Err(e) = axum::serve(listener, router(web).into_make_service_with_connect_info::<SocketAddr>()).await {
        log::error!("Eltern-App: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn einstellungen_werden_eingearbeitet() {
        // Handy A hat den Hörschutz gesenkt, Handy B schickt nur seine Abschaltzeit und einen Display-Schalter
        let mut stand = json!({ "volume_max": 55, "idle_off_minutes": 30, "display": { "player_back": "stop", "auto_read": false } });
        super::einarbeiten(&mut stand, json!({ "idle_off_minutes": 15, "display": { "auto_read": true }, "volume_bt_max": null }));
        assert_eq!(stand, json!({ "volume_max": 55, "idle_off_minutes": 15, "display": { "player_back": "stop", "auto_read": true }, "volume_bt_max": null }));
    }


    fn item(source: Source) -> MediaItem {
        MediaItem { id: "a1".into(), artist: String::new(), title: "Titel".into(), category: "audiobook".into(), cover: String::new(), options: Default::default(), source, sync: String::new(), kid: None }
    }

    /// Während das System aktualisiert wird, wartete ein Update der ZePoBox stumm: lieber gleich sagen, warum nicht
    #[tokio::test]
    async fn waehrend_des_system_updates_kein_zepobox_update() {
        let b = test_box("system-laeuft");
        let (session, csrf) = log_in(&b);
        std::fs::write(b.dir.join("sim-system-update"), "").unwrap();
        let (status, _, text) = send(&b, req("POST", "/api/update", Some(&session), Some(&csrf), Some(r#"{"channel":"dev","name":""}"#))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(text.contains("Das System wird gerade aktualisiert"), "{text}");
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[test]
    fn hosts() {
        let h = "zepobox";
        for ok in ["192.168.1.5", "192.168.1.5:8080", "zepobox", "zepobox.local", "ZePoBox.local:80", "localhost:8080", "[fe80::1]:80", "kinder-box.local"] {
            assert!(allowed_host(ok, h), "{ok}");
        }
        for no in ["evil.example.com", "zepobox.evil.com", "", "192.168.1.5.nip.io", ".local", "a b.local"] {
            assert!(!allowed_host(no, h), "{no}");
        }
    }

    #[test]
    fn only_home_network() {
        for ok in ["192.168.178.20", "10.0.0.5", "172.16.1.1", "127.0.0.1", "169.254.3.4", "::1", "fe80::1", "fd00::5", "::ffff:192.168.1.2"] {
            assert!(local_peer(ok.parse().unwrap()), "{ok}");
        }
        for no in ["8.8.8.8", "100.64.0.1", "172.32.0.1", "2001:db8::1", "2a00:1450::1", "::ffff:8.8.8.8"] {
            assert!(!local_peer(no.parse().unwrap()), "{no}");
        }
    }

    #[test]
    fn cookies() {
        let mut headers = HeaderMap::new();
        let token = "ab".repeat(32);
        headers.insert(header::COOKIE, HeaderValue::from_str(&format!("x=1; zepobox={token}; y=2")).unwrap());
        assert_eq!(cookie_tokens(&headers).next(), Some(token));
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, HeaderValue::from_static("zepobox=../../etc"));
        assert_eq!(cookie_tokens(&headers).next(), None);
    }

    #[test]
    fn items_are_checked() {
        assert!(check_item(&item(Source::Spotify { uri: "spotify:album:4aawyAB9vmqN3uQ7FjRGTy".into() }), false).is_ok());
        assert!(check_item(&item(Source::Spotify { uri: "spotify:album:x;rm".into() }), false).is_err());
        assert!(check_item(&item(Source::Spotify { uri: "spotify:user:x".into() }), false).is_err());
        assert!(check_item(&item(Source::Podcast { feed: "https://example.org/feed.xml".into() }), false).is_ok());
        assert!(check_item(&item(Source::Podcast { feed: "/etc/passwd".into() }), false).is_err());
        assert!(check_item(&item(Source::Podcast { feed: "file:///etc/passwd".into() }), false).is_err());
        assert!(check_item(&item(Source::Podcast { feed: "fixtures/podcast.xml".into() }), true).is_ok());
        assert!(check_item(&item(Source::Podcast { feed: "../geheim.xml".into() }), true).is_err());
        assert!(check_item(&item(Source::Radio { stream: "javascript:alert(1)".into() }), false).is_err());
        assert!(check_item(&item(Source::Ard { show: "12345678".into() }), false).is_ok());
        assert!(check_item(&item(Source::Ard { show: "12/34".into() }), false).is_err());
        let mut bad_item = item(Source::Ard { show: "1".into() });
        bad_item.category = "admin".into();
        assert!(check_item(&bad_item, false).is_err());
        bad_item = item(Source::Ard { show: "1".into() });
        bad_item.id = "../x".into();
        assert!(check_item(&bad_item, false).is_err());
        bad_item = item(Source::Ard { show: "1".into() });
        bad_item.cover = "/etc/shadow".into();
        assert!(check_item(&bad_item, false).is_err());
        let twice = MediaList { items: vec![item(Source::Ard { show: "1".into() }), item(Source::Ard { show: "2".into() })], ..MediaList::default() };
        assert!(check_media(&twice, false).is_err());
    }

    #[test]
    fn links() {
        assert_eq!(spotify_uri_from("https://open.spotify.com/intl-de/album/4aawyAB9vmqN3uQ7FjRGTy?si=x").as_deref(), Some("spotify:album:4aawyAB9vmqN3uQ7FjRGTy"));
        assert_eq!(spotify_uri_from("https://open.spotify.com/playlist/37i9dQZF1DX0XUsuxWHRQd").as_deref(), Some("spotify:playlist:37i9dQZF1DX0XUsuxWHRQd"));
        assert_eq!(spotify_uri_from("https://evil.com/album/abc"), None);
        assert_eq!(spotify_uri_from("spotify:show:abc123").as_deref(), Some("spotify:show:abc123"));
        assert_eq!(ard_show_from("https://www.ardaudiothek.de/sendung/beispiel-sendung/12345678/").as_deref(), Some("12345678"));
        assert_eq!(ard_show_from("https://example.org/sendung/x/1/"), None);
        // ARD Sounds (neuer Name), Kennung als urn, fremde Namen mit „ardaudiothek.de“ am Ende
        assert_eq!(ard_show_from("https://www.ardsounds.de/sendung/beispiel-sendung/12345678/").as_deref(), Some("12345678"));
        assert_eq!(
            ard_show_from("https://www.ardsounds.de/sendung/beispiel-sendung/urn:ard:show:0123456789abcdef/").as_deref(),
            Some("urn:ard:show:0123456789abcdef")
        );
        assert_eq!(ard_show_from("https://xardaudiothek.de/sendung/x/12345678/"), None);
        assert_eq!(ard_show_from("https://ardsounds.de.example.org/sendung/x/12345678/"), None);
    }

    #[test]
    fn keys_and_dates() {
        assert_eq!(clean_key("  abc-DEF_123.xyz \n").as_deref(), Some("abc-DEF_123.xyz"));
        assert_eq!(clean_key("kurz"), None);
        assert_eq!(clean_key("schlüssel-mit-umlaut"), None);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_808), (2026, 12, 21));
    }

    // ---------- Die ganze Seite von außen: Anmeldung, Schutz, Änderungen ----------

    use axum::body::Body;
    use tower::ServiceExt;

    struct Box_ {
        web: Arc<Web>,
        router: Router,
        auth: Auth,
        remote: tokio::sync::mpsc::UnboundedReceiver<Remote>,
        dir: std::path::PathBuf,
    }

    fn test_box(name: &str) -> Box_ {
        let dir = std::env::temp_dir().join(format!("zepobox-web-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut config = Config { simulate: true, data_dir: dir.clone(), cache_dir: dir.join("cache"), runtime_dir: dir.join("run"), media_file: None, ..Config::default() };
        config.spotify.api_key_file = dir.join("soloist.key");
        config.spotify.search_file = dir.join("spotify-suche.json");
        config.spotify.konto_file = dir.join("spotify-konto.json");
        config.spotify.sync_file = dir.join("spotify-sync.json");
        config.spotify.soloist_path = dir.join("soloist").join("soloist");
        std::fs::write(dir.join("media.json"), r#"{"items":[]}"#).unwrap();
        let auth = Auth::load(Some(dir.join("auth.json")));
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let media_lock = Arc::new(tokio::sync::Mutex::new(()));
        let suche = Arc::new(crate::suche::Suche::new(config.clone(), reqwest::Client::new(), tx.clone(), media_lock.clone()));
        let ha = crate::ha::Ha::new(config.clone(), Shared::default(), tx.clone(), Bt::new(true), reqwest::Client::new(), crate::ui::Ui::detached(), suche.clone());
        let web = Arc::new(Web {
            auth: auth.clone(),
            shared: Shared::default(),
            remote: tx,
            config,
            net: Net::new(true),
            bt: Bt::new(true),
            http: reqwest::Client::new(),
            media_lock,
            suche,
            ha,
            https: crate::https::tests::test_https(&dir),
        });
        Box_ { router: router(web.clone()), web, auth, remote: rx, dir }
    }

    fn req(method: &str, path: &str, cookie: Option<&str>, csrf: Option<&str>, body: Option<&str>) -> Request {
        let mut b = Request::builder().method(method).uri(path).header(header::HOST, "192.168.178.42");
        if let Some(c) = cookie {
            b = b.header(header::COOKIE, format!("zepobox={c}"));
        }
        if let Some(c) = csrf {
            b = b.header("x-csrf", c);
        }
        match body {
            Some(text) => b.header(header::CONTENT_TYPE, "application/json").body(Body::from(text.to_string())).unwrap(),
            None => b.body(Body::empty()).unwrap(),
        }
    }

    async fn send(b: &Box_, r: Request) -> (StatusCode, HeaderMap, String) {
        let res = b.router.clone().oneshot(r).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = axum::body::to_bytes(res.into_body(), 4 * 1024 * 1024).await.unwrap();
        (status, headers, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Ersatz für den Kern: bestätigt Spielzeit-Befehle (das Einspielen wartet darauf), alles andere kommt weiter in
    /// `b.remote` an (in derselben Reihenfolge)
    fn kern_bestaetigt(b: &mut Box_) {
        let (tx, neu) = tokio::sync::mpsc::unbounded_channel();
        let mut alt = std::mem::replace(&mut b.remote, neu);
        tokio::spawn(async move {
            while let Some(r) = alt.recv().await {
                match r {
                    Remote::Playtime(_, reply) => {
                        let _ = reply.send(Ok(()));
                    }
                    r => {
                        let _ = tx.send(r);
                    }
                }
            }
        });
    }

    /// Viele falsche Passwörter auf einmal: Nur eines wird zur Zeit geprüft, nach den freien Versuchen greift die Bremse
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn passwoerter_gleichzeitig_umgehen_die_bremse_nicht() {
        let b = test_box("bremse-gleichzeitig");
        let session = b.web.auth.redeem(&b.web.auth.magic_link()).unwrap();
        b.web.auth.set_password("geheimes-wort", &session).unwrap();
        let mut alle = Vec::new();
        for _ in 0..50 {
            let web = b.web.clone();
            alle.push(tokio::spawn(async move { login_password(State(web), HeaderMap::new(), Json(PasswordBody { password: "falsch".into() })).await.status() }));
        }
        let (mut falsch, mut gebremst) = (0, 0);
        for a in alle {
            match a.await.unwrap() {
                StatusCode::UNAUTHORIZED => falsch += 1,
                StatusCode::TOO_MANY_REQUESTS => gebremst += 1,
                s => panic!("{s}"),
            }
        }
        assert_eq!((falsch, gebremst), (5, 45));
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Hörstände aus einem Backup: Adressen, die nicht ins Internet zeigen, kommen nicht zum Abspieler; die Stelle bleibt
    #[tokio::test]
    async fn backup_bringt_keine_dateien_der_box() {
        let mut b = test_box("backup-adressen");
        let (session, csrf) = log_in(&b);
        for (adresse, bleibt) in [("https://feed.example/1.mp3", true), ("http://feed.example/1.mp3", true), ("/etc/hostname", false), ("file:///etc/hostname", false), ("av://lavfi:sine", false), ("../x.mp3", false)] {
            while b.remote.try_recv().is_ok() {}
            let backup = json!({ "format": "zepobox-backup-1", "media": { "items": [] }, "settings": {},
                "state": { "resume": { "k1": { "episode": "1", "episode_url": adresse, "episode_image": adresse, "position_ms": 7000 } } } })
            .to_string();
            let (status, _, text) = send(&b, req("POST", "/api/restore", Some(&session), Some(&csrf), Some(&backup))).await;
            assert_eq!(status, StatusCode::OK, "{text}");
            let Ok(Remote::RestoreState(s)) = b.remote.try_recv() else { panic!("{adresse}") };
            let r = &s.resume["k1"];
            assert_eq!(r.position_ms, 7000);
            let soll = if bleibt { adresse } else { "" };
            assert_eq!((r.episode_url.as_str(), r.episode_image.as_str()), (soll, soll), "{adresse}");
            assert!(bleibt || !std::fs::read_to_string(b.web.config.state_file()).unwrap().contains(adresse));
        }
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Die beim Erneuern von Soloist gesicherte Anmeldung verlässt die Box nicht und geht beim Trennen mit
    #[tokio::test]
    async fn gesicherte_player_anmeldung() {
        let b = test_box("player-anmeldung");
        let (session, csrf) = log_in(&b);
        let ordner = b.dir.join("soloist").join("soloist.anmeldung");
        std::fs::create_dir_all(&ordner).unwrap();
        std::fs::write(ordner.join("credentials.json"), "erfunden-geheim").unwrap();
        let (status, _, text) = send(&b, req("GET", "/api/backup", Some(&session), None, None)).await;
        assert!(status == StatusCode::OK && !text.contains("erfunden-geheim") && !text.contains("credentials"));
        assert_eq!(send(&b, req("POST", "/api/spotify/konto/end", Some(&session), Some(&csrf), Some("{}"))).await.0, StatusCode::OK);
        assert!(!ordner.exists());
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Karte voll: Wünsche, Vorrat und Reihenfolge melden keinen Erfolg, und die Eltern sehen es, bis es wieder geht
    #[tokio::test]
    async fn wuensche_nicht_gespeichert_wird_gesagt() {
        let b = test_box("wunsch-voll");
        let (session, csrf) = log_in(&b);
        let vorrat = |titel: &str| json!({ "action": "add", "title": titel, "source": { "kind": "podcast", "feed": format!("https://feed.example/{titel}") } }).to_string();
        let offen = async || serde_json::from_str::<Value>(&send(&b, req("GET", "/api/state", Some(&session), None, None)).await.2).unwrap()["nicht_gespeichert"].as_array().unwrap().iter().map(|h| h["was"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(send(&b, req("POST", "/api/suche/vorrat", Some(&session), Some(&csrf), Some(&vorrat("eins")))).await.0, StatusCode::OK);
        assert!(offen().await.is_empty());
        let sperre = |n: &str| b.web.config.data_dir.join(n);
        std::fs::create_dir_all(sperre("suche-vorrat.neu").join("x")).unwrap();
        let (status, _, text) = send(&b, req("POST", "/api/suche/vorrat", Some(&session), Some(&csrf), Some(&vorrat("zwei")))).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(text.contains("nicht gespeichert"), "{text}");
        assert_eq!(offen().await, ["freigabe"]);
        std::fs::remove_dir_all(sperre("suche-vorrat.neu")).unwrap();
        assert_eq!(send(&b, req("POST", "/api/suche/vorrat", Some(&session), Some(&csrf), Some(&vorrat("drei")))).await.0, StatusCode::OK);
        assert!(offen().await.is_empty());
        // die Reihenfolge des Kindes: Am Display ändert sich nichts, die Eltern erfahren es
        std::fs::create_dir_all(sperre("startreihenfolge.neu").join("x")).unwrap();
        b.web.suche.set_order("music", vec!["artist:A".into()]);
        b.web.suche.set_order("music", vec!["artist:B".into()]);
        assert_eq!((b.web.suche.order()["music"].len(), offen().await), (1, vec!["reihenfolge".to_string()]), "einmal, auch nach zwei Versuchen");
        // ein Fehlschlag am Display lässt andere Aktionen der Eltern nicht scheitern
        assert_eq!(send(&b, req("POST", "/api/suche/vorrat", Some(&session), Some(&csrf), Some(&vorrat("vier")))).await.0, StatusCode::OK);
        // angetippt: weg, bis wieder etwas schiefgeht; und weg, sobald es klappt
        assert_eq!(send(&b, req("POST", "/api/schaden", Some(&session), Some(&csrf), Some(r#"{"was":"reihenfolge"}"#))).await.0, StatusCode::OK);
        assert!(offen().await.is_empty());
        b.web.suche.set_order("music", vec!["artist:C".into()]);
        assert_eq!(offen().await, ["reihenfolge"]);
        std::fs::remove_dir_all(sperre("startreihenfolge.neu")).unwrap();
        b.web.suche.set_order("music", vec!["artist:D".into()]);
        assert!(offen().await.is_empty());
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Startseite sortieren: entweder die Eltern hier oder das Kind am Display; ein alter Stand überschreibt nichts, und eine
    /// Reihenfolge, die schon vor dem Update abgeschaltet war, taucht nicht wieder auf
    #[tokio::test]
    async fn startseite_sortieren_die_eltern_oder_das_kind() {
        let mut b = test_box("startseite");
        let (_, dummy) = tokio::sync::mpsc::unbounded_channel();
        let mut rx = std::mem::replace(&mut b.remote, dummy);
        let (session, csrf) = log_in(&b);
        let eintrag = |id: &str, name: &str| json!({ "id": id, "artist": name, "title": "Folge 1", "category": "music", "cover": "", "source": { "kind": "podcast", "feed": format!("https://feed.example/{id}") } });
        std::fs::write(b.web.config.media_file(), json!({ "items": [eintrag("a", "Anton"), eintrag("b", "Berta"), eintrag("c", "Cora")] }).to_string()).unwrap();
        let stand = async || {
            let v: Value = serde_json::from_str(&send(&b, req("GET", "/api/startseite", Some(&session), None, None)).await.2).unwrap();
            let tab = v["tabs"].as_array().unwrap().iter().find(|t| t["tab"] == "music").unwrap().clone();
            (v["parents"].as_bool().unwrap(), tab["covers"].as_array().unwrap().iter().map(|c| c["key"].as_str().unwrap().to_string()).collect::<Vec<_>>())
        };
        let setzen = async |keys: &[&str], before: &[String]| send(&b, req("POST", "/api/startseite", Some(&session), Some(&csrf), Some(&json!({ "tab": "music", "keys": keys, "before": before }).to_string()))).await.0;
        let schalter = async |an: bool| assert_eq!(send(&b, req("POST", "/api/suche/settings", Some(&session), Some(&csrf), Some(&json!({ "sort_start": an }).to_string()))).await.0, StatusCode::OK);
        let (a, be, c) = ("artist:Anton", "artist:Berta", "artist:Cora");
        // eine alte Reihenfolge des Kindes, abgeschaltet vor dem Update: weiter von A bis Z
        b.web.suche.set_order("music", vec![c.into(), be.into(), a.into()]);
        let (eltern, az) = stand().await;
        assert!(eltern);
        assert_eq!(az, [a, be, c]);
        assert_eq!(setzen(&[be, c, a], &az).await, StatusCode::OK);
        assert_eq!(stand().await.1, [be, c, a]);
        // das zweite Handy zeigt noch den alten Stand; und ein Cover fehlt
        assert_eq!(setzen(&[c, a, be], &az).await, StatusCode::CONFLICT);
        let jetzt = stand().await.1;
        assert_eq!(setzen(&[c, a], &jetzt).await, StatusCode::CONFLICT);
        assert_eq!(stand().await.1, [be, c, a]);
        // jetzt das Kind: Es macht mit dieser Reihenfolge weiter, die Eltern sehen nur zu
        schalter(true).await;
        assert_eq!(stand().await, (false, vec![be.to_string(), c.into(), a.into()]));
        assert_eq!(setzen(&[a, be, c], &jetzt).await, StatusCode::CONFLICT);
        b.web.suche.set_order("music", vec![c.into(), be.into(), a.into()]);
        // wieder die Eltern: Was das Kind zuletzt hatte, bleibt stehen
        schalter(false).await;
        let (eltern, jetzt) = stand().await;
        assert!(eltern);
        assert_eq!(jetzt, [c, be, a]);
        // von A bis Z
        assert_eq!(setzen(&[], &jetzt).await, StatusCode::OK);
        assert_eq!(stand().await.1, [a, be, c]);
        // Neues kommt nach vorn, wie am Display
        assert_eq!(setzen(&[be, a, c], &az).await, StatusCode::OK);
        std::fs::write(b.web.config.media_file(), json!({ "items": [eintrag("a", "Anton"), eintrag("b", "Berta"), eintrag("c", "Cora"), eintrag("z", "Zoe")] }).to_string()).unwrap();
        let mit_neuem = stand().await.1;
        assert_eq!(mit_neuem, ["artist:Zoe", be, a, c]);
        // Einfache Ansicht: Das Kind sortiert dort nie, also die Eltern, auch wenn es sonst dürfte
        schalter(true).await;
        assert!(!stand().await.0);
        assert_eq!(send(&b, req("PUT", "/api/settings", Some(&session), Some(&csrf), Some(r#"{"display":{"simple_view":true}}"#))).await.0, StatusCode::OK);
        assert_eq!(stand().await, (true, mit_neuem.clone()), "dieselbe Reihenfolge");
        let sortiert = [a, "artist:Zoe", c, be];
        assert_eq!(setzen(&sortiert, &mit_neuem).await, StatusCode::OK);
        assert_eq!(stand().await.1, sortiert);
        // Backup: Die Reihenfolge der Eltern kommt mit und gilt danach auch, wenn das Kind nicht sortieren darf
        schalter(false).await;
        let gesichert = b.web.suche.backup();
        b.web.suche.set_order_eltern("music", Vec::new());
        assert_eq!(stand().await.1, [a, be, c, "artist:Zoe"]);
        assert_eq!(b.web.suche.restore(&gesichert), Ok(true));
        assert_eq!(stand().await.1, sortiert);
        // Karte voll: Die Eltern erfahren es. Bis zum Neustart gilt die neue Reihenfolge, also muss sie auch das Display zeigen
        let sperre = b.web.config.data_dir.join("startreihenfolge.neu");
        std::fs::create_dir_all(sperre.join("x")).unwrap();
        while rx.try_recv().is_ok() {}
        let (status, _, text) = send(&b, req("POST", "/api/startseite", Some(&session), Some(&csrf), Some(&json!({ "tab": "music", "keys": [be, a, c, "artist:Zoe"], "before": sortiert }).to_string()))).await;
        assert!(status == StatusCode::INTERNAL_SERVER_ERROR && text.contains("nicht gespeichert"), "{text}");
        assert_eq!(stand().await.1, [be, a, c, "artist:Zoe"]);
        assert!(matches!(rx.try_recv(), Ok(Remote::Reload)), "das Display zeigt dasselbe wie die Eltern-App");
        std::fs::remove_dir_all(&sperre).unwrap();
        // unbekannte Rubrik, und ohne Anmeldung gar nichts
        assert_eq!(send(&b, req("POST", "/api/startseite", Some(&session), Some(&csrf), Some(r#"{"tab":"eltern","keys":[],"before":[]}"#))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(&b, req("GET", "/api/startseite", None, None, None)).await.0, StatusCode::UNAUTHORIZED);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// BUG-30: Geht beim Einspielen etwas schief, ist danach alles wie vorher, egal an welcher Stelle, und die Seite
    /// erfährt es
    #[tokio::test]
    async fn backup_ganz_oder_gar_nicht() {
        let mut b = test_box("ganz-oder-gar-nicht");
        let (session, csrf) = log_in(&b);
        let c = b.web.config.clone();
        let backup = json!({ "format": "zepobox-backup-1", "media": { "items": [{ "id": "neu", "artist": "", "title": "Neuer Sender", "category": "other", "cover": "", "source": { "kind": "radio", "stream": "https://radio.example/1" } }] },
            "settings": { "volume_max": 33 }, "spotifySync": { "enabled": false }, "suche": { "order": {} }, "state": { "volume": 12 } })
        .to_string();
        std::fs::write(c.media_file(), r#"{"items":[]}"#).unwrap();
        std::fs::write(c.parent_settings_file(), r#"{"volume_max":77}"#).unwrap();
        let _ = std::fs::remove_file(&c.spotify.sync_file);
        std::fs::write(c.data_dir.join("suche-vorrat.json"), "[]").unwrap();
        let stand = || [c.media_file(), c.parent_settings_file(), c.spotify.sync_file.clone(), c.state_file(), c.data_dir.join("suche-vorrat.json")].map(|f| std::fs::read(f).ok());
        let vorher = stand();
        assert!(vorher[2].is_none());
        for datei in [c.data_dir.join("suche-vorrat.json"), c.media_file(), c.parent_settings_file(), c.spotify.sync_file.clone(), c.state_file(), c.media_file().with_file_name("media.json.vorher")] {
            // (ein Ordner an der Stelle der Zwischendatei: Schreiben geht nicht)
            let sperre = datei.with_extension("neu");
            std::fs::create_dir_all(sperre.join("x")).unwrap();
            while b.remote.try_recv().is_ok() {}
            let (status, _, text) = send(&b, req("POST", "/api/restore", Some(&session), Some(&csrf), Some(&backup))).await;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{}: {text}", datei.display());
            assert!(text.contains("alles wie vorher"), "{text}");
            assert_eq!(stand(), vorher, "{}", datei.display());
            assert!(b.remote.try_recv().is_err(), "nichts ist neu, also auch nichts zu laden");
            std::fs::remove_dir_all(&sperre).unwrap();
        }
        // die Karte geht wieder: nun ganz
        let (status, _, text) = send(&b, req("POST", "/api/restore", Some(&session), Some(&csrf), Some(&backup))).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        assert!(matches!(b.remote.try_recv(), Ok(Remote::RestoreState(s)) if s.volume == Some(12)));
        assert_eq!(MediaList::load(&c.media_file()).unwrap().items[0].title, "Neuer Sender");
        assert!(stand()[2].is_some());
        let reste: Vec<_> = std::fs::read_dir(&c.data_dir).unwrap().flatten().map(|d| d.file_name()).filter(|n| n.to_string_lossy().ends_with(".vorher")).collect();
        assert!(reste.is_empty(), "{reste:?}");
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Die Diagnose nennt bei jeder Änderung der Startseite, wer es war
    #[tokio::test]
    async fn startseite_nennt_den_ausloeser() {
        use crate::diagnose::ereignis::{Ausloeser, Ereignis};
        let wer = || -> Vec<(Ausloeser, bool)> {
            crate::diagnose::startseite::tests::gemeldet().into_iter().map(|e| match e { Ereignis::Startseite { ausloeser, dazu, .. } => (ausloeser, dazu), e => panic!("{e:?}") }).collect()
        };
        let mut b = test_box("ausloeser");
        let (session, csrf) = log_in(&b);
        let c = b.web.config.clone();
        std::fs::write(c.media_file(), r#"{"items":[]}"#).unwrap();
        crate::diagnose::startseite::beim_start(&c, "a");
        crate::diagnose::startseite::tests::gemeldet();
        let eintrag = json!([{ "id": "neu", "artist": "", "title": "Neuer Sender", "category": "other", "cover": "", "source": { "kind": "radio", "stream": "https://radio.example/1" } }]);
        let (status, _, text) = send(&b, req("PUT", "/api/media", Some(&session), Some(&csrf), Some(&json!({ "items": eintrag }).to_string()))).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        assert_eq!(wer(), [(Ausloeser::ElternApp, true)]);
        let (status, _, text) = send(&b, req("POST", "/api/reset", Some(&session), Some(&csrf), Some(r#"{"what":"library"}"#))).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        assert_eq!(wer(), [(Ausloeser::Zuruecksetzen, false)]);
        let backup = json!({ "format": "zepobox-backup-1", "media": { "items": eintrag }, "settings": {} }).to_string();
        let (status, _, text) = send(&b, req("POST", "/api/restore", Some(&session), Some(&csrf), Some(&backup))).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        assert_eq!(wer(), [(Ausloeser::Backup, true)]);
        while b.remote.try_recv().is_ok() {}
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Speichert der Kern die Spielzeit-Regeln nicht, bleibt auch der Rest, wie er war
    #[tokio::test]
    async fn backup_ohne_spielzeit_bleibt_ganz_weg() {
        let mut b = test_box("ohne-spielzeit");
        let (session, csrf) = log_in(&b);
        let (_, _, backup) = send(&b, req("GET", "/api/backup", Some(&session), None, None)).await;
        assert!(backup.contains("playtime"));
        let datei = b.web.config.media_file();
        std::fs::write(&datei, r#"{"items":[] }"#).unwrap();
        let (_, dummy) = tokio::sync::mpsc::unbounded_channel();
        let mut rx = std::mem::replace(&mut b.remote, dummy);
        tokio::spawn(async move {
            while let Some(r) = rx.recv().await {
                if let Remote::Playtime(_, reply) = r {
                    let _ = reply.send(Err("Nicht gespeichert: Karte voll".into()));
                }
            }
        });
        let (status, _, text) = send(&b, req("POST", "/api/restore", Some(&session), Some(&csrf), Some(&backup))).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(text.contains("alles wie vorher"), "{text}");
        assert_eq!(std::fs::read(&datei).unwrap(), br#"{"items":[] }"#);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Beschädigte Spielzeit-Regeln: Der Hinweis steht im Zustand der Box, bis ein Elternteil ihn angetippt hat
    #[tokio::test]
    async fn schaden_steht_da_bis_er_gesehen_ist() {
        let b = test_box("schaden");
        let (session, csrf) = log_in(&b);
        std::fs::write(b.web.config.playtime_file(), "{").unwrap();
        crate::schaden::pruefen(&b.web.config);
        let offen = async || serde_json::from_str::<Value>(&send(&b, req("GET", "/api/state", Some(&session), None, None)).await.2).unwrap()["schaden"].clone();
        assert_eq!(offen().await, json!(["spielzeit"]));
        let (status, _, text) = send(&b, req("POST", "/api/schaden", Some(&session), Some(&csrf), Some(r#"{"was":"spielzeit"}"#))).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        assert_eq!(offen().await, json!([]));
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Die Karte nimmt nichts an: Die Seite meldet keinen Erfolg
    #[tokio::test]
    async fn anmeldung_nicht_gespeichert_wird_gemeldet() {
        let b = test_box("anmeldung-voll");
        let file = b.dir.join("auth.json");
        let (session, csrf) = log_in(&b);
        std::fs::create_dir_all(file.with_extension("neu").join("x")).unwrap();
        for (weg, body) in [("/api/password", Some(r#"{"password":"geheimes-wort"}"#)), ("/api/logout-others", None), ("/api/login-required", Some(r#"{"required":false,"confirmed":true}"#))] {
            let (status, _, text) = send(&b, req("POST", weg, Some(&session), Some(&csrf), body)).await;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{weg}: {text}");
            assert!(text.to_lowercase().contains("nicht gespeichert"), "{weg}: {text}");
        }
        assert!(!b.web.auth.has_password() && !b.web.auth.is_open());
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// U-14: WPS geht auch vom Handy: die Box wartet dann wie am Display auf die Taste am Router
    #[tokio::test]
    async fn u14_wps_vom_handy() {
        let mut b = test_box("u14-wps");
        let (session, csrf) = log_in(&b);
        assert_eq!(send(&b, req("POST", "/api/wifi/wps", Some(&session), None, None)).await.0, StatusCode::FORBIDDEN);
        while b.remote.try_recv().is_ok() {}
        let (status, _, text) = send(&b, req("POST", "/api/wifi/wps", Some(&session), Some(&csrf), None)).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        assert!(matches!(b.remote.try_recv(), Ok(Remote::Wps)), "die Box bekommt WPS nicht");
    }

    /// U-07: Der Satz zum Hinweis ist einstellbar und geht mit Backup und Wiederherstellen mit (ein Update behält
    /// die Einstellungen ohnehin)
    #[tokio::test]
    async fn u07_satz_zum_hinweis_im_backup() {
        let mut b = test_box("u07-satz");
        kern_bestaetigt(&mut b);
        let (session, csrf) = log_in(&b);
        let set = r#"{"speech":{"hint":false,"text_hint":"Ruf bitte Oma."}}"#;
        let (status, _, body) = send(&b, req("PUT", "/api/settings", Some(&session), Some(&csrf), Some(set))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, _, backup) = send(&b, req("GET", "/api/backup", Some(&session), None, None)).await;
        assert!(backup.contains("Ruf bitte Oma."), "nicht im Backup");
        // zurück auf ab Werk, dann das Backup einspielen
        let ab_werk = r#"{"speech":{"hint":true,"text_hint":""}}"#;
        assert_eq!(send(&b, req("PUT", "/api/settings", Some(&session), Some(&csrf), Some(ab_werk))).await.0, StatusCode::OK);
        let (status, _, text) = send(&b, req("POST", "/api/restore", Some(&session), Some(&csrf), Some(&backup))).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let v: Value = serde_json::from_str(&send(&b, req("GET", "/api/settings", Some(&session), None, None)).await.2).unwrap();
        assert_eq!((&v["speech"]["hint"], &v["speech"]["text_hint"]), (&json!(false), &json!("Ruf bitte Oma.")));
        let (_, _, standard) = send(&b, req("GET", "/api/speech", Some(&session), None, None)).await;
        assert!(standard.contains("Hol bitte Mama oder Papa."), "Satz ab Werk fehlt: {standard}");
    }

    /// Angemeldet: Sitzung und CSRF-Token
    fn log_in(b: &Box_) -> (String, String) {
        let session = b.auth.redeem(&b.auth.magic_link()).unwrap();
        let csrf = auth::csrf_of(&session);
        (session, csrf)
    }

    /// Der Poweruser-Modus lässt sich ohne die Unterschrift des Entwicklers nicht einschalten, auch nicht angemeldet
    #[tokio::test]
    async fn poweruser_nur_mit_freigabe() {
        let mut b = test_box("poweruser");
        let (session, csrf) = log_in(&b);
        let gefaelscht = |zahl: &str| format!(r#"{{"kennung":"{}","zahl":"{zahl}","von":1,"bis":9999999999,"signatur":"{}"}}"#, "a".repeat(32), "0".repeat(128));
        for (pfad, body) in [("/api/entwickler/anfrage", "{}".to_string()), ("/api/entwickler/freigabe", gefaelscht("x"))] {
            assert_eq!(send(&b, req("POST", pfad, None, None, Some(&body))).await.0, StatusCode::UNAUTHORIZED, "{pfad}");
            assert_eq!(send(&b, req("POST", pfad, Some(&session), None, Some(&body))).await.0, StatusCode::FORBIDDEN, "{pfad}");
        }
        // auch mit einer echten Zahl der Box zählt nur die Unterschrift
        let zahl = crate::entwickler::neue_zahl();
        for body in [gefaelscht(&zahl), gefaelscht("0"), "{}".into(), r#"{"kennung":"","zahl":"","von":0,"bis":0,"signatur":"","dazu":1}"#.into()] {
            let status = send(&b, req("POST", "/api/entwickler/freigabe", Some(&session), Some(&csrf), Some(&body))).await.0;
            assert!(status.is_client_error(), "{status} {body}");
        }
        assert!(!entwickler::freigabe_datei(&b.web.config).exists());
        assert!(b.remote.try_recv().is_err());
        // im normalen Paket gibt es die Steuerung des Tests gar nicht
        if cfg!(not(feature = "poweruser")) {
            assert_eq!(send(&b, req("GET", "/api/poweruser", Some(&session), None, None)).await.0, StatusCode::NOT_FOUND);
        }
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[test]
    fn date_of_the_build() {
        // (was build.yml einsetzt, muss lesbar sein; am PC ist es leer)
        assert!(installed_date().is_empty() || chrono::DateTime::parse_from_rfc3339(installed_date()).is_ok());
    }

    /// Ein gescheitertes Update steht nur so lange da, bis eines gelingt, auch wenn dessen Ergebnis fehlt
    #[test]
    fn altes_ergebnis_gilt_nicht_mehr() {
        let ordner = std::env::temp_dir().join(format!("zepobox-ergebnis-{}", std::process::id()));
        std::fs::create_dir_all(&ordner).unwrap();
        let um = |name: &str, text: &str, sekunden: u64| {
            std::fs::write(ordner.join(name), text).unwrap();
            let f = std::fs::OpenOptions::new().write(true).open(ordner.join(name)).unwrap();
            f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(sekunden)).unwrap();
        };
        assert_eq!(ergebnis_in(&ordner), (String::new(), 0));
        um("VERSION", "aaaaaaa\n", 1_000);
        um("update-ergebnis", "einspielen\n", 2_000);
        assert_eq!(ergebnis_in(&ordner), ("einspielen".into(), 2_000));
        um("VERSION", "bbbbbbb\n", 3_000);
        assert_eq!(ergebnis_in(&ordner), (String::new(), 2_000));
        um("update-ergebnis", "ok\n", 3_100);
        assert_eq!(ergebnis_in(&ordner), ("ok".into(), 3_100));
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Updates: nur bekannte Kanäle und Namen, und nur angemeldet
    #[tokio::test]
    async fn update_channels() {
        let mut b = test_box("kanaele");
        let (session, csrf) = log_in(&b);
        assert_eq!(send(&b, req("POST", "/api/update", Some(&session), None, Some(r#"{"channel":"dev"}"#))).await.0, StatusCode::FORBIDDEN);
        for body in [r#"{"channel":"beta"}"#, r#"{"channel":"stabil"}"#, r#"{"channel":"stabil","name":"../v1.0"}"#, r#"{"channel":"tag","name":"dev"}"#, r#"{"channel":"dev","name":"x"}"#] {
            assert_eq!(send(&b, req("POST", "/api/update", Some(&session), Some(&csrf), Some(body))).await.0, StatusCode::BAD_REQUEST, "{body}");
        }
        assert!(b.remote.try_recv().is_err());
        for body in [r#"{"channel":"dev"}"#, r#"{"channel":"stabil","name":"v1.0"}"#, r#"{"channel":"tag","name":"dev-2026-12-23"}"#] {
            assert_eq!(send(&b, req("POST", "/api/update", Some(&session), Some(&csrf), Some(body))).await.0, StatusCode::OK, "{body}");
            assert!(matches!(b.remote.try_recv(), Ok(Remote::Updating)));
        }
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Reinhören vor dem Hinzufügen: nur Sendungen, keine Dateien der Box, und die Box spielt dabei nichts
    #[tokio::test]
    async fn probe_before_adding() {
        let mut b = test_box("probe");
        let (session, csrf) = log_in(&b);
        let path = "/api/episodes/probe";
        let gut = r#"{"source":{"kind":"podcast","feed":"fixtures/podcast-beispiel.xml"}}"#;
        assert_eq!(send(&b, req("POST", path, None, None, Some(gut))).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(send(&b, req("POST", path, Some(&session), None, Some(gut))).await.0, StatusCode::FORBIDDEN);
        let (status, headers, body) = send(&b, req("POST", path, Some(&session), Some(&csrf), Some(gut))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap().contains("media-src 'self' https: http:;"));
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!((v["total"].as_u64(), v["episodes"][0]["url"].as_str()), (Some(3), Some("https://example.org/podcast/folge-3.mp3")));
        for source in [
            r#"{"kind":"podcast","feed":"/etc/passwd"}"#, r#"{"kind":"podcast","feed":"file:///etc/passwd"}"#, r#"{"kind":"podcast","feed":"../x"}"#,
            r#"{"kind":"ard","show":"../x"}"#, r#"{"kind":"radio","stream":"https://example.org/x"}"#, r#"{"kind":"spotify","uri":"spotify:show:abc"}"#,
        ] {
            let body = format!(r#"{{"source":{source}}}"#);
            assert_eq!(send(&b, req("POST", path, Some(&session), Some(&csrf), Some(&body))).await.0, StatusCode::BAD_REQUEST, "{source}");
        }
        assert!(b.remote.try_recv().is_err());
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn speech_covers_devices_and_reset() {
        let mut b = test_box("mehr");
        kern_bestaetigt(&mut b);
        let (session, csrf) = log_in(&b);
        let get = |path: &str| req("GET", path, Some(&session), None, None);
        let post = |path: &str, body: &str| req("POST", path, Some(&session), Some(&csrf), Some(body));
        // jede Änderung braucht das CSRF-Token
        for (path, body) in [("/api/speech", r#"{"text":"x"}"#), ("/api/cover", "x"), ("/api/cover-suche", r#"{"q":"Lumi"}"#), ("/api/cover-holen", r#"{"image":"https://i.scdn.co/image/x"}"#), ("/api/logs", r#"{"an":true}"#), ("/api/sessions", r#"{"id":"x"}"#), ("/api/login-required", r#"{"required":false,"confirmed":true}"#), ("/api/reset", r#"{"what":"library"}"#)] {
            assert_eq!(send(&b, req("POST", path, Some(&session), None, Some(body))).await.0, StatusCode::FORBIDDEN, "{path}");
        }
        // Sprachausgabe: Texte ab Werk, Probe
        assert!(send(&b, get("/api/speech")).await.2.contains("standard"));
        assert_eq!(send(&b, post("/api/speech", r#"{"text":"  "}"#)).await.0, StatusCode::BAD_REQUEST);
        // eigenes Cover: hochladen, ansehen, im Eintrag nutzen, im Backup
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(500, 500, image::Rgb([200, 90, 20]))).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let mut r = post("/api/cover", "");
        *r.body_mut() = Body::from(png.into_inner());
        let (status, _, body) = send(&b, r).await;
        assert_eq!(status, StatusCode::OK);
        let cover = serde_json::from_str::<Value>(&body).unwrap()["cover"].as_str().unwrap().to_string();
        assert!(crate::covers::own_name(&cover).is_some());
        let (status, headers, _) = send(&b, get(&format!("/api/cover/{}", &cover[6..]))).await;
        assert_eq!((status, headers[header::CONTENT_TYPE].to_str().unwrap()), (StatusCode::OK, "image/jpeg"));
        assert_eq!(send(&b, get("/api/cover/..%2Fauth.json")).await.0, StatusCode::NOT_FOUND);
        assert_eq!(send(&b, post("/api/cover", "kein Bild")).await.0, StatusCode::BAD_REQUEST);
        // ein gesuchtes Cover holt die Box nur von den Bild-Servern der Dienste
        for bad in ["http://127.0.0.1/x.jpg", "https://192.168.1.1/x.jpg", "https://i.scdn.co.example.com/x"] {
            assert_eq!(send(&b, post("/api/cover-holen", &format!(r#"{{"image":"{bad}"}}"#))).await.0, StatusCode::BAD_REQUEST, "{bad}");
        }
        assert_eq!(send(&b, post("/api/cover-suche", r#"{"q":" x "}"#)).await.0, StatusCode::BAD_REQUEST);
        let list = |cover: &str, pick: &str| format!(r#"{{"items":[{{"id":"a1","artist":"","title":"Titel","category":"music","cover":"{cover}","options":{{"pick":"{pick}"}},"source":{{"kind":"podcast","feed":"https://example.org/feed"}}}}]}}"#);
        let put = |body: &str| req("PUT", "/api/media", Some(&session), Some(&csrf), Some(body));
        assert_eq!(send(&b, put(&list(&cover, "newest:5"))).await.0, StatusCode::OK);
        assert_eq!(send(&b, put(&list("eigen:../auth.json", ""))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(&b, put(&list("", "egal:5"))).await.0, StatusCode::BAD_REQUEST);
        let (_, _, backup) = send(&b, get("/api/backup")).await;
        assert!(backup.contains(&cover[6..]));
        std::fs::remove_dir_all(b.dir.join("cover")).unwrap();
        assert_eq!(send(&b, post("/api/restore", &backup)).await.0, StatusCode::OK);
        assert!(b.dir.join("cover").join(&cover[6..]).exists());
        // Geräte: ein anderes abmelden
        let (other, _) = log_in(&b);
        let (_, _, body) = send(&b, get("/api/sessions")).await;
        let devices: Value = serde_json::from_str(&body).unwrap();
        let id = devices["devices"].as_array().unwrap().iter().find(|d| d["current"] == false).unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(send(&b, post("/api/sessions", &format!(r#"{{"id":"{id}"}}"#))).await.0, StatusCode::OK);
        assert!(!b.auth.check(&other));
        // „Anmeldung verlangen“ aus: nur nach „Verstanden“; ein Gast kann die Seite nutzen, bis es wieder an ist
        assert_eq!(send(&b, post("/api/login-required", r#"{"required":false}"#)).await.0, StatusCode::BAD_REQUEST);
        assert!(send(&b, req("GET", "/api/session", None, None, None)).await.2.contains("\"loggedIn\":false"));
        assert_eq!(send(&b, post("/api/login-required", r#"{"required":false,"confirmed":true}"#)).await.0, StatusCode::OK);
        let (_, headers, _) = send(&b, req("GET", "/api/session", None, None, None)).await;
        let cookie = headers[header::SET_COOKIE].to_str().unwrap();
        let guest = cookie.strip_prefix("zepobox=").unwrap()[..64].to_string();
        assert_eq!(send(&b, req("GET", "/api/state", Some(&guest), None, None)).await.0, StatusCode::OK);
        // (das Backup für die MuPiBox enthält Zugangsdaten: nichts für Gäste)
        assert_eq!(send(&b, req("GET", "/api/backup/mupibox", Some(&guest), None, None)).await.0, StatusCode::FORBIDDEN);
        assert_eq!(send(&b, post("/api/login-required", r#"{"required":true}"#)).await.0, StatusCode::OK);
        assert_eq!(send(&b, req("GET", "/api/state", Some(&guest), None, None)).await.0, StatusCode::UNAUTHORIZED);
        // Zurücksetzen
        assert_eq!(send(&b, post("/api/reset", r#"{"what":"alles"}"#)).await.0, StatusCode::BAD_REQUEST);
        crate::kopien::auffrischen(&b.web.config);
        assert!(crate::kopien::holen(&b.web.config, crate::kopien::Was::Bibliothek).is_some());
        assert_eq!(send(&b, post("/api/reset", r#"{"what":"library"}"#)).await.0, StatusCode::OK);
        // (auch nach einem Neustart kommt nichts zurück)
        assert!(crate::kopien::holen(&b.web.config, crate::kopien::Was::Bibliothek).is_none());
        crate::schaden::pruefen(&b.web.config);
        assert!(crate::schaden::offen(&b.web.config).is_empty());
        assert!(!send(&b, get("/api/media")).await.2.contains("Titel"));
        let set = r#"{"volume_max":40,"diagnose_gefragt":true,"display":{"scrollbar":"full","resume_count":0,"episode_new_days":5},"speech":{"names_music":"boese","level":3}}"#;
        let (_, _, body) = send(&b, req("PUT", "/api/settings", Some(&session), Some(&csrf), Some(set))).await;
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!((&v["display"]["resume_count"], &v["display"]["episode_new_days"], &v["speech"]["names_music"], &v["speech"]["level"]), (&json!(1), &json!(7), &json!("duck"), &json!(100)));
        assert_eq!(send(&b, post("/api/reset", r#"{"what":"settings"}"#)).await.0, StatusCode::OK);
        let v: Value = serde_json::from_str(&send(&b, get("/api/settings")).await.2).unwrap();
        assert_eq!((&v["volume_max"], &v["display"]["scrollbar"], &v["diagnose_gefragt"]), (&json!(70), &json!("standard"), &json!(true)));
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Alle Adressen aus `router()` mit ihren Methoden (aus dem Quelltext gelesen: eine neue Adresse ist so von selbst
    /// im Schutz-Test dabei)
    fn alle_adressen() -> Vec<(String, String)> {
        let quelle = include_str!("web.rs");
        let start = quelle.find("pub fn router(").expect("router()");
        let ende = start + quelle[start..].find("\n}\n").expect("Ende von router()");
        let mut alle = Vec::new();
        for zeile in quelle[start..ende].lines() {
            let Some(rest) = zeile.trim().strip_prefix(".route(\"") else { continue };
            let Some((pfad, aufruf)) = rest.split_once('"') else { continue };
            // ({id}, {name}, {*rest}: irgendein Wert)
            let pfad: String = pfad.split('/').map(|t| if t.starts_with('{') { "x" } else { t }).collect::<Vec<_>>().join("/");
            for (wort, methode) in [("get(", "GET"), ("post(", "POST"), ("put(", "PUT"), ("delete(", "DELETE"), ("any(", "POST")] {
                let treffer = aufruf.match_indices(wort).any(|(i, _)| i == 0 || !aufruf.as_bytes()[i - 1].is_ascii_alphanumeric() && aufruf.as_bytes()[i - 1] != b'_');
                if treffer {
                    alle.push((methode.to_string(), pfad.clone()));
                }
            }
        }
        alle
    }

    /// Grundsatz 3 im Testkonzept: Jede Adresse unter /api sagt ohne Anmeldung 401, jede ändernde ohne CSRF-Token 403
    /// und mit unlesbarem Inhalt 400 – außer den wenigen, die ausdrücklich offen sind (mit Grund)
    #[tokio::test]
    async fn jede_adresse_ist_geschuetzt() {
        let b = test_box("adressen");
        let alle = alle_adressen();
        assert!(alle.len() > 90, "Adressen nicht gefunden: {}", alle.len());
        let mut falsch = Vec::new();
        // (lesen keinen Inhalt: ein unlesbarer stört sie nicht)
        let ohne_inhalt = ["/api/logout", "/api/logout-others", "/api/setup/done", "/api/spotify/konto/end", "/api/wifi/restart", "/api/wifi/wps", "/api/update", "/api/system-update", "/api/bilder-foto", "/api/ha/pairing", "/api/ha/clients/x", "/api/offline", "/api/entwickler/anfrage"];
        let geprueft = |p: &str| p.starts_with("/api/") && !OFFEN.contains(&p) && !p.starts_with("/api/ha/v1");
        for (methode, pfad) in alle.iter().filter(|(_, p)| geprueft(p)) {
            let ohne = send(&b, req(methode, pfad, None, None, None)).await.0;
            if ohne != StatusCode::UNAUTHORIZED {
                falsch.push(format!("{methode} {pfad} ohne Anmeldung: {ohne}"));
            }
            if methode != "GET" {
                let (session, csrf) = log_in(&b);
                let ohne_csrf = send(&b, req(methode, pfad, Some(&session), None, Some("{}"))).await.0;
                if ohne_csrf != StatusCode::FORBIDDEN {
                    falsch.push(format!("{methode} {pfad} ohne CSRF: {ohne_csrf}"));
                }
                let kaputt = send(&b, req(methode, pfad, Some(&session), Some(&csrf), Some("{kaputt"))).await.0;
                if kaputt != StatusCode::BAD_REQUEST && !ohne_inhalt.contains(&pfad.as_str()) {
                    falsch.push(format!("{methode} {pfad} unlesbar: {kaputt}"));
                }
            }
        }
        assert!(falsch.is_empty(), "{}", falsch.join("\n"));
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Was ein Gast ändern darf („Anmeldung verlangen“ ist aus). Jede ändernde Adresse steht hier oder in `NUR_ELTERN`:
    /// Eine neue muss jemand einordnen, sonst scheitert `gast_darf_nur_alltaegliches`
    const GAST_DARF: [&str; 42] = [
        "/api/startseite",
        "/api/logout", "/api/control", "/api/media", "/api/media/resolve", "/api/episodes", "/api/episodes/probe", "/api/offline", "/api/media/import-mupibox", "/api/setup/done",
        "/api/media/search", "/api/media/suggest", "/api/settings", "/api/playtime", "/api/playtime/action", "/api/announce", "/api/spotify/sync", "/api/spotify/sync/action",
        "/api/spotify/artist", "/api/suche/settings", "/api/suche/vorrat", "/api/suche/wuensche", "/api/wifi/onboard", "/api/wifi/connect", "/api/wifi/forget", "/api/wifi/restart",
        "/api/wifi/wps", "/api/bt", "/api/name", "/api/adresse", "/api/entwickler/anfrage", "/api/logs", "/api/speech", "/api/cover", "/api/bilder-foto", "/api/cover-suche",
        "/api/cover-holen", "/api/schaden", "/api/diagnose/senden", "/api/diagnose/seite", "/api/poweruser", "/api/diagnose",
    ];
    const NUR_ELTERN: [&str; 19] = [
        "/api/password", "/api/logout-others", "/api/sessions", "/api/login-required", "/api/tls", "/api/ha/enabled", "/api/ha/pairing", "/api/ha/clients/x", "/api/spotify/key",
        "/api/spotify/search", "/api/spotify/konto/start", "/api/spotify/konto/finish", "/api/spotify/konto/end", "/api/restore", "/api/restore/mupibox", "/api/update",
        "/api/system-update", "/api/reset", "/api/entwickler/freigabe",
    ];

    /// Inhalt, mit dem die Adresse bis zur Prüfung der Anmeldung kommt
    fn inhalt_fuer(pfad: &str) -> &'static str {
        match pfad {
            "/api/password" => r#"{"password":"fremdes-wort"}"#,
            "/api/sessions" => r#"{"id":"0123456789abcdef"}"#,
            "/api/login-required" => r#"{"required":false,"confirmed":true}"#,
            "/api/tls" => r#"{"action":"box"}"#,
            "/api/ha/enabled" => r#"{"on":true}"#,
            "/api/spotify/key" => r#"{"key":""}"#,
            "/api/spotify/search" => r#"{"clientId":"","clientSecret":""}"#,
            "/api/spotify/konto/start" => "{}",
            "/api/spotify/konto/finish" => r#"{"back":"x"}"#,
            "/api/restore" => r#"{"format":"x","media":{"items":[]},"settings":{}}"#,
            "/api/update" => r#"{"channel":"dev"}"#,
            "/api/entwickler/freigabe" => r#"{"kennung":"x","zahl":"x","von":0,"bis":0,"signatur":"x"}"#,
            "/api/reset" => r#"{"what":"library"}"#,
            _ => "{}",
        }
    }

    /// „Anmeldung verlangen“ ist aus: Ein Besucher kann die Eltern nicht aussperren und die Box nicht verstellen;
    /// Alltägliches geht wie bisher. Angemeldet geht alles
    #[tokio::test]
    async fn gast_darf_nur_alltaegliches() {
        let b = test_box("gast");
        let (session, csrf) = log_in(&b);
        b.web.auth.set_open(true).unwrap();
        let gast = b.web.auth.guest().unwrap();
        let gast_csrf = auth::csrf_of(&gast);
        let mut falsch = Vec::new();
        let dateien = || {
            let mut alle: Vec<_> = std::fs::read_dir(&b.dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.path().is_file()).map(|e| (e.file_name(), std::fs::read(e.path()).unwrap())).collect();
            alle.sort();
            alle
        };
        let vorher = dateien();
        for (methode, pfad) in alle_adressen().iter().filter(|(m, p)| m != "GET" && p.starts_with("/api/") && !OFFEN.contains(&p.as_str()) && !p.starts_with("/api/ha/v1")) {
            let (gast_darf, nur_eltern) = (GAST_DARF.contains(&pfad.as_str()), NUR_ELTERN.contains(&pfad.as_str()));
            if gast_darf == nur_eltern {
                falsch.push(format!("{pfad}: nicht eingeordnet"));
            } else if nur_eltern {
                let (status, _, text) = send(&b, req(methode, pfad, Some(&gast), Some(&gast_csrf), Some(inhalt_fuer(pfad)))).await;
                if status != StatusCode::FORBIDDEN || !text.contains("\"anmelden\":true") {
                    falsch.push(format!("{methode} {pfad} als Gast: {status} {text}"));
                }
            }
        }
        assert!(falsch.is_empty(), "{}", falsch.join("\n"));
        assert!(vorher == dateien(), "abgelehnt, und trotzdem etwas geschrieben");
        assert!(!b.web.auth.has_password() && b.web.auth.check(&session) && b.web.auth.is_open());
        // Einschalten macht es nur sicherer: Das darf auch ein Gast, und danach ist er draußen
        assert_eq!(send(&b, req("POST", "/api/login-required", Some(&gast), Some(&gast_csrf), Some(r#"{"required":true}"#))).await.0, StatusCode::OK);
        assert_eq!(send(&b, req("GET", "/api/state", Some(&gast), None, None)).await.0, StatusCode::UNAUTHORIZED);
        b.web.auth.set_open(true).unwrap();
        let gast = b.web.auth.guest().unwrap();
        let gast_csrf = auth::csrf_of(&gast);
        // Alltägliches geht, und wer angemeldet ist, darf auch das Heikle
        let (status, _, text) = send(&b, req("POST", "/api/playtime/action", Some(&gast), Some(&gast_csrf), Some(r#"{"action":"quatsch"}"#))).await;
        assert!(!text.contains("anmelden"), "{status} {text}");
        assert_eq!(send(&b, req("POST", "/api/password", Some(&session), Some(&csrf), Some(r#"{"password":"geheimes-wort"}"#))).await.0, StatusCode::OK);
        assert!(b.web.auth.has_password());
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Folgen einer Sendung in der Eltern-App: ansehen, auf der Box spielen, behalten und wieder löschen
    #[tokio::test]
    async fn folgen_ansehen_spielen_behalten() {
        let mut b = test_box("folgen");
        let (session, csrf) = log_in(&b);
        let liste = r#"{"items":[{"id":"p1","title":"Forscherfunk","category":"other","source":{"kind":"podcast","feed":"fixtures/podcast-beispiel.xml"}},{"id":"r1","title":"Wellenfunk","category":"other","source":{"kind":"radio","stream":"https://example.org/x.mp3"}}]}"#;
        std::fs::write(b.dir.join("media.json"), liste).unwrap();
        let get = |path: &str| req("GET", path, Some(&session), None, None);
        let post = |body: &str| req("POST", "/api/episodes", Some(&session), Some(&csrf), Some(body));
        let (status, _, body) = send(&b, get("/api/episodes?id=p1")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let v: Value = serde_json::from_str(&body).unwrap();
        let folgen = v["episodes"].as_array().unwrap();
        assert_eq!(folgen.len(), 3);
        assert_eq!((&folgen[0]["saveable"], &folgen[0]["saved"], &folgen[0]["done"]), (&json!(true), &json!(false), &json!(false)));
        let erste = folgen[0]["id"].as_str().unwrap().to_string();
        // ohne Folgen oder nicht da
        for id in ["r1", "weg"] {
            assert_eq!(send(&b, get(&format!("/api/episodes?id={id}"))).await.0, StatusCode::BAD_REQUEST, "{id}");
        }
        // spielen: geht an den Kern
        while b.remote.try_recv().is_ok() {}
        let spielen = format!(r#"{{"id":"p1","episode":"{erste}","action":"play"}}"#);
        assert_eq!(send(&b, post(&spielen)).await.0, StatusCode::OK);
        assert!(matches!(b.remote.try_recv(), Ok(Remote::PlayEpisode { item, .. }) if item == "p1"));
        // behalten: wartet auf das Laden; löschen nimmt es wieder heraus
        let (status, _, body) = send(&b, post(&spielen.replace("play", "keep"))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["offline"]["queued"], json!(1));
        assert_eq!(send(&b, post(&spielen.replace("play", "delete"))).await.0, StatusCode::OK);
        // Unsinn
        assert_eq!(send(&b, post(&spielen.replace("play", "tanzen"))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(&b, post(&spielen.replace(&erste, "gibt-es-nicht"))).await.0, StatusCode::BAD_REQUEST);
        // Zustand der Karte
        let (status, _, body) = send(&b, get("/api/offline")).await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("\"files\""), "{body}");
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Zwei Handys ändern verschiedene Tage der Spielzeit und verschiedene Such-Einstellungen: beides bleibt
    #[tokio::test]
    async fn zwei_handys_ueberschreiben_sich_nicht() {
        let mut b = test_box("zweihandys");
        let (session, csrf) = log_in(&b);
        // der Kern: speichert die Regeln wie der echte
        let datei = b.web.config.playtime_file();
        let (_, dummy) = tokio::sync::mpsc::unbounded_channel();
        let mut rx = std::mem::replace(&mut b.remote, dummy);
        tokio::spawn(async move {
            while let Some(r) = rx.recv().await {
                if let Remote::Playtime(cmd, reply) = r {
                    if let PlaytimeCmd::Rules(rules) = cmd {
                        std::fs::write(&datei, serde_json::to_vec(&rules).unwrap()).unwrap();
                    }
                    let _ = reply.send(Ok(()));
                }
            }
        });
        let put = |body: &str| req("PUT", "/api/playtime", Some(&session), Some(&csrf), Some(body));
        assert_eq!(send(&b, put(r#"{"limit":{"minutes":{"1":33}}}"#)).await.0, StatusCode::OK);
        assert_eq!(send(&b, put(r#"{"limit":{"minutes":{"4":44}}}"#)).await.0, StatusCode::OK);
        let minuten = crate::playtime::Rules::load(&b.web.config.playtime_file()).limit.minutes;
        assert_eq!((minuten[1], minuten[4]), (33, 44));
        // kein Tag 9, kein Unsinn
        for falsch in [r#"{"limit":{"minutes":{"9":5}}}"#, r#"{"limit":{"minutes":"viel"}}"#, "[]"] {
            assert_eq!(send(&b, put(falsch)).await.0, StatusCode::BAD_REQUEST, "{falsch}");
        }
        // Suche: zwei Änderungen nacheinander, beide bleiben
        let post = |body: &str| req("POST", "/api/suche/settings", Some(&session), Some(&csrf), Some(body));
        assert_eq!(send(&b, post(r#"{"playlists_per_day":3}"#)).await.0, StatusCode::OK);
        let (status, _, body) = send(&b, post(r#"{"background_seconds":45}"#)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!((&v["settings"]["playlists_per_day"], &v["settings"]["background_seconds"]), (&json!(3), &json!(45)));
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn page_is_locked_until_login() {
        let b = test_box("locked");
        // Die Seite selbst ist offen, mit strengen Sicherheitsregeln
        let (status, headers, body) = send(&b, req("GET", "/", None, None, None)).await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("app.js"));
        assert!(headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap().contains("frame-ancestors 'none'"));
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        // Jede Antwort nennt die Kennung der Seite (daran merkt eine offene ältere, dass sie neu laden muss)
        let (_, headers, _) = send(&b, req("GET", "/api/session", None, None, None)).await;
        assert_eq!(headers["x-seite"].len(), 16);
        // Alles andere nur angemeldet
        for (method, path) in [("GET", "/api/state"), ("GET", "/api/media"), ("GET", "/api/backup"), ("GET", "/api/logs"), ("GET", "/api/wifi"), ("GET", "/api/info"), ("GET", "/api/bilder"), ("GET", "/api/bilder/burg.svg"), ("GET", "/api/bilder-vorschau?bild=burg&anlass=aus"), ("DELETE", "/api/bilder-foto"), ("GET", "/api/system-update"), ("GET", "/api/suche"), ("GET", "/api/suche/playlists"), ("GET", "/api/speech"), ("GET", "/api/sessions"), ("GET", "/api/cover/0123456789abcdef.jpg")] {
            assert_eq!(send(&b, req(method, path, None, None, None)).await.0, StatusCode::UNAUTHORIZED, "{path}");
        }
        let fake = "ab".repeat(32);
        assert_eq!(send(&b, req("GET", "/api/state", Some(&fake), None, None)).await.0, StatusCode::UNAUTHORIZED);
        // Fremder Name der Box (DNS-Rebinding): abgewiesen
        let mut r = req("GET", "/", None, None, None);
        r.headers_mut().insert(header::HOST, HeaderValue::from_static("boese.example.com"));
        assert_eq!(send(&b, r).await.0, StatusCode::MISDIRECTED_REQUEST);
        // Falscher oder alter Einmal-Link
        let body = format!(r#"{{"token":"{}"}}"#, "0".repeat(64));
        assert_eq!(send(&b, req("POST", "/api/login/link", None, None, Some(&body))).await.0, StatusCode::UNAUTHORIZED);
        // Ohne Passwort kein Passwort-Login
        assert_eq!(send(&b, req("POST", "/api/login/password", None, None, Some(r#"{"password":"123456"}"#))).await.0, StatusCode::UNAUTHORIZED);
        // Code vom Display: falsch abgewiesen, richtig einmal angemeldet
        b.auth.magic_link();
        let code = b.auth.magic_code();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        assert_eq!(send(&b, req("POST", "/api/login/code", None, None, Some(&format!(r#"{{"code":"{wrong}"}}"#)))).await.0, StatusCode::UNAUTHORIZED);
        let body = format!(r#"{{"code":"{} {}"}}"#, &code[..3], &code[3..]);
        assert_eq!(send(&b, req("POST", "/api/login/code", None, None, Some(&body))).await.0, StatusCode::OK);
        assert_eq!(send(&b, req("POST", "/api/login/code", None, None, Some(&body))).await.0, StatusCode::UNAUTHORIZED);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn login_then_change_with_csrf_only() {
        let mut b = test_box("login");
        let link = b.auth.magic_link();
        let (status, headers, body) = send(&b, req("POST", "/api/login/link", None, None, Some(&format!(r#"{{"token":"{link}"}}"#)))).await;
        assert_eq!(status, StatusCode::OK);
        let cookie = headers[header::SET_COOKIE].to_str().unwrap().to_string();
        assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
        let session = cookie.split(';').next().unwrap().trim_start_matches("zepobox=").to_string();
        let csrf: Value = serde_json::from_str(&body).unwrap();
        let csrf = csrf["csrf"].as_str().unwrap().to_string();
        assert!(matches!(b.remote.try_recv(), Ok(Remote::LinkUsed)));
        // Der Link gilt nur einmal
        assert_eq!(send(&b, req("POST", "/api/login/link", None, None, Some(&format!(r#"{{"token":"{link}"}}"#)))).await.0, StatusCode::UNAUTHORIZED);

        // Lesen geht, Ändern nur mit dem CSRF-Token
        assert_eq!(send(&b, req("GET", "/api/state", Some(&session), None, None)).await.0, StatusCode::OK);
        let stop = r#"{"action":"stop"}"#;
        assert_eq!(send(&b, req("POST", "/api/control", Some(&session), None, Some(stop))).await.0, StatusCode::FORBIDDEN);
        assert_eq!(send(&b, req("POST", "/api/control", Some(&session), Some(&"0".repeat(64)), Some(stop))).await.0, StatusCode::FORBIDDEN);
        assert_eq!(send(&b, req("POST", "/api/control", Some(&session), Some(&csrf), Some(stop))).await.0, StatusCode::OK);
        assert!(matches!(b.remote.try_recv(), Ok(Remote::Stop)));
        assert_eq!(send(&b, req("POST", "/api/control", Some(&session), Some(&csrf), Some(r#"{"action":"rm -rf"}"#))).await.0, StatusCode::BAD_REQUEST);

        // Medienliste: Gutes wird gespeichert, Schlechtes nicht
        let good = r#"{"items":[{"id":"a1","artist":"","title":"Titel","category":"music","cover":"","source":{"kind":"radio","stream":"https://example.org/stream.mp3"}}]}"#;
        assert_eq!(send(&b, req("PUT", "/api/media", Some(&session), Some(&csrf), Some(good))).await.0, StatusCode::OK);
        assert!(matches!(b.remote.try_recv(), Ok(Remote::Reload)));
        let bad = good.replace("https://example.org/stream.mp3", "file:///etc/shadow");
        assert_eq!(send(&b, req("PUT", "/api/media", Some(&session), Some(&csrf), Some(&bad))).await.0, StatusCode::BAD_REQUEST);
        let (_, _, saved) = send(&b, req("GET", "/api/media", Some(&session), None, None)).await;
        assert!(saved.contains("example.org") && !saved.contains("shadow"));

        // Einstellungen werden begrenzt
        let (status, _, body) = send(&b, req("PUT", "/api/settings", Some(&session), Some(&csrf), Some(r#"{"volume_start":100,"volume_max":5,"idle_off_minutes":99999,"display_off_minutes":5}"#))).await;
        assert_eq!(status, StatusCode::OK);
        let s: ParentSettings = serde_json::from_str(&body).unwrap();
        assert!(s.volume_max >= 10 && s.volume_start <= s.volume_max && s.idle_off_minutes <= 240);

        // Themes: Liste nur angemeldet; nur bekannte Themes werden gespeichert; Bilder nur die eingebauten
        assert_eq!(send(&b, req("GET", "/api/themes", None, None, None)).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(send(&b, req("GET", "/api/themes/earth/background", None, None, None)).await.0, StatusCode::UNAUTHORIZED);
        let (status, _, list) = send(&b, req("GET", "/api/themes", Some(&session), None, None)).await;
        assert_eq!(status, StatusCode::OK);
        assert!(list.contains("\"Weltkugel\"") && !list.contains("spiderman"));
        let (status, headers, _) = send(&b, req("GET", "/api/themes/earth/background", Some(&session), None, None)).await;
        assert_eq!((status, headers[header::CONTENT_TYPE].to_str().unwrap()), (StatusCode::OK, "image/svg+xml"));
        assert_eq!(send(&b, req("GET", "/api/themes/..%2Fauth.json/background", Some(&session), None, None)).await.0, StatusCode::NOT_FOUND);
        for (theme, kept) in [("earth", "earth"), ("../auth", "sonnenhof")] {
            let body = format!(r#"{{"theme":"{theme}","volume_start":30,"volume_max":70,"idle_off_minutes":0,"display_off_minutes":0}}"#);
            let (_, _, body) = send(&b, req("PUT", "/api/settings", Some(&session), Some(&csrf), Some(&body))).await;
            assert_eq!(serde_json::from_str::<ParentSettings>(&body).unwrap().theme, kept);
        }

        // Spotify-Schlüssel: nur für die Box lesbar, nie zurückgegeben
        assert_eq!(send(&b, req("POST", "/api/spotify/key", Some(&session), Some(&csrf), Some(r#"{"key":" beispiel-schluessel-123 \n"}"#))).await.0, StatusCode::OK);
        assert_eq!(std::fs::read_to_string(b.dir.join("soloist.key")).unwrap(), "beispiel-schluessel-123\n");
        let (_, _, info) = send(&b, req("GET", "/api/spotify", Some(&session), None, None)).await;
        assert!(info.contains("\"hasKey\":true") && !info.contains("beispiel-schluessel"));
        let (_, _, backup) = send(&b, req("GET", "/api/backup", Some(&session), None, None)).await;
        assert!(!backup.contains("beispiel-schluessel") && backup.contains("zepobox-backup-1"));

        // Spotify-Suche: Zugangsdaten prüfen, speichern, nie zurückgeben; beide leer schaltet sie aus
        let search = |id: &str, secret: &str| format!(r#"{{"clientId":"{id}","clientSecret":"{secret}"}}"#);
        let (id, secret) = ("0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210");
        for (i, s) in [("zu-kurz", secret), (id, "x;y"), (id, id)] {
            assert_eq!(send(&b, req("POST", "/api/spotify/search", Some(&session), Some(&csrf), Some(&search(i, s)))).await.0, StatusCode::BAD_REQUEST);
        }
        let (status, _, body) = send(&b, req("POST", "/api/media/search", Some(&session), Some(&csrf), Some(r#"{"kind":"spotify","q":"Test"}"#))).await;
        assert!(status == StatusCode::BAD_REQUEST && body.contains("nicht eingerichtet"));
        assert_eq!(send(&b, req("POST", "/api/spotify/search", Some(&session), Some(&csrf), Some(&search(&id.to_uppercase(), secret)))).await.0, StatusCode::OK);
        assert!(crate::spotify_search::load(&b.dir.join("spotify-suche.json")).is_some_and(|k| k.client_id == id));
        let (_, _, info) = send(&b, req("GET", "/api/spotify", Some(&session), None, None)).await;
        assert!(info.contains("\"search\":true") && !info.contains(secret));
        let (_, _, backup) = send(&b, req("GET", "/api/backup", Some(&session), None, None)).await;
        assert!(!backup.contains(secret));
        assert_eq!(send(&b, req("POST", "/api/spotify/search", Some(&session), Some(&csrf), Some(&search("", "")))).await.0, StatusCode::OK);
        assert!(!b.dir.join("spotify-suche.json").exists());

        // Abmelden: die Sitzung gilt nicht mehr
        assert_eq!(send(&b, req("POST", "/api/logout", Some(&session), Some(&csrf), None)).await.0, StatusCode::OK);
        assert_eq!(send(&b, req("GET", "/api/state", Some(&session), None, None)).await.0, StatusCode::UNAUTHORIZED);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Anmelden wie mit dem QR-Code: (Sitzung, CSRF-Token)
    async fn login(b: &Box_) -> (String, String) {
        let link = b.auth.magic_link();
        let (_, headers, body) = send(b, req("POST", "/api/login/link", None, None, Some(&format!(r#"{{"token":"{link}"}}"#)))).await;
        let session = headers[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().trim_start_matches("zepobox=").to_string();
        let csrf = serde_json::from_str::<Value>(&body).unwrap()["csrf"].as_str().unwrap().to_string();
        (session, csrf)
    }

    /// Zertifikat, Name für Links und „Nur sichere Verbindung“
    #[tokio::test]
    async fn https_settings() {
        let b = test_box("https");
        let (session, csrf) = login(&b).await;
        let post = |body: &str| req("POST", "/api/tls", Some(&session), Some(&csrf), Some(body));
        // Das Zertifikat der Box darf jeder laden, den Rest nur Angemeldete; der Schlüssel steht nirgends
        let (status, headers, ca) = send(&b, req("GET", "/api/tls/ca.crt", None, None, None)).await;
        assert!(status == StatusCode::OK && ca.starts_with("-----BEGIN CERTIFICATE-----") && !ca.contains("KEY"));
        assert_eq!(headers[header::CONTENT_TYPE], "application/x-x509-ca-cert");
        assert_eq!(send(&b, req("GET", "/api/tls", None, None, None)).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(send(&b, req("POST", "/api/tls", Some(&session), None, Some(r#"{"action":"box"}"#))).await.0, StatusCode::FORBIDDEN);
        // Fremder Name: erst mit dem eigenen Zertifikat bekannt
        let named = |name: &str| {
            let mut r = req("GET", "/", None, None, None);
            r.headers_mut().insert(header::HOST, HeaderValue::from_str(name).unwrap());
            r
        };
        assert_eq!(send(&b, named("box.example.de")).await.0, StatusCode::MISDIRECTED_REQUEST);
        let (cert, key) = crate::https::tests::pretend("box.example.de");
        assert_eq!(send(&b, post(&json!({ "action": "upload", "cert": cert, "key": "x" }).to_string())).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(&b, post(&json!({ "action": "upload", "cert": cert, "key": key }).to_string())).await.0, StatusCode::OK);
        assert_eq!(send(&b, named("box.example.de")).await.0, StatusCode::OK);
        assert_eq!(send(&b, named("evil.example.de")).await.0, StatusCode::MISDIRECTED_REQUEST);
        let (_, _, info) = send(&b, req("GET", "/api/tls", Some(&session), None, None)).await;
        assert!(info.contains("box.example.de") && !info.contains("PRIVATE"));
        // nie im Backup
        assert!(!send(&b, req("GET", "/api/backup", Some(&session), None, None)).await.2.contains("PRIVATE KEY"));

        // Nur sichere Verbindung: http leitet um, die Schnittstelle antwortet dort nicht mehr
        assert_eq!(send(&b, post(r#"{"action":"only","on":true}"#)).await.0, StatusCode::OK);
        let (status, headers, _) = send(&b, req("GET", "/?x=1", None, None, None)).await;
        assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(headers[header::LOCATION].to_str().unwrap(), b.web.https.https_url("192.168.178.42") + "/?x=1");
        assert_eq!(send(&b, req("GET", "/api/state", Some(&session), None, None)).await.0, StatusCode::FORBIDDEN);
        assert_eq!(send(&b, req("GET", "/api/tls/ca.crt", None, None, None)).await.0, StatusCode::OK);
        // verschlüsselt geht alles, und das Cookie wird gegen ein sicheres getauscht
        let secure = |mut r: Request| {
            r.extensions_mut().insert(crate::https::Secure);
            r
        };
        let (status, headers, body) = send(&b, secure(req("GET", "/api/session", Some(&session), None, None))).await;
        assert!(status == StatusCode::OK && body.contains("\"loggedIn\":true"));
        let cookies: Vec<&str> = headers.get_all(header::SET_COOKIE).iter().map(|v| v.to_str().unwrap()).collect();
        assert!(cookies[0].starts_with("__Host-zepobox=") && cookies[0].contains("Secure"));
        assert!(cookies[1].starts_with("zepobox=;") && cookies[1].contains("Max-Age=0"));
        let mut r = secure(req("GET", "/api/state", None, None, None));
        r.headers_mut().insert(header::COOKIE, HeaderValue::from_str(&format!("__Host-zepobox={session}")).unwrap());
        assert_eq!(send(&b, r).await.0, StatusCode::OK);
        // zurück: Das Handy behält seine Anmeldung, auch über http und auch, wenn es dort schon als Gast galt
        let mut off = secure(req("POST", "/api/tls", None, Some(&csrf), Some(r#"{"action":"only","on":false}"#)));
        off.headers_mut().insert(header::COOKIE, HeaderValue::from_str(&format!("__Host-zepobox={session}")).unwrap());
        let (status, headers, _) = send(&b, off).await;
        assert_eq!(status, StatusCode::OK);
        let cookies: Vec<&str> = headers.get_all(header::SET_COOKIE).iter().map(|v| v.to_str().unwrap()).collect();
        assert!(cookies[0].starts_with(&format!("zepobox={session};")) && !cookies[0].contains("Secure"), "{cookies:?}");
        assert!(cookies[1].starts_with("__Host-zepobox=;") && cookies[1].contains("Max-Age=0"));
        b.web.auth.set_open(true).unwrap();
        let gast = b.web.auth.guest().unwrap();
        for paar in [format!("zepobox={gast}; __Host-zepobox={session}"), format!("__Host-zepobox={session}; zepobox={gast}")] {
            let mut r = secure(req("GET", "/api/session", None, None, None));
            r.headers_mut().insert(header::COOKIE, HeaderValue::from_str(&paar).unwrap());
            let (_, headers, body) = send(&b, r).await;
            assert!(body.contains("\"guest\":false"), "{body}");
            assert!(headers[header::SET_COOKIE].to_str().unwrap().starts_with(&format!("zepobox={session};")), "das Gast-Cookie ist ersetzt");
        }
        // (ein Gast bleibt ein Gast)
        assert!(send(&b, req("GET", "/api/session", Some(&gast), None, None)).await.2.contains("\"guest\":true"));
        b.web.auth.set_open(false).unwrap();
        assert_eq!(send(&b, post(r#"{"action":"box"}"#)).await.0, StatusCode::OK);
        assert_eq!(send(&b, named("box.example.de")).await.0, StatusCode::MISDIRECTED_REQUEST);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn spotify_konto_sync_and_abos() {
        let b = test_box("spotify-sync");
        let (session, csrf) = login(&b).await;
        let post = |path: &'static str, body: String| req("POST", path, Some(&session), Some(&csrf), Some(&body));
        // Ohne Zugangsdaten der Suche geht nichts
        let (status, _, body) = send(&b, post("/api/spotify/konto/start", "{}".into())).await;
        assert!(status == StatusCode::BAD_REQUEST && body.contains("Client ID"));
        let keys = r#"{"clientId":"0123456789abcdef0123456789abcdef","clientSecret":"fedcba9876543210fedcba9876543210"}"#;
        assert_eq!(send(&b, post("/api/spotify/search", keys.into())).await.0, StatusCode::OK);
        // Verbinden beginnen: zurück geht es verschlüsselt zur Box, unter der Adresse vom Einrichten
        let (_, _, info) = send(&b, req("GET", "/api/spotify", Some(&session), None, None)).await;
        let redirect = b.web.https.https_url("192.168.178.42") + "/spotify-callback";
        assert!(info.contains(&redirect) && info.contains("\"redirectChanged\":false"), "{info}");
        let (status, _, body) = send(&b, post("/api/spotify/konto/start", r#"{"suche":true}"#.into())).await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("192.168.178.42") && body.contains("spotify-callback") && body.contains("%7Esuche"), "{body}");
        // Rückweg: die Antwort von Spotify landet hinter dem „#“ der Eltern-App (auch ohne Anmeldung)
        let (status, headers, _) = send(&b, req("GET", "/spotify-callback?code=abc&state=zb-1~", None, None, None)).await;
        assert_eq!((status, headers[header::LOCATION].to_str().unwrap()), (StatusCode::SEE_OTHER, "/#spotify-back?code=abc&state=zb-1~"));
        assert!(body.contains("https://accounts.spotify.com/authorize?") && body.contains("playlist-read-private") && !body.contains("fedcba98"));
        // Rückkehr: abgebrochen, ohne Code, mit fremdem state
        for back in ["error=access_denied&state=x", "state=x", "code=abc&state=zb-erfunden~"] {
            let (status, _, _) = send(&b, post("/api/spotify/konto/finish", format!(r#"{{"back":"{back}"}}"#))).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{back}");
        }
        assert!(!b.dir.join("spotify-konto.json").exists());
        // Verbundenes Konto: der dauerhafte Zugang wird nie gezeigt und kommt nie ins Backup
        let konto = crate::spotify_konto::Konto { refresh_token: "geheimer-zugang-123".into(), name: "Familie".into(), scopes: String::new(), verbunden: 1, abgelehnt: false };
        std::fs::write(b.dir.join("spotify-konto.json"), serde_json::to_vec(&konto).unwrap()).unwrap();
        let (_, _, info) = send(&b, req("GET", "/api/spotify", Some(&session), None, None)).await;
        assert!(info.contains("\"name\":\"Familie\"") && !info.contains("geheimer-zugang"));
        let (_, _, backup) = send(&b, req("GET", "/api/backup", Some(&session), None, None)).await;
        assert!(!backup.contains("geheimer-zugang"));
        assert_eq!(send(&b, post("/api/spotify/konto/end", String::new())).await.0, StatusCode::OK);
        assert!(!b.dir.join("spotify-konto.json").exists());
        // Neue Client ID: das Konto gehört zur alten, es wird getrennt
        std::fs::write(b.dir.join("spotify-konto.json"), serde_json::to_vec(&konto).unwrap()).unwrap();
        let other = r#"{"clientId":"1123456789abcdef0123456789abcdef","clientSecret":"fedcba9876543210fedcba9876543210"}"#;
        assert_eq!(send(&b, post("/api/spotify/search", other.into())).await.0, StatusCode::OK);
        assert!(!b.dir.join("spotify-konto.json").exists());

        // Smart-Sync einstellen: Präfix mindestens zwei Zeichen, Abstand begrenzt
        assert_eq!(send(&b, post("/api/spotify/sync", r#"{"enabled":true,"prefix":"x","interval":15}"#.into())).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(&b, post("/api/spotify/sync", r#"{"enabled":false,"prefix":"Box ","interval":1}"#.into())).await.0, StatusCode::OK);
        let s = crate::spotify_sync::SyncSettings::load(&b.dir.join("spotify-sync.json"));
        assert_eq!((s.enabled, s.prefix.as_str(), s.interval), (false, "Box", 1440));
        // Künstler-Abos
        let abo = |id: &str, from: u32, to: u32| format!(r#"{{"action":"abo","abo":{{"id":"{id}","name":"Reihe","category":"audiobook","from":{from},"to":{to}}}}}"#);
        assert_eq!(send(&b, post("/api/spotify/sync/action", abo("../x", 1, 0))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(&b, post("/api/spotify/sync/action", abo("art1", 5, 2))).await.0, StatusCode::BAD_REQUEST);
        let (status, _, antwort) = send(&b, post("/api/spotify/sync/action", abo("art1", 2, 9))).await;
        assert!(status == StatusCode::OK && antwort.contains(r#""complete":false"#), "die Box kennt noch nicht alle Alben");
        assert_eq!(send(&b, post("/api/spotify/sync/action", abo("art1", 3, 0))).await.0, StatusCode::OK);
        let s = crate::spotify_sync::SyncSettings::load(&b.dir.join("spotify-sync.json"));
        assert_eq!(s.abos.len(), 1);
        assert_eq!((s.abos[0].from, s.abos[0].to), (3, 0));
        assert_eq!(send(&b, post("/api/spotify/sync/action", r#"{"action":"unabo","abo":{"id":"art1"}}"#.into())).await.0, StatusCode::OK);
        assert!(crate::spotify_sync::SyncSettings::load(&b.dir.join("spotify-sync.json")).abos.is_empty());
        assert_eq!(send(&b, post("/api/spotify/sync/action", r#"{"action":"rm"}"#.into())).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(&b, post("/api/spotify/artist", r#"{"id":"../../me"}"#.into())).await.0, StatusCode::BAD_REQUEST);

        // Medienliste: Speichern auf altem Stand wird abgewiesen (inzwischen hat der Abgleich gespeichert)
        let (_, _, media) = send(&b, req("GET", "/api/media", Some(&session), None, None)).await;
        let version = serde_json::from_str::<Value>(&media).unwrap()["version"].as_str().unwrap().to_string();
        let item = r#"{"id":"sp-a","title":"Folge","category":"audiobook","source":{"kind":"spotify","uri":"spotify:album:abc"},"sync":"spotify"}"#;
        let put = |items: &str, version: &str| req("PUT", "/api/media", Some(&session), Some(&csrf), Some(&format!(r#"{{"items":[{items}],"version":"{version}"}}"#)));
        assert_eq!(send(&b, put(item, "0000000000000000")).await.0, StatusCode::CONFLICT);
        assert_eq!(send(&b, put(&item.replace("\"sync\":\"spotify\"", "\"sync\":\"boese\""), &version)).await.0, StatusCode::BAD_REQUEST);
        let (status, _, body) = send(&b, put(item, &version)).await;
        assert_eq!(status, StatusCode::OK);
        assert_ne!(serde_json::from_str::<Value>(&body).unwrap()["version"].as_str().unwrap(), version);
        assert!(std::fs::read_to_string(b.dir.join("media.json")).unwrap().contains("\"sync\": \"spotify\""));
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn playtime_rules_and_actions() {
        let mut b = test_box("playtime");
        let link = b.auth.magic_link();
        let (_, headers, body) = send(&b, req("POST", "/api/login/link", None, None, Some(&format!(r#"{{"token":"{link}"}}"#)))).await;
        let session = headers[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().trim_start_matches("zepobox=").to_string();
        let csrf: Value = serde_json::from_str(&body).unwrap();
        let csrf = csrf["csrf"].as_str().unwrap().to_string();
        // der Kern antwortet (hier: ein Ersatz, der alles bestätigt und merkt, was kam)
        let (_, dummy) = tokio::sync::mpsc::unbounded_channel();
        let mut rx = std::mem::replace(&mut b.remote, dummy);
        let (seen_tx, mut seen) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(r) = rx.recv().await {
                if let Remote::Playtime(cmd, reply) = r {
                    let _ = seen_tx.send(cmd);
                    let _ = reply.send(Ok(()));
                }
            }
        });

        // ohne Anmeldung nichts, ohne CSRF keine Änderung
        assert_eq!(send(&b, req("GET", "/api/playtime", None, None, None)).await.0, StatusCode::UNAUTHORIZED);
        let quiet = r#"{"action":"quiet","minutes":30}"#;
        assert_eq!(send(&b, req("POST", "/api/playtime/action", Some(&session), None, Some(quiet))).await.0, StatusCode::FORBIDDEN);
        let (status, _, body) = send(&b, req("GET", "/api/playtime", Some(&session), None, None)).await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("\"rules\"") && body.contains("\"status\""));

        // Sofort-Aktionen: nur bekannte, Minuten 1–1440
        assert_eq!(send(&b, req("POST", "/api/playtime/action", Some(&session), Some(&csrf), Some(quiet))).await.0, StatusCode::OK);
        assert_eq!(seen.recv().await, Some(PlaytimeCmd::Quiet(30)));
        for bad in [r#"{"action":"quiet","minutes":0}"#, r#"{"action":"bonus","minutes":1441}"#, r#"{"action":"format","minutes":5}"#] {
            assert_eq!(send(&b, req("POST", "/api/playtime/action", Some(&session), Some(&csrf), Some(bad))).await.0, StatusCode::BAD_REQUEST, "{bad}");
        }
        assert_eq!(send(&b, req("POST", "/api/playtime/action", Some(&session), Some(&csrf), Some(r#"{"action":"clear"}"#))).await.0, StatusCode::OK);
        assert_eq!(seen.recv().await, Some(PlaytimeCmd::Clear));

        // Regeln: ungültige Zeitfenster abgelehnt, Werte begrenzt
        let mut rules = crate::playtime::Rules::default();
        rules.quiet.schedule[0] = vec![crate::playtime::Window { from: "19:30".into(), to: "19:30".into(), label: String::new() }];
        let text = serde_json::to_string(&rules).unwrap();
        assert_eq!(send(&b, req("PUT", "/api/playtime", Some(&session), Some(&csrf), Some(&text))).await.0, StatusCode::BAD_REQUEST);
        rules.quiet.schedule[0][0].to = "07:00".into();
        rules.limit.minutes[3] = 5000;
        let text = serde_json::to_string(&rules).unwrap();
        assert_eq!(send(&b, req("PUT", "/api/playtime", Some(&session), Some(&csrf), Some(&text))).await.0, StatusCode::OK);
        match seen.recv().await {
            Some(PlaytimeCmd::Rules(r)) => assert_eq!(r.limit.minutes[3], 1440),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn display_search_switches_releases_and_wishes() {
        let b = test_box("suche-web");
        let (session, csrf) = login(&b).await;
        for (path, body) in [("/api/suche/settings", "{}"), ("/api/suche/vorrat", r#"{"action":"clear"}"#), ("/api/suche/wuensche", r#"{"action":"all"}"#)] {
            assert_eq!(send(&b, req("POST", path, None, None, Some(body))).await.0, StatusCode::UNAUTHORIZED, "{path}");
            assert_eq!(send(&b, req("POST", path, Some(&session), None, Some(body))).await.0, StatusCode::FORBIDDEN, "{path}");
        }
        let post = |path: &str, body: &str| req("POST", path, Some(&session), Some(&csrf), Some(body));
        // Schalter: gespeichert und in Grenzen
        let (status, _, body) = send(&b, post("/api/suche/settings", r#"{"display":true,"pool":true,"playlists_per_day":200}"#)).await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("\"playlists_per_day\":20") && body.contains("\"display\":true"), "{body}");
        // Vorrat: ein Podcast ja, Radio und Unsinn nicht
        let add = |source: &str| format!(r#"{{"action":"add","title":"Forscherbande","source":{source}}}"#);
        assert_eq!(send(&b, post("/api/suche/vorrat", &add(r#"{"kind":"podcast","feed":"https://feeds.example/1"}"#))).await.0, StatusCode::OK);
        assert_eq!(send(&b, post("/api/suche/vorrat", &add(r#"{"kind":"radio","stream":"https://radio.example/1"}"#))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(&b, post("/api/suche/vorrat", &add(r#"{"kind":"podcast","feed":"file:///etc/passwd"}"#))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(&b, post("/api/suche/vorrat", r#"{"action":"remove","id":"gibtsnicht"}"#)).await.0, StatusCode::NOT_FOUND);
        assert_eq!(send(&b, post("/api/suche/vorrat", r#"{"action":"removeown","ident":"album:x"}"#)).await.0, StatusCode::NOT_FOUND);
        assert_eq!(send(&b, post("/api/suche/wuensche", r#"{"action":"approve","id":"gibtsnicht"}"#)).await.0, StatusCode::BAD_REQUEST);
        let (_, _, body) = send(&b, req("GET", "/api/suche", Some(&session), None, None)).await;
        assert!(body.contains("Forscherbande"));
        let (_, _, body) = send(&b, req("GET", "/api/state", Some(&session), None, None)).await;
        assert!(body.contains("\"wishes_open\":0"));
        assert_eq!(send(&b, post("/api/suche/vorrat", r#"{"action":"clear"}"#)).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn search_and_history_are_guarded() {
        let mut b = test_box("search");
        let link = b.auth.magic_link();
        let (_, headers, body) = send(&b, req("POST", "/api/login/link", None, None, Some(&format!(r#"{{"token":"{link}"}}"#)))).await;
        let session = headers[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().trim_start_matches("zepobox=").to_string();
        let csrf = serde_json::from_str::<Value>(&body).unwrap()["csrf"].as_str().unwrap().to_string();
        // der Kern sichert den Verlauf auf Zuruf
        let (_, dummy) = tokio::sync::mpsc::unbounded_channel();
        let mut rx = std::mem::replace(&mut b.remote, dummy);
        tokio::spawn(async move {
            while let Some(r) = rx.recv().await {
                if let Remote::SaveHistory(reply) = r {
                    let _ = reply.send(Ok(()));
                }
            }
        });

        // Suche: nur angemeldet und mit CSRF; nur bekannte Arten; mindestens zwei Zeichen (ohne Netz geprüft)
        let q = r#"{"kind":"radio","q":"Kinderradio"}"#;
        assert_eq!(send(&b, req("POST", "/api/media/search", None, None, Some(q))).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(send(&b, req("POST", "/api/media/search", Some(&session), None, Some(q))).await.0, StatusCode::FORBIDDEN);
        let (status, _, body) = send(&b, req("POST", "/api/media/search", Some(&session), Some(&csrf), Some(r#"{"kind":"radio","q":" K\u0000 "}"#))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.contains("zwei Buchstaben"));
        let status = send(&b, req("POST", "/api/media/search", Some(&session), Some(&csrf), Some(r#"{"kind":"file","q":"/etc/passwd"}"#))).await.0;
        assert!(status.is_client_error(), "{status}");

        // Verlauf: nur angemeldet; die Zahlen kommen aus der Datei der Box
        assert_eq!(send(&b, req("GET", "/api/history", None, None, None)).await.0, StatusCode::UNAUTHORIZED);
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let saved = json!({ "days": { today: { "lumi1": { "title": "Lumi 1", "artist": "Lumi", "seconds": 180, "count": 2 } } } });
        std::fs::write(b.dir.join("history.json"), saved.to_string()).unwrap();
        let (status, _, body) = send(&b, req("GET", "/api/history", Some(&session), None, None)).await;
        assert_eq!(status, StatusCode::OK);
        let report: Value = serde_json::from_str(&body).unwrap();
        assert_eq!((report["today_minutes"].as_u64(), report["today_count"].as_u64()), (Some(3), Some(2)));
        assert_eq!(report["week"].as_array().map(Vec::len), Some(7));
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn too_big_requests_are_refused() {
        let b = test_box("big");
        let link = b.auth.magic_link();
        let (_, headers, body) = send(&b, req("POST", "/api/login/link", None, None, Some(&format!(r#"{{"token":"{link}"}}"#)))).await;
        let session = headers[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().trim_start_matches("zepobox=").to_string();
        let csrf = serde_json::from_str::<Value>(&body).unwrap()["csrf"].as_str().unwrap().to_string();
        let huge = format!(r#"{{"items":[],"x":"{}"}}"#, "a".repeat(3 * 1024 * 1024));
        assert_eq!(send(&b, req("PUT", "/api/media", Some(&session), Some(&csrf), Some(&huge))).await.0, StatusCode::PAYLOAD_TOO_LARGE);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Backup einer MuPiBox einspielen und eines für sie herunterladen: hin und zurück bleibt alles, wie es war
    #[tokio::test]
    async fn backup_from_and_for_a_mupibox() {
        let mut b = test_box("mupibox");
        kern_bestaetigt(&mut b);
        let (session, csrf) = log_in(&b);
        let laden = async |b: &Box_| {
            let r = b.router.clone().oneshot(req("GET", "/api/backup/mupibox", Some(&session), None, None)).await.unwrap();
            assert_eq!(r.status(), StatusCode::OK);
            assert!(r.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().contains("mupibox_config_backup_"));
            axum::body::to_bytes(r.into_body(), 50_000_000).await.unwrap()
        };
        let einspielen = async |b: &Box_, zip: Vec<u8>, csrf: Option<&str>| {
            let mut r = req("POST", "/api/restore/mupibox", Some(&session), csrf, None);
            *r.body_mut() = Body::from(zip);
            send(b, r).await
        };
        // ohne Anmeldung gibt es die Datei nicht (darin stehen Zugangsdaten)
        assert_eq!(send(&b, req("GET", "/api/backup/mupibox", None, None, None)).await.0, StatusCode::UNAUTHORIZED);
        let media = r#"{"items":[{"id":"a1","artist":"Bande","title":"Folge 1","category":"audiobook","cover":"","source":{"kind":"spotify","uri":"spotify:album:A1"}},{"id":"a2","artist":"","title":"Sender","category":"other","cover":"","source":{"kind":"radio","stream":"https://radio.example/1"}}]}"#;
        std::fs::write(b.dir.join("media.json"), media).unwrap();
        let set = r#"{"volume_max":45,"bt_auto":true,"diagnose_gefragt":true,"led":{"pin":12,"max":80,"min":5},"display":{"brightness":60,"simple_view":true}}"#;
        assert_eq!(send(&b, req("PUT", "/api/settings", Some(&session), Some(&csrf), Some(set))).await.0, StatusCode::OK);
        let keys = crate::spotify_search::Keys { client_id: "0123456789abcdef0123456789abcdef".into(), client_secret: "fedcba9876543210fedcba9876543210".into(), ..Default::default() };
        std::fs::write(&b.web.config.spotify.search_file, serde_json::to_vec(&keys).unwrap()).unwrap();
        let zip = laden(&b).await;
        assert!(zip.starts_with(b"PK"));

        // alles weg, dann einspielen: Einträge, Einstellungen und der Zugang zu Spotify sind wieder da
        std::fs::write(b.dir.join("media.json"), r#"{"items":[]}"#).unwrap();
        std::fs::remove_file(&b.web.config.spotify.search_file).unwrap();
        // (Einstellungen zurück auf ab Werk; die Seite schickt nur Änderungen, also direkt in die Datei)
        // (die Einfache Ansicht kennt die MuPiBox nicht: Sie bleibt, wie sie auf dieser Box gerade ist)
        std::fs::write(b.web.config.parent_settings_file(), r#"{"diagnose_gefragt":true,"display":{"simple_view":true}}"#).unwrap();
        assert_eq!(einspielen(&b, zip.to_vec(), None).await.0, StatusCode::FORBIDDEN);
        assert_eq!(einspielen(&b, b"kein zip".to_vec(), Some(&csrf)).await.0, StatusCode::BAD_REQUEST);
        while b.remote.try_recv().is_ok() {}
        let (status, _, body) = einspielen(&b, zip.to_vec(), Some(&csrf)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!((v["items"].as_u64(), v["spotify"].as_str()), (Some(2), Some("neu")), "{body}");
        let list = MediaList::load(&b.dir.join("media.json")).unwrap();
        assert_eq!(list.items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Folge 1", "Sender"]);
        let (_, _, body) = send(&b, req("GET", "/api/settings", Some(&session), None, None)).await;
        let s: ParentSettings = serde_json::from_str(&body).unwrap();
        assert_eq!((s.volume_max, s.display.brightness, s.led.pin, s.diagnose_gefragt), (45, 60, 12, true));
        assert!(s.display.simple_view, "die Einfache Ansicht bleibt an");
        assert_eq!(s.bt_auto, ParentSettings::default().bt_auto, "das gibt es auf der MuPiBox nicht: bleibt, wie es hier ist");
        // (der Auftrag läuft im Test über den Ersatz-Kern: kurz auf ihn warten)
        let neu_geladen = async { while !matches!(b.remote.recv().await, Some(Remote::Reload)) {} };
        tokio::time::timeout(std::time::Duration::from_secs(5), neu_geladen).await.expect("das Display zeigt gleich die neue Bibliothek");
        // geht das Speichern nicht, bleibt alles, auch der Zugang und was nur die MuPiBox kennt
        std::fs::remove_file(&b.web.config.spotify.search_file).unwrap();
        std::fs::write(b.dir.join("media.json"), r#"{"items":[]}"#).unwrap();
        let sperre = b.web.config.parent_settings_file().with_extension("neu");
        std::fs::create_dir_all(sperre.join("x")).unwrap();
        let rest = std::fs::read(b.web.config.mupibox_rest_file()).unwrap();
        let (status, _, body) = einspielen(&b, zip.to_vec(), Some(&csrf)).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(body.contains("alles wie vorher"), "{body}");
        assert!(!b.web.config.spotify.search_file.exists() && MediaList::load(&b.dir.join("media.json")).unwrap().items.is_empty());
        assert_eq!(std::fs::read(b.web.config.mupibox_rest_file()).unwrap(), rest);
        std::fs::remove_dir_all(&sperre).unwrap();
        assert_eq!(einspielen(&b, zip.to_vec(), Some(&csrf)).await.0, StatusCode::OK);
        // noch einmal: der Zugang der Box bleibt ihrer
        let (_, _, body) = einspielen(&b, laden(&b).await.to_vec(), Some(&csrf)).await;
        assert!(body.contains("\"spotify\":\"bleibt\""), "{body}");
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn conflicts_hidden_wifi_and_restart() {
        let b = test_box("konflikte");
        let (session, csrf) = log_in(&b);
        let post = |path: &str, body: &str| req("POST", path, Some(&session), Some(&csrf), Some(body));
        std::fs::write(b.dir.join("media.json"), r#"{"items":[{"id":"a1","artist":"Bande","title":"Folge 1","category":"audiobook","cover":"","source":{"kind":"spotify","uri":"spotify:album:A1"}}]}"#).unwrap();
        std::fs::write(&b.web.config.spotify.sync_file, r#"{"from_playlists":["spotify:album:A1"]}"#).unwrap();
        let konto = |tage: u64| format!(r#"{{"refresh_token":"erfunden","verbunden":{}}}"#, crate::spotify_konto::jetzt() - tage * 86_400);
        std::fs::write(&b.web.config.spotify.konto_file, konto(170)).unwrap();
        let info = async || serde_json::from_str::<Value>(&send(&b, req("GET", "/api/spotify", Some(&session), None, None)).await.2).unwrap();
        let v = info().await;
        assert_eq!((v["conflicts"][0]["title"].as_str(), v["konto"]["login"]["state"].as_str()), (Some("Folge 1"), Some("soon")), "{v}");
        assert!(!v.to_string().contains("erfunden"), "der Zugang selbst geht nie an die Seite");
        let start = async || serde_json::from_str::<Value>(&send(&b, req("GET", "/api/state", Some(&session), None, None)).await.2).unwrap()["spotify_login"].clone();
        assert_eq!(start().await["state"], "soon");
        std::fs::write(&b.web.config.spotify.konto_file, konto(10)).unwrap();
        assert!(start().await.is_null(), "lange hin: kein Hinweis");
        assert_eq!(send(&b, post("/api/spotify/sync/action", r#"{"action":"adopt","uri":"spotify:album:B"}"#)).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(&b, post("/api/spotify/sync/action", r#"{"action":"adopt","uri":"spotify:album:A1"}"#)).await.0, StatusCode::OK);
        assert_eq!(MediaList::load(&b.dir.join("media.json")).unwrap().items[0].sync, crate::spotify_sync::MARK);
        assert!(info().await["conflicts"].as_array().unwrap().is_empty());
        // verstecktes Netz und neues Passwort gehen über „Verbinden“, dazu „WLAN neu starten“
        assert_eq!(send(&b, post("/api/wifi/connect", r#"{"ssid":"Unsichtbar","password":"kurz","secured":true}"#)).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(&b, post("/api/wifi/connect", r#"{"ssid":"Unsichtbar","password":"erfunden1","secured":true}"#)).await.0, StatusCode::OK);
        assert_eq!(send(&b, req("POST", "/api/wifi/restart", Some(&session), None, None)).await.0, StatusCode::FORBIDDEN);
        assert_eq!(send(&b, post("/api/wifi/restart", "{}")).await.0, StatusCode::OK);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn passwort_aendern_und_wegnehmen() {
        let b = test_box("passwort");
        let (session, csrf) = log_in(&b);
        let (anderes, _) = log_in(&b);
        let setzen = async |p: &str| send(&b, req("POST", "/api/password", Some(&session), Some(&csrf), Some(&json!({ "password": p }).to_string()))).await.0;
        let anmelden = async |p: &str| send(&b, req("POST", "/api/login/password", None, None, Some(&json!({ "password": p }).to_string()))).await.0;
        let drin = async |s: &str| send(&b, req("GET", "/api/state", Some(s), None, None)).await.0;
        assert_eq!(drin(&anderes).await, StatusCode::OK);
        // zu kurz: abgelehnt, und niemand fliegt raus
        assert_eq!(setzen("kurz").await, StatusCode::BAD_REQUEST);
        assert_eq!(drin(&anderes).await, StatusCode::OK);
        assert_eq!(setzen("Erfunden-Eins").await, StatusCode::OK);
        // dieses Gerät bleibt angemeldet, alle anderen nicht
        assert_eq!((drin(&session).await, drin(&anderes).await), (StatusCode::OK, StatusCode::UNAUTHORIZED));
        assert_eq!(anmelden("Erfunden-Eins").await, StatusCode::OK);
        // geändert: nur das neue gilt
        assert_eq!(setzen("Erfunden-Zwei").await, StatusCode::OK);
        assert_eq!((anmelden("Erfunden-Eins").await, anmelden("Erfunden-Zwei").await), (StatusCode::UNAUTHORIZED, StatusCode::OK));
        // leer: kein Passwort mehr, auch nicht das leere
        assert_eq!(setzen("").await, StatusCode::OK);
        assert_ne!(anmelden("Erfunden-Zwei").await, StatusCode::OK);
        assert_ne!(anmelden("").await, StatusCode::OK);
        assert!(!std::fs::read_to_string(b.dir.join("auth.json")).unwrap().contains("Erfunden"), "nie im Klartext");
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// „Display live“ ist ausgebaut: Für jedes Bild musste die Oberfläche alles noch einmal zeichnen
    #[tokio::test]
    async fn display_live_ist_weg() {
        let b = test_box("ohne-bild");
        let (cookie, _) = login(&b).await;
        assert_eq!(send(&b, req("GET", "/api/display/bild", Some(&cookie), None, None)).await.0, StatusCode::NOT_FOUND);
        assert!(!include_str!("../web/app.js").contains("displaylive"));
    }

    /// Name und Adresse sind zweierlei: Eine neue Adresse lässt den Namen in Ruhe
    #[tokio::test]
    async fn adresse_der_box_aendern() {
        let mut b = test_box("adresse");
        let (session, csrf) = log_in(&b);
        for schlecht in ["", "leos box", "küche", "zepobox"] {
            let body = json!({ "adresse": schlecht }).to_string();
            assert_eq!(send(&b, req("POST", "/api/adresse", Some(&session), Some(&csrf), Some(&body))).await.0, StatusCode::BAD_REQUEST, "{schlecht}");
        }
        assert!(b.remote.try_recv().is_err());
        assert_eq!(send(&b, req("POST", "/api/adresse", Some(&session), Some(&csrf), Some(r#"{"adresse":"Leos-Box.local"}"#))).await.0, StatusCode::OK);
        assert!(matches!(b.remote.try_recv(), Ok(Remote::RestartApp)));
        let info: Value = serde_json::from_str(&send(&b, req("GET", "/api/info", Some(&session), None, None)).await.2).unwrap();
        assert_eq!((info["host"].as_str(), info["host_im_netz"].as_str()), (Some("leos-box"), Some("")));
        assert!(!b.dir.join("name.txt").exists());
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn name_der_box_aendern() {
        let mut b = test_box("name");
        let (session, csrf) = log_in(&b);
        for schlecht in ["", "   ", "<b>Box</b>", "Zitat \" darin", "Pfad\\darin", &"x".repeat(31)] {
            let body = json!({ "name": schlecht }).to_string();
            assert_eq!(send(&b, req("POST", "/api/name", Some(&session), Some(&csrf), Some(&body))).await.0, StatusCode::BAD_REQUEST, "{schlecht}");
        }
        assert!(b.remote.try_recv().is_err(), "ein schlechter Name kommt nicht an");
        assert_eq!(send(&b, req("POST", "/api/name", Some(&session), Some(&csrf), Some(r#"{"name":"  Lumis   Höhle "}"#))).await.0, StatusCode::OK);
        assert!(matches!(b.remote.try_recv(), Ok(Remote::Rename(n)) if n == "Lumis Höhle"));
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn wlan_vergessen_und_eingebautes_aus() {
        let b = test_box("wlan-weg");
        let (session, csrf) = log_in(&b);
        let post = |path: &str, body: &str| req("POST", path, Some(&session), Some(&csrf), Some(body));
        let wlan = async || serde_json::from_str::<Value>(&send(&b, req("GET", "/api/wifi", Some(&session), None, None)).await.2).unwrap();
        let gespeichert = |v: &Value| v["networks"].as_array().unwrap().iter().any(|n| n["ssid"] == "Beispiel-WLAN" && n["saved"] != Value::Null && n["saved"] != false && n["saved"] != "");
        let vorher = wlan().await;
        assert!(gespeichert(&vorher) && vorher["ssid"] == "Beispiel-WLAN", "{vorher}");
        assert_eq!(send(&b, post("/api/wifi/forget", r#"{"name":""}"#)).await.0, StatusCode::BAD_REQUEST);
        // ein anderes Netz vergessen lässt dieses in Ruhe
        assert_eq!(send(&b, post("/api/wifi/forget", r#"{"name":"Nachbar-WLAN"}"#)).await.0, StatusCode::OK);
        assert!(gespeichert(&wlan().await));
        assert_eq!(send(&b, post("/api/wifi/forget", r#"{"name":"Beispiel-WLAN"}"#)).await.0, StatusCode::OK);
        let danach = wlan().await;
        assert!(!gespeichert(&danach) && danach["ssid"] == "", "{danach}");
        // eingebautes WLAN: aus und an, auch zweimal hintereinander; die Datei trägt es über den Neustart
        for off in [true, true, false, false] {
            assert_eq!(send(&b, post("/api/wifi/onboard", &json!({ "off": off }).to_string())).await.0, StatusCode::OK);
            assert_eq!((wlan().await["onboardOff"].as_bool(), b.web.config.onboard_wifi_off_file().exists()), (Some(off), off));
        }
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn kacheln_einer_mupibox_uebernehmen() {
        let mut b = test_box("kacheln");
        let (session, csrf) = log_in(&b);
        let liste = b.dir.join("media.json");
        std::fs::write(&liste, r#"{"items":[{"id":"a1","artist":"Bande","title":"Mein Name","category":"music","cover":"","source":{"kind":"spotify","uri":"spotify:album:beispielalbum1"}}]}"#).unwrap();
        let senden = async |data: &str| {
            let (status, _, text) = send(&b, req("POST", "/api/media/import-mupibox", Some(&session), Some(&csrf), Some(&json!({ "data": data }).to_string()))).await;
            (status, serde_json::from_str::<Value>(&text).unwrap_or_default())
        };
        let stand = std::fs::read_to_string(&liste).unwrap();
        assert_eq!(senden("keine Liste").await.0, StatusCode::BAD_REQUEST);
        assert_eq!(std::fs::read_to_string(&liste).unwrap(), stand);
        let data = r#"[{"type":"spotify","category":"audiobook","artist":"Erfundene Reihe","id":"beispielalbum1"},
            {"type":"spotify","category":"music","artist":"Erfundene Band","title":"Lieder","playlistid":"beispielliste1"},
            {"type":"radio","category":"other","artist":"Beispiel-Radio","id":"http://example.org/stream.mp3"},
            {"type":"library","category":"audiobook","artist":"Lokal","title":"X"}]"#;
        let (status, v) = senden(data).await;
        assert_eq!((status, v["added"].as_u64(), v["known"].as_u64()), (StatusCode::OK, Some(2), Some(1)), "{v}");
        assert_eq!(v["skipped"].as_array().unwrap().iter().filter_map(|s| s["count"].as_u64()).sum::<u64>(), 1, "{v}");
        assert_eq!(crate::diagnose::startseite::tests::zuletzt(), Some(crate::diagnose::ereignis::Ausloeser::MupiboxImport));
        // was schon da war, bleibt, wie die Eltern es benannt haben
        let l = MediaList::load(&liste).unwrap();
        assert_eq!((l.items.len(), l.items[0].title.as_str(), l.items[0].category.as_str()), (3, "Mein Name", "music"));
        // noch einmal: nichts doppelt
        let (_, v) = senden(data).await;
        assert_eq!((v["added"].as_u64(), v["known"].as_u64()), (Some(0), Some(3)), "{v}");
        assert_eq!(MediaList::load(&liste).unwrap().items.len(), 3);
        // die Box lädt genau einmal neu: nur, als etwas dazukam
        assert!(matches!(b.remote.try_recv(), Ok(Remote::Reload)));
        assert!(b.remote.try_recv().is_err());
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[tokio::test]
    async fn vorschlaege_fuer_kinder() {
        use crate::search::{Hit, Kind};
        let b = test_box("vorschlaege");
        let (session, csrf) = log_in(&b);
        let frage = async |kind: &str| {
            let (status, _, text) = send(&b, req("POST", "/api/media/suggest", Some(&session), Some(&csrf), Some(&json!({ "kind": kind }).to_string()))).await;
            (status, serde_json::from_str::<Value>(&text).unwrap_or_default())
        };
        let hit = |title: &str| Hit { title: title.into(), sub: "Testfunk".into(), cover: String::new(), category: String::new(), source: json!({ "kind": "radio", "stream": "https://example.org/x.mp3" }) };
        crate::search::vorschlaege_merken(Kind::Podcast, vec![hit("Erfundener Podcast")]);
        crate::search::vorschlaege_merken(Kind::Radio, vec![hit("Erfundenes Radio")]);
        // Podcasts und ARD haben dieselben Vorschläge
        for (kind, title) in [("podcast", "Erfundener Podcast"), ("ard", "Erfundener Podcast"), ("radio", "Erfundenes Radio")] {
            let (status, v) = frage(kind).await;
            assert_eq!((status, v["hits"][0]["title"].as_str()), (StatusCode::OK, Some(title)), "{kind}: {v}");
        }
        assert_eq!(frage("spotify").await.0, StatusCode::BAD_REQUEST);
        assert!(frage("unsinn").await.0.is_client_error());
        let _ = std::fs::remove_dir_all(&b.dir);
    }
}
