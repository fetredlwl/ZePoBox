//! Spotify-Konto der Box verbinden (wie „Zugang“ im MuPiBox-Fork): Damit darf die Box die Playlists des Kontos
//! lesen (Smart-Sync, spotify_sync.rs). Abspielen bleibt bei Soloist.
//!
//! Spotify schickt nach dem „Zustimmen“ nur an https-Adressen zurück. Darum geht der Rückweg wie im Fork über die
//! verschlüsselte Eltern-App der Box selbst: `https://<Box>/spotify-callback` (https.rs). Diese Adresse steht in der
//! Spotify-App der Eltern. Kommt der Browser nicht von selbst zurück, lässt sich die Adresse auch einfügen.
//!
//! Der Code allein nützt niemandem: Einlösen kann ihn nur, wer das Client Secret kennt (nur die Box).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::spotify_search::Keys;

/// Nur lesen: eigene und gemeinsame Playlists, dazu der Name des Kontos (ob es Premium hat, verrät Spotify seit
/// Februar 2026 nicht mehr)
pub const SCOPES: &str = "playlist-read-private playlist-read-collaborative user-read-private";
/// Playlists anlegen und Songs hineintun (nur mit „Kind darf Playlists anlegen“ bzw. „Einzelne Songs“)
pub const SCOPE_WRITE: &str = "playlist-modify-private";
/// … auch in öffentlichen (in der Spotify-App angelegte sind das meist): Umsortieren der eigenen Playlists
pub const SCOPE_WRITE_PUBLIC: &str = "playlist-modify-public";
/// Eigene Playlists wieder löschen (nur mit „Kind darf eigene Playlists löschen“)
pub const SCOPE_LIBRARY: &str = "user-library-modify";

/// Rechte, die die Box mit diesen Schaltern der Suche braucht
pub fn scopes_for(s: &crate::config::SearchConfig) -> String {
    let mut out = SCOPES.to_string();
    if s.playlist_create || s.tracks || s.playlist_sort {
        out.push_str(&format!(" {SCOPE_WRITE}"));
    }
    if s.playlist_sort {
        out.push_str(&format!(" {SCOPE_WRITE_PUBLIC}"));
    }
    if s.playlist_delete {
        out.push_str(&format!(" {SCOPE_LIBRARY}"));
    }
    out
}

/// Fehlt dem verbundenen Konto ein Recht, das die Schalter brauchen?
pub fn missing(konto: &Konto, s: &crate::config::SearchConfig) -> bool {
    scopes_for(s).split(' ').any(|need| !konto.scopes.split(' ').any(|has| has == need))
}

/// So lange gilt ein angefangenes Verbinden
const STATE_TTL: Duration = Duration::from_secs(15 * 60);

/// Gespeichert in `spotify-konto.json` (nur für die Box lesbar)
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Konto {
    pub refresh_token: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub scopes: String,
    /// Sekunden seit 1970
    #[serde(default)]
    pub verbunden: u64,
    /// Spotify hat den Zugang abgelehnt (nach 180 Tagen oder zurückgezogen): Die Eltern müssen sich neu anmelden
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub abgelehnt: bool,
}

/// So lange gilt eine Anmeldung bei Spotify. Verlängern kann sie nur ein Mensch: Auch wenn die Box den Zugang jeden Tag
/// erneuert, zählt Spotify ab dem „Zustimmen“ (seit dem 20.07.2026)
const TAGE: u64 = 180;
/// So viele Tage vorher erinnert die Eltern-App (wie der Fork: 14 Tage, und noch einmal dringender 3 Tage vorher)
const ERINNERN: u64 = 14;
const DRINGEND: u64 = 3;

/// Stand der Anmeldung für die Eltern-App
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Anmeldung {
    /// "ok", "soon" (läuft in 14 Tagen ab), "urgent" (in 3 Tagen), "refused" (abgelaufen)
    pub state: &'static str,
    /// Gilt bis (Sekunden seit 1970, 0: unbekannt)
    pub until: u64,
}

pub fn anmeldung(konto: &Konto, jetzt: u64) -> Anmeldung {
    let until = if konto.verbunden == 0 { 0 } else { konto.verbunden + TAGE * 86_400 };
    let state = match until {
        _ if konto.abgelehnt => "refused",
        0 => "ok",
        u if jetzt >= u => "refused",
        u if jetzt + DRINGEND * 86_400 >= u => "urgent",
        u if jetzt + ERINNERN * 86_400 >= u => "soon",
        _ => "ok",
    };
    Anmeldung { state, until }
}

pub fn jetzt() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default()
}

const ABGELEHNT: &str = "Spotify hat die Anmeldung abgelehnt (abgelaufen oder schon benutzt). Bitte noch einmal „Mit Spotify verbinden“.";

pub fn load(path: &Path) -> Option<Konto> {
    let k: Konto = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (!k.refresh_token.is_empty()).then_some(k)
}

/// Offene Anmeldungen: state → angelegt, Rücksprung-Adresse
static STATES: Mutex<Option<HashMap<String, (Instant, String)>>> = Mutex::new(None);
/// Zugang des Kontos (eine Stunde gültig)
static TOKEN: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// Anmelden beginnen: Adresse der Spotify-Seite „Zustimmen“. `from`: Seite der Eltern-App, auf der es danach
/// weitergeht (steht am Ende des `state`: http und https teilen sich keinen Speicher im Browser)
pub fn start(keys: &Keys, redirect: &str, scopes: &str, from: &str) -> Result<String, String> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| "Zufall nicht verfügbar".to_string())?;
    let state = format!("zb-{}~{from}", hex(&random));
    {
        let mut states = STATES.lock().expect("states");
        let map = states.get_or_insert_with(HashMap::new);
        map.retain(|_, (at, _)| at.elapsed() < STATE_TTL);
        if map.len() > 20 {
            map.clear();
        }
        map.insert(state.clone(), (Instant::now(), redirect.to_string()));
    }
    let mut url = reqwest::Url::parse("https://accounts.spotify.com/authorize").expect("url");
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &keys.client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("scope", scopes)
        .append_pair("state", &state)
        .append_pair("show_dialog", "true");
    Ok(url.into())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Was die Eltern zurückbringen: entweder code und state einzeln oder die ganze Adresse aus der Adresszeile
pub fn parse_return(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    let query = text.split_once('?').map_or(text, |(_, q)| q);
    let query = query.split('#').next().unwrap_or_default();
    let mut code = None;
    let mut state = None;
    for (k, v) in reqwest::Url::parse(&format!("http://x/?{query}")).ok()?.query_pairs() {
        match k.as_ref() {
            "code" => code = Some(v.to_string()),
            "state" => state = Some(v.to_string()),
            _ => {}
        }
    }
    let (code, state) = (code?, state?);
    (!code.is_empty() && code.len() <= 2048 && code.bytes().all(|b| b.is_ascii_graphic())).then_some((code, state))
}

/// Gilt einmal: die Rücksprung-Adresse zu dieser Anmeldung
fn use_state(state: &str) -> Option<String> {
    let mut states = STATES.lock().expect("states");
    states.as_mut().and_then(|m| m.remove(state)).filter(|(at, _)| at.elapsed() < STATE_TTL).map(|(_, redirect)| redirect)
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    scope: Option<String>,
}

async fn token_request(http: &reqwest::Client, keys: &Keys, body: String) -> Result<TokenAnswer, String> {
    if crate::spotify_api::simulated() {
        let all = format!("{SCOPES} {SCOPE_WRITE} {SCOPE_WRITE_PUBLIC} {SCOPE_LIBRARY}");
        return Ok(TokenAnswer { access_token: "erfunden".into(), refresh_token: Some("erfunden".into()), expires_in: None, scope: Some(all) });
    }
    let res = http
        .post("https://accounts.spotify.com/api/token")
        .basic_auth(&keys.client_id, Some(&keys.client_secret))
        .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|_| "Spotify ist nicht erreichbar. Ist die Box mit dem Internet verbunden?".to_string())?;
    let status = res.status();
    if !status.is_success() {
        crate::diagnose::dienst_fehler(crate::diagnose::ereignis::Dienst::SpotifyAnmeldung, crate::diagnose::ereignis::DienstFehlerArt::Status, Some(status.as_u16()));
        let text = res.text().await.unwrap_or_default();
        log::warn!("Spotify-Konto: {status} {}", text.chars().filter(|c| !c.is_control()).take(120).collect::<String>());
        return Err(if text.contains("invalid_grant") {
            ABGELEHNT.into()
        } else if text.contains("invalid_client") {
            "Client ID oder Client Secret stimmt nicht.".into()
        } else if text.contains("redirect_uri") {
            "In der Spotify-App fehlt die Adresse der Box unter „Redirect URIs“.".into()
        } else {
            "Spotify hat die Anmeldung nicht angenommen.".into()
        });
    }
    res.json().await.map_err(|_| "Spotify hat unverständlich geantwortet.".to_string())
}

fn form(pairs: &[(&str, &str)]) -> String {
    let mut s = reqwest::Url::parse("http://x/").expect("url");
    s.query_pairs_mut().extend_pairs(pairs);
    s.query().unwrap_or_default().to_string()
}

/// Anmeldung abschließen: Code gegen den dauerhaften Zugang tauschen, Konto lesen
pub async fn finish(http: &reqwest::Client, keys: &Keys, code: &str, state: &str) -> Result<Konto, String> {
    let Some(redirect) = use_state(state) else {
        return Err("Diese Anmeldung ist abgelaufen oder schon benutzt. Bitte noch einmal „Mit Spotify verbinden“.".into());
    };
    let answer = token_request(http, keys, form(&[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", &redirect)])).await?;
    let refresh = answer.refresh_token.filter(|t| !t.is_empty()).ok_or("Spotify hat keinen dauerhaften Zugang geschickt.")?;
    remember(&answer.access_token, answer.expires_in);
    let me = me(http, &answer.access_token).await.unwrap_or(Value::Null);
    Ok(Konto {
        refresh_token: refresh,
        name: me["display_name"].as_str().or(me["id"].as_str()).unwrap_or_default().chars().filter(|c| !c.is_control()).take(80).collect(),
        scopes: answer.scope.unwrap_or_default(),
        verbunden: jetzt(),
        abgelehnt: false,
    })
}

fn remember(token: &str, expires_in: Option<u64>) {
    let secs = expires_in.unwrap_or(3600).clamp(120, 3600);
    *TOKEN.lock().expect("token") = Some((token.to_string(), Instant::now() + Duration::from_secs(secs - 60)));
}

pub fn forget_token() {
    *TOKEN.lock().expect("token") = None;
}

async fn me(http: &reqwest::Client, token: &str) -> Result<Value, crate::spotify_api::ApiError> {
    crate::spotify_api::get(http, token, "/me").await
}

/// Zugang des Kontos (erneuert ihn bei Bedarf). Gibt Spotify einen neuen dauerhaften Zugang heraus, wird er
/// gespeichert. Err: Text für die Eltern
pub async fn access(http: &reqwest::Client, keys: &Keys, konto_file: &Path) -> Result<String, String> {
    if let Some((token, until)) = TOKEN.lock().expect("token").as_ref()
        && Instant::now() < *until
    {
        return Ok(token.clone());
    }
    let Some(mut konto) = load(konto_file) else {
        return Err("Das Spotify-Konto ist nicht verbunden.".into());
    };
    // (einmal abgelehnt bleibt abgelehnt: nicht weiter anfragen)
    if konto.abgelehnt {
        return Err(ABGELEHNT.into());
    }
    let answer = match token_request(http, keys, form(&[("grant_type", "refresh_token"), ("refresh_token", &konto.refresh_token)])).await {
        Ok(a) => a,
        Err(e) => {
            // (nur merken, wenn inzwischen niemand neu verbunden hat)
            if e == ABGELEHNT && load(konto_file).is_some_and(|k| k.refresh_token == konto.refresh_token) {
                log::warn!("Spotify-Konto: Die Anmeldung gilt nicht mehr, die Eltern müssen sich neu anmelden");
                konto.abgelehnt = true;
                if let Ok(data) = serde_json::to_vec_pretty(&konto) {
                    let _ = crate::state::write_private(konto_file, &data);
                }
            }
            return Err(e);
        }
    };
    remember(&answer.access_token, answer.expires_in);
    if let Some(newer) = answer.refresh_token.filter(|t| !t.is_empty() && *t != konto.refresh_token) {
        konto.refresh_token = newer;
        if let Ok(data) = serde_json::to_vec_pretty(&konto) {
            let _ = crate::state::write_private(konto_file, &data);
        }
    }
    Ok(answer.access_token)
}

/// Läuft die ganze Zeit: erneuert den Zugang einmal am Tag, auch wenn ihn gerade nichts braucht. So hat die Box immer
/// den neuesten Schlüssel, und die Eltern erfahren es gleich, wenn Spotify die Anmeldung nicht mehr annimmt.
pub async fn auffrischen(http: reqwest::Client, keys_file: std::path::PathBuf, konto_file: std::path::PathBuf) {
    tokio::time::sleep(Duration::from_secs(5 * 60)).await;
    loop {
        if let (Some(keys), Some(_)) = (crate::spotify_search::load(&keys_file), load(&konto_file))
            && let Err(e) = access(&http, &keys, &konto_file).await
        {
            log::info!("Spotify-Konto auffrischen: {e}");
        }
        tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminds_before_the_login_ends() {
        const TAG: u64 = 86_400;
        let k = Konto { refresh_token: "x".into(), verbunden: 1_000 * TAG, ..Konto::default() };
        let state = |tag: u64| anmeldung(&k, tag * TAG).state;
        assert_eq!((state(1_000), state(1_165), state(1_166), state(1_177), state(1_180)), ("ok", "ok", "soon", "urgent", "refused"));
        assert_eq!(anmeldung(&Konto { abgelehnt: true, ..k.clone() }, 1_001 * TAG).state, "refused");
        assert_eq!(anmeldung(&Konto { verbunden: 0, ..k }, 5_000 * TAG).state, "ok", "ohne Datum: erst wenn Spotify ablehnt");
        // (gespeicherte Konten von früher kennen das Feld nicht)
        assert!(!serde_json::from_str::<Konto>(r#"{"refresh_token":"x"}"#).unwrap().abgelehnt);
    }

    /// Sortieren braucht auch das Recht für öffentliche Playlists; ohne den Schalter fragt die Box nicht danach
    #[test]
    fn sortieren_braucht_eigenes_recht() {
        use crate::config::SearchConfig;
        let aus = SearchConfig { tracks: true, ..SearchConfig::default() };
        let an = SearchConfig { playlist_sort: true, ..SearchConfig::default() };
        assert!(!scopes_for(&aus).contains(SCOPE_WRITE_PUBLIC));
        let alt = Konto { scopes: scopes_for(&aus), ..Konto::default() };
        assert!(!missing(&alt, &aus) && missing(&alt, &an));
        assert!(!missing(&Konto { scopes: scopes_for(&an), ..Konto::default() }, &an));
    }

    #[test]
    fn start_and_return() {
        const REDIRECT: &str = "https://192.168.1.2/spotify-callback";
        let keys = Keys { client_id: "0123456789abcdef0123456789abcdef".into(), client_secret: "s".into(), ..Keys::default() };
        let url = start(&keys, REDIRECT, SCOPES, "suche").unwrap();
        assert!(url.starts_with("https://accounts.spotify.com/authorize?"));
        assert!(url.contains("redirect_uri=https%3A%2F%2F192.168.1.2%2Fspotify-callback"));
        let state = reqwest::Url::parse(&url).unwrap().query_pairs().find(|(k, _)| k == "state").unwrap().1.to_string();
        assert!(state.starts_with("zb-") && state.ends_with("~suche"));
        // die ganze Adresse aus der Adresszeile oder nur der Teil nach „?“
        let back = format!("{REDIRECT}?code=AQBx-9_z&state={}", urlencode(&state));
        assert_eq!(parse_return(&back), Some(("AQBx-9_z".to_string(), state.clone())));
        assert_eq!(parse_return("error=access_denied&state=x"), None);
        // ein state gilt einmal
        assert_eq!(use_state(&state).as_deref(), Some(REDIRECT));
        assert!(use_state(&state).is_none());
        assert!(use_state("zb-erfunden~").is_none());
    }

    fn urlencode(s: &str) -> String {
        let mut u = reqwest::Url::parse("http://x/").unwrap();
        u.query_pairs_mut().append_pair("s", s);
        u.query().unwrap()[2..].to_string()
    }
}
