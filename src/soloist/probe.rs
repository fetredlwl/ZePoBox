//! Nur für Tests: die Verbindung zu Soloist von außen antreiben, ohne echte Wartezeiten

use super::*;

pub(crate) struct Probe {
    s: Session,
    rx: UnboundedReceiver<EngineEvent>,
}

impl Probe {
    pub(crate) fn neu() -> Probe {
        diagnose::NICHT_MITSCHREIBEN.set(true);
        crate::player::ANGEHALTEN.set(Some(now_ms()));
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut s = Session::new(tx);
        s.on_message(r#"{"type":"auth_state","logged_in":true,"is_active":false,"device_name":"Test"}"#);
        Probe { s, rx }
    }

    /// Soloist ist beim Spielen abgestürzt und wieder da. Ergebnis: was die Box dem neuen schickt
    pub(crate) fn neu_gestartet(&mut self) -> Vec<Value> {
        let mut nachholen = None;
        self.s.nach_absturz(Some(1), &mut nachholen);
        let tx = self.s.events.clone();
        self.s = Session::new(tx);
        self.s.nachholen = nachholen.map(|(c, _)| c);
        self.s.on_message(r#"{"type":"auth_state","logged_in":true,"is_active":false,"device_name":"Test"}"#)
    }

    pub(crate) fn befehl(&mut self, c: SpotifyCmd) -> Vec<Value> {
        self.s.befehl(c)
    }

    pub(crate) fn meldung(&mut self, text: &str) -> Vec<Value> {
        self.s.on_message(text)
    }

    /// Als wären so viele Millisekunden vergangen
    pub(crate) fn warten(&mut self, ms: u64) -> Vec<Value> {
        let s = &mut self.s;
        if let Some(f) = &mut s.liste_fragen {
            f.0 = f.0.saturating_sub(ms);
        }
        if let Some(r) = &mut s.resume {
            r.started_ms = r.started_ms.saturating_sub(ms);
        }
        if let Some(a) = &mut s.anfang {
            a.seit = a.seit.saturating_sub(ms);
            a.gefragt = a.gefragt.map(|t| t.saturating_sub(ms));
        }
        if let Some(j) = &mut s.sprung {
            j.seit = j.seit.saturating_sub(ms);
        }
        s.schritte_seit = s.schritte_seit.saturating_sub(ms);
        s.tipp_seit = s.tipp_seit.map(|t| t.saturating_sub(ms));
        // (die Stelle im Lied folgt der echten Uhr und kommt hier kaum voran: Dauert ein Lauf auf einem vollen Rechner lange,
        // hielte die Box den Titel für hängen geblieben und lüde ihn neu)
        s.haenger = None;
        s.on_tick()
    }

    /// Die Prüfung für die Diagnose, als lägen 20 s Ruhe dazwischen (die Box selbst merkt davon nichts).
    /// Ergebnis: (als falsches Lied gemeldet, als falsche Anzeige gemeldet, als richtig gezählt)
    pub(crate) fn diagnose(&mut self) -> (bool, bool, usize) {
        let s = &mut self.s;
        s.berichtet.retain(|e| !matches!(e, D::LiedFalsch { .. } | D::AnzeigeAnders { .. }));
        (s.anzeige, s.falsch_gemeldet, s.anders_gemeldet) = Default::default();
        s.geurteilt.clear();
        s.diagnose_pruefen(now_ms() + 20_000);
        s.diagnose_pruefen(now_ms() + 26_000);
        let gab = |f: fn(&D) -> bool| s.berichtet.iter().any(f);
        let richtig = s.geurteilt.iter().filter(|u| **u == crate::liedpruefung::Urteil::Richtig).count();
        (gab(|e| matches!(e, D::LiedFalsch { .. })), gab(|e| matches!(e, D::AnzeigeAnders { .. })), richtig)
    }

    pub(crate) fn ereignis(&mut self) -> Option<EngineEvent> {
        self.rx.try_recv().ok()
    }

    /// Unterwegs zu einem Titel, noch stumm
    pub(crate) fn unterwegs(&self) -> bool {
        self.s.stumm()
    }

    /// Es stehen noch Nachfragen nach der ganzen Titelliste aus
    pub(crate) fn fragt_noch(&self) -> bool {
        self.s.liste_fragen.is_some()
    }
}
