//! Suche für die Bibliothek der Eltern-Seite, wie im Fork: Podcasts im Verzeichnis von Apple, Sendungen der
//! ARD Audiothek und Radiosender bei radio-browser.info. Alle drei sind frei, ohne Schlüssel und ohne Anmeldung.
//!
//! Ein Treffer hat schon die Form eines Eintrags der Medienliste (Titel, Bild, Quelle), die Seite muss nur
//! noch Kategorie und Künstler wählen lassen.
//!
//! Nur Kinderinhalte, wie in der MuPiBox: Podcasts aus Apples Rubriken für Kinder (ohne „Eltern“ und „Tiere“,
//! ohne „explicit“), Radiosender mit einem Kinder-Stichwort bei radio-browser.info. Die ARD-Suche bleibt offen
//! (dort gibt es kein verlässliches Merkmal).

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

const ARD_ENDPOINT: &str = "https://api.ardaudiothek.de/graphql";
/// radio-browser.info läuft auf mehreren Servern; fällt einer aus, der nächste
const RADIO_SERVERS: [&str; 3] = ["https://de1.api.radio-browser.info", "https://de2.api.radio-browser.info", "https://fi1.api.radio-browser.info"];
const MAX_HITS: usize = 25;
/// Apples Podcast-Rubriken: Kinder & Familie, Bildung für Kinder, Geschichten für Kinder
const APPLE_KIDS: [&str; 3] = ["1305", "1519", "1520"];
/// … aber nicht: Elternsein, Haustiere & Tiere (stehen auch unter „Kinder & Familie“)
const APPLE_NOT_KIDS: [&str; 2] = ["1521", "1522"];
/// Stichworte für Kindersender bei radio-browser.info (wie in der MuPiBox)
const RADIO_KIDS: [&str; 10] = ["kids", "children", "kinder", "kinderradio", "enfants", "bambini", "niños", "barn", "dzieci", "kinderen"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Podcast,
    Ard,
    Radio,
}

/// Ein Treffer: so, wie er in die Medienliste käme
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub title: String,
    /// Zweite Zeile: Autor, Sender, Land
    pub sub: String,
    pub cover: String,
    pub source: serde_json::Value,
}

fn clean(text: &str, max: usize) -> String {
    text.trim().chars().filter(|c| !c.is_control()).take(max).collect()
}

fn https_or_empty(url: &str) -> String {
    if url.starts_with("https://") && url.len() <= 2000 { url.to_string() } else { String::new() }
}

fn web_url(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://")) && url.len() <= 2000 && !url.chars().any(char::is_whitespace)
}

// ---------- Podcasts (Apple) ----------

#[derive(Deserialize)]
struct AppleAnswer {
    #[serde(default)]
    results: Vec<AppleHit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppleHit {
    collection_name: Option<String>,
    artist_name: Option<String>,
    feed_url: Option<String>,
    artwork_url600: Option<String>,
    artwork_url100: Option<String>,
    #[serde(default)]
    genre_ids: Vec<String>,
    collection_explicitness: Option<String>,
}

impl AppleHit {
    fn for_kids(&self) -> bool {
        let has = |list: &[&str]| self.genre_ids.iter().any(|g| list.contains(&g.as_str()));
        has(&APPLE_KIDS) && !has(&APPLE_NOT_KIDS) && self.collection_explicitness.as_deref() != Some("explicit")
    }
}

pub fn parse_apple(body: &[u8]) -> anyhow::Result<Vec<Hit>> {
    let answer: AppleAnswer = serde_json::from_slice(body)?;
    let mut out: Vec<Hit> = Vec::new();
    for h in answer.results {
        if !h.for_kids() {
            continue;
        }
        let (Some(feed), Some(title)) = (h.feed_url, h.collection_name) else { continue };
        let title = clean(&title, 200);
        if !web_url(&feed) || title.is_empty() || out.iter().any(|o| o.source["feed"] == feed.as_str()) {
            continue;
        }
        let cover = h.artwork_url600.or(h.artwork_url100).unwrap_or_default();
        out.push(Hit { title, sub: clean(&h.artist_name.unwrap_or_default(), 120), cover: https_or_empty(&cover), source: json!({ "kind": "podcast", "feed": feed }) });
    }
    out.truncate(MAX_HITS);
    Ok(out)
}

async fn podcasts(http: &reqwest::Client, term: &str) -> anyhow::Result<Vec<Hit>> {
    let body = http
        .get("https://itunes.apple.com/search")
        .query(&[("media", "podcast"), ("entity", "podcast"), ("term", term), ("country", "DE"), ("limit", "100")])
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    parse_apple(&body)
}

// ---------- ARD Audiothek ----------

#[derive(Deserialize)]
struct ArdAnswer {
    data: Option<ArdData>,
}

#[derive(Deserialize)]
struct ArdData {
    search: Option<ArdSearch>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArdSearch {
    program_sets: Option<ArdNodes>,
}

#[derive(Deserialize)]
struct ArdNodes {
    #[serde(default)]
    nodes: Vec<ArdShow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArdShow {
    id: Option<String>,
    title: Option<String>,
    number_of_elements: Option<u64>,
    image: Option<ArdImage>,
    publication_service: Option<ArdService>,
}

#[derive(Deserialize)]
struct ArdImage {
    url: Option<String>,
}

#[derive(Deserialize)]
struct ArdService {
    title: Option<String>,
}

pub fn parse_ard(body: &[u8]) -> anyhow::Result<Vec<Hit>> {
    let answer: ArdAnswer = serde_json::from_slice(body)?;
    let shows = answer.data.and_then(|d| d.search).and_then(|s| s.program_sets).map(|p| p.nodes).unwrap_or_default();
    let mut out = Vec::new();
    for s in shows {
        let (Some(id), Some(title)) = (s.id, s.title) else { continue };
        // (nur Sendungen mit Folgen; die Nummer sind nur Ziffern, wie in den Links der Audiothek)
        if s.number_of_elements.unwrap_or(0) == 0 || id.is_empty() || id.len() > 20 || !id.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let cover = s.image.and_then(|i| i.url).unwrap_or_default().replace("{width}", "600");
        let station = s.publication_service.and_then(|p| p.title).unwrap_or_default();
        out.push(Hit {
            title: clean(&title, 200),
            sub: clean(&format!("{station} · {} Folgen", s.number_of_elements.unwrap_or(0)), 120).trim_start_matches(" · ").to_string(),
            cover: https_or_empty(&cover),
            source: json!({ "kind": "ard", "show": id }),
        });
    }
    out.truncate(MAX_HITS);
    Ok(out)
}

async fn ard(http: &reqwest::Client, term: &str) -> anyhow::Result<Vec<Hit>> {
    let query = "query($q: String, $limit: Int) { search(query: $q, limit: $limit) { programSets { nodes { id title numberOfElements image { url } publicationService { title } } } } }";
    let body = http
        .post(ARD_ENDPOINT)
        .json(&json!({ "query": query, "variables": { "q": term, "limit": 40 } }))
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    parse_ard(&body)
}

// ---------- Radio (radio-browser.info) ----------

#[derive(Deserialize)]
struct Station {
    name: Option<String>,
    url_resolved: Option<String>,
    favicon: Option<String>,
    countrycode: Option<String>,
    codec: Option<String>,
    hls: Option<u8>,
    lastcheckok: Option<u8>,
    /// Stichworte, mit Komma getrennt
    tags: Option<String>,
}

impl Station {
    fn for_kids(&self) -> bool {
        self.tags.as_deref().unwrap_or_default().split(',').any(|t| RADIO_KIDS.contains(&t.trim().to_lowercase().as_str()))
    }
}

pub fn parse_radio(body: &[u8]) -> anyhow::Result<Vec<Hit>> {
    let stations: Vec<Station> = serde_json::from_slice(body)?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for s in stations {
        if !s.for_kids() {
            continue;
        }
        let (Some(name), Some(url)) = (s.name, s.url_resolved) else { continue };
        let name = clean(&name, 200);
        let codec = s.codec.unwrap_or_default().to_lowercase();
        // (wie im Fork: nur geprüfte Sender, die mpv sicher spielt; jeder Name einmal)
        if name.is_empty() || !web_url(&url) || s.hls == Some(1) || s.lastcheckok != Some(1) || !["mp3", "aac", "aac+", "ogg", "opus"].contains(&codec.as_str()) {
            continue;
        }
        if !seen.insert(name.to_lowercase()) {
            continue;
        }
        out.push(Hit {
            title: name,
            sub: clean(&format!("{} · {}", s.countrycode.unwrap_or_default(), codec.to_uppercase()), 60).trim_start_matches(" · ").to_string(),
            cover: https_or_empty(&s.favicon.unwrap_or_default()),
            source: json!({ "kind": "radio", "stream": url }),
        });
    }
    out.truncate(MAX_HITS);
    Ok(out)
}

async fn radio(http: &reqwest::Client, term: &str) -> anyhow::Result<Vec<Hit>> {
    let mut last = anyhow::anyhow!("radio-browser nicht erreichbar");
    for server in RADIO_SERVERS {
        let answer = async {
            let body = http
                .get(format!("{server}/json/stations/search"))
                .query(&[
                    ("name", term),
                    ("language", "german"),
                    ("hidebroken", "true"),
                    ("order", "clickcount"),
                    ("reverse", "true"),
                    ("limit", "200"),
                ])
                .timeout(Duration::from_secs(8))
                .send()
                .await?
                .error_for_status()?
                .bytes()
                .await?;
            parse_radio(&body)
        }
        .await;
        match answer {
            Ok(hits) => return Ok(hits),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Suchen (2–100 Zeichen)
pub async fn search(http: &reqwest::Client, kind: Kind, term: &str) -> Result<Vec<Hit>, String> {
    let term = clean(term, 100);
    if term.chars().count() < 2 {
        return Err("Bitte mindestens zwei Buchstaben eingeben.".into());
    }
    let found = match kind {
        Kind::Podcast => podcasts(http, &term).await,
        Kind::Ard => ard(http, &term).await,
        Kind::Radio => radio(http, &term).await,
    };
    found.map_err(|e| {
        log::warn!("Suche ({kind:?}): {e:#}");
        "Die Suche geht gerade nicht. Ist die Box mit dem Internet verbunden?".to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn podcasts_from_apple() {
        let body = br#"{"resultCount":4,"results":[
            {"collectionName":"Lumi erz\u00e4hlt","artistName":"Erfundener Verlag","feedUrl":"https://example.org/lumi.xml","artworkUrl600":"https://example.org/lumi.jpg","genreIds":["1520","26"]},
            {"collectionName":"Ohne Feed","artistName":"X","genreIds":["1305"]},
            {"collectionName":"Lumi erz\u00e4hlt (doppelt)","feedUrl":"https://example.org/lumi.xml","genreIds":["1305"]},
            {"collectionName":"Komischer Link","feedUrl":"javascript:alert(1)","genreIds":["1305"]},
            {"collectionName":"Unsicheres Bild","feedUrl":"http://example.org/b.xml","artworkUrl100":"http://example.org/b.jpg","genreIds":["1519"]},
            {"collectionName":"Nachrichten","feedUrl":"https://example.org/news.xml","genreIds":["1489","26"]},
            {"collectionName":"Elternrunde","feedUrl":"https://example.org/eltern.xml","genreIds":["1305","1521"]},
            {"collectionName":"Grob","feedUrl":"https://example.org/grob.xml","genreIds":["1520"],"collectionExplicitness":"explicit"}]}"#;
        let hits = parse_apple(body).unwrap();
        assert_eq!(hits.len(), 2, "nur Kinder-Rubriken, ohne Eltern und explicit");
        assert_eq!(hits[0].title, "Lumi erzählt");
        assert_eq!(hits[0].source, json!({ "kind": "podcast", "feed": "https://example.org/lumi.xml" }));
        assert_eq!(hits[1].cover, "", "Bilder nur über https");
    }

    #[test]
    fn shows_from_ard() {
        let body = br#"{"data":{"search":{"programSets":{"nodes":[
            {"id":"12345678","title":"Der erfundene Igel","numberOfElements":12,"image":{"url":"https://example.org/igel?w={width}"},"publicationService":{"title":"Beispielradio"}},
            {"id":"99","title":"Leer","numberOfElements":0},
            {"id":"../../etc","title":"B\u00f6se","numberOfElements":3}]}}}}"#;
        let hits = parse_ard(body).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].sub, "Beispielradio · 12 Folgen");
        assert_eq!(hits[0].cover, "https://example.org/igel?w=600");
        assert_eq!(hits[0].source, json!({ "kind": "ard", "show": "12345678" }));
    }

    #[test]
    fn stations_from_radio_browser() {
        let body = br#"[
            {"name":"Erfundenes Kinderradio","url_resolved":"https://example.org/kinder.mp3","favicon":"https://example.org/k.png","countrycode":"DE","codec":"MP3","hls":0,"lastcheckok":1,"tags":"music, Kinder ,hoerspiel"},
            {"name":"erfundenes kinderradio","url_resolved":"https://example.org/kinder2.mp3","codec":"MP3","hls":0,"lastcheckok":1,"tags":"kids"},
            {"name":"Kaputt","url_resolved":"https://example.org/k.mp3","codec":"MP3","hls":0,"lastcheckok":0,"tags":"kids"},
            {"name":"HLS","url_resolved":"https://example.org/k.m3u8","codec":"AAC","hls":1,"lastcheckok":1,"tags":"kids"},
            {"name":"Video","url_resolved":"https://example.org/v","codec":"H264","hls":0,"lastcheckok":1,"tags":"kids"},
            {"name":"Erwachsenenwelle","url_resolved":"https://example.org/pop.mp3","codec":"MP3","hls":0,"lastcheckok":1,"tags":"pop,news"},
            {"name":"Kinderlos FM","url_resolved":"https://example.org/kl.mp3","codec":"MP3","hls":0,"lastcheckok":1,"tags":"kinderlos"}]"#;
        let hits = parse_radio(body).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].sub, "DE · MP3");
        assert_eq!(hits[0].source, json!({ "kind": "radio", "stream": "https://example.org/kinder.mp3" }));
    }
}
