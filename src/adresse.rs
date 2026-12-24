//! Adresse der Box im Heimnetz („zepobox“ → `http://zepobox.local`). Getrennt vom Namen der Box: Zwei Boxen dürfen
//! gleich heißen, aber jede braucht ihre eigene Adresse.
//!
//! Den Rechnernamen ändern darf nur root. Die Box legt den Wunsch in `adresse` im Datenordner ab und startet den Dienst
//! `zepobox-adresse` (packaging/adresse.sh), der ihn noch einmal prüft und einträgt.

use std::path::Path;
use std::time::Duration;
use tokio::process::Command;

/// Aus einer Eingabe die Adresse: Kleinbuchstaben, Ziffern, Bindestrich; „http://“ und „.local“ dürfen dabeistehen
pub fn gueltig(text: &str) -> Option<String> {
    let t = text.trim().to_ascii_lowercase();
    let t = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")).unwrap_or(&t);
    let t = t.trim_end_matches('/');
    let t = t.strip_suffix(".local").unwrap_or(t);
    let ok = (2..=30).contains(&t.len())
        && t.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !t.starts_with('-')
        && !t.ends_with('-')
        && t.bytes().any(|b| b.is_ascii_lowercase())
        && t != "localhost";
    ok.then(|| t.to_string())
}

async fn ausgabe(programm: &str, args: &[&str], sekunden: u64) -> Option<String> {
    let lauf = Command::new(programm).args(args).kill_on_drop(true).output();
    let out = tokio::time::timeout(Duration::from_secs(sekunden), lauf).await.ok()?.ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Meldet sich schon ein anderes Gerät unter dieser Adresse?
pub async fn vergeben(name: &str) -> bool {
    ausgabe("avahi-resolve-host-name", &["-4", &format!("{name}.local")], 7).await.is_some_and(|t| !t.is_empty())
}

/// `s "zepobox-2.local"` → `zepobox-2`
fn aus_busctl(text: &str) -> Option<String> {
    gueltig(text.trim().strip_prefix("s ")?.trim_matches('"'))
}

/// Unter welcher Adresse die Box gerade wirklich erreichbar ist: Gibt es sie im Netz schon, hängt Avahi „-2“ an
pub async fn im_netz() -> Option<String> {
    let args = ["--system", "call", "org.freedesktop.Avahi", "/", "org.freedesktop.Avahi.Server", "GetHostNameFqdn"];
    aus_busctl(&ausgabe("busctl", &args, 3).await?)
}

/// Neue Adresse eintragen. Ok: Sie gilt
pub async fn setzen(datei: &Path, name: &str, simulate: bool) -> Result<(), String> {
    crate::state::write_atomic(datei, format!("{name}\n").as_bytes()).map_err(|e| format!("Die Adresse ließ sich nicht speichern: {e}"))?;
    if simulate {
        return Ok(());
    }
    let lauf = Command::new("systemctl").args(["start", "zepobox-adresse.service"]).status();
    match tokio::time::timeout(Duration::from_secs(40), lauf).await {
        Ok(Ok(s)) if s.success() && crate::net::hostname() == name => Ok(()),
        andere => {
            log::warn!("Adresse der Box: zepobox-adresse: {andere:?}");
            Err("Die Adresse ließ sich nicht ändern. Mehr steht unter Protokolle.".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adressen_sind_streng() {
        for (text, soll) in [("Leos-Box", "leos-box"), (" http://kueche.local/ ", "kueche"), ("box2", "box2")] {
            assert_eq!(gueltig(text).as_deref(), Some(soll), "{text}");
        }
        for text in ["", "x", "-box", "box-", "leos box", "küche", "box.example.de", "a;reboot", "192", "localhost", &"x".repeat(31)] {
            assert_eq!(gueltig(text), None, "{text}");
        }
        assert_eq!(aus_busctl("s \"zepobox-2.local\"\n").as_deref(), Some("zepobox-2"));
        assert_eq!(aus_busctl("Call failed"), None);
    }

    /// Das Skript, das root ausführt, prüft genauso streng wie die Eltern-Seite und ist im Paket und in den Rechten
    #[test]
    fn dienst_ist_eingerichtet() {
        let install = include_str!("../packaging/install.sh");
        assert!(install.contains(r#"action.lookup("unit") == "zepobox-adresse.service""#));
        assert!(install.contains("/opt/zepobox/adresse.sh") && install.contains("/etc/systemd/system/zepobox-adresse.service"));
        assert!(include_str!("../.github/workflows/build.yml").contains("packaging/adresse.sh packaging/zepobox-adresse.service"));
        assert!(include_str!("../packaging/zepobox-adresse.service").contains("/opt/zepobox/adresse.sh"));
    }
}
