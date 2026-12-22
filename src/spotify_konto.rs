//! Spotify-Konto der Box verbinden (wie „Zugang“ im MuPiBox-Fork): Damit darf die Box die Playlists des Kontos
//! lesen (Smart-Sync, spotify_sync.rs). Abspielen bleibt bei Soloist.
//!
//! Spotify schickt nach dem „Zustimmen“ nur an https-Adressen zurück (oder an 127.0.0.1). Die Eltern-Seite der Box
//! läuft aber ohne https im Heimnetz. Darum steht in der Spotify-App der Eltern eine feste Adresse der ZePoBox
//! (`REDIRECT`, eine einfache Seite ohne Speicher): Sie leitet den Browser sofort zur Box zurück, deren Adresse im
//! `state` steht. Geht das nicht, zeigt sie die Adresse zum Kopieren; die Eltern-Seite nimmt sie auch so an.
//!
//! Der Code allein nützt niemandem: Einlösen kann ihn nur, wer das Client Secret kennt (nur die Box).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::spotify_search::Keys;

/// Rücksprung-Adresse, die die Eltern in ihrer Spotify-App eintragen (Seite: server/web/spotify.html)
pub const REDIRECT: &str = "https://diagnose.zepobox.de/spotify.html";
/// Nur lesen: eigene und gemeinsame Playlists, dazu Name und Abo-Art des Kontos
pub const SCOPES: &str = "playlist-read-private playlist-read-collaborative user-read-private";
/// Playlists anlegen und Songs hineintun (nur mit „Kind darf Playlists anlegen“ bzw. „Einzelne Songs“)
pub const SCOPE_WRITE: &str = "playlist-modify-private";
/// Eigene Playlists wieder löschen (nur mit „Kind darf eigene Playlists löschen“)
pub const SCOPE_LIBRARY: &str = "user-library-modify";

/// Rechte, die die Box mit diesen Schaltern der Suche braucht
pub fn scopes_for(s: &crate::config::SearchConfig) -> String {
    let mut out = SCOPES.to_string();
    if s.playlist_create || s.tracks {
        out.push_str(&format!(" {SCOPE_WRITE}"));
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
    pub premium: bool,
    #[serde(default)]
    pub scopes: String,
    /// Sekunden seit 1970
    #[serde(default)]
    pub verbunden: u64,
}

pub fn load(path: &Path) -> Option<Konto> {
    let k: Konto = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (!k.refresh_token.is_empty()).then_some(k)
}

/// Offene Anmeldungen: state → angelegt
static STATES: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);
/// Zugang des Kontos (eine Stunde gültig)
static TOKEN: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// Adresse der Eltern-Seite, wie der Browser sie aufgerufen hat: nur Heimnetz-Adressen und Namen im Heimnetz
/// (dieselbe Prüfung macht die Weiterleitungs-Seite, damit sie nie woandershin schickt)
pub fn host_ok(host: &str) -> bool {
    let (name, port) = match host.rsplit_once(':') {
        Some((n, p)) if !n.contains(':') => (n, Some(p)),
        _ => (host, None),
    };
    if port.is_some_and(|p| !p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<u16>().is_err()) {
        return false;
    }
    if let Ok(ip) = name.parse::<std::net::Ipv4Addr>() {
        return ip.is_private() || ip.is_loopback();
    }
    let name = name.to_ascii_lowercase();
    (name == "localhost" || name.ends_with(".local") || (!name.contains('.') && !name.is_empty()))
        && name.len() <= 63
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        && !name.starts_with('-')
}

/// Anmelden beginnen: Adresse der Spotify-Seite „Zustimmen“
pub fn start(keys: &Keys, host: &str, scopes: &str) -> Result<String, String> {
    if !host_ok(host) {
        return Err("Bitte die Eltern-Seite über die Adresse der Box im Heimnetz öffnen.".into());
    }
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| "Zufall nicht verfügbar".to_string())?;
    let state = format!("zb1-{}~{host}", hex(&random));
    {
        let mut states = STATES.lock().expect("states");
        let map = states.get_or_insert_with(HashMap::new);
        map.retain(|_, at| at.elapsed() < STATE_TTL);
        if map.len() > 20 {
            map.clear();
        }
        map.insert(state.clone(), Instant::now());
    }
    let mut url = reqwest::Url::parse("https://accounts.spotify.com/authorize").expect("url");
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &keys.client_id)
        .append_pair("redirect_uri", REDIRECT)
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

fn use_state(state: &str) -> bool {
    let mut states = STATES.lock().expect("states");
    states.as_mut().and_then(|m| m.remove(state)).is_some_and(|at| at.elapsed() < STATE_TTL)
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
        let all = format!("{SCOPES} {SCOPE_WRITE} {SCOPE_LIBRARY}");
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
        let text = res.text().await.unwrap_or_default();
        log::warn!("Spotify-Konto: {status} {}", text.chars().filter(|c| !c.is_control()).take(120).collect::<String>());
        return Err(if text.contains("invalid_grant") {
            "Spotify hat die Anmeldung abgelehnt (abgelaufen oder schon benutzt). Bitte noch einmal „Mit Spotify verbinden“.".into()
        } else if text.contains("invalid_client") {
            "Client ID oder Client Secret stimmt nicht.".into()
        } else if text.contains("redirect_uri") {
            format!("In der Spotify-App fehlt die Adresse {REDIRECT} unter „Redirect URIs“.")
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
    if !use_state(state) {
        return Err("Diese Anmeldung ist abgelaufen oder schon benutzt. Bitte noch einmal „Mit Spotify verbinden“.".into());
    }
    let answer = token_request(http, keys, form(&[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", REDIRECT)])).await?;
    let refresh = answer.refresh_token.filter(|t| !t.is_empty()).ok_or("Spotify hat keinen dauerhaften Zugang geschickt.")?;
    remember(&answer.access_token, answer.expires_in);
    let me = me(http, &answer.access_token).await.unwrap_or(Value::Null);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    Ok(Konto {
        refresh_token: refresh,
        name: me["display_name"].as_str().or(me["id"].as_str()).unwrap_or_default().chars().filter(|c| !c.is_control()).take(80).collect(),
        premium: me["product"].as_str() == Some("premium"),
        scopes: answer.scope.unwrap_or_default(),
        verbunden: now,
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
    let answer = token_request(http, keys, form(&[("grant_type", "refresh_token"), ("refresh_token", &konto.refresh_token)])).await?;
    remember(&answer.access_token, answer.expires_in);
    if let Some(newer) = answer.refresh_token.filter(|t| !t.is_empty() && *t != konto.refresh_token) {
        konto.refresh_token = newer;
        if let Ok(data) = serde_json::to_vec_pretty(&konto) {
            let _ = crate::state::write_private(konto_file, &data);
        }
    }
    Ok(answer.access_token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_only_home_network() {
        for ok in ["192.168.178.23", "10.0.0.5:8080", "172.16.1.1", "zepobox", "zepobox.local", "localhost:8080", "127.0.0.1"] {
            assert!(host_ok(ok), "{ok}");
        }
        for bad in ["evil.com", "8.8.8.8", "172.32.0.1", "zepobox.local:99999", "a b", "", "x.local:", "[::1]", "-x"] {
            assert!(!host_ok(bad), "{bad}");
        }
    }

    #[test]
    fn start_and_return() {
        let keys = Keys { client_id: "0123456789abcdef0123456789abcdef".into(), client_secret: "s".into() };
        assert!(start(&keys, "evil.com", SCOPES).is_err());
        let url = start(&keys, "192.168.1.2", SCOPES).unwrap();
        assert!(url.starts_with("https://accounts.spotify.com/authorize?"));
        assert!(url.contains("redirect_uri=https%3A%2F%2Fdiagnose.zepobox.de%2Fspotify.html"));
        let state = reqwest::Url::parse(&url).unwrap().query_pairs().find(|(k, _)| k == "state").unwrap().1.to_string();
        assert!(state.starts_with("zb1-") && state.ends_with("~192.168.1.2"));
        // die ganze Adresse aus der Adresszeile oder nur der Teil nach „?“
        let back = format!("{REDIRECT}?code=AQBx-9_z&state={}", urlencode(&state));
        assert_eq!(parse_return(&back), Some(("AQBx-9_z".to_string(), state.clone())));
        assert_eq!(parse_return("error=access_denied&state=x"), None);
        // ein state gilt einmal
        assert!(use_state(&state));
        assert!(!use_state(&state));
        assert!(!use_state("zb1-erfunden~192.168.1.2"));
    }

    #[test]
    fn redirect_page_and_parents_page_agree() {
        // dieselbe Adresse auf der Eltern-Seite (Einrichtung) und hier; die Seite liegt dem Repository bei
        assert!(include_str!("../web/app.js").contains(&format!("'{REDIRECT}'")));
        let page = include_str!("../server/web/spotify.html");
        assert!(page.contains("zb1-[0-9a-f]{32}~") && page.contains("#spotify-back?"));
        assert!(include_str!("../server/web/.htaccess").contains("spotify\\.html"));
    }

    fn urlencode(s: &str) -> String {
        let mut u = reqwest::Url::parse("http://x/").unwrap();
        u.query_pairs_mut().append_pair("s", s);
        u.query().unwrap()[2..].to_string()
    }
}
