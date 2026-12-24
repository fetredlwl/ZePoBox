//! Alle Titel eines Albums für die Titelliste („Titel 1 von 12“).
//!
//! Soloist kennt gleich nach dem Start nur die nächsten paar Titel; der Rest kommt erst nach und nach. Die ganze Liste
//! holt die Box deshalb einmal und merkt sie sich auf der Karte: Ein Album ändert sich nicht, jedes weitere Abspielen
//! kostet keine Anfrage. Zuerst fragt sie die öffentliche Seite des Albums (die zum Einbetten auf Webseiten): Die geht
//! ohne Zugang und auch dann, wenn Spotify die Box bremst; vorher stand dann nur „1 / 4“ da (Rückmeldung 24.12.2026).
//! Erst wenn das nicht klappt, fragt sie mit den Zugangsdaten der Eltern. Sonst gilt, was Soloist meldet.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::spotify_api::ApiError;
use crate::spotify_search::{self, Keys};

/// So lange wartet die Anzeige höchstens auf die ganze Liste
const WARTEN: Duration = Duration::from_secs(8);
const WARTEN_SEITE: Duration = Duration::from_secs(4);
const MAX_SEITEN: usize = 20;
/// Mehr Titel nennt die öffentliche Seite nicht: So viele heißt „vielleicht noch mehr“
const SEITE_HOECHSTENS: usize = 100;

#[derive(Serialize, Deserialize)]
struct Gemerkt {
    titel: Vec<String>,
}

/// Titel des laufenden Albums
#[derive(Debug, Default)]
pub struct Titel {
    pub uri: String,
    /// Die Antwort steht noch aus: so lange keine Gesamtzahl zeigen (sie wäre zu klein)
    pub laedt: bool,
    pub alle: Vec<String>,
    /// In diesem Abspielen war einmal „Zufall“ an: Dann gilt die Reihenfolge von Soloist
    pub gemischt: bool,
}

/// Nummer des Albums, wenn die Adresse eins ist
pub fn album_id(uri: &str) -> Option<&str> {
    uri.strip_prefix("spotify:album:").filter(|id| crate::spotify_sync::valid_spotify_id(id))
}

fn datei(cache_dir: &Path, id: &str) -> PathBuf {
    cache_dir.join("titel").join(format!("{id}.json"))
}

/// Die gemerkten Titel, ohne Spotify zu fragen
pub fn gemerkt(cache_dir: &Path, id: &str) -> Option<Vec<String>> {
    let g: Gemerkt = serde_json::from_slice(&std::fs::read(datei(cache_dir, id)).ok()?).ok()?;
    (!g.titel.is_empty()).then_some(g.titel)
}

/// Namen aus einer Seite. Titel, die es hier nicht gibt, überspringt auch Soloist.
fn namen(seite: &Value) -> Vec<String> {
    let items = seite["items"].as_array().map(Vec::as_slice).unwrap_or_default();
    items.iter().filter(|t| t["is_playable"].as_bool() != Some(false)).map(|t| t["name"].as_str().unwrap_or_default().trim().chars().take(200).collect()).collect()
}

/// Die Titel aus der öffentlichen Seite; None: anders aufgebaut als erwartet oder vielleicht nicht vollständig
fn aus_seite(html: &str) -> Option<Vec<String>> {
    let (_, rest) = html.split_once("id=\"__NEXT_DATA__\"")?;
    let json = rest.split_once('>')?.1.split_once("</script>")?.0;
    let v: Value = serde_json::from_str(json).ok()?;
    let liste = v.pointer("/props/pageProps/state/data/entity/trackList")?.as_array()?;
    if liste.is_empty() || liste.len() >= SEITE_HOECHSTENS {
        return None;
    }
    let titel: Vec<String> = liste
        .iter()
        .filter(|t| t["isPlayable"].as_bool() != Some(false))
        .map(|t| t["title"].as_str().unwrap_or_default().trim().chars().take(200).collect())
        .collect();
    (!titel.is_empty() && !titel.iter().any(String::is_empty)).then_some(titel)
}

/// Titel eines Albums von der öffentlichen Seite (ohne Zugang, zählt nicht zu den Anfragen, die Spotify bremst)
async fn oeffentlich(http: &reqwest::Client, id: &str) -> Option<Vec<String>> {
    let seite = async {
        let antwort = http.get(format!("https://open.spotify.com/embed/album/{id}")).send().await.ok()?.error_for_status().ok()?;
        crate::episodes::read_limited(antwort, 4 * 1024 * 1024).await.ok()
    };
    let bytes = tokio::time::timeout(WARTEN_SEITE, seite).await.ok()??;
    aus_seite(&String::from_utf8_lossy(&bytes))
}

/// Alle Titel holen und merken
pub async fn holen(http: &reqwest::Client, keys: Option<&Keys>, cache_dir: &Path, id: &str) -> Result<Vec<String>, ApiError> {
    // (am PC wird nur so getan: nichts ins Internet)
    let titel = match if crate::spotify_api::simulated() || cfg!(test) { None } else { oeffentlich(http, id).await } {
        Some(titel) => titel,
        None => mit_zugang(http, keys.ok_or(ApiError::Offline)?, id).await?,
    };
    merken(cache_dir, id, &titel);
    Ok(titel)
}

/// Nebenbei die Titel aller Alben der Bibliothek holen: Dann stimmt die Anzahl schon beim ersten Antippen
pub async fn vorrat(http: &reqwest::Client, cache_dir: &Path, ids: Vec<String>) {
    for id in ids {
        if gemerkt(cache_dir, &id).is_some() {
            continue;
        }
        if let Some(titel) = oeffentlich(http, &id).await {
            merken(cache_dir, &id, &titel);
        }
        // (langsam: Es eilt nicht, und die Box hat anderes zu tun)
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

fn merken(cache_dir: &Path, id: &str, titel: &[String]) {
    if titel.is_empty() {
        return;
    }
    if let Ok(json) = serde_json::to_vec(&Gemerkt { titel: titel.to_vec() }) {
        let datei = datei(cache_dir, id);
        let _ = std::fs::create_dir_all(datei.parent().unwrap_or(cache_dir));
        if let Err(e) = crate::state::write_atomic(&datei, &json) {
            log::warn!("Titel eines Albums nicht gemerkt: {e}");
        }
    }
}

/// Mit den Zugangsdaten der Eltern (bis 50 Titel: eine Anfrage)
async fn mit_zugang(http: &reqwest::Client, keys: &Keys, id: &str) -> Result<Vec<String>, ApiError> {
    let alles = async {
        let mut seite = spotify_search::catalog(http, keys, &format!("/albums/{id}?market=DE")).await?["tracks"].take();
        let mut titel = namen(&seite);
        for _ in 1..MAX_SEITEN {
            let Some(next) = seite["next"].as_str().map(str::to_string) else { break };
            seite = spotify_search::catalog(http, keys, &next).await?;
            titel.extend(namen(&seite));
        }
        Ok(titel)
    };
    tokio::time::timeout(WARTEN, alles).await.map_err(|_| ApiError::Offline)?
}

/// Was die Titelliste zeigt: `gemeldet` von Soloist (anfangs unvollständig), `alle` vom Album
pub fn zeigen(gemeldet: &[String], alle: &[String], gemischt: bool) -> Vec<String> {
    let ganz = gemeldet.len() >= alle.len() && (alle.is_empty() || gemeldet.len() > alle.len() || !gemeldet.iter().any(String::is_empty));
    if ganz {
        return gemeldet.to_vec();
    }
    if !gemischt {
        return alle.to_vec();
    }
    // Zufall: die bekannte Reihenfolge, dahinter die Titel, die noch nicht dran sind
    let mut rest = alle.to_vec();
    for t in gemeldet {
        if let Some(i) = rest.iter().position(|r| r == t) {
            rest.remove(i);
        }
    }
    let platz = alle.len().saturating_sub(gemeldet.len());
    gemeldet.iter().cloned().chain(rest.into_iter().take(platz)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn liste(n: std::ops::Range<usize>) -> Vec<String> {
        n.map(|n| format!("Titel {n}")).collect()
    }

    #[test]
    fn titelliste_zeigt_gleich_alle() {
        let alle = liste(0..12);
        assert_eq!(zeigen(&[], &alle, false), alle);
        assert_eq!(zeigen(&liste(0..4), &alle, false), alle, "Soloist kennt erst 4");
        assert_eq!(zeigen(&liste(0..12), &alle, false), alle);
        assert_eq!(zeigen(&liste(0..4), &[], false), liste(0..4), "ohne Zugang gilt Soloist");
        let mut luecke = alle.clone();
        luecke[0].clear();
        assert_eq!(zeigen(&luecke, &alle, false), alle, "leerer Name");
        // Zufall: erst die gemischten, dann der Rest, zusammen so viele wie das Album
        let gemischt: Vec<String> = [7, 2, 9].map(|n| format!("Titel {n}")).to_vec();
        let z = zeigen(&gemischt, &alle, true);
        assert_eq!((z.len(), &z[..3]), (12, &gemischt[..]));
        assert_eq!(z.iter().collect::<std::collections::HashSet<_>>().len(), 12);
        // (der Name des laufenden Titels fehlt noch: trotzdem nicht einer zu viel)
        assert_eq!(zeigen(&[String::new(), "Titel 2".into()], &alle, true).len(), 12);
    }

    #[test]
    fn titel_von_der_oeffentlichen_seite() {
        let seite = |titel: Value| {
            let v = serde_json::json!({"props":{"pageProps":{"state":{"data":{"entity":{"name":"Erfundenes Album","trackList":titel}}}}}});
            format!("<html><script id=\"__NEXT_DATA__\" type=\"application/json\">{v}</script></html>")
        };
        let drei = serde_json::json!([{"title":" Eins ","isPlayable":true},{"title":"Zwei","isPlayable":false},{"title":"Drei"}]);
        assert_eq!(aus_seite(&seite(drei)), Some(vec!["Eins".into(), "Drei".into()]));
        // Anders aufgebaut, leer oder vielleicht abgeschnitten: lieber keine Angabe als eine falsche
        assert_eq!(aus_seite("<html></html>"), None);
        assert_eq!(aus_seite(&seite(serde_json::json!([]))), None);
        let viele: Vec<Value> = (0..100).map(|n| serde_json::json!({"title":format!("Titel {n}")})).collect();
        assert_eq!(aus_seite(&seite(viele.into())), None);
    }

    #[test]
    fn gesperrte_titel_zaehlen_nicht() {
        let seite = serde_json::json!({"items":[{"name":"A"},{"name":"B","is_playable":false},{"name":"C","is_playable":true}]});
        assert_eq!(namen(&seite), ["A", "C"]);
    }
}
