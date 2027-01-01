//! Sicherheits-Updates des Betriebssystems (packaging/system-update.sh). Die Eltern-App merkt nur einen Wunsch vor; die
//! Box startet den Dienst sofort, auch während etwas spielt (Ton, Funk und Grafik bleiben ohnehin liegen), aber nie im
//! selben Schritt wie ein Update der ZePoBox: Das läuft zuerst.
//!
//! Das macht der Dienst `zepobox-system-update.service` mit root-Rechten (packaging/system-update.sh); die Box darf
//! ihn nur starten (polkit). Sie läuft dabei weiter. Solange er arbeitet, geht sie nicht aus.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::diagnose::ereignis::{Ereignis, SystemAlter, SystemErgebnis, SystemWartend};

use serde::Serialize;
use tokio::process::Command;

const DIENST: &str = "zepobox-system-update.service";
/// So viele Zeilen der Ausgabe zeigt die Seite
const ZEILEN: &str = "60";
/// Am PC: so lange „läuft“ die erfundene Aktualisierung
const SIM_DAUER: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Stand {
    /// nie (seit dem Hochfahren), laeuft, fertig, fehler, fehlt (die Box braucht erst ein ZePoBox-Update)
    pub zustand: &'static str,
    pub ausgabe: Vec<String>,
    /// Letzter erfolgreicher Lauf, Sekunden seit 1970
    pub erfolg: Option<u64>,
    /// Ergebnis des letzten Laufs: ok, uhr, platz, netz, paket; leer: noch keiner
    pub grund: &'static str,
    /// Heikle Pakete, die noch warten
    pub wartend: Option<u32>,
    /// Vorgemerkt, die Box wartet auf eine ruhige Zeit
    pub wartet: bool,
}

/// Schreibt system-update.sh (nur root), jeder darf es lesen
const STAND_DATEI: &str = "/var/lib/zepobox-system/stand";
/// Von update.sh: Die neue Version ist noch nicht geprüft
const UNBESTAETIGT: &str = "/opt/zepobox/unbestaetigt";
const WUNSCH_HOECHSTENS: Duration = Duration::from_secs(7 * 24 * 3600);
/// Bis dahin nach dem Anfordern gilt ein Update der ZePoBox als „läuft gleich“, auch wenn der Dienst noch nichts meldet
const ZEPOBOX_ANLAUF: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ergebnis {
    pub erfolg: Option<u64>,
    pub grund: &'static str,
    pub wartend: Option<u32>,
}

/// Aus der Datei von system-update.sh (nur bekannte Wörter und Zahlen)
pub fn ergebnis(text: &str) -> Ergebnis {
    let wert = |name: &str| text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('=')).unwrap_or("").trim();
    let grund = ["ok", "uhr", "platz", "netz", "paket", "belegt", "testmodus"].into_iter().find(|g| *g == wert("ergebnis")).unwrap_or("");
    Ergebnis { erfolg: wert("erfolg").parse().ok(), grund, wartend: wert("wartend").parse().ok() }
}

/// Der Stand, wie ihn die Diagnose nennt: nur Stufen und feste Wörter
pub fn fuer_diagnose(e: &Ergebnis, jetzt_s: u64) -> Ereignis {
    let alter = match e.erfolg.map(|t| jetzt_s.saturating_sub(t) / 86400) {
        None => SystemAlter::Nie,
        Some(0..=7) => SystemAlter::Bis7,
        Some(8..=30) => SystemAlter::Bis30,
        Some(31..=90) => SystemAlter::Bis90,
        Some(_) => SystemAlter::Aelter,
    };
    let ergebnis = match e.grund {
        "ok" => Some(SystemErgebnis::Ok),
        "uhr" => Some(SystemErgebnis::Uhr),
        "platz" => Some(SystemErgebnis::Platz),
        "netz" => Some(SystemErgebnis::Netz),
        "paket" => Some(SystemErgebnis::Paket),
        "belegt" => Some(SystemErgebnis::Belegt),
        "testmodus" => Some(SystemErgebnis::Testmodus),
        _ => None,
    };
    let wartend = e.wartend.map(|n| match n {
        0 => SystemWartend::Keine,
        1..=5 => SystemWartend::Bis5,
        6..=20 => SystemWartend::Bis20,
        _ => SystemWartend::Mehr,
    });
    Ereignis::SystemStand { alter, ergebnis, wartend }
}

/// Den Stand jetzt in die Diagnose schreiben
pub fn melden() {
    let e = ergebnis(&std::fs::read_to_string(STAND_DATEI).unwrap_or_default());
    crate::diagnose::ereignis(fuer_diagnose(&e, crate::player::now_ms() / 1000));
}

#[derive(Debug, PartialEq, Eq)]
enum Faellig {
    Warten,
    Jetzt,
    Verfallen,
}

fn faellig(wunsch_alter: Duration, zepobox_update: bool, unbestaetigt: bool) -> Faellig {
    if wunsch_alter >= WUNSCH_HOECHSTENS {
        Faellig::Verfallen
    } else if zepobox_update || unbestaetigt {
        Faellig::Warten
    } else {
        Faellig::Jetzt
    }
}

fn wunsch_datei(data_dir: &Path) -> PathBuf {
    data_dir.join("system-wunsch")
}

/// (Uhr ohne Uhr-Chip kann zurückspringen: dann gilt der Wunsch als neu)
fn wunsch_alter(data_dir: &Path) -> Option<Duration> {
    let geschrieben = std::fs::metadata(wunsch_datei(data_dir)).ok()?.modified().ok()?;
    Some(geschrieben.elapsed().unwrap_or_default())
}

pub fn vormerken(data_dir: &Path) -> std::io::Result<()> {
    std::fs::write(wunsch_datei(data_dir), "1\n")
}

pub fn vorgemerkt(data_dir: &Path) -> bool {
    wunsch_alter(data_dir).is_some()
}

/// Ist ein Update der ZePoBox angefordert, das update.sh noch nicht übernommen hat? (es löscht die Datei, sobald es
/// läuft; bis dahin kann der Dienst noch „aus“ melden)
fn zepobox_angefordert(config: &Config) -> bool {
    std::fs::metadata(config.update_wish_file()).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default() < ZEPOBOX_ANLAUF)
}

/// Den vorgemerkten Lauf starten, wenn das Update der ZePoBox nicht dran ist
pub async fn los(config: &Config, zepobox_update: bool) {
    let Some(alter) = wunsch_alter(&config.data_dir) else { return };
    let faellig = faellig(alter, zepobox_update || zepobox_angefordert(config), unbestaetigt(config));
    if faellig == Faellig::Warten || laeuft(config).await {
        return;
    }
    // (im Testmodus nähme „Zurück“ Systempakete nicht mit: Der Wunsch verfällt)
    if faellig == Faellig::Jetzt
        && !crate::web::entwickler::testmodus()
        && let Err(e) = starten(config).await
    {
        log::warn!("Sicherheits-Updates nicht gestartet: {e:#}");
    }
    // (erst danach: Die Eltern-App soll zwischen „vorgemerkt“ und „läuft“ nicht „nichts“ sehen)
    let _ = std::fs::remove_file(wunsch_datei(&config.data_dir));
}

/// Steht, solange system-update.sh an Paketen arbeitet
const RICHTET_EIN: &str = "/var/lib/zepobox-system/laeuft";

fn richtet_ein(config: &Config) -> bool {
    if config.simulate { config.data_dir.join("sim-system-update-richtet").exists() } else { Path::new(RICHTET_EIN).exists() }
}

/// „Ausschalten“ von Hand wartet nur, solange an Paketen gearbeitet wird, und höchstens `hoechstens` seit `seit`. Wird
/// noch gewartet oder geladen, geht die Box sofort aus, und das Update ist wieder vorgemerkt
pub async fn haelt_ausschalten_auf(config: &Config, seit: Instant, hoechstens: Duration) -> bool {
    if !laeuft(config).await {
        return false;
    }
    if !richtet_ein(config) {
        if let Err(e) = vormerken(&config.data_dir) {
            log::warn!("System-Update für den nächsten Start vormerken: {e}");
        }
        return false;
    }
    seit.elapsed() < hoechstens
}

fn unbestaetigt(config: &Config) -> bool {
    !config.simulate && Path::new(UNBESTAETIGT).exists()
}

#[derive(Debug, PartialEq, Eq)]
enum VorAus {
    Ausgehen,
    Bleiben,
    Starten,
}

/// Die Box will sich gerade selbst ausschalten (niemand braucht sie): Was wird aus dem System-Update?
fn vor_aus(wunsch_alter: Option<Duration>, laeuft: bool, zepobox_update: bool, unbestaetigt: bool, testmodus: bool) -> VorAus {
    match wunsch_alter {
        _ if laeuft => VorAus::Bleiben,
        None => VorAus::Ausgehen,
        Some(_) if zepobox_update || unbestaetigt || testmodus => VorAus::Ausgehen,
        Some(_) => VorAus::Starten,
    }
}

/// Vor dem Selbst-Ausschalten: true, solange die Box für das System-Update anbleiben soll
pub async fn vor_dem_ausschalten(config: &Config, zepobox_update: bool) -> bool {
    let alter = wunsch_alter(&config.data_dir);
    match vor_aus(alter, laeuft(config).await, zepobox_update, unbestaetigt(config), crate::web::entwickler::testmodus()) {
        VorAus::Ausgehen => false,
        VorAus::Bleiben => true,
        VorAus::Starten => {
            los(config, false).await;
            laeuft(config).await
        }
    }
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

/// Ersatz (PC, Tests): Die Zeit der Datei ist der Beginn des Laufs
fn sim_datei(config: &Config) -> PathBuf {
    config.data_dir.join("sim-system-update")
}

fn sim(config: &Config) -> &'static str {
    match std::fs::metadata(sim_datei(config)).and_then(|m| m.modified()) {
        Err(_) => "nie",
        Ok(t) if t.elapsed().unwrap_or_default() < SIM_DAUER => "laeuft",
        Ok(_) => "fertig",
    }
}

pub async fn laeuft(config: &Config) -> bool {
    (if config.simulate { sim(config) } else { nachsehen().await }) == "laeuft"
}

pub async fn stand(config: &Config) -> Stand {
    let wartet = wunsch_alter(&config.data_dir).is_some();
    if config.simulate {
        let zustand = sim(config);
        let ausgabe = if zustand == "nie" { vec![] } else { vec!["Paketlisten holen".into(), "Pakete aktualisieren".into()] };
        let e = if zustand == "fertig" { ergebnis(&format!("ergebnis=ok\nerfolg={}\nwartend=0", crate::player::now_ms() / 1000)) } else { Ergebnis::default() };
        return Stand { zustand, ausgabe, erfolg: e.erfolg, grund: e.grund, wartend: e.wartend, wartet };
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
    let e = ergebnis(&std::fs::read_to_string(STAND_DATEI).unwrap_or_default());
    Stand { zustand, ausgabe, erfolg: e.erfolg, grund: e.grund, wartend: e.wartend, wartet }
}

pub async fn starten(config: &Config) -> anyhow::Result<()> {
    if config.simulate {
        std::fs::write(sim_datei(config), "")?;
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
                    crate::diagnose::ereignis(Ereignis::SystemUpdate { geklappt: z == "fertig" });
                    melden();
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
    fn liest_den_stand() {
        let e = ergebnis("ergebnis=netz\nerfolg=1800000000\nwartend=3\n");
        assert_eq!(e, Ergebnis { erfolg: Some(1_800_000_000), grund: "netz", wartend: Some(3) });
        assert_eq!(ergebnis("ergebnis=ok\nerfolg=\nwartend=-1\n"), Ergebnis { grund: "ok", ..Default::default() });
        assert_eq!(ergebnis("ergebnis=<script>\n"), Ergebnis::default());
        assert_eq!(ergebnis(""), Ergebnis::default());
    }

    /// Sofort, auch während etwas spielt. Nur eine neue ZePoBox geht vor: erst wenn sie „gesund“ ist, folgt das System
    #[test]
    fn sofort_ausser_die_zepobox_ist_dran() {
        assert_eq!(faellig(Duration::ZERO, false, false), Faellig::Jetzt);
        assert_eq!(faellig(Duration::ZERO, true, false), Faellig::Warten);
        assert_eq!(faellig(Duration::ZERO, false, true), Faellig::Warten);
        assert_eq!(faellig(WUNSCH_HOECHSTENS, false, false), Faellig::Verfallen);
    }

    /// Vor dem Selbst-Ausschalten geht ein vorgemerktes Update vor
    #[test]
    fn vorgemerktes_geht_vor_dem_ausschalten() {
        let neu = Some(Duration::ZERO);
        assert_eq!(vor_aus(None, false, false, false, false), VorAus::Ausgehen);
        assert_eq!(vor_aus(neu, false, false, false, false), VorAus::Starten);
        assert_eq!(vor_aus(None, true, false, false, false), VorAus::Bleiben, "nie mitten im Lauf");
        assert_eq!(vor_aus(neu, false, true, false, false), VorAus::Ausgehen, "auf deren Update wartet das Ausschalten selbst");
        assert_eq!(vor_aus(neu, false, false, true, false), VorAus::Ausgehen);
        assert_eq!(vor_aus(neu, false, false, false, true), VorAus::Ausgehen, "Testmodus");
    }

    #[test]
    fn belegte_sperre_ist_ein_grund() {
        assert_eq!(ergebnis("ergebnis=testmodus\n").grund, "testmodus");
        let e = ergebnis("ergebnis=belegt\n");
        assert_eq!(e.grund, "belegt");
        assert!(serde_json::to_string(&fuer_diagnose(&e, 0)).unwrap().contains(r#""ergebnis":"belegt""#));
    }

    #[test]
    fn stand_fuer_die_diagnose() {
        let jetzt = 2_000_000_000;
        let e = |text: String| serde_json::to_string(&fuer_diagnose(&ergebnis(&text), jetzt)).unwrap();
        assert_eq!(e(String::new()), r#"{"e":"SYSTEM_STAND","alter":"nie"}"#);
        let vor = |tage: u64| format!("ergebnis=netz\nerfolg={}\nwartend=3\n", jetzt - tage * 86400);
        assert_eq!(e(vor(2)), r#"{"e":"SYSTEM_STAND","alter":"bis7","ergebnis":"netz","wartend":"bis5"}"#);
        for (tage, stufe) in [(7, "bis7"), (8, "bis30"), (31, "bis90"), (91, "aelter")] {
            assert!(e(vor(tage)).contains(&format!(r#""alter":"{stufe}""#)), "{tage}");
        }
        for (zahl, stufe) in [(0, "keine"), (6, "bis20"), (21, "mehr")] {
            assert!(e(format!("ergebnis=ok\nwartend={zahl}\n")).contains(&format!(r#""wartend":"{stufe}""#)), "{zahl}");
        }
    }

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
