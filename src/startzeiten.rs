//! Wie lange dauert es vom Einschalten, bis die Box voll nutzbar ist? Einmal je Hochfahren, für die Diagnose: nur
//! Millisekunden seit dem Start des Systems (nicht nach der Uhr, die kurz nach dem Einschalten falsch geht).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use crate::diagnose::ereignis::Ereignis;

#[derive(Debug, Clone, Copy)]
pub enum Marke {
    Programm,
    Fenster,
    Bild,
    Ton,
    Spotify,
}

/// So lange nach dem Programmstart wartet die Box auf alles
const WARTEN_MS: u64 = 120_000;
/// Begann das Programm später, ist nur das Programm neu gestartet, nicht das System
const HOCHFAHREN_MS: u64 = 180_000;

struct Zeiten {
    marken: [AtomicU64; 5],
    fertig: AtomicBool,
}

static ZEITEN: Zeiten = Zeiten::neu();

impl Zeiten {
    const fn neu() -> Zeiten {
        Zeiten { marken: [const { AtomicU64::new(0) }; 5], fertig: AtomicBool::new(false) }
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
        (programm < HOCHFAHREN_MS).then_some(Ereignis::StartZeiten { programm, fenster, bild, ton, spotify, alles })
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

/// Jede Sekunde
pub fn tick() {
    if ZEITEN.fertig.load(Relaxed) || ZEITEN.offen(Marke::Programm) {
        return;
    }
    if let Some(e) = seit_dem_einschalten().and_then(|t| ZEITEN.melden(t)) {
        log::info!("Startzeiten: {e:?}");
        crate::diagnose::ereignis(e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn einmal_je_hochfahren() {
        let z = Zeiten::neu();
        assert!(z.melden(500_000).is_none(), "ohne Programmstart nichts (Tests, PC)");
        for (m, ms) in [(Marke::Programm, 35_000), (Marke::Fenster, 39_000), (Marke::Bild, 42_000), (Marke::Ton, 41_000)] {
            z.setzen(m, ms);
        }
        assert!(z.melden(60_000).is_none(), "Spotify fehlt noch");
        z.setzen(Marke::Spotify, 47_500);
        z.setzen(Marke::Bild, 99_000);
        let e = z.melden(48_000).unwrap();
        assert_eq!(e, Ereignis::StartZeiten { programm: 35_000, fenster: Some(39_000), bild: Some(42_000), ton: Some(41_000), spotify: Some(47_500), alles: Some(47_500) });
        assert!(z.melden(49_000).is_none());
    }

    #[test]
    fn was_fehlt_und_nur_das_programm_neu() {
        let z = Zeiten::neu();
        z.setzen(Marke::Programm, 35_000);
        z.setzen(Marke::Ton, 38_000);
        assert!(z.melden(154_000).is_none());
        assert_eq!(z.melden(155_000), Some(Ereignis::StartZeiten { programm: 35_000, fenster: None, bild: None, ton: Some(38_000), spotify: None, alles: None }));
        let z = Zeiten::neu();
        z.setzen(Marke::Programm, 4_000_000);
        assert!(z.melden(4_200_000).is_none() && z.fertig.load(Relaxed));
    }
}
