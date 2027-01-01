//! „Die neue Version lebt“: Erst wenn Kern und Oberfläche eine Weile am Stück Lebenszeichen geben, schreibt die Box ihre
//! Kennung nach `/run/zepobox/gesund`. update.sh wartet darauf und holt sonst die
//! vorige Version zurück: Eine erreichbare Eltern-App allein beweist nicht, dass Musik läuft und das Display reagiert.
//! Internet, Spotify, Kopfhörer und die Diagnose zählen hier nie, auch nicht, ob das Display hell ist oder ein Bild
//! gemeldet hat: Eine gesunde Box fälschlich zurückzusetzen wäre schlimmer als ein übersehener Fehler. (Lässt sich kein
//! Fenster öffnen, endet das Programm; das merkt update.sh auch so.)

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// So lange am Stück muss alles leben
const DAUER_MS: u64 = 20_000;
/// Älter darf ein Lebenszeichen nicht sein (ein langsamer Pi beim Hochfahren hakt auch mal einige Sekunden)
const ALT_MS: u64 = 20_000;

static START: OnceLock<Instant> = OnceLock::new();
static KERN: AtomicU64 = AtomicU64::new(0);
static HERZ: AtomicU64 = AtomicU64::new(0);

fn jetzt() -> u64 {
    (START.get_or_init(Instant::now).elapsed().as_millis() as u64).max(1)
}

/// Aus der Schleife des Kerns, mindestens jede Sekunde
pub fn kern_lebt() {
    KERN.store(jetzt(), Ordering::Relaxed);
}

/// Aus der Schleife der Oberfläche, zweimal je Sekunde
pub fn oberflaeche_lebt() {
    HERZ.store(jetzt(), Ordering::Relaxed);
}

/// Wohin gemeldet wird: Auf der Box fest, denn update.sh liest genau dort (auch wenn `runtime_dir` anders eingestellt ist)
pub fn datei(simuliert: bool, runtime_dir: &Path) -> PathBuf {
    if simuliert { runtime_dir.join("gesund") } else { PathBuf::from("/run/zepobox/gesund") }
}

#[derive(Default)]
struct Wache {
    seit: Option<u64>,
}

impl Wache {
    /// `kern`, `herz`: letztes Lebenszeichen (ms seit Start, 0 = noch keines). true: lange genug gesund
    ///
    /// „Noch nicht alt“ genügt nicht: Ein Kern, der gleich nach dem Start abstürzt, sähe sonst noch `ALT_MS` lang lebendig
    /// aus. Beide müssen sich auch `DAUER_MS` nach Beginn noch gemeldet haben.
    fn blick(&mut self, jetzt: u64, kern: u64, herz: u64) -> bool {
        let lebt = |t: u64| t > 0 && jetzt.saturating_sub(t) < ALT_MS;
        if lebt(kern) && lebt(herz) {
            let seit = *self.seit.get_or_insert(jetzt);
            kern.min(herz) >= seit + DAUER_MS
        } else {
            self.seit = None;
            false
        }
    }
}

/// Sieht jede Sekunde nach und schreibt einmal
pub async fn melden(datei: PathBuf, version: String) {
    let _ = std::fs::remove_file(&datei);
    let mut wache = Wache::default();
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if wache.blick(jetzt(), KERN.load(Ordering::Relaxed), HERZ.load(Ordering::Relaxed)) {
            match std::fs::write(&datei, &version) {
                Ok(()) => return,
                Err(e) => log::warn!("„Gesund“ nicht gemeldet: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jede Sekunde ein Blick: bis wann ist es das erste Mal gesund?
    fn ab(kern: fn(u64) -> u64, herz: fn(u64) -> u64) -> Option<u64> {
        let mut w = Wache::default();
        (1..=200u64).map(|s| s * 1000).find(|&t| w.blick(t, kern(t), herz(t)))
    }

    #[test]
    fn gesund_erst_wenn_kern_und_oberflaeche_eine_weile_leben() {
        assert_eq!(ab(|t| t, |t| t), Some(21_000));
        assert_eq!(ab(|_| 0, |t| t), None, "der Kern kam nie in seine Schleife");
        assert_eq!(ab(|t| t.min(5_000), |t| t), None, "der Kern steht oder ist abgestürzt");
        assert_eq!(ab(|t| t, |t| t.min(1_000)), None, "die Oberfläche hängt");
        assert_eq!(ab(|t| t.min(1_000), |t| t), None, "der Kern stürzt gleich nach dem Start ab");
    }

    /// Kein falsches Zurück: Ein Kern, der einmal 19 s an etwas arbeitet (so lange stand er auf einer echten Box), oder ein
    /// dunkles Display ändern nichts. Nach einem längeren Hänger beginnt die Zeit nur neu.
    #[test]
    fn gesunde_box_wird_nicht_zurueckgesetzt() {
        assert_eq!(ab(|t| if (10_000..29_000).contains(&t) { 10_000 } else { t }, |t| t), Some(29_000));
        assert_eq!(ab(|t| if (10_000..60_000).contains(&t) { 10_000 } else { t }, |t| t), Some(80_000));
    }

    /// Ohne die Diagnose (nie eingerichtet, wie hier im Test) kommen die Lebenszeichen trotzdem an
    #[test]
    fn lebenszeichen_ohne_diagnose() {
        crate::diagnose::kern_lebt();
        crate::diagnose::herzschlag();
        assert!(KERN.load(Ordering::Relaxed) > 0 && HERZ.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn auf_der_box_immer_dort_wo_update_sh_liest() {
        assert_eq!(datei(false, Path::new("/anderswo")), PathBuf::from("/run/zepobox/gesund"));
        assert_eq!(datei(true, Path::new("dev-data/run")), PathBuf::from("dev-data/run/gesund"));
    }
}
