//! Was die Box am System einstellt: Lautstärke (PipeWire), Ausschalten, Display-Licht, Ein-/Aus-Taster.

use std::path::PathBuf;
use std::time::Duration;

use tokio::process::Command;

use crate::config::{PowerConfig, PowerKind};

/// Länger wartet die Box nie auf PipeWire (hinge es, ginge sonst die ganze Bedienung nicht mehr)
const WPCTL_MAX: Duration = Duration::from_secs(3);

/// Hält den Ton zurück, bis die Lautstärke nach dem Start am Ausgang bestätigt ist (`app::anlauf`)
pub struct Tor(tokio::sync::watch::Sender<bool>);

pub static TON: std::sync::LazyLock<Tor> = std::sync::LazyLock::new(|| Tor(tokio::sync::watch::Sender::new(true)));

/// Was auch schiefgeht: Länger hält das Tor nie auf
const TOR_MAX: Duration = Duration::from_secs(12);

impl Tor {
    pub fn sperren(&self) {
        self.0.send_replace(false);
    }

    pub fn freigeben(&self) {
        self.0.send_replace(true);
    }

    /// Vor jedem Ton: kehrt zurück, sobald er herausdarf
    pub async fn warten(&self) {
        let mut rx = self.0.subscribe();
        if tokio::time::timeout(TOR_MAX, rx.wait_for(|frei| *frei)).await.is_err() {
            log::warn!("Lautstärke nach dem Start nicht bestätigt, der Ton kommt trotzdem");
        }
    }
}

/// Zählt die Wünsche nach einer Lautstärke: Nur der neueste gilt
static WUNSCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Der neueste Wunsch in Prozent (255: noch keiner)
static WERT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(255);
static STELLT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// `wpctl …` ausführen, höchstens `WPCTL_MAX` lang
async fn wpctl_setzen(args: &[&str]) {
    match tokio::time::timeout(WPCTL_MAX, Command::new("wpctl").args(args).kill_on_drop(true).status()).await {
        Ok(Ok(s)) if s.success() => {}
        Ok(Ok(s)) => log::warn!("wpctl {}: {s}", args[0]),
        Ok(Err(e)) => log::warn!("wpctl fehlt? {e}"),
        Err(_) => log::warn!("wpctl {} antwortet nicht", args[0]),
    }
}

/// Lautstärke für alles, was die Box spielt (auch Bluetooth-Kopfhörer): eine Stelle, nie über das Maximum.
/// Kehrt sofort zurück. Tippt jemand schnell hintereinander, gilt gleich der letzte Wert: Früher arbeitete die Box jeden
/// Schritt einzeln ab, die Lautstärke kam dann verspätet und in einem Schwung (Rückmeldung 24.12.2026)
pub fn set_volume(percent: u8, simulated: bool) {
    use std::sync::atomic::Ordering::SeqCst;
    if simulated {
        log::info!("Lautstärke {percent} % (Ersatz)");
        return;
    }
    WERT.store(percent, SeqCst);
    let nr = WUNSCH.fetch_add(1, SeqCst) + 1;
    tokio::spawn(async move {
        let _nacheinander = STELLT.lock().await;
        if WUNSCH.load(SeqCst) == nr {
            stellen(percent).await;
        }
    });
}

async fn stellen(percent: u8) {
    let value = format!("{:.2}", f32::from(percent.min(100)) / 100.0);
    wpctl_setzen(&["set-volume", "@DEFAULT_AUDIO_SINK@", &value]).await;
}

/// Wie ein Druck auf „leiser“, während etwas läuft: erst ein anderer Wert (0, nie ein lauterer), dann der richtige.
/// Nach dem Einschalten war die Box laut, bis jemand drückte, obwohl der richtige Wert schon gestellt war (27.12.2026)
pub async fn anstossen() {
    // (eigene Aufgabe: Bricht der Anlauf ab, bleibt der Ausgang nicht bei 0 stehen)
    let _ = tokio::spawn(async {
        let _nacheinander = STELLT.lock().await;
        stellen(0).await;
        // (erst jetzt lesen: Drückt jemand in diesem Moment, gilt das Neue)
        let wert = WERT.load(std::sync::atomic::Ordering::SeqCst);
        if wert <= 100 {
            stellen(wert).await;
        }
    })
    .await;
}

/// Kommt an einer Tonkarte gerade etwas an? (auch Stille; Bluetooth steht hier nicht)
pub fn karte_laeuft(asound: &std::path::Path) -> bool {
    let ordner = |p: &std::path::Path, anfang: &str| -> Vec<PathBuf> {
        std::fs::read_dir(p).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(anfang)).map(|e| e.path()).collect()
    };
    ordner(asound, "card")
        .iter()
        .flat_map(|k| ordner(k, "pcm"))
        .filter(|p| p.to_string_lossy().ends_with('p'))
        .flat_map(|p| ordner(&p, "sub"))
        .any(|s| std::fs::read_to_string(s.join("status")).is_ok_and(|t| t.contains("RUNNING")))
}

/// Zuletzt gewünschte Lautstärke in Prozent (255: noch keine)
pub fn gestellt() -> u8 {
    WERT.load(std::sync::atomic::Ordering::SeqCst)
}

/// Ton am Ausgang aus oder an (Home Assistant), die Lautstärke bleibt
pub async fn set_muted(muted: bool, simulated: bool) {
    if simulated {
        log::info!("Ton {} (Ersatz)", if muted { "aus" } else { "an" });
        return;
    }
    wpctl_setzen(&["set-mute", "@DEFAULT_AUDIO_SINK@", if muted { "1" } else { "0" }]).await;
}

/// Die Nummern der Abspieler, die gerade auf 0 oder stumm stehen (None: nicht zu lesen). Der Ausgang selbst zeigt das nicht:
/// Er steht richtig, und trotzdem kommt nichts heraus (28.12.2026)
pub async fn stumme_abspieler() -> Option<Vec<u32>> {
    let out = tokio::time::timeout(WPCTL_MAX, Command::new("pw-dump").stdin(std::process::Stdio::null()).kill_on_drop(true).output()).await.ok()?.ok()?;
    abspieler_auf_null(&out.stdout)
}

fn abspieler_auf_null(dump: &[u8]) -> Option<Vec<u32>> {
    let alle: serde_json::Value = serde_json::from_slice(dump).ok()?;
    let auf_null = |o: &serde_json::Value| {
        let i = &o["info"];
        if i["props"]["media.class"] != "Stream/Output/Audio" {
            return None;
        }
        // (nur ein laufender: Einer, der gerade entsteht oder wartet, ist nicht zu hören)
        let p = i["params"]["Props"].as_array().filter(|_| i["state"] == "running")?.iter().find(|p| p["channelVolumes"].is_array())?;
        let leise = p["channelVolumes"].as_array().is_some_and(|k| !k.is_empty() && k.iter().all(|v| v.as_f64().is_some_and(|v| v < 1e-6)));
        (leise || p["mute"] == true).then(|| o["id"].as_u64().and_then(|n| u32::try_from(n).ok()))?
    };
    Some(alle.as_array()?.iter().filter_map(auf_null).collect())
}

/// Einen Abspieler wieder aufdrehen. Wie laut es wird, bestimmt der Ausgang
pub async fn abspieler_aufdrehen(nr: u32) {
    let nr = nr.to_string();
    wpctl_setzen(&["set-volume", &nr, "1.0"]).await;
    wpctl_setzen(&["set-mute", &nr, "0"]).await;
}

async fn wpctl_lesen(args: &[&str]) -> Option<String> {
    let out = tokio::time::timeout(WPCTL_MAX, Command::new("wpctl").args(args).kill_on_drop(true).output()).await.ok()?.ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Der Ausgang, auf dem die Box gerade spielt (Lautsprecher, Kopfhörer …)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ausgang {
    /// Nummer bei PipeWire: Ein neu angelegter Ausgang (Kopfhörer verbunden) hat eine neue
    pub id: u32,
    /// Technischer Name: derselbe Kopfhörer heißt immer gleich (enthält seine Adresse, nie ins Protokoll)
    pub name: String,
    /// Lautstärke dort in Prozent
    pub lautstaerke: u8,
    pub stumm: bool,
    /// Kopfhörer oder Lautsprecher über Bluetooth
    pub bluetooth: bool,
}

/// Welcher Ausgang ist es und wie laut ist er? (None: unbekannt oder Ersatz)
pub async fn ausgang(simulated: bool) -> Option<Ausgang> {
    if simulated {
        return None;
    }
    let text = wpctl_lesen(&["inspect", "@DEFAULT_AUDIO_SINK@"]).await?;
    let (id, name) = (parse_id(&text)?, parse_name(&text)?);
    // (genau dieser Ausgang: Wechselt er gerade, gälte sonst die Lautstärke des anderen)
    let laut = wpctl_lesen(&["get-volume", &id.to_string()]).await?;
    Some(Ausgang { id, name, lautstaerke: parse_volume(&laut)?, stumm: laut.contains("[MUTED]"), bluetooth: ist_bluetooth(&text) })
}

/// Technischer Name aus `wpctl inspect` (`node.name = "…"`). None auch für den Platzhalter, den PipeWire kurz einsetzt,
/// während ein Kopfhörer kommt oder geht: Er zählt nicht als Wechsel
pub fn parse_name(inspect: &str) -> Option<String> {
    let name = inspect.lines().find_map(|l| l.split_once("node.name = \"")?.1.split('"').next().map(str::to_string))?;
    (!name.is_empty() && name != "auto_null").then_some(name)
}

/// Ein Ausgang über Bluetooth (BlueZ): `device.api = "bluez5"`, `node.name = "bluez_output…"`
pub fn ist_bluetooth(inspect: &str) -> bool {
    inspect.contains("bluez")
}

/// „id 52, type PipeWire:Interface:Node“ → 52
pub fn parse_id(text: &str) -> Option<u32> {
    text.trim_start().strip_prefix("id ")?.split(',').next()?.trim().parse().ok()
}

/// „Volume: 0.45“ (auch „Volume: 0.45 [MUTED]“) → 45
pub fn parse_volume(text: &str) -> Option<u8> {
    let v: f32 = text.split_whitespace().nth(1)?.parse().ok()?;
    Some((v * 100.0).round().clamp(0.0, 150.0) as u8)
}

/// Liest einen Namen vor (Tipp auf den Namen unter dem Cover, wie bei der MuPiBox).
/// Box aus. Danach trennt die Hardware den Strom (MupiHAT über gpio-poweroff, später der Selbsthalte-Schalter).
pub async fn power_off(config: &PowerConfig) {
    match config.kind {
        PowerKind::Simulated => log::warn!("Box würde jetzt ausgehen (Ersatz: nichts passiert)"),
        PowerKind::Systemd => {
            log::warn!("Box geht aus");
            crate::led::ausschalten().await;
            if let Err(e) = Command::new("systemctl").arg("poweroff").status().await {
                log::error!("systemctl poweroff: {e}");
            }
        }
    }
}

/// Box neu starten
pub async fn reboot(config: &PowerConfig) {
    match config.kind {
        PowerKind::Simulated => log::warn!("Box würde jetzt neu starten (Ersatz: nichts passiert)"),
        PowerKind::Systemd => {
            log::warn!("Box startet neu");
            crate::led::ausschalten().await;
            if let Err(e) = Command::new("systemctl").arg("reboot").status().await {
                log::error!("systemctl reboot: {e}");
            }
        }
    }
}

/// Wert für `brightness` bei `percent` Prozent von `max` (nie 0, solange das Licht an sein soll)
pub fn brightness_value(max: u32, percent: u8) -> u32 {
    (max * u32::from(percent.min(100))).div_ceil(100).clamp(1, max.max(1))
}

/// Display-Licht an (mit `percent` Prozent Helligkeit) oder aus. Gibt es keine Steuerung (oder fehlt das Recht),
/// bleibt nur der schwarze Schirm.
pub fn set_backlight(on: bool, percent: u8, simulated: bool) {
    if simulated {
        log::info!("Display-Licht {}", if on { format!("an ({percent} %)") } else { "aus".into() });
        return;
    }
    let Ok(dir) = std::fs::read_dir("/sys/class/backlight") else { return };
    for entry in dir.flatten() {
        let path: PathBuf = entry.path();
        let max: u32 = std::fs::read_to_string(path.join("max_brightness")).ok().and_then(|m| m.trim().parse().ok()).unwrap_or(255);
        if on {
            // Wie die MuPiBox (ab Werk 100 %): Nach dem Einschalten steht das Licht oft gedimmt, und gedimmt
            // flackert die Beleuchtung mancher Displays (Waveshare) sichtbar. Darum immer ausdrücklich setzen.
            let want = brightness_value(max, percent).to_string();
            let before = std::fs::read_to_string(path.join("brightness")).unwrap_or_default();
            if before.trim() != want {
                log::info!("Display-Licht: Helligkeit {} von {max}, stelle auf {want} ({percent} %, {})", before.trim(), path.display());
                if let Err(e) = std::fs::write(path.join("brightness"), &want) {
                    log::warn!("Display-Licht: Helligkeit nicht gesetzt ({}): {e}", path.display());
                }
            }
        }
        // bl_power: 0 = an, 4 = aus
        if std::fs::write(path.join("bl_power"), if on { "0" } else { "4" }).is_ok() {
            continue;
        }
        if !on && let Err(e) = std::fs::write(path.join("brightness"), "0") {
            log::debug!("{}: {e}", path.display());
        }
    }
}

/// So viele Sekunden muss der Taster gehalten werden (0: wie in config.toml); ändern die Eltern es, gilt es sofort
static BUTTON_HOLD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_button_hold(seconds: u32) {
    BUTTON_HOLD.store(seconds, std::sync::atomic::Ordering::Relaxed);
}

/// Wartet auf einen langen Druck des Ein-/Aus-Tasters (MupiHAT: GPIO 17, gedrückt = 0) und meldet ihn.
/// Nutzt gpiomon/gpioget aus libgpiod 2 (Raspberry Pi OS Trixie).
pub async fn watch_power_button(config: PowerConfig, on_hold: impl Fn() + Send + 'static) {
    let Some(pin) = config.button_gpio else { return };
    if config.kind == PowerKind::Simulated {
        return;
    }
    let pin = pin.to_string();
    loop {
        let waited = Command::new("gpiomon")
            .args(["--chip", "gpiochip0", "--num-events=1", "--edges=falling", "--quiet", &pin])
            .stdout(std::process::Stdio::null())
            .status()
            .await;
        match waited {
            Ok(s) if s.success() => {}
            Ok(s) => {
                log::warn!("gpiomon: {s}, Taster wird nicht beobachtet");
                tokio::time::sleep(Duration::from_secs(30)).await;
                continue;
            }
            Err(e) => {
                log::warn!("gpiomon fehlt? {e}");
                return;
            }
        }
        // Gedrückt halten?
        let set = BUTTON_HOLD.load(std::sync::atomic::Ordering::Relaxed);
        let hold = Duration::from_secs(u64::from(if set > 0 { set } else { config.button_hold_seconds }.max(1)));
        let start = tokio::time::Instant::now();
        let mut held = true;
        while start.elapsed() < hold {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let out = Command::new("gpioget").args(["--chip", "gpiochip0", "--numeric", &pin]).output().await;
            if !matches!(out, Ok(o) if String::from_utf8_lossy(&o.stdout).trim() == "0") {
                held = false;
                break;
            }
        }
        if held {
            on_hold();
            // Weiter beobachten (z. B. wenn das Ausschalten wegen eines Updates nur vorgemerkt ist):
            // erst loslassen abwarten, sonst zählt derselbe Druck gleich noch einmal
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                let out = Command::new("gpioget").args(["--chip", "gpiochip0", "--numeric", &pin]).output().await;
                if !matches!(out, Ok(o) if String::from_utf8_lossy(&o.stdout).trim() == "0") {
                    break;
                }
            }
        }
    }
}

/// Platz auf der SD-Karte in Bytes
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Storage {
    /// So groß ist das Dateisystem der Box
    pub total: u64,
    pub free: u64,
    /// So groß ist die Karte selbst. Deutlich mehr als `total`: Das System ist beim ersten Start nicht gewachsen
    pub card: Option<u64>,
}

pub async fn storage(simulated: bool) -> Option<Storage> {
    if simulated {
        return Some(Storage { total: 31_000_000_000, free: 26_400_000_000, card: Some(31_900_000_000) });
    }
    let out = Command::new("df").args(["-B1", "--output=size,avail", "/"]).output().await.ok()?;
    let (total, free) = parse_df(&String::from_utf8_lossy(&out.stdout))?;
    // (in Sektoren zu 512 Bytes)
    let sectors = tokio::fs::read_to_string("/sys/class/block/mmcblk0/size").await.ok().and_then(|s| s.trim().parse::<u64>().ok());
    Some(Storage { total, free, card: sectors.map(|n| n.saturating_mul(512)) })
}

fn parse_df(text: &str) -> Option<(u64, u64)> {
    let mut numbers = text.lines().nth(1)?.split_whitespace().map(|w| w.parse::<u64>().ok());
    Some((numbers.next()??, numbers.next()??)).filter(|(total, _)| *total > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_from_df() {
        assert_eq!(parse_df("   1B-blocks        Avail\n31000000000 26400000000\n"), Some((31_000_000_000, 26_400_000_000)));
        assert_eq!(parse_df("   1B-blocks        Avail\n0 0\n"), None);
        assert_eq!(parse_df("df: /: Fehler"), None);
        assert_eq!(parse_df(""), None);
    }

    #[test]
    fn brightness_values() {
        assert_eq!(brightness_value(255, 100), 255);
        assert_eq!(brightness_value(255, 40), 102);
        assert_eq!(brightness_value(31, 10), 4);
        assert_eq!(brightness_value(1, 10), 1);
        assert_eq!(brightness_value(0, 50), 1);
    }


    /// Protokoll vom 24.12.2026: Hunderte Fehler „RTKit …“, sechs je Aufruf von wpctl. PipeWire fragt nur dann nach RTKit,
    /// wenn es Echtzeit nicht selbst einstellen darf
    #[test]
    fn ton_darf_echtzeit() {
        for datei in [include_str!("../packaging/zepobox.service"), include_str!("../packaging/install.sh")] {
            for recht in ["\nLimitRTPRIO=95", "\nLimitNICE=-19"] {
                assert!(datei.replace('\r', "").contains(recht), "{recht}");
            }
        }
    }

    #[test]
    fn ausgang_name_ohne_platzhalter() {
        assert_eq!(parse_name("id 52, type PipeWire:Interface:Node\n  * node.name = \"bluez_output.00_11_22_33_44_55.1\"\n").as_deref(), Some("bluez_output.00_11_22_33_44_55.1"));
        assert_eq!(parse_name("id 9\n  * node.name = \"auto_null\"\n"), None);
        assert_eq!(parse_name("id 9\n"), None);
    }

    #[test]
    fn nur_laufende_abspieler_auf_null() {
        let s = |id: u32, klasse: &str, zustand: &str, laut: [f64; 2], stumm: bool| {
            serde_json::json!({ "id": id, "info": { "state": zustand, "props": { "media.class": klasse }, "params": { "Props": [{ "params": [] }, { "channelVolumes": laut, "mute": stumm }] } } })
        };
        let a = "Stream/Output/Audio";
        let dump = serde_json::json!([
            { "id": 1, "type": "PipeWire:Interface:Core" },
            s(30, "Audio/Sink", "running", [0.0, 0.0], false),
            s(40, a, "running", [1.0, 1.0], false),
            s(41, a, "running", [0.0, 0.0], false),
            s(42, a, "running", [1.0, 1.0], true),
            s(43, a, "idle", [0.0, 0.0], false),
            s(44, a, "running", [0.0, 0.5], false),
            s(45, "Stream/Input/Audio", "running", [0.0, 0.0], true),
        ]);
        assert_eq!(abspieler_auf_null(dump.to_string().as_bytes()), Some(vec![41, 42]));
        assert_eq!(abspieler_auf_null(b"kaputt"), None);
    }

    #[test]
    fn karte_laeuft_nur_bei_wiedergabe() {
        let dir = std::env::temp_dir().join(format!("zepobox-karte-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let datei = |pcm: &str, text: &str| {
            let sub = dir.join("card1").join(pcm).join("sub0");
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::write(sub.join("status"), text).unwrap();
        };
        assert!(!karte_laeuft(&dir), "keine Karte");
        datei("pcm0c", "state: RUNNING\n");
        datei("pcm0p", "closed\n");
        assert!(!karte_laeuft(&dir), "nur das Mikrofon");
        datei("pcm0p", "state: RUNNING\nowner_pid   : 1\n");
        assert!(karte_laeuft(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn volume_from_wpctl() {
        assert_eq!(parse_volume("Volume: 0.45\n"), Some(45));
        assert_eq!(parse_volume("Volume: 1.00 [MUTED]"), Some(100));
        assert_eq!(parse_volume(""), None);
    }

    /// Das Kind tippt sofort nach dem Start: Der Ton wartet, bis die Lautstärke stimmt, und kommt dann gleich
    #[tokio::test]
    async fn ton_wartet_auf_die_lautstaerke() {
        let tor = std::sync::Arc::new(Tor(tokio::sync::watch::Sender::new(true)));
        tor.warten().await;
        tor.sperren();
        let t = tor.clone();
        let ton = tokio::spawn(async move { t.warten().await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!ton.is_finished());
        tor.freigeben();
        tokio::time::timeout(Duration::from_secs(2), ton).await.expect("hängt").unwrap();
    }

    #[test]
    fn ausgang_von_wpctl() {
        assert_eq!(parse_id("id 52, type PipeWire:Interface:Node\n    alsa.card = \"0\"\n"), Some(52));
        assert_eq!(parse_id("  id 7, type PipeWire:Interface:Node"), Some(7));
        assert_eq!(parse_id(""), None);
        assert_eq!(parse_id("Error: object not found"), None);
        assert!(ist_bluetooth("id 60, type PipeWire:Interface:Node\n  * device.api = \"bluez5\"\n  * node.name = \"bluez_output.00_11_22_33_44_55.1\""));
        assert!(!ist_bluetooth("id 52, type PipeWire:Interface:Node\n  * device.api = \"alsa\"\n  * node.name = \"alsa_output.platform-soc_sound.stereo-fallback\""));
    }
}
