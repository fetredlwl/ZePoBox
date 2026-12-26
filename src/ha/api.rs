//! Die Endpunkte von `/api/ha/v1` (HTTPS, Port 8443) und der Server dazu.
//!
//! Rechte: `read` (Zustand, Ausgänge, Update, Bild vom Display), `control` (Wiedergabe, Lautstärke, Ausgang),
//! `notify` (Nachricht am Display, Ansage), `power` (Neustart, Ausschalten, Schlaftimer). Jede Antwort ist JSON,
//! jeder Fehler hat die Form `{"success":false,"error":…,"message":…}` mit dem Status aus dem Vertrag.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

use super::{ApiError, Client, Ha, tls};
use crate::media::{MediaList, Source};
use crate::remote::{Control, Remote, Snapshot};
use crate::state::now_secs;

/// Was das Display (und Home Assistant) kann – nur, was hier auch wirklich geht
const CAPABILITIES: [&str; 21] = [
    "play",
    "pause",
    "stop",
    "next",
    "previous",
    "seek",
    "set_volume",
    "mute",
    "unmute",
    "media_metadata",
    "outputs",
    "screenshot",
    "update",
    "message",
    "speak",
    "reboot",
    "poweroff",
    "sleep_timer",
    "media_browser",
    "provider_status",
    "search_events",
];
const MAX_SLEEP_MINUTES: u64 = 720;
const PAGE: usize = 50;

/// Wer anfragt (für die Bremse beim Koppeln)
#[derive(Clone, Copy)]
pub struct Peer(pub SocketAddr);

type Ctx = State<Arc<Ha>>;

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let mut res = (status, Json(json!({ "success": false, "error": self.error, "message": self.message }))).into_response();
        if let Some(secs) = self.retry_after
            && let Ok(v) = HeaderValue::from_str(&secs.to_string())
        {
            res.headers_mut().insert(header::RETRY_AFTER, v);
        }
        res
    }
}

type Answer = Result<Response, ApiError>;

fn success() -> Answer {
    Ok(Json(json!({ "success": true })).into_response())
}

fn accepted() -> Answer {
    Ok((StatusCode::ACCEPTED, Json(json!({ "success": true, "accepted": true }))).into_response())
}

/// Der JSON-Inhalt einer Anfrage (nur `application/json`, nur ein Objekt)
fn body(headers: &HeaderMap, bytes: &Bytes) -> Result<serde_json::Map<String, Value>, ApiError> {
    let json_type = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|t| t.trim_start().starts_with("application/json"));
    if !json_type {
        return Err(ApiError::new(400, "invalid_request", "The body must be JSON"));
    }
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(ApiError::new(400, "invalid_request", "The body is not a JSON object")),
    }
}

fn bearer(headers: &HeaderMap) -> String {
    let h = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or_default();
    match h.strip_prefix("Bearer ") {
        Some(t) if (20..=200).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"._~+/=-".contains(&b)) => t.to_string(),
        _ => String::new(),
    }
}

/// Angemeldet und mit dem nötigen Recht?
fn allowed(ha: &Ha, headers: &HeaderMap, scope: &str) -> Result<Client, ApiError> {
    let Some(client) = ha.client_by_token(&bearer(headers)) else {
        return Err(ApiError::new(401, "unauthorized", "Missing, invalid or revoked token"));
    };
    if !client.scopes.iter().any(|s| s == scope) {
        return Err(ApiError::new(403, "insufficient_scope", format!("This needs the right \"{scope}\"")));
    }
    Ok(client)
}

fn snapshot(ha: &Ha) -> Snapshot {
    ha.shared.read().map(|s| s.clone()).unwrap_or_default()
}

/// Ein Befehl an den Kern, mit Antwort (höchstens `secs` Sekunden warten)
async fn control(ha: &Ha, c: Control, secs: u64) -> Result<(), ApiError> {
    let (tx, rx) = oneshot::channel();
    if ha.remote.send(Remote::Control(c, tx)).is_err() {
        return Err(ApiError::new(503, "temporarily_unavailable", "The player does not answer"));
    }
    match tokio::time::timeout(Duration::from_secs(secs), rx).await {
        Ok(Ok(Ok(()))) => Ok(()),
        Ok(Ok(Err(why))) => Err(ApiError::new(409, "provider_unavailable", why)),
        _ => Err(ApiError::new(503, "temporarily_unavailable", "The player does not answer")),
    }
}

// ---------- Ohne Anmeldung ----------

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "api_version": 1 }))
}

async fn tls_ca(State(ha): Ctx) -> Response {
    match ha.identity() {
        Some(id) => ([(header::CONTENT_TYPE, "application/x-pem-file")], id.ca_pem().to_string()).into_response(),
        None => ApiError::new(404, "not_found", "No CA certificate").into_response(),
    }
}

// ---------- read ----------

/// Wo die Eltern-App ist (für „Besuchen“ in Home Assistant), mit dem Namen, unter dem Home Assistant die Box erreicht
fn web_url(ha: &Ha, headers: &HeaderMap) -> Value {
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let name = host.rsplit_once(':').map_or(host, |(h, p)| if p.bytes().all(|b| b.is_ascii_digit()) { h } else { host });
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return Value::Null;
    }
    let port = ha.config.web.port;
    Value::String(if port == 80 { format!("http://{name}/") } else { format!("http://{name}:{port}/") })
}

async fn info(State(ha): Ctx, headers: HeaderMap) -> Answer {
    allowed(&ha, &headers, "read")?;
    let version = std::fs::read_to_string("/opt/zepobox/VERSION").map(|s| s.trim().to_string()).unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into());
    Ok(Json(json!({
        "api_version": 1,
        "device_id": ha.device_id,
        "name": ha.config.device_name,
        "web_url": web_url(&ha, &headers),
        "product": "mupibox",
        "generation": "classic",
        "software_version": version,
        "manufacturer": "ZePoBox",
        "model": "ZePoBox",
        "capabilities": CAPABILITIES,
        "provider_status_providers": ["spotify", "podcast", "ard-sounds", "radio"],
        "tts": { "enabled": cfg!(target_os = "linux") || ha.config.simulate },
    }))
    .into_response())
}

fn provider(source: &str) -> Value {
    match source {
        "spotify" => json!("spotify"),
        "radio" => json!("radio"),
        "podcast" => json!("podcast"),
        "ard" => json!("ard-sounds"),
        _ => Value::Null,
    }
}

/// Sekunden seit 1970 → RFC 3339 in UTC
pub fn rfc3339(secs: u64) -> String {
    let (y, m, d) = crate::web::civil_from_days((secs / 86_400) as i64);
    let t = secs % 86_400;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", t / 3600, t / 60 % 60, t % 60)
}

pub fn sleep_json(left: u64) -> Value {
    if left == 0 {
        json!({ "active": false, "ends_at": null, "remaining_s": 0 })
    } else {
        json!({ "active": true, "ends_at": rfc3339(now_secs() + left), "remaining_s": left })
    }
}

/// WLAN-Signal in dBm aus /proc/net/wireless („wlan0: 0000   58.  -52.  -256 …“)
pub fn wifi_dbm(text: &str) -> Option<i64> {
    let line = text.lines().find(|l| l.trim_start().starts_with("wl"))?;
    let v: f64 = line.split_whitespace().nth(3)?.trim_end_matches('.').parse().ok()?;
    (-120.0..0.0).contains(&v).then_some(v as i64)
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// CPU, Temperatur, Arbeitsspeicher, Karte – nur was sich lesen lässt (sonst fehlt der Wert)
async fn metrics(ha: &Ha) -> Value {
    let mut out = serde_json::Map::new();
    let stat = read("/proc/stat");
    if let Some(line) = stat.lines().next() {
        let n: Vec<u64> = line.split_whitespace().skip(1).filter_map(|v| v.parse().ok()).collect();
        if n.len() >= 5 {
            let idle = n[3] + n[4];
            let total: u64 = n.iter().sum();
            if let Ok(mut before) = ha.cpu.lock() {
                let (bi, bt) = before.unwrap_or((0, 0));
                *before = Some((idle, total));
                let (di, dt) = (idle.saturating_sub(bi), total.saturating_sub(bt));
                if dt > 0 {
                    out.insert("cpu_percent".into(), json!(((dt - di.min(dt)) as f64 / dt as f64 * 1000.0).round() / 10.0));
                }
            }
        }
    }
    if let Ok(t) = read("/sys/class/thermal/thermal_zone0/temp").trim().parse::<f64>() {
        let c = t / 1000.0;
        if (-40.0..150.0).contains(&c) {
            out.insert("temperature_c".into(), json!((c * 10.0).round() / 10.0));
        }
    }
    let mem = read("/proc/meminfo");
    let kb = |k: &str| mem.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<f64>().ok());
    if let (Some(total), Some(avail)) = (kb("MemTotal:"), kb("MemAvailable:"))
        && total > 0.0
    {
        out.insert("ram_percent".into(), json!(((1.0 - avail / total) * 1000.0).round() / 10.0));
    }
    if cfg!(target_os = "linux")
        && let Ok(o) = tokio::process::Command::new("df").args(["-P", "/"]).output().await
    {
        let text = String::from_utf8_lossy(&o.stdout);
        if let Some(pct) = text.lines().nth(1).and_then(|l| l.split_whitespace().nth(4)).and_then(|p| p.trim_end_matches('%').parse::<f64>().ok()) {
            out.insert("disk_percent".into(), json!(pct));
        }
    }
    Value::Object(out)
}

async fn state(State(ha): Ctx, headers: HeaderMap) -> Answer {
    allowed(&ha, &headers, "read")?;
    let s = snapshot(&ha);
    let loaded = !s.state.is_empty();
    let title = if s.track.is_empty() { &s.album } else { &s.track };
    // (Bilder von Spotify nimmt die Integration direkt, alle anderen holt sie bei der Box)
    let direct = s.cover.starts_with("https://i.scdn.co/") || s.cover.starts_with("https://mosaic.scdn.co/");
    let cover = match &s.cover_file {
        _ if direct && s.cover.len() <= 2048 => json!(s.cover),
        Some(_) => json!("/api/ha/v1/media/cover/current"),
        None => Value::Null,
    };
    let secs = |ms: u64| if ms > 0 && !s.live { json!(ms / 1000) } else { Value::Null };
    let playback = json!({
        "state": match s.state.as_str() {
            "" => "idle",
            "playing" => "playing",
            "loading" => "buffering",
            _ => "paused",
        },
        "provider": if loaded { provider(&s.source) } else { Value::Null },
        "title": if loaded && !title.is_empty() { json!(title) } else { Value::Null },
        "artist": if loaded && !s.artist.is_empty() { json!(s.artist) } else { Value::Null },
        "album": if loaded && !s.album.is_empty() { json!(s.album) } else { Value::Null },
        "media_id": null,
        "duration": if loaded { secs(s.duration_ms) } else { Value::Null },
        "position": if loaded && !s.live { json!(s.position_ms / 1000) } else { Value::Null },
        "cover_url": cover,
        "volume": s.volume,
        "muted": s.muted,
    });
    let uptime = read("/proc/uptime").split_whitespace().next().and_then(|v| v.parse::<f64>().ok()).map(|v| v as u64);
    let power_state = if s.state == "playing" {
        Some("playing")
    } else if !s.display_on {
        Some("display_off")
    } else if loaded {
        Some("in_use")
    } else {
        Some("idle")
    };
    let mut device = json!({
        "battery_percent": null,
        "charging": null,
        "wifi_signal_dbm": wifi_dbm(&read("/proc/net/wireless")),
        "ip_address": if s.ip.is_empty() { Value::Null } else { json!(s.ip) },
        "uptime_seconds": uptime,
    });
    if let Some(p) = power_state {
        device["power_state"] = json!(p);
    }
    Ok(Json(json!({
        "playback": playback,
        "device": device,
        "metrics": metrics(&ha).await,
        "sleep_timer": sleep_json(s.sleep_left),
    }))
    .into_response())
}

/// Die Ausgänge: der Lautsprecher der Box und die gekoppelten Kopfhörer
async fn outputs_list(ha: &Ha) -> Vec<Value> {
    let bt = ha.bt.status().await;
    let any = bt.paired.iter().any(|d| d.connected);
    let mut list = vec![json!({ "id": "box", "name": "Box", "subtitle": "Lautsprecher", "selectable": true, "available": true, "active": !any })];
    for d in &bt.paired {
        list.push(json!({
            "id": d.mac,
            "name": d.name,
            "subtitle": if d.connected { "Bluetooth" } else if bt.powered { "Bluetooth (aus)" } else { "Bluetooth ist aus" },
            "selectable": true,
            "available": bt.powered,
            "active": d.connected,
        }));
    }
    list
}

async fn outputs(State(ha): Ctx, headers: HeaderMap) -> Answer {
    allowed(&ha, &headers, "read")?;
    Ok(Json(json!({ "targets": outputs_list(&ha).await })).into_response())
}

async fn outputs_select(State(ha): Ctx, headers: HeaderMap, bytes: Bytes) -> Answer {
    allowed(&ha, &headers, "control")?;
    let b = body(&headers, &bytes)?;
    let Some(target) = b.get("target_id").and_then(Value::as_str).filter(|t| !t.is_empty()) else {
        return Err(ApiError::new(400, "invalid_request", "target_id is missing"));
    };
    let bt = ha.bt.status().await;
    let result = if target == "box" {
        let mut r = Ok(());
        for d in bt.paired.iter().filter(|d| d.connected) {
            r = r.and(ha.bt.disconnect(&d.mac).await);
        }
        r
    } else {
        let Some(device) = bt.paired.iter().find(|d| d.mac == target) else {
            return Err(ApiError::new(400, "invalid_value", "Unknown output"));
        };
        if !bt.powered {
            return Err(ApiError::new(409, "provider_unavailable", "Bluetooth is switched off on the box"));
        }
        match tokio::time::timeout(Duration::from_secs(45), ha.bt.connect(&device.mac)).await {
            Ok(r) => r,
            Err(_) => Err(anyhow::anyhow!("Zeit abgelaufen")),
        }
    };
    let _ = ha.remote.send(Remote::OutputChanged);
    match result {
        Ok(()) => success(),
        Err(e) => {
            log::info!("Home Assistant: Ausgang {target}: {e:#}");
            Err(ApiError::new(409, "provider_unavailable", "The device was not found - is it switched on?"))
        }
    }
}

/// GET /update: gibt es eine neuere Version? (installiert wird nur in der Eltern-App)
async fn update(State(ha): Ctx, headers: HeaderMap) -> Answer {
    allowed(&ha, &headers, "read")?;
    let installed = crate::web::installed_version();
    let Ok(kanaele) = crate::kanal::auf_github(&ha.http, crate::kanal::STUNDE).await else {
        return Err(ApiError::new(503, "temporarily_unavailable", "The versions could not be read (internet?)"));
    };
    let eigener = crate::kanal::eigener();
    let latest = kanaele.neueste.into_iter().find(|v| v.kanal == eigener);
    Ok(Json(json!({
        "update_available": latest.as_ref().is_some_and(|v| v.version != installed && !crate::kanal::verlassen(v)),
        "channel": eigener.api_name(),
        "installed": installed,
        "release": latest.map_or(Value::Null, |v| json!({ "version": v.version })),
    }))
    .into_response())
}

/// GET /screenshot: was das Display zeigt (PNG). Nie, solange es einen Code oder den Eltern-QR-Code zeigt.
async fn screenshot(State(ha): Ctx, headers: HeaderMap) -> Response {
    if let Err(e) = allowed(&ha, &headers, "read") {
        return e.into_response();
    }
    match ha.picture().await {
        Ok(png) => ([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "no-store")], png.to_vec()).into_response(),
        Err(true) => ApiError::new(409, "provider_unavailable", "The display shows a code or a login link").into_response(),
        Err(false) => ApiError::new(503, "temporarily_unavailable", "No picture of the display").into_response(),
    }
}

#[derive(serde::Deserialize)]
struct EventsQuery {
    #[serde(default)]
    after: String,
}

/// GET /search_events?after=<Nummer>: was das Kind über die Suche geholt, entfernt oder sich gewünscht hat
async fn search_events(State(ha): Ctx, headers: HeaderMap, Query(q): Query<EventsQuery>) -> Answer {
    allowed(&ha, &headers, "read")?;
    let after = q.after.parse::<u64>().unwrap_or(0);
    let events = ha.suche.events();
    let last = events.last().map_or(0, |e| e.id);
    let page = web_url(&ha, &headers);
    let list: Vec<Value> = events
        .into_iter()
        .filter(|e| e.id > after)
        .map(|e| {
            let mut v = json!({ "id": e.id, "at": rfc3339(e.at), "what": e.what, "kind": e.ding.art, "name": e.ding.name, "artist": e.ding.artist, "category": e.category });
            if !e.playlist.is_empty() {
                v["playlist"] = json!(e.playlist);
            }
            // (ein Wunsch: mit dem Link zur Seite, auf der die Eltern ihn freigeben)
            if e.what == "wish"
                && let Some(url) = page.as_str()
            {
                v["url"] = json!(format!("{url}#/wuensche"));
            }
            v
        })
        .collect();
    Ok(Json(json!({ "events": list, "last_id": last })).into_response())
}

/// GET /providers/status: welche Quellen eingerichtet sind (ohne Konten, Schlüssel oder Adressen)
async fn providers(State(ha): Ctx, headers: HeaderMap) -> Answer {
    allowed(&ha, &headers, "read")?;
    let s = snapshot(&ha);
    let spotify = match s.spotify.as_str() {
        "ready" => json!({ "state": "connected", "enabled": true, "configured": true, "connected": true }),
        "off" => json!({ "state": "disabled", "enabled": false }),
        "nokey" => json!({ "state": "not_configured", "enabled": true, "configured": false }),
        "notpaired" => json!({ "state": "configured", "enabled": true, "configured": true, "connected": false }),
        _ => json!({ "state": "unavailable", "enabled": true }),
    };
    let net = if s.ssid.is_empty() { "unavailable" } else { "configured" };
    Ok(Json(json!({
        "spotify": spotify,
        "podcast": { "state": net, "enabled": true },
        "ard-sounds": { "state": net, "enabled": true },
        "radio": { "state": net, "enabled": true },
    }))
    .into_response())
}

// ---------- Medien: Kategorien › Künstler › Einträge ----------

/// Undurchsichtige, feste ID (64 Hex) für einen Knoten der Bibliothek
fn node_id(kind: &str, key: &str) -> String {
    crate::auth::hex(&Sha256::digest(format!("zepobox-media:{kind}:{key}").as_bytes()))
}

/// Ein Titel, den Home Assistant annimmt (nie leer, nicht zu lang)
fn shown_title(t: &str) -> String {
    let t = super::clean_text(t, 200, false);
    if t.is_empty() { "Ohne Titel".into() } else { t }
}

fn source_provider(s: &Source) -> &'static str {
    match s {
        Source::Spotify { .. } => "spotify",
        Source::Podcast { .. } => "podcast",
        Source::Ard { .. } => "ard-sounds",
        Source::Radio { .. } => "radio",
    }
}

/// Die Einträge unter `parent` (root: die Kategorien bzw. gleich die Künstler, wenn es nur eine gibt)
pub fn browse_children(media: &MediaList, parent: &str) -> Option<Vec<Value>> {
    let category_name = |c: &str| match c {
        "audiobook" => "Hörspiele",
        "music" => "Musik",
        _ => "Radio & Podcasts",
    };
    let artists_of = |c: &str| -> Vec<Value> {
        media
            .artists(c)
            .into_iter()
            .filter_map(|a| {
                let first = a.items.first().and_then(|id| media.item(id))?;
                if a.items.len() == 1 {
                    let i = first;
                    return Some(json!({ "id": node_id("item", &i.id), "title": shown_title(&i.title), "provider": source_provider(&i.source), "kind": "album", "can_play": true, "can_expand": false }));
                }
                Some(json!({ "id": node_id("artist", &format!("{c}/{}", a.name)), "title": shown_title(&a.name), "provider": source_provider(&first.source), "kind": "directory", "can_play": false, "can_expand": true }))
            })
            .collect()
    };
    let categories = media.categories();
    if parent == "root" {
        if categories.len() == 1 {
            return Some(artists_of(categories[0]));
        }
        return Some(
            categories
                .iter()
                .filter_map(|c| {
                    let first = media.items.iter().find(|i| i.category == *c)?;
                    Some(json!({ "id": node_id("category", c), "title": category_name(c), "provider": source_provider(&first.source), "kind": "directory", "can_play": false, "can_expand": true }))
                })
                .collect(),
        );
    }
    for c in &categories {
        if node_id("category", c) == parent {
            return Some(artists_of(c));
        }
        for a in media.artists(c) {
            if node_id("artist", &format!("{c}/{}", a.name)) == parent {
                return Some(
                    a.items
                        .iter()
                        .filter_map(|id| media.item(id))
                        .map(|i| json!({ "id": node_id("item", &i.id), "title": shown_title(&i.title), "provider": source_provider(&i.source), "kind": "album", "can_play": true, "can_expand": false }))
                        .collect(),
                );
            }
        }
    }
    None
}

fn valid_media_id(id: &str, root: bool) -> bool {
    (root && id == "root") || (id.len() == 64 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

fn media(ha: &Ha) -> MediaList {
    MediaList::load(&ha.config.media_file()).unwrap_or_default()
}

#[derive(serde::Deserialize)]
struct BrowseQuery {
    parent: Option<String>,
    offset: Option<String>,
}

async fn browse(State(ha): Ctx, headers: HeaderMap, Query(q): Query<BrowseQuery>) -> Answer {
    allowed(&ha, &headers, "read")?;
    let parent = q.parent.unwrap_or_else(|| "root".into());
    let offset: usize = q.offset.as_deref().unwrap_or("0").parse().map_err(|_| ApiError::new(400, "invalid_value", "Invalid offset"))?;
    if !valid_media_id(&parent, true) || offset > 1_000_000 {
        return Err(ApiError::new(400, "invalid_value", "Invalid media ID"));
    }
    let Some(all) = browse_children(&media(&ha), &parent) else {
        return Err(ApiError::new(404, "not_found", "Unknown media ID"));
    };
    let items: Vec<Value> = all.iter().skip(offset).take(PAGE).cloned().collect();
    let next = (offset + items.len() < all.len() && !items.is_empty()).then_some(offset + items.len());
    Ok(Json(json!({ "items": items, "next_offset": next })).into_response())
}

/// GET /media/cover/current: das Bild zu dem, was gerade läuft (verkleinert, wie am Display)
async fn current_cover(State(ha): Ctx, headers: HeaderMap) -> Answer {
    allowed(&ha, &headers, "read")?;
    let missing = || ApiError::new(404, "not_found", "No cover for what plays now");
    let file = snapshot(&ha).cover_file.ok_or_else(missing)?;
    let kind = if file.extension().is_some_and(|e| e == "png") { "image/png" } else { "image/jpeg" };
    let bytes = tokio::fs::read(file).await.map_err(|_| missing())?;
    Ok(([(header::CONTENT_TYPE, kind)], bytes).into_response())
}

async fn media_play(State(ha): Ctx, headers: HeaderMap, bytes: Bytes) -> Answer {
    allowed(&ha, &headers, "control")?;
    let b = body(&headers, &bytes)?;
    let id = b.get("id").and_then(Value::as_str).unwrap_or_default();
    if !valid_media_id(id, false) {
        return Err(ApiError::new(400, "invalid_value", "Invalid media ID"));
    }
    // (jedes Mal neu nachgesehen: nur, was jetzt in der Bibliothek steht)
    let list = media(&ha);
    let Some(item) = list.items.iter().find(|i| node_id("item", &i.id) == id) else {
        return Err(ApiError::new(404, "not_found", "Unknown media ID"));
    };
    control(&ha, Control::Item(item.id.clone()), 20).await?;
    success()
}

// ---------- control ----------

async fn control_route(State(ha): Ctx, headers: HeaderMap, bytes: Bytes) -> Answer {
    if bearer(&headers).is_empty() || ha.client_by_token(&bearer(&headers)).is_none() {
        return Err(ApiError::new(401, "unauthorized", "Missing, invalid or revoked token"));
    }
    let b = body(&headers, &bytes)?;
    let Some(command) = b.get("command").and_then(Value::as_str) else {
        return Err(ApiError::new(400, "invalid_request", "command is missing"));
    };
    // (Neustart und Ausschalten nur über /power)
    if command == "restart" || command == "shutdown" {
        return Err(ApiError::new(422, "unsupported_command", "Restart and shutdown go through POST /power"));
    }
    let client = allowed(&ha, &headers, "control")?;
    let c = match command {
        "play" => Control::Play,
        "pause" => Control::Pause,
        "stop" => Control::Stop,
        "next" => Control::Next,
        "previous" => Control::Previous,
        "mute" => Control::Mute(true),
        "unmute" => Control::Mute(false),
        "set_volume" => match b.get("value").and_then(Value::as_u64).filter(|v| *v <= 100) {
            Some(v) if b.get("value").is_some_and(|x| x.is_u64()) => Control::Volume(v as u8),
            _ => return Err(ApiError::new(400, "invalid_value", "Volume must be an integer between 0 and 100")),
        },
        "seek" => match b.get("position").and_then(Value::as_f64).filter(|p| p.is_finite() && *p >= 0.0 && *p < 1e7) {
            Some(p) => Control::Seek((p * 1000.0) as u64),
            None => return Err(ApiError::new(400, "invalid_value", "position must be a number of seconds, 0 or more")),
        },
        other => return Err(ApiError::new(422, "unsupported_command", format!("Unknown command \"{}\"", crate::ha::clean_text(other, 30, false)))),
    };
    log::info!("Home Assistant „{}“: {command}", client.client_name);
    control(&ha, c, 10).await?;
    success()
}

// ---------- notify ----------

async fn message(State(ha): Ctx, headers: HeaderMap, bytes: Bytes) -> Answer {
    let client = allowed(&ha, &headers, "notify")?;
    let b = body(&headers, &bytes)?;
    let text = super::clean_text(b.get("message").and_then(Value::as_str).unwrap_or_default(), 1000, true);
    if text.is_empty() {
        return Err(ApiError::new(400, "invalid_request", "message is missing"));
    }
    if text.chars().count() > 300 {
        return Err(ApiError::new(400, "invalid_value", "message is longer than 300 characters"));
    }
    let title = super::clean_text(b.get("title").and_then(Value::as_str).unwrap_or_default(), 60, false);
    let ms = b.get("duration_ms").and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(8000.0);
    let seconds = (ms / 1000.0).clamp(2.0, 60.0).round() as u64;
    log::info!("Home Assistant „{}“: Nachricht am Display ({} Zeichen)", client.client_name, text.chars().count());
    let _ = ha.remote.send(Remote::HaMessage { title, text, seconds });
    success()
}

async fn speak(State(ha): Ctx, headers: HeaderMap, bytes: Bytes) -> Answer {
    let client = allowed(&ha, &headers, "notify")?;
    let b = body(&headers, &bytes)?;
    let text = super::clean_text(b.get("text").and_then(Value::as_str).unwrap_or_default(), 1000, false);
    if text.is_empty() {
        return Err(ApiError::new(400, "invalid_request", "text is missing"));
    }
    if text.chars().count() > 300 {
        return Err(ApiError::new(400, "invalid_value", "text is longer than 300 characters"));
    }
    if crate::sprache::speaking() {
        return Err(ApiError::new(409, "provider_unavailable", "The box is speaking already"));
    }
    crate::sprache::prepare(&ha.http, &text, ha.config.simulate).await.map_err(|e| ApiError::new(503, "provider_unavailable", e))?;
    log::info!("Home Assistant „{}“: Ansage ({} Zeichen)", client.client_name, text.chars().count());
    let _ = ha.remote.send(Remote::Say(text));
    accepted()
}

// ---------- power ----------

async fn power(State(ha): Ctx, headers: HeaderMap, bytes: Bytes) -> Answer {
    let client = allowed(&ha, &headers, "power")?;
    let b = body(&headers, &bytes)?;
    let reboot = match b.get("action").and_then(Value::as_str) {
        Some("reboot") => true,
        Some("poweroff") => false,
        _ => return Err(ApiError::new(400, "invalid_value", "action must be reboot or poweroff")),
    };
    log::warn!("Home Assistant „{}“: {}", client.client_name, if reboot { "Neustart" } else { "Ausschalten" });
    let remote = ha.remote.clone();
    // (einen Moment nach der Antwort, damit sie noch ankommt)
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let _ = remote.send(Remote::Power(reboot));
    });
    accepted()
}

async fn sleep_timer(State(ha): Ctx, headers: HeaderMap, bytes: Bytes) -> Answer {
    let client = allowed(&ha, &headers, "power")?;
    let b = body(&headers, &bytes)?;
    if b.len() != 1 || !b.contains_key("minutes") {
        return Err(ApiError::new(400, "invalid_request", "The only field is minutes"));
    }
    let minutes = match &b["minutes"] {
        Value::Number(n) if n.is_u64() && n.as_u64().is_some_and(|m| m <= MAX_SLEEP_MINUTES) => n.as_u64().unwrap_or(0),
        Value::Number(_) => return Err(ApiError::new(400, "invalid_value", "minutes must be an integer from 0 to 720")),
        _ => return Err(ApiError::new(400, "invalid_request", "minutes must be an integer")),
    };
    if ha.remote.send(Remote::Sleep(minutes as u32)).is_err() {
        return Err(ApiError::new(503, "temporarily_unavailable", "The timer could not be changed"));
    }
    log::info!("Home Assistant „{}“: Schlaftimer {}", client.client_name, if minutes == 0 { "aus".into() } else { format!("{minutes} min") });
    Ok(Json(json!({ "success": true, "sleep_timer": sleep_json(minutes * 60) })).into_response())
}

// ---------- Koppeln ----------

async fn pair_start(State(ha): Ctx, Extension(Peer(peer)): Extension<Peer>, headers: HeaderMap, bytes: Bytes) -> Answer {
    let b = body(&headers, &bytes)?;
    let text = |k: &str| b.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let requested: Vec<String> = match b.get("requested_scopes") {
        None => vec!["read".into(), "control".into()],
        Some(Value::Array(list)) if list.iter().all(Value::is_string) => list.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
        Some(_) => return Err(ApiError::new(400, "invalid_value", "requested_scopes must be a list of names")),
    };
    let (pairing_id, expires) = ha.pair_start(&peer.ip().to_string(), &text("client_id"), &text("client_name"), &requested)?;
    Ok(Json(json!({ "pairing_id": pairing_id, "expires_in": expires, "code_length": 6, "confirmation": "display_code" })).into_response())
}

async fn pair_confirm(State(ha): Ctx, Extension(Peer(peer)): Extension<Peer>, headers: HeaderMap, bytes: Bytes) -> Answer {
    let b = body(&headers, &bytes)?;
    let (Some(pairing_id), Some(client_id), Some(code)) =
        (b.get("pairing_id").and_then(Value::as_str), b.get("client_id").and_then(Value::as_str), b.get("code").and_then(Value::as_str))
    else {
        return Err(ApiError::new(400, "invalid_request", "pairing_id, client_id and code are needed"));
    };
    if code.len() > 32 {
        return Err(ApiError::new(403, "invalid_pairing_code", "The code is not right"));
    }
    let (token, scopes) = ha.pair_confirm(&peer.ip().to_string(), pairing_id, client_id, code)?;
    Ok(Json(json!({ "success": true, "access_token": token, "token_type": "Bearer", "scopes": scopes, "device_id": ha.device_id })).into_response())
}

async fn pair_revoke(State(ha): Ctx, headers: HeaderMap, bytes: Bytes) -> Answer {
    let Some(client) = ha.client_by_token(&bearer(&headers)) else {
        return Err(ApiError::new(401, "unauthorized", "Missing, invalid or revoked token"));
    };
    let b = body(&headers, &bytes)?;
    if b.get("client_id").and_then(Value::as_str) != Some(client.client_id.as_str()) {
        return Err(ApiError::new(403, "insufficient_scope", "A client may revoke only its own token"));
    }
    ha.remove_client(&client.client_id).map_err(|_| ApiError::new(500, "internal_error", "The pairing could not be removed"))?;
    log::info!("Home Assistant: „{}“ hat seine Kopplung beendet", client.client_name);
    success()
}

async fn not_found() -> ApiError {
    ApiError::new(404, "not_found", "Unknown path")
}

pub fn router(ha: Arc<Ha>) -> Router {
    let v1 = Router::new()
        .route("/health", get(health))
        .route("/tls/ca", get(tls_ca))
        .route("/info", get(info))
        .route("/state", get(state))
        .route("/outputs", get(outputs))
        .route("/outputs/select", post(outputs_select))
        .route("/update", get(update))
        .route("/screenshot", get(screenshot))
        .route("/search_events", get(search_events))
        .route("/providers/status", get(providers))
        .route("/media/browse", get(browse))
        .route("/media/play", post(media_play))
        .route("/media/cover/current", get(current_cover))
        .route("/control", post(control_route))
        .route("/message", post(message))
        .route("/speak", post(speak))
        .route("/power", post(power))
        .route("/sleep_timer", post(sleep_timer))
        .route("/pair/start", post(pair_start))
        .route("/pair/confirm", post(pair_confirm))
        .route("/pair/revoke", post(pair_revoke));
    Router::new()
        .nest("/api/ha/v1", v1)
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(axum::middleware::from_fn(no_store))
        .with_state(ha)
}

async fn no_store(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let mut res = next.run(req).await;
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    // (ein zu großer Inhalt: auch dann die Fehlerform des Vertrags)
    if res.status() == StatusCode::PAYLOAD_TOO_LARGE && res.headers().get(header::CONTENT_TYPE).is_none_or(|t| t != "application/json") {
        return ApiError::new(413, "invalid_request", "The body is too large").into_response();
    }
    res
}

// ---------- Server ----------

/// Bekannt machen im Heimnetz (mDNS), solange der Server läuft
fn announce(ha: &Ha) -> Option<tokio::process::Child> {
    if ha.config.simulate || !cfg!(target_os = "linux") {
        return None;
    }
    let host = crate::net::hostname();
    let name = super::clean_text(&ha.config.device_name, 60, false).replace('=', "-");
    let id = &ha.device_id;
    let txt = [
        "product=mupibox".to_string(),
        "generation=classic".into(),
        "api_version=1".into(),
        format!("id={id}"),
        format!("device_id={id}"),
        "pairing=required".into(),
        "transport=https".into(),
        format!("name={name}"),
    ];
    match tokio::process::Command::new("avahi-publish")
        .arg("-s")
        .arg(format!("ZePoBox {host}"))
        .arg("_mupibox._tcp")
        .arg(super::PORT.to_string())
        .args(txt)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => Some(child),
        Err(e) => {
            log::warn!("Home Assistant: nicht im Netz bekannt gemacht (avahi-publish: {e}) – in Home Assistant die Adresse eintippen");
            None
        }
    }
}

/// Nimmt Verbindungen an, bis der Server gestoppt wird (die Aufgabe wird dann abgebrochen)
pub async fn serve(ha: Arc<Ha>, listener: tokio::net::TcpListener, identity: Arc<tls::Identity>) {
    let acceptor = match crate::https::acceptor(identity.resolver()) {
        Ok(a) => a,
        Err(e) => {
            log::error!("Home Assistant: TLS: {e}");
            return;
        }
    };
    let router = router(ha.clone());
    let slots = Arc::new(tokio::sync::Semaphore::new(16));
    let mut conns = tokio::task::JoinSet::new();
    let mut avahi = announce(&ha);
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut checks = tokio::time::interval(Duration::from_secs(60));
    let mut last_cert_check = Instant::now();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((stream, peer)) = accepted else { continue };
                if !crate::web::local_peer(peer.ip()) {
                    log::warn!("Home Assistant: Verbindung von außerhalb des Heimnetzes abgewiesen");
                    continue;
                }
                let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
                let (acceptor, router) = (acceptor.clone(), router.clone());
                conns.spawn(async move {
                    let _slot = slot;
                    crate::https::connection(acceptor, stream, router.layer(Extension(Peer(peer)))).await;
                });
            }
            _ = tick.tick() => {
                ha.push_view();
                while conns.try_join_next().is_some() {}
            }
            _ = checks.tick() => {
                // avahi neu gestartet? wieder bekannt machen
                if avahi.as_mut().is_some_and(|c| c.try_wait().ok().flatten().is_some()) {
                    avahi = announce(&ha);
                }
                if last_cert_check.elapsed() >= Duration::from_secs(600) {
                    last_cert_check = Instant::now();
                    let names = tls::wanted_names(&crate::net::hostname(), &super::local_ips().await);
                    let id = identity.clone();
                    match tokio::task::spawn_blocking(move || id.refresh(&names)).await {
                        Ok(Err(e)) => log::warn!("Home Assistant: Zertifikat: {e:#}"),
                        Err(e) => log::warn!("Home Assistant: Zertifikat: {e}"),
                        Ok(Ok(_)) => {}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ha::tests::test_ha;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    fn peer() -> Peer {
        Peer("192.168.1.50:40000".parse().unwrap())
    }

    async fn call(ha: &Arc<Ha>, method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> (u16, Value) {
        let mut req = Request::builder().method(method).uri(path).header("host", "192.168.1.5:8443");
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let req = match body {
            Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())).unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = router(ha.clone()).layer(Extension(peer())).oneshot(req).await.unwrap();
        let status = res.status().as_u16();
        let ctype = res.headers().get("content-type").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let value = if ctype.starts_with("application/json") { serde_json::from_slice(&bytes).unwrap() } else { Value::String(String::from_utf8_lossy(&bytes).into()) };
        (status, value)
    }

    /// Koppelt wie Home Assistant und gibt das Token zurück
    async fn paired(ha: &Arc<Ha>, scopes: &[&str], all: bool) -> String {
        ha.open_window().unwrap();
        let (s, start) = call(ha, "POST", "/api/ha/v1/pair/start", None, Some(json!({ "client_name": "Home Assistant", "client_id": "ha-test-client-1", "requested_scopes": scopes }))).await;
        assert_eq!(s, 200, "{start}");
        assert_eq!(start["code_length"], 6);
        // der Code steht nicht in der Antwort
        assert!(start.get("code").is_none());
        if matches!(ha.view(), crate::ha::View::Approve { .. }) {
            ha.decide(all);
        }
        let crate::ha::View::Code { code, .. } = ha.view() else { panic!("kein Code") };
        let (s, done) = call(
            ha,
            "POST",
            "/api/ha/v1/pair/confirm",
            None,
            Some(json!({ "pairing_id": start["pairing_id"], "client_id": "ha-test-client-1", "code": code })),
        )
        .await;
        assert_eq!(s, 200, "{done}");
        assert_eq!(done["device_id"], ha.device_id);
        assert_eq!(done["token_type"], "Bearer");
        done["access_token"].as_str().unwrap().to_string()
    }

    #[tokio::test]
    async fn everything_needs_a_token_but_health() {
        let (ha, _rx) = test_ha("api-auth");
        let (s, v) = call(&ha, "GET", "/api/ha/v1/health", None, None).await;
        assert_eq!((s, v), (200, json!({ "ok": true, "api_version": 1 })));
        for (method, path) in [
            ("GET", "/api/ha/v1/info"),
            ("GET", "/api/ha/v1/state"),
            ("GET", "/api/ha/v1/outputs"),
            ("GET", "/api/ha/v1/update"),
            ("GET", "/api/ha/v1/screenshot"),
            ("GET", "/api/ha/v1/media/browse?parent=root&offset=0"),
            ("POST", "/api/ha/v1/control"),
            ("POST", "/api/ha/v1/message"),
            ("POST", "/api/ha/v1/speak"),
            ("POST", "/api/ha/v1/power"),
            ("POST", "/api/ha/v1/sleep_timer"),
            ("POST", "/api/ha/v1/pair/revoke"),
        ] {
            for token in [None, Some("falsch-falsch-falsch-falsch-falsch")] {
                let (s, v) = call(&ha, method, path, token, Some(json!({ "command": "play" }))).await;
                assert_eq!(s, 401, "{method} {path}");
                assert_eq!(v["success"], false);
                assert_eq!(v["error"], "unauthorized");
            }
        }
        let (s, v) = call(&ha, "GET", "/api/ha/v1/gibtsnicht", None, None).await;
        assert_eq!((s, v["error"].as_str()), (404, Some("not_found")));
        let _ = std::fs::remove_dir_all(&ha.dir);
    }

    #[tokio::test]
    async fn read_and_control_only_what_was_granted() {
        let (ha, mut rx) = test_ha("api-scopes");
        // Home Assistant fragt nach allem, am Display nur „Anzeigen und Steuern“
        let token = paired(&ha, &["read", "control", "notify", "power"], false).await;
        let (s, info) = call(&ha, "GET", "/api/ha/v1/info", Some(&token), None).await;
        assert_eq!(s, 200);
        assert_eq!(info["generation"], "classic");
        assert_eq!(info["device_id"], ha.device_id);
        // (die Eltern-App: Port 80 auf der Box, 8080 am PC)
        let port = ha.config.web.port;
        let expected = if port == 80 { "http://192.168.1.5/".to_string() } else { format!("http://192.168.1.5:{port}/") };
        assert_eq!(info["web_url"], expected);
        assert!(info["capabilities"].as_array().unwrap().iter().any(|c| c == "sleep_timer"));
        let (s, st) = call(&ha, "GET", "/api/ha/v1/state", Some(&token), None).await;
        assert_eq!(s, 200);
        assert_eq!(st["playback"]["state"], "idle");
        assert_eq!(st["sleep_timer"], json!({ "active": false, "ends_at": null, "remaining_s": 0 }));
        // Cover: das von Spotify direkt, jedes andere bei der Box, und nur mit Kopplung
        let cover = "/api/ha/v1/media/cover/current";
        assert_eq!(call(&ha, "GET", cover, None, None).await.0, 401);
        assert_eq!(call(&ha, "GET", cover, Some(&token), None).await.0, 404);
        let file = ha.dir.join("bild.jpg");
        std::fs::write(&file, b"jpg").unwrap();
        for (address, expected) in [("https://i.scdn.co/image/x", "https://i.scdn.co/image/x"), ("https://example.org/podcast.jpg", cover)] {
            {
                let mut s = ha.shared.write().unwrap();
                (s.cover, s.cover_file, s.muted) = (address.into(), Some(file.clone()), true);
            }
            let (_, st) = call(&ha, "GET", "/api/ha/v1/state", Some(&token), None).await;
            assert_eq!((&st["playback"]["cover_url"], &st["playback"]["muted"]), (&json!(expected), &json!(true)));
        }
        assert_eq!(call(&ha, "GET", cover, Some(&token), None).await.0, 200);
        // ohne notify / power
        for (path, body) in [
            ("/api/ha/v1/message", json!({ "message": "Hallo" })),
            ("/api/ha/v1/speak", json!({ "text": "Hallo" })),
            ("/api/ha/v1/power", json!({ "action": "poweroff" })),
            ("/api/ha/v1/sleep_timer", json!({ "minutes": 30 })),
        ] {
            let (s, v) = call(&ha, "POST", path, Some(&token), Some(body)).await;
            assert_eq!((s, v["error"].as_str()), (403, Some("insufficient_scope")), "{path}");
        }
        // Ausschalten nie über /control
        let (s, v) = call(&ha, "POST", "/api/ha/v1/control", Some(&token), Some(json!({ "command": "shutdown" }))).await;
        assert_eq!((s, v["error"].as_str()), (422, Some("unsupported_command")));
        let (s, v) = call(&ha, "POST", "/api/ha/v1/control", Some(&token), Some(json!({ "command": "set_volume", "value": 101 }))).await;
        assert_eq!((s, v["error"].as_str()), (400, Some("invalid_value")));
        let (s, v) = call(&ha, "POST", "/api/ha/v1/control", Some(&token), Some(json!({ "command": "set_volume", "value": 3.5 }))).await;
        assert_eq!((s, v["error"].as_str()), (400, Some("invalid_value")));
        let (s, v) = call(&ha, "POST", "/api/ha/v1/control", Some(&token), Some(json!({ "command": "dance" }))).await;
        assert_eq!((s, v["error"].as_str()), (422, Some("unsupported_command")));
        // ein Befehl geht an den Kern; der antwortet
        let ha2 = ha.clone();
        let answer = tokio::spawn(async move { call(&ha2, "POST", "/api/ha/v1/control", Some(&token), Some(json!({ "command": "set_volume", "value": 35 }))).await });
        loop {
            match rx.recv().await.unwrap() {
                Remote::Control(Control::Volume(35), reply) => {
                    let _ = reply.send(Ok(()));
                    break;
                }
                Remote::HaView(_) => {}
                other => panic!("unerwartet: {other:?}"),
            }
        }
        assert_eq!(answer.await.unwrap(), (200, json!({ "success": true })));
        let _ = std::fs::remove_dir_all(&ha.dir);
    }

    /// „Hören mit“ aus Home Assistant: zum Kopfhörer, zurück zur Box; was es nicht gibt, sagt die Box
    #[tokio::test]
    async fn switches_between_speaker_and_headphones() {
        const KOPFHOERER: &str = "00:11:22:33:44:55";
        let (ha, mut rx) = test_ha("api-ausgang");
        let token = paired(&ha, &["read", "control"], false).await;
        while rx.try_recv().is_ok() {}
        let waehle = async |ziel: Value| call(&ha, "POST", "/api/ha/v1/outputs/select", Some(&token), Some(json!({ "target_id": ziel }))).await;
        let aktiv = async || {
            let (_, v) = call(&ha, "GET", "/api/ha/v1/outputs", Some(&token), None).await;
            v["targets"].as_array().unwrap().iter().filter(|t| t["active"] == true).map(|t| t["id"].as_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(aktiv().await, ["box"]);
        assert_eq!(waehle(json!("")).await.0, 400);
        let (s, v) = waehle(json!("66:77:88:99:AA:BB")).await;
        assert_eq!((s, v["error"].as_str()), (400, Some("invalid_value")), "nicht gekoppelt");
        assert!(rx.try_recv().is_err());
        assert_eq!(waehle(json!(KOPFHOERER)).await, (200, json!({ "success": true })));
        assert_eq!(aktiv().await, [KOPFHOERER]);
        assert!(matches!(rx.try_recv(), Ok(Remote::OutputChanged)), "das Display erfährt es");
        assert_eq!(waehle(json!("box")).await.0, 200);
        assert_eq!(aktiv().await, ["box"]);
        // Bluetooth aus: kein Kopfhörer zu haben, der Lautsprecher bleibt
        ha.bt.set_power(false).await.unwrap();
        assert!(waehle(json!(KOPFHOERER)).await.0 >= 400);
        assert_eq!(aktiv().await, ["box"]);
        // ohne das Recht „Steuern“ geht nichts
        let (nur_sehen, _rx) = test_ha("api-ausgang-lesen");
        let token = paired(&nur_sehen, &["read"], false).await;
        let (s, v) = call(&nur_sehen, "POST", "/api/ha/v1/outputs/select", Some(&token), Some(json!({ "target_id": "box" }))).await;
        assert_eq!((s, v["error"].as_str()), (403, Some("insufficient_scope")));
        for h in [&ha, &nur_sehen] {
            let _ = std::fs::remove_dir_all(&h.dir);
        }
    }

    #[tokio::test]
    async fn notify_and_power_after_allow_all() {
        let (ha, mut rx) = test_ha("api-power");
        let token = paired(&ha, &["read", "control", "notify", "power"], true).await;
        let (s, v) = call(&ha, "POST", "/api/ha/v1/message", Some(&token), Some(json!({ "title": "Essen", "message": "Komm runter\u{1b}!", "duration_ms": 999999 }))).await;
        assert_eq!((s, v), (200, json!({ "success": true })));
        let mut seen = false;
        while let Ok(r) = rx.try_recv() {
            if let Remote::HaMessage { title, text, seconds } = r {
                assert_eq!((title.as_str(), text.as_str(), seconds), ("Essen", "Komm runter!", 60));
                seen = true;
            }
        }
        assert!(seen);
        let (s, v) = call(&ha, "POST", "/api/ha/v1/message", Some(&token), Some(json!({ "message": "x".repeat(301) }))).await;
        assert_eq!((s, v["error"].as_str()), (400, Some("invalid_value")));
        let (s, v) = call(&ha, "POST", "/api/ha/v1/power", Some(&token), Some(json!({ "action": "explode" }))).await;
        assert_eq!((s, v["error"].as_str()), (400, Some("invalid_value")));
        // Schlaftimer: nur ganze Minuten 0…720, kein anderes Feld
        for (body, err) in [
            (json!({ "minutes": 721 }), "invalid_value"),
            (json!({ "minutes": -1 }), "invalid_value"),
            (json!({ "minutes": 1.5 }), "invalid_value"),
            (json!({ "minutes": "30" }), "invalid_request"),
            (json!({ "minutes": 30, "extra": 1 }), "invalid_request"),
        ] {
            let (s, v) = call(&ha, "POST", "/api/ha/v1/sleep_timer", Some(&token), Some(body.clone())).await;
            assert_eq!((s, v["error"].as_str()), (400, Some(err)), "{body}");
        }
        let (s, v) = call(&ha, "POST", "/api/ha/v1/sleep_timer", Some(&token), Some(json!({ "minutes": 30 }))).await;
        assert_eq!(s, 200);
        assert_eq!(v["sleep_timer"]["remaining_s"], 1800);
        assert!(v["sleep_timer"]["ends_at"].as_str().unwrap().ends_with('Z'));
        let (s, v) = call(&ha, "POST", "/api/ha/v1/sleep_timer", Some(&token), Some(json!({ "minutes": 0 }))).await;
        assert_eq!((s, v["sleep_timer"]["active"].as_bool()), (200, Some(false)));
        // Kopplung selbst beenden: das Token geht danach nicht mehr
        let (s, _) = call(&ha, "POST", "/api/ha/v1/pair/revoke", Some(&token), Some(json!({ "client_id": "anderer" }))).await;
        assert_eq!(s, 403);
        let (s, _) = call(&ha, "POST", "/api/ha/v1/pair/revoke", Some(&token), Some(json!({ "client_id": "ha-test-client-1" }))).await;
        assert_eq!(s, 200);
        let (s, _) = call(&ha, "GET", "/api/ha/v1/info", Some(&token), None).await;
        assert_eq!(s, 401);
        let _ = std::fs::remove_dir_all(&ha.dir);
    }

    #[tokio::test]
    async fn bodies_must_be_small_json() {
        let (ha, _rx) = test_ha("api-body");
        ha.open_window().unwrap();
        let big = json!({ "client_name": "x".repeat(20_000), "client_id": "ha-test-client-1" });
        let (s, v) = call(&ha, "POST", "/api/ha/v1/pair/start", None, Some(big)).await;
        assert_eq!((s, v["success"].as_bool()), (413, Some(false)));
        let req = Request::builder()
            .method("POST")
            .uri("/api/ha/v1/pair/start")
            .header("content-type", "application/json")
            .body(Body::from("{kaputt"))
            .unwrap();
        let res = router(ha.clone()).layer(Extension(peer())).oneshot(req).await.unwrap();
        assert_eq!(res.status(), 400);
        let (s, v) = call(&ha, "POST", "/api/ha/v1/pair/start", None, Some(json!({ "client_name": "HA", "client_id": "ha-test-client-1", "requested_scopes": "read" }))).await;
        assert_eq!((s, v["error"].as_str()), (400, Some("invalid_value")));
        let _ = std::fs::remove_dir_all(&ha.dir);
    }

    /// Über echtes TLS wie Home Assistant: CA der Box als einziges Vertrauen, Name = IP-Adresse
    async fn https(addr: SocketAddr, ca_pem: &str, method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> (u16, Value) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut roots = rustls::RootCertStore::empty();
        roots.add(tls::pem_to_der(ca_pem).unwrap()).unwrap();
        let config = rustls::ClientConfig::builder_with_provider(tls::provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
        let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        let name = rustls::pki_types::ServerName::IpAddress(addr.ip().into());
        let mut stream = connector.connect(name, tcp).await.unwrap();
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let auth = token.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        let _ = stream.read_to_end(&mut out).await;
        let text = String::from_utf8_lossy(&out).to_string();
        let status: u16 = text.split_whitespace().nth(1).unwrap().parse().unwrap();
        let json = text.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or_default();
        // (Antwort in Stücken: das JSON steht zwischen der ersten { und der letzten })
        let json = match (json.find('{'), json.rfind('}')) {
            (Some(a), Some(b)) => serde_json::from_str(&json[a..=b]).unwrap_or(Value::Null),
            _ => Value::Null,
        };
        (status, json)
    }

    #[tokio::test]
    async fn events_of_the_display_search() {
        let (ha, _rx) = test_ha("events");
        assert_eq!(call(&ha, "GET", "/api/ha/v1/search_events", None, None).await.0, 401);
        let token = paired(&ha, &["read"], false).await;
        let (s, v) = call(&ha, "GET", "/api/ha/v1/search_events?after=quatsch", Some(&token), None).await;
        assert_eq!((s, &v["last_id"], v["events"].as_array().unwrap().len()), (200, &json!(0), 0));
        // Das Kind holt einen Podcast und entfernt ihn wieder
        std::fs::create_dir_all(&ha.config.data_dir).unwrap();
        std::fs::write(ha.config.media_file(), r#"{"items":[]}"#).unwrap();
        let mut settings = crate::config::ParentSettings::default();
        (settings.search.display, settings.search.podcasts) = (true, true);
        std::fs::write(ha.config.parent_settings_file(), serde_json::to_vec(&settings).unwrap()).unwrap();
        let ident = ha.suche.kids(false, "").await.map_err(|e| e.text()).unwrap()[0].ding.ident();
        ha.suche.add_kids(&ident, "other").await.map_err(|e| e.text()).unwrap();
        ha.suche.remove_own(&ident, true).await.map_err(|e| e.text()).unwrap();
        let (_, v) = call(&ha, "GET", "/api/ha/v1/search_events", Some(&token), None).await;
        let what: Vec<&str> = v["events"].as_array().unwrap().iter().map(|e| e["what"].as_str().unwrap()).collect();
        assert_eq!((what, &v["last_id"]), (vec!["added", "removed"], &json!(2)));
        let (_, v) = call(&ha, "GET", "/api/ha/v1/search_events?after=1", Some(&token), None).await;
        assert_eq!(v["events"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn pairing_over_real_tls() {
        let (ha, _rx) = test_ha("tls");
        let identity = Arc::new(tls::Identity::load(&ha.dir, tls::wanted_names("box", &[]), tls::Purpose::HomeAssistant).unwrap());
        *ha.identity.write().unwrap() = Some(identity.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(serve(ha.clone(), listener, identity.clone()));
        let ca = identity.ca_pem().to_string();
        assert_eq!(https(addr, &ca, "GET", "/api/ha/v1/health", None, None).await.0, 200);
        // die CA gibt es ohne Anmeldung (Home Assistant holt sie über die geprüfte erste Verbindung)
        let (s, _) = https(addr, &ca, "GET", "/api/ha/v1/tls/ca", None, None).await;
        assert_eq!(s, 200);
        assert_eq!(https(addr, &ca, "GET", "/api/ha/v1/info", None, None).await.0, 401);
        ha.open_window().unwrap();
        let (s, start) = https(
            addr,
            &ca,
            "POST",
            "/api/ha/v1/pair/start",
            None,
            Some(json!({ "client_name": "Home Assistant", "client_id": "ha-tls-client-1", "requested_scopes": ["read", "control"] })),
        )
        .await;
        assert_eq!(s, 200, "{start}");
        let crate::ha::View::Code { code, .. } = ha.view() else { panic!("kein Code") };
        let (s, done) = https(
            addr,
            &ca,
            "POST",
            "/api/ha/v1/pair/confirm",
            None,
            Some(json!({ "pairing_id": start["pairing_id"], "client_id": "ha-tls-client-1", "code": code })),
        )
        .await;
        assert_eq!(s, 200, "{done}");
        let token = done["access_token"].as_str().unwrap().to_string();
        let (s, info) = https(addr, &ca, "GET", "/api/ha/v1/info", Some(&token), None).await;
        assert_eq!((s, info["device_id"].as_str()), (200, Some(ha.device_id.as_str())));
        server.abort();
        let _ = std::fs::remove_dir_all(&ha.dir);
    }

    #[test]
    fn media_ids_are_stable_and_opaque() {
        let list: MediaList = serde_json::from_value(json!({ "items": [
            { "id": "a1", "artist": "Die Drei", "title": "Folge 1", "category": "audiobook", "source": { "kind": "spotify", "uri": "spotify:album:abc" } },
            { "id": "a2", "artist": "Die Drei", "title": "Folge 2", "category": "audiobook", "source": { "kind": "spotify", "uri": "spotify:album:def" } },
            { "id": "r1", "artist": "", "title": "Kinderradio", "category": "other", "source": { "kind": "radio", "stream": "https://radio.example/stream" } }
        ]}))
        .unwrap();
        let root = browse_children(&list, "root").unwrap();
        assert_eq!(root.len(), 2);
        assert!(root.iter().all(|v| valid_media_id(v["id"].as_str().unwrap(), false)));
        let artists = browse_children(&list, root[0]["id"].as_str().unwrap()).unwrap();
        assert_eq!(artists[0]["kind"], "directory");
        let items = browse_children(&list, artists[0]["id"].as_str().unwrap()).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["id"], node_id("item", "a1"));
        // keine Adressen oder Spotify-Kennungen in der Antwort
        let text = serde_json::to_string(&items).unwrap();
        assert!(!text.contains("spotify:") && !text.contains("https://"));
        assert!(browse_children(&list, &"0".repeat(64)).is_none());
        assert!(!valid_media_id("ABC", false));
    }

    /// Antworten der Box zum Abgleich mit der Home-Assistant-Integration (Prüfskript):
    /// `ZEPOBOX_HA_SAMPLES=ordner cargo test answers_for_the_integration`
    #[tokio::test]
    async fn answers_for_the_integration() {
        let (ha, mut rx) = test_ha("samples");
        std::fs::create_dir_all(&ha.config.data_dir).unwrap();
        std::fs::write(
            ha.config.media_file(),
            json!({ "items": [
                { "id": "a1", "artist": "Lumi", "title": "Lumi 1: Der Mondgarten", "category": "audiobook", "source": { "kind": "spotify", "uri": "spotify:album:abc" } },
                { "id": "a2", "artist": "Lumi", "title": "Lumi 2: Sternschnuppen", "category": "audiobook", "source": { "kind": "spotify", "uri": "spotify:album:def" } },
                { "id": "p1", "artist": "", "title": "Beispiel-Podcast", "category": "audiobook", "source": { "kind": "podcast", "feed": "https://podcast.example/feed.xml" } },
                { "id": "m1", "artist": "", "title": "Morgenlied", "category": "music", "source": { "kind": "spotify", "uri": "spotify:playlist:ghi" } },
                { "id": "r1", "artist": "", "title": "Kinderradio", "category": "other", "source": { "kind": "radio", "stream": "https://radio.example/stream" } }
            ]})
            .to_string(),
        )
        .unwrap();
        // (der Kern beantwortet Befehle wie die echte Box)
        tokio::spawn(async move {
            while let Some(r) = rx.recv().await {
                if let Remote::Control(_, reply) = r {
                    let _ = reply.send(Ok(()));
                }
            }
        });
        let token = paired(&ha, &["read", "control", "notify", "power", "parental_control"], true).await;
        let mut out = serde_json::Map::new();
        out.insert("scopes".into(), json!(ha.clients()[0].scopes));
        for (name, path) in [("info", "/api/ha/v1/info"), ("state", "/api/ha/v1/state"), ("providers", "/api/ha/v1/providers/status"), ("outputs", "/api/ha/v1/outputs")] {
            let (s, v) = call(&ha, "GET", path, Some(&token), None).await;
            assert_eq!(s, 200, "{path}: {v}");
            out.insert(name.into(), v);
        }
        // der ganze Medienbaum, Seite für Seite
        let mut pages = Vec::new();
        let mut todo = vec!["root".to_string()];
        while let Some(parent) = todo.pop() {
            let (s, v) = call(&ha, "GET", &format!("/api/ha/v1/media/browse?parent={parent}&offset=0"), Some(&token), None).await;
            assert_eq!(s, 200, "{v}");
            for i in v["items"].as_array().unwrap() {
                if i["can_expand"] == true {
                    todo.push(i["id"].as_str().unwrap().to_string());
                } else {
                    let (s, r) = call(&ha, "POST", "/api/ha/v1/media/play", Some(&token), Some(json!({ "id": i["id"] }))).await;
                    assert_eq!(s, 200, "{r}");
                }
            }
            pages.push(json!({ "parent": parent, "offset": 0, "page": v }));
        }
        out.insert("pages".into(), Value::Array(pages));
        let (s, v) = call(&ha, "POST", "/api/ha/v1/sleep_timer", Some(&token), Some(json!({ "minutes": 30 }))).await;
        assert_eq!(s, 200, "{v}");
        out.insert("sleep_set".into(), v);
        let (s, v) = call(&ha, "POST", "/api/ha/v1/sleep_timer", Some(&token), Some(json!({ "minutes": 0 }))).await;
        assert_eq!(s, 200, "{v}");
        out.insert("sleep_off".into(), v);
        let (s, v) = call(&ha, "POST", "/api/ha/v1/control", Some(&token), Some(json!({ "command": "set_volume", "value": 40 }))).await;
        assert_eq!(s, 200, "{v}");
        let (s, v) = call(&ha, "POST", "/api/ha/v1/message", Some(&token), Some(json!({ "message": "Hallo", "title": "", "duration_ms": 8000 }))).await;
        assert_eq!(s, 200, "{v}");
        let (s, v) = call(&ha, "GET", "/api/ha/v1/favorites", Some(&token), None).await;
        assert_eq!(s, 404, "{v}");
        out.insert("not_found".into(), v);
        if let Ok(dir) = std::env::var("ZEPOBOX_HA_SAMPLES") {
            std::fs::write(std::path::Path::new(&dir).join("answers.json"), serde_json::to_vec_pretty(&out).unwrap()).unwrap();
        }
        let _ = std::fs::remove_dir_all(&ha.dir);
        let _ = std::fs::remove_dir_all(&ha.config.data_dir);
    }

    #[test]
    fn small_helpers() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_798_765_432), "2027-01-01T01:03:52Z");
        assert_eq!(wifi_dbm("Inter-| sta-|\n face | tus |\n wlan0: 0000   58.  -52.  -256        0      0"), Some(-52));
        assert_eq!(wifi_dbm(" wlan0: 0000   58.  -246.  -256"), None);
        assert_eq!(wifi_dbm(""), None);
        assert_eq!(sleep_json(0)["active"], false);
    }
}
