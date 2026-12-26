//! Bluetooth-Kopfhörer über BlueZ (`bluetoothctl`): an/aus, gekoppelte Geräte, suchen, koppeln, entfernen,
//! verbinden. Wie die Bluetooth-Seite der MuPiBox.
//!
//! Der Ton wechselt von selbst: Ist ein Kopfhörer verbunden, nimmt PipeWire ihn als Ausgang; wird er getrennt,
//! spielt wieder der Lautsprecher. „Hören mit“ verbindet bzw. trennt deshalb nur den Kopfhörer.

use std::time::Duration;

use tokio::process::Command;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Device {
    pub mac: String,
    pub name: String,
    pub connected: bool,
    /// Akku in Prozent, wenn das Gerät ihn meldet (nur verbunden)
    pub battery: Option<u8>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BtStatus {
    pub powered: bool,
    pub paired: Vec<Device>,
}

/// Nur echte Adressen (AA:BB:CC:DD:EE:FF) gehen an bluetoothctl
pub fn valid_mac(mac: &str) -> bool {
    let parts: Vec<&str> = mac.split(':').collect();
    parts.len() == 6 && parts.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Farb-Codes und Eingabe-Aufforderungen aus der Ausgabe von bluetoothctl entfernen
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if c != '\u{1}' && c != '\u{2}' && c != '\r' {
            out.push(c);
        }
    }
    out
}

/// Geräte aus `bluetoothctl devices …` („Device AA:BB:… Name“). Geräte ohne Namen (der Name ist die Adresse)
/// sind für Eltern nicht zu erkennen und fallen weg.
pub fn parse_devices(text: &str) -> Vec<Device> {
    let mut out: Vec<Device> = Vec::new();
    for line in strip_ansi(text).lines() {
        // (Änderungen und gelöschte Geräte während der Suche sind keine Einträge)
        if line.contains("[CHG]") || line.contains("[DEL]") {
            continue;
        }
        let Some(at) = line.find("Device ") else { continue };
        let rest = &line[at + 7..];
        let mut parts = rest.splitn(2, ' ');
        let mac = parts.next().unwrap_or_default().trim().to_string();
        let name = parts.next().unwrap_or_default().trim().to_string();
        if !valid_mac(&mac) || name.is_empty() || name.replace('-', ":") == mac {
            continue;
        }
        if !out.iter().any(|d| d.mac == mac) {
            out.push(Device { mac, name, ..Device::default() });
        }
    }
    out
}

/// Wert einer Zeile „Schlüssel: Wert“ aus `bluetoothctl show` / `info`
pub fn field(text: &str, key: &str) -> Option<String> {
    strip_ansi(text).lines().find_map(|l| l.trim().strip_prefix(key).and_then(|r| r.strip_prefix(':')).map(|v| v.trim().to_string()))
}

/// Akku aus `bluetoothctl info` („Battery Percentage: 0x50 (80)“). Viele Kopfhörer melden ihn in 10er-Schritten,
/// manche gar nicht.
pub fn battery(info: &str) -> Option<u8> {
    let value = field(info, "Battery Percentage")?;
    let percent = value.split_once('(')?.1.split(')').next()?.trim().parse::<u8>().ok()?;
    (percent <= 100).then_some(percent)
}

#[derive(Clone)]
pub struct Bt {
    simulated: bool,
    sim: std::sync::Arc<std::sync::Mutex<SimBt>>,
    /// Von Hand getrennt: dann nicht von selbst wieder verbinden
    parted: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

struct SimBt {
    powered: bool,
    paired: Vec<Device>,
}

async fn run(args: &[&str], timeout: Duration) -> anyhow::Result<String> {
    let out = tokio::time::timeout(timeout, Command::new("bluetoothctl").args(args).kill_on_drop(true).output())
        .await
        .map_err(|_| anyhow::anyhow!("bluetoothctl antwortet nicht"))??;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        anyhow::bail!("bluetoothctl {}: {}", args.first().unwrap_or(&""), strip_ansi(text.lines().last().unwrap_or_default()));
    }
    Ok(text)
}

impl Bt {
    pub fn new(simulated: bool) -> Bt {
        let sim = SimBt { powered: true, paired: vec![Device { mac: "00:11:22:33:44:55".into(), name: "Beispiel-Kopfhörer".into(), ..Device::default() }] };
        Bt { simulated, sim: std::sync::Arc::new(std::sync::Mutex::new(sim)), parted: Default::default() }
    }

    pub fn parted(&self) -> bool {
        self.parted.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn set_parted(&self, on: bool) {
        self.parted.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    pub async fn status(&self) -> BtStatus {
        if self.simulated {
            let sim = self.sim.lock().expect("sim");
            let mut paired = if sim.powered { sim.paired.clone() } else { Vec::new() };
            for d in &mut paired {
                d.battery = d.connected.then_some(80);
            }
            return BtStatus { powered: sim.powered, paired };
        }
        let show = run(&["show"], Duration::from_secs(5)).await.unwrap_or_default();
        let powered = field(&show, "Powered").as_deref() == Some("yes");
        let mut paired = parse_devices(&run(&["devices", "Paired"], Duration::from_secs(5)).await.unwrap_or_default());
        let connected = parse_devices(&run(&["devices", "Connected"], Duration::from_secs(5)).await.unwrap_or_default());
        for d in &mut paired {
            d.connected = connected.iter().any(|c| c.mac == d.mac);
            if d.connected {
                d.battery = battery(&run(&["info", &d.mac], Duration::from_secs(5)).await.unwrap_or_default());
            }
        }
        BtStatus { powered, paired }
    }

    pub async fn set_power(&self, on: bool) -> anyhow::Result<()> {
        if self.simulated {
            self.sim.lock().expect("sim").powered = on;
            return Ok(());
        }
        if on {
            // (nach dem Start ist der Funk manchmal per rfkill gesperrt)
            let _ = Command::new("rfkill").args(["unblock", "bluetooth"]).status().await;
        }
        run(&["power", if on { "on" } else { "off" }], Duration::from_secs(10)).await.map(|_| ())
    }

    /// Sucht neue Geräte (einige Sekunden) und gibt die noch nicht gekoppelten Kopfhörer und Lautsprecher zurück
    pub async fn scan(&self) -> anyhow::Result<Vec<Device>> {
        if self.simulated {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let sim = self.sim.lock().expect("sim");
            let found = vec![Device { mac: "66:77:88:99:AA:BB".into(), name: "Beispiel-Lautsprecher".into(), ..Device::default() }];
            return Ok(found.into_iter().filter(|d| !sim.paired.iter().any(|p| p.mac == d.mac)).collect());
        }
        let _ = run(&["--timeout", "12", "scan", "on"], Duration::from_secs(20)).await;
        let all = parse_devices(&run(&["devices"], Duration::from_secs(5)).await?);
        let paired = parse_devices(&run(&["devices", "Paired"], Duration::from_secs(5)).await.unwrap_or_default());
        let mut out = Vec::new();
        for d in all.into_iter().filter(|d| !paired.iter().any(|p| p.mac == d.mac)) {
            let info = run(&["info", &d.mac], Duration::from_secs(5)).await.unwrap_or_default();
            // nur Geräte für Ton (Kopfhörer, Lautsprecher); unbekannte Art: zeigen, damit nichts fehlt
            let icon = field(&info, "Icon").unwrap_or_default();
            if icon.is_empty() || icon.starts_with("audio") {
                out.push(d);
            }
        }
        Ok(out)
    }

    /// Koppeln, vertrauen (verbindet sich später von selbst) und verbinden
    /// Koppeln und gleich verbinden. `Ok(false)`: gekoppelt, aber (noch) nicht verbunden.
    pub async fn pair(&self, mac: &str) -> anyhow::Result<bool> {
        anyhow::ensure!(valid_mac(mac), "keine Bluetooth-Adresse");
        if self.simulated {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let mut sim = self.sim.lock().expect("sim");
            if !sim.paired.iter().any(|d| d.mac == mac) {
                sim.paired.push(Device { mac: mac.into(), name: "Beispiel-Lautsprecher".into(), connected: true, battery: None });
            }
            return Ok(true);
        }
        // (nur „pairable“ speichert BlueZ die Kopplung dauerhaft; sonst musste man immer wieder neu koppeln)
        let _ = run(&["pairable", "on"], Duration::from_secs(5)).await;
        run(&["--agent", "NoInputNoOutput", "--timeout", "25", "pair", mac], Duration::from_secs(35)).await?;
        run(&["trust", mac], Duration::from_secs(10)).await?;
        if nicht_gespeichert(&run(&["info", mac], Duration::from_secs(5)).await.unwrap_or_default()) {
            log::warn!("Bluetooth: gekoppelt, aber BlueZ hat die Kopplung nicht gespeichert (Bonded: no)");
        }
        match self.connect(mac).await {
            Ok(()) => Ok(true),
            Err(e) => {
                log::warn!("Bluetooth: gekoppelt, aber nicht verbunden: {e:#}");
                Ok(false)
            }
        }
    }

    pub async fn connect(&self, mac: &str) -> anyhow::Result<()> {
        anyhow::ensure!(valid_mac(mac), "keine Bluetooth-Adresse");
        self.set_parted(false);
        if self.simulated {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            for d in &mut self.sim.lock().expect("sim").paired {
                d.connected = d.mac == mac;
            }
            return Ok(());
        }
        verbinden(mac, async |args: &[&str], timeout| run(args, timeout).await).await
    }

    pub async fn disconnect(&self, mac: &str) -> anyhow::Result<()> {
        anyhow::ensure!(valid_mac(mac), "keine Bluetooth-Adresse");
        self.set_parted(true);
        if self.simulated {
            for d in &mut self.sim.lock().expect("sim").paired {
                d.connected = false;
            }
            return Ok(());
        }
        run(&["disconnect", mac], Duration::from_secs(10)).await.map(|_| ())
    }

    pub async fn remove(&self, mac: &str) -> anyhow::Result<()> {
        anyhow::ensure!(valid_mac(mac), "keine Bluetooth-Adresse");
        if self.simulated {
            self.sim.lock().expect("sim").paired.retain(|d| d.mac != mac);
            return Ok(());
        }
        run(&["remove", mac], Duration::from_secs(10)).await.map(|_| ())
    }
}

/// Verbinden, und danach nachsehen: Läuft das Zeitlimit ab, weil kein Kopfhörer antwortet, meldet bluetoothctl keinen
/// Fehler. Manche trennen sich auch gleich wieder
async fn verbinden(mac: &str, rufen: impl AsyncFn(&[&str], Duration) -> anyhow::Result<String>) -> anyhow::Result<()> {
    let text = rufen(&["--timeout", "15", "connect", mac], Duration::from_secs(25)).await?;
    if strip_ansi(&text).contains("Failed") {
        anyhow::bail!("nicht verbunden");
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let info = rufen(&["info", mac], Duration::from_secs(5)).await?;
    anyhow::ensure!(field(&info, "Connected").as_deref() == Some("yes"), "nicht verbunden");
    Ok(())
}

/// BlueZ ab 5.66 unterscheidet gekoppelt und gespeichert: „Bonded: no“ ist nach dem nächsten Start vergessen
fn nicht_gespeichert(info: &str) -> bool {
    field(info, "Bonded").as_deref() == Some("no")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kopplung_gespeichert() {
        assert!(nicht_gespeichert("Device 00:11:22:33:44:55 (public)\n\tPaired: yes\n\tBonded: no\n\tTrusted: yes\n"));
        assert!(!nicht_gespeichert("Device 00:11:22:33:44:55 (public)\n\tPaired: yes\n\tBonded: yes\n"));
        assert!(!nicht_gespeichert("Device 00:11:22:33:44:55\n\tPaired: yes\n"), "ältere BlueZ kennen das Feld nicht");
    }

    /// Rückmeldung 26.12.2026: „Bluetooth von selbst verbunden“ stand jede Minute im Protokoll, ohne dass ein Kopfhörer an war
    #[tokio::test(start_paused = true)]
    async fn verbunden_ist_nur_was_wirklich_verbunden_ist() {
        const MAC: &str = "00:11:22:33:44:55";
        let versuch = async |antwort: &str, danach: Option<&str>| {
            verbinden(MAC, async |args: &[&str], _| match args {
                ["--timeout", "15", "connect", MAC] => Ok(antwort.to_string()),
                ["info", MAC] => danach.map(|d| format!("Device {MAC} (public)\n\tPaired: yes\n\tConnected: {d}\n")).ok_or_else(|| anyhow::anyhow!("bluetoothctl antwortet nicht")),
                _ => panic!("{args:?}"),
            })
            .await
            .is_ok()
        };
        let versucht = "Attempting to connect to 00:11:22:33:44:55\n";
        assert!(!versuch(versucht, Some("no")).await, "Zeitlimit ohne Antwort");
        assert!(!versuch(&format!("{versucht}Failed to connect: org.bluez.Error.Failed br-connection-page-timeout\n"), Some("no")).await);
        let geklappt = format!("{versucht}[CHG] Device 00:11:22:33:44:55 Connected: yes\nConnection successful\n");
        assert!(versuch(&geklappt, Some("yes")).await);
        assert!(!versuch(&geklappt, Some("no")).await, "gleich wieder weg");
        assert!(!versuch(&geklappt, None).await, "nicht nachzusehen");
    }

    #[test]
    fn macs() {
        assert!(valid_mac("00:1A:2b:33:44:55"));
        assert!(!valid_mac("00:1A:2b:33:44"));
        assert!(!valid_mac("--help"));
        assert!(!valid_mac("00:1A:2b:33:44:5G"));
    }

    #[test]
    fn devices_from_output() {
        let text = "\u{1b}[0;94m[bluetooth]\u{1b}[0m# Device 00:11:22:33:44:55 Kopfhörer Lumi\nDevice 66:77:88:99:AA:BB 66-77-88-99-AA-BB\nDevice 66:77:88:99:AA:CC\nDevice 00:11:22:33:44:55 Kopfhörer Lumi\n[CHG] Device 11:22:33:44:55:66 RSSI: -60\n[NEW] Device 11:22:33:44:55:66 Box\n";
        let list = parse_devices(text);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Kopfhörer Lumi");
        assert_eq!(list[1].mac, "11:22:33:44:55:66");
        assert_eq!(list[1].name, "Box");
    }

    #[test]
    fn fields() {
        let show = "Controller AA:BB:CC:DD:EE:FF (public)\n\tName: box\n\tPowered: yes\n";
        assert_eq!(field(show, "Powered").as_deref(), Some("yes"));
        assert_eq!(field(show, "Pairable"), None);
        assert_eq!(battery("Device 00:11:22:33:44:55 (public)\n\tConnected: yes\n\tBattery Percentage: 0x50 (80)\n"), Some(80));
        assert_eq!(battery("\tBattery Percentage: 0xff (255)\n"), None);
        assert_eq!(battery(show), None);
    }
}
