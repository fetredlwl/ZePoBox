//! Beschädigte Dateien der Box (SD-Karte): Hörstände, Spielzeit-Regeln, Einstellungen.
//!
//! Lässt sich eine davon beim Start nicht lesen, beginnt die Box damit neu, wie bisher. Die alte kommt aber zur Seite
//! (`…-unlesbar.json`), sonst überschriebe das nächste Speichern, was sich vielleicht noch retten lässt. Und die Eltern
//! erfahren es: Ohne die Spielzeit-Regeln gilt keine Begrenzung mehr. Der Hinweis bleibt, bis sie ihn angetippt haben.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::de::DeserializeOwned;

use crate::config::{Config, ParentSettings};
use crate::history::History;
use crate::playtime::Rules;
use crate::state::State;

/// Nur einer zur Zeit ändert die Liste
static LISTE: Mutex<()> = Mutex::new(());

fn liste(config: &Config) -> PathBuf {
    config.data_dir.join("schaden.json")
}

/// Was beschädigt war und die Eltern noch nicht gesehen haben („spielzeit“, „einstellungen“, „hoerstaende“)
pub fn offen(config: &Config) -> Vec<String> {
    std::fs::read(liste(config)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn merken(config: &Config, was: &[String]) -> std::io::Result<()> {
    if was.is_empty() {
        return match std::fs::remove_file(liste(config)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    crate::state::write_atomic(&liste(config), &serde_json::to_vec(was).map_err(std::io::Error::other)?)
}

/// Die Eltern haben den Hinweis angetippt
pub fn gesehen(config: &Config, was: &str) -> std::io::Result<()> {
    let _einer = LISTE.lock().unwrap_or_else(|e| e.into_inner());
    let mut alle = offen(config);
    let vorher = alle.len();
    alle.retain(|x| x != was);
    if alle.len() == vorher { Ok(()) } else { merken(config, &alle) }
}

/// Beim Start, bevor jemand die Dateien liest oder schreibt
pub fn pruefen(config: &Config) {
    let _einer = LISTE.lock().unwrap_or_else(|e| e.into_inner());
    let mut alle = offen(config);
    let vorher = alle.len();
    for (was, datei, grund) in [
        ("spielzeit", config.playtime_file(), kaputt::<Rules>(&config.playtime_file(), |r| r.checked().map(drop))),
        ("einstellungen", config.parent_settings_file(), kaputt::<ParentSettings>(&config.parent_settings_file(), |_| Ok(()))),
        ("verlauf", config.history_file(), kaputt::<History>(&config.history_file(), |_| Ok(()))),
        ("hoerstaende", config.state_file(), kaputt::<State>(&config.state_file(), |_| Ok(()))),
    ] {
        let Some(grund) = grund else { continue };
        log::error!("{} unlesbar ({grund}), beginne neu", datei.display());
        beiseite(&datei);
        // (der Hör-Verlauf ist kein Verlust, den die Eltern beheben könnten: Protokoll genügt)
        if was != "verlauf" && !alle.iter().any(|x| x == was) {
            alle.push(was.into());
        }
    }
    if alle.len() > vorher
        && let Err(e) = merken(config, &alle)
    {
        log::warn!("Hinweis auf beschädigte Dateien nicht gemerkt: {e}");
    }
}

/// Eine unlesbare Datei zur Seite legen (immer unter demselben Namen: Es sammelt sich nichts an)
pub fn beiseite(datei: &Path) {
    let ziel = datei.with_file_name(format!("{}-unlesbar.json", datei.file_stem().unwrap_or_default().to_string_lossy()));
    match std::fs::rename(datei, &ziel) {
        Ok(()) => log::warn!("… die alte liegt als {}", ziel.display()),
        Err(e) => log::warn!("… nicht zur Seite gelegt: {e}"),
    }
}

/// Warum sich die Datei nicht lesen lässt (None: in Ordnung oder nicht da)
fn kaputt<T: DeserializeOwned>(datei: &Path, gilt: impl Fn(T) -> Result<(), String>) -> Option<String> {
    let lesen = || std::fs::read(datei);
    // (ein einzelner Lesefehler der Karte ist noch kein Schaden)
    let inhalt = match lesen().or_else(|_| lesen()) {
        Ok(b) => b,
        Err(e) => return (e.kind() != std::io::ErrorKind::NotFound).then(|| e.to_string()),
    };
    match serde_json::from_slice::<T>(&inhalt) {
        Ok(t) => gilt(t).err(),
        Err(e) => Some(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Abgeschnitten, falsche Art, leer, kein Text: Die Box beginnt neu, die alte Datei bleibt erhalten, auch wenn danach
    /// gespeichert wird, und die Eltern erfahren es genau einmal
    #[test]
    fn beschaedigte_dateien_kommen_zur_seite() {
        let dir = std::env::temp_dir().join(format!("zepobox-schaden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = Config { data_dir: dir.clone(), ..Config::default() };
        pruefen(&config);
        assert!(offen(&config).is_empty(), "neue Box: kein Schaden");
        let dateien = [("spielzeit", config.playtime_file()), ("einstellungen", config.parent_settings_file()), ("hoerstaende", config.state_file()), ("verlauf", config.history_file())];
        for inhalt in [&br#"{"resume":{"k1":{"tra"#[..], b"[1,2", b"\"viel\"", b"", b"\xff\xfe"] {
            for (_, datei) in &dateien {
                std::fs::write(datei, inhalt).unwrap();
            }
            pruefen(&config);
            assert_eq!(offen(&config), ["spielzeit", "einstellungen", "hoerstaende"]);
            for (was, datei) in &dateien {
                assert!(!datei.exists(), "{was}");
                let beiseite = datei.with_file_name(format!("{}-unlesbar.json", datei.file_stem().unwrap().to_str().unwrap()));
                std::fs::write(datei, "{}").unwrap();
                assert_eq!(std::fs::read(beiseite).unwrap(), inhalt, "{was}");
            }
        }
        // (bleibt über das Ausschalten hinaus, bis es gesehen ist)
        pruefen(&config);
        assert_eq!(offen(&config).len(), 3);
        gesehen(&config, "spielzeit").unwrap();
        gesehen(&config, "gibt es nicht").unwrap();
        assert_eq!(offen(&config), ["einstellungen", "hoerstaende"]);
        gesehen(&config, "einstellungen").unwrap();
        gesehen(&config, "hoerstaende").unwrap();
        assert!(offen(&config).is_empty() && !liste(&config).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Gute Dateien bleiben, wo sie sind, und gelten weiter
    #[test]
    fn gute_dateien_bleiben() {
        let dir = std::env::temp_dir().join(format!("zepobox-schaden-gut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = Config { data_dir: dir.clone(), ..Config::default() };
        let mut regeln = Rules::default();
        regeln.limit.minutes[2] = 45;
        std::fs::write(config.playtime_file(), serde_json::to_vec(&regeln).unwrap()).unwrap();
        std::fs::write(config.parent_settings_file(), r#"{"volume_max":33}"#).unwrap();
        std::fs::write(config.state_file(), r#"{"volume":12}"#).unwrap();
        pruefen(&config);
        assert!(offen(&config).is_empty());
        assert_eq!(Rules::load(&config.playtime_file()).limit.minutes[2], 45);
        assert_eq!(State::load(&config.state_file()).volume, Some(12));
        let mut c = config.clone();
        c.apply_parent_settings();
        assert_eq!(c.volume.max, 33);
        let _ = std::fs::remove_dir_all(dir);
    }
}
