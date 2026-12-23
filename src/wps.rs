//! WLAN per WPS-Taste am Router (nur „Push-Button“, nie die unsichere PIN-Variante).
//!
//! Die Box spricht dafür direkt mit `wpa_supplicant` über D-Bus (`fi.w1.wpa_supplicant1`), dem Teil, mit dem auch
//! NetworkManager das WLAN bedient. `wpa_supplicant` soll die Zugangsdaten nicht selbst speichern
//! (`ProcessCredentials` aus): die Box nimmt WLAN-Name und Passwort entgegen und legt damit eine ganz normale
//! Verbindung in NetworkManager an (`net::connect`), so als wären sie von Hand eingetippt.
//!
//! Rechte: der Benutzer `zepobox` darf mit `wpa_supplicant` sprechen (Gruppe `netdev`, dazu eine eigene
//! D-Bus-Regel aus `install.sh`). Zugangsdaten werden nie ins Protokoll geschrieben.

use std::collections::HashMap;
use std::time::Duration;

use futures_util::StreamExt;
use tokio::sync::oneshot;
use zbus::{OwnedObjectPath, OwnedVariant as OwnedValue, Variant as Value};

/// So lange wartet die Box auf den Router (wie der Router selbst: 2 Minuten)
pub const WAIT: Duration = Duration::from_secs(120);

const SERVICE: &str = "fi.w1.wpa_supplicant1";
const ROOT: &str = "/fi/w1/wpa_supplicant1";
const WPS: &str = "fi.w1.wpa_supplicant1.Interface.WPS";

/// Was der Router geschickt hat
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub ssid: String,
    /// Passwort (8–63 Zeichen) oder Schlüssel (64 Hex-Zeichen); leer: offenes Netz
    pub key: String,
}

impl std::fmt::Debug for Credentials {
    // (das Passwort nie ausgeben, auch nicht aus Versehen im Protokoll)
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials").field("ssid", &self.ssid).field("key", &"…").finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WpsError {
    /// Kein Router hat sich in den 2 Minuten gemeldet
    Timeout,
    /// Abgebrochen am Display
    Cancelled,
    /// Mehrere Router gleichzeitig im WPS-Modus
    Overlap,
    /// Kein WLAN-Empfänger bereit (oder wpa_supplicant kennt keinen)
    NoDevice,
    /// Sonst etwas (Router lehnt ab, wpa_supplicant nicht erreichbar, …)
    Failed(String),
}

impl WpsError {
    /// Ein Satz für das Display (None: nichts zeigen)
    pub fn text(&self) -> Option<&'static str> {
        match self {
            WpsError::Cancelled => None,
            WpsError::Timeout => Some("Kein Router hat sich gemeldet.\nIst WPS am Router eingeschaltet?"),
            WpsError::Overlap => Some("Gerade sind mehrere Router im WPS-Modus.\nBitte in zwei Minuten noch einmal."),
            WpsError::NoDevice => Some(crate::net::NO_DEVICE),
            WpsError::Failed(_) => Some("WPS hat nicht geklappt.\nBitte das WLAN aus der Liste wählen."),
        }
    }
}

/// Wartet auf die WPS-Taste am Router. `ifaces`: die WLAN-Empfänger, der beste zuerst (der erste, den
/// wpa_supplicant kennt, wartet). `cancel`: Abbrechen am Display.
pub async fn push_button(ifaces: &[String], simulated: bool, cancel: oneshot::Receiver<()>) -> Result<Credentials, WpsError> {
    if simulated {
        // Am PC: nach 4 s „meldet sich“ ein erfundener Router
        return tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(4)) => Ok(Credentials { ssid: "WPS-Beispiel".into(), key: "beispiel123".into() }),
            _ = cancel => Err(WpsError::Cancelled),
        };
    }
    let conn = zbus::Connection::system().await.map_err(fail)?;
    let root = zbus::Proxy::new(&conn, SERVICE, ROOT, SERVICE).await.map_err(fail)?;
    let mut path: Option<OwnedObjectPath> = None;
    for iface in ifaces {
        match root.call("GetInterface", &(iface.as_str(),)).await {
            Ok(p) => {
                log::info!("WPS: warte über {iface}");
                path = Some(p);
                break;
            }
            Err(e) => log::warn!("WPS: {iface} nicht bereit: {e}"),
        }
    }
    let Some(path) = path else {
        log::warn!("WPS: kein Empfänger bereit ({})", ifaces.join(", "));
        return Err(WpsError::NoDevice);
    };
    let wps = zbus::Proxy::new(&conn, SERVICE, path, WPS).await.map_err(fail)?;

    // Zugangsdaten nur melden, nicht selbst speichern (NetworkManager bekommt sie gleich von der Box)
    let before: bool = wps.get_property("ProcessCredentials").await.unwrap_or(true);
    if let Err(e) = wps.set_property("ProcessCredentials", false).await {
        log::warn!("WPS: ProcessCredentials: {e}");
    }
    let result = run(&wps, cancel).await;
    if result.is_err() {
        let _ = wps.call_method("Cancel", &()).await;
    }
    if let Err(e) = wps.set_property("ProcessCredentials", before).await {
        log::warn!("WPS: ProcessCredentials zurück: {e}");
    }
    match &result {
        // (ohne den Namen des Netzes: Protokolle lassen sich herunterladen und weitergeben)
        Ok(_) => log::info!("WPS: Zugangsdaten erhalten"),
        Err(e) => log::info!("WPS: {e:?}"),
    }
    result
}

async fn run(wps: &zbus::Proxy<'_>, cancel: oneshot::Receiver<()>) -> Result<Credentials, WpsError> {
    // (erst die Signale abonnieren, dann starten: sonst könnte die Antwort schon vorbei sein)
    let mut creds = wps.receive_signal("Credentials").await.map_err(fail)?;
    let mut events = wps.receive_signal("Event").await.map_err(fail)?;
    let args: HashMap<&str, Value> = HashMap::from([("Role", Value::from("enrollee")), ("Type", Value::from("pbc"))]);
    let _: HashMap<String, OwnedValue> = wps.call("Start", &(args,)).await.map_err(fail)?;

    let wait = tokio::time::sleep(WAIT);
    tokio::pin!(wait, cancel);
    loop {
        tokio::select! {
            Some(msg) = creds.next() => {
                let dict: HashMap<String, OwnedValue> = msg.body().deserialize().map_err(fail)?;
                return credentials(&dict).ok_or_else(|| WpsError::Failed("Zugangsdaten unvollständig".into()));
            }
            Some(msg) = events.next() => {
                let (name, args): (String, HashMap<String, OwnedValue>) = msg.body().deserialize().map_err(fail)?;
                match name.as_str() {
                    "pbc-overlap" => return Err(WpsError::Overlap),
                    "fail" => {
                        // (nur Fehlernummern, nie Zugangsdaten)
                        let detail: Vec<String> = args.iter().map(|(k, v)| format!("{k}={v:?}")).collect();
                        return Err(WpsError::Failed(format!("Router lehnt ab ({})", detail.join(", "))));
                    }
                    // „success“ kommt nach den Zugangsdaten; „m2d“: Router noch nicht bereit, weiter warten
                    _ => {}
                }
            }
            _ = &mut wait => return Err(WpsError::Timeout),
            _ = &mut cancel => return Err(WpsError::Cancelled),
        }
    }
}

fn fail(e: impl std::fmt::Display) -> WpsError {
    WpsError::Failed(e.to_string())
}

/// Bytes aus einem D-Bus-Wert `ay`
fn bytes(v: &OwnedValue) -> Option<Vec<u8>> {
    match &**v {
        Value::Array(a) => a.iter().map(|x| if let Value::U8(b) = x { Some(*b) } else { None }).collect(),
        _ => None,
    }
}

/// Die Zugangsdaten aus dem Signal `Credentials` (SSID und Key als Bytes)
fn credentials(dict: &HashMap<String, OwnedValue>) -> Option<Credentials> {
    let ssid = String::from_utf8(dict.get("SSID").and_then(bytes)?).ok()?;
    let key = dict.get("Key").and_then(bytes).map(String::from_utf8).transpose().ok()?.unwrap_or_default();
    // (manche Router hängen ein Nullbyte an)
    let key = key.trim_end_matches('\0').to_string();
    let ssid = ssid.trim_end_matches('\0').to_string();
    (!ssid.is_empty()).then_some(Credentials { ssid, key })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::Array;

    fn ay(b: &[u8]) -> OwnedValue {
        OwnedValue::try_from(Value::from(Array::from(b.to_vec()))).unwrap()
    }

    #[test]
    fn reads_credentials() {
        let dict = HashMap::from([("SSID".to_string(), ay(b"Beispiel-WLAN")), ("Key".to_string(), ay(b"geheim123\0"))]);
        let c = credentials(&dict).unwrap();
        assert_eq!(c.ssid, "Beispiel-WLAN");
        assert_eq!(c.key, "geheim123");
        // offenes Netz: kein Key
        let open = HashMap::from([("SSID".to_string(), ay(b"Offen"))]);
        assert_eq!(credentials(&open).unwrap().key, "");
        // ohne SSID: nichts
        assert!(credentials(&HashMap::new()).is_none());
    }

    #[test]
    fn never_prints_the_key() {
        let c = Credentials { ssid: "Netz".into(), key: "geheim123".into() };
        assert!(!format!("{c:?}").contains("geheim"));
    }

    #[test]
    fn texts() {
        assert!(WpsError::Cancelled.text().is_none());
        assert!(WpsError::Timeout.text().unwrap().contains("WPS"));
    }
}
