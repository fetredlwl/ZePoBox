//! Für die Diagnose (Nr. 15): Lief wirklich das angetippte Lied, und zeigt die Box, was läuft? Nur ja/nein und die Weite,
//! nie Titel oder Kennungen. Hier steht nur die Entscheidung; `soloist.rs` liefert, was gerade gilt.

use crate::titel::Platz;

/// So lange muss es nach dem Ankommen ohne Änderung spielen
pub const RUHE_MS: u64 = 5_000;
/// War beim ersten Blick höchstens noch so viel vom Lied übrig, darf danach das nächste laufen
const ENDE_MS: u64 = 6_000;

/// Ein angetipptes Lied, das noch zu prüfen ist
#[derive(Debug)]
pub struct Tipp {
    /// Was auf der angetippten Zeile stand (None: ohne Namen und Kennung)
    soll: Option<Platz>,
    /// Wie weit gesprungen wurde (Titel)
    pub weite: u32,
    pub getippt: u64,
    /// Seit wann es spielt, ob dabei das richtige lief, und wie viel davon noch übrig war
    ruhig: Option<(u64, bool, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urteil {
    Richtig,
    Falsch,
    NichtPruefbar,
}

impl Tipp {
    pub fn neu(soll: Platz, weite: u32, jetzt: u64) -> Tipp {
        let soll = (!soll.name.is_empty() || !soll.kennung.is_empty()).then_some(soll);
        Tipp { soll, weite, getippt: jetzt, ruhig: None }
    }

    /// Einmal je Sekunde. `laeuft`: das Lied und wie viel davon noch übrig ist, None: Es spielt gerade nicht ungestört
    /// (Sprung, Laden, Pause). Ein Urteil gibt es nach `RUHE_MS` am Stück
    pub fn sehen(&mut self, jetzt: u64, laeuft: Option<(&Platz, u64)>) -> Option<Urteil> {
        let Some((hier, rest_ms)) = laeuft else {
            self.ruhig = None;
            return None;
        };
        let namenlos = hier.name.is_empty() && hier.kennung.is_empty();
        let passt = self.soll.as_ref().is_some_and(|s| s.gleich(hier));
        let (seit, erst_richtig, rest) = *self.ruhig.get_or_insert((jetzt, passt, rest_ms));
        if jetzt.saturating_sub(seit) < RUHE_MS {
            return None;
        }
        Some(if self.soll.is_none() || namenlos {
            Urteil::NichtPruefbar
        } else if passt || erst_richtig && rest <= ENDE_MS {
            Urteil::Richtig
        } else {
            Urteil::Falsch
        })
    }
}

/// „Die Box zeigt etwas anderes, als läuft“: erst, wenn es `RUHE_MS` lang so ist, und je Vorfall einmal
#[derive(Debug, Default)]
pub struct Anzeige {
    seit: Option<u64>,
    gemeldet: bool,
}

impl Anzeige {
    pub fn sehen(&mut self, jetzt: u64, anders: bool) -> bool {
        if !anders {
            *self = Anzeige::default();
            return false;
        }
        let seit = *self.seit.get_or_insert(jetzt);
        let melden = !self.gemeldet && jetzt.saturating_sub(seit) >= RUHE_MS;
        self.gemeldet |= melden;
        melden
    }
}

/// Höchstens 3 Ereignisse je Art und Stunde
pub fn noch_melden(gemeldet: &mut Vec<std::time::Instant>, jetzt: std::time::Instant) -> bool {
    gemeldet.retain(|t| jetzt.saturating_duration_since(*t) < std::time::Duration::from_secs(3600));
    let ja = gemeldet.len() < 3;
    if ja {
        gemeldet.push(jetzt);
    }
    ja
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lied(name: &str) -> Platz {
        Platz { name: name.into(), kennung: String::new() }
    }

    fn urteil(soll: &str, verlauf: &[(u64, Option<(&str, u64)>)]) -> Option<Urteil> {
        let mut t = Tipp::neu(lied(soll), 3, 0);
        verlauf.iter().find_map(|(jetzt, l)| t.sehen(*jetzt, l.map(|(n, rest)| (lied(n), rest)).as_ref().map(|(p, r)| (p, *r))))
    }

    #[test]
    fn richtig_falsch_und_nicht_pruefbar() {
        let x = Some(("X", 100_000));
        let y = Some(("Y", 100_000));
        assert_eq!(urteil("X", &[(1_000, x), (5_000, x)]), None, "noch keine 5 s");
        assert_eq!(urteil("X", &[(1_000, x), (6_000, x)]), Some(Urteil::Richtig));
        assert_eq!(urteil("X", &[(1_000, y), (6_000, y)]), Some(Urteil::Falsch));
        assert_eq!(urteil("X", &[(1_000, x), (6_000, y)]), Some(Urteil::Falsch), "späte Schritte: erst richtig, dann weiter");
        assert_eq!(urteil("X", &[(1_000, Some(("X", 3_000))), (6_000, y)]), Some(Urteil::Richtig), "regulär zu Ende");
        assert_eq!(urteil("", &[(1_000, y), (6_000, y)]), Some(Urteil::NichtPruefbar));
        assert_eq!(urteil("X", &[(1_000, Some(("", 9_000))), (6_000, Some(("", 4_000)))]), Some(Urteil::NichtPruefbar));
        // eine Unterbrechung beginnt die Ruhe von vorn
        assert_eq!(urteil("X", &[(1_000, y), (3_000, None), (4_000, x), (8_000, x)]), None);
    }

    #[test]
    fn hoechstens_drei_je_stunde() {
        let (mut g, t) = (Vec::new(), std::time::Instant::now());
        assert_eq!((0..5).filter(|_| noch_melden(&mut g, t)).count(), 3);
        assert!(noch_melden(&mut g, t + std::time::Duration::from_secs(3600)));
    }

    #[test]
    fn anzeige_erst_nach_ruhe_und_nur_einmal() {
        let mut a = Anzeige::default();
        assert!(!a.sehen(0, true) && !a.sehen(4_000, true));
        assert!(a.sehen(5_000, true) && !a.sehen(9_000, true));
        assert!(!a.sehen(10_000, false) && !a.sehen(11_000, true) && a.sehen(16_000, true));
    }
}
