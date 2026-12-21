//! Einstellungen der Box (`config.toml`). Fehlt die Datei, gelten die Vorgaben.
//!
//! Ab Stufe 2 schreibt die Eltern-Webseite diese Datei. Bis dahin wird sie von Hand angepasst
//! (Vorlage: `packaging/config.example.toml`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Name der Box, so erscheint sie in der Spotify-App unter „Geräte“
    pub device_name: String,
    /// Daten der Box: Medienliste, Weiterhören, Soloist-Sitzung
    pub data_dir: PathBuf,
    /// Zwischenspeicher: Folgenlisten, Soloist-Cache (darf jederzeit gelöscht werden)
    pub cache_dir: PathBuf,
    /// Nur bis zum Ausschalten (im Arbeitsspeicher): Cover, mpv-Socket. Cover von Spotify dürfen nur kurz bleiben.
    pub runtime_dir: PathBuf,
    /// Ersatz-Abspieler statt Soloist und mpv (zum Entwickeln am PC)
    pub simulate: bool,
    /// Medienliste an anderer Stelle als data_dir/media.json (am PC: die erfundenen Beispiele)
    pub media_file: Option<PathBuf>,
    pub volume: VolumeConfig,
    pub timers: TimerConfig,
    pub spotify: SpotifyConfig,
    pub power: PowerConfig,
    pub web: WebConfig,
    /// Theme des Displays (Kennung aus src/themes.rs)
    pub theme: String,
    /// Diagnose: Fehlerberichte senden (siehe docs/diagnose-konzept.md)
    pub diagnose: DiagnoseConfig,
}

/// Fehlerberichte (anonym, verschlüsselt). Ab Werk an; beim Einrichten gefragt, jederzeit abschaltbar.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DiagnoseConfig {
    pub senden: bool,
    /// Die Eltern wurden schon gefragt (Einrichtung oder Hinweis auf der Eltern-Seite)
    pub gefragt: bool,
}

impl Default for DiagnoseConfig {
    fn default() -> Self {
        DiagnoseConfig { senden: true, gefragt: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WebConfig {
    /// Port der Eltern-Seite (auf der Box 80: dann reicht „http://Adresse“)
    pub port: u16,
}

impl Default for WebConfig {
    fn default() -> Self {
        WebConfig { port: if cfg!(target_os = "linux") { 80 } else { 8080 } }
    }
}

/// Was die Eltern auf ihrer Seite einstellen (`settings.json` im Datenordner); gilt vor `config.toml`
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ParentSettings {
    pub theme: String,
    pub volume_start: u8,
    pub volume_max: u8,
    pub idle_off_minutes: u32,
    pub display_off_minutes: u32,
    /// Fehlerberichte senden
    pub diagnose_senden: bool,
    pub diagnose_gefragt: bool,
}

impl Default for ParentSettings {
    fn default() -> Self {
        ParentSettings::from_config(&Config::default())
    }
}

impl ParentSettings {
    pub fn from_config(c: &Config) -> ParentSettings {
        ParentSettings {
            theme: c.theme.clone(),
            volume_start: c.volume.start,
            volume_max: c.volume.max,
            idle_off_minutes: c.timers.idle_off_minutes,
            display_off_minutes: c.timers.display_off_minutes,
            diagnose_senden: c.diagnose.senden,
            diagnose_gefragt: c.diagnose.gefragt,
        }
    }

    /// Werte in sinnvolle Grenzen bringen (die Seite schickt, was im Formular steht)
    pub fn clamped(mut self) -> ParentSettings {
        self.volume_max = self.volume_max.clamp(10, 100);
        self.volume_start = self.volume_start.min(self.volume_max);
        self.idle_off_minutes = self.idle_off_minutes.min(240);
        self.display_off_minutes = self.display_off_minutes.min(120);
        if !crate::themes::exists(&self.theme) {
            self.theme = crate::themes::DEFAULT.into();
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumeConfig {
    /// Lautstärke beim Einschalten, in Prozent
    pub start: u8,
    /// Höchstlautstärke (Hörschutz), in Prozent
    pub max: u8,
    /// Schritt der Plus-/Minus-Knöpfe, in Prozent
    pub step: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TimerConfig {
    /// Box aus nach so vielen Minuten ohne Wiedergabe und ohne Bedienung (0 = nie)
    pub idle_off_minutes: u32,
    /// Display dunkel nach so vielen Minuten ohne Bedienung (0 = nie)
    pub display_off_minutes: u32,
    /// Auswahl im Schlaftimer, in Minuten
    pub sleep_choices: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SpotifyConfig {
    /// Spotify einschalten (braucht einen Soloist-Schlüssel)
    pub enabled: bool,
    /// Datei mit dem Soloist-Schlüssel (eine Zeile)
    pub api_key_file: PathBuf,
    /// Wohin die Box Soloist lädt
    pub soloist_path: PathBuf,
    /// Soloist selbst laden und vor Ablauf erneuern
    pub auto_update: bool,
    /// Client ID und Secret für die Spotify-Suche (spotify_search.rs)
    pub search_file: PathBuf,
    /// Verbundenes Spotify-Konto (dauerhafter Zugang, spotify_konto.rs; nie im Backup)
    pub konto_file: PathBuf,
    /// Smart-Sync und Künstler-Abos (spotify_sync.rs)
    pub sync_file: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PowerKind {
    /// Am PC: nichts ausschalten, nur so tun
    Simulated,
    /// Ausschalten mit `systemctl poweroff`; die Hardware trennt danach den Strom (MupiHAT, Selbsthalte-Schalter)
    Systemd,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerConfig {
    pub kind: PowerKind,
    /// GPIO des Ein-/Aus-Tasters (MupiHAT: 17), oder keiner
    pub button_gpio: Option<u32>,
    /// So lange muss der Taster gedrückt bleiben, in Sekunden
    pub button_hold_seconds: u32,
}

impl Default for Config {
    fn default() -> Self {
        let linux = cfg!(target_os = "linux");
        let (data_dir, cache_dir, runtime_dir) = if linux {
            (PathBuf::from("/var/lib/zepobox"), PathBuf::from("/var/cache/zepobox"), PathBuf::from("/run/zepobox"))
        } else {
            (PathBuf::from("dev-data"), PathBuf::from("dev-data/cache"), PathBuf::from("dev-data/run"))
        };
        Config {
            device_name: "ZePoBox".into(),
            runtime_dir,
            simulate: !linux,
            media_file: (!linux).then(|| PathBuf::from("fixtures/media.json")),
            spotify: SpotifyConfig {
                enabled: true,
                api_key_file: data_dir.join("soloist.key"),
                soloist_path: data_dir.join("soloist").join(if linux { "soloist" } else { "soloist.exe" }),
                auto_update: linux,
                search_file: data_dir.join("spotify-suche.json"),
                konto_file: data_dir.join("spotify-konto.json"),
                sync_file: data_dir.join("spotify-sync.json"),
            },
            data_dir,
            cache_dir,
            volume: VolumeConfig::default(),
            timers: TimerConfig::default(),
            power: PowerConfig::default(),
            web: WebConfig::default(),
            theme: crate::themes::DEFAULT.into(),
            diagnose: DiagnoseConfig::default(),
        }
    }
}

impl Default for VolumeConfig {
    fn default() -> Self {
        VolumeConfig { start: 30, max: 70, step: 5 }
    }
}

impl Default for TimerConfig {
    fn default() -> Self {
        TimerConfig { idle_off_minutes: 30, display_off_minutes: 3, sleep_choices: vec![15, 30, 45, 60, 90] }
    }
}

impl Default for SpotifyConfig {
    fn default() -> Self {
        Config::default().spotify
    }
}

impl Default for PowerConfig {
    fn default() -> Self {
        if cfg!(target_os = "linux") {
            PowerConfig { kind: PowerKind::Systemd, button_gpio: Some(17), button_hold_seconds: 3 }
        } else {
            PowerConfig { kind: PowerKind::Simulated, button_gpio: None, button_hold_seconds: 3 }
        }
    }
}

impl Config {
    /// Liest die Einstellungen; fehlt die Datei, gelten die Vorgaben
    pub fn load(path: &Path) -> anyhow::Result<Config> {
        let mut config: Config = match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                log::info!("{} fehlt, es gelten die Vorgaben", path.display());
                Config::default()
            }
            Err(e) => return Err(anyhow::anyhow!("{}: {e}", path.display())),
        };
        config.volume.max = config.volume.max.clamp(5, 100);
        config.volume.start = config.volume.start.min(config.volume.max);
        config.volume.step = config.volume.step.clamp(1, 25);
        if config.timers.sleep_choices.is_empty() {
            config.timers.sleep_choices = TimerConfig::default().sleep_choices;
        }
        config.apply_parent_settings();
        config.apply_box_name();
        Ok(config)
    }

    pub fn parent_settings_file(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    /// Die Einstellungen der Eltern-Seite übernehmen (fehlt die Datei: die aus config.toml)
    pub fn apply_parent_settings(&mut self) {
        let Ok(text) = std::fs::read_to_string(self.parent_settings_file()) else { return };
        match serde_json::from_str::<ParentSettings>(&text) {
            Ok(p) => {
                let p = p.clamped();
                self.volume.start = p.volume_start;
                self.volume.max = p.volume_max;
                self.timers.idle_off_minutes = p.idle_off_minutes;
                self.timers.display_off_minutes = p.display_off_minutes;
                self.theme = p.theme;
                self.diagnose = DiagnoseConfig { senden: p.diagnose_senden, gefragt: p.diagnose_gefragt };
            }
            Err(e) => log::warn!("settings.json unlesbar: {e}"),
        }
    }

    /// Name der Box aus dem Einrichtungsassistenten (gilt vor `device_name` aus config.toml)
    pub fn name_file(&self) -> PathBuf {
        self.data_dir.join("name.txt")
    }

    pub fn apply_box_name(&mut self) {
        let Ok(text) = std::fs::read_to_string(self.name_file()) else { return };
        match crate::setup::clean_name(&text) {
            Some(name) => self.device_name = name,
            None => log::warn!("name.txt: kein gültiger Name"),
        }
    }

    pub fn auth_file(&self) -> PathBuf {
        self.data_dir.join("auth.json")
    }

    pub fn media_file(&self) -> PathBuf {
        self.media_file.clone().unwrap_or_else(|| self.data_dir.join("media.json"))
    }

    pub fn state_file(&self) -> PathBuf {
        self.data_dir.join("state.json")
    }

    /// Hör-Verlauf (30 Tage)
    pub fn history_file(&self) -> PathBuf {
        self.data_dir.join("history.json")
    }

    /// Spielzeit-Regeln der Eltern (Tageslimits, Ruhezeiten)
    pub fn playtime_file(&self) -> PathBuf {
        self.data_dir.join("playtime.json")
    }

    /// Zählerstand der Spielzeit, Bonus und Sofort-Aktionen
    pub fn playtime_state_file(&self) -> PathBuf {
        self.data_dir.join("playtime-state.json")
    }

    pub fn soloist_data_dir(&self) -> PathBuf {
        self.data_dir.join("soloist-data")
    }

    pub fn soloist_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("soloist")
    }

    /// Gibt es die Datei, ist das eingebaute WLAN aus, solange ein USB-Stick steckt (net::onboard_plan)
    pub fn onboard_wifi_off_file(&self) -> PathBuf {
        self.data_dir.join("wlan-eingebaut-aus")
    }

    pub fn cover_dir(&self) -> PathBuf {
        self.runtime_dir.join("cover")
    }

    pub fn mpv_socket(&self) -> PathBuf {
        self.runtime_dir.join("mpv.sock")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_file_keeps_defaults() {
        let config: Config = toml::from_str("device_name = \"Test\"\n[volume]\nmax = 50\n").unwrap();
        assert_eq!(config.device_name, "Test");
        assert_eq!(config.volume.max, 50);
        assert_eq!(config.volume.step, 5);
        assert_eq!(config.timers.display_off_minutes, 3);
    }

    #[test]
    fn parent_settings_are_clamped() {
        let p = ParentSettings { theme: "red".into(), volume_start: 90, volume_max: 200, idle_off_minutes: 9999, display_off_minutes: 5, ..ParentSettings::default() }.clamped();
        assert_eq!(p.theme, "red");
        assert_eq!(p.volume_max, 100);
        assert_eq!(p.volume_start, 90);
        assert_eq!(p.idle_off_minutes, 240);
        let p = ParentSettings { theme: "../../etc/passwd".into(), volume_start: 90, volume_max: 50, idle_off_minutes: 0, display_off_minutes: 0, ..ParentSettings::default() }.clamped();
        assert_eq!(p.volume_start, 50);
        assert_eq!(p.theme, "sonnenhof", "unbekanntes Theme: das ab Werk");
    }
}
