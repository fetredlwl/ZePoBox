//! Kopien der Dateien, deren Verlust weh tut: Bibliothek, Spotify-Abos, Spielzeit-Regeln, Einstellungen.
//!
//! Je eine von gestern und eine etwa eine Woche alte (`kopien/`). Genommen wird eine nur, wenn die Datei selbst fehlt oder
//! unlesbar ist (`schaden::pruefen`), nie anstelle gültiger Daten. Die Anmeldung (`auth.json`) hat mit Absicht keine
//! Kopie: Sie brächte abgemeldete Handys und alte Passwörter zurück.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::config::{Config, ParentSettings};
use crate::media::MediaList;
use crate::playtime::Rules;
use crate::schaden::{gueltig, kaputt};
use crate::spotify_sync::SyncSettings;

const GESTERN: &str = "gestern";
const WOCHE: &str = "woche";
/// Ab diesem Alter ersetzt der heutige Stand die Kopie „gestern“ bzw. „gestern“ die Kopie „woche“
const TAG: Duration = Duration::from_secs(20 * 3600);
const SIEBEN_TAGE: Duration = Duration::from_secs(7 * 24 * 3600);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Was {
    Bibliothek,
    Abos,
    Spielzeit,
    Einstellungen,
}

impl Was {
    pub const ALLE: [Was; 4] = [Was::Bibliothek, Was::Abos, Was::Spielzeit, Was::Einstellungen];

    pub fn name(self) -> &'static str {
        match self {
            Was::Bibliothek => "bibliothek",
            Was::Abos => "abos",
            Was::Spielzeit => "spielzeit",
            Was::Einstellungen => "einstellungen",
        }
    }

    pub fn datei(self, c: &Config) -> PathBuf {
        match self {
            Was::Bibliothek => c.media_file(),
            Was::Abos => c.spotify.sync_file.clone(),
            Was::Spielzeit => c.playtime_file(),
            Was::Einstellungen => c.parent_settings_file(),
        }
    }

    /// Warum sich diese Datei nicht lesen lässt (None: in Ordnung oder nicht da)
    pub fn kaputt(self, datei: &Path) -> Option<String> {
        match self {
            Was::Bibliothek => kaputt::<MediaList>(datei, |_| Ok(())),
            Was::Abos => kaputt::<SyncSettings>(datei, |_| Ok(())),
            Was::Spielzeit => kaputt::<Rules>(datei, |r| r.checked().map(drop)),
            Was::Einstellungen => kaputt::<ParentSettings>(datei, |_| Ok(())),
        }
    }

    /// Diese Daten taugen als Kopie
    fn gut(self, b: &[u8]) -> bool {
        match self {
            Was::Bibliothek => gueltig::<MediaList>(b, |_| Ok(())).is_ok(),
            Was::Abos => gueltig::<SyncSettings>(b, |_| Ok(())).is_ok(),
            Was::Spielzeit => gueltig::<Rules>(b, |r| r.checked().map(drop)).is_ok(),
            Was::Einstellungen => gueltig::<ParentSettings>(b, |_| Ok(())).is_ok(),
        }
    }
}

fn ort(c: &Config, was: Was, alter: &str) -> PathBuf {
    c.data_dir.join("kopien").join(format!("{}-{alter}.json", was.name()))
}

/// Wie alt? (die Uhr der Box kann falsch gehen: auch „in der Zukunft“ zählt als alt)
fn alter(datei: &Path) -> Option<Duration> {
    let zeit = std::fs::metadata(datei).ok()?.modified().ok()?;
    Some(SystemTime::now().duration_since(zeit).unwrap_or_else(|e| e.duration()))
}

/// Die neueste brauchbare Kopie
pub fn holen(c: &Config, was: Was) -> Option<Vec<u8>> {
    [GESTERN, WOCHE].iter().find_map(|a| std::fs::read(ort(c, was, a)).ok().filter(|b| was.gut(b)))
}

/// „Zurücksetzen“: auch die Kopien weg
pub fn weg(c: &Config, was: Was) -> std::io::Result<()> {
    for a in [GESTERN, WOCHE] {
        match std::fs::remove_file(ort(c, was, a)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

fn leer(b: &[u8]) -> bool {
    serde_json::from_slice::<MediaList>(b).is_ok_and(|l| l.items.is_empty())
}

fn kopieren(c: &Config, was: Was) -> std::io::Result<()> {
    let (gestern, woche) = (ort(c, was, GESTERN), ort(c, was, WOCHE));
    if alter(&gestern).is_some_and(|a| a < TAG) {
        return Ok(());
    }
    let jetzt = match std::fs::read(was.datei(c)) {
        Ok(b) if was.gut(&b) => b,
        // (fehlt oder ist beschädigt: Die Kopie bleibt, wie sie ist)
        _ => return Ok(()),
    };
    let alt = std::fs::read(&gestern).ok();
    // (eine leere Bibliothek ersetzt nie eine gefüllte Kopie)
    if alt.as_ref() == Some(&jetzt) || (was == Was::Bibliothek && leer(&jetzt) && alt.as_ref().is_some_and(|a| !leer(a))) {
        return Ok(());
    }
    if let Some(ordner) = gestern.parent() {
        std::fs::create_dir_all(ordner)?;
    }
    if alt.is_some_and(|a| was.gut(&a)) && alter(&woche).is_none_or(|a| a >= SIEBEN_TAGE) {
        std::fs::rename(&gestern, &woche)?;
    }
    crate::state::write_private(&gestern, &jetzt)
}

/// Was fällig ist, kopieren (der Aufrufer hält die Sperre der Bibliothek)
pub fn auffrischen(c: &Config) {
    for was in Was::ALLE {
        if let Err(e) = kopieren(c, was) {
            log::warn!("Kopie „{}“ nicht geschrieben: {e}", was.name());
        }
    }
}

/// Läuft die ganze Zeit (die erste Runde erst, wenn die Box in Ruhe hochgefahren ist)
pub async fn laufen(config: Config, media_lock: std::sync::Arc<tokio::sync::Mutex<()>>) {
    let mut warten = Duration::from_secs(180);
    loop {
        tokio::time::sleep(warten).await;
        let sperre = media_lock.clone().lock_owned().await;
        let c = config.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _sperre = sperre;
            auffrischen(&c);
        })
        .await;
        warten = Duration::from_secs(6 * 3600);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bibliothek(titel: &str) -> String {
        format!(r#"{{"items":[{{"id":"a","artist":"","title":"{titel}","category":"other","cover":"","source":{{"kind":"radio","stream":"https://radio.example/1"}}}}]}}"#)
    }

    fn aelter(datei: &Path, um: Duration) {
        std::fs::File::options().write(true).open(datei).unwrap().set_modified(SystemTime::now() - um).unwrap();
    }

    #[test]
    fn gestern_und_vor_einer_woche() {
        let dir = std::env::temp_dir().join(format!("zepobox-kopien-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let c = Config { data_dir: dir.clone(), media_file: None, ..Config::default() };
        let b = Was::Bibliothek;
        let (gestern, woche) = (ort(&c, b, GESTERN), ort(&c, b, WOCHE));
        let ist = |f: &Path| std::fs::read_to_string(f).unwrap_or_default();
        auffrischen(&c);
        assert!(holen(&c, b).is_none(), "neue Box: nichts zu kopieren");
        std::fs::write(c.media_file(), bibliothek("eins")).unwrap();
        auffrischen(&c);
        std::fs::write(c.media_file(), bibliothek("zwei")).unwrap();
        auffrischen(&c);
        assert_eq!(ist(&gestern), bibliothek("eins"), "höchstens einmal am Tag");
        aelter(&gestern, TAG);
        auffrischen(&c);
        assert_eq!((ist(&gestern), ist(&woche)), (bibliothek("zwei"), bibliothek("eins")));
        std::fs::write(c.media_file(), bibliothek("drei")).unwrap();
        aelter(&gestern, TAG);
        auffrischen(&c);
        assert_eq!((ist(&gestern), ist(&woche)), (bibliothek("drei"), bibliothek("eins")), "die alte bleibt eine Woche");
        // beschädigt, weg oder leer: Die Kopie bleibt
        for inhalt in [Some(r#"{"items":[{"#), Some(r#"{"items":[]}"#), None] {
            match inhalt {
                Some(i) => std::fs::write(c.media_file(), i).unwrap(),
                None => std::fs::remove_file(c.media_file()).unwrap(),
            }
            aelter(&gestern, TAG);
            auffrischen(&c);
            assert_eq!(ist(&gestern), bibliothek("drei"), "{inhalt:?}");
        }
        // die neuere Kopie ist selbst beschädigt: dann die ältere
        std::fs::write(&gestern, "{").unwrap();
        assert_eq!(holen(&c, b).unwrap(), bibliothek("eins").into_bytes());
        weg(&c, b).unwrap();
        assert!(holen(&c, b).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
