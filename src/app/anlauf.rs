//! Nach dem Start: Bis die Lautstärke am echten Ausgang gestellt und zurückgelesen ist, kommt kein Ton heraus.
//!
//! Beim Hochfahren legt PipeWire den Ausgang manchmal erst nach dem Start der Box an, und dann mit seiner eigenen
//! Lautstärke. Einmal stellen ging ins Leere, und es war laut, obwohl 20 % da standen (Rückmeldung 27.12.2026).

use std::time::{Duration, Instant};

use super::App;
use crate::{diagnose, system};

/// So lange wartet der erste Ton höchstens (die Box darf nie stumm hängen bleiben)
const FRIST: Duration = Duration::from_secs(8);
/// Danach beginnt sie höchstens so laut, bis der Ausgang zu lesen ist
const LEISE: u8 = 15;
/// Dann übernimmt die gewöhnliche Prüfung
const ENDE: Duration = Duration::from_secs(60);

pub(super) struct Anlauf {
    seit: Instant,
    /// So oft hintereinander war der Ausgang nicht zu laut
    gut: u8,
    /// Höchstens so viele Prozentpunkte lauter als eingestellt gelesen
    zu_laut: Option<u8>,
    /// Die Frist ist um, der Ton ist frei
    abgelaufen: bool,
}

#[derive(Debug, PartialEq)]
enum Schritt {
    /// Nach dieser Zeit wieder nachsehen
    Weiter(Duration),
    /// Bestätigt (oder aufgegeben)
    Fertig,
}

impl Anlauf {
    fn neu() -> Anlauf {
        Anlauf { seit: Instant::now(), gut: 0, zu_laut: None, abgelaufen: false }
    }

    /// Der Ausgang ist gelesen (None: keiner da)
    fn gelesen(&mut self, laut: Option<u8>, soll: u8, nach: Duration) -> Schritt {
        match laut {
            // (leiser schadet keinem Ohr: Darum kümmert sich die gewöhnliche Prüfung)
            Some(l) if l <= soll.saturating_add(1) => self.gut += 1,
            Some(l) => (self.gut, self.zu_laut) = (0, self.zu_laut.max(Some(l - soll))),
            None => self.gut = 0,
        }
        // (zweimal: Kurz nach dem Anlegen stellt WirePlumber noch selbst daran)
        if self.gut >= 2 || nach >= ENDE {
            return Schritt::Fertig;
        }
        Schritt::Weiter(if laut.is_some() && !self.abgelaufen { Duration::from_millis(250) } else { Duration::from_secs(1) })
    }

    /// true: genau jetzt ist die Frist um
    fn frist(&mut self, nach: Duration) -> bool {
        nach >= FRIST && !std::mem::replace(&mut self.abgelaufen, nach >= FRIST)
    }
}

impl App {
    /// Als Erstes beim Start (am PC gibt es keinen Ausgang)
    pub(super) fn anlauf_beginnt(&mut self) {
        if !self.config.simulate {
            system::TON.sperren();
            self.anlauf = Some(Anlauf::neu());
            self.ausgang_pruefen();
        }
    }

    /// Nach jedem Lesen des Ausgangs, wenn `on_ausgang` schon gestellt hat
    pub(super) fn anlauf_gelesen(&mut self, laut: Option<u8>) {
        let soll = self.volume.min(self.volume_cap());
        let Some(a) = &mut self.anlauf else { return };
        let nach = a.seit.elapsed();
        match a.gelesen(laut, soll, nach) {
            Schritt::Weiter(warten) => {
                let tx = self.internal.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(warten).await;
                    let _ = tx.send(super::Internal::Ausgang(system::ausgang(false).await));
                });
            }
            Schritt::Fertig => {
                system::TON.freigeben();
                log::info!("Lautstärke am Ausgang nach {} ms bestätigt: {laut:?} %, eingestellt {soll} %", nach.as_millis());
                if a.zu_laut.is_some() || a.abgelaufen {
                    diagnose::ereignis(diagnose::ereignis::Ereignis::StartZuLaut { mehr: a.zu_laut.map(diagnose::ereignis::ZuLaut::aus), ms: nach.as_millis() as u64, hoerbar: a.abgelaufen });
                }
                self.anlauf = None;
            }
        }
    }

    /// Jede Sekunde: Ist die Frist um, spielt die Box trotzdem, aber leise
    pub(super) fn anlauf_frist(&mut self) {
        let Some(a) = &mut self.anlauf else { return };
        if a.frist(a.seit.elapsed()) {
            log::warn!("Lautstärke am Ausgang nicht bestätigt: Die Box spielt trotzdem, erst einmal leise");
            system::set_volume(self.volume.min(LEISE), self.config.simulate);
            system::TON.freigeben();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn ausgang_kommt_erst_nach_fuenf_sekunden() {
        let mut a = Anlauf::neu();
        for s in 0..5 {
            assert_eq!(a.gelesen(None, 20, S(s)), Schritt::Weiter(S(1)), "jede Sekunde nachsehen");
            assert!(!a.frist(S(s)));
        }
        // er beginnt mit 40 %: noch kein Ton, gleich noch einmal nachsehen
        assert_eq!(a.gelesen(Some(40), 20, S(5)), Schritt::Weiter(Duration::from_millis(250)));
        assert!(matches!(a.gelesen(Some(20), 20, S(5)), Schritt::Weiter(_)), "einmal genügt nicht");
        assert_eq!(a.gelesen(Some(20), 20, S(6)), Schritt::Fertig);
        assert_eq!((a.zu_laut, a.abgelaufen), (Some(20), false), "gemerkt, aber zu hören war nichts");
    }

    #[test]
    fn zu_laut_nur_in_stufen() {
        use diagnose::ereignis::ZuLaut::{self, *};
        assert_eq!([2, 10, 11, 25, 26, 100].map(ZuLaut::aus), [Etwas, Etwas, Deutlich, Deutlich, Viel, Viel]);
    }

    /// WirePlumber stellt noch einmal selbst, nachdem die Box gestellt hat
    #[test]
    fn spaeter_wieder_laut_zaehlt_nicht_als_bestaetigt() {
        let mut a = Anlauf::neu();
        for laut in [20, 60, 20] {
            assert!(matches!(a.gelesen(Some(laut), 20, S(1)), Schritt::Weiter(_)));
        }
        assert_eq!(a.gelesen(Some(5), 20, S(2)), Schritt::Fertig, "leiser ist kein Grund zu warten");
        assert_eq!(a.zu_laut, Some(40));
    }

    #[test]
    fn ohne_ausgang_bleibt_die_box_nicht_stumm() {
        let mut a = Anlauf::neu();
        assert!(!a.frist(S(7)));
        assert!(a.frist(S(8)));
        assert!(!a.frist(S(9)), "nur einmal");
        assert_eq!(a.gelesen(None, 20, S(9)), Schritt::Weiter(S(1)), "sie sieht weiter nach");
        assert_eq!(a.gelesen(None, 20, S(60)), Schritt::Fertig);
        assert!(a.abgelaufen);
    }

    /// Kopfhörer schon beim Start verbunden: Es gilt deren Grenze, und erst danach ist der Ton frei
    #[tokio::test]
    async fn kopfhoerer_beim_start() {
        let mut p = crate::app::suche::tests::play("anlauf", crate::config::SearchConfig::default());
        p.app.config.volume.bt_max = Some(15);
        p.app.volume = 30;
        p.app.anlauf = Some(Anlauf::neu());
        let kopfhoerer = |laut| system::Ausgang { id: 7, name: "bluez_a".into(), lautstaerke: laut, stumm: false, bluetooth: true };
        for (laut, noch) in [(40, true), (15, true), (15, false)] {
            p.app.on_ausgang(kopfhoerer(laut)).await;
            p.app.anlauf_gelesen(Some(laut));
            assert_eq!((p.app.volume, p.app.anlauf.is_some()), (15, noch), "{laut}");
        }
    }
}
