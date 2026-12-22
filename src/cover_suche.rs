//! Cover im Internet suchen (Eltern-Seite, „Cover“ eines Eintrags): Alben bei iTunes, Deezer und – wenn die
//! Spotify-Suche eingerichtet ist – bei Spotify, wie im Fork. Das gewählte Bild holt die Box selbst und legt es zu
//! den eigenen Bildern; danach braucht sie die Dienste dafür nicht mehr.

use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::episodes::read_limited;
use crate::spotify_search::{self, Keys};

const PER_SERVICE: usize = 10;
const MAX_ANSWER: usize = 4 * 1024 * 1024;
const MAX_IMAGE: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Found {
    /// "iTunes", "Deezer", "Spotify"
    pub source: &'static str,
    pub title: String,
    pub artist: String,
    /// klein, für die Auswahl
    pub thumb: String,
    /// groß, zum Übernehmen
    pub image: String,
}

fn found(source: &'static str, title: &Value, artist: &Value, thumb: &str, image: &str) -> Option<Found> {
    let text = |v: &Value| crate::search::clean(v.as_str().unwrap_or_default(), 200);
    let title = text(title);
    (!title.is_empty() && allowed(thumb) && allowed(image)).then(|| Found { source, title, artist: text(artist), thumb: thumb.into(), image: image.into() })
}

/// Nur die Bild-Server der drei Dienste (die Adresse kommt vom Handy): sonst könnte die Box beliebige Adressen
/// abrufen, auch im Heimnetz
pub fn allowed(address: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(address) else { return false };
    let host = url.host_str().unwrap_or_default();
    let apple = host.strip_prefix("is").and_then(|h| h.strip_suffix("-ssl.mzstatic.com")).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let deezer = matches!(host, "cdn-images.dzcdn.net" | "cdns-images.dzcdn.net" | "e-cdn-images.dzcdn.net" | "e-cdns-images.dzcdn.net");
    url.scheme() == "https" && (apple || deezer || host == "i.scdn.co") && url.port().is_none() && url.username().is_empty() && url.password().is_none()
}

pub fn from_itunes(v: &Value) -> Vec<Found> {
    let sized = |url: &str, size: u32| match url.rsplit_once('/') {
        Some((base, _)) => format!("{base}/{size}x{size}bb.jpg"),
        None => String::new(),
    };
    let list = v["results"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter_map(|x| {
            let art = x["artworkUrl100"].as_str()?;
            found("iTunes", &x["collectionName"], &x["artistName"], &sized(art, 300), &sized(art, 600))
        })
        .collect()
}

pub fn from_deezer(v: &Value) -> Vec<Found> {
    let list = v["data"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter_map(|x| found("Deezer", &x["title"], &x["artist"]["name"], x["cover_medium"].as_str()?, x["cover_xl"].as_str().or(x["cover_big"].as_str())?))
        .collect()
}

pub fn from_spotify(v: &Value) -> Vec<Found> {
    let list = v["albums"]["items"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter_map(|x| {
            // (das größte Bild kommt zuerst)
            let image = x["images"][0]["url"].as_str()?;
            found("Spotify", &x["name"], &x["artists"][0]["name"], &spotify_search::cover(&x["images"]), image)
        })
        .collect()
}

async fn ask(http: &reqwest::Client, url: &str, query: &[(&str, &str)]) -> anyhow::Result<Value> {
    let answer = async {
        let res = http.get(url).query(query).timeout(Duration::from_secs(8)).send().await?.error_for_status()?;
        anyhow::Ok(serde_json::from_slice(&read_limited(res, MAX_ANSWER).await?)?)
    };
    crate::diagnose::dienst(crate::diagnose::ereignis::Dienst::CoverSuche, answer.await)
}

/// Alle Dienste zugleich; einer, der nicht antwortet, fehlt einfach. Fehler nur, wenn keiner geht
pub async fn search(http: &reqwest::Client, keys: Option<Keys>, term: &str) -> Result<Vec<Found>, String> {
    let term = crate::search::clean(term, 100);
    if term.chars().count() < 2 {
        return Err("Bitte mindestens zwei Buchstaben eingeben.".into());
    }
    if crate::spotify_api::simulated() {
        // (erfunden, mit einem Bild aus einem Pixel: der Browser-Test lädt nichts aus dem Internet)
        let thumb = "data:image/gif;base64,R0lGODlhAQABAIAAAHeUqAAAACwAAAAAAQABAAACAkQBADs=";
        let hit = |n: u32, source| Found { source, title: format!("{term} {n}"), artist: "Erfundener Verlag".into(), thumb: thumb.into(), image: format!("https://i.scdn.co/image/erfunden{n}") };
        return Ok(vec![hit(1, "iTunes"), hit(2, "Deezer"), hit(3, "Spotify")]);
    }
    let limit = PER_SERVICE.to_string();
    let itunes = [("term", term.as_str()), ("media", "music"), ("entity", "album"), ("country", "DE"), ("limit", limit.as_str())];
    let itunes = ask(http, "https://itunes.apple.com/search", &itunes);
    let deezer = [("q", term.as_str()), ("limit", limit.as_str())];
    let deezer = ask(http, "https://api.deezer.com/search/album", &deezer);
    let spotify = async {
        let keys = keys.as_ref()?;
        let query = crate::spotify_api::query(&[("q", &term), ("type", "album"), ("market", "DE"), ("limit", &limit)]);
        spotify_search::catalog(http, keys, &format!("/search?{query}")).await.ok()
    };
    let (itunes, deezer, spotify) = tokio::join!(itunes, deezer, spotify);
    for (name, answer) in [("iTunes", &itunes), ("Deezer", &deezer)] {
        if let Err(e) = answer {
            log::info!("Cover-Suche bei {name}: {e:#}");
        }
    }
    if itunes.is_err() && deezer.is_err() && spotify.is_none() {
        return Err("Die Cover-Suche geht gerade nicht. Ist die Box mit dem Internet verbunden?".into());
    }
    Ok(mix([
        itunes.map(|v| from_itunes(&v)).unwrap_or_default(),
        deezer.map(|v| from_deezer(&v)).unwrap_or_default(),
        spotify.map(|v| from_spotify(&v)).unwrap_or_default(),
    ]))
}

/// Abwechselnd aus jedem Dienst: die besten Treffer aller drei stehen oben
fn mix(lists: [Vec<Found>; 3]) -> Vec<Found> {
    let most = lists.iter().map(Vec::len).max().unwrap_or(0);
    (0..most).flat_map(|i| lists.iter().filter_map(move |l| l.get(i).cloned())).collect()
}

/// Das gewählte Bild holen (nur von den Bild-Servern der Dienste, ohne Weiterleitung)
pub async fn fetch(address: &str) -> Result<Vec<u8>, String> {
    if !allowed(address) {
        return Err("Diese Bild-Adresse geht nicht.".into());
    }
    if crate::spotify_api::simulated() {
        let mut png = std::io::Cursor::new(Vec::new());
        let picture = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(300, 300, image::Rgb([120, 150, 170])));
        return picture.write_to(&mut png, image::ImageFormat::Png).map(|()| png.into_inner()).map_err(|e| e.to_string());
    }
    let answer = async {
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(15)).build()?;
        let res = http.get(address).send().await?.error_for_status()?;
        read_limited(res, MAX_IMAGE).await
    };
    answer.await.map_err(|e: anyhow::Error| {
        log::info!("Cover nicht geladen: {e:#}");
        "Das Bild ließ sich nicht laden – bitte ein anderes nehmen.".to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_picture_servers() {
        for good in ["https://is1-ssl.mzstatic.com/a/600x600bb.jpg", "https://cdn-images.dzcdn.net/images/x.jpg", "https://i.scdn.co/image/ab"] {
            assert!(allowed(good), "{good}");
        }
        for bad in [
            "http://i.scdn.co/image/ab",
            "https://i.scdn.co:8443/x",
            "https://i.scdn.co.example.com/x",
            "https://i.scdn.co@192.168.1.1/x",
            "https://user@i.scdn.co/x",
            "https://192.168.1.1/x",
            "https://isx-ssl.mzstatic.com/x",
            "https://is-ssl.mzstatic.com/x",
            "file:///etc/passwd",
            "",
        ] {
            assert!(!allowed(bad), "{bad}");
        }
    }

    #[test]
    fn answers_of_the_services() {
        let itunes = from_itunes(&json!({ "results": [
            { "collectionName": "Lumi 1", "artistName": "Verlag", "artworkUrl100": "https://is4-ssl.mzstatic.com/image/a/b.jpg/100x100bb.jpg" },
            { "collectionName": "Ohne Bild" },
            { "collectionName": "Fremd", "artworkUrl100": "https://example.org/100x100bb.jpg" }] }));
        assert_eq!(itunes.len(), 1);
        assert_eq!(itunes[0].image, "https://is4-ssl.mzstatic.com/image/a/b.jpg/600x600bb.jpg");
        assert_eq!(itunes[0].thumb, "https://is4-ssl.mzstatic.com/image/a/b.jpg/300x300bb.jpg");
        let deezer = from_deezer(&json!({ "data": [{ "title": "Lumi 2", "artist": { "name": "Verlag" }, "cover_medium": "https://cdn-images.dzcdn.net/m.jpg", "cover_big": "https://cdn-images.dzcdn.net/b.jpg" }] }));
        assert_eq!(deezer[0].image, "https://cdn-images.dzcdn.net/b.jpg");
        let spotify = from_spotify(&json!({ "albums": { "items": [{ "name": "Lumi 3", "artists": [{ "name": "Verlag" }], "images": [{ "url": "https://i.scdn.co/image/g", "width": 640 }, { "url": "https://i.scdn.co/image/m", "width": 300 }, { "url": "https://i.scdn.co/image/k", "width": 64 }] }, null] } }));
        assert_eq!((spotify[0].thumb.as_str(), spotify[0].image.as_str()), ("https://i.scdn.co/image/m", "https://i.scdn.co/image/g"));
        assert!(from_itunes(&json!("kaputt")).is_empty() && from_deezer(&json!({})).is_empty() && from_spotify(&Value::Null).is_empty());
        let titles: Vec<String> = mix([itunes, deezer.clone(), [deezer, spotify].concat()]).into_iter().map(|f| f.title).collect();
        assert_eq!(titles, ["Lumi 1", "Lumi 2", "Lumi 2", "Lumi 3"]);
    }
}
