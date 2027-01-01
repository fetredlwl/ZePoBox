//! Was die Box sich merkt: Lautstärke und wo jede Kachel weiterläuft (`state.json`).
//!
//! Geschrieben wird immer erst in eine Nebendatei, die dann umbenannt wird: ein Stromausfall
//! hinterlässt die alte oder die neue Datei, nie eine halbe.

use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Weiterhören je Kachel (Nummer der Kachel)
    pub resume: HashMap<String, Resume>,
    /// Podcasts: wie weit jede Folge gehört ist (Schlüssel: `State::episode_key`)
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub episodes: HashMap<String, EpisodeMark>,
    /// Podcasts: seit wann die Box sie kennt (Nummer der Kachel → Sekunden seit 1970); ältere Folgen sind nie „neu“
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub shows_since: HashMap<String, u64>,
    /// Lautstärke vor dem Ausschalten (nur, wenn die Eltern keinen festen Startwert wollen)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
}

/// Hörstand einer Folge
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct EpisodeMark {
    #[serde(rename = "pos")]
    pub position_ms: u64,
    #[serde(rename = "len")]
    pub duration_ms: u64,
    pub done: bool,
    #[serde(rename = "at")]
    pub updated: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Resume {
    /// Spotify: Nummer des Titels im Album / in der Playlist (0 = der erste)
    pub track: u32,
    /// … und welches Lied das war (Name, Spotifys Kennung): Die Playlist kann sich ändern. Fehlt bei älteren Ständen
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lied: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kennung: String,
    /// Podcast / ARD: welche Folge
    pub episode: Option<String>,
    /// … und so viel von ihr, dass „Weiterhören“ sie ohne den Feed spielen kann
    #[serde(skip_serializing_if = "String::is_empty")]
    pub episode_title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub episode_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub episode_image: String,
    /// Länge der Folge (für den Balken unter dem Cover), 0 = unbekannt
    #[serde(skip_serializing_if = "is_zero")]
    pub duration_ms: u64,
    /// Stelle im Titel bzw. in der Folge
    pub position_ms: u64,
    /// Wann zuletzt gehört (Sekunden seit 1970)
    pub updated: u64,
}

impl State {
    pub fn load(path: &Path) -> State {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                log::warn!("{} unlesbar ({e}), beginne leer", path.display());
                State::default()
            }),
            Err(_) => State::default(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        write_atomic(path, &text)
    }

    /// Hörstände aus einem Backup: Die gemerkte Adresse einer Folge geht an den Abspieler, also nur Internet-Adressen
    /// (am PC auch die Beispiele). Der Hörstand selbst bleibt: Die Folge kommt dann aus dem Feed.
    pub fn nur_internet(mut self, allow_local: bool) -> State {
        let gut = |a: &str| crate::web::is_web_url(a) || (allow_local && crate::web::is_local_example(a));
        for r in self.resume.values_mut() {
            for a in [&mut r.episode_url, &mut r.episode_image] {
                if !gut(a) {
                    a.clear();
                }
            }
        }
        self
    }

    /// Kurzer Schlüssel einer Folge (die Kennungen der Feeds sind oft lange Adressen)
    pub fn episode_key(item: &str, episode: &str) -> String {
        format!("{:016x}", crate::episodes::fnv1a(&format!("{item}\n{episode}")))
    }

    pub fn set_resume(&mut self, item: &str, mut resume: Resume) {
        resume.updated = now_secs();
        self.resume.insert(item.to_string(), resume);
    }
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Schreibt neben die Datei, sichert auf die Karte und benennt dann um
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    write_with_mode(path, data, 0o644)
}

/// Wie `write_atomic`, aber nur für den Benutzer der Box lesbar (Schlüssel, Passwort-Hash)
pub fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    write_with_mode(path, data, 0o600)
}

fn write_with_mode(path: &Path, data: &[u8], mode: u32) -> std::io::Result<()> {
    // Leer ist nie ein gültiges JSON: So endet ein `to_vec(…).unwrap_or_default()`, dessen Umwandlung scheitert. Dann
    // lieber die alte Datei behalten als Bibliothek oder Einstellungen durch eine leere ersetzen
    if data.is_empty() && path.extension().is_some_and(|e| e == "json") {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "leer: nicht geschrieben"));
    }
    let seit = std::time::Instant::now();
    let r = write_inner(path, data, mode);
    crate::diagnose::geschrieben(path, seit.elapsed());
    if r.is_err() {
        crate::diagnose::sd_fehler(path);
    }
    r
}

/// Zwischendateien, die gerade geschrieben werden
static SCHREIBT: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
static FERTIG: Condvar = Condvar::new();

/// Wer dieselbe Datei schreiben will, wartet, bis der Vorige fertig ist (andere Dateien hält das nicht auf)
struct Reserviert<'a>(&'a Path);

impl<'a> Reserviert<'a> {
    fn neu(tmp: &'a Path) -> Self {
        let mut belegt = SCHREIBT.lock().unwrap_or_else(|e| e.into_inner());
        while belegt.contains(tmp) {
            belegt = FERTIG.wait(belegt).unwrap_or_else(|e| e.into_inner());
        }
        belegt.insert(tmp.to_path_buf());
        Self(tmp)
    }
}

impl Drop for Reserviert<'_> {
    fn drop(&mut self) {
        SCHREIBT.lock().unwrap_or_else(|e| e.into_inner()).remove(self.0);
        FERTIG.notify_all();
    }
}

fn write_inner(path: &Path, data: &[u8], _mode: u32) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("neu");
    let _reserviert = Reserviert::neu(&tmp);
    let _ = std::fs::remove_file(&tmp);
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, _mode);
        let mut file = options.open(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    #[cfg(unix)]
    if let Some(dir) = path.parent()
        && let Ok(d) = std::fs::File::open(dir)
    {
        let _ = d.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let dir = std::env::temp_dir().join(format!("zepobox-test-{}", std::process::id()));
        let path = dir.join("state.json");
        let mut state = State::default();
        state.set_resume("k1", Resume { track: 3, position_ms: 61_000, ..Resume::default() });
        state.save(&path).unwrap();
        let back = State::load(&path);
        assert_eq!(back.resume["k1"].track, 3);
        assert_eq!(back.resume["k1"].position_ms, 61_000);
        assert!(back.resume["k1"].updated > 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Eine gescheiterte Umwandlung (leere Bytes) ersetzt nie eine vorhandene Liste
    #[test]
    fn leeres_json_wird_nicht_geschrieben() {
        let dir = std::env::temp_dir().join(format!("zepobox-leer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("media.json");
        write_atomic(&path, br#"{"items":[]}"#).unwrap();
        assert!(write_atomic(&path, b"").is_err() && write_private(&path, b"").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), br#"{"items":[]}"#);
        // (andere Dateien dürfen leer sein)
        write_atomic(&dir.join("notiz.txt"), b"").unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Bericht vom 24.12.2026: „Speicherkarte: Schreiben ging nicht“. Schreiben zwei Teile der Box zugleich dieselbe Datei,
    /// nahmen sie sich gegenseitig die Zwischendatei weg, und eine Änderung ging verloren
    #[test]
    fn gleichzeitig_schreiben_geht_immer() {
        let dir = std::env::temp_dir().join(format!("zepobox-gleichzeitig-{}", std::process::id()));
        let path = dir.join("liste.json");
        let fehler: usize = std::thread::scope(|s| {
            let teile: Vec<_> = (0..4).map(|n| (n, path.clone())).collect();
            let teile: Vec<_> = teile
                .into_iter()
                .map(|(n, path)| s.spawn(move || (0..15).filter(|_| write_atomic(&path, format!("[{n}]").as_bytes()).is_err()).count()))
                .collect();
            teile.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert_eq!(fehler, 0);
        assert_eq!(std::fs::read(&path).unwrap().len(), 3, "eine ganze Fassung, keine Mischung");
        assert!(!path.with_extension("neu").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
