//! Nach dem Start, und wenn ein neuer Ausgang da ist: Bis die Lautstärke dort gestellt und zurückgelesen ist, kommt kein
//! Ton heraus.
//!
//! Beim Hochfahren legt PipeWire den Ausgang manchmal erst nach dem Start der Box an, und dann mit seiner eigenen
//! Lautstärke. Einmal stellen ging ins Leere, und es war laut, obwohl 20 % da standen, bis jemand „leiser“ drückte
//! (Rückmeldung 27.12.2026). Darum tut die Box selbst, was der Finger tut: Etwas läuft (Stille), sie stellt erst einen
//! anderen Wert (0), dann den richtigen, und liest ihn zurück. In der Testbox meldet ein Ausgang, auf dem noch nie etwas
//! lief, auch eine falsche Lautstärke.

use std::time::{Duration, Instant};

use super::App;
use crate::{diagnose, system};

/// So lange wartet der erste Ton höchstens (die Box darf nie stumm hängen bleiben)
const FRIST: Duration = Duration::from_secs(8);
/// Danach beginnt sie höchstens so laut, bis es bestätigt ist
const LEISE: u8 = 15;
/// Dann ist es nicht bestätigt. Ist der Ausgang zu laut, stellt die Box trotzdem weiter; ist er nicht zu lesen, übernimmt
/// die gewöhnliche Prüfung
const ENDE: Duration = Duration::from_secs(60);
/// So lange wartet das Stellen höchstens, bis die Stille an der Tonkarte ankommt (bei Bluetooth ist das nicht zu sehen)
const ANKOMMEN: Duration = Duration::from_secs(2);

pub(super) struct Anlauf {
    seit: Instant,
    /// Nach dem Einschalten (sonst: neuer Ausgang; das steht nicht in der Diagnose)
    beim_start: bool,
    /// Der Ausgang, der schon angestoßen ist
    angestossen: Option<u32>,
    /// So oft hintereinander stimmte der Ausgang
    gut: u8,
    /// Höchstens so viele Prozentpunkte lauter als eingestellt gelesen
    zu_laut: Option<u8>,
    /// Die Frist ist um, der Ton ist frei
    abgelaufen: bool,
    /// „nicht bestätigt“ steht schon im Protokoll
    gemeldet: bool,
    /// Das nächste Nachsehen (immer nur eins)
    naechstes: Option<tokio::task::AbortHandle>,
    /// Die Stille, solange der Ton gesperrt ist
    stille: Option<tokio::task::AbortHandle>,
}

#[derive(Debug, PartialEq)]
enum Schritt {
    /// Nach dieser Zeit wieder nachsehen
    Weiter(Duration),
    /// Nach dieser Zeit erst einen anderen Wert stellen, dann den richtigen, dann nachsehen
    Anstossen(Duration),
    Bestaetigt,
    /// Nicht zu lesen: Die gewöhnliche Prüfung übernimmt
    Aufgegeben,
}

impl Anlauf {
    fn neu(beim_start: bool) -> Anlauf {
        Anlauf { seit: Instant::now(), beim_start, angestossen: None, gut: 0, zu_laut: None, abgelaufen: false, gemeldet: false, naechstes: None, stille: None }
    }

    /// Der Ausgang ist gelesen: seine Nummer und Lautstärke (None: keiner da)
    fn gelesen(&mut self, ausgang: Option<(u32, u8)>, soll: u8, nach: Duration) -> Schritt {
        let Some((id, laut)) = ausgang else {
            self.gut = 0;
            return if nach >= ENDE { Schritt::Aufgegeben } else { Schritt::Weiter(if self.abgelaufen { Duration::from_secs(1) } else { Duration::from_millis(500) }) };
        };
        let zu_laut = laut > soll.saturating_add(1);
        let pause = if nach >= ENDE { 2_000 } else if self.abgelaufen { 1_000 } else { 250 };
        if zu_laut {
            self.zu_laut = self.zu_laut.max(Some(laut - soll));
        }
        if self.angestossen != Some(id) || zu_laut {
            let erstes = self.angestossen.replace(id) != Some(id);
            self.gut = 0;
            return Schritt::Anstossen(if erstes { Duration::ZERO } else { Duration::from_millis(pause) });
        }
        // (noch zu leise: `on_ausgang` hat neu gestellt. Nach der Frist ist das kein Grund mehr zu warten)
        if laut.saturating_add(1) < soll && nach < FRIST {
            self.gut = 0;
        } else {
            self.gut += 1;
        }
        // (zweimal: Kurz nach dem Anlegen stellt WirePlumber noch selbst daran)
        if self.gut >= 2 { Schritt::Bestaetigt } else { Schritt::Weiter(Duration::from_millis(pause)) }
    }

    /// true: genau jetzt ist die Frist um
    fn frist(&mut self, nach: Duration) -> bool {
        nach >= FRIST && !std::mem::replace(&mut self.abgelaufen, nach >= FRIST)
    }

    /// Solange noch kein Ton heraus darf, läuft Stille (auch wieder, wenn PipeWire beim Start noch nicht so weit war)
    fn stille_halten(&mut self) {
        if self.stille.as_ref().is_none_or(|s| s.is_finished()) && !self.abgelaufen {
            self.stille = Some(crate::sprache::stille());
        }
    }

    fn ereignis(&self, nach: Duration) {
        if self.beim_start {
            diagnose::ereignis(diagnose::ereignis::Ereignis::StartZuLaut { mehr: self.zu_laut.map(diagnose::ereignis::ZuLaut::aus), ms: nach.as_millis() as u64, hoerbar: self.abgelaufen });
        }
    }
}

impl Drop for Anlauf {
    fn drop(&mut self) {
        for h in self.stille.iter().chain(&self.naechstes) {
            h.abort();
        }
    }
}

impl App {
    /// Als Erstes beim Start (am PC gibt es keinen Ausgang)
    pub(super) fn anlauf_beginnt(&mut self) {
        if !self.config.simulate {
            crate::starts::beginnen(&self.config.data_dir);
            self.anlauf_neu(true);
            // Vor dem ersten Eingriff festhalten, was die Box vorfindet
            let tx = self.internal.clone();
            tokio::spawn(async move {
                let bis = Instant::now() + FRIST;
                let gefunden = loop {
                    let a = system::ausgang(false).await;
                    if a.is_some() || Instant::now() >= bis {
                        break a;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                };
                if let Some(a) = &gefunden {
                    crate::starts::vorgefunden(a).await;
                }
                let _ = tx.send(super::Internal::Ausgang(gefunden));
            });
        }
    }

    /// Später ist ein anderer Ausgang da (Kopfhörer, oder PipeWire hat ihn neu angelegt): dasselbe noch einmal.
    /// `anlauf_gelesen` folgt gleich
    pub(super) fn anlauf_neuer_ausgang(&mut self) {
        if !self.config.simulate && self.anlauf.is_none() {
            self.anlauf_neu(false);
        }
    }

    fn anlauf_neu(&mut self, beim_start: bool) {
        system::TON.sperren();
        // (die Stille beginnt mit dem ersten Stellen)
        self.anlauf = Some(Anlauf::neu(beim_start));
    }

    /// Nach jedem Lesen des Ausgangs, wenn `on_ausgang` schon gestellt hat
    pub(super) fn anlauf_gelesen(&mut self, ausgang: Option<(u32, u8)>) {
        let (soll, blendet, simulate) = (self.volume.min(self.volume_cap()), self.blendet(), self.config.simulate);
        let Some(a) = &mut self.anlauf else { return };
        let nach = a.seit.elapsed();
        let schritt = a.gelesen(ausgang, soll, nach);
        let laut = ausgang.map(|(_, l)| l);
        let gemeldet = a.gemeldet;
        if nach >= ENDE && schritt != Schritt::Bestaetigt && !std::mem::replace(&mut a.gemeldet, true) {
            log::warn!("Lautstärke am Ausgang nach {} ms NICHT bestätigt: {laut:?} %, eingestellt {soll} %", nach.as_millis());
            a.ereignis(nach);
        }
        let (warten, anstossen) = match schritt {
            Schritt::Weiter(w) => (w, false),
            // (beim Leiserwerden stellt das Ausblenden selbst)
            Schritt::Anstossen(w) => (w, !blendet),
            Schritt::Aufgegeben => return self.anlauf_ende(ausgang.map(|(id, _)| id), false, soll),
            Schritt::Bestaetigt => {
                log::info!("Lautstärke am Ausgang nach {} ms bestätigt: {laut:?} %, eingestellt {soll} %", nach.as_millis());
                if !gemeldet && (a.zu_laut.is_some() || a.abgelaufen) {
                    a.ereignis(nach);
                }
                return self.anlauf_ende(ausgang.map(|(id, _)| id), true, soll);
            }
        };
        if simulate {
            return;
        }
        a.stille_halten();
        let tx = self.internal.clone();
        let naechstes = tokio::spawn(async move {
            tokio::time::sleep(warten).await;
            if anstossen {
                let bis = Instant::now() + ANKOMMEN;
                while !system::karte_laeuft(std::path::Path::new("/proc/asound")) && Instant::now() < bis {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                system::anstossen().await;
            }
            let _ = tx.send(super::Internal::Ausgang(system::ausgang(false).await));
        });
        if let Some(altes) = a.naechstes.replace(naechstes.abort_handle()) {
            altes.abort();
        }
    }

    fn anlauf_ende(&mut self, id: Option<u32>, bestaetigt: bool, soll: u8) {
        if self.anlauf.take().is_some_and(|a| a.beim_start) && !self.config.simulate {
            tokio::spawn(crate::starts::danach(id, bestaetigt, soll));
        }
        system::TON.freigeben();
        crate::startzeiten::marke(crate::startzeiten::Marke::Ton);
    }

    /// Jede Sekunde: Ist die Frist um, spielt die Box trotzdem, aber leise
    pub(super) fn anlauf_frist(&mut self) {
        let Some(a) = &mut self.anlauf else { return };
        if a.frist(a.seit.elapsed()) {
            log::warn!("Lautstärke am Ausgang nicht bestätigt: Die Box spielt trotzdem, erst einmal leise");
            if let Some(s) = a.stille.take() {
                s.abort();
            }
            system::set_volume(self.volume.min(LEISE), self.config.simulate);
            system::TON.freigeben();
            crate::startzeiten::marke(crate::startzeiten::Marke::Ton);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;
    const MS: fn(u64) -> Duration = Duration::from_millis;

    /// Auch wenn gleich 20 % gelesen werden: erst anstoßen, wie der Finger, und dann zweimal nachsehen
    #[test]
    fn ausgang_kommt_erst_nach_fuenf_sekunden() {
        let mut a = Anlauf::neu(true);
        for s in 0..5 {
            assert_eq!(a.gelesen(None, 20, S(s)), Schritt::Weiter(MS(500)));
            assert!(!a.frist(S(s)));
        }
        assert_eq!(a.gelesen(Some((7, 20)), 20, S(5)), Schritt::Anstossen(Duration::ZERO), "auch bei richtigem Wert");
        assert_eq!(a.gelesen(Some((7, 20)), 20, S(5)), Schritt::Weiter(MS(250)), "einmal genügt nicht");
        assert_eq!(a.gelesen(Some((7, 20)), 20, S(6)), Schritt::Bestaetigt);
        assert!(!a.abgelaufen);
    }

    /// Bleibt er nach dem Anstoßen bei 0 (der zweite Wert kam nicht an), ist das nicht bestätigt
    #[test]
    fn zu_leise_ist_auch_nicht_bestaetigt() {
        let mut a = Anlauf::neu(true);
        a.gelesen(Some((7, 20)), 20, S(0));
        for _ in 0..3 {
            assert_eq!(a.gelesen(Some((7, 0)), 20, S(1)), Schritt::Weiter(MS(250)));
        }
        a.gelesen(Some((7, 5)), 20, S(8));
        assert_eq!(a.gelesen(Some((7, 5)), 20, S(9)), Schritt::Bestaetigt, "nach der Frist kein Grund zu warten");
        assert_eq!(a.zu_laut, None);
    }

    #[test]
    fn zu_laut_nur_in_stufen() {
        use diagnose::ereignis::ZuLaut::{self, *};
        assert_eq!([2, 10, 11, 25, 26, 100].map(ZuLaut::aus), [Etwas, Etwas, Deutlich, Deutlich, Viel, Viel]);
    }

    /// WirePlumber stellt noch einmal selbst, oder der Ausgang wechselt beim Hochfahren (HDMI, dann Lautsprecher)
    #[test]
    fn spaeter_wieder_laut_oder_ein_anderer_ausgang() {
        let mut a = Anlauf::neu(true);
        a.gelesen(Some((7, 20)), 20, S(0));
        a.gelesen(Some((7, 20)), 20, S(1));
        assert_eq!(a.gelesen(Some((7, 60)), 20, S(1)), Schritt::Anstossen(MS(250)));
        assert_eq!(a.zu_laut, Some(40));
        a.gelesen(Some((7, 20)), 20, S(1));
        assert_eq!(a.gelesen(Some((8, 20)), 20, S(1)), Schritt::Anstossen(Duration::ZERO), "neuer Ausgang");
        a.gelesen(Some((8, 20)), 20, S(1));
        assert_eq!(a.gelesen(Some((8, 20)), 20, S(1)), Schritt::Bestaetigt);
    }

    #[test]
    fn ohne_ausgang_bleibt_die_box_nicht_stumm() {
        let mut a = Anlauf::neu(true);
        assert!(!a.frist(S(7)));
        assert!(a.frist(S(8)));
        assert!(!a.frist(S(9)), "nur einmal");
        assert_eq!(a.gelesen(None, 20, S(9)), Schritt::Weiter(S(1)), "sie sieht weiter nach");
        assert_eq!(a.gelesen(None, 20, S(60)), Schritt::Aufgegeben);
        assert!(a.abgelaufen);
    }

    /// Testbox, 27.12.2026: Der Ausgang stand auch nach 60 s auf 100 % statt 30 %, und im Protokoll stand „bestätigt“
    #[test]
    fn bleibt_der_ausgang_zu_laut_ist_nichts_bestaetigt() {
        let mut a = Anlauf::neu(true);
        for s in [1, 9, 59, 60, 61, 3600] {
            assert!(matches!(a.gelesen(Some((7, 100)), 30, S(s)), Schritt::Anstossen(_)), "{s}: weiter stellen");
        }
        assert!(matches!(a.gelesen(Some((7, 30)), 30, S(3602)), Schritt::Weiter(_)));
        assert_eq!(a.gelesen(Some((7, 30)), 30, S(3603)), Schritt::Bestaetigt);
    }

    /// Kopfhörer schon beim Start verbunden: Es gilt deren Grenze, und erst danach ist der Ton frei und die Stille zu Ende
    #[tokio::test]
    async fn kopfhoerer_beim_start() {
        let mut p = crate::app::suche::tests::play("anlauf", crate::config::SearchConfig::default());
        p.app.config.volume.bt_max = Some(15);
        p.app.volume = 30;
        let stille = tokio::spawn(std::future::pending::<()>());
        p.app.anlauf = Some({
            let mut a = Anlauf::neu(true);
            a.stille = Some(stille.abort_handle());
            a
        });
        let kopfhoerer = |laut| system::Ausgang { id: 7, name: "bluez_a".into(), lautstaerke: laut, stumm: false, bluetooth: true };
        for (laut, noch) in [(40, true), (15, true), (15, false)] {
            assert!(!stille.is_finished());
            p.app.on_ausgang(kopfhoerer(laut)).await;
            p.app.anlauf_gelesen(Some((7, laut)));
            assert_eq!((p.app.volume, p.app.anlauf.is_some()), (15, noch), "{laut}");
        }
        assert!(stille.await.unwrap_err().is_cancelled());
    }
}
