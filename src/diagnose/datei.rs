//! Ablage der Diagnose auf der Box: eine Datei je Tag (`tag-0.jsonl` = heute … `tag-6.jsonl`), danach gelöscht.
//!
//! In den Dateien steht kein Datum. Welcher Tag gerade läuft, merkt sich nur `stand.json` auf der Box
//! (verlässt sie nie).

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::ereignis::{Ereignis, Inhalt, Stillstand, Zeile};

pub const TAGE: usize = 7;
/// Größte Datei je Tag; darüber werden nur noch Befunde gespeichert
pub const MAX_TAG: u64 = 200 * 1024;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stand {
    pub lauf: u32,
    /// Heutiger Tag (nur zum Weiterschalten der Dateien)
    pub datum: String,
    /// Zeitpunkt des Update-Ergebnisses, das schon aufgezeichnet ist (bleibt auf der Box)
    pub update: u64,
}

pub struct Ablage {
    pub dir: PathBuf,
}

impl Ablage {
    pub fn new(dir: PathBuf) -> Ablage {
        let _ = std::fs::create_dir_all(&dir);
        Ablage { dir }
    }

    pub fn tag(&self, n: usize) -> PathBuf {
        self.dir.join(format!("tag-{n}.jsonl"))
    }

    pub fn marke(&self) -> PathBuf {
        self.dir.join("laeuft")
    }

    /// Gibt es nur, während die Oberfläche oder der Kern steht
    fn stillstand_datei(&self) -> PathBuf {
        self.dir.join("steht")
    }

    /// Merken, was gerade steht (None: alles lebt wieder). Bis auf die Karte: Gleich zieht vielleicht jemand den Stecker
    pub fn stillstand_merken(&self, lauf: u32, was: Option<Stillstand>) {
        let Some(was) = was else {
            let _ = std::fs::remove_file(self.stillstand_datei());
            return;
        };
        let schreiben = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(self.stillstand_datei())?;
            f.write_all(&serde_json::to_vec(&(lauf, was))?)?;
            f.sync_all()
        };
        if let Err(e) = schreiben() {
            log::debug!("Stillstand merken: {e}");
        }
    }

    /// Ging die Box im Lauf `lauf` aus, während etwas stand? (danach vergessen)
    pub fn stillstand_holen(&self, lauf: u32) -> Option<Stillstand> {
        let text = std::fs::read(self.stillstand_datei()).ok()?;
        let _ = std::fs::remove_file(self.stillstand_datei());
        // (ein anderer Lauf: Dazwischen lief eine Version, die das nicht kennt)
        serde_json::from_slice::<(u32, Stillstand)>(&text).ok().filter(|(n, _)| *n == lauf).map(|(_, was)| was)
    }

    pub fn stand(&self) -> Stand {
        std::fs::read_to_string(self.dir.join("stand.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn stand_speichern(&self, s: &Stand) {
        let _ = std::fs::write(self.dir.join("stand.json"), serde_json::to_vec(s).unwrap_or_default());
    }

    /// Ist seit dem letzten Schreiben ein neuer Tag? Dann Dateien weiterschalten. Ergebnis: true = neuer Tag
    pub fn neuer_tag(&self, heute: &str) -> bool {
        let mut s = self.stand();
        if s.datum == heute {
            return false;
        }
        let erstes_mal = s.datum.is_empty();
        if !erstes_mal {
            let _ = std::fs::remove_file(self.tag(TAGE - 1));
            for n in (0..TAGE - 1).rev() {
                let _ = std::fs::rename(self.tag(n), self.tag(n + 1));
            }
        }
        s.datum = heute.to_string();
        self.stand_speichern(&s);
        !erstes_mal
    }

    /// Zeilen an die Datei von heute hängen. Ergebnis: so viele wurden wegen der Größe verworfen
    pub fn anhaengen(&self, zeilen: &[Zeile]) -> std::io::Result<u32> {
        self.anhaengen_an(0, zeilen)
    }

    /// Zeilen an die Datei von Tag `n` hängen (0 = heute)
    pub fn anhaengen_an(&self, n: usize, zeilen: &[Zeile]) -> std::io::Result<u32> {
        if zeilen.is_empty() {
            return Ok(0);
        }
        let pfad = self.tag(n);
        let groesse = std::fs::metadata(&pfad).map(|m| m.len()).unwrap_or(0);
        let mut text = String::new();
        let mut verworfen = 0;
        for z in zeilen {
            let wichtig = matches!(z.inhalt, Inhalt::Kopf(_) | Inhalt::Befund(_) | Inhalt::Zaehler(_) | Inhalt::Leistung(_) | Inhalt::Ereignis(Ereignis::Test { .. } | Ereignis::TestTon { .. } | Ereignis::SoloistMisst { .. } | Ereignis::TestRunde { .. } | Ereignis::UiSteht { .. } | Ereignis::KernSteht | Ereignis::ImStillstandAus { .. }));
            let Ok(zeile) = serde_json::to_string(z) else { continue };
            if !wichtig && groesse + text.len() as u64 + zeile.len() as u64 > MAX_TAG {
                verworfen += 1;
                continue;
            }
            text.push_str(&zeile);
            text.push('\n');
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&pfad)?;
        f.write_all(text.as_bytes())?;
        f.sync_data()?;
        Ok(verworfen)
    }

    /// Inhalt eines Tages (leer, wenn es ihn nicht gibt)
    pub fn lesen(&self, n: usize) -> String {
        std::fs::read_to_string(self.tag(n)).unwrap_or_default()
    }

    /// Alle Tage, ältester zuerst (zum Herunterladen)
    pub fn alles(&self) -> String {
        (0..TAGE).rev().map(|n| self.lesen(n)).collect()
    }

    /// Alles löschen (Zurücksetzen der Box)
    #[allow(dead_code)]
    pub fn loeschen(&self) {
        for n in 0..TAGE {
            let _ = std::fs::remove_file(self.tag(n));
        }
    }
}

/// Zeilen einer Datei lesen; unlesbare Zeilen werden übersprungen
pub fn zeilen(text: &str) -> Vec<Zeile> {
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// Nur Dateinamen-Stamm prüfen (für die Ablage der Sendungen)
pub fn ist_bericht(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "jsonl")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnose::ereignis::Zaehler;

    #[test]
    fn stillstand_ueberlebt_den_neustart_und_gilt_einmal() {
        let dir = std::env::temp_dir().join(format!("zepobox-steht-{}", crate::auth::random_token()));
        let a = Ablage::new(dir.clone());
        assert_eq!(a.stillstand_holen(7), None);
        a.stillstand_merken(7, Some(Stillstand::Display));
        let nach_dem_start = Ablage::new(dir.clone());
        assert_eq!(nach_dem_start.stillstand_holen(7), Some(Stillstand::Display));
        assert_eq!(nach_dem_start.stillstand_holen(7), None, "nur einmal");
        a.stillstand_merken(7, Some(Stillstand::Kern));
        a.stillstand_merken(7, None);
        assert_eq!(a.stillstand_holen(7), None, "lebte wieder, bevor die Box ausging");
        a.stillstand_merken(7, Some(Stillstand::Kern));
        assert_eq!(a.stillstand_holen(9), None, "stammt aus einem früheren Lauf");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tage_weiterschalten_und_grenze() {
        let dir = std::env::temp_dir().join(format!("zepobox-diag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = Ablage::new(dir.clone());
        assert!(!a.neuer_tag("2026-12-20"), "erstes Mal: nichts weiterschalten");
        a.anhaengen(&[Zeile { lauf: 1, t: 0, inhalt: Inhalt::Ereignis(Ereignis::SoloistStart) }]).unwrap();
        assert!(!a.neuer_tag("2026-12-20"));
        assert!(a.neuer_tag("2026-12-21"));
        assert!(a.lesen(0).is_empty());
        assert!(a.lesen(1).contains("SOLOIST_START"));
        // Größe: Ereignisse werden verworfen, Zähler nicht
        let viele: Vec<Zeile> = (0..10_000).map(|t| Zeile { lauf: 1, t, inhalt: Inhalt::Ereignis(Ereignis::SoloistStart) }).collect();
        let verworfen = a.anhaengen(&viele).unwrap();
        assert!(verworfen > 0);
        a.anhaengen(&[Zeile { lauf: 1, t: 1, inhalt: Inhalt::Zaehler(Zaehler { verworfen, ..Zaehler::default() }) }]).unwrap();
        assert!(a.lesen(0).contains("\"art\":\"zaehler\""));
        assert!(std::fs::metadata(a.tag(0)).unwrap().len() < MAX_TAG + 1024);
        let _ = std::fs::remove_dir_all(dir);
    }
}
