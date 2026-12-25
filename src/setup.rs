//! Einrichtung einer neuen Box: der Assistent am Display (Willkommen, WLAN, Name, Update, Handy, Fertig) und
//! sein Gegenstück in der Eltern-App (Spotify, Inhalte, Passwort).
//!
//! „Neu“ heißt: `setup.json` fehlt und die Box hat noch nie etwas gespeichert (keine Anmeldung, kein
//! Spotify-Schlüssel, keine Weiterhören-Stellen). Eine Box, die schon vor dem Assistenten lief, gilt nach einem
//! Update als eingerichtet und zeigt ihn nie.
//!
//! Der Schritt wird gespeichert, damit es nach einem Neustart (Update, neuer Name, Strom weg) an derselben
//! Stelle weitergeht.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::state;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    #[default]
    Welcome,
    Wifi,
    Name,
    Update,
    Phone,
    Done,
}

impl Step {
    /// Nummer für die Oberfläche (setup-step)
    pub fn index(self) -> i32 {
        self as i32
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    /// Eingerichtet: der Assistent zeigt sich nicht mehr
    pub done: bool,
    pub step: Step,
}

impl Setup {
    pub fn file(config: &Config) -> PathBuf {
        config.data_dir.join("setup.json")
    }

    /// Liest den Stand; fehlt er, entscheidet `looks_used`, ob die Box neu ist
    pub fn load(config: &Config) -> Setup {
        let path = Setup::file(config);
        if std::env::var_os("ZEPOBOX_EINRICHTEN").is_some() {
            log::info!("Einrichtung erzwungen (ZEPOBOX_EINRICHTEN)");
            return Setup::default();
        }
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                // (kaputte Datei: lieber nicht noch einmal einrichten lassen)
                log::warn!("{}: {e}", path.display());
                Setup { done: true, step: Step::Done }
            }),
            Err(_) if looks_used(config) => {
                let s = Setup { done: true, step: Step::Done };
                s.save(config);
                s
            }
            Err(_) => Setup::default(),
        }
    }

    pub fn save(&self, config: &Config) {
        let data = serde_json::to_vec_pretty(self).unwrap_or_default();
        if let Err(e) = state::write_atomic(&Setup::file(config), &data) {
            log::warn!("setup.json: {e}");
        }
    }
}

/// Hat die Box schon gelebt? (lief vor dem Assistenten)
fn looks_used(config: &Config) -> bool {
    // (…-unlesbar.json: beschädigt, gerade zur Seite gelegt)
    [config.auth_file(), config.state_file(), config.data_dir.join("state-unlesbar.json"), config.data_dir.join("auth-unlesbar.json"), config.spotify.api_key_file.clone()].iter().any(|p| p.exists())
}

/// Ein Name für die Box: 1–30 Zeichen, keine Steuerzeichen; Leerzeichen am Rand weg
pub fn clean_name(name: &str) -> Option<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let ok = !name.is_empty() && name.chars().count() <= 30 && !name.chars().any(char::is_control) && !name.contains(['"', '\\', '<', '>']);
    ok.then_some(name)
}

/// Die Platzhalter aus `media.example.json` („beispiel-…“) spielen nichts: auf einer neuen Box weg damit
pub fn drop_examples(path: &Path) {
    let Ok(text) = std::fs::read_to_string(path) else { return };
    let Ok(list) = serde_json::from_str::<crate::media::MediaList>(&text) else { return };
    if list.items.is_empty() || !list.items.iter().all(|i| i.id.starts_with("beispiel-")) {
        return;
    }
    let empty = crate::media::MediaList::default();
    match state::write_atomic(path, &serde_json::to_vec_pretty(&empty).unwrap_or_default()) {
        Ok(()) => log::info!("Beispiel-Kacheln entfernt (neue Box)"),
        Err(e) => log::warn!("{}: {e}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_for_display_and_web() {
        assert_eq!(Step::Phone.index(), 4);
        assert_eq!(serde_json::to_value(Step::Welcome).unwrap(), "welcome");
    }

    #[test]
    fn names() {
        assert_eq!(clean_name("  Meine   Box "), Some("Meine Box".into()));
        assert_eq!(clean_name("Hörbox für Lea"), Some("Hörbox für Lea".into()));
        assert_eq!(clean_name("Große Straßenmusik"), Some("Große Straßenmusik".into()));
        assert_eq!(clean_name("   "), None);
        assert_eq!(clean_name(&"x".repeat(31)), None);
        assert_eq!(clean_name("a\"b"), None);
    }

    #[test]
    fn new_or_used() {
        let dir = std::env::temp_dir().join(format!("zepobox-setup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut config = Config { data_dir: dir.clone(), ..Config::default() };
        config.spotify.api_key_file = dir.join("soloist.key");
        // ganz neu
        assert!(!Setup::load(&config).done);
        // gespeicherter Schritt bleibt
        Setup { done: false, step: Step::Name }.save(&config);
        assert_eq!(Setup::load(&config).step, Step::Name);
        // eine Box, die schon lief (ohne setup.json): eingerichtet
        std::fs::remove_file(Setup::file(&config)).unwrap();
        std::fs::write(dir.join("auth.json"), "{}").unwrap();
        assert!(Setup::load(&config).done);
        assert!(Setup::file(&config).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn examples_go_away() {
        let dir = std::env::temp_dir().join(format!("zepobox-beispiel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("media.json");
        std::fs::copy("packaging/media.example.json", &path).unwrap();
        drop_examples(&path);
        let list: crate::media::MediaList = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(list.items.is_empty());
        // eigene Kacheln bleiben
        std::fs::copy("fixtures/media.json", &path).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        drop_examples(&path);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
