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
    /// Helligkeit und Bedienung am Display (Eltern-Seite › Display & Bedienung)
    pub display: DisplayConfig,
    /// Suche am Display (Eltern-Seite › Suche am Display)
    pub search: SearchConfig,
}

/// Suche am Display und was das Kind darf (wie „Suche am Display“ im Fork; ab Werk alles aus)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SearchConfig {
    /// Lupe auf der Startseite
    pub display: bool,
    /// „Nur in der Suche“: Sachen freigeben, die das Kind selbst holen kann
    pub pool: bool,
    /// Bei Spotify suchen und wünschen
    pub wishes: bool,
    /// Einzelne Songs wünschen (für eine Playlist des eigenen Kontos)
    pub tracks: bool,
    /// Kachel „Playlists“
    pub playlists: bool,
    pub playlist_create: bool,
    pub playlist_delete: bool,
    pub playlists_per_day: u8,
    /// Podcasts bzw. Radiosender für Kinder ohne Freigabe holen
    pub podcasts: bool,
    pub radio: bool,
    /// Das Kind darf die Startseite sortieren
    pub sort_start: bool,
    /// Abstand der Hintergrund-Anfragen an Spotify in Sekunden
    pub background_seconds: u32,
}

impl Default for SearchConfig {
    fn default() -> Self {
        SearchConfig {
            display: false,
            pool: false,
            wishes: false,
            tracks: false,
            playlists: false,
            playlist_create: false,
            playlist_delete: false,
            playlists_per_day: 5,
            podcasts: false,
            radio: false,
            sort_start: false,
            background_seconds: 15,
        }
    }
}

impl SearchConfig {
    pub fn clamped(mut self) -> SearchConfig {
        self.playlists_per_day = self.playlists_per_day.clamp(1, 20);
        self.background_seconds = self.background_seconds.clamp(5, 300);
        // (Songs gibt es nur mit den Wünschen, Anlegen und Löschen nur mit der Kachel „Playlists“)
        self.tracks &= self.wishes;
        self.playlist_create &= self.playlists;
        self.playlist_delete &= self.playlist_create;
        self
    }
}

/// Helligkeit, abends dunkler, Rubriken ausblenden (wie „Display & Bedienung“ im Fork)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DisplayConfig {
    /// Helligkeit in Prozent (10–100)
    pub brightness: u8,
    /// Abends dunkler: von `night_from` bis `night_to` Uhr mit `night_brightness` Prozent
    pub night_dim: bool,
    pub night_from: u8,
    pub night_to: u8,
    pub night_brightness: u8,
    /// Rubriken, die das Display nicht zeigt (`audiobook`, `music`, `other`)
    pub hidden: Vec<String>,
    /// Spotify-Titel, die bei 0:00 stehen bleiben, von selbst neu laden
    pub stall_retry: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        DisplayConfig { brightness: 100, night_dim: false, night_from: 19, night_to: 7, night_brightness: 40, hidden: Vec::new(), stall_retry: true }
    }
}

impl DisplayConfig {
    pub fn clamped(mut self) -> DisplayConfig {
        self.brightness = self.brightness.clamp(10, 100);
        self.night_brightness = self.night_brightness.clamp(10, 100);
        self.night_from = self.night_from.min(23);
        self.night_to = self.night_to.min(23);
        self.hidden.retain(|c| crate::media::CATEGORIES.contains(&c.as_str()));
        self.hidden.sort();
        self.hidden.dedup();
        // (alle drei ausgeblendet hieße: leeres Display)
        if self.hidden.len() >= crate::media::CATEGORIES.len() {
            self.hidden.clear();
        }
        self
    }

    /// Helligkeit jetzt (Stunde 0–23 nach der Uhr der Box)
    pub fn brightness_at(&self, hour: u8) -> u8 {
        let night = self.night_dim
            && self.night_from != self.night_to
            && if self.night_from < self.night_to { (self.night_from..self.night_to).contains(&hour) } else { hour >= self.night_from || hour < self.night_to };
        if night { self.night_brightness.min(self.brightness) } else { self.brightness }
    }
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
    /// Helligkeit und Bedienung am Display
    pub display: DisplayConfig,
    /// Suche am Display
    pub search: SearchConfig,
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
            display: c.display.clone(),
            search: c.search.clone(),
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
        self.display = self.display.clamped();
        self.search = self.search.clamped();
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
            display: DisplayConfig::default(),
            search: SearchConfig::default(),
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
        config.rebase_spotify_files();
        config.apply_parent_settings();
        config.apply_box_name();
        Ok(config)
    }

    /// Anderer Datenordner in der config.toml: die Spotify-Dateien, die nicht eigens angegeben sind, liegen dann auch dort
    fn rebase_spotify_files(&mut self) {
        let default = Config::default();
        if self.data_dir == default.data_dir {
            return;
        }
        let rebase = |path: &mut PathBuf, standard: &Path| {
            if path.as_path() == standard
                && let Ok(rest) = standard.strip_prefix(&default.data_dir)
            {
                *path = self.data_dir.join(rest);
            }
        };
        let s = &mut self.spotify;
        rebase(&mut s.api_key_file, &default.spotify.api_key_file);
        rebase(&mut s.soloist_path, &default.spotify.soloist_path);
        rebase(&mut s.search_file, &default.spotify.search_file);
        rebase(&mut s.konto_file, &default.spotify.konto_file);
        rebase(&mut s.sync_file, &default.spotify.sync_file);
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
                self.display = p.display;
                self.search = p.search;
                crate::soloist::set_stall_retry(self.display.stall_retry);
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
    fn other_data_dir_moves_spotify_files() {
        let dir = std::env::temp_dir().join(format!("zepobox-config-rebase-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        let data = dir.join("daten");
        std::fs::write(&file, format!("data_dir = {:?}\n[spotify]\napi_key_file = \"/eigen/soloist.key\"\n", data.display().to_string())).unwrap();
        let c = Config::load(&file).unwrap();
        assert_eq!(c.spotify.search_file, data.join("spotify-suche.json"));
        assert_eq!(c.spotify.konto_file, data.join("spotify-konto.json"));
        assert_eq!(c.spotify.api_key_file, PathBuf::from("/eigen/soloist.key"), "eigens angegeben: bleibt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn display_brightness_and_evening() {
        let d = DisplayConfig { brightness: 80, night_dim: true, night_from: 19, night_to: 7, night_brightness: 30, ..DisplayConfig::default() };
        assert_eq!(d.brightness_at(12), 80);
        assert_eq!(d.brightness_at(19), 30);
        assert_eq!(d.brightness_at(2), 30);
        assert_eq!(d.brightness_at(7), 80);
        // tagsüber ein Fenster (13–15 Uhr), nie heller als die normale Helligkeit
        let day = DisplayConfig { night_from: 13, night_to: 15, night_brightness: 90, ..d.clone() };
        assert_eq!((day.brightness_at(14), day.brightness_at(15)), (80, 80));
        assert_eq!(DisplayConfig { night_dim: false, ..d.clone() }.brightness_at(22), 80);
        // Grenzen; nie alle Rubriken ausblenden
        let c = DisplayConfig { brightness: 0, night_brightness: 200, night_from: 30, hidden: vec!["music".into(), "evil".into(), "music".into()], ..d.clone() }.clamped();
        assert_eq!((c.brightness, c.night_brightness, c.night_from, c.hidden.clone()), (10, 100, 23, vec!["music".to_string()]));
        let all = DisplayConfig { hidden: vec!["audiobook".into(), "music".into(), "other".into()], ..d }.clamped();
        assert!(all.hidden.is_empty());
    }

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
