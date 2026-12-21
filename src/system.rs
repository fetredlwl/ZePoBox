//! Was die Box am System einstellt: Lautstärke (PipeWire), Ausschalten, Display-Licht, Ein-/Aus-Taster.

use std::path::PathBuf;
use std::time::Duration;

use tokio::process::Command;

use crate::config::{PowerConfig, PowerKind};

/// Lautstärke für alles, was die Box spielt (auch Bluetooth-Kopfhörer): eine Stelle, nie über das Maximum
pub async fn set_volume(percent: u8, simulated: bool) {
    if simulated {
        log::info!("Lautstärke {percent} % (Ersatz)");
        return;
    }
    let value = format!("{:.2}", f32::from(percent.min(100)) / 100.0);
    match Command::new("wpctl").args(["set-volume", "@DEFAULT_AUDIO_SINK@", &value]).status().await {
        Ok(s) if s.success() => {}
        Ok(s) => log::warn!("wpctl set-volume: {s}"),
        Err(e) => log::warn!("wpctl fehlt? {e}"),
    }
}

/// Lautstärke am Ausgang in Prozent (None: unbekannt)
pub async fn get_volume(simulated: bool) -> Option<u8> {
    if simulated {
        return None;
    }
    let out = Command::new("wpctl").args(["get-volume", "@DEFAULT_AUDIO_SINK@"]).output().await.ok()?;
    parse_volume(&String::from_utf8_lossy(&out.stdout))
}

/// „Volume: 0.45“ (auch „Volume: 0.45 [MUTED]“) → 45
pub fn parse_volume(text: &str) -> Option<u8> {
    let v: f32 = text.split_whitespace().nth(1)?.parse().ok()?;
    Some((v * 100.0).round().clamp(0.0, 150.0) as u8)
}

/// Liest einen Namen vor (Tipp auf den Namen unter dem Cover, wie bei der MuPiBox).
/// Mit pico2wave (klingt freundlicher), sonst espeak-ng; fehlt beides, bleibt es still.
/// Es spricht gerade jemand (Ansagen laufen nacheinander, nie durcheinander)
static SPEAKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn speaking() -> bool {
    SPEAKING.try_lock().is_err()
}

/// Ein Text, der mit „-“ beginnt, wäre für pico2wave und espeak-ng eine Option (z. B. „-w Datei“ schriebe eine Datei)
fn speakable(text: &str) -> &str {
    text.trim_start_matches(|c: char| c == '-' || c.is_whitespace())
}

pub async fn say(text: &str, simulated: bool) {
    let _turn = SPEAKING.lock().await;
    let text = speakable(text);
    if text.is_empty() {
        return;
    }
    if simulated {
        log::info!("Vorlesen: {} Zeichen (Ersatz)", text.chars().count());
        return;
    }
    let wav = std::env::temp_dir().join("zepobox-sprache.wav");
    let wav_arg = wav.to_string_lossy().to_string();
    let pico = Command::new("pico2wave").args(["-l", "de-DE", "-w", &wav_arg, text]).status().await;
    if pico.is_ok_and(|s| s.success()) {
        let _ = Command::new("pw-play").arg(&wav_arg).status().await;
        let _ = tokio::fs::remove_file(&wav).await;
        return;
    }
    if let Err(e) = Command::new("espeak-ng").args(["-v", "de", text]).status().await {
        log::info!("Nichts zum Vorlesen da (pico2wave, espeak-ng): {e}");
    }
}

/// Box aus. Danach trennt die Hardware den Strom (MupiHAT über gpio-poweroff, später der Selbsthalte-Schalter).
pub async fn power_off(config: &PowerConfig) {
    match config.kind {
        PowerKind::Simulated => log::warn!("Box würde jetzt ausgehen (Ersatz: nichts passiert)"),
        PowerKind::Systemd => {
            log::warn!("Box geht aus");
            if let Err(e) = Command::new("systemctl").arg("poweroff").status().await {
                log::error!("systemctl poweroff: {e}");
            }
        }
    }
}

/// Box neu starten
pub async fn reboot(config: &PowerConfig) {
    match config.kind {
        PowerKind::Simulated => log::warn!("Box würde jetzt neu starten (Ersatz: nichts passiert)"),
        PowerKind::Systemd => {
            log::warn!("Box startet neu");
            if let Err(e) = Command::new("systemctl").arg("reboot").status().await {
                log::error!("systemctl reboot: {e}");
            }
        }
    }
}

/// Wert für `brightness` bei `percent` Prozent von `max` (nie 0, solange das Licht an sein soll)
pub fn brightness_value(max: u32, percent: u8) -> u32 {
    (max * u32::from(percent.min(100))).div_ceil(100).clamp(1, max.max(1))
}

/// Display-Licht an (mit `percent` Prozent Helligkeit) oder aus. Gibt es keine Steuerung (oder fehlt das Recht),
/// bleibt nur der schwarze Schirm.
pub fn set_backlight(on: bool, percent: u8, simulated: bool) {
    if simulated {
        log::info!("Display-Licht {}", if on { format!("an ({percent} %)") } else { "aus".into() });
        return;
    }
    let Ok(dir) = std::fs::read_dir("/sys/class/backlight") else { return };
    for entry in dir.flatten() {
        let path: PathBuf = entry.path();
        let max: u32 = std::fs::read_to_string(path.join("max_brightness")).ok().and_then(|m| m.trim().parse().ok()).unwrap_or(255);
        if on {
            // Wie die MuPiBox (ab Werk 100 %): Nach dem Einschalten steht das Licht oft gedimmt, und gedimmt
            // flackert die Beleuchtung mancher Displays (Waveshare) sichtbar. Darum immer ausdrücklich setzen.
            let want = brightness_value(max, percent).to_string();
            let before = std::fs::read_to_string(path.join("brightness")).unwrap_or_default();
            if before.trim() != want {
                log::info!("Display-Licht: Helligkeit {} von {max}, stelle auf {want} ({percent} %, {})", before.trim(), path.display());
                if let Err(e) = std::fs::write(path.join("brightness"), &want) {
                    log::warn!("Display-Licht: Helligkeit nicht gesetzt ({}): {e}", path.display());
                }
            }
        }
        // bl_power: 0 = an, 4 = aus
        if std::fs::write(path.join("bl_power"), if on { "0" } else { "4" }).is_ok() {
            continue;
        }
        if !on && let Err(e) = std::fs::write(path.join("brightness"), "0") {
            log::debug!("{}: {e}", path.display());
        }
    }
}

/// Wartet auf einen langen Druck des Ein-/Aus-Tasters (MupiHAT: GPIO 17, gedrückt = 0) und meldet ihn.
/// Nutzt gpiomon/gpioget aus libgpiod 2 (Raspberry Pi OS Trixie).
pub async fn watch_power_button(config: PowerConfig, on_hold: impl Fn() + Send + 'static) {
    let Some(pin) = config.button_gpio else { return };
    if config.kind == PowerKind::Simulated {
        return;
    }
    let pin = pin.to_string();
    let hold = Duration::from_secs(u64::from(config.button_hold_seconds.max(1)));
    loop {
        let waited = Command::new("gpiomon")
            .args(["--chip", "gpiochip0", "--num-events=1", "--edges=falling", "--quiet", &pin])
            .stdout(std::process::Stdio::null())
            .status()
            .await;
        match waited {
            Ok(s) if s.success() => {}
            Ok(s) => {
                log::warn!("gpiomon: {s}, Taster wird nicht beobachtet");
                tokio::time::sleep(Duration::from_secs(30)).await;
                continue;
            }
            Err(e) => {
                log::warn!("gpiomon fehlt? {e}");
                return;
            }
        }
        // Gedrückt halten?
        let start = tokio::time::Instant::now();
        let mut held = true;
        while start.elapsed() < hold {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let out = Command::new("gpioget").args(["--chip", "gpiochip0", "--numeric", &pin]).output().await;
            if !matches!(out, Ok(o) if String::from_utf8_lossy(&o.stdout).trim() == "0") {
                held = false;
                break;
            }
        }
        if held {
            on_hold();
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brightness_values() {
        assert_eq!(brightness_value(255, 100), 255);
        assert_eq!(brightness_value(255, 40), 102);
        assert_eq!(brightness_value(31, 10), 4);
        assert_eq!(brightness_value(1, 10), 1);
        assert_eq!(brightness_value(0, 50), 1);
    }

    #[test]
    fn spoken_text_is_never_an_option() {
        assert_eq!(speakable("-w /var/lib/zepobox/media.json"), "w /var/lib/zepobox/media.json");
        assert_eq!(speakable(" --stdin"), "stdin");
        assert_eq!(speakable("Gute Nacht - schlaf gut"), "Gute Nacht - schlaf gut");
    }

    #[test]
    fn volume_from_wpctl() {
        assert_eq!(parse_volume("Volume: 0.45\n"), Some(45));
        assert_eq!(parse_volume("Volume: 1.00 [MUTED]"), Some(100));
        assert_eq!(parse_volume(""), None);
    }
}
