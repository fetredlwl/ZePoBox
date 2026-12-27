//! Betriebssystem aktualisieren (nur noch als Dienst, die Eltern-App zeigt es nicht mehr), wie in der MuPiBox: `apt-get update` und `upgrade`.
//!
//! Das macht der Dienst `zepobox-system-update.service` mit root-Rechten (packaging/system-update.sh); die Box darf
//! ihn nur starten (polkit). Sie läuft dabei weiter. Solange er arbeitet, geht sie nicht aus.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::process::Command;

const DIENST: &str = "zepobox-system-update.service";
/// So viele Zeilen der Ausgabe zeigt die Seite
const ZEILEN: &str = "60";
/// Am PC: so lange „läuft“ die erfundene Aktualisierung
const SIM_DAUER: Duration = Duration::from_secs(3);
static SIM_START: Mutex<Option<Instant>> = Mutex::new(None);

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Stand {
    /// nie (seit dem Hochfahren), laeuft, fertig, fehler, fehlt (die Box braucht erst ein ZePoBox-Update)
    pub zustand: &'static str,
    pub ausgabe: Vec<String>,
}

/// Aus `systemctl show -p LoadState,ActiveState,Result,ExecMainStartTimestampMonotonic`
fn zustand(text: &str) -> &'static str {
    let wert = |name: &str| text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('=')).unwrap_or("").trim();
    match (wert("LoadState"), wert("ActiveState")) {
        ("loaded", "active" | "activating" | "reloading" | "deactivating") => "laeuft",
        ("loaded", _) if wert("Result") != "success" => "fehler",
        ("loaded", _) if matches!(wert("ExecMainStartTimestampMonotonic"), "" | "0") => "nie",
        ("loaded", _) => "fertig",
        _ => "fehlt",
    }
}

async fn nachsehen() -> &'static str {
    let args = ["show", DIENST, "-p", "LoadState,ActiveState,Result,ExecMainStartTimestampMonotonic"];
    match tokio::time::timeout(Duration::from_secs(5), Command::new("systemctl").args(args).kill_on_drop(true).output()).await {
        Ok(Ok(o)) => zustand(&String::from_utf8_lossy(&o.stdout)),
        _ => "fehlt",
    }
}

fn sim() -> &'static str {
    match *SIM_START.lock().expect("sim") {
        None => "nie",
        Some(t) if t.elapsed() < SIM_DAUER => "laeuft",
        Some(_) => "fertig",
    }
}

pub async fn laeuft(simulated: bool) -> bool {
    (if simulated { sim() } else { nachsehen().await }) == "laeuft"
}

pub async fn stand(simulated: bool) -> Stand {
    if simulated {
        let zustand = sim();
        let ausgabe = if zustand == "nie" { vec![] } else { vec!["Paketlisten holen".into(), "Pakete aktualisieren".into()] };
        return Stand { zustand, ausgabe };
    }
    let zustand = nachsehen().await;
    let ausgabe = if matches!(zustand, "nie" | "fehlt") {
        vec![]
    } else {
        // (nur die Ausgabe des Dienstes aus diesem Lauf; sie enthält Paketnamen, sonst nichts)
        let args = ["-u", DIENST, "-b", "-n", ZEILEN, "-o", "cat", "--no-pager"];
        match tokio::time::timeout(Duration::from_secs(10), Command::new("journalctl").args(args).kill_on_drop(true).output()).await {
            Ok(Ok(o)) => String::from_utf8_lossy(&o.stdout).lines().map(|l| l.chars().take(200).collect()).collect(),
            _ => vec![],
        }
    };
    Stand { zustand, ausgabe }
}

pub async fn starten(simulated: bool) -> anyhow::Result<()> {
    if simulated {
        *SIM_START.lock().expect("sim") = Some(Instant::now());
        return Ok(());
    }
    let status = Command::new("systemctl").args(["start", "--no-block", DIENST]).status().await?;
    anyhow::ensure!(status.success(), "systemctl start {DIENST}: {status}");
    // Wie es ausging, für die Diagnose
    tokio::spawn(async {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2 * 3600) {
            tokio::time::sleep(Duration::from_secs(15)).await;
            match nachsehen().await {
                "laeuft" => {}
                z @ ("fertig" | "fehler") => {
                    log::info!("Betriebssystem aktualisieren: {z}");
                    crate::diagnose::ereignis(crate::diagnose::ereignis::Ereignis::SystemUpdate { geklappt: z == "fertig" });
                    return;
                }
                _ => return,
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_service_state() {
        let show = |load: &str, active: &str, result: &str, start: &str| {
            zustand(&format!("Result={result}\nExecMainStartTimestampMonotonic={start}\nLoadState={load}\nActiveState={active}\n"))
        };
        assert_eq!(show("loaded", "inactive", "success", "0"), "nie");
        assert_eq!(show("loaded", "activating", "success", "81234567"), "laeuft");
        assert_eq!(show("loaded", "inactive", "success", "81234567"), "fertig");
        assert_eq!(show("loaded", "failed", "exit-code", "81234567"), "fehler");
        assert_eq!(show("not-found", "inactive", "success", "0"), "fehlt");
        assert_eq!(zustand(""), "fehlt");
    }
}
