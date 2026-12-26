//! Alle Alben eines Spotify-Künstlers für seine Kachel, gemerkt auf der Karte (wie `artist-albums-store.ts` im Fork).
//! Genauso die Alben zu einem festen Suchbegriff („Spotify-Suche“ als Kachel): höchstens 100, einmal am Tag neu.
//!
//! Ein großer Künstler hat Hunderte Alben, also Dutzende Seiten; alle am Stück zu holen, bremst Spotify aus (im Fork
//! kostete das einmal 11 Stunden Sperre). Darum löst ein Antippen höchstens eine Anfrage aus ([`oeffnen`], [`weiter`]),
//! und den Rest liest der Hintergrund in seinem Budget ([`nachlesen`]). Nachgesehen wird höchstens alle 6 Stunden, und
//! dann nur die erste Seite: Passt die Gesamtzahl zu den gemerkten und den neuen Alben, ist das alles. Sonst (und alle 3
//! bis 5 Wochen) ist die ganze Liste fällig; bis sie da ist, gilt die alte.
//! Jede gelesene Seite merkt sich die Box gleich: Geht sie währenddessen aus oder bremst Spotify, liest sie dort weiter.
//! Dieselben Listen nutzen die Künstler-Abos (`spotify_sync.rs`) und die freigegebenen Künstler der Suche.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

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
pub const MAX_TREFFER: usize = 100;
const TAG: u64 = 86_400;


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
/// Immer nur einer: Zwei, die dieselbe Liste öffnen, fragen sonst doppelt
static NACHEINANDER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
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

/// Die Alben, die die Box kennt
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Liste {
    pub alben: Vec<Album>,
    /// So viele nennt Spotify
    pub gesamt: usize,
    /// false: Spotify hat noch mehr. Dann stehen sie in der Reihenfolge von Spotify, damit weitere hinten anschließen
    pub alle: bool,
    /// Zusammenstellungen sind gekennzeichnet
    pub arten: bool,
    pub name: String,
}

impl From<Gemerkt> for Liste {
    fn from(g: Gemerkt) -> Self {
        Liste { gesamt: g.alben.len(), alben: sortiert(g.alben), alle: true, arten: g.arten, name: g.name }
    }
}

/// Alle Alben, oder was von ihnen schon da ist, ohne Spotify zu fragen
pub fn bekannt(cache_dir: &Path, woher: &Woher) -> Option<Liste> {
    if !woher.gueltig() {
        return None;
    }
    let datei = datei(cache_dir, woher);
    if let Some(g) = lesen(&datei) {
        return Some(g.into());
    }
    // (auch ein Rest, der zum Weiterlesen zu alt ist)
    let t = teil_gemerkt(&datei)?;
    let alben = t.zeigen();
    Some(Liste { gesamt: t.gesamt.unwrap_or(0).max(alben.len()), alben, alle: false, arten: true, name: t.name })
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

/// Hat die Box die ganze Liste dieses Künstlers schon?
pub fn kennt(cache_dir: &Path, id: &str) -> bool {
    crate::spotify_sync::valid_spotify_id(id) && lesen(&datei(cache_dir, &Woher::Kuenstler(id.into()))).is_some_and(|g| g.arten)
}

/// Eine Liste, die noch nicht ganz gelesen ist
#[derive(Clone, Default, Serialize, Deserialize)]
struct Teil {
    alben: Vec<Album>,
    /// Aus dem vorigen Anlauf, hier noch nicht wieder gelesen: Was die Kachel schon zeigte, verschwindet nicht
    #[serde(default)]
    vorher: Vec<Album>,
    /// So viele Einträge hat Spotify schon geliefert: Hier geht es weiter
    offset: usize,
    /// Gesamtzahl der ersten Seite. Kommt währenddessen ein Album dazu, fällt es beim nächsten Nachsehen auf.
    gesamt: Option<usize>,
    name: String,
    begonnen: u64,
    #[serde(skip)]
    geschrieben: Option<Instant>,
}

impl Teil {
    /// Alles, was die Box zeigen kann
    fn zeigen(&self) -> Vec<Album> {
        let da: HashSet<&str> = self.alben.iter().map(|a| a.id.as_str()).collect();
        self.alben.iter().chain(self.vorher.iter().filter(|a| !da.contains(a.id.as_str()))).cloned().collect()
    }
}

static TEILE: Mutex<Option<HashMap<PathBuf, Teil>>> = Mutex::new(None);
/// Danach lieber von vorn: Bei Spotify hat sich zu viel verschoben
const TEIL_GILT: u64 = 28 * TAG;
/// Öfter schreibt die Box beim schnellen Lesen nicht auf die Karte
const TEIL_SCHREIBEN: Duration = Duration::from_secs(30);
/// Eine Seite derselben Liste holt immer nur einer (Display, Eltern-App und Hintergrund lesen sonst zugleich)
static SEITE: Mutex<Option<HashMap<PathBuf, std::sync::Arc<tokio::sync::Mutex<()>>>>> = Mutex::new(None);

fn teil_datei(datei: &Path) -> PathBuf {
    datei.with_extension("teil.json")
}

fn teil_gemerkt(datei: &Path) -> Option<Teil> {
    let gemerkt = TEILE.lock().expect("teile").get_or_insert_default().get(datei).cloned();
    gemerkt.or_else(|| serde_json::from_slice(&std::fs::read(teil_datei(datei)).ok()?).ok())
}

fn teil_vergessen(datei: &Path) {
    TEILE.lock().expect("teile").get_or_insert_default().remove(datei);
    let _ = std::fs::remove_file(teil_datei(datei));
}

/// Was von dieser Liste schon da ist. `seit`: wann zuletzt die ganze gelesen wurde (ein älterer Rest gilt nicht mehr)
fn teil_lesen(datei: &Path, seit: u64) -> Option<Teil> {
    let t = teil_gemerkt(datei)?;
    let jetzt = now_secs();
    (t.offset > 0 && t.begonnen >= seit && t.begonnen <= jetzt && jetzt - t.begonnen < TEIL_GILT).then_some(t)
}

fn teil_merken(datei: &Path, mut t: Teil) {
    if t.geschrieben.is_none_or(|g| g.elapsed() >= TEIL_SCHREIBEN) {
        if let Ok(json) = serde_json::to_vec(&t) {
            if let Some(dir) = datei.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = crate::state::write_atomic(&teil_datei(datei), &json) {
                log::warn!("Angefangene Liste nicht gemerkt: {e}");
            }
        }
        t.geschrieben = Some(Instant::now());
    }
    TEILE.lock().expect("teile").get_or_insert_default().insert(datei.to_path_buf(), t);
}

fn schloss(datei: &Path) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    let mut alle = SEITE.lock().expect("seite");
    let alle = alle.get_or_insert_default();
    alle.retain(|_, s| std::sync::Arc::strong_count(s) > 1);
    alle.entry(datei.to_path_buf()).or_default().clone()
}

/// Die nächste Seite der ganzen Liste (`erste`: schon geholt). Ergebnis: alles bis hierher und, am Ende, die fertige
/// Liste; sie ist dann gemerkt.
async fn weiterlesen(http: &reqwest::Client, keys: &Keys, datei: &Path, woher: &Woher, seit: u64, erste: Option<Seite>) -> Result<(Vec<Album>, Option<Gemerkt>), ApiError> {
    let schloss = schloss(datei);
    let _einer = schloss.lock().await;
    // (inzwischen hat ein anderer die ganze Liste gelesen)
    if let Some(g) = lesen(datei).filter(|g| g.arten && g.alles > seit && g.alles <= now_secs()) {
        return Ok((g.alben.clone(), Some(g)));
    }
    let weiter = teil_lesen(datei, seit);
    // (… oder ist schon weiter: Die erste Seite zählte sonst doppelt, und eine andere fehlte)
    let erste = erste.filter(|_| weiter.is_none());
    let mut t = weiter.unwrap_or_else(|| Teil { begonnen: now_secs(), vorher: teil_gemerkt(datei).map(|t| t.zeigen()).unwrap_or_default(), ..Teil::default() });
    let s = match erste {
        Some(s) => s,
        None => seite(http, keys, woher, t.offset).await?,
    };
    if t.offset == 0 {
        t.gesamt = s.gesamt;
    }
    if t.name.is_empty() {
        t.name = s.name;
    }
    t.offset += s.zahl;
    let da: HashSet<String> = t.alben.iter().map(|a| a.id.clone()).collect();
    let mut neu = HashSet::new();
    t.alben.extend(s.alben.into_iter().filter(|a| !da.contains(&a.id) && neu.insert(a.id.clone())));
    let max = if matches!(woher, Woher::Suche(_)) { MAX_TREFFER } else { MAX_ALBEN };
    if s.mehr && t.alben.len() < max {
        teil_merken(datei, t.clone());
        return Ok((t.alben, None));
    }
    // (`alles`: das Ende, nicht der Anfang. Nach drei Wochen Lesen wäre die Liste sonst gleich wieder fällig; was sich
    // währenddessen geändert hat, zeigt die Gesamtzahl der ersten Seite beim nächsten Nachsehen)
    let g = Gemerkt { gesamt: t.gesamt.unwrap_or(t.alben.len()), alben: t.alben, alles: now_secs(), name: t.name, arten: true, gesehen: now_secs() };
    merken(datei, g.clone(), true);
    teil_vergessen(datei);
    Ok((g.alben.clone(), Some(g)))
}

/// Das Kind hat einen freigegebenen Künstler geöffnet: die nächste Seite lesen. Ergebnis: alle Alben bis hierher und ob
/// es alle sind.
pub async fn naechste_seite(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, id: &str) -> Result<(Vec<Album>, bool), ApiError> {
    if !crate::spotify_sync::valid_spotify_id(id) {
        return Err(ApiError::NotFound);
    }
    let woher = Woher::Kuenstler(id.into());
    let datei = datei(cache_dir, &woher);
    if let Some(g) = lesen(&datei).filter(|g| g.arten) {
        return Ok((g.alben, true));
    }
    let lesen = weiterlesen(http, keys, &datei, &woher, 0, None);
    let Some(da) = teil_gemerkt(&datei).map(|t| t.zeigen()).filter(|a| !a.is_empty()) else {
        let (alben, fertig) = crate::spotify_anfragen::erste(lesen).await?;
        return Ok((alben, fertig.is_some()));
    };
    match lesen.await {
        Ok((alben, fertig)) => Ok((alben, fertig.is_some())),
        // (für heute genug gefragt: Was die Box kennt, bleibt)
        Err(ApiError::Spaeter) if !crate::spotify_anfragen::im_hintergrund() && !crate::spotify_anfragen::blaettert() => Ok((da, false)),
        Err(e) => Err(e),
    }
}

/// Vorrat der Suche: nachsehen, was es Neues gibt, möglichst mit einer Anfrage. Von einem Künstler, den die Box noch nicht
/// ganz kennt, liest sie nur die erste Seite; die weiteren holt sie, wenn das Kind ihn öffnet. Ergebnis wie oben.
pub async fn fuer_den_vorrat(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, id: &str) -> Result<(Vec<Album>, bool), ApiError> {
    if !crate::spotify_sync::valid_spotify_id(id) {
        return Err(ApiError::NotFound);
    }
    let woher = Woher::Kuenstler(id.into());
    if kennt(cache_dir, id) {
        return oeffnen(http, keys, cache_dir, &woher).await.map(|l| (l.alben, true));
    }
    let datei = datei(cache_dir, &woher);
    let erste = seite(http, keys, &woher, 0).await?;
    {
        let schloss = schloss(&datei);
        let _einer = schloss.lock().await;
        if let Some(mut t) = teil_gemerkt(&datei).filter(|t| t.offset > 0) {
            let da: HashSet<&str> = t.alben.iter().map(|a| a.id.as_str()).collect();
            let mut neu: Vec<Album> = erste.alben.iter().filter(|a| !da.contains(a.id.as_str())).cloned().collect();
            if erste.gesamt.is_some() && erste.gesamt == t.gesamt.map(|g| g + neu.len()) {
                // (nur vorn etwas dazu: Was das Kind schon weiter gelesen hat, gilt weiter)
                t.offset += neu.len();
                neu.append(&mut t.alben);
                let t = Teil { alben: neu, gesamt: erste.gesamt, begonnen: now_secs(), geschrieben: None, ..t };
                teil_merken(&datei, t.clone());
                return Ok((t.alben, false));
            }
            // (von vorn, siehe `weiterlesen`)
            teil_merken(&datei, Teil { offset: 0, geschrieben: None, ..t });
        }
    }
    let (alben, fertig) = weiterlesen(http, keys, &datei, &woher, 0, Some(erste)).await?;
    Ok((alben, fertig.is_some()))
}

/// Listen, von denen noch Seiten fehlen
static OFFEN: Mutex<Vec<(PathBuf, Woher)>> = Mutex::new(Vec::new());

/// Wie viele das sind
pub fn offen() -> usize {
    OFFEN.lock().expect("offen").len()
}

/// Diese Liste soll der Hintergrund zu Ende lesen
pub fn vormerken(cache_dir: &Path, woher: &Woher) {
    let mut offen = OFFEN.lock().expect("offen");
    if woher.gueltig() && !offen.iter().any(|(c, w)| c == cache_dir && w == woher) {
        offen.push((cache_dir.to_path_buf(), woher.clone()));
    }
}

/// Seit wann ein angefangener Rest gilt. (Ging die Uhr damals vor, liegt `alles` in der Zukunft: Kein Rest wäre je
/// jünger, und es finge ohne Ende von vorn an)
fn seit(alt: Option<&Gemerkt>) -> u64 {
    alt.filter(|g| g.arten).map(|g| g.alles).filter(|a| *a <= now_secs()).unwrap_or(0)
}

/// Reicht diese erste Seite, um die gemerkte Liste aufzufrischen? (None: Die ganze ist fällig)
fn aufgefrischt(g: &Gemerkt, erste: &Seite, woher: &Woher, jetzt: u64) -> Option<Gemerkt> {
    // (0,75- bis 1,25-mal so lange, bei jedem Künstler anders: nicht alle in derselben Woche)
    let frist = ALLES / 1000 * (750 + fnv1a(&woher.name()) % 500);
    if !g.arten || matches!(woher, Woher::Suche(_)) || jetzt.saturating_sub(g.alles) >= frist {
        return None;
    }
    let neu = neue(g, erste);
    (erste.gesamt == Some(g.gesamt + neu.len())).then(|| Gemerkt { gesamt: g.gesamt + neu.len(), gesehen: jetzt, alben: neu.into_iter().chain(g.alben.iter().cloned()).collect(), ..g.clone() })
}

fn neue(g: &Gemerkt, erste: &Seite) -> Vec<Album> {
    let bekannt: HashSet<&str> = g.alben.iter().map(|a| a.id.as_str()).collect();
    erste.alben.iter().filter(|a| !bekannt.contains(a.id.as_str())).cloned().collect()
}

/// Jemand öffnet die Liste, oder der Abgleich sieht nach: was die Box kennt, mit höchstens einer Anfrage aufgefrischt
/// oder angefangen. Geht es gerade nicht, gilt die gemerkte.
pub async fn oeffnen(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, woher: &Woher) -> Result<Liste, ApiError> {
    if !woher.gueltig() {
        return Err(ApiError::NotFound);
    }
    match oeffnen_mit_frage(http, keys, cache_dir, woher).await {
        // (für heute genug gefragt: Wer davorsteht, bekommt, was die Box kennt, und den Rest liest der Hintergrund)
        Err(ApiError::Spaeter) if !crate::spotify_anfragen::im_hintergrund() => {
            vormerken(cache_dir, woher);
            Ok(bekannt(cache_dir, woher).unwrap_or_default())
        }
        r => r,
    }
}

async fn oeffnen_mit_frage(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, woher: &Woher) -> Result<Liste, ApiError> {
    let _einer = NACHEINANDER.lock().await;
    let datei = datei(cache_dir, woher);
    let jetzt = now_secs();
    let stand = || bekannt(cache_dir, woher).unwrap_or_default();
    let nachsehen = if matches!(woher, Woher::Suche(_)) { TAG } else { NACHSEHEN };
    let Some(mut g) = lesen(&datei) else {
        if teil_lesen(&datei, 0).is_none() {
            crate::spotify_anfragen::erste(weiterlesen(http, keys, &datei, woher, 0, None)).await?;
        }
        let l = stand();
        if !l.alle {
            vormerken(cache_dir, woher);
        }
        return Ok(l);
    };
    let faellig = |g: &Gemerkt| !g.arten || teil_lesen(&datei, seit(Some(g))).is_some();
    if g.frisch(jetzt, nachsehen) {
        if faellig(&g) {
            vormerken(cache_dir, woher);
        }
        return Ok(g.into());
    }
    match seite(http, keys, woher, 0).await {
        Ok(erste) => {
            if let Some(g) = aufgefrischt(&g, &erste, woher, jetzt) {
                // (auch ohne neue Alben auf die Karte: dass nachgesehen wurde, gilt über das Ausschalten hinaus)
                merken(&datei, g.clone(), true);
                return Ok(g.into());
            }
            // Die ganze Liste ist fällig. Was vorn neu ist, steht gleich da (bei einem Suchbegriff nicht: Da wechselt,
            // was Spotify findet, und die alte Liste würde immer länger)
            let mut neu = if matches!(woher, Woher::Kuenstler(_)) { neue(&g, &erste) } else { Vec::new() };
            neu.append(&mut g.alben);
            (g.alben, g.gesehen) = (neu, jetzt);
            merken(&datei, g.clone(), true);
            if weiterlesen(http, keys, &datei, woher, seit(Some(&g)), Some(erste)).await?.1.is_none() {
                vormerken(cache_dir, woher);
            }
            Ok(stand())
        }
        // (das Budget ist aufgebraucht: später, nicht so tun, als wäre nachgesehen)
        Err(ApiError::Spaeter) => Err(ApiError::Spaeter),
        Err(e) => {
            // (nicht bei jedem Öffnen wieder fragen)
            g.gesehen = (now_secs() + NOCHMAL).saturating_sub(nachsehen);
            merken(&datei, g.clone(), false);
            log::info!("Alben eines Künstlers nicht aufgefrischt ({}), nehme die gemerkten", e.text());
            Ok(g.into())
        }
    }
}

/// Am Ende der Reihe: die nächste Seite, eine Anfrage. Hat das Kind schon viel geblättert, nur was die Box kennt
pub async fn weiter(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, woher: &Woher) -> Result<Liste, ApiError> {
    if !woher.gueltig() {
        return Err(ApiError::NotFound);
    }
    let datei = datei(cache_dir, woher);
    if lesen(&datei).is_none() {
        match crate::spotify_anfragen::blaettern(weiterlesen(http, keys, &datei, woher, 0, None)).await {
            Ok(_) | Err(ApiError::Spaeter) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(bekannt(cache_dir, woher).unwrap_or_default())
}

/// Hintergrund: von der ersten vorgemerkten Liste, die `nur` meint und deren Bereich nicht ruht, eine Seite lesen.
/// None: keine da; sonst die Liste, wenn sie jetzt fertig ist
pub async fn nachlesen(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, nur: impl Fn(&Woher) -> bool) -> Option<Result<Option<Woher>, ApiError>> {
    use crate::diagnose::ereignis::SpotifyBereich as Bereich;
    let weg = |woher: &Woher| OFFEN.lock().expect("offen").retain(|(c, w)| c != cache_dir || w != woher);
    loop {
        let geht = |w: &Woher| crate::spotify_api::gesperrt(if matches!(w, Woher::Suche(_)) { Bereich::Suche } else { Bereich::KuenstlerAlben }).is_none();
        let woher = OFFEN.lock().expect("offen").iter().find(|(c, w)| c == cache_dir && nur(w) && geht(w)).map(|(_, w)| w.clone())?;
        let datei = datei(cache_dir, &woher);
        let alt = lesen(&datei);
        let seit = seit(alt.as_ref());
        // (inzwischen fertig)
        if alt.is_some_and(|g| g.arten) && teil_lesen(&datei, seit).is_none() {
            weg(&woher);
            continue;
        }
        return Some(match weiterlesen(http, keys, &datei, &woher, seit, None).await {
            Ok((_, None)) => Ok(None),
            Ok((_, Some(_))) => {
                weg(&woher);
                Ok(Some(woher))
            }
            Err(e @ (ApiError::Blocked(_) | ApiError::Spaeter | ApiError::Offline | ApiError::Unauthorized)) => Err(e),
            // (gibt es nicht mehr: nicht immer wieder fragen)
            Err(e) => {
                weg(&woher);
                Err(e)
            }
        });
    }
}

/// Warten, bis alle vorher Angestellten dran waren (nur Tests)
#[cfg(test)]
pub async fn schlange_frei() {
    drop(NACHEINANDER.lock().await);
}

/// Nur noch, was auf der Karte steht (nur Tests)
#[cfg(test)]
pub fn aus_und_an(cache_dir: &Path) {
    SPEICHER.lock().unwrap().get_or_insert_default().retain(|d, _| !d.starts_with(cache_dir));
    TEILE.lock().unwrap().get_or_insert_default().retain(|d, _| !d.starts_with(cache_dir));
}

/// Die ganze Liste, wie sie nach und nach entsteht (nur Tests)
#[cfg(test)]
pub async fn ganz(http: &reqwest::Client, keys: &Keys, cache_dir: &Path, woher: &Woher) -> Result<Vec<Album>, ApiError> {
    oeffnen(http, keys, cache_dir, woher).await?;
    while let Some(r) = nachlesen(http, keys, cache_dir, |_| true).await {
        r?;
    }
    Ok(bekannt(cache_dir, woher).unwrap_or_default().alben)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ausgeschaltet oder von Spotify gebremst, während die Box einen Künstler liest: dort weiter, nicht von vorn
    #[tokio::test]
    async fn unterbrochenes_lesen_geht_weiter() {
        let dir = std::env::temp_dir().join(format!("zepobox-kuenstler-teil-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::spotify_api::init(dir.join("sperre.json"), true);
        let keys = Keys { client_id: "0".repeat(32), client_secret: "0".repeat(32), ..Keys::default() };
        let http = reqwest::Client::new();
        let aus_und_an = || {
            SPEICHER.lock().unwrap().get_or_insert_default().retain(|d, _| !d.starts_with(&dir));
            TEILE.lock().unwrap().get_or_insert_default().retain(|d, _| !d.starts_with(&dir));
        };
        let gefragt = |id: &str| crate::spotify_api::gefragt(&format!("/artists/{id}/albums"));
        for (id, abo) in [("TeilVorrat", false), ("TeilAbo", true)] {
            let (erst, fertig) = naechste_seite(&http, &keys, &dir, id).await.unwrap();
            assert_eq!((erst.len(), fertig, kennt(&dir, id), gefragt(id)), (10, false, false, 1));
            aus_und_an();
            let alle = if abo {
                ganz(&http, &keys, &dir, &Woher::Kuenstler(id.into())).await.unwrap()
            } else {
                let (alle, fertig) = naechste_seite(&http, &keys, &dir, id).await.unwrap();
                assert!(fertig);
                alle
            };
            assert_eq!((alle.len(), gefragt(id)), (14, 2), "die erste Seite nicht noch einmal");
            let d = datei(&dir, &Woher::Kuenstler(id.into()));
            assert!(kennt(&dir, id) && !teil_datei(&d).exists());
            // jetzt ist alles da: keine Anfrage mehr
            aus_und_an();
            assert!(naechste_seite(&http, &keys, &dir, id).await.unwrap().1);
            assert_eq!(gefragt(id), 2);
        }
        // ein alter Rest gilt nicht mehr, ein kaputter auch nicht
        let d = datei(&dir, &Woher::Kuenstler("TeilAlt".into()));
        naechste_seite(&http, &keys, &dir, "TeilAlt").await.unwrap();
        assert!(teil_lesen(&d, 0).is_some() && teil_lesen(&d, now_secs() + 1).is_none());
        for (begonnen, gilt) in [(now_secs() - TEIL_GILT, false), (now_secs() + 3600, false), (now_secs() - 60, true)] {
            aus_und_an();
            let mut v: Value = serde_json::from_slice(&std::fs::read(teil_datei(&d)).unwrap()).unwrap();
            v["begonnen"] = begonnen.into();
            std::fs::write(teil_datei(&d), v.to_string()).unwrap();
            assert_eq!(teil_lesen(&d, 0).is_some(), gilt);
        }
        std::fs::write(teil_datei(&d), "{").unwrap();
        assert!(teil_lesen(&d, 0).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 400 Alben: Antippen kostet eine Anfrage, Weiterblättern je eine, und eine fällige Auffrischung auch nur eine
    #[tokio::test]
    async fn antippen_kostet_hoechstens_eine_anfrage() {
        let dir = std::env::temp_dir().join(format!("zepobox-kuenstler-riese-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::spotify_api::init(dir.join("sperre.json"), true);
        let keys = Keys { client_id: "0".repeat(32), client_secret: "0".repeat(32), ..Keys::default() };
        let http = reqwest::Client::new();
        let woher = Woher::Kuenstler("Riese1".into());
        let gefragt = || crate::spotify_api::gefragt("/artists/Riese1/albums");
        for _ in 0..3 {
            let l = oeffnen(&http, &keys, &dir, &woher).await.unwrap();
            assert_eq!((l.alben.len(), l.gesamt, l.alle, gefragt()), (10, 400, false, 1));
        }
        assert_eq!((weiter(&http, &keys, &dir, &woher).await.unwrap().alben.len(), gefragt()), (20, 2));
        // den Rest holt der Hintergrund, Seite für Seite, und dann ist Ruhe
        let mut seiten = 0;
        while let Some(r) = nachlesen(&http, &keys, &dir, |_| true).await {
            seiten += 1;
            assert_eq!(r.unwrap().is_some(), seiten == 38);
        }
        assert_eq!((seiten, gefragt(), weiter(&http, &keys, &dir, &woher).await.unwrap().alben.len()), (38, 40, 400));
        // die ganze Auffrischung ist fällig: Es steht alles da, gefragt wird einmal
        let d = datei(&dir, &woher);
        let mut g = lesen(&d).unwrap();
        (g.alles, g.gesehen) = (now_secs() - 2 * ALLES, 0);
        merken(&d, g, true);
        for _ in 0..2 {
            let l = oeffnen(&http, &keys, &dir, &woher).await.unwrap();
            assert_eq!((l.alben.len(), l.alle, gefragt()), (400, true, 41));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Eltern-App und Hintergrund lesen denselben Künstler zugleich: Keine Seite fehlt, keine zählt doppelt
    #[tokio::test]
    async fn zwei_leser_verlieren_kein_album() {
        let dir = std::env::temp_dir().join(format!("zepobox-kuenstler-zwei-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::spotify_api::init(dir.join("sperre.json"), true);
        let keys = Keys { client_id: "0".repeat(32), client_secret: "0".repeat(32), ..Keys::default() };
        let http = reqwest::Client::new();
        let woher = Woher::Kuenstler("ZweiLeser".into());
        let d = datei(&dir, &woher);
        // einer hat die erste Seite schon in der Hand, da liest der andere sie auch
        let erste = seite(&http, &keys, &woher, 0).await.unwrap();
        naechste_seite(&http, &keys, &dir, "ZweiLeser").await.unwrap();
        let (alle, fertig) = weiterlesen(&http, &keys, &d, &woher, 0, Some(erste)).await.unwrap();
        assert_eq!((alle.len(), fertig.is_some()), (14, true));
        // wer nun mit seiner ersten Seite kommt, bekommt die fertige Liste
        let gefragt = || crate::spotify_api::gefragt("/artists/ZweiLeser/albums");
        let erste = seite(&http, &keys, &woher, 0).await.unwrap();
        let vorher = gefragt();
        let (alle, fertig) = weiterlesen(&http, &keys, &d, &woher, 0, Some(erste)).await.unwrap();
        assert_eq!((alle.len(), fertig.is_some(), gefragt() - vorher), (14, true, 0));
        let zwei = Woher::Kuenstler("ZweiAuf1mal".into());
        let (a, b) = tokio::join!(oeffnen(&http, &keys, &dir, &zwei), oeffnen(&http, &keys, &dir, &zwei));
        assert_eq!((a.unwrap().alben.len(), b.unwrap().alben.len(), crate::spotify_api::gefragt("/artists/ZweiAuf1mal/")), (10, 10, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Der Hintergrund braucht Wochen, oder Spotify hat ein Album weggenommen: Beides beginnt von vorn, und die Kachel
    /// zeigt trotzdem weiter, was schon da war
    #[tokio::test]
    async fn gezeigte_alben_verschwinden_nicht() {
        let dir = std::env::temp_dir().join(format!("zepobox-kuenstler-bleibt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::spotify_api::init(dir.join("sperre.json"), true);
        let keys = Keys { client_id: "0".repeat(32), client_secret: "0".repeat(32), ..Keys::default() };
        let http = reqwest::Client::new();
        for (id, alt) in [("RieseBleibt1", true), ("RieseBleibt2", false)] {
            let woher = Woher::Kuenstler(id.into());
            let d = datei(&dir, &woher);
            crate::spotify_anfragen::vergessen();
            for _ in 0..5 {
                naechste_seite(&http, &keys, &dir, id).await.unwrap();
            }
            let da = bekannt(&dir, &woher).unwrap();
            assert_eq!((da.alben.len(), da.gesamt, da.alle), (50, 400, false));
            let mut t = teil_gemerkt(&d).unwrap();
            t.geschrieben = None;
            if alt {
                t.begonnen = now_secs() - TEIL_GILT + 60;
                teil_merken(&d, t.clone());
                assert_eq!(teil_lesen(&d, 0).unwrap().offset, 50, "so lange geht es dort weiter");
                (t.begonnen, t.geschrieben) = (now_secs() - TEIL_GILT, None);
            } else {
                t.gesamt = Some(401);
            }
            teil_merken(&d, t);
            // (aus und wieder an)
            TEILE.lock().unwrap().get_or_insert_default().remove(&d);
            assert_eq!(bekannt(&dir, &woher).unwrap().alben.len(), 50);
            if alt { oeffnen(&http, &keys, &dir, &woher).await.unwrap(); } else { fuer_den_vorrat(&http, &keys, &dir, id).await.unwrap(); }
            assert_eq!(teil_gemerkt(&d).unwrap().offset, 10, "von vorn");
            assert_eq!(bekannt(&dir, &woher).unwrap(), da);
            naechste_seite(&http, &keys, &dir, id).await.unwrap();
            assert_eq!(bekannt(&dir, &woher).unwrap(), da, "keins doppelt");
            // … und am Ende steht nur da, was Spotify jetzt nennt
            let mut t = teil_gemerkt(&d).unwrap();
            t.vorher.push(Album { id: "Weg".into(), ..da.alben[0].clone() });
            t.begonnen = now_secs() - TEIL_GILT + 3600;
            teil_merken(&d, t);
            let alle = ganz(&http, &keys, &dir, &woher).await.unwrap();
            assert!(alle.len() == 400 && alle.iter().all(|a| a.id != "Weg"));
            let g = lesen(&d).unwrap();
            assert!(now_secs() - g.alles < 600, "nicht gleich wieder fällig");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Die Uhr ging beim Merken vor: Die Liste wird einmal ganz gelesen, nicht ohne Ende von vorn
    #[tokio::test]
    async fn uhr_ging_vor_endet_trotzdem() {
        let dir = std::env::temp_dir().join(format!("zepobox-kuenstler-uhr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::spotify_api::init(dir.join("sperre.json"), true);
        let keys = Keys { client_id: "0".repeat(32), client_secret: "0".repeat(32), ..Keys::default() };
        let http = reqwest::Client::new();
        let woher = Woher::Kuenstler("UhrVor".into());
        let d = datei(&dir, &woher);
        assert_eq!(ganz(&http, &keys, &dir, &woher).await.unwrap().len(), 14);
        let mut g = lesen(&d).unwrap();
        (g.alles, g.gesehen, g.gesamt) = (now_secs() + TAG, 0, 3);
        merken(&d, g, true);
        let vorher = crate::spotify_api::gefragt("/artists/UhrVor/albums");
        let alle = tokio::time::timeout(Duration::from_secs(10), ganz(&http, &keys, &dir, &woher)).await.expect("liest ohne Ende").unwrap();
        assert_eq!((alle.len(), crate::spotify_api::gefragt("/artists/UhrVor/albums") - vorher), (14, 2));
        assert!(lesen(&d).unwrap().alles <= now_secs());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn kept_checked_and_asked_again() {
        let dir = std::env::temp_dir().join(format!("zepobox-kuenstler-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::spotify_api::init(dir.join("sperre.json"), true);
        let keys = Keys { client_id: "0".repeat(32), client_secret: "0".repeat(32), ..Keys::default() };
        let http = reqwest::Client::new();
        let k1 = Woher::Kuenstler("Artist1".into());
        assert!(gemerkt(&dir, &k1).is_none() && gemerkt(&dir, &Woher::Kuenstler("../x".into())).is_none());
        let (erste, zahl, alle_da) = seite_ab(&http, &keys, &dir, "Artist1", 0).await.unwrap();
        assert_eq!((erste.len(), zahl, alle_da), (10, 14, false));
        let (zweite, _, alle_da) = seite_ab(&http, &keys, &dir, "Artist1", 10).await.unwrap();
        assert_eq!((zweite.len(), alle_da), (4, true));
        assert!(gemerkt(&dir, &k1).is_none(), "eine Seite ist nicht die ganze Liste");
        let alle = ganz(&http, &keys, &dir, &k1).await.unwrap();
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
        assert_eq!(ganz(&http, &keys, &dir, &k1).await.unwrap().len(), 14);
        assert_eq!(lesen(&datei(&dir, &k1)).unwrap().alles, vorher, "nicht die ganze Liste geholt");

        // Liste einer älteren Version (Zusammenstellungen nicht gekennzeichnet): für die Kachel gut, für ein Abo nicht
        stelle(&|g| (g.arten, g.gesehen) = (false, now_secs()));
        assert!(!kennt(&dir, "Artist1") && gemerkt(&dir, &k1).is_some());
        assert!(!oeffnen(&http, &keys, &dir, &k1).await.unwrap().arten);
        ganz(&http, &keys, &dir, &k1).await.unwrap();
        let abo = bekannt(&dir, &k1).unwrap();
        assert_eq!((abo.alben.len(), abo.name.as_str(), abo.arten, kennt(&dir, "Artist1")), (14, "Erfundene Bande", true, true));
        let vorher = lesen(&datei(&dir, &k1)).unwrap().alles.min(vorher);
        stelle(&|g| g.alles = vorher);

        // Fehlt eins weiter hinten, passt die Zahl nicht: alles neu
        stelle(&|g| {
            g.alben.retain(|a| a.id != "Artist1Album12");
            (g.gesamt, g.gesehen) = (13, 0);
        });
        assert_eq!(ganz(&http, &keys, &dir, &k1).await.unwrap().len(), 14);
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
        ganz(&http, &keys, &dir, &k1).await.unwrap();
        aus_und_an();
        assert!(lesen(&d1).unwrap().gesehen > vor(60));
        // frisch: keine Anfrage, der Zeitpunkt bleibt
        let eben = vor(1000);
        stelle(&|g| g.gesehen = eben);
        aus_und_an();
        ganz(&http, &keys, &dir, &k1).await.unwrap();
        assert_eq!(lesen(&d1).unwrap().gesehen, eben);
        // Liste einer älteren Version ohne Zeitpunkt: gilt weiter und ist fällig
        let mut alt: Value = serde_json::from_slice(&std::fs::read(&d1).unwrap()).unwrap();
        alt.as_object_mut().unwrap().remove("gesehen").unwrap();
        std::fs::write(&d1, alt.to_string()).unwrap();
        aus_und_an();
        assert_eq!((lesen(&d1).unwrap().gesehen, gemerkt(&dir, &k1).unwrap().len()), (0, 14));
        ganz(&http, &keys, &dir, &k1).await.unwrap();
        assert!(lesen(&d1).unwrap().gesehen > vor(60));
        // Zeitpunkt in der Zukunft (die Uhr ging falsch): fällig, nicht „frisch“
        stelle(&|g| g.gesehen = now_secs() + 30 * TAG);
        aus_und_an();
        ganz(&http, &keys, &dir, &k1).await.unwrap();
        assert!(lesen(&d1).unwrap().gesehen <= now_secs());

        // Fester Suchbegriff: dieselbe Liste, höchstens einmal am Tag
        let s = Woher::Suche("Erfundene Bande".into());
        assert_eq!(ganz(&http, &keys, &dir, &s).await.unwrap().len(), 14);
        assert!(datei(&dir, &s).exists() && gemerkt(&dir, &s).is_some());
        assert_eq!(ganz(&http, &keys, &dir, &Woher::Suche("gibt nichts".into())).await.unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
