//! Der Kern der Box ist auf einen Programmfehler gelaufen: Ohne ihn reagiert das Display nicht mehr, Musik lässt sich dort
//! nicht anhalten, und die Spielzeit gilt nicht. Dann endet das ganze Programm mit Fehlercode, und systemd startet es neu.
//!
//! Nicht aber, wenn er gleich nach dem Start abstürzt: Die Box käme aus dem Neustarten nicht mehr heraus, und die
//! Eltern-App wäre für ein Update nicht erreichbar. Mit jedem Absturz am selben Tag muss der Kern doppelt so lange
//! gelaufen sein wie vor dem vorigen.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::task::JoinHandle;

/// So lange muss der Kern beim ersten Absturz des Tages gelaufen sein
const STABIL: Duration = Duration::from_secs(5 * 60);
const TAG: u64 = 86_400;
/// Höchstens so oft verdoppeln (5 min … 5 h 20 min)
const STUFEN: usize = 6;

/// Hilft ein Neustart? `bisher`: Neustarts wegen eines Absturzes am selben Tag
fn neu_starten(lief: Duration, bisher: usize) -> bool {
    lief >= STABIL * (1 << bisher.min(STUFEN))
}

/// Die Abstürze des letzten Tages (die Uhr kann falsch gehen: auch „in der Zukunft“ zählt, wenn es nah ist)
fn letzte(datei: &Path, jetzt: u64) -> Vec<u64> {
    let alle: Vec<u64> = std::fs::read(datei).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    alle.into_iter().filter(|t| t.abs_diff(jetzt) < TAG).collect()
}

/// Auf das Ende des Kerns warten. Endet er sauber (Ausschalten, Fenster zu), geschieht nichts.
pub async fn waechter(kern: JoinHandle<()>, datei: PathBuf, beenden: impl FnOnce()) {
    let start = tokio::time::Instant::now();
    let Err(e) = kern.await else { return };
    if !e.is_panic() {
        return;
    }
    let jetzt = crate::state::now_secs();
    let mut alle = letzte(&datei, jetzt);
    if !neu_starten(start.elapsed(), alle.len()) {
        log::error!("Der Kern ist abgestürzt, kurz nach dem Start oder zu oft: kein Neustart. Die Eltern-App bleibt erreichbar.");
        return;
    }
    alle.push(jetzt);
    if let Err(e) = serde_json::to_vec(&alle).map_err(std::io::Error::other).and_then(|b| crate::state::write_atomic(&datei, &b)) {
        log::warn!("Absturz nicht gemerkt: {e}");
    }
    log::error!("Der Kern ist abgestürzt: Die ZePoBox startet neu");
    beenden();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    async fn lauf(datei: &Path, minuten: u64, absturz: bool) -> bool {
        let ende = Cell::new(false);
        let kern = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(minuten * 60)).await;
            if absturz {
                panic!("absichtlich (Test)");
            }
        });
        waechter(kern, datei.to_path_buf(), || ende.set(true)).await;
        ende.get()
    }

    /// Kern absichtlich beenden: neu starten, wenn er vorher lief; gleich nach dem Start und zu oft nicht
    #[tokio::test(start_paused = true)]
    async fn absturz_startet_neu_aber_nicht_endlos() {
        let dir = std::env::temp_dir().join(format!("zepobox-absturz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let datei = dir.join("absturz.json");
        assert!(!lauf(&datei, 600, false).await, "sauber beendet ist kein Absturz");
        assert!(!lauf(&datei, 0, true).await && !lauf(&datei, 4, true).await, "gleich nach dem Start");
        assert!(!datei.exists());
        assert!(lauf(&datei, 6, true).await);
        assert!(!lauf(&datei, 6, true).await, "das zweite Mal am selben Tag braucht es mehr");
        assert!(lauf(&datei, 11, true).await && !lauf(&datei, 19, true).await && lauf(&datei, 21, true).await);
        // am nächsten Tag wieder von vorn, auch wenn die Datei beschädigt ist
        let gestern = crate::state::now_secs() - TAG - 60;
        std::fs::write(&datei, serde_json::to_vec(&[gestern; 5]).unwrap()).unwrap();
        assert!(lauf(&datei, 6, true).await);
        std::fs::write(&datei, "[1,").unwrap();
        assert!(lauf(&datei, 6, true).await);
        // Karte voll: trotzdem
        std::fs::remove_file(&datei).unwrap();
        std::fs::create_dir_all(datei.with_extension("neu").join("x")).unwrap();
        assert!(lauf(&datei, 6, true).await);
        // abgebrochen (Programm endet): kein Absturz
        let kern = tokio::spawn(std::future::pending::<()>());
        kern.abort();
        waechter(kern, datei, || panic!("kein Absturz")).await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
