//! Lampe im Ein-/Ausschalter (wie `led_control.py` der MuPiBox): hell, solange das Display an ist, gedimmt, solange
//! es dunkel ist, und beim Ausschalten blinkt sie dreimal und geht aus.
//!
//! Welcher Anschluss es ist, steht in der config.txt; eintragen darf das nur root, das macht der Dienst `zepobox-led`
//! (packaging/led.sh). Er legt in `/run/zepobox-led` ab, wo die Helligkeit eingestellt wird.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::config::LedConfig;

const ORT: &str = "/run/zepobox-led";
const PERIODE: u32 = 333_333;

static EINSTELLUNG: Mutex<Option<LedConfig>> = Mutex::new(None);
static DISPLAY_AN: AtomicBool = AtomicBool::new(true);
static SCHLUSS: AtomicBool = AtomicBool::new(false);

/// Die Einstellungen der Eltern (gelten sofort, der Anschluss nach einem Neustart)
pub fn einstellen(led: &LedConfig) {
    *EINSTELLUNG.lock().expect("led") = Some(led.clone());
}

pub fn display(an: bool) {
    DISPLAY_AN.store(an, Ordering::Relaxed);
}

fn ziel() -> u8 {
    let led = EINSTELLUNG.lock().expect("led").clone().unwrap_or_default();
    if DISPLAY_AN.load(Ordering::Relaxed) { led.max } else { led.min }
}

/// Leuchtdauer je Periode bei so viel Prozent
fn dauer(prozent: u8) -> u32 {
    PERIODE / 100 * u32::from(prozent.min(100))
}

fn datei() -> Option<PathBuf> {
    let ort = std::fs::read_to_string(ORT).ok()?;
    let ort = ort.trim();
    ort.starts_with("/sys/class/pwm/").then(|| Path::new(ort).join("duty_cycle"))
}

/// Der nächste Wert auf dem Weg von `jetzt` nach `ziel`
fn schritt(jetzt: u8, ziel: u8, weite: u8) -> u8 {
    if jetzt < ziel { jetzt.saturating_add(weite).min(ziel) } else { jetzt.saturating_sub(weite).max(ziel) }
}

/// Läuft die ganze Zeit: zieht die Lampe weich auf die gewünschte Helligkeit
pub async fn run() {
    let mut jetzt: Option<u8> = None;
    loop {
        if SCHLUSS.load(Ordering::Relaxed) {
            return;
        }
        let ziel = ziel();
        if jetzt == Some(ziel) {
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        }
        // (die Lampe kann später kommen: der Dienst wartet auf den Kernel)
        let Some(datei) = datei() else {
            jetzt = None;
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        };
        let neu = schritt(jetzt.unwrap_or(0), ziel, 1);
        if std::fs::write(&datei, dauer(neu).to_string()).is_err() {
            jetzt = None;
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        }
        jetzt = Some(neu);
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

/// Vor dem Ausschalten: aus, dreimal aufleuchten, aus (zusammen etwa eine Sekunde)
pub async fn ausschalten() {
    SCHLUSS.store(true, Ordering::Relaxed);
    let Some(datei) = datei() else { return };
    let hell = EINSTELLUNG.lock().expect("led").clone().unwrap_or_default().max;
    let mut jetzt = ziel();
    for ziel in [0, hell, 0, hell, 0, hell, 0] {
        while jetzt != ziel {
            jetzt = schritt(jetzt, ziel, 3);
            if std::fs::write(&datei, dauer(jetzt).to_string()).is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
    }
}

/// Haben die Eltern einen anderen Anschluss gewählt? Dann für den Dienst ablegen und ihn starten (er trägt ihn in die
/// config.txt ein). `datei`: `led-pin` im Datenordner
pub fn anschluss_merken(datei: &Path, pin: u8, simulated: bool) {
    let steht = std::fs::read_to_string(datei).ok().and_then(|t| t.trim().parse::<u8>().ok());
    // (nie etwas gewählt: Der Dienst nimmt den üblichen Anschluss, dafür braucht es keine Datei)
    if steht.unwrap_or(LedConfig::default().pin) == pin {
        return;
    }
    if let Err(e) = crate::state::write_atomic(datei, format!("{pin}\n").as_bytes()) {
        log::warn!("Lampe: Anschluss nicht gemerkt: {e}");
        return;
    }
    log::info!("Lampe im Schalter: {} (nach einem Neustart der Box)", if pin == 0 { "keine".to_string() } else { format!("GPIO {pin}") });
    if simulated {
        return;
    }
    tokio::spawn(async {
        match tokio::process::Command::new("systemctl").args(["start", "--no-block", "zepobox-led.service"]).status().await {
            Ok(s) if s.success() => {}
            Ok(s) => log::warn!("Lampe: systemctl start zepobox-led: {s}"),
            Err(e) => log::warn!("Lampe: {e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dims_softly() {
        assert_eq!((dauer(0), dauer(100), dauer(255)), (0, 333_300, 333_300));
        assert!(dauer(100) <= PERIODE);
        assert_eq!((schritt(0, 100, 3), schritt(99, 100, 3), schritt(2, 0, 3), schritt(5, 5, 3)), (3, 100, 0, 5));
    }

    #[test]
    fn remembers_only_a_change() {
        let dir = std::env::temp_dir().join(format!("zepobox-led-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let datei = dir.join("led-pin");
        anschluss_merken(&datei, LedConfig::default().pin, true);
        assert!(!datei.exists(), "ab Werk: nichts zu merken");
        anschluss_merken(&datei, 25, true);
        assert_eq!(std::fs::read_to_string(&datei).unwrap(), "25\n");
        anschluss_merken(&datei, 13, true);
        assert_eq!(std::fs::read_to_string(&datei).unwrap(), "13\n", "auch zurück");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
