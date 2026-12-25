//! Alle Alben eines Spotify-Künstlers für seine Kachel, gemerkt auf der Karte (wie `artist-albums-store.ts` im Fork).
//! Genauso die Alben zu einem festen Suchbegriff („Spotify-Suche“ als Kachel): höchstens 100, einmal am Tag neu.
//!
//! Ein großer Künstler hat Hunderte Alben, also Dutzende Seiten; immer wieder alle zu holen, bremst Spotify aus.
//! Darum fragt die Box höchstens alle 6 Stunden nach, und dann nur die erste Seite: passt die Gesamtzahl zu den
//! gemerkten und den neuen Alben, ist das alles. Sonst (und alle 3 bis 5 Wochen) holt sie die ganze Liste.
//! Dieselben Listen nutzen die Künstler-Abos (`spotify_sync.rs`) und die freigegebenen Künstler der Suche.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::episodes::fnv1a;
use crate::spotify_api::{ApiError, PAGE};
use crate::spotify_search::{self, Keys};
use crate::state::now_secs;
use crate::suche::Album;

const NACHSEHEN: u64 = 6 * 3600;
const ALLES: u64 = 28 * 86_400;
const MAX_ALBEN: usize = 500;
/// Kachel mit Suchbegriff: so viele Alben wie im Fork
const MAX_TREFFER: usize = 100;
const TAG: u64 = 86_400;
const PAUSE: Duration = Duration::from_millis(400);

/// Woher die Alben einer Kachel kommen
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Woher {
    Kuenstler(String),
    Suche(String),
}

impl Woher {
    /// None: die Kachel öffnet sich nicht zu Alben
    pub fn von(source: &crate::media::Source) -> Option<Woher> {
        source.artist_id().map(|id| Woher::Kuenstler(id.into())).or_else(|| source.search_term().map(Woher::Suche))
    }

    fn gueltig(&self) -> bool {
        match self {
            Woher::Kuenstler(id) => crate::spotify_sync::valid_spotify_id(id),
            Woher::Suche(wort) => !wort.is_empty(),
        }
    }

    fn name(&self) -> String {
        match self {
            Woher::Kuenstler(id) => id.clone(),
            Woher::Suche(wort) => format!("suche-{:016x}", fnv1a(wort)),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Gemerkt {
    alben: Vec<Album>,
    /// So viele nennt Spotify (kann mehr sein, als es herausgibt)
    gesamt: usize,
    /// Wann die ganze Liste geholt wurde
    alles: u64,
    /// Name des Künstlers
    #[serde(default)]
    name: String,
    /// Zusammenstellungen sind gekennzeichnet (fehlt in Listen älterer Versionen)
    #[serde(default)]
    arten: bool,
    /// Wann zuletzt nachgesehen (fehlt in Listen älterer Versionen: dann ist es fällig). Steht auf der Karte: Eine Box,
    /// die nie sechs Stunden am Stück an ist, sähe sonst bei manchen Künstlern nie nach neuen Folgen.
    #[serde(default)]
    gesehen: u64,
}

impl Gemerkt {
    /// Vor weniger als `frist` Sekunden nachgesehen? Liegt das in der Zukunft, ging die Uhr falsch: lieber nachsehen
    fn frisch(&self, jetzt: u64, frist: u64) -> bool {
        self.gesehen <= jetzt && jetzt - self.gesehen < frist
    }
}

static SPEICHER: Mutex<Option<HashMap<PathBuf, Gemerkt>>> = Mutex::new(None);
/// Immer nur ein Künstler auf einmal: viele Seiten gleichzeitig beantwortet Spotify mit einer Sperre
static NACHEINANDER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Dasselbe für den Hintergrund: Der lässt sich viel Zeit, und darauf soll am Display niemand warten
static HINTERGRUND: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Ging das Nachsehen nicht, gelten die gemerkten Alben so lange weiter
const NOCHMAL: u64 = 1800;

fn datei(cache_dir: &Path, woher: &Woher) -> PathBuf {
    cache_dir.join("kuenstler").join(format!("{}.json", woher.name()))
}

fn lesen(datei: &Path) -> Option<Gemerkt> {
    let mut s = SPEICHER.lock().expect("kuenstler");
    let map = s.get_or_insert_default();
    if let Some(g) = map.get(datei) {
        return Some(g.clone());
    }
    let g: Gemerkt = serde_json::from_slice(&std::fs::read(datei).ok()?).ok()?;
    map.insert(datei.to_path_buf(), g.clone());
    Some(g)
}

fn merken(datei: &Path, g: Gemerkt, schreiben: bool) {
    if schreiben && let Ok(json) = serde_json::to_vec(&g) {
        if let Some(dir) = datei.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = crate::state::write_atomic(datei, &json) {
            log::warn!("Alben eines Künstlers nicht gemerkt: {e}");
        }
    }
    SPEICHER.lock().expect("kuenstler").get_or_insert_default().insert(datei.to_path_buf(), g);
}

/// Neueste zuerst
fn sortiert(mut alben: Vec<Album>) -> Vec<Album> {
    alben.sort_by(|a, b| b.release.cmp(&a.release));
    alben
}

/// Die gemerkten Alben, ohne Spotify zu fragen
pub fn gemerkt(cache_dir: &Path, woher: &Woher) -> Option<Vec<Album>> {
    woher.gueltig().then(|| lesen(&datei(cache_dir, woher))).flatten().map(|g| sortiert(g.alben))
}

pub fn album(v: &Value) -> Option<Album> {
    let id = v["id"].as_str().filter(|i| crate::spotify_sync::valid_spotify_id(i))?;
    let text = |k: &str, max: usize| v[k].as_str().unwrap_or_default().trim().chars().take(max).collect::<String>();
    Some(Album { id: id.into(), name: text("name", 200), cover: spotify_search::cover(&v["images"]), release: text("release_date", 10), single: v["album_type"] == "single", compilation: v["album_type"] == "compilation", tracks: v["total_tracks"].as_u64().unwrap_or(0) as u32 })
}

struct Seite {
    alben: Vec<Album>,
    zahl: usize,
    gesamt: Option<usize>,
    mehr: bool,
    name: String,
}

/// Name des Künstlers aus einer Seite seiner Alben (bei gemeinsamen Alben steht er nicht immer vorn)
fn name_aus(items: &[Value], id: &str) -> String {
    items
        .iter()
        .flat_map(|a| a["artists"].as_array().into_iter().flatten())
        .find(|k| k["id"] == id)
        .and_then(|k| k["name"].as_str())
        .map(|n| n.trim().chars().filter(|c| !c.is_control()).take(120).collect())
        .unwrap_or_default()
}

async fn seite(http: &reqwest::Client, keys: &Keys, woher: &Woher, offset: usize) -> Result<Seite, ApiError> {
    let v = match woher {
        Woher::Kuenstler(id) => spotify_search::catalog(http, keys, &format!("/artists/{id}/albums?include_groups={}&market=DE&limit={PAGE}&offset={offset}", crate::spotify_sync::ALLES)).await?,
        Woher::Suche(wort) => {
            let query = crate::spotify_api::query(&[("q", wort), ("type", "album"), ("market", "DE"), ("limit", &PAGE.to_string()), ("offset", &offset.to_string())]);
            spotify_search::catalog(http, keys, &format!("/search?{query}")).await?["albums"].take()
        }
    };
    let items = v["items"].as_array().cloned().unwrap_or_default();
    Ok(Seite {
        alben: items.iter().filter_map(album).collect(),
        zahl: items.len(),
        gesamt: v["total"].as_u64().map(|n| n as usize),
        mehr: v["next"].is_string() && !items.is_empty(),
        name: if let Woher::Kuenstler(id) = woher { name_aus(&items, id) } else { String::new() },
    })
}

/// Zum Aussuchen in der Eltern-App: die gemerkten Alben, sonst nur eine Seite ab `offset`. Dazu, wie viele es sind
/// und ob das alle waren.
pub async fn seite_ab(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, id: &str, offset: usize) -> Result<(Vec<Album>, usize, bool), ApiError> {
    if !crate::spotify_sync::valid_spotify_id(id) {
        return Err(ApiError::NotFound);
    }
    let woher = Woher::Kuenstler(id.into());
    if let Some(alben) = gemerkt(cache_dir, &woher) {
        let zahl = alben.len();
        return Ok((alben, zahl, true));
    }
    let s = seite(http, keys, &woher, offset).await?;
    Ok((s.alben, s.gesamt.unwrap_or(offset + s.zahl), !s.mehr))
}

/// Alle Alben, neueste zuerst: gemerkt, mit einer Seite aufgefrischt oder ganz geholt. Geht es gerade nicht,
/// gelten die gemerkten.
pub async fn alben(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, woher: &Woher) -> Result<Vec<Album>, ApiError> {
    let _einer = NACHEINANDER.lock().await;
    besorgen(http, keys, cache_dir, woher, false, PAUSE).await.map(|g| sortiert(g.alben))
}

/// Hat die Box die ganze Liste dieses Künstlers schon?
pub fn kennt(cache_dir: &Path, id: &str) -> bool {
    crate::spotify_sync::valid_spotify_id(id) && lesen(&datei(cache_dir, &Woher::Kuenstler(id.into()))).is_some_and(|g| g.arten)
}

/// Die ganze Liste wurde anderswo Seite für Seite gelesen: merken (`letzte`: die letzte Antwort von Spotify)
pub fn ganz_gelesen(cache_dir: &Path, id: &str, alben: &[Album], letzte: &Value) {
    if !crate::spotify_sync::valid_spotify_id(id) {
        return;
    }
    let mut da = HashSet::new();
    let alben: Vec<Album> = alben.iter().filter(|a| da.insert(a.id.clone())).cloned().collect();
    let name = name_aus(letzte["items"].as_array().map_or(&[], Vec::as_slice), id);
    let (gesamt, jetzt) = (letzte["total"].as_u64().map_or(alben.len(), |n| n as usize), now_secs());
    merken(&datei(cache_dir, &Woher::Kuenstler(id.into())), Gemerkt { alben, gesamt, alles: jetzt, name, arten: true, gesehen: jetzt }, true);
}

/// Für Künstler-Abos und den Vorrat der Suche: alle Alben, neueste zuerst, und der Name des Künstlers. Muss die Box
/// die ganze Liste holen, wartet sie vor jeder weiteren Seite so lange wie `pause`.
pub async fn im_hintergrund(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, id: &str, pause: Duration) -> Result<(Vec<Album>, String), ApiError> {
    let _einer = HINTERGRUND.lock().await;
    besorgen(http, keys, cache_dir, &Woher::Kuenstler(id.into()), true, pause.max(PAUSE)).await.map(|g| (sortiert(g.alben), g.name))
}

/// Dasselbe, während jemand in der Eltern-App darauf wartet
pub async fn fuer_die_eltern(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, id: &str) -> Result<(Vec<Album>, String), ApiError> {
    let _einer = NACHEINANDER.lock().await;
    besorgen(http, keys, cache_dir, &Woher::Kuenstler(id.into()), true, PAUSE).await.map(|g| (sortiert(g.alben), g.name))
}

/// `arten`: Zusammenstellungen müssen gekennzeichnet sein
async fn besorgen(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, woher: &Woher, arten: bool, pause: Duration) -> Result<Gemerkt, ApiError> {
    if !woher.gueltig() {
        return Err(ApiError::NotFound);
    }
    let datei = datei(cache_dir, woher);
    let nachsehen = if matches!(woher, Woher::Suche(_)) { TAG } else { NACHSEHEN };
    let alt = lesen(&datei).filter(|g| g.arten || !arten);
    if let Some(g) = alt.as_ref().filter(|g| g.frisch(now_secs(), nachsehen)) {
        return Ok(g.clone());
    }
    match holen(http, keys, &datei, woher, alt.as_ref(), pause).await {
        Ok(g) => Ok(g),
        Err(e) => match alt {
            Some(mut g) => {
                // (nicht bei jedem Öffnen wieder fragen)
                g.gesehen = (now_secs() + NOCHMAL).saturating_sub(nachsehen);
                merken(&datei, g.clone(), false);
                log::info!("Alben eines Künstlers nicht aufgefrischt ({}), nehme die gemerkten", e.text());
                Ok(g)
            }
            None => Err(e),
        },
    }
}

async fn holen(http: &reqwest::Client, keys: &Keys, datei: &Path, woher: &Woher, alt: Option<&Gemerkt>, pause: Duration) -> Result<Gemerkt, ApiError> {
    let jetzt = now_secs();
    let mut erste = seite(http, keys, woher, 0).await?;
    // (0,75- bis 1,25-mal so lange, bei jedem Künstler anders: nicht alle in derselben Woche)
    let frist = ALLES / 1000 * (750 + fnv1a(&woher.name()) % 500);
    if let Some(g) = alt.filter(|g| matches!(woher, Woher::Kuenstler(_)) && jetzt.saturating_sub(g.alles) < frist) {
        let bekannt: HashSet<&str> = g.alben.iter().map(|a| a.id.as_str()).collect();
        let mut neu: Vec<Album> = erste.alben.iter().filter(|a| !bekannt.contains(a.id.as_str())).cloned().collect();
        if erste.gesamt == Some(g.gesamt + neu.len()) {
            neu.extend(g.alben.iter().cloned());
            let gesamt = g.gesamt + neu.len() - g.alben.len();
            let g = Gemerkt { alben: neu, gesamt, alles: g.alles, name: g.name.clone(), arten: g.arten, gesehen: jetzt };
            // (auch ohne neue Alben auf die Karte: dass nachgesehen wurde, gilt über das Ausschalten hinaus)
            merken(datei, g.clone(), true);
            return Ok(g);
        }
    }
    let (gesamt, name) = (erste.gesamt, std::mem::take(&mut erste.name));
    let max = if matches!(woher, Woher::Suche(_)) { MAX_TREFFER } else { MAX_ALBEN };
    let (mut alben, mut da, mut offset) = (Vec::new(), HashSet::new(), 0);
    loop {
        offset += erste.zahl;
        alben.extend(std::mem::take(&mut erste.alben).into_iter().filter(|a| da.insert(a.id.clone())));
        if !erste.mehr || alben.len() >= max {
            break;
        }
        if !crate::spotify_api::simulated() {
            tokio::time::sleep(pause).await;
        }
        erste = seite(http, keys, woher, offset).await?;
    }
    let g = Gemerkt { gesamt: gesamt.unwrap_or(alben.len()), alben, alles: jetzt, name, arten: true, gesehen: now_secs() };
    merken(datei, g.clone(), true);
    Ok(g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn kept_checked_and_asked_again() {
        let dir = std::env::temp_dir().join(format!("zepobox-kuenstler-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::spotify_api::init(dir.join("sperre.json"), true);
        let keys = Keys { client_id: "0".repeat(32), client_secret: "0".repeat(32), ..Keys::default() };
        let http = reqwest::Client::new();
        let k1 = Woher::Kuenstler("Artist1".into());
        assert!(gemerkt(&dir, &k1).is_none() && gemerkt(&dir, &Woher::Kuenstler("../x".into())).is_none());
        let (erste, zahl, ganz) = seite_ab(&http, &keys, &dir, "Artist1", 0).await.unwrap();
        assert_eq!((erste.len(), zahl, ganz), (10, 14, false));
        let (zweite, _, ganz) = seite_ab(&http, &keys, &dir, "Artist1", 10).await.unwrap();
        assert_eq!((zweite.len(), ganz), (4, true));
        assert!(gemerkt(&dir, &k1).is_none(), "eine Seite ist nicht die ganze Liste");
        let alle = alben(&http, &keys, &dir, &k1).await.unwrap();
        assert_eq!((alle.len(), alle[0].name.as_str()), (14, "Folge 14: Der Test"), "mehrere Seiten, neueste zuerst");
        assert!(datei(&dir, &k1).exists());
        assert_eq!(seite_ab(&http, &keys, &dir, "Artist1", 0).await.unwrap().1, 14);
        assert!(alle.iter().any(|a| a.single) && alle.iter().all(|a| a.tracks == 8));

        // Sechs Stunden später fehlt ein Album in der Liste: eine Seite genügt
        let stelle = |f: &dyn Fn(&mut Gemerkt)| {
            let d = datei(&dir, &k1);
            let mut g = lesen(&d).unwrap();
            f(&mut g);
            merken(&d, g, true);
        };
        stelle(&|g| {
            g.alben.retain(|a| a.id != "Artist1Album3");
            (g.gesamt, g.gesehen, g.alles) = (13, 0, g.alles - 100);
        });
        let vorher = lesen(&datei(&dir, &k1)).unwrap().alles;
        assert_eq!(gemerkt(&dir, &k1).unwrap().len(), 13);
        assert_eq!(alben(&http, &keys, &dir, &k1).await.unwrap().len(), 14);
        assert_eq!(lesen(&datei(&dir, &k1)).unwrap().alles, vorher, "nicht die ganze Liste geholt");

        // Liste einer älteren Version (Zusammenstellungen nicht gekennzeichnet): für die Kachel gut, für ein Abo nicht
        stelle(&|g| (g.arten, g.gesehen) = (false, now_secs()));
        assert!(!kennt(&dir, "Artist1") && gemerkt(&dir, &k1).is_some());
        let (abo, name) = im_hintergrund(&http, &keys, &dir, "Artist1", Duration::ZERO).await.unwrap();
        assert_eq!((abo.len(), name.as_str(), kennt(&dir, "Artist1")), (14, "Erfundene Bande", true));
        let vorher = lesen(&datei(&dir, &k1)).unwrap().alles.min(vorher);
        stelle(&|g| g.alles = vorher);

        // Fehlt eins weiter hinten, passt die Zahl nicht: alles neu
        stelle(&|g| {
            g.alben.retain(|a| a.id != "Artist1Album12");
            (g.gesamt, g.gesehen) = (13, 0);
        });
        assert_eq!(alben(&http, &keys, &dir, &k1).await.unwrap().len(), 14);
        assert!(lesen(&datei(&dir, &k1)).unwrap().alles > vorher);

        // Aus und wieder an: Wann nachgesehen wurde, weiß die Box noch
        let aus_und_an = || SPEICHER.lock().unwrap().get_or_insert_default().retain(|d, _| !d.starts_with(&dir));
        let d1 = datei(&dir, &k1);
        let vor = |sekunden: u64| now_secs() - sekunden;
        let gestern = vor(TAG);
        stelle(&|g| g.gesehen = gestern);
        aus_und_an();
        assert_eq!(lesen(&d1).unwrap().gesehen, gestern);
        // … und sieht nach; auch ohne neue Folge merkt sie sich das auf der Karte
        alben(&http, &keys, &dir, &k1).await.unwrap();
        aus_und_an();
        assert!(lesen(&d1).unwrap().gesehen > vor(60));
        // frisch: keine Anfrage, der Zeitpunkt bleibt
        let eben = vor(1000);
        stelle(&|g| g.gesehen = eben);
        aus_und_an();
        alben(&http, &keys, &dir, &k1).await.unwrap();
        assert_eq!(lesen(&d1).unwrap().gesehen, eben);
        // Liste einer älteren Version ohne Zeitpunkt: gilt weiter und ist fällig
        let mut alt: Value = serde_json::from_slice(&std::fs::read(&d1).unwrap()).unwrap();
        alt.as_object_mut().unwrap().remove("gesehen").unwrap();
        std::fs::write(&d1, alt.to_string()).unwrap();
        aus_und_an();
        assert_eq!((lesen(&d1).unwrap().gesehen, gemerkt(&dir, &k1).unwrap().len()), (0, 14));
        alben(&http, &keys, &dir, &k1).await.unwrap();
        assert!(lesen(&d1).unwrap().gesehen > vor(60));
        // Zeitpunkt in der Zukunft (die Uhr ging falsch): fällig, nicht „frisch“
        stelle(&|g| g.gesehen = now_secs() + 30 * TAG);
        aus_und_an();
        alben(&http, &keys, &dir, &k1).await.unwrap();
        assert!(lesen(&d1).unwrap().gesehen <= now_secs());

        // Fester Suchbegriff: dieselbe Liste, höchstens einmal am Tag
        let s = Woher::Suche("Erfundene Bande".into());
        assert_eq!(alben(&http, &keys, &dir, &s).await.unwrap().len(), 14);
        assert!(datei(&dir, &s).exists() && gemerkt(&dir, &s).is_some());
        assert_eq!(alben(&http, &keys, &dir, &Woher::Suche("gibt nichts".into())).await.unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
