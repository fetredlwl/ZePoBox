//! Messen: Temperatur, Speicher, Strom, WLAN-Signal, Tongerät. Nur Zahlen, in Stufen gerundet.
//! Am PC (Windows) gibt es die Quellen nicht: dann bleiben die Werte leer.

use std::path::Path;

use super::ereignis::{Board, Display, SignalStufe, stufe};

/// Rohwerte einer Messung (vor dem Vergleich mit der letzten)
#[derive(Debug, Clone, Default)]
pub struct Messung {
    pub temp_c: Option<u32>,
    pub ram_frei_mb: Option<u32>,
    pub last10: Option<u32>,
    /// `vcgencmd get_throttled`: (Unterspannung jetzt, seit Start, gedrosselt jetzt)
    pub strom: Option<(bool, bool, bool)>,
    pub signal: Option<SignalStufe>,
    pub ton_laeuft: Option<bool>,
    pub oom_kills: Option<u32>,
}

pub async fn messen() -> Messung {
    Messung {
        temp_c: lesen("/sys/class/thermal/thermal_zone0/temp").and_then(|s| s.trim().parse::<u64>().ok()).map(|m| stufe(m / 1000, 5) as u32),
        ram_frei_mb: lesen("/proc/meminfo").and_then(|s| ram_frei(&s)).map(|mb| stufe(mb, 25) as u32),
        last10: lesen("/proc/loadavg").and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok()).map(|l| stufe((l * 10.0) as u64, 5) as u32),
        strom: gedrosselt().await,
        signal: lesen("/proc/net/wireless").and_then(|s| signal(&s)),
        ton_laeuft: ton_laeuft(),
        oom_kills: oom_kills(),
    }
}

fn lesen(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

pub fn ram_frei(meminfo: &str) -> Option<u64> {
    meminfo.lines().find(|l| l.starts_with("MemAvailable:"))?.split_whitespace().nth(1)?.parse::<u64>().ok().map(|kb| kb / 1024)
}

/// `/proc/net/wireless`: Signal der ersten Schnittstelle in dBm → Stufe
pub fn signal(text: &str) -> Option<SignalStufe> {
    let zeile = text.lines().nth(2)?;
    let level: f64 = zeile.split_whitespace().nth(3)?.trim_end_matches('.').parse().ok()?;
    Some(if level >= -60.0 {
        SignalStufe::Gut
    } else if level >= -70.0 {
        SignalStufe::Mittel
    } else {
        SignalStufe::Schwach
    })
}

/// `throttled=0x50005` → (Unterspannung jetzt, Unterspannung seit Start, gedrosselt jetzt)
pub fn throttled(text: &str) -> Option<(bool, bool, bool)> {
    let hex = text.trim().strip_prefix("throttled=0x")?;
    let bits = u32::from_str_radix(hex, 16).ok()?;
    Some((bits & 0x1 != 0, bits & 0x10000 != 0, bits & 0x4 != 0 || bits & 0x8 != 0))
}

/// War der Strom seit dem Start einmal zu schwach? (None: nicht zu messen)
pub async fn unterspannung() -> Option<bool> {
    gedrosselt().await.map(|(jetzt, seit_start, _)| jetzt || seit_start)
}

async fn gedrosselt() -> Option<(bool, bool, bool)> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(3), tokio::process::Command::new("vcgencmd").arg("get_throttled").kill_on_drop(true).output())
        .await
        .ok()?
        .ok()?;
    throttled(&String::from_utf8_lossy(&out.stdout))
}

/// Spielt ein Tongerät gerade? (ALSA: irgendein Wiedergabe-Kanal im Zustand RUNNING)
fn ton_laeuft() -> Option<bool> {
    let karten = std::fs::read_dir("/proc/asound").ok()?;
    let mut gesehen = false;
    for karte in karten.flatten() {
        let name = karte.file_name().to_string_lossy().to_string();
        if !name.starts_with("card") {
            continue;
        }
        for pcm in std::fs::read_dir(karte.path()).ok()?.flatten() {
            let pname = pcm.file_name().to_string_lossy().to_string();
            if !(pname.starts_with("pcm") && pname.ends_with('p')) {
                continue;
            }
            for sub in std::fs::read_dir(pcm.path()).into_iter().flatten().flatten() {
                if let Ok(status) = std::fs::read_to_string(sub.path().join("status")) {
                    gesehen = true;
                    if status.contains("state: RUNNING") {
                        return Some(true);
                    }
                }
            }
        }
    }
    gesehen.then_some(false)
}

/// Zähler „oom_kill“ der eigenen cgroup (ZePoBox, Soloist und mpv laufen im selben Dienst)
fn oom_kills() -> Option<u32> {
    let cg = lesen("/proc/self/cgroup")?;
    let pfad = cg.lines().find_map(|l| l.strip_prefix("0::"))?;
    let events = lesen(&format!("/sys/fs/cgroup{}/memory.events", pfad.trim()))?;
    events.lines().find_map(|l| l.strip_prefix("oom_kill "))?.trim().parse().ok()
}

pub fn board() -> Board {
    if !cfg!(target_os = "linux") {
        return Board::Pc;
    }
    let model = lesen("/proc/device-tree/model").unwrap_or_default();
    board_aus(&model)
}

pub fn board_aus(model: &str) -> Board {
    if model.contains("Zero 2") {
        Board::Zero2w
    } else if model.contains("Raspberry Pi 3") {
        Board::Pi3
    } else if model.contains("Raspberry Pi 4") {
        Board::Pi4
    } else if model.contains("Raspberry Pi 5") {
        Board::Pi5
    } else {
        Board::Sonstiges
    }
}

/// Display und MupiHAT aus den Optionen der Installation
pub fn hardware() -> (Display, bool) {
    let conf = lesen("/etc/zepobox/install.conf").unwrap_or_default();
    hardware_aus(&conf)
}

pub fn hardware_aus(conf: &str) -> (Display, bool) {
    let wert = |k: &str| conf.lines().find_map(|l| l.strip_prefix(k)).map(str::trim).unwrap_or("");
    let display = match wert("DISPLAY_MODEL=") {
        "ws-43" => Display::Ws43,
        "" => Display::Keins,
        _ => Display::Sonstiges,
    };
    (display, wert("MUPIHAT=") == "1")
}

/// Alter einer Datei in Tagen (Soloist-Build)
pub fn alter_tage(path: &Path) -> Option<u16> {
    let alter = std::fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()?;
    Some((alter.as_secs() / 86_400).min(999) as u16)
}

/// Ist das Internet erreichbar? (Namensauflösung eines festen Dienstes, kein Inhalt der Familie)
pub async fn internet() -> bool {
    let probe = tokio::net::lookup_host("api.spotify.com:443");
    match tokio::time::timeout(std::time::Duration::from_secs(4), probe).await {
        Ok(Ok(mut a)) => a.next().is_some(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn werte_lesen() {
        assert_eq!(throttled("throttled=0x50005\n"), Some((true, true, true)));
        assert_eq!(throttled("throttled=0x0"), Some((false, false, false)));
        assert_eq!(throttled("Fehler"), None);
        let w = "Inter-| sta-|   Quality        |   Discarded packets\n face | tus | link level noise |  nwid  crypt\n  wlan0: 0000   54.  -56.  -256        0      0\n";
        assert_eq!(signal(w), Some(SignalStufe::Gut));
        assert_eq!(ram_frei("MemTotal: 400000 kB\nMemAvailable:   102400 kB\n"), Some(100));
        assert_eq!(board_aus("Raspberry Pi Zero 2 W Rev 1.0"), Board::Zero2w);
        assert_eq!(board_aus("Raspberry Pi 3 Model B Plus Rev 1.3"), Board::Pi3);
        assert_eq!(hardware_aus("DISPLAY_MODEL=ws-43\nMUPIHAT=1\n"), (Display::Ws43, true));
        assert_eq!(hardware_aus(""), (Display::Keins, false));
    }
}
