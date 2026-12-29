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

/// Geräte aus `bluetoothctl devices …` („Device AA:BB:… Name“). Kennt BlueZ den Namen nicht (dort steht dann die Adresse),
/// ist er hier leer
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
        if !valid_mac(&mac) {
            continue;
        }
        let name = if name.replace('-', ":").eq_ignore_ascii_case(&mac) { String::new() } else { name };
        if !out.iter().any(|d| d.mac == mac) {
            out.push(Device { mac, name, ..Device::default() });
        }
    }
    out
}

/// So heißt ein Gerät, dessen Namen die Box nicht kennt (mit dem Ende seiner Adresse, falls es mehrere sind)
fn mit_namen(mut d: Device) -> Device {
    if d.name.is_empty() {
        d.name = format!("Unbekanntes Tongerät {}", d.mac.get(12..).unwrap_or_default());
    }
    d
}

/// Ist es ein Gerät für Ton? (None: Das sagt es nicht)
fn fuer_ton(info: &str) -> Option<bool> {
    let icon = field(info, "Icon").unwrap_or_default();
    // (Klasse „Audio/Video“; Dienste: Audio Sink, Headset, Freisprechen)
    let klasse = field(info, "Class").and_then(|c| u32::from_str_radix(c.split_whitespace().next()?.trim_start_matches("0x"), 16).ok());
    if icon.starts_with("audio") || klasse.is_some_and(|c| (c >> 8) & 0x1f == 4) || ["0000110b-", "00001108-", "0000111e-"].iter().any(|u| info.contains(u)) {
        return Some(true);
    }
    (!icon.is_empty()).then_some(false)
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
    funk: std::sync::Arc<Funk>,
}

/// Der Funk kann nur eines zugleich gut: Sucht oder koppelt jemand (Display oder Eltern-App), wartet das Verbinden von
/// selbst. Sonst rief die Box alle 30 s bis zu 15 s lang nach einem Kopfhörer, der aus ist, mitten in der Suche
#[derive(Default)]
struct Funk {
    belegt: std::sync::atomic::AtomicU32,
    beginnt: tokio::sync::Notify,
    /// Zuletzt entfernt (bleibt im Speicher): Findet die Suche es wieder?
    entfernt: std::sync::Mutex<Option<String>>,
}

struct Belegt(std::sync::Arc<Funk>);

impl Drop for Belegt {
    fn drop(&mut self) {
        self.0.belegt.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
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
        Bt { simulated, sim: std::sync::Arc::new(std::sync::Mutex::new(sim)), parted: Default::default(), funk: Default::default() }
    }

    fn belegen(&self) -> Belegt {
        self.funk.belegt.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.funk.beginnt.notify_waiters();
        Belegt(self.funk.clone())
    }

    fn belegt(&self) -> bool {
        self.funk.belegt.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    fn entfernt(&self) -> Option<String> {
        self.funk.entfernt.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn entfernt_merken(&self, mac: Option<&str>) {
        *self.funk.entfernt.lock().unwrap_or_else(|e| e.into_inner()) = mac.map(str::to_string);
    }

    /// Von selbst verbinden. None: Es sucht oder koppelt gerade jemand, oder das Gerät ist inzwischen entfernt
    pub async fn von_selbst(&self, mac: &str) -> Option<bool> {
        let beginnt = self.funk.beginnt.notified();
        tokio::pin!(beginnt);
        beginnt.as_mut().enable();
        if self.belegt() || self.entfernt().as_deref() == Some(mac) {
            return None;
        }
        tokio::select! {
            r = self.connect(mac) => Some(r.is_ok()),
            () = &mut beginnt => {
                // (BlueZ riefe sonst weiter)
                if !self.simulated {
                    let _ = run(&["disconnect", mac], Duration::from_secs(5)).await;
                }
                None
            }
        }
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
        BtStatus { powered, paired: paired.into_iter().map(mit_namen).collect() }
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
        let _belegt = self.belegen();
        if self.simulated {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let sim = self.sim.lock().expect("sim");
            let found = vec![Device { mac: "66:77:88:99:AA:BB".into(), name: "Beispiel-Lautsprecher".into(), ..Device::default() }];
            return Ok(found.into_iter().filter(|d| !sim.paired.iter().any(|p| p.mac == d.mac)).collect());
        }
        let entfernt = self.entfernt();
        let (liste, zahlen) = suchen(entfernt.as_deref(), async |args: &[&str], timeout| run(args, timeout).await).await?;
        log::info!("Bluetooth-Suche: {zahlen:?}");
        crate::diagnose::ereignis(zahlen);
        Ok(liste)
    }

    /// Koppeln, vertrauen (verbindet sich später von selbst) und verbinden
    /// Koppeln und gleich verbinden. `Ok(false)`: gekoppelt, aber (noch) nicht verbunden.
    pub async fn pair(&self, mac: &str) -> anyhow::Result<bool> {
        anyhow::ensure!(valid_mac(mac), "keine Bluetooth-Adresse");
        let _belegt = self.belegen();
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
        self.entfernt_merken(None);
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
        run(&["remove", mac], Duration::from_secs(10)).await?;
        self.entfernt_merken(Some(mac));
        Ok(())
    }
}

/// So lange sucht die Box. Kopfhörer melden sich in der ersten Runde (rund 10 s), ihren Namen erfragt BlueZ erst danach
const SUCHEN: &str = "20";
/// So lange höchstens nachsehen, was die Geräte ohne Namen sind (in der Nachbarschaft funken oft Dutzende)
const NACHSEHEN_MAX: Duration = Duration::from_secs(10);

/// Suchen und aussortieren. Ein Tongerät ohne Namen gehört dazu: Nach dem Entfernen kennt BlueZ den Namen nicht mehr, und
/// die Box verschwieg es dann (Rückmeldung 28.12.2026). Dazu Zahlen für die Diagnose, ohne Namen und Adressen
async fn suchen(entfernt: Option<&str>, rufen: impl AsyncFn(&[&str], Duration) -> anyhow::Result<String>) -> anyhow::Result<(Vec<Device>, crate::diagnose::ereignis::Ereignis)> {
    use crate::diagnose::ereignis::{Ereignis, Wiedergefunden};
    let suche = rufen(&["--timeout", SUCHEN, "scan", "on"], Duration::from_secs(30)).await;
    let gescheitert = suche.as_ref().map_or(true, |t| t.contains("Failed to start discovery"));
    if gescheitert {
        log::warn!("Bluetooth: Die Suche ließ sich nicht starten");
    }
    let alle = parse_devices(&rufen(&["devices"], Duration::from_secs(5)).await?);
    let gekoppelt = parse_devices(&rufen(&["devices", "Paired"], Duration::from_secs(5)).await.unwrap_or_default());
    let mut neu: Vec<Device> = alle.into_iter().filter(|d| !gekoppelt.iter().any(|p| p.mac == d.mac)).collect();
    // (die mit Namen zuerst, falls die Zeit nicht für alle reicht; das zuletzt entfernte ganz vorn)
    neu.sort_by_key(|d| (Some(d.mac.as_str()) != entfernt, d.name.is_empty()));
    let ende = tokio::time::Instant::now() + NACHSEHEN_MAX;
    let (mut liste, mut ohne_namen, mut kein_ton, mut wieder) = (Vec::new(), 0, 0, entfernt.map(|_| Wiedergefunden::Nein));
    let gesamt = neu.len() as u32;
    for d in neu {
        if d.name.is_empty() && tokio::time::Instant::now() >= ende {
            break;
        }
        let ton = fuer_ton(&rufen(&["info", &d.mac], Duration::from_secs(5)).await.unwrap_or_default());
        // (mit Namen: unbekannte Art zeigen, damit nichts fehlt; ohne Namen nur, was sicher für Ton ist)
        let zeigen = ton.unwrap_or(!d.name.is_empty());
        if Some(d.mac.as_str()) == entfernt {
            wieder = Some(match (zeigen, d.name.is_empty()) {
                (false, _) => Wiedergefunden::Aussortiert,
                (true, true) => Wiedergefunden::OhneNamen,
                (true, false) => Wiedergefunden::Ja,
            });
        }
        if !zeigen {
            kein_ton += 1;
            continue;
        }
        ohne_namen += u32::from(d.name.is_empty());
        liste.push(mit_namen(d));
    }
    Ok((liste, Ereignis::BtSuche { gescheitert, gesamt, kein_ton, ohne_namen, entferntes: wieder }))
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

    /// Rückmeldung 28.12.2026: in der Eltern-App entfernt, danach findet „Suchen“ den Kopfhörer nicht mehr
    #[tokio::test(start_paused = true)]
    async fn entfernter_kopfhoerer_ohne_namen_wird_gefunden() {
        use crate::diagnose::ereignis::{Ereignis, Wiedergefunden};
        const WEG: &str = "00:11:22:33:44:55";
        let bluez = async |args: &[&str], _: Duration| {
            Ok(match args {
                ["--timeout", _, "scan", "on"] => "Discovery started\n".into(),
                ["devices"] => format!("Device {WEG} 00-11-22-33-44-55\nDevice 66:77:88:99:AA:BB 66-77-88-99-AA-BB\nDevice 66:77:88:99:AA:CC Lautsprecher\nDevice 66:77:88:99:AA:DD Fernseher\nDevice 66:77:88:99:AA:EE Alter\n"),
                ["devices", "Paired"] => "Device 66:77:88:99:AA:EE Alter\n".into(),
                ["info", WEG] => format!("Device {WEG} (public)\n\tAlias: 00-11-22-33-44-55\n\tClass: 0x00240404 (2360324)\n\tIcon: audio-headset\n\tPaired: no\n"),
                ["info", "66:77:88:99:AA:DD"] => "\tIcon: video-display\n".into(),
                ["info", _] => "\tPaired: no\n".into(),
                _ => panic!("{args:?}"),
            })
        };
        let (liste, zahlen) = suchen(Some(WEG), bluez).await.unwrap();
        let namen: Vec<&str> = liste.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(namen, ["Unbekanntes Tongerät 44:55", "Lautsprecher"]);
        assert_eq!(zahlen, Ereignis::BtSuche { gescheitert: false, gesamt: 4, kein_ton: 2, ohne_namen: 1, entferntes: Some(Wiedergefunden::OhneNamen) });
        let text = serde_json::to_string(&zahlen).unwrap();
        assert!(!text.contains("44") && !text.contains("Laut"), "keine Namen und Adressen: {text}");
    }

    #[test]
    fn tongeraete_erkennen() {
        assert_eq!(fuer_ton("\tClass: 0x00240418 (2360344)\n"), Some(true));
        assert_eq!(fuer_ton("\tUUID: Audio Sink                (0000110b-0000-1000-8000-00805f9b34fb)\n"), Some(true));
        assert_eq!(fuer_ton("\tClass: 0x005a020c (5898764)\n\tIcon: phone\n"), Some(false));
        assert_eq!(fuer_ton(""), None);
    }

    /// Die Suche bricht das Verbinden von selbst ab, und solange sie läuft, beginnt keines
    #[tokio::test(start_paused = true)]
    async fn suche_geht_vor() {
        const MAC: &str = "00:11:22:33:44:55";
        let bt = Bt::new(true);
        let (a, b) = (bt.clone(), bt.clone());
        let (auto, gefunden) = tokio::join!(async move { a.von_selbst(MAC).await }, async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            b.scan().await
        });
        assert_eq!(auto, None);
        assert_eq!(gefunden.unwrap().len(), 1);
        assert_eq!(bt.von_selbst(MAC).await, Some(true), "danach wieder");
        let belegt = bt.belegen();
        assert_eq!(bt.von_selbst(MAC).await, None);
        drop(belegt);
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
        let list: Vec<Device> = list.into_iter().filter(|d| !d.name.is_empty()).collect();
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
