//! WLAN über NetworkManager (`nmcli`): Netze in Reichweite, verbinden, Passwort ändern, vergessen, Adresse der Box.
//!
//! Wie die WLAN-Seite der MuPiBox, aber nur für das eingebaute WLAN (die neue Box hat kein LAN und keinen
//! zweiten Adapter). `nmcli` wird immer mit getrennten Argumenten aufgerufen, nie über eine Shell; Namen und
//! Passwörter werden vorher geprüft und nie ins Protokoll geschrieben.

use std::time::Duration;

use tokio::process::Command;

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
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub host: String,
    /// Verbundenes Netz (leer: keins)
    pub ssid: String,
    pub ip: String,
    pub gateway: String,
    pub signal: Option<u8>,
}

/// Ein WLAN-Name, den die Box annimmt: 1–32 Bytes, keine Steuerzeichen, kein „-“ am Anfang (sonst hielte nmcli
/// ihn für eine Option)
pub fn valid_ssid(ssid: &str) -> bool {
    !ssid.is_empty() && ssid.len() <= 32 && !ssid.starts_with('-') && !ssid.chars().any(char::is_control)
}

/// WPA-Passwort: 8–63 druckbare ASCII-Zeichen oder 64 Hex-Zeichen; leer nur für offene Netze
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

/// Netze aus `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY device wifi list`: je Name einmal (das stärkste Signal),
/// versteckte Netze ohne Namen weg, nach Signal sortiert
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
        };
        match out.iter_mut().find(|n| n.ssid == net.ssid) {
            Some(n) => {
                n.current |= net.current;
                n.signal = n.signal.max(net.signal);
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

/// Netzwerk der Box (am PC: erfundene Beispielnetze)
#[derive(Clone)]
pub struct Net {
    simulated: bool,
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
        Net { simulated, sim: std::sync::Arc::new(std::sync::Mutex::new(sim)) }
    }

    pub async fn wifi_device() -> String {
        if let Ok(text) = run(&["-t", "-f", "DEVICE,TYPE", "device"], Duration::from_secs(5)).await {
            for line in text.lines() {
                let f = split_terse(line);
                if f.len() >= 2 && f[1] == "wifi" {
                    return f[0].clone();
                }
            }
        }
        "wlan0".into()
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
            };
        }
        let dev = Self::wifi_device().await;
        let text = run(&["-t", "-f", "GENERAL.CONNECTION,IP4.ADDRESS,IP4.GATEWAY", "device", "show", &dev], Duration::from_secs(5))
            .await
            .unwrap_or_default();
        let (conn, ip, gateway) = parse_device(&text);
        let mut status = Status { host: hostname(), ip, gateway, ..Status::default() };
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
        let mut list = parse_scan(
            &run(
                &["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "device", "wifi", "list", "--rescan", if rescan { "yes" } else { "auto" }],
                Duration::from_secs(30),
            )
            .await?,
        );
        let saved = parse_connections(&run(&["-t", "-f", "NAME,TYPE", "connection", "show"], Duration::from_secs(5)).await?);
        for name in saved {
            let ssid = self.ssid_of(&name).await.unwrap_or_else(|| name.clone());
            match list.iter_mut().find(|n| n.ssid == ssid) {
                Some(n) => n.saved = Some(name),
                None => list.push(Network { ssid, signal: None, secured: true, current: false, saved: Some(name) }),
            }
        }
        Ok(list)
    }

    /// Mit einem Netz verbinden (neu, oder ein gespeichertes mit neuem Passwort)
    pub async fn connect(&self, ssid: &str, password: &str, secured: bool, saved: Option<&str>) -> anyhow::Result<()> {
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
        let dev = Self::wifi_device().await;
        match saved {
            Some(name) => {
                if secured {
                    run(&["connection", "modify", "id", name, "wifi-sec.key-mgmt", "wpa-psk", "wifi-sec.psk", password], Duration::from_secs(10))
                        .await?;
                }
                run(&["--wait", "40", "connection", "up", "id", name, "ifname", &dev], Duration::from_secs(45)).await?;
            }
            None => {
                let mut args = vec!["--wait", "40", "device", "wifi", "connect", ssid];
                if secured {
                    args.extend(["password", password]);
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

    pub async fn forget(&self, connection: &str) -> anyhow::Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terse_lines() {
        assert_eq!(split_terse(r"*:Haus\:WLAN:72:WPA2"), vec!["*", "Haus:WLAN", "72", "WPA2"]);
        assert_eq!(split_terse(r"a\\b:"), vec![r"a\b", ""]);
    }

    #[test]
    fn scan_list() {
        let text = " :Nachbar:40:WPA2\n*:Haus:70:WPA2 WPA3\n :Haus:80:WPA2\n ::90:WPA2\n :Offen:20:\n :Offen2:10:--\n";
        let list = parse_scan(text);
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].ssid, "Haus");
        assert!(list[0].current);
        assert_eq!(list[0].signal, Some(80));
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
    }
}
