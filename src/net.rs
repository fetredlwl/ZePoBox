//! WLAN über NetworkManager (`nmcli`): Netze in Reichweite, verbinden, Passwort ändern, vergessen, Adresse der Box.
//!
//! Wie die WLAN-Seite der MuPiBox. Hat die Box mehrere WLAN-Empfänger (eingebaut und ein USB-Stick, wie in den
//! alten Boxen), sucht sie mit allen und verbindet über den, der das Netz am besten hört; sonst gilt der USB-Stick
//! zuerst (er steckt meist, weil der eingebaute im Gehäuse zu schlecht empfängt). `nmcli` wird immer mit
//! getrennten Argumenten aufgerufen, nie über eine Shell; Namen und Passwörter werden vorher geprüft und nie ins
//! Protokoll geschrieben.

use std::time::Duration;

use tokio::process::Command;

/// Wo die Server der Box lauschen: im ganzen Heimnetz, nachgeahmt nur auf dem eigenen Rechner
/// (sonst fragt die Windows-Firewall bei jedem neuen Testprogramm nach)
pub fn listen_on(port: u16) -> std::net::SocketAddr {
    let ip = if crate::spotify_api::simulated() { [127, 0, 0, 1] } else { [0, 0, 0, 0] };
    (ip, port).into()
}

/// Ein Netz in der Liste
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Network {
    pub ssid: String,
    /// Empfang in Prozent (None: nicht in Reichweite)
    pub signal: Option<u8>,
    pub secured: bool,
    /// Die Box ist gerade damit verbunden
    pub current: bool,
    /// Gespeichert (die Box verbindet sich von selbst); Name der Verbindung in NetworkManager
    pub saved: Option<String>,
    /// Der Empfänger, der das Netz am besten hört
    pub device: Option<String>,
}

/// Ein WLAN-Empfänger der Box
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub name: String,
    /// Zustand laut NetworkManager („connected“, „disconnected“, „unavailable“, …)
    pub state: String,
    /// Steckt am USB (Stick mit eigener Antenne)
    pub usb: bool,
}

impl Device {
    /// NetworkManager kann damit suchen und verbinden
    pub fn usable(&self) -> bool {
        !matches!(self.state.as_str(), "unavailable" | "unmanaged")
    }
}

/// Meldungen für das Display, wenn das WLAN selbst nicht geht (nicht ein einzelnes Netz)
pub const NO_DEVICE: &str = "Die Box findet keinen WLAN-Empfänger.\nIst der WLAN-Stick eingesteckt?";
pub const BLOCKED: &str = "Der WLAN-Empfänger ist ausgeschaltet.\nBitte die Box einmal neu starten.";
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub host: String,
    /// Verbundenes Netz (leer: keins)
    pub ssid: String,
    pub ip: String,
    pub gateway: String,
    pub signal: Option<u8>,
    /// Verbunden, aber der Router antwortet nicht mehr (vom WLAN-Wächter)
    pub stumm: bool,
}

impl Status {
    /// Das WLAN ist wirklich zu gebrauchen: verbunden, mit Adresse, und der Router antwortet
    pub fn geht(&self) -> bool {
        !self.ssid.is_empty() && !self.ip.is_empty() && !self.stumm
    }
}

/// Ein WLAN-Name, den die Box annimmt: 1–32 Bytes, keine Steuerzeichen, kein „-“ am Anfang (sonst hielte nmcli
/// ihn für eine Option)
pub fn valid_ssid(ssid: &str) -> bool {
    !ssid.is_empty() && ssid.len() <= 32 && !ssid.starts_with('-') && !ssid.chars().any(char::is_control)
}

/// WPA-Passwort: 8–63 druckbare ASCII-Zeichen oder 64 Hex-Zeichen; leer nur für offene Netze
/// Warum ein WLAN-Passwort nicht geht, in Worten fürs Display (None: es geht)
pub fn password_problem(password: &str, secured: bool) -> Option<&'static str> {
    if valid_password(password, secured) {
        return None;
    }
    let zeichen = password.chars().count();
    Some(if password.chars().any(|c| "äöüÄÖÜß".contains(c)) {
        "WLAN-Passwörter haben keine Umlaute und kein ß."
    } else if !password.is_ascii() || password.bytes().any(|b| b < 32 || b == 127) {
        "Dieses Zeichen kommt in WLAN-Passwörtern nicht vor."
    } else if zeichen == 64 {
        "Ein Passwort mit 64 Zeichen besteht nur aus 0–9 und a–f."
    } else {
        "Das Passwort braucht 8 bis 63 Zeichen."
    })
}

pub fn valid_password(password: &str, secured: bool) -> bool {
    if password.is_empty() {
        return !secured;
    }
    let printable = (8..=63).contains(&password.len()) && password.bytes().all(|b| (32..=126).contains(&b));
    let hex = password.len() == 64 && password.bytes().all(|b| b.is_ascii_hexdigit());
    printable || hex
}

/// Zerlegt eine Zeile von `nmcli -t` (Felder mit `:` getrennt, `\:` und `\\` im Feld)
pub fn split_terse(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    fields.last_mut().expect("eins").push(next);
                }
            }
            ':' => fields.push(String::new()),
            c => fields.last_mut().expect("eins").push(c),
        }
    }
    fields
}

/// Netze aus `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY,DEVICE device wifi list`: je Name einmal (das stärkste
/// Signal, über alle Empfänger), versteckte Netze ohne Namen weg, nach Signal sortiert
pub fn parse_scan(text: &str) -> Vec<Network> {
    let mut out: Vec<Network> = Vec::new();
    for line in text.lines() {
        let f = split_terse(line);
        if f.len() < 4 || f[1].is_empty() {
            continue;
        }
        let net = Network {
            current: f[0].trim() == "*",
            ssid: f[1].clone(),
            signal: f[2].trim().parse().ok().map(|s: u8| s.min(100)),
            secured: !f[3].trim().is_empty() && f[3].trim() != "--",
            saved: None,
            device: f.get(4).map(|d| d.trim().to_string()).filter(|d| !d.is_empty()),
        };
        match out.iter_mut().find(|n| n.ssid == net.ssid) {
            Some(n) => {
                n.current |= net.current;
                if net.signal > n.signal {
                    n.signal = net.signal;
                    n.device = net.device.clone().or(n.device.take());
                }
                n.secured |= net.secured;
            }
            None => out.push(net),
        }
    }
    out.sort_by_key(|n| (!n.current, std::cmp::Reverse(n.signal)));
    out
}

/// Gespeicherte WLAN-Verbindungen aus `nmcli -t -f NAME,TYPE connection show`
pub fn parse_connections(text: &str) -> Vec<String> {
    text.lines()
        .map(split_terse)
        .filter(|f| f.len() >= 2 && f[1] == "802-11-wireless")
        .map(|f| f[0].clone())
        .collect()
}

/// WLAN-Empfänger aus `nmcli -t -f DEVICE,TYPE,STATE device` (`usb`: steckt der Empfänger am USB?), sortiert:
/// verbunden vor bereit vor nicht bereit, bei Gleichstand der USB-Stick zuerst
pub fn parse_devices(text: &str, usb: impl Fn(&str) -> bool) -> Vec<Device> {
    let mut list: Vec<Device> = text
        .lines()
        .map(split_terse)
        .filter(|f| f.len() >= 3 && f[1] == "wifi" && !f[0].is_empty())
        .map(|f| Device { usb: usb(&f[0]), name: f[0].clone(), state: f[2].clone() })
        .collect();
    list.sort_by_key(|d| (!d.state.starts_with("connected"), !d.usable(), !d.usb));
    list
}

/// Eingebautes WLAN aus (Eltern-Seite › WLAN, wie „Enable/Disable OnBoard Wifi“ der MuPiBox): Welche
/// Empfänger NetworkManager ab- (false) oder wieder anmelden (true) soll. Anders als die MuPiBox nur, solange
/// ein USB-Stick steckt: Fehlt er, bleibt das eingebaute WLAN an, sonst wäre die Box ohne Netz.
pub fn onboard_plan(devices: &[Device], off: bool) -> Vec<(String, bool)> {
    let stick = devices.iter().any(|d| d.usb && d.state != "unmanaged");
    devices
        .iter()
        .filter(|d| !d.usb)
        .filter_map(|d| {
            let unmanaged = d.state == "unmanaged";
            match (off && stick, unmanaged) {
                (true, false) => Some((d.name.clone(), false)),
                (false, true) => Some((d.name.clone(), true)),
                _ => None,
            }
        })
        .collect()
}

/// Ein Satz für das Display, wenn das Verbinden nicht geklappt hat (aus der Meldung von nmcli)
/// `secured`: mit Passwort (bei einem offenen WLAN nicht nach dem Passwort fragen)
pub fn connect_error_text(error: &str, ssid: &str, secured: bool) -> String {
    for own in [NO_DEVICE, BLOCKED] {
        if error.contains(own) {
            return own.into();
        }
    }
    let e = error.to_lowercase();
    if e.contains("no wi-fi device") || e.contains("not available") || e.contains("radio") {
        return NO_DEVICE.into();
    }
    if e.contains("no network with ssid") || e.contains("could not be found") || e.contains("not found") {
        return format!("„{ssid}“ ist nicht in Reichweite.\nStimmt der Name genau, auch Groß- und Kleinschreibung?");
    }
    if e.contains("timeout") || e.contains("timed out") || e.contains("antwortet nicht") {
        return format!("„{ssid}“ antwortet nicht.\nSteht die Box nah genug am Router?");
    }
    if !secured {
        return format!("Mit „{ssid}“ hat es nicht geklappt.\nBitte gleich noch einmal versuchen.");
    }
    format!("Mit „{ssid}“ hat es nicht geklappt.\nStimmt das Passwort?")
}

/// Scheiterte das Verbinden daran, dass das gespeicherte WLAN zu einem anderen Empfänger gehört? (Bei falschem Passwort,
/// zu schwachem Empfang oder Zeitüberschreitung brächte ein zweiter Versuch nur Wartezeit)
fn anderer_empfaenger(fehler: &str) -> bool {
    use crate::diagnose::ereignis::WlanErgebnis as W;
    let t = fehler.to_lowercase();
    t.contains("compatible") || t.contains("mismatching") || matches!(crate::diagnose::geraet::wlan_ergebnis(fehler), W::KeinEmpfaenger | W::Sonstiges)
}

/// Steckt der Netzwerk-Empfänger am USB?
fn is_usb(device: &str) -> bool {
    std::fs::read_link(format!("/sys/class/net/{device}/device/subsystem"))
        .is_ok_and(|p| p.file_name().is_some_and(|n| n == "usb"))
}

/// Adresse und Router aus `nmcli -t -f GENERAL.CONNECTION,IP4.ADDRESS,IP4.GATEWAY device show wlan0`
pub fn parse_device(text: &str) -> (String, String, String) {
    let (mut conn, mut ip, mut gw) = (String::new(), String::new(), String::new());
    for line in text.lines() {
        let f = split_terse(line);
        if f.len() < 2 {
            continue;
        }
        let value = f[1..].join(":");
        if f[0] == "GENERAL.CONNECTION" && value != "--" {
            conn = value;
        } else if f[0].starts_with("IP4.ADDRESS") && ip.is_empty() {
            ip = value.split('/').next().unwrap_or_default().to_string();
        } else if f[0] == "IP4.GATEWAY" && value != "--" {
            gw = value;
        }
    }
    (conn, ip, gw)
}

/// Steht die Verbindung? (GENERAL.STATE, 100 = verbunden). Beim Verbinden oder Trennen nennt NetworkManager das
/// Netz auch schon oder noch, dann gibt es aber kein WLAN
pub fn steht(text: &str) -> bool {
    text.lines().map(split_terse).any(|f| f.len() >= 2 && f[0] == "GENERAL.STATE" && f[1].split_whitespace().next() == Some("100"))
}

/// WLAN-Wächter (wie `wifi_monitor.sh` der MuPiBox): entscheidet, wann neu verbunden wird. Reine Logik.
#[derive(Debug)]
struct Waechter {
    netz: String,
    schlecht: u32,
    /// So viele schlechte Prüfungen hintereinander, bis neu verbunden wird; verdoppelt sich, wenn es nichts nützt
    schwelle: u32,
    /// Es wurde neu verbunden, das Ergebnis steht aus
    offen: bool,
    gemeldet: bool,
}

const WAECHTER_TAKT: Duration = Duration::from_secs(10);
const WAECHTER_SCHWELLE: u32 = 3;
const WAECHTER_HOECHSTENS: u32 = 30;

#[derive(Debug, Default, PartialEq)]
struct WaechterTat {
    verbinden: bool,
    /// Hat das letzte Neuverbinden geholfen? (für die Diagnose; „nein“ nur einmal je Störung)
    geholfen: Option<bool>,
}

impl Waechter {
    fn new() -> Waechter {
        Waechter { netz: String::new(), schlecht: 0, schwelle: WAECHTER_SCHWELLE, offen: false, gemeldet: false }
    }

    /// Alle 10 Sekunden: `netz` ist der Router (leer: gerade keiner), `gut`: er antwortet
    fn pruefe(&mut self, netz: &str, gut: bool) -> WaechterTat {
        let neu = !netz.is_empty() && netz != self.netz;
        let geholfen = (self.offen && gut).then_some(true);
        if neu || gut {
            *self = Waechter { netz: if netz.is_empty() { self.netz.clone() } else { netz.into() }, ..Waechter::new() };
            if gut {
                return WaechterTat { verbinden: false, geholfen };
            }
        }
        self.schlecht += 1;
        if self.schlecht < self.schwelle {
            return WaechterTat::default();
        }
        let geholfen = (self.offen && !self.gemeldet).then_some(false);
        self.gemeldet |= geholfen.is_some();
        self.schlecht = 0;
        self.schwelle = (self.schwelle * 2).min(WAECHTER_HOECHSTENS);
        self.offen = true;
        WaechterTat { verbinden: true, geholfen }
    }
}

/// Standard-Weg ins Netz aus /proc/net/route: Empfänger und Router (der mit der kleinsten Metrik)
pub fn parse_route(text: &str) -> Option<(String, std::net::Ipv4Addr)> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let (gw, metrik) = (u32::from_str_radix(f.get(2)?, 16).ok()?, f.get(6)?.parse::<u32>().ok()?);
            (f[1] == "00000000" && gw != 0).then(|| (metrik, f[0].to_string(), std::net::Ipv4Addr::from(gw.to_le_bytes())))
        })
        .min_by_key(|(metrik, ..)| *metrik)
        .map(|(_, dev, gw)| (dev, gw))
}

/// Kennt der Kernel die Hardware-Adresse des Routers noch? (/proc/net/arp, Bit 2 = „vollständig“)
pub fn parse_arp(text: &str, gateway: std::net::Ipv4Addr, dev: &str) -> bool {
    let gateway = gateway.to_string();
    text.lines().skip(1).any(|line| {
        let f: Vec<&str> = line.split_whitespace().collect();
        f.len() >= 6 && f[0] == gateway && f[5] == dev && u32::from_str_radix(f[2].trim_start_matches("0x"), 16).is_ok_and(|flags| flags & 2 != 0)
    })
}

/// Netzwerk der Box (am PC: erfundene Beispielnetze)
#[derive(Clone)]
pub struct Net {
    simulated: bool,
    /// Gerade verbindet oder vergisst jemand ein Netz: der Wächter hält sich raus
    beschaeftigt: std::sync::Arc<std::sync::atomic::AtomicU32>,
    /// Der Router antwortet nicht mehr (für das Display)
    stumm: std::sync::Arc<std::sync::atomic::AtomicBool>,
    sim: std::sync::Arc<std::sync::Mutex<SimNet>>,
}

#[derive(Default)]
struct SimNet {
    current: String,
    saved: Vec<String>,
}

async fn run(args: &[&str], timeout: Duration) -> anyhow::Result<String> {
    let out = tokio::time::timeout(timeout, Command::new("nmcli").args(args).kill_on_drop(true).output())
        .await
        .map_err(|_| anyhow::anyhow!("nmcli antwortet nicht"))??;
    if !out.status.success() {
        // (die Fehlermeldung von nmcli enthält nie das Passwort, nur Namen)
        anyhow::bail!("nmcli {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_else(|| "zepobox".into())
}

impl Net {
    pub fn new(simulated: bool) -> Net {
        let sim = SimNet { current: "Beispiel-WLAN".into(), saved: vec!["Beispiel-WLAN".into()] };
        Net { simulated, beschaeftigt: Default::default(), stumm: Default::default(), sim: std::sync::Arc::new(std::sync::Mutex::new(sim)) }
    }

    /// Alle WLAN-Empfänger, der beste zuerst (siehe `parse_devices`)
    pub async fn wifi_devices() -> Vec<Device> {
        match run(&["-t", "-f", "DEVICE,TYPE,STATE", "device"], Duration::from_secs(5)).await {
            Ok(text) => parse_devices(&text, is_usb),
            Err(e) => {
                log::warn!("WLAN-Empfänger: {e:#}");
                Vec::new()
            }
        }
    }

    /// Eingebautes WLAN ab- oder anmelden (siehe `onboard_plan`)
    pub async fn apply_onboard(&self, off: bool) {
        if self.simulated {
            return;
        }
        for (dev, managed) in onboard_plan(&Self::wifi_devices().await, off) {
            log::info!("Eingebautes WLAN {dev}: {}", if managed { "wieder an" } else { "aus (USB-Stick steckt)" });
            if let Err(e) = run(&["device", "set", &dev, "managed", if managed { "yes" } else { "no" }], Duration::from_secs(10)).await {
                log::warn!("Eingebautes WLAN {dev}: {e:#}");
            }
        }
    }

    /// Hält die Einstellung „Eingebautes WLAN aus“ ein, auch wenn der Stick später kommt oder geht
    pub async fn onboard_guard(self, flag: std::path::PathBuf) {
        loop {
            self.apply_onboard(flag.exists()).await;
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    }

    /// Solange der Rückgabewert lebt, verbindet der Wächter nicht neu
    pub fn in_arbeit(&self) -> InArbeit {
        self.beschaeftigt.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        InArbeit(self.beschaeftigt.clone())
    }

    #[cfg(test)]
    pub fn in_arbeit_jetzt(&self) -> u32 {
        self.beschaeftigt.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// WLAN-Wächter: Hängt das WLAN (verbunden, aber der Router antwortet nicht mehr) oder kam es nach einer
    /// Störung nicht zurück, verbindet die Box neu. Geprüft wird alle 10 Sekunden, ohne fremde Programme: ein
    /// kleines Paket an den Router, danach muss der Kernel dessen Adresse noch kennen.
    pub async fn waechter(self) {
        if self.simulated {
            return;
        }
        let mut waechter = Waechter::new();
        loop {
            let route = std::fs::read_to_string("/proc/net/route").ok().as_deref().and_then(parse_route);
            if let Some((_, gw)) = &route
                && let Ok(socket) = tokio::net::UdpSocket::bind("0.0.0.0:0").await
            {
                let _ = socket.send_to(&[0], (*gw, 9)).await;
            }
            tokio::time::sleep(WAECHTER_TAKT).await;
            if self.beschaeftigt.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                waechter = Waechter::new();
                continue;
            }
            let (netz, gut) = match &route {
                // (Netzwerkkabel: das WLAN ist gerade nicht wichtig)
                Some((dev, _)) if !std::path::Path::new(&format!("/sys/class/net/{dev}/phy80211")).exists() => {
                    waechter = Waechter::new();
                    self.stumm.store(false, std::sync::atomic::Ordering::SeqCst);
                    continue;
                }
                Some((dev, gw)) => (gw.to_string(), std::fs::read_to_string("/proc/net/arp").is_ok_and(|t| parse_arp(&t, *gw, dev))),
                None => (String::new(), false),
            };
            let tat = waechter.pruefe(&netz, gut);
            if gut || tat.verbinden {
                self.stumm.store(!gut, std::sync::atomic::Ordering::SeqCst);
            }
            if let Some(geholfen) = tat.geholfen {
                log::info!("WLAN-Wächter: neu verbinden hat {}", if geholfen { "geholfen" } else { "nicht geholfen" });
                crate::diagnose::ereignis(crate::diagnose::ereignis::Ereignis::WlanWaechter { geholfen });
            }
            if tat.verbinden && !self.neu_verbinden().await {
                waechter = Waechter::new();
            }
        }
    }

    /// Dasselbe gespeicherte Netz neu verbinden. false: gerade gibt es nichts zu tun (kein Empfänger, kein
    /// gespeichertes Netz, oder NetworkManager ist schon dabei)
    async fn neu_verbinden(&self) -> bool {
        let Some(dev) = Self::wifi_devices().await.into_iter().find(Device::usable) else { return false };
        if dev.state.starts_with("connecting") {
            return false;
        }
        let gespeichert = run(&["-t", "-f", "NAME,TYPE", "connection", "show"], Duration::from_secs(5)).await.unwrap_or_default();
        if parse_connections(&gespeichert).is_empty() {
            return false;
        }
        let text = run(&["-t", "-f", "GENERAL.CONNECTION", "device", "show", &dev.name], Duration::from_secs(5)).await.unwrap_or_default();
        let (conn, ..) = parse_device(&text);
        // (inzwischen wählt jemand selbst ein WLAN: nicht das alte zurückholen)
        if self.beschaeftigt.load(std::sync::atomic::Ordering::SeqCst) > 0 {
            return false;
        }
        log::warn!("WLAN-Wächter: der Router antwortet nicht, verbinde neu ({})", dev.name);
        let ergebnis = if conn.is_empty() {
            run(&["--wait", "40", "device", "connect", &dev.name], Duration::from_secs(45)).await
        } else {
            run(&["--wait", "40", "connection", "up", "id", &conn, "ifname", &dev.name], Duration::from_secs(45)).await
        };
        if ergebnis.is_err() {
            // (die Meldung könnte den Namen des Netzes enthalten)
            log::warn!("WLAN-Wächter: neu verbinden ging nicht");
        }
        true
    }

    /// Gibt es einen eingebauten Empfänger und einen USB-Stick? (die Eltern-Seite zeigt den Schalter nur dann)
    pub async fn onboard_info(&self) -> (bool, bool) {
        if self.simulated {
            return (true, true);
        }
        let devices = Self::wifi_devices().await;
        (devices.iter().any(|d| !d.usb), devices.iter().any(|d| d.usb))
    }

    /// Der Empfänger, über den die Box gerade ins Netz geht (oder gehen würde)
    pub async fn wifi_device() -> String {
        Self::wifi_devices().await.into_iter().next().map(|d| d.name).unwrap_or_else(|| "wlan0".into())
    }

    /// WLAN in NetworkManager einschalten (falls es aus ist: dann sieht kein Empfänger ein Netz)
    pub async fn radio_on(&self) {
        if self.simulated {
            return;
        }
        if let Ok(text) = run(&["radio", "wifi"], Duration::from_secs(5)).await
            && text.trim() != "enabled"
        {
            log::info!("WLAN war ausgeschaltet ({}), schalte ein", text.trim());
            if let Err(e) = run(&["radio", "wifi", "on"], Duration::from_secs(10)).await {
                log::warn!("WLAN einschalten: {e:#}");
            }
            // (die Empfänger brauchen einen Moment, bis sie suchen können)
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    /// Alle Empfänger bereit? Sonst die passende Meldung
    async fn ready_devices(&self) -> anyhow::Result<Vec<Device>> {
        self.radio_on().await;
        let devices = Self::wifi_devices().await;
        if devices.is_empty() {
            anyhow::bail!(NO_DEVICE);
        }
        if !devices.iter().any(Device::usable) {
            log::warn!(
                "WLAN-Empfänger nicht bereit: {}",
                devices.iter().map(|d| format!("{} {}", d.name, d.state)).collect::<Vec<_>>().join(", ")
            );
            anyhow::bail!(BLOCKED);
        }
        Ok(devices)
    }

    /// Netze in Reichweite über alle Empfänger (`rescan`: neu suchen lassen)
    async fn scan(rescan: &str) -> anyhow::Result<Vec<Network>> {
        let text = run(&["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY,DEVICE", "device", "wifi", "list", "--rescan", rescan], Duration::from_secs(30)).await?;
        Ok(parse_scan(&text))
    }

    pub async fn status(&self) -> Status {
        if self.simulated {
            let sim = self.sim.lock().expect("sim");
            let on = !sim.current.is_empty();
            return Status {
                host: "zepobox".into(),
                ssid: sim.current.clone(),
                ip: if on { "192.168.178.42".into() } else { String::new() },
                gateway: if on { "192.168.178.1".into() } else { String::new() },
                signal: on.then_some(78),
                stumm: false,
            };
        }
        let dev = Self::wifi_device().await;
        let text = run(&["-t", "-f", "GENERAL.STATE,GENERAL.CONNECTION,IP4.ADDRESS,IP4.GATEWAY", "device", "show", &dev], Duration::from_secs(5))
            .await
            .unwrap_or_default();
        if !steht(&text) {
            return Status { host: hostname(), ..Status::default() };
        }
        let (conn, ip, gateway) = parse_device(&text);
        let stumm = self.stumm.load(std::sync::atomic::Ordering::SeqCst);
        let mut status = Status { host: hostname(), ip, gateway, stumm, ..Status::default() };
        if !conn.is_empty() {
            status.ssid = self.ssid_of(&conn).await.unwrap_or(conn);
        }
        status
    }

    async fn ssid_of(&self, connection: &str) -> Option<String> {
        let text = run(&["-g", "802-11-wireless.ssid", "connection", "show", "id", connection], Duration::from_secs(5)).await.ok()?;
        let ssid = text.lines().next()?.trim().to_string();
        (!ssid.is_empty()).then_some(ssid)
    }

    /// Netze in Reichweite und gespeicherte (`rescan`: neu suchen, dauert einige Sekunden)
    pub async fn networks(&self, rescan: bool) -> anyhow::Result<Vec<Network>> {
        if self.simulated {
            if rescan {
                tokio::time::sleep(Duration::from_millis(600)).await;
            }
            let sim = self.sim.lock().expect("sim");
            let mut list = vec![
                Network { ssid: "Beispiel-WLAN".into(), signal: Some(78), secured: true, ..Network::default() },
                Network { ssid: "Nachbar-WLAN".into(), signal: Some(41), secured: true, ..Network::default() },
                Network { ssid: "Gast".into(), signal: Some(23), secured: false, ..Network::default() },
            ];
            for n in &mut list {
                n.current = n.ssid == sim.current;
                n.saved = sim.saved.contains(&n.ssid).then(|| n.ssid.clone());
            }
            list.sort_by_key(|n| (!n.current, std::cmp::Reverse(n.signal)));
            return Ok(list);
        }
        let devices = self.ready_devices().await?;
        let mut list = match Self::scan(if rescan { "yes" } else { "auto" }).await {
            Ok(list) => list,
            // (gleich nach einer Suche lehnt NetworkManager eine neue ab: dann die letzte Liste)
            Err(e) => {
                log::info!("WLAN-Suche: {e:#}");
                Self::scan("no").await?
            }
        };
        // Gleich nach dem Start sucht der Empfänger oft noch: kurz warten und noch einmal nachsehen
        for _ in 0..3 {
            if !list.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(4)).await;
            list = Self::scan("auto").await.unwrap_or_default();
        }
        if list.is_empty() {
            log::warn!(
                "WLAN: kein Netz gefunden mit {}",
                devices.iter().map(|d| format!("{} ({}, {})", d.name, d.state, if d.usb { "USB" } else { "eingebaut" })).collect::<Vec<_>>().join(", ")
            );
        }
        let saved = parse_connections(&run(&["-t", "-f", "NAME,TYPE", "connection", "show"], Duration::from_secs(5)).await?);
        for name in saved {
            let ssid = self.ssid_of(&name).await.unwrap_or_else(|| name.clone());
            match list.iter_mut().find(|n| n.ssid == ssid) {
                Some(n) => n.saved = Some(name),
                None => list.push(Network { ssid, signal: None, secured: true, current: false, saved: Some(name), device: None }),
            }
        }
        Ok(list)
    }

    /// Mit einem Netz verbinden (neu, oder ein gespeichertes mit neuem Passwort)
    pub async fn connect(&self, ssid: &str, password: &str, secured: bool, saved: Option<&str>) -> anyhow::Result<()> {
        let start = std::time::Instant::now();
        let _in_arbeit = self.in_arbeit();
        let result = self.try_connect(ssid, password, secured, saved).await;
        if result.is_ok() {
            self.stumm.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        // (für die Diagnose nur, woran es lag – nie Name oder Passwort)
        let ergebnis = match &result {
            Ok(()) => crate::diagnose::ereignis::WlanErgebnis::Ok,
            Err(e) => crate::diagnose::geraet::wlan_ergebnis(&format!("{e:#}")),
        };
        crate::diagnose::ereignis(crate::diagnose::ereignis::Ereignis::WlanVerbinden { ergebnis, ms: start.elapsed().as_millis() as u64 });
        result
    }

    async fn try_connect(&self, ssid: &str, password: &str, secured: bool, saved: Option<&str>) -> anyhow::Result<()> {
        if !valid_ssid(ssid) || !valid_password(password, secured) {
            anyhow::bail!("Name oder Passwort ungültig");
        }
        if self.simulated {
            tokio::time::sleep(Duration::from_secs(2)).await;
            if password == "falsch123" {
                anyhow::bail!("Passwort falsch (Ersatz)");
            }
            let mut sim = self.sim.lock().expect("sim");
            sim.current = ssid.to_string();
            if !sim.saved.iter().any(|s| s == ssid) {
                sim.saved.push(ssid.to_string());
            }
            return Ok(());
        }
        let devices = self.ready_devices().await?;
        // Über den Empfänger, der das Netz am besten hört; hört es keiner (versteckt oder gerade nicht gefunden),
        // über den besten Empfänger und mit aktiver Suche nach dem Namen
        let seen = Self::scan("no").await.unwrap_or_default().into_iter().find(|n| n.ssid == ssid);
        let dev = seen.as_ref().and_then(|n| n.device.clone()).unwrap_or_else(|| devices[0].name.clone());
        match saved {
            Some(name) => {
                if secured {
                    run(&["connection", "modify", "id", name, "wifi-sec.key-mgmt", "wpa-psk", "wifi-sec.psk", password], Duration::from_secs(10))
                        .await?;
                }
                if let Err(e) = run(&["--wait", "40", "connection", "up", "id", name, "ifname", &dev], Duration::from_secs(45)).await {
                    if !anderer_empfaenger(&format!("{e:#}")) {
                        return Err(e);
                    }
                    // Zwei Empfänger (eingebaut und USB-Stick): Das gespeicherte WLAN kann an den anderen gebunden sein.
                    // Dann sofort ohne Vorgabe, NetworkManager nimmt den passenden
                    log::warn!("WLAN: das gespeicherte Netz gehört nicht zu {dev}, der passende Empfänger übernimmt");
                    run(&["--wait", "40", "connection", "up", "id", name], Duration::from_secs(45)).await?;
                }
            }
            None => {
                let mut args = vec!["--wait", "40", "device", "wifi", "connect", ssid];
                if secured {
                    args.extend(["password", password]);
                }
                if seen.is_none() {
                    args.extend(["hidden", "yes"]);
                }
                args.extend(["ifname", &dev]);
                if let Err(e) = run(&args, Duration::from_secs(45)).await {
                    // Eine halb angelegte Verbindung mit falschem Passwort nicht stehen lassen
                    let _ = run(&["connection", "delete", "id", ssid], Duration::from_secs(10)).await;
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    /// WLAN aus und wieder an (wie „WLAN neu starten“ im Fork). Danach verbindet NetworkManager von selbst wieder
    pub async fn restart(&self) {
        let _in_arbeit = self.in_arbeit();
        log::info!("WLAN startet neu");
        if self.simulated {
            return;
        }
        if let Err(e) = run(&["radio", "wifi", "off"], Duration::from_secs(10)).await {
            log::warn!("WLAN ausschalten: {e:#}");
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
        // (das Einschalten darf nicht an einem einzelnen Fehler scheitern: sonst wäre die Box ohne Netz)
        for _ in 0..5 {
            match run(&["radio", "wifi", "on"], Duration::from_secs(10)).await {
                Ok(_) => break,
                Err(e) => log::warn!("WLAN einschalten: {e:#}"),
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        tokio::time::sleep(Duration::from_secs(20)).await;
    }

    pub async fn forget(&self, connection: &str) -> anyhow::Result<()> {
        let _in_arbeit = self.in_arbeit();
        if self.simulated {
            let mut sim = self.sim.lock().expect("sim");
            sim.saved.retain(|s| s != connection);
            if sim.current == connection {
                sim.current.clear();
            }
            return Ok(());
        }
        run(&["connection", "delete", "id", connection], Duration::from_secs(10)).await.map(|_| ())
    }
}

/// Hält den WLAN-Wächter zurück, solange es lebt
pub struct InArbeit(std::sync::Arc<std::sync::atomic::AtomicU32>);

impl Drop for InArbeit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waechter_wartet_immer_laenger() {
        let mut w = Waechter::new();
        assert_eq!(w.pruefe("192.168.1.1", true), WaechterTat::default());
        // drei schlechte Prüfungen, dann neu verbinden; danach nach 6, 12, 24, 30, 30
        let mut abstaende = vec![];
        let mut n = 0;
        let mut nein = 0;
        while abstaende.len() < 6 {
            n += 1;
            let tat = w.pruefe("192.168.1.1", false);
            nein += u32::from(tat.geholfen == Some(false));
            if tat.verbinden {
                abstaende.push(n);
                n = 0;
            }
        }
        assert_eq!(abstaende, [3, 6, 12, 24, 30, 30]);
        assert_eq!(nein, 1, "je Störung nur einmal melden");
        // Der Router ist wieder da: geholfen, und alles von vorn
        assert_eq!(w.pruefe("192.168.1.1", true), WaechterTat { verbinden: false, geholfen: Some(true) });
        assert_eq!(w.pruefe("192.168.1.1", true), WaechterTat::default());
        assert!(!w.pruefe("", false).verbinden);
        assert!(!w.pruefe("", false).verbinden);
        assert!(w.pruefe("", false).verbinden, "ohne Router genauso");
        // Ein anderes Netz: von vorn zählen
        assert!(!w.pruefe("10.0.0.1", false).verbinden);
        assert_eq!((w.schlecht, w.schwelle), (1, WAECHTER_SCHWELLE));
    }

    #[test]
    fn nur_eine_stehende_verbindung_zaehlt() {
        let text = |state: &str| format!("GENERAL.STATE:{state}\nGENERAL.CONNECTION:Haus\nIP4.ADDRESS[1]:192.168.1.5/24\n");
        assert!(steht(&text("100 (connected)")));
        for weg in ["30 (disconnected)", "50 (connecting (configuring))", "70 (connecting (getting IP configuration))", "110 (deactivating)", ""] {
            assert!(!steht(&text(weg)), "{weg}");
        }
        assert!(!steht(""));
        let gut = Status { ssid: "Haus".into(), ip: "192.168.1.5".into(), ..Status::default() };
        assert!(gut.geht());
        assert!(!Status { stumm: true, ..gut.clone() }.geht() && !Status { ip: String::new(), ..gut }.geht());
    }

    #[test]
    fn router_aus_dem_kernel() {
        let route = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
            wlan0\t00000000\t0100A8C0\t0003\t0\t0\t601\t00000000\t0\t0\t0\n\
            wlan1\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
            wlan1\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n";
        let (dev, gw) = parse_route(route).unwrap();
        assert_eq!((dev.as_str(), gw.to_string().as_str()), ("wlan1", "192.168.1.1"));
        assert!(parse_route("Iface\tDestination\n").is_none());
        let arp = "IP address       HW type     Flags       HW address            Mask     Device\n\
            192.168.1.1      0x1         0x2         02:00:00:00:00:01     *        wlan1\n\
            192.168.1.9      0x1         0x0         00:00:00:00:00:00     *        wlan1\n";
        assert!(parse_arp(arp, gw, "wlan1"));
        assert!(!parse_arp(arp, gw, "wlan0"));
        assert!(!parse_arp(arp, "192.168.1.9".parse().unwrap(), "wlan1"));
    }

    #[test]
    fn onboard_off_only_with_stick() {
        let dev = |name: &str, state: &str, usb: bool| Device { name: name.into(), state: state.into(), usb };
        let both = [dev("wlan1", "connected", true), dev("wlan0", "disconnected", false)];
        assert_eq!(onboard_plan(&both, true), vec![("wlan0".to_string(), false)]);
        assert!(onboard_plan(&both, false).is_empty());
        // schon aus: nichts zu tun; Schalter wieder an: anmelden
        let off = [dev("wlan1", "connected", true), dev("wlan0", "unmanaged", false)];
        assert!(onboard_plan(&off, true).is_empty());
        assert_eq!(onboard_plan(&off, false), vec![("wlan0".to_string(), true)]);
        // Stick gezogen: das eingebaute WLAN kommt zurück, auch wenn der Schalter auf „aus“ steht
        assert_eq!(onboard_plan(&[dev("wlan0", "unmanaged", false)], true), vec![("wlan0".to_string(), true)]);
    }

    #[test]
    fn terse_lines() {
        assert_eq!(split_terse(r"*:Haus\:WLAN:72:WPA2"), vec!["*", "Haus:WLAN", "72", "WPA2"]);
        assert_eq!(split_terse(r"a\\b:"), vec![r"a\b", ""]);
    }

    #[test]
    fn scan_list() {
        let text = " :Nachbar:40:WPA2:wlan0\n*:Haus:70:WPA2 WPA3:wlan0\n :Haus:80:WPA2:wlan1\n ::90:WPA2:wlan0\n :Offen:20::wlan1\n :Offen2:10:--:wlan1\n";
        let list = parse_scan(text);
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].ssid, "Haus");
        assert!(list[0].current);
        assert_eq!(list[0].signal, Some(80));
        // der Empfänger mit dem besseren Signal
        assert_eq!(list[0].device.as_deref(), Some("wlan1"));
        // (ohne Feld DEVICE wie früher)
        assert_eq!(parse_scan(" :Alt:50:WPA2\n")[0].device, None);
        assert!(!list.iter().find(|n| n.ssid == "Offen").unwrap().secured);
        assert!(!list.iter().find(|n| n.ssid == "Offen2").unwrap().secured);
    }

    #[test]
    fn connections_and_device() {
        assert_eq!(parse_connections("Haus:802-11-wireless\nWired:802-3-ethernet\nlo:loopback\n"), vec!["Haus"]);
        let (c, ip, gw) = parse_device("GENERAL.CONNECTION:Haus\nIP4.ADDRESS[1]:192.168.1.5/24\nIP4.GATEWAY:192.168.1.1\n");
        assert_eq!((c.as_str(), ip.as_str(), gw.as_str()), ("Haus", "192.168.1.5", "192.168.1.1"));
        let (c, ip, _) = parse_device("GENERAL.CONNECTION:--\nIP4.GATEWAY:--\n");
        assert!(c.is_empty() && ip.is_empty());
    }

    #[test]
    fn gespeichertes_wlan_am_anderen_empfaenger() {
        assert!(anderer_empfaenger("nmcli --wait: Error: Connection activation failed: device 'wlan0' not compatible with connection 'Haus'"));
        assert!(anderer_empfaenger("Error: No suitable device found for this connection (device wlan0 not available because profile is not compatible with device (mismatching interface name))."));
        assert!(!anderer_empfaenger("Error: Connection activation failed: Secrets were required, but not provided."));
        assert!(!anderer_empfaenger("Error: Timeout expired (40 seconds)"));
        assert!(!anderer_empfaenger("nmcli antwortet nicht"));
    }

    #[test]
    fn devices_usb_first() {
        let text = "wlan0:wifi:disconnected\np2p-dev-wlan0:wifi-p2p:disconnected\nwlan1:wifi:disconnected\neth0:ethernet:unavailable\nlo:loopback:unmanaged\n";
        let list = parse_devices(text, |d| d == "wlan1");
        assert_eq!(list.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["wlan1", "wlan0"]);
        // verbunden geht vor, nicht bereit kommt zuletzt
        let list = parse_devices("wlan0:wifi:connected\nwlan1:wifi:disconnected\n", |d| d == "wlan1");
        assert_eq!(list[0].name, "wlan0");
        let list = parse_devices("wlan0:wifi:disconnected\nwlan1:wifi:unavailable\n", |d| d == "wlan1");
        assert_eq!(list[0].name, "wlan0");
        assert!(!list[1].usable());
    }

    #[test]
    fn connect_errors() {
        assert!(connect_error_text("nmcli --wait: Error: No network with SSID 'Haus' found.", "Haus", true).contains("nicht in Reichweite"));
        assert!(connect_error_text("Error: Connection activation failed: Secrets were required, but not provided.", "Haus", true).contains("Passwort"));
        assert!(connect_error_text("Error: Timeout expired (40 seconds)", "Haus", true).contains("antwortet nicht"));
        assert_eq!(connect_error_text("Error: No Wi-Fi device found.", "Haus", true), NO_DEVICE);
        assert_eq!(connect_error_text(NO_DEVICE, "Haus", true), NO_DEVICE);
        assert_eq!(connect_error_text(&format!("x: {BLOCKED}"), "Haus", true), BLOCKED);
        // U-15: bei einem offenen WLAN nicht nach dem Passwort fragen
        assert!(!connect_error_text("Error: Connection activation failed.", "Cafe", false).contains("Passwort"));
    }

    #[test]
    fn checks_names_and_passwords() {
        assert!(valid_ssid("Haus WLAN"));
        assert!(!valid_ssid(""));
        assert!(!valid_ssid("-rf"));
        assert!(!valid_ssid("a\nb"));
        assert!(!valid_ssid(&"x".repeat(33)));
        assert!(valid_password("geheim123", true));
        assert!(!valid_password("kurz", true));
        assert!(!valid_password("", true));
        assert!(valid_password("", false));
        assert!(!valid_password("zeile\nneu1", true));
        assert!(valid_password(&"ab".repeat(32), true));
        assert!(!valid_password(&"x".repeat(64), true));
        // der Grund fürs Display
        assert_eq!(password_problem("Bärenhöhle1", true), Some("WLAN-Passwörter haben keine Umlaute und kein ß."));
        assert_eq!(password_problem(&"x".repeat(64), true), Some("Ein Passwort mit 64 Zeichen besteht nur aus 0–9 und a–f."));
        assert_eq!(password_problem("kurz", true), Some("Das Passwort braucht 8 bis 63 Zeichen."));
        assert_eq!(password_problem("geheim123", true), None);
    }
}
