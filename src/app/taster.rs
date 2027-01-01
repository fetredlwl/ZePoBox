//! Der Ein-/Aus-Taster schaltet auch dann aus, wenn der Kern abgestürzt ist und niemand mehr seine Befehle annimmt
//! (`absturz.rs`: gleich nach dem Start wird nicht neu gestartet).

use std::future::Future;
use std::time::Duration;

use tokio::sync::mpsc::UnboundedSender;

use super::Command;
use crate::config::Config;

/// Lang gedrückt. Lebt der Kern, entscheidet er; sonst geht die Box direkt aus, nach einem laufenden Update (auf das
/// Betriebssystem wartet auch dieser Weg nur begrenzt)
pub(super) async fn gehalten<F: Future>(config: &Config, kern: &UnboundedSender<Command>, aus: impl FnOnce() -> F) {
    if kern.send(Command::PowerButton).is_ok() {
        return;
    }
    let datei = super::aus_nach_update_datei(config);
    let system = Some((std::time::Instant::now(), super::SYSTEM_VON_HAND));
    if super::update_haelt_auf(config, system).await.is_some() {
        log::warn!("Ausschalten (Taster, ohne Kern) wartet auf das Update");
        // (startet das Programm nach dem Update neu, holt es das Ausschalten nach)
        if let Err(e) = std::fs::write(&datei, "aus") {
            log::warn!("Ausschalten nach dem Update merken: {e}");
        }
        while super::update_haelt_auf(config, system).await.is_some() {
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }
    let _ = std::fs::remove_file(&datei);
    log::warn!("Ausschalten (Taster, ohne Kern)");
    aus().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn box_(name: &str) -> Config {
        let dir = std::env::temp_dir().join(format!("zepobox-taster-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Config { simulate: true, data_dir: dir.clone(), runtime_dir: dir, ..Config::default() }
    }

    #[tokio::test]
    async fn taster_schaltet_auch_ohne_kern_aus() {
        let c = box_("weg");
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        drop(rx);
        let aus = Cell::new(0);
        gehalten(&c, &tx, || async { aus.set(aus.get() + 1) }).await;
        assert_eq!(aus.get(), 1);
        let _ = std::fs::remove_dir_all(&c.data_dir);
    }

    #[tokio::test]
    async fn taster_ohne_kern_wartet_auf_das_update() {
        let c = box_("update");
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        drop(rx);
        let dienst = c.runtime_dir.join("sim-update-dienst-laeuft");
        std::fs::write(&dienst, "").unwrap();
        let aus = Cell::new(0);
        let warten = gehalten(&c, &tx, || async { aus.set(aus.get() + 1) });
        tokio::pin!(warten);
        assert!(tokio::time::timeout(Duration::from_millis(600), &mut warten).await.is_err());
        assert_eq!(aus.get(), 0, "mitten im Update ausgeschaltet");
        assert!(crate::app::aus_nach_update_datei(&c).exists(), "der Wunsch ist nicht gemerkt");
        std::fs::remove_file(&dienst).unwrap();
        warten.await;
        assert_eq!(aus.get(), 1);
        assert!(!crate::app::aus_nach_update_datei(&c).exists());
        let _ = std::fs::remove_dir_all(&c.data_dir);
    }

    /// Lebt der Kern, bekommt er den Befehl genau einmal, und niemand schaltet an ihm vorbei aus
    #[tokio::test]
    async fn taster_mit_kern_schaltet_nur_einmal_aus() {
        let c = box_("lebt");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let aus = Cell::new(0);
        gehalten(&c, &tx, || async { aus.set(aus.get() + 1) }).await;
        assert!(matches!(rx.try_recv(), Ok(Command::PowerButton)) && rx.try_recv().is_err());
        assert_eq!(aus.get(), 0);
        let _ = std::fs::remove_dir_all(&c.data_dir);
    }
}
