//! Spotify durchsuchen (Bibliothek › Hinzufügen › Spotify), wie die MuPiBox.
//!
//! Soloist spielt nur ab, suchen kann es nicht. Dafür braucht es die Web-Schnittstelle von Spotify mit einer
//! eigenen „App“ im Entwickler-Bereich: deren Client ID und Client Secret tragen die Eltern einmal ein. Die Box
//! meldet sich damit ohne Benutzer an („Client Credentials“): Das reicht zum Suchen, eine Weiterleitung über
//! https braucht es dafür nicht.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::search::Hit;
use crate::spotify_api::{self, ApiError};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Keys {
    pub client_id: String,
    pub client_secret: String,
    /// Name der Box in der Rücksprung-Adresse, die beim Einrichten in der Spotify-App eingetragen wurde
    #[serde(default)]
    pub redirect_host: String,
}

/// Kennung oder Geheimnis aus dem Spotify-Bereich: 32 Zeichen aus 0–9 und a–f (Leerzeichen beim Kopieren
/// werden weggenommen). None: sieht nicht so aus
pub fn clean_part(text: &str) -> Option<String> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    ((16..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(text)
}

pub fn load(path: &Path) -> Option<Keys> {
    let keys: Keys = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (!keys.client_id.is_empty() && !keys.client_secret.is_empty()).then_some(keys)
}

/// Zugang, eine Stunde gültig; gemerkt je Client ID
static TOKEN: Mutex<Option<(String, String, Instant)>> = Mutex::new(None);

pub async fn token(http: &reqwest::Client, keys: &Keys) -> Result<String, String> {
    if spotify_api::simulated() {
        return Ok("erfunden".into());
    }
    if let Some((id, token, until)) = TOKEN.lock().expect("token").as_ref()
        && *id == keys.client_id
        && Instant::now() < *until
    {
        return Ok(token.clone());
    }
    let res = http
        .post("https://accounts.spotify.com/api/token")
        .basic_auth(&keys.client_id, Some(&keys.client_secret))
        .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body("grant_type=client_credentials")
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|_| "Spotify ist nicht erreichbar. Ist die Box mit dem Internet verbunden?".to_string())?;
    let status = res.status();
    if !status.is_success() {
        crate::diagnose::dienst_fehler(crate::diagnose::ereignis::Dienst::SpotifyAnmeldung, crate::diagnose::ereignis::DienstFehlerArt::Status, Some(status.as_u16()));
    }
    if status.as_u16() == 400 || status.as_u16() == 401 {
        return Err("Client ID oder Client Secret stimmt nicht. Bitte beide noch einmal kopieren.".into());
    }
    if !status.is_success() {
        log::warn!("Spotify-Anmeldung: {status}");
        return Err("Spotify lässt die Anmeldung gerade nicht zu. Bitte später noch einmal versuchen.".into());
    }
    let answer: Value = res.json().await.map_err(|_| "Spotify hat unverständlich geantwortet.".to_string())?;
    let token = answer["access_token"].as_str().filter(|t| !t.is_empty()).ok_or("Spotify hat keinen Zugang geschickt.")?.to_string();
    let secs = answer["expires_in"].as_u64().unwrap_or(3600).clamp(120, 3600);
    *TOKEN.lock().expect("token") = Some((keys.client_id.clone(), token.clone(), Instant::now() + Duration::from_secs(secs - 60)));
    Ok(token)
}

/// Eine Anfrage an den Katalog (Suche, Alben, Songs) mit den Zugangsdaten der Eltern
pub async fn catalog(http: &reqwest::Client, keys: &Keys, path: &str) -> Result<Value, ApiError> {
    let first = token(http, keys).await.map_err(ApiError::Other)?;
    match spotify_api::get(http, &first, path).await {
        // Zugang abgelaufen: einmal neu anmelden
        Err(ApiError::Unauthorized) => {
            forget_token();
            let again = token(http, keys).await.map_err(ApiError::Other)?;
            spotify_api::get(http, &again, path).await
        }
        r => r,
    }
}

/// Suchen: Künstler, Alben (Hörspiele), Playlists und Podcasts. Spotify gibt je Art höchstens 10 heraus.
pub async fn search(http: &reqwest::Client, keys: &Keys, term: &str, only: &str) -> Result<Vec<Hit>, String> {
    // (nur eine Art: mehr Treffer davon, wie „Suchen in“ im Fork)
    let (kinds, wide) = match only {
        "artist" | "album" | "playlist" | "show" | "track" => (only, true),
        _ => ("artist,album,playlist,show", false),
    };
    let query = spotify_api::query(&[("q", term), ("type", kinds), ("market", "DE"), ("limit", "10")]);
    match catalog(http, keys, &format!("/search?{query}")).await {
        Ok(v) => Ok(hits(&v, wide)),
        Err(ApiError::Forbidden) => Err("Spotify lässt die Suche mit diesem Konto nicht zu. Hat das Konto Spotify Premium?".into()),
        Err(e @ (ApiError::Blocked(_) | ApiError::Offline)) => Err(e.text()),
        Err(e) => {
            log::warn!("Spotify-Suche: {}", e.text());
            Err("Die Spotify-Suche hat nicht geklappt. Bitte später noch einmal versuchen.".into())
        }
    }
}

pub fn forget_token() {
    *TOKEN.lock().expect("token") = None;
}

/// Prüfen, ob Client ID und Secret gehen (einmal anmelden und kurz suchen)
pub async fn check(http: &reqwest::Client, keys: &Keys) -> Result<(), String> {
    *TOKEN.lock().expect("token") = None;
    search(http, keys, "Hörspiel", "").await.map(|_| ())
}

/// Ein mittelgroßes Bild (Spotify schickt 640, 300 und 64 Pixel, das größte zuerst)
pub fn cover(images: &Value) -> String {
    let list = images.as_array().cloned().unwrap_or_default();
    let fitting = list.iter().rfind(|i| i["width"].as_u64().is_none_or(|w| w >= 200)).or(list.first());
    fitting.and_then(|i| i["url"].as_str()).filter(|u| u.starts_with("https://")).unwrap_or_default().to_string()
}

fn names(list: &Value) -> String {
    list.as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

fn hit(item: &Value, sub: String, category: &str) -> Option<Hit> {
    let uri = item["uri"].as_str()?;
    if !crate::web::valid_spotify_uri(uri) {
        return None;
    }
    let title: String = item["name"].as_str()?.trim().chars().filter(|c| !c.is_control()).take(200).collect();
    if title.is_empty() {
        return None;
    }
    Some(Hit { title, sub, cover: cover(&item["images"]), category: category.into(), source: json!({ "kind": "spotify", "uri": uri }) })
}

/// Antwort von `/v1/search` → Treffer: erst die drei passendsten Künstler, dann Alben, Playlists, Podcasts
pub fn hits(v: &Value, wide: bool) -> Vec<Hit> {
    let items = |kind: &str| v[kind]["items"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for a in items("artists").iter().take(if wide { 10 } else { 3 }) {
        out.extend(hit(a, "Künstler – alle Alben".into(), "audiobook"));
    }
    for a in items("albums") {
        let year = a["release_date"].as_str().unwrap_or_default().get(..4).unwrap_or_default().to_string();
        let mut sub = names(&a["artists"]);
        if !year.is_empty() {
            sub = if sub.is_empty() { year } else { format!("{sub} · {year}") };
        }
        out.extend(hit(&a, sub, "audiobook"));
    }
    for t in items("tracks").iter().filter(|t| t.is_object()) {
        let mut h = hit(t, names(&t["artists"]), "music");
        if let Some(h) = &mut h {
            h.cover = cover(&t["album"]["images"]);
        }
        out.extend(h);
    }
    // (Playlists kommen manchmal als null)
    for p in items("playlists").iter().filter(|p| p.is_object()) {
        let owner = p["owner"]["display_name"].as_str().unwrap_or_default();
        out.extend(hit(p, if owner.is_empty() { "Playlist".into() } else { format!("Playlist von {owner}") }, "music"));
    }
    for s in items("shows").iter().filter(|s| s.is_object()) {
        out.extend(hit(s, "Podcast bei Spotify".into(), "audiobook"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_look_right() {
        assert_eq!(clean_part(" 0123456789ABCDEF 0123456789abcdef\n").as_deref(), Some("0123456789abcdef0123456789abcdef"));
        assert_eq!(clean_part("zu-kurz"), None);
        assert_eq!(clean_part("0123456789abcdef0123456789abcde;"), None);
    }

    #[test]
    fn hits_from_search() {
        // erfundene Antwort im Aufbau von /v1/search
        let body = br#"{
          "artists":{"items":[{"name":"Erfundene Bande","uri":"spotify:artist:a1","images":[{"url":"https://i.example/640","width":640},{"url":"https://i.example/300","width":300},{"url":"https://i.example/64","width":64}]}]},
          "albums":{"items":[{"name":"Folge 1: Der Test","uri":"spotify:album:b2","release_date":"2019-05-01","artists":[{"name":"Erfundene Bande"}],"images":[]},
                             {"name":"Kaputt","uri":"spotify:album:x;y","images":[]}]},
          "playlists":{"items":[null,{"name":"Gute Nacht","uri":"spotify:playlist:c3","owner":{"display_name":"Jemand"},"images":[{"url":"http://unsicher.example/x"}]}]},
          "shows":{"items":[{"name":"Wissen fuer Kinder","uri":"spotify:show:d4","images":[{"url":"https://i.example/s"}]}]}
        }"#;
        let hits = hits(&serde_json::from_slice(body).unwrap(), false);
        let titles: Vec<&str> = hits.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(titles, ["Erfundene Bande", "Folge 1: Der Test", "Gute Nacht", "Wissen fuer Kinder"]);
        assert_eq!(hits[0].cover, "https://i.example/300");
        assert_eq!(hits[1].sub, "Erfundene Bande · 2019");
        assert_eq!(hits[1].source["uri"], "spotify:album:b2");
        assert_eq!(hits[2].cover, "", "nur https");
        assert_eq!(hits[2].category, "music");
        assert_eq!(hits[3].cover, "https://i.example/s");
    }
}
