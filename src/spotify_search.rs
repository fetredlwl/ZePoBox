//! Spotify durchsuchen (Bibliothek › Hinzufügen › Auf Spotify suchen), wie die MuPiBox.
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

/// Suchen wie „Auf Spotify suchen“ im Fork: Künstler, Alben (Hörspiele), Titel und Playlists, je Art eine Liste.
/// `only`: nur diese Art. Spotify gibt je Art höchstens 10 heraus.
pub async fn search(http: &reqwest::Client, keys: &Keys, term: &str, only: &str) -> Result<Value, String> {
    let kinds = match only {
        "artist" | "album" | "track" | "playlist" => only,
        _ => "artist,album,track,playlist",
    };
    let limit = if kinds == only { "10" } else { "8" };
    let query = spotify_api::query(&[("q", term), ("type", kinds), ("market", "DE"), ("limit", limit)]);
    match catalog(http, keys, &format!("/search?{query}")).await {
        Ok(v) => Ok(found(&v)),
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

/// Nummer und Name eines Eintrags (None: unbrauchbar; Playlists kommen manchmal als null)
fn id_name(v: &Value) -> Option<(&str, String)> {
    let id = v["id"].as_str().filter(|i| crate::spotify_sync::valid_spotify_id(i))?;
    let name = crate::search::clean(v["name"].as_str()?, 200);
    (!name.is_empty()).then_some((id, name))
}

/// Album für die Eltern-Seite. `artist`: der erste Künstler, unter ihm liegt es am Display (wie beim Künstler-Abo)
fn album(v: &Value) -> Option<Value> {
    let (id, name) = id_name(v)?;
    let ids: Vec<&str> = v["artists"].as_array().into_iter().flatten().filter_map(|a| a["id"].as_str()).collect();
    Some(json!({
        "id": id, "name": name, "cover": cover(&v["images"]),
        "artist": crate::search::clean(v["artists"][0]["name"].as_str().unwrap_or_default(), 200), "artists": names(&v["artists"]), "artistIds": ids,
        "release": v["release_date"].as_str().unwrap_or_default(), "tracks": v["total_tracks"].as_u64().unwrap_or(0),
    }))
}

/// Antwort von `/v1/search` → je Art eine Liste
pub fn found(v: &Value) -> Value {
    let list = |kind: &str, row: &dyn Fn(&Value) -> Option<Value>| v[kind]["items"].as_array().into_iter().flatten().filter_map(row).collect::<Vec<Value>>();
    json!({
        "artists": list("artists", &|a| id_name(a).map(|(id, name)| json!({ "id": id, "name": name, "cover": cover(&a["images"]) }))),
        "albums": list("albums", &album),
        // (ein Titel kommt mit seinem ganzen Album auf die Box)
        "tracks": list("tracks", &|t| Some(json!({ "name": id_name(t)?.1, "artists": names(&t["artists"]), "album": album(&t["album"])? }))),
        "playlists": list("playlists", &|p| id_name(p).map(|(id, name)| json!({
            "id": id, "name": name, "cover": cover(&p["images"]), "owner": p["owner"]["display_name"].as_str().unwrap_or_default(), "tracks": playlist_len(p),
        }))),
    })
}

/// Anzahl der Titel einer Playlist (seit 2026 heißt das Feld „items“, vorher „tracks“)
pub fn playlist_len(p: &Value) -> u64 {
    p["items"]["total"].as_u64().or(p["tracks"]["total"].as_u64()).unwrap_or(0)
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
    fn lists_from_search() {
        // erfundene Antwort im Aufbau von /v1/search
        let body = br#"{
          "artists":{"items":[{"id":"a1","name":"Erfundene Bande","images":[{"url":"https://i.example/640","width":640},{"url":"https://i.example/300","width":300},{"url":"https://i.example/64","width":64}]}]},
          "albums":{"items":[{"id":"b2","name":"Folge 1: Der Test","release_date":"2019-05-01","total_tracks":7,"artists":[{"id":"a1","name":"Erfundene Bande"},{"id":"a2","name":"Gast"}],"images":[]},
                             {"id":"x;y","name":"Kaputt","images":[]}]},
          "tracks":{"items":[{"id":"t1","name":"Lied","artists":[{"id":"a1","name":"Erfundene Bande"}],"album":{"id":"b2","name":"Folge 1: Der Test","artists":[{"id":"a1","name":"Erfundene Bande"}]}}]},
          "playlists":{"items":[null,{"id":"c3","name":"Gute Nacht","owner":{"display_name":"Jemand"},"tracks":{"total":12},"images":[{"url":"http://unsicher.example/x"}]}]}
        }"#;
        let v = found(&serde_json::from_slice(body).unwrap());
        assert_eq!(v["artists"], json!([{ "id": "a1", "name": "Erfundene Bande", "cover": "https://i.example/300" }]));
        assert_eq!(v["albums"].as_array().unwrap().len(), 1, "ohne das kaputte");
        assert_eq!((v["albums"][0]["artist"].as_str(), v["albums"][0]["artists"].as_str(), v["albums"][0]["tracks"].as_u64()), (Some("Erfundene Bande"), Some("Erfundene Bande, Gast"), Some(7)));
        assert_eq!((v["tracks"][0]["name"].as_str(), v["tracks"][0]["album"]["id"].as_str()), (Some("Lied"), Some("b2")));
        assert_eq!(v["playlists"], json!([{ "id": "c3", "name": "Gute Nacht", "cover": "", "owner": "Jemand", "tracks": 12 }]), "Bilder nur über https");
    }
}
