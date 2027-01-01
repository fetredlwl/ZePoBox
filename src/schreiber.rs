//! Ein eigener Faden schreibt, was sich im Betrieb oft ändert (Hörstände, Verlauf, Spielzeit, Zählung der
//! Spotify-Anfragen): Die Karte braucht manchmal Sekunden, und so lange stand früher der Kern (19 s am 26.12.2026).
//!
//! Je Datei gilt der neueste Stand; geschrieben wird wie immer über `state::write_atomic`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

/// So lange wartet die Box beim Ausschalten und Neustart höchstens auf die Karte
pub const FRIST: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Stand {
    offen: Vec<(PathBuf, Vec<u8>)>,
    schreibt: bool,
}

pub struct Schreiber {
    stand: Mutex<Stand>,
    neu: Condvar,
    leer: Condvar,
    /// (nur Tests: gleich schreiben, damit sie die Datei sofort lesen können)
    sofort: bool,
}

fn schreiben(pfad: &Path, daten: &[u8]) {
    if let Err(e) = crate::state::write_atomic(pfad, daten) {
        log::warn!("{} nicht geschrieben: {e}", pfad.display());
    }
}

/// Der Schreiber der Box
pub fn global() -> &'static Arc<Schreiber> {
    static S: OnceLock<Arc<Schreiber>> = OnceLock::new();
    S.get_or_init(|| if cfg!(test) { Arc::new(Schreiber::neu(true)) } else { Schreiber::start(schreiben) })
}

/// Bevor die Eltern-App eine der Dateien liest (Backup): warten, bis Eingereihtes auf der Karte ist
pub async fn abwarten() {
    let _ = tokio::task::spawn_blocking(|| global().warten(FRIST)).await;
}

impl Schreiber {
    fn neu(sofort: bool) -> Self {
        Self { stand: Mutex::default(), neu: Condvar::new(), leer: Condvar::new(), sofort }
    }

    pub fn start(karte: impl Fn(&Path, &[u8]) + Send + 'static) -> Arc<Self> {
        let s = Arc::new(Self::neu(false));
        let ich = s.clone();
        std::thread::Builder::new().name("schreiber".into()).spawn(move || ich.lauf(karte)).expect("Schreib-Faden");
        s
    }

    fn lauf(&self, karte: impl Fn(&Path, &[u8])) {
        let mut s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if s.offen.is_empty() {
                self.leer.notify_all();
                s = self.neu.wait(s).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            let (pfad, daten) = s.offen.remove(0);
            s.schreibt = true;
            drop(s);
            // (eine Panik beim Schreiben darf den Faden nicht beenden: Sonst würde nie wieder gespeichert)
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| karte(&pfad, &daten))).is_err() {
                log::error!("Schreiben von {} abgebrochen (Programmfehler), es geht weiter", pfad.display());
            }
            s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
            s.schreibt = false;
        }
    }

    /// Kehrt sofort zurück. Wartet für dieselbe Datei schon etwas, wird es ersetzt
    pub fn auftrag(&self, pfad: PathBuf, daten: Vec<u8>) {
        self.einreihen(pfad, daten, false);
    }

    /// Wie `auftrag`, aber vor allem anderen (Spielzeit: Ein Stecker zur rechten Zeit soll keine Zeit schenken)
    pub fn zuerst(&self, pfad: PathBuf, daten: Vec<u8>) {
        self.einreihen(pfad, daten, true);
    }

    fn einreihen(&self, pfad: PathBuf, daten: Vec<u8>, vorn: bool) {
        if self.sofort {
            return schreiben(&pfad, &daten);
        }
        let mut s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        match s.offen.iter().position(|(p, _)| *p == pfad) {
            Some(i) if !vorn => s.offen[i].1 = daten,
            alt => {
                if let Some(i) = alt {
                    s.offen.remove(i);
                }
                let wohin = if vorn { 0 } else { s.offen.len() };
                s.offen.insert(wohin, (pfad, daten));
            }
        }
        self.neu.notify_one();
    }

    /// Warten, bis alles auf der Karte ist, höchstens so lange. false: Die Karte war nicht fertig
    pub fn warten(&self, hoechstens: Duration) -> bool {
        let s = self.stand.lock().unwrap_or_else(|e| e.into_inner());
        let (s, _) = self.leer.wait_timeout_while(s, hoechstens, |s| s.schreibt || !s.offen.is_empty()).unwrap_or_else(|e| e.into_inner());
        let fertig = !s.schreibt && s.offen.is_empty();
        if !fertig {
            log::warn!("Die Karte hat in {} s nicht alles geschrieben", hoechstens.as_secs_f32());
        }
        fertig
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Instant;

    type Karte = Arc<Mutex<Vec<(PathBuf, Vec<u8>)>>>;

    /// Eine Karte, die erst weiterschreibt, wenn der Test es sagt
    fn traege() -> (Arc<Schreiber>, mpsc::Sender<()>, mpsc::Receiver<()>, Karte) {
        let (weiter, warte) = mpsc::channel::<()>();
        let (dran, beginnt) = mpsc::channel::<()>();
        let karte = Karte::default();
        let k = karte.clone();
        let s = Schreiber::start(move |p, d| {
            let _ = dran.send(());
            let _ = warte.recv();
            k.lock().unwrap().push((p.to_path_buf(), d.to_vec()));
        });
        (s, weiter, beginnt, karte)
    }

    #[test]
    fn niemand_wartet_auf_die_karte_und_der_neueste_stand_gewinnt() {
        let (s, weiter, beginnt, karte) = traege();
        s.auftrag("a".into(), b"1".to_vec());
        beginnt.recv().unwrap();
        let seit = Instant::now();
        for n in 2..50u8 {
            s.auftrag("a".into(), vec![n]);
        }
        s.auftrag("b".into(), b"b".to_vec());
        s.auftrag("a".into(), b"letzter".to_vec());
        s.zuerst("zeit".into(), b"z".to_vec());
        assert!(seit.elapsed() < Duration::from_secs(1));
        drop(weiter);
        assert!(s.warten(FRIST));
        let geschrieben: Vec<_> = karte.lock().unwrap().iter().map(|(p, d)| (p.display().to_string(), String::from_utf8_lossy(d).into_owned())).collect();
        let soll = [("a", "1"), ("zeit", "z"), ("a", "letzter"), ("b", "b")].map(|(p, d)| (p.to_string(), d.to_string()));
        assert_eq!(geschrieben, soll);
    }

    #[test]
    fn nach_einer_panik_geht_das_schreiben_weiter() {
        let karte = Karte::default();
        let k = karte.clone();
        let s = Schreiber::start(move |p, d| {
            assert!(p != Path::new("kaputt"), "gewollt");
            k.lock().unwrap().push((p.to_path_buf(), d.to_vec()));
        });
        s.auftrag("kaputt".into(), vec![1]);
        s.auftrag("a".into(), vec![2]);
        assert!(s.warten(FRIST), "die Panik hält niemanden auf");
        s.auftrag("b".into(), vec![3]);
        assert!(s.warten(FRIST));
        let namen: Vec<_> = karte.lock().unwrap().iter().map(|(p, _)| p.clone()).collect();
        assert_eq!(namen, [PathBuf::from("a"), PathBuf::from("b")]);
    }

    #[test]
    fn warten_hat_eine_obergrenze_und_schreibt_sonst_zu_ende() {
        let (s, weiter, beginnt, karte) = traege();
        s.auftrag("a".into(), b"1".to_vec());
        beginnt.recv().unwrap();
        let seit = Instant::now();
        assert!(!s.warten(Duration::from_millis(100)), "die Karte hängt");
        assert!(seit.elapsed() >= Duration::from_millis(100) && seit.elapsed() < Duration::from_secs(2));
        weiter.send(()).unwrap();
        assert!(s.warten(FRIST));
        assert_eq!(karte.lock().unwrap().len(), 1);
    }
}
