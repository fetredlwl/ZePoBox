//! Folgenlisten: Podcasts (RSS) und Sendungen in ARD Sounds.
//!
//! Die ARD-Abfrage folgt `ard-sounds.ts` der MuPiBox (Copyright MuPiBox.de, MIT).

use crate::diagnose::{dienst, ereignis::Dienst};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

const ARD_ENDPOINT: &str = "https://api.ardaudiothek.de/graphql";
/// So viele Folgen holt die Box höchstens
pub(crate) const MAX_EPISODES: usize = 300;
/// Breite der ARD-Bilder in Pixeln (die Kacheln sind kleiner)
const ARD_PICTURE_WIDTH: u32 = 400;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Show {
    pub title: String,
    pub image: String,
    /// Neueste zuerst
    pub episodes: Vec<Episode>,
    /// Nicht frisch geholt, sondern die zuletzt gemerkte Liste (z. B. ohne Internet)
    #[serde(skip)]
    pub gemerkt: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Episode {
    pub id: String,
    pub title: String,
    /// Tag der Veröffentlichung, schon zum Anzeigen (z. B. „12.03.2026“), oder leer
    pub date: String,
    /// Veröffentlicht (Sekunden seit 1970), 0 = unbekannt
    #[serde(default)]
    pub published: u64,
    /// Länge in Sekunden (0 = unbekannt)
    pub duration: u64,
    pub url: String,
    pub image: String,
    /// ARD: von hier darf die Folge heruntergeladen werden (leer: nur hören)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub download: String,
    /// ARD: so lange ist sie online (Sekunden seit 1970, 0 = unbegrenzt)
    #[serde(default)]
    pub until: u64,
}

pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("ZePoBox/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP-Client")
}

/// Antwort lesen, aber höchstens `max` Bytes: Eine fremde Adresse (Podcast-Feed, Folgenbild) könnte sonst
/// beliebig viel schicken, bis dem Pi der Speicher ausgeht
pub async fn read_limited(mut res: reqwest::Response, max: usize) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(res.content_length().is_none_or(|n| n <= max as u64), "Antwort zu groß");
    let mut out = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        anyhow::ensure!(out.len() + chunk.len() <= max, "Antwort zu groß");
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Größte Folgenliste, die die Box liest (große Feeds mit Hunderten Folgen haben einige MB)
const MAX_FEED: usize = 32 * 1024 * 1024;

/// Holt die Folgen; geht das nicht, die zuletzt geholte Liste aus dem Zwischenspeicher
pub async fn load_podcast(client: &reqwest::Client, feed: &str, cache_dir: &Path) -> anyhow::Result<Show> {
    let cache = cache_file(cache_dir, "feed", feed);
    let fresh = async {
        let bytes = if feed.starts_with("http://") || feed.starts_with("https://") {
            read_limited(client.get(feed).send().await?.error_for_status()?, MAX_FEED).await?
        } else {
            tokio::fs::read(feed).await?
        };
        parse_rss(&bytes)
    };
    with_cache(dienst(Dienst::Podcast, fresh.await), &cache).await
}

pub async fn load_ard(client: &reqwest::Client, show_id: &str, cache_dir: &Path) -> anyhow::Result<Show> {
    let cache = cache_file(cache_dir, "ard", show_id);
    with_cache(dienst(Dienst::Ard, fetch_ard(client, show_id).await), &cache).await
}

/// So lange gilt die gemerkte Folgenliste eines Spotify-Podcasts, ohne nachzufragen
const SPOTIFY_FRISCH: Duration = Duration::from_secs(1800);

/// Folgen eines Spotify-Podcasts (braucht die Zugangsdaten der Spotify-Suche). Kennt die Box die Sendung schon, holt
/// sie nur so viele Seiten, bis eine bekannte Folge kommt.
pub async fn load_spotify(client: &reqwest::Client, keys: &crate::spotify_search::Keys, show_id: &str, cache_dir: &Path) -> anyhow::Result<Show> {
    anyhow::ensure!(crate::spotify_sync::valid_spotify_id(show_id), "keine Nummer einer Spotify-Sendung");
    let cache = cache_file(cache_dir, "spotify", show_id);
    let old = tokio::fs::read(&cache).await.ok().and_then(|b| serde_json::from_slice::<Show>(&b).ok());
    let age = std::fs::metadata(&cache).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    if let Some(show) = old.as_ref().filter(|_| age.is_some_and(|a| a < SPOTIFY_FRISCH)) {
        return Ok(show.clone());
    }
    let fresh = fetch_spotify(client, keys, show_id, old.as_ref()).await.map_err(|e| anyhow::anyhow!(e.text()));
    with_cache(fresh, &cache).await
}

async fn fetch_spotify(client: &reqwest::Client, keys: &crate::spotify_search::Keys, id: &str, old: Option<&Show>) -> Result<Show, crate::spotify_api::ApiError> {
    use crate::spotify_api::{ApiError, PAGE};
    use crate::spotify_search::{catalog, cover};
    let (title, image) = match old {
        Some(s) => (s.title.clone(), s.image.clone()),
        None => {
            let v = catalog(client, keys, &format!("/shows/{id}?market=DE")).await?;
            (v["name"].as_str().unwrap_or("Podcast").trim().chars().take(200).collect(), cover(&v["images"]))
        }
    };
    let mut episodes: Vec<Episode> = Vec::new();
    // (50 auf einmal, wo Spotify das noch erlaubt)
    // (einmal abgelehnt, fragt die Box bis zum Neustart gleich nach 10: Auch eine abgelehnte Anfrage zählt)
    static NUR_ZEHN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::Relaxed;
    let (mut size, mut offset) = (if NUR_ZEHN.load(Relaxed) { PAGE } else { 50 }, 0);
    let mut klein = false;
    loop {
        let v = match catalog(client, keys, &format!("/shows/{id}/episodes?market=DE&limit={size}&offset={offset}")).await {
            Err(ApiError::Other(_)) if size > PAGE => {
                size = PAGE;
                klein = true;
                continue;
            }
            r => r?,
        };
        // (erst wenn es mit 10 wirklich ging: es war nicht nur eine Störung)
        if klein {
            NUR_ZEHN.store(true, Relaxed);
        }
        let nodes = v["items"].as_array().cloned().unwrap_or_default();
        offset += nodes.len();
        for e in nodes.iter().filter_map(|e| spotify_episode(e, &image)) {
            if let Some(at) = old.and_then(|s| s.episodes.iter().position(|o| o.id == e.id)) {
                // (ab hier ist alles bekannt)
                episodes.extend(old.into_iter().flat_map(|s| s.episodes[at..].iter().cloned()));
                episodes.truncate(MAX_EPISODES);
                return Ok(Show { title, image, episodes, gemerkt: false });
            }
            episodes.push(e);
        }
        if nodes.is_empty() || !v["next"].is_string() || offset >= MAX_EPISODES {
            episodes.truncate(MAX_EPISODES);
            return Ok(Show { title, image, episodes, gemerkt: false });
        }
        if !crate::spotify_api::simulated() {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
}

fn spotify_episode(v: &serde_json::Value, show_image: &str) -> Option<Episode> {
    let id = v["id"].as_str().filter(|i| crate::spotify_sync::valid_spotify_id(i))?;
    if v["is_playable"] == false {
        return None;
    }
    let day = v["release_date"].as_str().unwrap_or_default();
    let image = crate::spotify_search::cover(&v["images"]);
    Some(Episode {
        id: id.into(),
        title: crate::search::clean(v["name"].as_str().unwrap_or("Folge"), 300),
        date: iso_day(day),
        published: day.parse::<chrono::NaiveDate>().ok().and_then(|d| d.and_hms_opt(12, 0, 0)).map_or(0, |d| d.and_utc().timestamp().max(0) as u64),
        duration: v["duration_ms"].as_u64().unwrap_or(0) / 1000,
        url: format!("spotify:episode:{id}"),
        image: if image.is_empty() { show_image.into() } else { image },
        ..Episode::default()
    })
}

async fn with_cache(fresh: anyhow::Result<Show>, cache: &Path) -> anyhow::Result<Show> {
    match fresh {
        Ok(show) => {
            if let Ok(json) = serde_json::to_vec(&show) {
                let _ = crate::state::write_atomic(cache, &json);
            }
            Ok(show)
        }
        Err(e) => match tokio::fs::read(cache).await.ok().and_then(|b| serde_json::from_slice::<Show>(&b).ok()) {
            Some(show) => {
                log::warn!("Folgen nicht geholt ({e:#}), nehme die gespeicherte Liste");
                Ok(Show { gemerkt: true, ..show })
            }
            None => Err(e),
        },
    }
}

fn cache_file(cache_dir: &Path, kind: &str, key: &str) -> PathBuf {
    cache_dir.join("folgen").join(format!("{kind}-{:016x}.json", fnv1a(key)))
}

/// Kurzer, fester Prüfwert für Dateinamen im Zwischenspeicher
pub fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

pub fn parse_rss(bytes: &[u8]) -> anyhow::Result<Show> {
    let channel = rss::Channel::read_from(bytes)?;
    let channel_image = channel
        .itunes_ext()
        .and_then(|i| i.image())
        .map(str::to_string)
        .or_else(|| channel.image().map(|i| i.url().to_string()))
        .unwrap_or_default();
    let mut episodes = Vec::new();
    for item in channel.items() {
        let Some(enclosure) = item.enclosure() else { continue };
        let url = enclosure.url().trim().to_string();
        // (nur Internet-Adressen: ein fremder Feed darf mpv keine Datei der Box und kein Sonderprotokoll geben)
        if !(url.starts_with("https://") || url.starts_with("http://")) || url.len() > 4000 || url.chars().any(char::is_control) {
            continue;
        }
        let itunes = item.itunes_ext();
        episodes.push(Episode {
            id: item.guid().map(|g| g.value().to_string()).unwrap_or_else(|| url.clone()),
            title: item.title().unwrap_or("Folge").trim().to_string(),
            date: item.pub_date().map(rfc2822_day).unwrap_or_default(),
            published: item.pub_date().and_then(|d| chrono::DateTime::parse_from_rfc2822(d.trim()).ok()).map_or(0, |d| d.timestamp().max(0) as u64),
            duration: itunes.and_then(|i| i.duration()).map(parse_duration).unwrap_or(0),
            image: itunes.and_then(|i| i.image()).map(str::to_string).unwrap_or_else(|| channel_image.clone()),
            url,
            ..Episode::default()
        });
    }
    // Neueste zuerst, wie die MuPiBox – auch wenn der Feed die älteste zuerst liefert. Erst danach kürzen, sonst
    // fehlen bei langen Feeds genau die neuesten. (Hat keine Folge ein Datum, bleibt die Reihenfolge des Feeds.)
    if episodes.iter().any(|e| e.published > 0) {
        episodes.sort_by_key(|e| std::cmp::Reverse(e.published));
    }
    episodes.truncate(MAX_EPISODES);
    Ok(Show { title: channel.title().trim().to_string(), image: channel_image, episodes, gemerkt: false })
}

/// „Tue, 10 Jun 2026 04:00:00 GMT“ → „10.06.2026“
fn rfc2822_day(text: &str) -> String {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let parts: Vec<&str> = text.split(|c: char| c.is_whitespace() || c == ',').filter(|p| !p.is_empty()).collect();
    let start = if parts.first().is_some_and(|p| p.parse::<u32>().is_err()) { 1 } else { 0 };
    let (Some(day), Some(month), Some(year)) = (parts.get(start), parts.get(start + 1), parts.get(start + 2)) else {
        return String::new();
    };
    let month = month.to_ascii_lowercase();
    match (day.parse::<u32>(), MONTHS.iter().position(|m| month.starts_with(m)), year.parse::<u32>()) {
        (Ok(d), Some(m), Ok(y)) => format!("{d:02}.{:02}.{y}", m + 1),
        _ => String::new(),
    }
}

/// „1:02:03“, „62:03“ oder „3723“ → Sekunden
fn parse_duration(text: &str) -> u64 {
    text.trim().split(':').try_fold(0u64, |acc, part| part.trim().parse::<f64>().ok().map(|v| acc * 60 + v as u64)).unwrap_or(0)
}

/// Datum aus der ARD („2026-03-12T05:00:00+01:00“) → „12.03.2026“
fn iso_day(text: &str) -> String {
    let date = text.get(..10).unwrap_or("");
    let mut it = date.split('-');
    match (it.next(), it.next(), it.next()) {
        (Some(y), Some(m), Some(d)) if y.len() == 4 => format!("{d}.{m}.{y}"),
        _ => String::new(),
    }
}

#[derive(Deserialize)]
struct ArdAnswer {
    data: Option<ArdData>,
    #[serde(default)]
    errors: Vec<ArdError>,
}

#[derive(Deserialize)]
struct ArdError {
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArdData {
    program_set: Option<ArdProgramSet>,
}

#[derive(Deserialize)]
struct ArdProgramSet {
    title: Option<String>,
    image: Option<ArdImage>,
    items: Option<ArdNodes>,
}

#[derive(Deserialize)]
struct ArdNodes {
    #[serde(default)]
    nodes: Vec<ArdItem>,
}

#[derive(Deserialize)]
struct ArdImage {
    url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArdItem {
    id: Option<String>,
    title: Option<String>,
    publish_date: Option<String>,
    end_date: Option<String>,
    duration: Option<f64>,
    image: Option<ArdImage>,
    audios: Option<Vec<ArdAudio>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArdAudio {
    url: Option<String>,
    mime_type: Option<String>,
    download_url: Option<String>,
    allow_download: Option<bool>,
}

/// Von hier darf eine Folge auf die Karte: nur mit Freigabe der ARD (am liebsten als MP3), sonst leer
fn ard_download<'a>(audios: &[&'a ArdAudio]) -> &'a str {
    let frei = |a: &&'a ArdAudio| a.allow_download == Some(true) && a.download_url.as_deref().is_some_and(|u| u.starts_with("https://") || u.starts_with("http://"));
    let mp3 = |a: &&'a ArdAudio| a.mime_type.as_deref().is_some_and(|m| m.contains("mp3") || m.contains("mpeg"));
    let list: Vec<&'a ArdAudio> = audios.iter().copied().filter(frei).collect();
    list.iter().copied().find(mp3).or(list.first().copied()).and_then(|a| a.download_url.as_deref()).unwrap_or_default()
}

fn ard_picture(image: &Option<ArdImage>) -> String {
    image.as_ref().and_then(|i| i.url.as_deref()).unwrap_or("").replace("{width}", &ARD_PICTURE_WIDTH.to_string())
}

/// Nur die Ziffern der Sendungsnummer (wie `ardShowId` der MuPiBox)
fn ard_show_id(id: &str) -> Option<&str> {
    let id = id.trim();
    (!id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// Kennung der Form „urn:ard:show:…“ (aus neueren Links von ARD Sounds)
pub fn ard_urn(text: &str) -> bool {
    text.strip_prefix("urn:ard:show:").is_some_and(|h| (8..=32).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
}

/// Die Sendungsnummer hinter einer Kennung „urn:ard:show:…“ (wie `ardShowIdFromUrl` der MuPiBox)
pub async fn ard_id_from_urn(client: &reqwest::Client, urn: &str) -> anyhow::Result<String> {
    anyhow::ensure!(ard_urn(urn), "keine ARD-Kennung");
    let body = serde_json::json!({ "query": "query($core: String!) { programSetByCoreId(coreId: $core) { id } }", "variables": { "core": urn } });
    let v: serde_json::Value = client.post(ARD_ENDPOINT).json(&body).send().await?.json().await?;
    let id = v["data"]["programSetByCoreId"]["id"].as_str().unwrap_or_default();
    ard_show_id(id).map(str::to_string).ok_or_else(|| anyhow::anyhow!("ARD Sounds kennt diese Sendung nicht"))
}

async fn fetch_ard(client: &reqwest::Client, show_id: &str) -> anyhow::Result<Show> {
    let id = ard_show_id(show_id).ok_or_else(|| anyhow::anyhow!("keine ARD-Sendungsnummer: {show_id:?}"))?;
    let query = "query($id: ID!, $first: Int) { programSet(id: $id) { title image { url } \
        items(first: $first, orderBy: PUBLISH_DATE_DESC, filter: { isPublished: { equalTo: true } }) { \
        nodes { id title publishDate endDate duration image { url } audios { url mimeType downloadUrl allowDownload } } } } }";
    let body = serde_json::json!({ "query": query, "variables": { "id": id, "first": MAX_EPISODES } });
    let answer: ArdAnswer = client.post(ARD_ENDPOINT).json(&body).send().await?.json().await?;
    let set = answer.data.and_then(|d| d.program_set).ok_or_else(|| {
        let why = answer.errors.first().map(|e| e.message.clone()).unwrap_or_else(|| "unbekannte Sendung".into());
        anyhow::anyhow!("ARD Sounds: {why}")
    })?;
    let show_image = ard_picture(&set.image);
    let mut episodes = Vec::new();
    for item in set.items.map(|i| i.nodes).unwrap_or_default() {
        let audios: Vec<&ArdAudio> = item
            .audios
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter(|a| a.url.as_deref().is_some_and(|u| u.starts_with("http")))
            .collect();
        // Erst MP3 (spielt jeder Player), sonst was es gibt
        let is_mp3 = |a: &&&ArdAudio| {
            a.mime_type.as_deref().is_some_and(|m| m.contains("mp3") || m.contains("mpeg"))
                || a.url.as_deref().is_some_and(|u| u.contains(".mp3"))
        };
        let Some(audio) = audios.iter().find(is_mp3).or(audios.first()) else { continue };
        let Some(id) = item.id else { continue };
        let image = ard_picture(&item.image);
        episodes.push(Episode {
            id: format!("ard:{id}"),
            title: item.title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Folge".into()),
            date: item.publish_date.as_deref().map(iso_day).unwrap_or_default(),
            published: item.publish_date.as_deref().and_then(|d| chrono::DateTime::parse_from_rfc3339(d).ok()).map_or(0, |d| d.timestamp().max(0) as u64),
            duration: item.duration.unwrap_or(0.0).max(0.0) as u64,
            url: audio.url.clone().unwrap_or_default(),
            image: if image.is_empty() { show_image.clone() } else { image },
            download: ard_download(&audios).to_string(),
            until: item.end_date.as_deref().and_then(|d| chrono::DateTime::parse_from_rfc3339(d).ok()).map_or(0, |d| d.timestamp().max(0) as u64),
        });
    }
    Ok(Show { title: set.title.unwrap_or_default().trim().to_string(), image: show_image, episodes, gemerkt: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_invented_feed() {
        let feed = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/podcast-beispiel.xml")).unwrap();
        let show = parse_rss(&feed).unwrap();
        assert_eq!(show.title, "Beispiel-Podcast");
        assert_eq!(show.episodes.len(), 3);
        assert_eq!(show.episodes[0].date, "05.12.2026");
        assert_eq!(show.episodes[0].duration, 25 * 60 + 30);
        assert!(show.episodes[0].published > 1_796_000_000, "{}", show.episodes[0].published);
        assert_eq!(show.episodes[1].duration, 3723);
    }

    #[test]
    fn feed_cannot_point_at_files_of_the_box() {
        let feed = br#"<?xml version="1.0"?><rss version="2.0"><channel><title>Fremd</title>
          <item><title>Datei</title><enclosure url="file:///var/lib/zepobox/soloist.key" type="audio/mpeg"/></item>
          <item><title>Sonder</title><enclosure url="lavfi://sine" type="audio/mpeg"/></item>
          <item><title>Gut</title><enclosure url="https://example.org/a.mp3" type="audio/mpeg"/></item>
        </channel></rss>"#;
        let show = parse_rss(feed).unwrap();
        assert_eq!(show.episodes.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["Gut"]);
    }

    #[test]
    fn ard_names_what_may_be_kept() {
        let audios: Vec<ArdAudio> = serde_json::from_str(
            r#"[{"url":"https://a.example/1.m3u8","mimeType":"x","downloadUrl":"https://a.example/1.aac","allowDownload":true},
                {"url":"https://a.example/1.mp3","mimeType":"audio/mpeg","downloadUrl":"https://a.example/d.mp3","allowDownload":true},
                {"url":"https://a.example/2.mp3","mimeType":"audio/mpeg","downloadUrl":"https://a.example/zu.mp3","allowDownload":false}]"#,
        )
        .unwrap();
        let all: Vec<&ArdAudio> = audios.iter().collect();
        assert_eq!(ard_download(&all), "https://a.example/d.mp3");
        assert_eq!(ard_download(&all[2..]), "");
    }

    #[test]
    fn dates_and_durations() {
        assert_eq!(rfc2822_day("Tue, 10 Jun 2026 04:00:00 GMT"), "10.06.2026");
        assert_eq!(rfc2822_day("3 Feb 2025 10:00 +0100"), "03.02.2025");
        assert_eq!(rfc2822_day("Unsinn"), "");
        assert_eq!(parse_duration("1:02:03"), 3723);
        assert_eq!(parse_duration("90"), 90);
        assert_eq!(iso_day("2026-03-12T05:00:00+01:00"), "12.03.2026");
        assert_eq!(ard_show_id(" 12345 "), Some("12345"));
        assert_eq!(ard_show_id("urn:x"), None);
    }
}
