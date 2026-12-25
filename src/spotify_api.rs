//! Alle Anfragen der Box an die Web-Schnittstelle von Spotify (Suche, Smart-Sync, Wünsche, Playlists).
//!
//! Bremst Spotify (Antwort 429), fragt die Box bis zum genannten Zeitpunkt gar nichts mehr; die Sperre übersteht
//! einen Neustart (`spotify-sperre.json`), sonst verlängerte jeder Start sie. Das Abspielen läuft über Soloist und
//! hängt nicht daran – was der Fork „Kontingente trennen“ nennt, ist hier von Haus aus so.
//!
//! Am PC (`simulate`) antwortet eine erfundene Gegenstelle (`erfunden`), damit sich alles ohne Konto testen lässt.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::state::now_secs;

pub const API: &str = "https://api.spotify.com/v1";
/// So viele Antworten je Seite (mehr gibt Spotify neuen Entwickler-Apps nicht)
pub const PAGE: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// Spotify bremst: so viele Sekunden noch
    Blocked(u64),
    Unauthorized,
    /// Fehlt ein Recht? (Konto mit mehr Rechten neu verbinden)
    Forbidden,
    NotFound,
    Offline,
    Other(String),
}

impl ApiError {
    pub fn text(&self) -> String {
        match self {
            ApiError::Blocked(s) => gesperrt_text(now_secs() + s),
            ApiError::Unauthorized => "Spotify hat den Zugang abgelehnt. Bitte das Konto neu verbinden.".into(),
            ApiError::Forbidden => "Spotify erlaubt das mit diesem Zugang nicht. Bitte das Konto neu verbinden.".into(),
            ApiError::NotFound => "Das gibt es bei Spotify nicht mehr.".into(),
            ApiError::Offline => "Spotify ist nicht erreichbar. Ist die Box mit dem Internet verbunden?".into(),
            ApiError::Other(t) => t.clone(),
        }
    }
}

/// Wann Spotify wieder Anfragen annimmt, für Menschen: „heute, 23:40 Uhr“, „morgen, 1:15 Uhr“, „Freitag, 8:00 Uhr“
fn uhrzeit(bis: chrono::NaiveDateTime, jetzt: chrono::NaiveDateTime) -> String {
    use chrono::{Datelike, Timelike};
    let tag = match (bis.date() - jetzt.date()).num_days() {
        ..=0 => "heute".to_string(),
        1 => "morgen".to_string(),
        n => {
            let name = ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"][bis.weekday().num_days_from_monday() as usize];
            if n < 7 { name.to_string() } else { format!("{name}, {}.{}.", bis.day(), bis.month()) }
        }
    };
    format!("{tag}, {}:{:02} Uhr", bis.hour(), bis.minute())
}

/// Bis wann Spotify keine Anfragen annimmt, mit Uhrzeit (auf die nächste volle Minute, sonst wäre es kurz zu früh)
pub fn gesperrt_text(bis: u64) -> String {
    use chrono::TimeZone;
    let ort = |s: u64| chrono::Local.timestamp_opt(s as i64, 0).single().map(|t| t.naive_local()).unwrap_or_default();
    format!("Spotify nimmt bis {} keine Anfragen an (zu viele Anfragen, die Zeit gibt Spotify vor).", uhrzeit(ort(bis.div_ceil(60) * 60), ort(now_secs())))
}

/// Länger sperrt uns Spotify nicht (Schutz vor einer falschen Uhr oder Antwort)
const SPERRE_MAX: u64 = 7 * 86_400;

#[derive(Default)]
struct Block {
    until: u64,
    file: Option<PathBuf>,
}

static BLOCK: Mutex<Block> = Mutex::new(Block { until: 0, file: None });
static SIMULATE: AtomicBool = AtomicBool::new(false);

/// Beim Start: wo die Sperre steht, und ob am PC nur so getan wird
pub fn init(file: PathBuf, simulate: bool) {
    SIMULATE.store(simulate, Ordering::Relaxed);
    let until = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["until"].as_u64()).unwrap_or(0);
    // (nie länger als eine Woche im Voraus, falls die Uhr beim Speichern falsch ging)
    crate::spotify_anfragen::init(&file.with_file_name("spotify-anfragen.json"), until);
    let until = until.min(now_secs() + SPERRE_MAX);
    *BLOCK.lock().expect("sperre") = Block { until, file: Some(file) };
}

pub fn simulated() -> bool {
    SIMULATE.load(Ordering::Relaxed)
}

/// Bis wann Spotify die Box bremst (Sekunden seit 1970; None: alles frei)
pub fn gesperrt_bis() -> Option<u64> {
    let bis = BLOCK.lock().expect("sperre").until;
    (bis > now_secs()).then_some(bis)
}

/// Sekunden, die Spotify die Box noch bremst (None: alles frei)
pub fn blocked() -> Option<u64> {
    let left = BLOCK.lock().expect("sperre").until.saturating_sub(now_secs());
    (left > 0).then_some(left)
}

fn block(seconds: u64) {
    let mut b = BLOCK.lock().expect("sperre");
    // (eine kürzere Sperre hebt eine längere nicht auf)
    b.until = b.until.max(now_secs() + seconds);
    if let Some(file) = &b.file {
        let _ = crate::state::write_atomic(file, json!({ "until": b.until }).to_string().as_bytes());
    }
    log::warn!("Spotify bremst die Box für {seconds} s. Anfragen seit dem Start: {}", gezaehlt());
}

/// Abstand zwischen zwei Anfragen, egal wer in der Box fragt (wie im Fork)
const ABSTAND: Duration = Duration::from_millis(300);
static LETZTE: tokio::sync::Mutex<Option<tokio::time::Instant>> = tokio::sync::Mutex::const_new(None);
static ZAEHLER: Mutex<std::collections::BTreeMap<String, u32>> = Mutex::new(std::collections::BTreeMap::new());

/// Art einer Anfrage fürs Protokoll, z. B. „artists/albums“: nie Nummern, Namen oder Suchwörter
fn art(url: &str) -> String {
    const WORTE: [&str; 11] = ["search", "artists", "albums", "tracks", "playlists", "items", "shows", "episodes", "me", "library", "images"];
    let pfad = url.strip_prefix(API).unwrap_or(url).split('?').next().unwrap_or_default();
    pfad.split('/').filter(|t| WORTE.contains(t)).collect::<Vec<_>>().join("/")
}

fn gezaehlt() -> String {
    ZAEHLER.lock().expect("zaehler").iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", ")
}

fn zaehlen(url: &str) {
    let summe = {
        let mut z = ZAEHLER.lock().expect("zaehler");
        *z.entry(art(url)).or_insert(0) += 1;
        z.values().sum::<u32>()
    };
    if summe.is_multiple_of(100) {
        log::info!("Spotify-Anfragen seit dem Start: {summe} ({})", gezaehlt());
    }
}

/// Alle Anfragen nacheinander, jede mit Abstand zur vorigen
async fn an_der_reihe() {
    let mut letzte = LETZTE.lock().await;
    if let Some(t) = *letzte {
        tokio::time::sleep_until(t + ABSTAND).await;
    }
    *letzte = Some(tokio::time::Instant::now());
}

#[cfg(test)]
static GEFRAGT: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Wie viele Anfragen mit diesem Teil in der Adresse gab es? (Tests)
#[cfg(test)]
pub fn gefragt(teil: &str) -> usize {
    GEFRAGT.lock().unwrap().iter().filter(|u| u.contains(teil)).count()
}

/// Eine Anfrage. `path`: hinter `/v1` (oder eine ganze Adresse der Schnittstelle, z. B. `next`)
pub async fn call(http: &reqwest::Client, token: &str, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, ApiError> {
    if let Some(left) = blocked() {
        return Err(ApiError::Blocked(left));
    }
    let url = if path.starts_with('/') { format!("{API}{path}") } else { path.to_string() };
    if !url.starts_with("https://api.spotify.com/") {
        return Err(ApiError::Other("Unbekannte Adresse".into()));
    }
    if simulated() {
        #[cfg(test)]
        GEFRAGT.lock().unwrap().push(url.clone());
        return erfunden::answer(method.as_str(), &url, body);
    }
    an_der_reihe().await;
    // (während des Wartens kann Spotify gebremst haben)
    if let Some(left) = blocked() {
        return Err(ApiError::Blocked(left));
    }
    zaehlen(&url);
    let nr = crate::spotify_anfragen::zaehlen(&art(&url), &url);
    let mut req = http.request(method, &url).bearer_auth(token).timeout(Duration::from_secs(15));
    if let Some(b) = body {
        req = req.json(&b);
    }
    use crate::diagnose::ereignis::{Dienst, DienstFehlerArt};
    let res = req.send().await.map_err(|e| {
        crate::diagnose::dienst_netz(Dienst::SpotifyApi, &e);
        ApiError::Offline
    })?;
    crate::spotify_anfragen::antwort(nr, res.status().as_u16());
    // (401: der Zugang ist abgelaufen, die Box holt gleich einen neuen; 404: gibt es nicht mehr – beides normal)
    if let status @ (400 | 403 | 405..=599) = res.status().as_u16() {
        crate::diagnose::dienst_fehler(Dienst::SpotifyApi, DienstFehlerArt::Status, Some(status));
    }
    match res.status().as_u16() {
        200..=299 => {
            let bytes = crate::episodes::read_limited(res, 16 * 1024 * 1024).await.map_err(|_| ApiError::Offline)?;
            if bytes.is_empty() {
                return Ok(Value::Null);
            }
            serde_json::from_slice(&bytes).map_err(|_| {
                crate::diagnose::dienst_fehler(Dienst::SpotifyApi, DienstFehlerArt::Antwort, None);
                ApiError::Other("Spotify hat unverständlich geantwortet.".into())
            })
        }
        429 => {
            let laut = res.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
            let secs = laut.unwrap_or(60).clamp(1, SPERRE_MAX);
            // (zuerst die Sperre, erst dann in Ruhe den Grund lesen)
            block(secs);
            let grund = crate::spotify_anfragen::grund(&crate::episodes::read_limited(res, 64 * 1024).await.unwrap_or_default());
            crate::spotify_anfragen::gebremst(nr, secs, laut, grund);
            Err(ApiError::Blocked(secs))
        }
        401 => Err(ApiError::Unauthorized),
        403 => Err(ApiError::Forbidden),
        404 => Err(ApiError::NotFound),
        other => Err(ApiError::Other(format!("Spotify antwortet mit Fehler {other}."))),
    }
}

pub async fn get(http: &reqwest::Client, token: &str, path: &str) -> Result<Value, ApiError> {
    call(http, token, reqwest::Method::GET, path, None).await
}

/// Text für die Adresse einer Anfrage (`?q=…`)
pub fn query(pairs: &[(&str, &str)]) -> String {
    let mut u = reqwest::Url::parse("http://x/").expect("url");
    u.query_pairs_mut().extend_pairs(pairs);
    u.query().unwrap_or_default().to_string()
}

/// Erfundene Antworten für den PC und die Tests: jede Suche findet eine „Erfundene Bande“ mit 14 Folgen
mod erfunden {
    use super::*;

    struct Liste {
        id: String,
        name: String,
        songs: Vec<String>,
    }

    static LISTEN: Mutex<Vec<Liste>> = Mutex::new(Vec::new());

    /// Playlists, deren Nummer mit „Eigene“ beginnt, gehören dem erfundenen Konto und haben sechs Lieder
    fn eigene(lists: &mut Vec<Liste>, id: &str) {
        if id.starts_with("Eigene") && !lists.iter().any(|l| l.id == id) {
            lists.push(Liste { id: id.into(), name: "Eigene Lieder".into(), songs: (1..=6).map(|n| format!("Artist2Album1Lied{n}")).collect() });
        }
    }

    fn artist(id: &str) -> Value {
        let name = if id == "Solo" { "Tina Solo" } else if id == "Artist2" { "Die Probesinger" } else { "Erfundene Bande" };
        json!({"type":"artist","id":id,"uri":format!("spotify:artist:{id}"),"name":name,"images":[]})
    }

    fn album(artist_id: &str, n: usize) -> Value {
        // (eine Single mit einem Titel: bei Spotify ein „Album“)
        if (artist_id, n) == ("Solo", 1) {
            return json!({"type":"album","id":"SoloAlbum1","uri":"spotify:album:SoloAlbum1","name":"Regenlied","release_date":"2024-05-01","album_type":"single","total_tracks":1,
                          "artists":[artist(artist_id)],"images":[]});
        }
        json!({"type":"album","id":format!("{artist_id}Album{n}"),"uri":format!("spotify:album:{artist_id}Album{n}"),
               "name":format!("Folge {n}: Der Test"),"release_date":format!("20{:02}-01-01", n % 100),"album_type": if n == 13 { "single" } else { "album" },"total_tracks":8,
               "artists":[artist(artist_id)],"images":[]})
    }

    fn track(album_id: &str, n: usize) -> Value {
        let artist_id = album_id.split("Album").next().unwrap_or("Artist1");
        let number = album_id.split("Album").nth(1).and_then(|x| x.parse().ok()).unwrap_or(1);
        json!({"type":"track","id":format!("{album_id}Lied{n}"),"uri":format!("spotify:track:{album_id}Lied{n}"),
               "name": if album_id == "SoloAlbum1" { "Regenlied".to_string() } else { format!("Lied {n}") },"explicit": number == 13,"artists":[artist(artist_id)],"album":album(artist_id, number)})
    }

    fn page(items: Vec<Value>, offset: usize, limit: usize) -> Value {
        let total = items.len();
        let part: Vec<Value> = items.into_iter().skip(offset).take(limit).collect();
        let more = offset + limit < total;
        json!({"items":part,"total":total,"offset":offset,"limit":limit,"next": if more { Value::from(format!("{API}/mehr")) } else { Value::Null }})
    }

    pub fn answer(method: &str, url: &str, body: Option<Value>) -> Result<Value, ApiError> {
        let mut v = page_of(method, url, body)?;
        // (die nächste Seite: dieselbe Adresse, weiter hinten)
        if v["next"].is_string()
            && let Ok(mut next) = reqwest::Url::parse(url)
        {
            let at = v["offset"].as_u64().unwrap_or(0) + v["limit"].as_u64().unwrap_or(0);
            let rest: Vec<(String, String)> = next.query_pairs().into_owned().filter(|(k, _)| k != "offset").collect();
            next.query_pairs_mut().clear().extend_pairs(rest).append_pair("offset", &at.to_string());
            v["next"] = next.as_str().into();
        }
        Ok(v)
    }

    fn page_of(method: &str, url: &str, body: Option<Value>) -> Result<Value, ApiError> {
        let u = reqwest::Url::parse(url).map_err(|_| ApiError::NotFound)?;
        let q: std::collections::HashMap<String, String> = u.query_pairs().into_owned().collect();
        let num = |k: &str, d: usize| q.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        let (offset, limit) = (num("offset", 0), num("limit", 20).min(50));
        let path = u.path().trim_start_matches("/v1/").to_string();
        let parts: Vec<&str> = path.split('/').collect();
        let mut lists = LISTEN.lock().expect("listen");
        if let ["playlists", id, ..] = parts.as_slice() {
            eigene(&mut lists, id);
        }
        // (der Stand ändert sich mit jeder Änderung, auch mit der Reihenfolge)
        let stand = |l: &Liste| format!("{}-{}", l.id, l.songs.iter().map(|s| s.rsplit("Lied").next().unwrap_or_default()).collect::<Vec<_>>().join("."));
        let list_json = |l: &Liste| json!({"id":l.id,"uri":format!("spotify:playlist:{}", l.id),"name":l.name,"snapshot_id":stand(l),"description":"","collaborative":false,"owner":{"id":"erfunden","display_name":"Erfunden"},"images":[]});
        Ok(match (method, parts.as_slice()) {
            ("GET", ["search"]) => {
                if q.get("q").is_some_and(|t| t.contains("nichts")) {
                    let empty = page(Vec::new(), 0, limit);
                    return Ok(json!({"artists":empty,"albums":empty,"tracks":empty,"shows":empty,"playlists":empty}));
                }
                if q.get("q").is_some_and(|t| t.contains("solo")) {
                    let empty = page(Vec::new(), 0, limit);
                    return Ok(json!({"artists":page(vec![artist("Solo")], offset, limit),"albums":page(vec![album("Solo", 1), album("Solo", 2)], offset, limit),
                                     "tracks":page(vec![track("SoloAlbum1", 1), track("SoloAlbum2", 3)], offset, limit),"shows":empty,"playlists":empty}));
                }
                json!({
                    "artists": page(vec![artist("Artist1"), artist("Artist2")], offset, limit),
                    "albums": page((1..=14).map(|n| album("Artist1", n)).collect(), offset, limit),
                    "tracks": page((1..=12).map(|n| track("Artist2Album1", n)).collect(), offset, limit),
                    "playlists": page(vec![json!({"id":"ListeGuteNacht","uri":"spotify:playlist:ListeGuteNacht","name":"Gute Nacht","owner":{"id":"jemand","display_name":"Jemand"},"images":[]})], offset, limit),
                    "shows": page(vec![json!({"type":"show","id":"Show1","uri":"spotify:show:Show1","name":"Erfundenes Wissen","publisher":"Testfunk","explicit":false,"images":[]})], offset, limit),
                })
            }
            ("GET", ["shows", id]) => json!({"type":"show","id":id,"uri":format!("spotify:show:{id}"),"name":"Erfundenes Wissen","images":[]}),
            ("GET", ["shows", id, "episodes"]) => page(
                (1..=23)
                    .rev()
                    .map(|n| json!({"type":"episode","id":format!("{id}Folge{n}"),"name":format!("Wissen {n}"),"release_date":format!("2026-03-{n:02}"),"duration_ms":600_000,"images":[]}))
                    .collect(),
                offset,
                limit.min(10),
            ),
            ("GET", ["artists", id]) => artist(id),
            ("GET", ["artists", id, "albums"]) => {
                let gruppen = q.get("include_groups").map_or("album,single", String::as_str);
                // (eingebauter Fehler für die Gegenprobe des Selbsttests: als hätte die Box nur nach Alben gefragt)
                let gruppen = if crate::sim::fehler("ohne_singles") { "album" } else { gruppen };
                page((1..=14).map(|n| album(id, n)).filter(|a| gruppen.split(',').any(|g| a["album_type"] == g)).collect(), offset, limit)
            }
            ("GET", ["albums", id]) => {
                let (a, n) = id.split_once("Album").unwrap_or((id, "1"));
                let mut v = album(a, n.parse().unwrap_or(1));
                v["tracks"] = page((1..=v["total_tracks"].as_u64().unwrap_or(8) as usize).map(|n| track(id, n)).collect(), 0, 50);
                v
            }
            ("GET", ["albums", id, "tracks"]) => page((1..=8).map(|n| track(id, n)).collect(), offset, limit),
            ("GET", ["me"]) => json!({"id":"erfunden","display_name":"Erfunden"}),
            ("GET", ["me", "playlists"]) => {
                let oma = json!({"id":"VonOma","uri":"spotify:playlist:VonOma","name":"Omas Lieder","owner":{"id":"oma","display_name":"Oma"},"tracks":{"total":12},"images":[]});
                let mix = json!({"id":"37i9dQZFErfunden","uri":"spotify:playlist:37i9dQZFErfunden","name":"Dein Mix","owner":{"id":"spotify","display_name":"Spotify"},"tracks":{"total":50},"images":[]});
                let own = json!({"id":"Autofahrt","uri":"spotify:playlist:Autofahrt","name":"Autofahrt","owner":{"id":"erfunden","display_name":"Erfunden"},"tracks":{"total":20},"images":[]});
                page([oma, mix, own].into_iter().chain(lists.iter().map(list_json)).collect(), offset, limit)
            }
            ("POST", ["me", "playlists"]) => {
                let name = body.as_ref().and_then(|b| b["name"].as_str()).unwrap_or_default().to_string();
                static NUMMER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
                let l = Liste { id: format!("Neu{}", NUMMER.fetch_add(1, Ordering::Relaxed)), name, songs: Vec::new() };
                let v = list_json(&l);
                lists.push(l);
                v
            }
            ("DELETE", ["me", "library"]) => {
                let uri = q.get("uris").cloned().unwrap_or_default();
                lists.retain(|l| !uri.ends_with(&l.id));
                Value::Null
            }
            ("GET", ["playlists", id]) => lists.iter().find(|l| l.id == *id).map(list_json).unwrap_or(json!({"id":id,"snapshot_id":"fremd","owner":{"id":"jemand"},"images":[]})),
            ("GET", ["playlists", id, "items"]) => {
                let songs = lists.iter().find(|l| l.id == *id).map(|l| l.songs.clone()).unwrap_or_default();
                page(
                    songs
                        .iter()
                        .map(|s| {
                            let (a, n) = s.split_once("Lied").unwrap_or((s, "1"));
                            json!({"item": track(a, n.parse().unwrap_or(1))})
                        })
                        .collect(),
                    offset,
                    limit,
                )
            }
            ("PUT", ["playlists", id, "items"]) => {
                let l = lists.iter_mut().find(|l| l.id == *id).ok_or(ApiError::NotFound)?;
                let zahl = |k: &str| body.as_ref().and_then(|b| b[k].as_u64()).map(|n| n as usize);
                let (Some(von), Some(vor)) = (zahl("range_start"), zahl("insert_before")) else { return Err(ApiError::Other("unvollständig".into())) };
                if von >= l.songs.len() || vor > l.songs.len() {
                    return Err(ApiError::Other("Spotify antwortet mit Fehler 400.".into()));
                }
                let lied = l.songs.remove(von);
                l.songs.insert(if vor > von { vor - 1 } else { vor }, lied);
                json!({"snapshot_id":stand(l)})
            }
            ("POST", ["playlists", id, "items"]) => {
                let l = lists.iter_mut().find(|l| l.id == *id).ok_or(ApiError::NotFound)?;
                for uri in body.iter().flat_map(|b| b["uris"].as_array().cloned().unwrap_or_default()) {
                    l.songs.push(uri.as_str().unwrap_or_default().rsplit(':').next().unwrap_or_default().to_string());
                }
                json!({"snapshot_id":"x"})
            }
            ("DELETE", ["playlists", id, "items"]) => {
                let l = lists.iter_mut().find(|l| l.id == *id).ok_or(ApiError::NotFound)?;
                for item in body.iter().flat_map(|b| b["items"].as_array().cloned().unwrap_or_default()) {
                    l.songs.retain(|s| !item["uri"].as_str().unwrap_or_default().ends_with(&format!(":{s}")));
                }
                json!({"snapshot_id":"x"})
            }
            _ => return Err(ApiError::NotFound),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn anfragen_halten_abstand() {
        let start = tokio::time::Instant::now();
        an_der_reihe().await;
        tokio::join!(an_der_reihe(), an_der_reihe(), an_der_reihe());
        assert!(start.elapsed() >= ABSTAND * 3, "gleichzeitige Anfragen gehen nacheinander hinaus");
        // im Protokoll stehen nie Nummern oder Suchwörter
        assert_eq!(art(&format!("{API}/artists/4aawyAB9/albums?limit=10")), "artists/albums");
        assert_eq!(art(&format!("{API}/search?q=geheim")), "search");
    }

    #[test]
    fn invented_answers_page_like_spotify() {
        let v = erfunden::answer("GET", &format!("{API}/artists/Artist1/albums?limit=10&offset=10"), None).unwrap();
        assert_eq!(v["items"].as_array().unwrap().len(), 4);
        assert!(v["next"].is_null());
        let first = erfunden::answer("GET", &format!("{API}/artists/Artist1/albums?limit=10"), None).unwrap();
        let second = erfunden::answer("GET", first["next"].as_str().unwrap(), None).unwrap();
        assert_eq!(second["items"], v["items"]);
        assert_eq!(erfunden::answer("GET", &format!("{API}/gibtsnicht"), None), Err(ApiError::NotFound));
        assert_eq!(query(&[("q", "a b&c")]), "q=a+b%26c");
    }

    /// Niemand soll Minuten umrechnen: Die Meldung nennt Tag und Uhrzeit
    #[test]
    fn sperre_nennt_das_ende() {
        let t = |s: &str| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        let jetzt = t("2026-12-24 14:50");
        assert_eq!(uhrzeit(t("2026-12-24 23:40"), jetzt), "heute, 23:40 Uhr");
        assert_eq!(uhrzeit(t("2026-12-25 01:05"), jetzt), "morgen, 1:05 Uhr");
        assert_eq!(uhrzeit(t("2026-12-27 08:00"), jetzt), "Sonntag, 8:00 Uhr");
        assert_eq!(uhrzeit(t("2026-12-31 08:00"), jetzt), "Donnerstag, 31.12., 8:00 Uhr");
        let text = ApiError::Blocked(530 * 60).text();
        assert!(text.contains(" Uhr") && text.contains("gibt Spotify vor") && !text.contains("Minuten"), "{text}");
    }
}
