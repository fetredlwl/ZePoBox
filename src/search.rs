//! Suche für die Bibliothek der Eltern-Seite, wie im Fork: Podcasts im Verzeichnis von Apple, Sendungen der
//! ARD Audiothek und Radiosender bei radio-browser.info. Alle drei sind frei, ohne Schlüssel und ohne Anmeldung.
//!
//! Ein Treffer hat schon die Form eines Eintrags der Medienliste (Titel, Bild, Quelle), die Seite muss nur
//! noch Kategorie und Künstler wählen lassen.
//!
//! „Für Kinder“ (Vorgabe, wie in der MuPiBox): Podcasts nur aus Apples Rubriken für Kinder (ohne „Eltern“ und
//! „Tiere“, ohne „explicit“), Radiosender nur mit einem Kinder-Stichwort bei radio-browser.info. Sendungen der
//! ARD nur aus der Rubrik „Für Kinder“ oder mit einem passenden Namen. Dazu Vorschläge für Kinder, ohne Suchbegriff.

use crate::diagnose::{dienst, ereignis::Dienst};
use std::time::{Duration, Instant};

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
    /// eigene Suche mit den Zugangsdaten der Eltern (spotify_search.rs)
    Spotify,
}

/// Ein Treffer: so, wie er in die Medienliste käme
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub title: String,
    /// Zweite Zeile: Autor, Sender, Land
    pub sub: String,
    pub cover: String,
    /// Vorgeschlagene Rubrik (leer: die, die gerade in der Bibliothek offen ist)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub category: String,
    pub source: serde_json::Value,
}

pub fn clean(text: &str, max: usize) -> String {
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
        // (die Liste der Charts kennt keine Rubriken: dort gelten alle als für Kinder)
        let has = |list: &[&str]| self.genre_ids.iter().any(|g| list.contains(&g.as_str()));
        has(&APPLE_KIDS) && !has(&APPLE_NOT_KIDS) && self.collection_explicitness.as_deref() != Some("explicit")
    }
}

pub fn parse_apple(body: &[u8], kids: bool) -> anyhow::Result<Vec<Hit>> {
    let answer: AppleAnswer = serde_json::from_slice(body)?;
    let mut out: Vec<Hit> = Vec::new();
    for h in answer.results {
        if kids && !h.for_kids() {
            continue;
        }
        let (Some(feed), Some(title)) = (h.feed_url, h.collection_name) else { continue };
        let title = clean(&title, 200);
        if !web_url(&feed) || title.is_empty() || out.iter().any(|o| o.source["feed"] == feed.as_str()) {
            continue;
        }
        let cover = h.artwork_url600.or(h.artwork_url100).unwrap_or_default();
        out.push(Hit { title, sub: clean(&h.artist_name.unwrap_or_default(), 120), cover: https_or_empty(&cover), category: String::new(), source: json!({ "kind": "podcast", "feed": feed }) });
    }
    out.truncate(MAX_HITS);
    Ok(out)
}

async fn podcasts(http: &reqwest::Client, term: &str, kids: bool) -> anyhow::Result<Vec<Hit>> {
    dienst(Dienst::Apple, apple_search(http, term, kids).await)
}

async fn apple_search(http: &reqwest::Client, term: &str, kids: bool) -> anyhow::Result<Vec<Hit>> {
    let limit = if kids { "100" } else { "25" };
    let body = http
        .get("https://itunes.apple.com/search")
        .query(&[("media", "podcast"), ("entity", "podcast"), ("term", term), ("country", "DE"), ("limit", limit)])
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    parse_apple(&body, kids)
}

/// Nummern der Podcasts aus Apples Charts (`…/rss/toppodcasts/…/json`)
pub fn parse_chart_ids(body: &[u8]) -> anyhow::Result<Vec<String>> {
    let v: serde_json::Value = serde_json::from_slice(body)?;
    let entries = match &v["feed"]["entry"] {
        serde_json::Value::Array(a) => a.clone(),
        e @ serde_json::Value::Object(_) => vec![e.clone()],
        _ => Vec::new(),
    };
    Ok(entries
        .iter()
        .filter_map(|e| e["id"]["attributes"]["im:id"].as_str())
        .filter(|id| !id.is_empty() && id.len() <= 15 && id.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_string)
        .collect())
}

async fn get_bytes(http: &reqwest::Client, url: &str) -> anyhow::Result<Vec<u8>> {
    crate::episodes::read_limited(http.get(url).timeout(Duration::from_secs(10)).send().await?.error_for_status()?, 8 * 1024 * 1024).await
}

/// Vorschläge: die beliebtesten deutschen Podcasts der Rubriken „Geschichten für Kinder“ und „Bildung für Kinder“
/// bei Apple, dazu Kindersendungen der ARD Audiothek (wie die MuPiBox)
async fn podcast_suggestions(http: &reqwest::Client) -> anyhow::Result<Vec<Hit>> {
    let mut ids: Vec<String> = Vec::new();
    for genre in ["1520", "1519"] {
        match get_bytes(http, &format!("https://itunes.apple.com/de/rss/toppodcasts/limit=25/genre={genre}/json")).await.and_then(|b| parse_chart_ids(&b)) {
            Ok(list) => ids.extend(list.into_iter().filter(|id| !ids.contains(id)).collect::<Vec<_>>()),
            Err(e) => {
                log::info!("Podcast-Charts ({genre}): {e:#}");
                let _ = dienst::<()>(Dienst::Apple, Err(e));
            }
        }
    }
    let mut out = Vec::new();
    if !ids.is_empty() {
        ids.truncate(40);
        let body = http
            .get("https://itunes.apple.com/lookup")
            .query(&[("id", ids.join(",").as_str()), ("entity", "podcast"), ("country", "DE")])
            .timeout(Duration::from_secs(10))
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        out = parse_apple(&body, true)?;
    }
    if let Ok(ard_hits) = ard_kids(http).await {
        for h in ard_hits.into_iter().take(10) {
            if !out.iter().any(|o| o.title.eq_ignore_ascii_case(&h.title)) {
                out.push(h);
            }
        }
    }
    anyhow::ensure!(!out.is_empty(), "keine Vorschläge");
    Ok(out)
}

// ---------- ARD Audiothek ----------

#[derive(Deserialize)]
struct ArdAnswer {
    data: Option<ArdData>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArdData {
    search: Option<ArdSearch>,
    /// (alle Sendungen einer Rubrik)
    program_sets: Option<ArdNodes>,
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
    editorial_category_id: Option<String>,
    last_item_added: Option<String>,
}

/// Rubrik „Für Kinder“ der ARD Audiothek
const ARD_KIDS: &str = "42914714";
/// … oder ein Name, der es sagt (wie im Fork)
const ARD_KIDS_TITLE: [&str; 12] =
    ["kind", "kids", "märchen", "gute-nacht", "sandmännchen", "betthupferl", "ohrenbär", "kakadu", "figarino", "checker", "mikado", "tigerente"];

impl ArdShow {
    fn for_kids(&self) -> bool {
        let title = self.title.as_deref().unwrap_or_default().to_lowercase();
        self.editorial_category_id.as_deref() == Some(ARD_KIDS) || ARD_KIDS_TITLE.iter().any(|w| title.contains(w))
    }
}

#[derive(Deserialize)]
struct ArdImage {
    url: Option<String>,
}

#[derive(Deserialize)]
struct ArdService {
    title: Option<String>,
}

pub fn parse_ard(body: &[u8], kids: bool) -> anyhow::Result<Vec<Hit>> {
    let answer: ArdAnswer = serde_json::from_slice(body)?;
    let mut shows = match answer.data {
        // (alle einer Rubrik: die mit den neuesten Folgen zuerst)
        Some(ArdData { program_sets: Some(all), .. }) => {
            let mut nodes = all.nodes;
            nodes.sort_by(|a, b| b.last_item_added.cmp(&a.last_item_added));
            nodes
        }
        Some(d) => d.search.and_then(|s| s.program_sets).map(|p| p.nodes).unwrap_or_default(),
        None => Vec::new(),
    };
    shows.retain(|s| !kids || s.for_kids());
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
            category: String::new(),
            source: json!({ "kind": "ard", "show": id }),
        });
    }
    out.truncate(MAX_HITS);
    Ok(out)
}

const ARD_FIELDS: &str = "nodes { id title numberOfElements editorialCategoryId lastItemAdded image { url } publicationService { title } }";

async fn ard(http: &reqwest::Client, term: &str, kids: bool) -> anyhow::Result<Vec<Hit>> {
    let query = format!("query($q: String, $limit: Int) {{ search(query: $q, limit: $limit) {{ programSets {{ {ARD_FIELDS} }} }} }}");
    ard_query(http, json!({ "query": query, "variables": { "q": term, "limit": 40 } }), kids).await
}

/// Alle Kindersendungen der ARD Audiothek, die mit den neuesten Folgen zuerst
async fn ard_kids(http: &reqwest::Client) -> anyhow::Result<Vec<Hit>> {
    let query = format!(
        "query($cat: String) {{ programSets(first: 100, filter: {{ editorialCategoryId: {{ equalTo: $cat }}, numberOfElements: {{ greaterThan: 0 }} }}) {{ {ARD_FIELDS} }} }}"
    );
    ard_query(http, json!({ "query": query, "variables": { "cat": ARD_KIDS } }), true).await
}

async fn ard_query(http: &reqwest::Client, body: serde_json::Value, kids: bool) -> anyhow::Result<Vec<Hit>> {
    dienst(Dienst::Ard, ard_ask(http, body, kids).await)
}

async fn ard_ask(http: &reqwest::Client, body: serde_json::Value, kids: bool) -> anyhow::Result<Vec<Hit>> {
    let body = http
        .post(ARD_ENDPOINT)
        .json(&body)
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    parse_ard(&body, kids)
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
    clickcount: Option<i64>,
}

impl Station {
    fn for_kids(&self) -> bool {
        self.tags.as_deref().unwrap_or_default().split(',').any(|t| RADIO_KIDS.contains(&t.trim().to_lowercase().as_str()))
    }
}

pub fn parse_radio(body: &[u8], kids: bool) -> anyhow::Result<Vec<Hit>> {
    let mut stations: Vec<Station> = serde_json::from_slice(body)?;
    // (die beliebtesten zuerst, auch wenn die Antworten mehrerer Anfragen zusammenkommen)
    stations.sort_by_key(|s| std::cmp::Reverse(s.clickcount.unwrap_or(0)));
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for s in stations {
        if kids && !s.for_kids() {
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
            category: String::new(),
            source: json!({ "kind": "radio", "stream": url }),
        });
    }
    out.truncate(MAX_HITS);
    Ok(out)
}

/// Eine Anfrage an radio-browser.info (rohe Antwort; fällt ein Server aus, der nächste)
async fn radio_query(http: &reqwest::Client, params: &[(&str, &str)]) -> anyhow::Result<Vec<u8>> {
    let mut last = anyhow::anyhow!("radio-browser nicht erreichbar");
    for server in RADIO_SERVERS {
        let mut query: Vec<(&str, &str)> = vec![("language", "german"), ("hidebroken", "true"), ("order", "clickcount"), ("reverse", "true")];
        query.extend_from_slice(params);
        let answer = async {
            anyhow::Ok(
                http.get(format!("{server}/json/stations/search"))
                    .query(&query)
                    .timeout(Duration::from_secs(8))
                    .send()
                    .await?
                    .error_for_status()?
                    .bytes()
                    .await?
                    .to_vec(),
            )
        }
        .await;
        match answer {
            Ok(body) => return Ok(body),
            Err(e) => last = e,
        }
    }
    // (erst, wenn keiner der Server ging)
    dienst(Dienst::RadioBrowser, Err(last))
}

async fn radio(http: &reqwest::Client, term: &str, kids: bool) -> anyhow::Result<Vec<Hit>> {
    let body = radio_query(http, &[("name", term), ("limit", if kids { "200" } else { "60" })]).await?;
    parse_radio(&body, kids)
}

/// Vorschläge: die beliebtesten deutschsprachigen Sender mit den Stichworten „kids“, „children“ oder „kinder“
async fn radio_suggestions(http: &reqwest::Client) -> anyhow::Result<Vec<Hit>> {
    let mut all: Vec<serde_json::Value> = Vec::new();
    let mut last = None;
    for tag in ["kids", "children", "kinder"] {
        match radio_query(http, &[("tag", tag), ("limit", "40")]).await.and_then(|b| Ok(serde_json::from_slice::<Vec<serde_json::Value>>(&b)?)) {
            Ok(list) => all.extend(list),
            Err(e) => last = Some(e),
        }
    }
    if all.is_empty()
        && let Some(e) = last
    {
        return Err(e);
    }
    parse_radio(&serde_json::to_vec(&all)?, true)
}

/// Die Vorschläge, sechs Stunden lang gemerkt
static VORSCHLAEGE: std::sync::Mutex<Vec<(Kind, Instant, Vec<Hit>)>> = std::sync::Mutex::new(Vec::new());

/// Für Tests: Vorschläge, als wären sie gerade geholt (kein Test hängt am Internet)
#[cfg(test)]
pub fn vorschlaege_merken(kind: Kind, hits: Vec<Hit>) {
    VORSCHLAEGE.lock().expect("cache").push((kind, Instant::now(), hits));
}

/// Vorschläge für Kinder (Podcasts und ARD zusammen, oder Radio), sechs Stunden zwischengespeichert
pub async fn suggestions(http: &reqwest::Client, kind: Kind) -> Result<Vec<Hit>, String> {
    let kind = if kind == Kind::Ard { Kind::Podcast } else { kind };
    if let Some((_, _, hits)) = VORSCHLAEGE.lock().expect("cache").iter().find(|(k, at, _)| *k == kind && at.elapsed() < Duration::from_secs(6 * 3600)) {
        return Ok(hits.clone());
    }
    let found = match kind {
        Kind::Spotify => return Err("Für Spotify gibt es keine Vorschläge.".into()),
        Kind::Radio => radio_suggestions(http).await,
        _ => podcast_suggestions(http).await,
    };
    match found {
        Ok(hits) => {
            let mut cache = VORSCHLAEGE.lock().expect("cache");
            cache.retain(|(k, _, _)| *k != kind);
            cache.push((kind, Instant::now(), hits.clone()));
            Ok(hits)
        }
        Err(e) => {
            log::warn!("Vorschläge ({kind:?}): {e:#}");
            Err("Die Vorschläge gehen gerade nicht. Ist die Box mit dem Internet verbunden?".into())
        }
    }
}

/// Suchen (2–100 Zeichen); `kids`: nur Inhalte für Kinder
pub async fn search(http: &reqwest::Client, kind: Kind, term: &str, kids: bool) -> Result<Vec<Hit>, String> {
    let term = clean(term, 100);
    if term.chars().count() < 2 {
        return Err("Bitte mindestens zwei Buchstaben eingeben.".into());
    }
    let found = match kind {
        Kind::Podcast => podcasts(http, &term, kids).await,
        Kind::Ard => ard(http, &term, kids).await,
        Kind::Radio => radio(http, &term, kids).await,
        // (braucht die Zugangsdaten: web.rs fragt spotify_search direkt)
        Kind::Spotify => return Err("Die Spotify-Suche ist noch nicht eingerichtet.".into()),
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
        assert_eq!(parse_apple(body, false).unwrap().len(), 5, "„Alles“: ohne Filter");
        let hits = parse_apple(body, true).unwrap();
        assert_eq!(hits.len(), 2, "nur Kinder-Rubriken, ohne Eltern und explicit");
        assert_eq!(hits[0].title, "Lumi erzählt");
        assert_eq!(hits[0].source, json!({ "kind": "podcast", "feed": "https://example.org/lumi.xml" }));
        assert_eq!(hits[1].cover, "", "Bilder nur über https");
    }

    #[test]
    fn chart_ids() {
        let body = br#"{"feed":{"entry":[{"id":{"attributes":{"im:id":"123"}}},{"id":{"attributes":{"im:id":"../x"}}},{"id":{"attributes":{"im:id":"456"}}}]}}"#;
        assert_eq!(parse_chart_ids(body).unwrap(), vec!["123", "456"]);
        // (nur ein Eintrag: Apple schickt dann kein Feld, sondern ein Objekt)
        let one = br#"{"feed":{"entry":{"id":{"attributes":{"im:id":"789"}}}}}"#;
        assert_eq!(parse_chart_ids(one).unwrap(), vec!["789"]);
    }

    #[test]
    fn shows_from_ard() {
        let body = br#"{"data":{"search":{"programSets":{"nodes":[
            {"id":"12345678","title":"Der erfundene Igel","numberOfElements":12,"image":{"url":"https://example.org/igel?w={width}"},"publicationService":{"title":"Beispielradio"}},
            {"id":"99","title":"Leer","numberOfElements":0},
            {"id":"../../etc","title":"B\u00f6se","numberOfElements":3}]}}}}"#;
        let hits = parse_ard(body, false).unwrap();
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
        assert_eq!(parse_radio(body, false).unwrap().len(), 3, "„Alles“: ohne Stichwort-Filter");
        let hits = parse_radio(body, true).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].sub, "DE · MP3");
        assert_eq!(hits[0].source, json!({ "kind": "radio", "stream": "https://example.org/kinder.mp3" }));
    }
}
