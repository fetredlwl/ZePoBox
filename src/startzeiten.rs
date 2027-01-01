//! Wie lange dauert es vom Einschalten, bis die Box voll nutzbar ist? Einmal je Hochfahren, für die Diagnose: nur
//! Millisekunden seit dem Start des Systems (nicht nach der Uhr, die kurz nach dem Einschalten falsch geht).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use crate::diagnose::ereignis::{Ereignis, Quelle};

#[derive(Debug, Clone, Copy)]
pub enum Marke {
    Programm,
    Fenster,
    Bild,
    Ton,
    Spotify,
    SoloistStart,
    SoloistDa,
}

/// So lange nach dem Programmstart wartet die Box auf alles
const WARTEN_MS: u64 = 120_000;
/// Begann das Programm später, ist nur das Programm neu gestartet, nicht das System
const HOCHFAHREN_MS: u64 = 180_000;

struct Zeiten {
    marken: [AtomicU64; 7],
    /// Das letzte Antippen, und ob das erste Lied schon gemeldet ist
    tipp: AtomicU64,
    lied: AtomicBool,
    fertig: AtomicBool,
}

static ZEITEN: Zeiten = Zeiten::neu();

impl Zeiten {
    const fn neu() -> Zeiten {
        Zeiten { marken: [const { AtomicU64::new(0) }; 7], tipp: AtomicU64::new(0), lied: AtomicBool::new(false), fertig: AtomicBool::new(false) }
    }

    /// Nur das erste Mal zählt
    fn setzen(&self, m: Marke, ms: u64) {
        let _ = self.marken[m as usize].compare_exchange(0, ms.max(1), Relaxed, Relaxed);
    }

    fn offen(&self, m: Marke) -> bool {
        !self.fertig.load(Relaxed) && self.marken[m as usize].load(Relaxed) == 0
    }

    /// Die Meldung, sobald alles da ist oder die Zeit um; danach nie wieder
    fn melden(&self, jetzt: u64) -> Option<Ereignis> {
        let zeit = |m: Marke| Some(self.marken[m as usize].load(Relaxed)).filter(|t| *t > 0);
        let programm = zeit(Marke::Programm).filter(|_| !self.fertig.load(Relaxed))?;
        let [fenster, bild, ton, spotify] = [Marke::Fenster, Marke::Bild, Marke::Ton, Marke::Spotify].map(zeit);
        let alles = [fenster, bild, ton, spotify].into_iter().collect::<Option<Vec<u64>>>().and_then(|v| v.into_iter().max());
        if alles.is_none() && jetzt < programm + WARTEN_MS {
            return None;
        }
        self.fertig.store(true, Relaxed);
        let [soloist_start, soloist_da] = [Marke::SoloistStart, Marke::SoloistDa].map(zeit);
        (programm < HOCHFAHREN_MS).then_some(Ereignis::StartZeiten { programm, fenster, bild, ton, spotify, alles, soloist_start, soloist_da })
    }

    /// Läuft zum ersten Mal ein Lied? Zählt nur, wenn das Programm beim Hochfahren begann
    fn lied(&self, jetzt: u64, quelle: Option<Quelle>) -> Option<Ereignis> {
        let programm = self.marken[Marke::Programm as usize].load(Relaxed);
        if programm == 0 || programm >= HOCHFAHREN_MS || self.lied.swap(true, Relaxed) {
            return None;
        }
        let nach_tipp = Some(self.tipp.load(Relaxed)).filter(|t| *t > 0).map(|t| jetzt.saturating_sub(t));
        Some(Ereignis::ErstesLied { seit_start: jetzt, nach_tipp, quelle })
    }
}

fn seit_dem_einschalten() -> Option<u64> {
    let s: f64 = std::fs::read_to_string("/proc/uptime").ok()?.split_whitespace().next()?.parse().ok()?;
    Some((s * 1000.0) as u64)
}

pub fn marke(m: Marke) {
    if ZEITEN.offen(m)
        && let Some(ms) = seit_dem_einschalten()
    {
        ZEITEN.setzen(m, ms);
    }
}

/// Am Display wurde etwas zum Abspielen angetippt
pub fn tipp() {
    if !ZEITEN.lied.load(Relaxed)
        && let Some(ms) = seit_dem_einschalten()
    {
        ZEITEN.tipp.store(ms.max(1), Relaxed);
    }
}

pub fn spielt(quelle: Option<Quelle>) {
    if !ZEITEN.lied.load(Relaxed)
        && let Some(e) = seit_dem_einschalten().and_then(|t| ZEITEN.lied(t, quelle))
    {
        log::info!("Erstes Lied: {e:?}");
        crate::diagnose::ereignis(e);
    }
}

/// `systemctl show` gibt Mikrosekunden seit dem Start des Kernels; 0 heißt: (noch) nicht so weit
fn millis(text: &str, schluessel: &str) -> Option<u64> {
    let wert: u64 = text.lines().find_map(|z| z.strip_prefix(schluessel)?.strip_prefix('=')?.trim().parse().ok())?;
    Some(wert / 1000).filter(|ms| *ms > 0)
}

/// `manager`: Zeiten des Systems; `dienste`: je Dienst ein Absatz mit Name und Zeit
fn vor_dem_programm(manager: &str, dienste: &str) -> Option<Ereignis> {
    let dienst = |name: &str| {
        let absatz = dienste.split("\n\n").find(|a| a.lines().any(|z| z.strip_prefix("Id=").is_some_and(|id| id.starts_with(name))))?;
        millis(absatz, "ActiveEnterTimestampMonotonic")
    };
    let e = Ereignis::VorDemProgramm {
        initrd: millis(manager, "InitRDTimestampMonotonic"),
        kern: millis(manager, "UserspaceTimestampMonotonic"),
        netzwerk: dienst("NetworkManager"),
        online: dienst("network-online"),
        nutzer: dienst("user@"),
        dienst: dienst("zepobox."),
        cloud: dienst("cloud-final"),
    };
    let nichts = Ereignis::VorDemProgramm { initrd: None, kern: None, netzwerk: None, online: None, nutzer: None, dienst: None, cloud: None };
    (e != nichts).then_some(e)
}

/// Im Hintergrund und mit Zeitgrenze: Fehlt ein Wert, fehlt nur das Feld
fn system_fragen() {
    std::thread::spawn(|| {
        let show = |args: &[&str]| {
            let out = std::process::Command::new("timeout").args(["10", "systemctl", "show"]).args(args).output();
            out.ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
        };
        // SAFETY: getuid hat keine Voraussetzungen und kann nicht scheitern
        let nutzer = format!("user@{}.service", unsafe { libc::getuid() });
        let manager = show(&["-p", "InitRDTimestampMonotonic", "-p", "UserspaceTimestampMonotonic"]);
        let dienste = show(&["-p", "Id", "-p", "ActiveEnterTimestampMonotonic", "NetworkManager.service", "network-online.target", &nutzer, "zepobox.service", "cloud-final.service"]);
        if let Some(e) = vor_dem_programm(&manager, &dienste) {
            log::info!("Vor dem Programm: {e:?}");
            crate::diagnose::ereignis(e);
        }
    });
}

/// Jede Sekunde
pub fn tick() {
    if ZEITEN.fertig.load(Relaxed) || ZEITEN.offen(Marke::Programm) {
        return;
    }
    if let Some(e) = seit_dem_einschalten().and_then(|t| ZEITEN.melden(t)) {
        log::info!("Startzeiten: {e:?}");
        crate::diagnose::ereignis(e);
        // (erst jetzt: Auch späte Dienste sind dann so weit)
        system_fragen();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn einmal_je_hochfahren() {
        let z = Zeiten::neu();
        assert!(z.melden(500_000).is_none(), "ohne Programmstart nichts (Tests, PC)");
        for (m, ms) in [(Marke::Programm, 35_000), (Marke::Fenster, 39_000), (Marke::Bild, 42_000), (Marke::Ton, 41_000), (Marke::SoloistStart, 36_000), (Marke::SoloistDa, 44_000)] {
            z.setzen(m, ms);
        }
        assert!(z.melden(60_000).is_none(), "Spotify fehlt noch");
        z.setzen(Marke::Spotify, 47_500);
        z.setzen(Marke::Bild, 99_000);
        let e = z.melden(48_000).unwrap();
        assert_eq!(e, Ereignis::StartZeiten { programm: 35_000, fenster: Some(39_000), bild: Some(42_000), ton: Some(41_000), spotify: Some(47_500), alles: Some(47_500), soloist_start: Some(36_000), soloist_da: Some(44_000) });
        assert!(z.melden(49_000).is_none());
    }

    #[test]
    fn was_fehlt_und_nur_das_programm_neu() {
        let z = Zeiten::neu();
        z.setzen(Marke::Programm, 35_000);
        z.setzen(Marke::Ton, 38_000);
        assert!(z.melden(154_000).is_none());
        assert_eq!(z.melden(155_000), Some(Ereignis::StartZeiten { programm: 35_000, fenster: None, bild: None, ton: Some(38_000), spotify: None, alles: None, soloist_start: None, soloist_da: None }));
        let z = Zeiten::neu();
        z.setzen(Marke::Programm, 4_000_000);
        assert!(z.melden(4_200_000).is_none() && z.fertig.load(Relaxed));
    }

    #[test]
    fn erstes_lied_nur_einmal_und_nur_nach_dem_hochfahren() {
        let z = Zeiten::neu();
        assert!(z.lied(50_000, None).is_none(), "ohne Programmstart nichts");
        z.setzen(Marke::Programm, 35_000);
        z.tipp.store(60_000, Relaxed);
        assert_eq!(z.lied(63_500, Some(Quelle::SpotifyPlaylist)), Some(Ereignis::ErstesLied { seit_start: 63_500, nach_tipp: Some(3_500), quelle: Some(Quelle::SpotifyPlaylist) }));
        assert!(z.lied(70_000, None).is_none());
        let z = Zeiten::neu();
        z.setzen(Marke::Programm, 35_000);
        assert_eq!(z.lied(80_000, None), Some(Ereignis::ErstesLied { seit_start: 80_000, nach_tipp: None, quelle: None }), "vom Handy");
        let z = Zeiten::neu();
        z.setzen(Marke::Programm, 4_000_000);
        assert!(z.lied(4_100_000, None).is_none(), "nur das Programm neu");
    }

    #[test]
    fn zeiten_des_systems_lesen() {
        let manager = "InitRDTimestampMonotonic=0\nUserspaceTimestampMonotonic=4200000\n";
        let dienste = "Id=NetworkManager.service\nActiveEnterTimestampMonotonic=11000000\n\nActiveEnterTimestampMonotonic=15500000\nId=network-online.target\n\nId=user@1000.service\nActiveEnterTimestampMonotonic=12000000\n\nId=zepobox.service\nActiveEnterTimestampMonotonic=16000000\n\nId=cloud-final.service\nActiveEnterTimestampMonotonic=0\n";
        assert_eq!(vor_dem_programm(manager, dienste), Some(Ereignis::VorDemProgramm { initrd: None, kern: Some(4_200), netzwerk: Some(11_000), online: Some(15_500), nutzer: Some(12_000), dienst: Some(16_000), cloud: None }));
        assert_eq!(vor_dem_programm("", ""), None);
    }
}
