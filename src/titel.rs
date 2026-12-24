//! Alle Titel eines Albums für die Titelliste („Titel 1 von 12“).
//!
//! Soloist kennt gleich nach dem Start nur die nächsten paar Titel; der Rest kommt erst nach und nach. Die ganze Liste
//! holt die Box deshalb einmal bei Spotify und merkt sie sich auf der Karte: Ein Album ändert sich nicht, jedes
//! weitere Abspielen kostet keine Anfrage. Ohne Zugang (oder während Spotify bremst) gilt, was Soloist meldet.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::spotify_api::ApiError;
use crate::spotify_search::{self, Keys};

/// So lange wartet die Anzeige höchstens auf die ganze Liste
const WARTEN: Duration = Duration::from_secs(8);
const MAX_SEITEN: usize = 20;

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

/// Alle Titel holen und merken (bis 50 Titel: eine Anfrage)
pub async fn holen(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, id: &str) -> Result<Vec<String>, ApiError> {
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
    let titel: Vec<String> = tokio::time::timeout(WARTEN, alles).await.map_err(|_| ApiError::Offline)??;
    if !titel.is_empty() && let Ok(json) = serde_json::to_vec(&Gemerkt { titel: titel.clone() }) {
        let datei = datei(cache_dir, id);
        let _ = std::fs::create_dir_all(datei.parent().unwrap_or(cache_dir));
        if let Err(e) = crate::state::write_atomic(&datei, &json) {
            log::warn!("Titel eines Albums nicht gemerkt: {e}");
        }
    }
    Ok(titel)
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
    fn gesperrte_titel_zaehlen_nicht() {
        let seite = serde_json::json!({"items":[{"name":"A"},{"name":"B","is_playable":false},{"name":"C","is_playable":true}]});
        assert_eq!(namen(&seite), ["A", "C"]);
    }
}
