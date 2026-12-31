//! Bluetooth-Kopfhörer über BlueZ (`bluetoothctl`): an/aus, gekoppelte Geräte, suchen, koppeln, entfernen,
//! verbinden. Wie die Bluetooth-Seite der MuPiBox.
//!
//! Der Ton wechselt von selbst: Ist ein Kopfhörer verbunden, nimmt PipeWire ihn als Ausgang; wird er getrennt,
//! spielt wieder der Lautsprecher. „Hören mit“ verbindet bzw. trennt deshalb nur den Kopfhörer.

use std::time::Duration;

use tokio::process::Command;

use crate::diagnose::ereignis::BtGrund;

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
    /// Bluetooth hat geantwortet. Sonst steht hier der letzte bekannte Stand: Keine Antwort heißt nicht „aus“
    pub antwort: bool,
    pub powered: bool,
    pub paired: Vec<Device>,
    /// Unsere Versuche zu verbinden: beendet, als das Nachsehen begann, und begonnen, als es fertig war
    versuche: (u32, u32),
}

impl BtStatus {
    pub fn verbunden(&self) -> bool {
        self.paired.iter().any(|d| d.connected)
    }

    /// Seit dem Stand `vorher` hat sich ein Kopfhörer selbst gemeldet: Die Box hat in dieser Zeit keinen gerufen
    pub fn von_allein(&self, vorher: &BtStatus) -> bool {
        vorher.antwort && self.antwort && !vorher.verbunden() && self.verbunden() && vorher.versuche.0 == self.versuche.1
    }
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

/// `bluetoothctl` wurde nicht fertig: Der Bluetooth-Dienst (oder der Chip dahinter) antwortet nicht
#[derive(Debug, Clone, Copy)]
struct KeineAntwort;

impl std::fmt::Display for KeineAntwort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("bluetoothctl antwortet nicht")
    }
}

impl std::error::Error for KeineAntwort {}

/// Die Zeile, in der steht, was nicht ging (danach kommen oft noch Änderungen am Chip)
fn fehlerzeile(text: &str) -> String {
    let text = strip_ansi(text);
    text.lines().find(|l| l.contains("Failed") || l.contains(KEIN_CHIP)).or(text.lines().last()).unwrap_or_default().trim().to_string()
}

/// So sagt es bluetoothctl, wenn es keinen Bluetooth-Chip gibt
const KEIN_CHIP: &str = "No default controller";

/// Ist der Bluetooth-Funk gesperrt (rfkill)?
fn gesperrt() -> bool {
    let Ok(alle) = std::fs::read_dir("/sys/class/rfkill") else { return false };
    alle.flatten().any(|e| {
        let wert = |name: &str| std::fs::read_to_string(e.path().join(name)).unwrap_or_default().trim().to_string();
        wert("type") == "bluetooth" && (wert("soft") == "1" || wert("hard") == "1")
    })
}

#[derive(Clone)]
pub struct Bt {
    simulated: bool,
    sim: std::sync::Arc<std::sync::Mutex<SimBt>>,
    /// Von Hand getrennt: dann nicht von selbst wieder verbinden
    parted: std::sync::Arc<std::sync::atomic::AtomicBool>,
    funk: std::sync::Arc<Funk>,
}

/// Der Funk kann nur eines zugleich gut: Sucht, koppelt, schaltet oder verbindet jemand (Display oder Eltern-App), wartet das
/// Verbinden von selbst. Sonst rief die Box alle 30 s bis zu 15 s lang nach einem Kopfhörer, der aus ist, mitten in der Suche
#[derive(Default)]
struct Funk {
    belegt: std::sync::atomic::AtomicU32,
    beginnt: tokio::sync::Notify,
    /// Gehalten, solange ein Versuch von selbst läuft oder noch aufräumt
    von_selbst: tokio::sync::Mutex<()>,
    /// Der letzte Stand, auf den Bluetooth geantwortet hat
    zuletzt: std::sync::Mutex<BtStatus>,
    /// Unsere Versuche zu verbinden, von selbst und von Hand: begonnen und beendet
    begonnen: std::sync::atomic::AtomicU32,
    beendet: std::sync::atomic::AtomicU32,
    /// Jemand hat Bluetooth gerade bedient: gleich von selbst verbinden
    gleich: std::sync::atomic::AtomicBool,
    /// Zuletzt entfernt (bleibt im Speicher): Findet die Suche es wieder?
    entfernt: std::sync::Mutex<Option<String>>,
}

struct Belegt(std::sync::Arc<Funk>);

impl Drop for Belegt {
    fn drop(&mut self) {
        self.0.belegt.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Ein Versuch der Box zu verbinden (zählt auch, wenn er abgebrochen wird)
struct Versuch(std::sync::Arc<Funk>);

impl Drop for Versuch {
    fn drop(&mut self) {
        self.0.beendet.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

struct SimBt {
    powered: bool,
    paired: Vec<Device>,
}

async fn run(args: &[&str], timeout: Duration) -> anyhow::Result<String> {
    let out = tokio::time::timeout(timeout, Command::new("bluetoothctl").args(args).kill_on_drop(true).output())
        .await
        .map_err(|_| KeineAntwort)??;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        anyhow::bail!("bluetoothctl {}: {}", args.first().unwrap_or(&""), fehlerzeile(&text));
    }
    Ok(text)
}

impl Bt {
    pub fn new(simulated: bool) -> Bt {
        let sim = SimBt { powered: true, paired: vec![Device { mac: "00:11:22:33:44:55".into(), name: "Beispiel-Kopfhörer".into(), ..Device::default() }] };
        Bt { simulated, sim: std::sync::Arc::new(std::sync::Mutex::new(sim)), parted: Default::default(), funk: Default::default() }
    }

    /// Vorgehen: Ein Versuch von selbst bricht ab, und wir warten, bis er aufgeräumt hat
    async fn belegen(&self) -> Belegt {
        self.funk.belegt.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let belegt = Belegt(self.funk.clone());
        self.funk.beginnt.notify_waiters();
        drop(self.funk.von_selbst.lock().await);
        belegt
    }

    fn versuch(&self) -> Versuch {
        self.funk.begonnen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Versuch(self.funk.clone())
    }

    /// Hat jemand Bluetooth bedient (eingeschaltet, gekoppelt, verbinden wollen), seit zuletzt gefragt wurde?
    pub fn gleich(&self) -> bool {
        self.funk.gleich.swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    fn gleich_versuchen(&self) {
        self.funk.gleich.store(true, std::sync::atomic::Ordering::SeqCst);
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

    /// Von selbst verbinden. None: Es sucht, koppelt, schaltet oder verbindet gerade jemand, oder das Gerät ist inzwischen entfernt
    pub async fn von_selbst(&self, mac: &str) -> Option<bool> {
        // (erst halten, dann nachsehen: Wer vorgehen will, meldet sich zuerst an und wartet dann hierauf)
        let _laeuft = self.funk.von_selbst.lock().await;
        let beginnt = self.funk.beginnt.notified();
        tokio::pin!(beginnt);
        beginnt.as_mut().enable();
        if self.belegt() || self.entfernt().as_deref() == Some(mac) {
            return None;
        }
        let _versuch = self.versuch();
        tokio::select! {
            r = self.rufen(mac) => Some(r.is_ok()),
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

    /// Neuer Stand (None: keine Antwort, dann gilt der letzte weiter)
    fn merken(&self, neu: Option<BtStatus>) -> BtStatus {
        let mut zuletzt = self.funk.zuletzt.lock().unwrap_or_else(|e| e.into_inner());
        match neu {
            Some(s) => *zuletzt = s,
            None => {
                if zuletzt.antwort {
                    log::warn!("Bluetooth antwortet nicht; es bleibt beim letzten Stand");
                }
                zuletzt.antwort = false;
            }
        }
        zuletzt.clone()
    }

    pub async fn status(&self) -> BtStatus {
        let lade = |n: &std::sync::atomic::AtomicU32| n.load(std::sync::atomic::Ordering::SeqCst);
        let beendet = lade(&self.funk.beendet);
        if self.simulated {
            let sim = self.sim.lock().expect("sim");
            let mut paired = if sim.powered { sim.paired.clone() } else { Vec::new() };
            for d in &mut paired {
                d.battery = d.connected.then_some(80);
            }
            return BtStatus { antwort: true, powered: sim.powered, paired, versuche: (beendet, lade(&self.funk.begonnen)) };
        }
        let neu = nachsehen(async |args: &[&str], timeout| run(args, timeout).await).await;
        self.merken(neu.map(|s| BtStatus { versuche: (beendet, lade(&self.funk.begonnen)), ..s }))
    }

    pub async fn set_power(&self, on: bool) -> anyhow::Result<()> {
        let _belegt = self.belegen().await;
        if on {
            self.gleich_versuchen();
        }
        if self.simulated {
            self.sim.lock().expect("sim").powered = on;
            return Ok(());
        }
        if !on {
            return run(&["power", "off"], Duration::from_secs(10)).await.map(|_| ());
        }
        // (nach dem Start ist der Funk manchmal per rfkill gesperrt)
        let _ = tokio::time::timeout(Duration::from_secs(5), Command::new("rfkill").args(["unblock", "bluetooth"]).kill_on_drop(true).status()).await;
        let r = einschalten(async |args: &[&str], timeout| run(args, timeout).await, gesperrt).await;
        if let Err((grund, e)) = r {
            let unterspannung = crate::diagnose::zustand::unterspannung().await;
            crate::diagnose::ereignis(crate::diagnose::ereignis::Ereignis::BtEinschalten { grund, unterspannung });
            return Err(e.context(format!("{grund:?}")));
        }
        Ok(())
    }

    /// Sucht neue Geräte (einige Sekunden) und gibt die noch nicht gekoppelten Kopfhörer und Lautsprecher zurück
    pub async fn scan(&self) -> anyhow::Result<Vec<Device>> {
        let _belegt = self.belegen().await;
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
        let _belegt = self.belegen().await;
        let _versuch = self.versuch();
        self.gleich_versuchen();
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
        self.set_parted(false);
        match self.rufen(mac).await {
            Ok(()) => Ok(true),
            Err(e) => {
                log::warn!("Bluetooth: gekoppelt, aber nicht verbunden: {e:#}");
                Ok(false)
            }
        }
    }

    /// Von Hand verbinden
    pub async fn connect(&self, mac: &str) -> anyhow::Result<()> {
        anyhow::ensure!(valid_mac(mac), "keine Bluetooth-Adresse");
        let _belegt = self.belegen().await;
        let _versuch = self.versuch();
        self.gleich_versuchen();
        self.set_parted(false);
        self.rufen(mac).await
    }

    async fn rufen(&self, mac: &str) -> anyhow::Result<()> {
        anyhow::ensure!(valid_mac(mac), "keine Bluetooth-Adresse");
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

/// Bluetooth einschalten, und danach nachsehen, ob es an ist. Sonst der Grund (für die Diagnose)
async fn einschalten(rufen: impl AsyncFn(&[&str], Duration) -> anyhow::Result<String>, gesperrt: impl Fn() -> bool) -> Result<(), (BtGrund, anyhow::Error)> {
    let grund = |e: anyhow::Error| {
        let grund = if e.is::<KeineAntwort>() {
            BtGrund::KeineAntwort
        } else if e.to_string().contains(KEIN_CHIP) {
            BtGrund::KeinChip
        } else if gesperrt() {
            BtGrund::Gesperrt
        } else {
            BtGrund::Abgelehnt
        };
        (grund, e)
    };
    rufen(&["power", "on"], Duration::from_secs(10)).await.map_err(grund)?;
    // (manchmal braucht der Chip noch einen Moment)
    for warten in [0, 1] {
        tokio::time::sleep(Duration::from_secs(warten)).await;
        let show = rufen(&["show"], Duration::from_secs(5)).await.map_err(grund)?;
        if field(&show, "Powered").as_deref() != Some("no") {
            return Ok(());
        }
    }
    Err(grund(anyhow::anyhow!("bleibt aus")))
}

/// Der Stand von Bluetooth. None: keine Antwort
async fn nachsehen(rufen: impl AsyncFn(&[&str], Duration) -> anyhow::Result<String>) -> Option<BtStatus> {
    // (andere Fehler sind eine Antwort, zum Beispiel „kein Chip“)
    let fragen = async |args: &[&str]| match rufen(args, Duration::from_secs(5)).await {
        Err(e) if e.is::<KeineAntwort>() => None,
        r => Some(r.unwrap_or_default()),
    };
    let show = fragen(&["show"]).await?;
    let powered = field(&show, "Powered").as_deref() == Some("yes");
    let mut paired = parse_devices(&fragen(&["devices", "Paired"]).await?);
    let connected = parse_devices(&fragen(&["devices", "Connected"]).await?);
    for d in &mut paired {
        d.connected = connected.iter().any(|c| c.mac == d.mac);
        if d.connected {
            d.battery = battery(&rufen(&["info", &d.mac], Duration::from_secs(5)).await.unwrap_or_default());
        }
    }
    Some(BtStatus { antwort: true, powered, paired: paired.into_iter().map(mit_namen).collect(), ..BtStatus::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 30.12.2026: Bluetooth ließ sich nicht einschalten, und niemand wusste, warum
    #[tokio::test(start_paused = true)]
    async fn grund_wenn_einschalten_scheitert() {
        async fn grund(an: Result<&str, &str>, danach: &str, gesperrt: bool) -> Option<BtGrund> {
            let bluez = async |args: &[&str], _: Duration| match args {
                ["power", "on"] => match an {
                    Ok(t) => Ok(t.to_string()),
                    Err("") => Err(KeineAntwort.into()),
                    Err(e) => Err(anyhow::anyhow!("bluetoothctl power: {e}")),
                },
                ["show"] if danach.is_empty() => Err(KeineAntwort.into()),
                ["show"] => Ok(format!("Controller AA:BB:CC:DD:EE:FF (public)\n\tPowered: {danach}\n")),
                _ => panic!("{args:?}"),
            };
            einschalten(bluez, || gesperrt).await.err().map(|(g, _)| g)
        }
        assert_eq!(grund(Ok("Changing power on succeeded"), "yes", false).await, None);
        assert_eq!(grund(Err(""), "yes", false).await, Some(BtGrund::KeineAntwort));
        assert_eq!(grund(Err("No default controller available"), "yes", false).await, Some(BtGrund::KeinChip));
        assert_eq!(grund(Err("Failed to set power on: org.bluez.Error.Failed"), "no", false).await, Some(BtGrund::Abgelehnt));
        assert_eq!(grund(Err("Failed to set power on: org.bluez.Error.Failed"), "no", true).await, Some(BtGrund::Gesperrt));
        assert_eq!(grund(Ok("Changing power on succeeded"), "no", false).await, Some(BtGrund::Abgelehnt), "gesagt, aber nicht getan");
        assert_eq!(grund(Ok("Changing power on succeeded"), "", false).await, Some(BtGrund::KeineAntwort));
    }

    #[test]
    fn die_zeile_mit_dem_fehler() {
        let text = "[CHG] Controller AA:BB:CC:DD:EE:FF PowerState: off-enabling\nFailed to set power on: org.bluez.Error.Failed\n[CHG] Controller AA:BB:CC:DD:EE:FF PowerState: off\n";
        assert_eq!(fehlerzeile(text), "Failed to set power on: org.bluez.Error.Failed");
        assert_eq!(fehlerzeile("eins\nzwei\n"), "zwei");
        assert_eq!(fehlerzeile(""), "");
    }

    /// Antwortet Bluetooth nicht, bleibt der letzte Stand: Die Box zeigte sonst „aus“
    #[tokio::test]
    async fn keine_antwort_heisst_nicht_aus() {
        // (ab dieser Frage antwortet es nicht mehr)
        async fn stand(stumm_ab: usize) -> Option<BtStatus> {
            let n = std::cell::Cell::new(0);
            nachsehen(async |args: &[&str], _| {
                n.set(n.get() + 1);
                if n.get() > stumm_ab {
                    return Err(KeineAntwort.into());
                }
                Ok(match args {
                    ["show"] => "\tPowered: yes\n".into(),
                    ["devices", _] => "Device 00:11:22:33:44:55 Kopfhörer\n".into(),
                    _ => String::new(),
                })
            })
            .await
        }
        let an = stand(9).await.unwrap();
        assert!(an.antwort && an.powered && an.verbunden());
        for ab in 0..3 {
            assert_eq!(stand(ab).await, None, "stumm ab Frage {ab}");
        }
        assert!(stand(3).await.is_some(), "nur der Akku fehlt");
        // kein Bluetooth-Chip ist eine Antwort
        let ohne = nachsehen(async |_: &[&str], _| Err(anyhow::anyhow!("bluetoothctl show: No default controller available"))).await.unwrap();
        assert!(ohne.antwort && !ohne.powered);

        let bt = Bt::new(true);
        assert!(!bt.merken(None).antwort, "noch nie geantwortet");
        assert_eq!(bt.merken(Some(an.clone())), an);
        assert_eq!(bt.merken(None), BtStatus { antwort: false, ..an.clone() });
        assert_eq!(bt.merken(Some(an.clone())), an);
    }

    /// Ein- und Ausschalten und Verbinden von Hand gehen vor, und erst, wenn der Versuch von selbst wirklich zu Ende ist
    #[tokio::test(start_paused = true)]
    async fn schalten_und_verbinden_von_hand_gehen_vor() {
        const MAC: &str = "00:11:22:33:44:55";
        for was in ["aus", "ein", "verbinden"] {
            let bt = Bt::new(true);
            let (a, b) = (bt.clone(), bt.clone());
            let (auto, ()) = tokio::join!(async move { a.von_selbst(MAC).await }, async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                match was {
                    "verbinden" => b.connect(MAC).await.unwrap(),
                    _ => b.set_power(was == "ein").await.unwrap(),
                }
            });
            assert_eq!(auto, None, "{was}");
        }
        let bt = Bt::new(true);
        let laeuft = bt.funk.von_selbst.lock().await;
        assert!(tokio::time::timeout(Duration::from_secs(1), bt.set_power(true)).await.is_err(), "wartet, bis der Versuch aufgeräumt ist");
        drop(laeuft);
        assert!(!bt.belegt(), "aufgegeben: der Funk ist wieder frei");
        bt.set_power(true).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn kopfhoerer_meldet_sich_selbst() {
        const MAC: &str = "00:11:22:33:44:55";
        let melden = |bt: &Bt, an: bool| bt.sim.lock().unwrap().paired[0].connected = an;
        let bt = Bt::new(true);
        let vorher = bt.status().await;
        melden(&bt, true);
        let jetzt = bt.status().await;
        assert!(jetzt.von_allein(&vorher));
        assert!(!jetzt.von_allein(&jetzt), "war schon verbunden");
        assert!(!jetzt.von_allein(&BtStatus::default()), "nach dem Start weiß es niemand");
        assert!(!jetzt.von_allein(&BtStatus { antwort: false, ..vorher.clone() }));
        // unser Versuch dazwischen, von selbst oder von Hand
        melden(&bt, false);
        let vorher = bt.status().await;
        bt.von_selbst(MAC).await;
        assert!(!bt.status().await.von_allein(&vorher));
        melden(&bt, false);
        let vorher = bt.status().await;
        bt.connect(MAC).await.unwrap();
        assert!(!bt.status().await.von_allein(&vorher));
        // … und einer, der gerade noch läuft
        melden(&bt, false);
        let (vorher, b) = (bt.status().await, bt.clone());
        let ((), jetzt) = tokio::join!(async move { drop(b.connect(MAC).await) }, async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            melden(&bt, true);
            bt.status().await
        });
        assert!(jetzt.verbunden() && !jetzt.von_allein(&vorher));
    }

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
        let belegt = bt.belegen().await;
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
