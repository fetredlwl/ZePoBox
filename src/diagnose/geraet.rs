//! Das Gerät: wie die Anzeige läuft (Modus, Takt, Licht, Overlay), welcher WLAN-Empfänger steckt, was der Kernel
//! meldet. Damit lassen sich Flackern, verwischtes Bild und WLAN-Ärger ohne SD-Karte im PC untersuchen.
//!
//! Vieles davon darf nur root lesen. Das macht `packaging/bericht.sh` alle fünf Minuten und legt nur Zahlen und
//! Wörter in `/run/zepobox-geraet` ab. Hier werden sie gegen feste Listen geprüft: Was nicht passt, fällt weg.

use super::ereignis::{Anschluss, Empfaenger, Geraet, Overlay, UpdateErgebnis, WlanErgebnis, Zeichnet};

pub const QUELLE: &str = "/run/zepobox-geraet";
const UPDATE: &str = "/opt/zepobox/update-ergebnis";

/// `SCHLÜSSEL=WERT`-Zeilen von bericht.sh
pub fn lesen(text: &str) -> Geraet {
    let wert = |k: &str| text.lines().find_map(|l| l.trim().strip_prefix(k)?.strip_prefix('=')).map(str::trim);
    let zahl = |k: &str| wert(k)?.parse::<u32>().ok();
    let ja = |k: &str| match wert(k)? {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    };
    Geraet {
        breite: zahl("breite"),
        hoehe: zahl("hoehe"),
        hz: zahl("hz"),
        takt_khz: zahl("takt_khz"),
        zeichnet: None,
        licht: zahl("licht"),
        licht_max: zahl("licht_max"),
        overlay: wert("overlay").filter(|w| !w.is_empty()).map(|w| match w {
            "waveshare" => Overlay::Waveshare,
            "offiziell" => Overlay::Offiziell,
            "keins" => Overlay::Keins,
            _ => Overlay::Sonstiges,
        }),
        auto_erkennung: ja("auto_erkennung"),
        dsi_fehler: zahl("dsi_fehler"),
        grafik_fehler: zahl("grafik_fehler"),
        usb_getrennt: zahl("usb_getrennt"),
        firmware_fehlt: zahl("firmware_fehlt"),
        karte_fehler: zahl("karte_fehler"),
        funk_gesperrt: ja("funk_gesperrt"),
        wlan_empfaenger: zahl("wlan_empfaenger"),
        wlan_treiber: wert("wlan_treiber").filter(|w| !w.is_empty()).map(empfaenger),
        wlan_anschluss: wert("wlan_anschluss").filter(|w| !w.is_empty()).map(|w| match w {
            "usb" => Anschluss::Usb,
            "sdio" | "mmc" => Anschluss::Eingebaut,
            _ => Anschluss::Sonstiger,
        }),
        wlan_abgelehnt: zahl("wlan_abgelehnt"),
        wlan_abbrueche: zahl("wlan_abbrueche"),
        dienst_neustarts: zahl("dienst_neustarts"),
    }
}

/// Name des Treibers → Bauart des WLAN-Empfängers
fn empfaenger(treiber: &str) -> Empfaenger {
    let t = treiber.to_lowercase();
    let hat = |w: &[&str]| w.iter().any(|x| t.contains(x));
    if hat(&["brcmfmac"]) {
        Empfaenger::Broadcom
    } else if hat(&["8822b", "88x2b"]) {
        Empfaenger::Rtl8822bu
    } else if hat(&["8821c"]) {
        Empfaenger::Rtl8821cu
    } else if hat(&["8821a", "8812a"]) {
        Empfaenger::Rtl8812au
    } else if hat(&["8188", "8192", "8723", "8xxxu"]) {
        Empfaenger::Rtl8188
    } else if hat(&["rtw", "rtl"]) {
        Empfaenger::Realtek
    } else if hat(&["mt7", "rt2800"]) {
        Empfaenger::Mediatek
    } else if hat(&["ath"]) {
        Empfaenger::Atheros
    } else {
        Empfaenger::Sonstiger
    }
}

/// Zeichnet die Grafikeinheit oder der Prozessor? (die Bibliothek für die Grafikeinheit ist geladen oder nicht)
fn zeichnet() -> Option<Zeichnet> {
    let karte = std::fs::read_to_string("/proc/self/maps").ok()?;
    Some(if karte.contains("libEGL") { Zeichnet::Grafikeinheit } else { Zeichnet::Prozessor })
}

/// Der Stand von eben; None: bericht.sh lief noch nicht (oder am PC)
pub fn messen() -> Option<Geraet> {
    let mut g = lesen(&std::fs::read_to_string(QUELLE).ok()?);
    g.zeichnet = zeichnet();
    Some(g)
}

/// Warum eine WLAN-Verbindung nicht klappte (aus der Meldung von nmcli; die Meldung selbst bleibt auf der Box)
pub fn wlan_ergebnis(fehler: &str) -> WlanErgebnis {
    let t = fehler.to_lowercase();
    let hat = |w: &[&str]| w.iter().any(|x| t.contains(x));
    if hat(&["secrets were required", "802-11-wireless-security", "passwort", "password", "psk"]) {
        WlanErgebnis::Passwort
    } else if hat(&["no network with ssid", "could not be found", "not find"]) {
        WlanErgebnis::NichtGefunden
    } else if hat(&["ip configuration", "dhcp"]) {
        WlanErgebnis::Adresse
    } else if t.contains(&crate::net::NO_DEVICE.to_lowercase()) || hat(&["no suitable device", "no wi-fi device"]) {
        WlanErgebnis::KeinEmpfaenger
    } else if t.contains(&crate::net::BLOCKED.to_lowercase()) {
        WlanErgebnis::Gesperrt
    } else if hat(&["timeout", "timed out", "expired", "too long", "elapsed", "antwortet nicht"]) {
        WlanErgebnis::Zeit
    } else {
        WlanErgebnis::Sonstiges
    }
}

/// Wie das letzte Update ausging (update.sh schreibt ein Wort), samt Zeitpunkt der Datei: `seit` merkt sich, was schon
/// aufgezeichnet ist
pub fn update_ergebnis(seit: u64) -> Option<(u64, UpdateErgebnis)> {
    let zeit = std::fs::metadata(UPDATE).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    if zeit <= seit {
        return None;
    }
    let e = match std::fs::read_to_string(UPDATE).ok()?.trim() {
        "ok" => UpdateErgebnis::Ok,
        "laden" => UpdateErgebnis::Laden,
        "einspielen" => UpdateErgebnis::Einspielen,
        "zurueck" => UpdateErgebnis::Zurueck,
        _ => return None,
    };
    Some((zeit, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_zahlen_und_feste_woerter() {
        let g = lesen("breite=800\nhoehe=480\nhz=60\ntakt_khz=27777\nlicht=200\nlicht_max=255\noverlay=waveshare\nauto_erkennung=0\ndsi_fehler=0\nwlan_treiber=rtw_8822bu\nwlan_anschluss=usb\nfunk_gesperrt=Lea\nusb_getrennt=\n");
        assert_eq!((g.breite, g.hoehe, g.hz, g.takt_khz), (Some(800), Some(480), Some(60), Some(27_777)));
        assert_eq!((g.overlay, g.auto_erkennung), (Some(Overlay::Waveshare), Some(false)));
        assert_eq!((g.wlan_treiber, g.wlan_anschluss), (Some(Empfaenger::Rtl8822bu), Some(Anschluss::Usb)));
        assert_eq!((g.funk_gesperrt, g.usb_getrennt), (None, None));
        // Unbekanntes wird nie wörtlich übernommen
        let g = lesen("wlan_treiber=Leas Stick\noverlay=geheim\nwlan_anschluss=x");
        let text = serde_json::to_string(&g).unwrap();
        assert_eq!(text, r#"{"overlay":"sonstiges","wlan_treiber":"sonstiger","wlan_anschluss":"sonstiger"}"#);
        assert_eq!(lesen(""), Geraet::default());
    }

    #[test]
    fn wlan_fehler_ohne_namen() {
        let f = |t: &str| wlan_ergebnis(t);
        assert_eq!(f("nmcli --wait: Error: Connection activation failed: Secrets were required, but not provided."), WlanErgebnis::Passwort);
        assert_eq!(f("Error: No network with SSID 'Erfunden' found."), WlanErgebnis::NichtGefunden);
        assert_eq!(f("IP configuration could not be reserved (no available address, timeout, etc.)."), WlanErgebnis::Adresse);
        assert_eq!(f(crate::net::NO_DEVICE), WlanErgebnis::KeinEmpfaenger);
        assert_eq!(f(crate::net::BLOCKED), WlanErgebnis::Gesperrt);
        assert_eq!(f("etwas ganz anderes"), WlanErgebnis::Sonstiges);
    }
}
