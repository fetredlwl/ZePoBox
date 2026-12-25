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
    /// Helligkeit und Bedienung am Display (Eltern-App › Display & Bedienung)
    pub display: DisplayConfig,
    /// Suche am Display (Eltern-App › Suche am Display)
    pub search: SearchConfig,
    /// Ansagen und Durchsagen (Eltern-App › Sprachausgabe)
    pub speech: SpeechConfig,
    /// Bekannte Bluetooth-Kopfhörer von selbst verbinden
    pub bt_auto: bool,
    /// Lampe im Ein-/Ausschalter (Eltern-App › Ein- und Ausschalten)
    pub led: LedConfig,
}

/// Steckt ein MupiHAT in der Box? (so hat es install.sh aufgeschrieben)
pub fn mupihat() -> bool {
    static DA: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DA.get_or_init(|| std::fs::read_to_string("/etc/zepobox/install.conf").is_ok_and(|t| t.lines().any(|l| l.trim() == "MUPIHAT=1")))
}

/// Lampe im Ein-/Ausschalter (wie „LED-Pin“ und „LED-Helligkeit“ im Fork)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LedConfig {
    /// GPIO der Lampe (0: keine)
    pub pin: u8,
    /// Helligkeit in Prozent, solange das Display an ist
    pub max: u8,
    /// … und solange es dunkel ist
    pub min: u8,
}

impl Default for LedConfig {
    fn default() -> Self {
        LedConfig { pin: if mupihat() { 13 } else { 0 }, max: 100, min: 10 }
    }
}

impl LedConfig {
    /// Erlaubte Anschlüsse wie im Fork, ohne die des MupiHAT und des Tasters (4 Strom aus, 17 Taster, 16/18/19/21 Ton)
    pub const PINS: [u8; 8] = [12, 13, 22, 23, 24, 25, 26, 27];

    pub fn clamped(mut self) -> LedConfig {
        if !Self::PINS.contains(&self.pin) {
            self.pin = 0;
        }
        self.max = self.max.min(100);
        self.min = self.min.min(100);
        self
    }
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
    /// Das Kind darf die Titel einer eigenen Playlist umsortieren (auch bei Spotify)
    pub playlist_sort: bool,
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
            playlist_sort: false,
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
    /// Einfache Ansicht für Kinder, die noch nicht lesen: große Bilder und Knöpfe, kaum Text. Ändert nur, was das
    /// Display zeigt; alle anderen Einstellungen bleiben gespeichert und gelten danach wieder
    pub simple_view: bool,
    /// Helligkeit in Prozent (10–100)
    pub brightness: u8,
    /// Abends dunkler: von `night_from` bis `night_to` Uhr mit `night_brightness` Prozent
    pub night_dim: bool,
    pub night_from: u8,
    pub night_to: u8,
    pub night_brightness: u8,
    /// Rubriken, die das Display nicht zeigt (`audiobook`, `music`, `other`)
    pub hidden: Vec<String>,
    /// „Startet mit“: diese Rubrik ist nach dem Einschalten offen (ausgeblendet oder leer: die erste sichtbare)
    pub start_category: String,
    /// Bild beim Hochfahren: `zufall` (jedes Mal ein anderes), `eigenes` (Foto) oder eine Szene aus src/bilder.rs
    pub start_picture: String,
    /// Bild bei Update, Neustart und Ausschalten: `gleich` (wie beim Start), `eigenes` oder eine Szene
    pub maintenance_picture: String,
    /// Spotify-Titel, die bei 0:00 stehen bleiben, von selbst neu laden
    pub stall_retry: bool,
    /// Bühne (großes Cover in der Mitte); aus: drei gleich große Cover nebeneinander
    pub stage: bool,
    /// Auf der Bühne den Namen vorlesen, sobald ein Cover in der Mitte steht
    pub auto_read: bool,
    /// Leiste unter den Covern: `standard`, `full` (durchgehend, dicker) oder `hide`
    pub scrollbar: String,
    /// Farb-Themes: Band hinter der Kopfzeile, Fläche hinter den Knöpfen des Players
    pub header_band: bool,
    pub player_panel: bool,
    /// Höchstens so viele Einträge unter „Weiterhören“ (1–99)
    pub resume_count: u8,
    /// So lange drücken: Cover im Player → Titelliste, WLAN-Zeichen → Einstellungen (in Zehntelsekunden)
    pub list_hold: u8,
    pub settings_hold: u8,
    /// Podcasts: an der letzten Stelle weiter, so viele Tage gemerkt (0 = unbegrenzt)
    pub episode_resume: bool,
    pub episode_days: u16,
    /// Neue Folgen markieren, so viele Tage lang (3, 7 oder 14)
    pub episode_new: bool,
    pub episode_new_days: u8,
    /// Balken und Haken an den Folgen
    pub episode_progress: bool,
    /// Zurück-Knopf im Player: `minimize` (die Musik läuft weiter) oder `stop` (sie hört auf)
    pub player_back: String,
    /// Lautsprecher oder Kopfhörer am Display wählen („Hören mit“)
    pub output_picker: bool,
    pub texts: DisplayTexts,
}

/// Eigene Texte auf dem Display (leer: der Text ab Werk, siehe `DisplayTexts::shown`)
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DisplayTexts {
    pub blocked_heading: String,
    pub blocked_sub: String,
    pub quiet_sub: String,
    pub parents_title: String,
    pub parents_hint: String,
    /// `{s}` = Sekunden
    pub parents_countdown: String,
    pub parents_close: String,
}

impl DisplayTexts {
    pub fn standard() -> DisplayTexts {
        DisplayTexts {
            blocked_heading: "Heute war genug Musik".into(),
            blocked_sub: "Morgen geht's weiter".into(),
            quiet_sub: "Bald gibt es wieder Musik".into(),
            parents_title: "Eltern-App".into(),
            parents_hint: "Mit der Handy-Kamera scannen. Ohne Kamera: im Browser öffnen und den Code eingeben:".into(),
            parents_countdown: "Verschwindet in {s} Sek".into(),
            parents_close: "Schließen".into(),
        }
    }

    fn each(&mut self) -> [&mut String; 7] {
        [
            &mut self.blocked_heading,
            &mut self.blocked_sub,
            &mut self.quiet_sub,
            &mut self.parents_title,
            &mut self.parents_hint,
            &mut self.parents_countdown,
            &mut self.parents_close,
        ]
    }

    fn cleaned(mut self) -> DisplayTexts {
        for t in self.each() {
            *t = t.chars().filter(|c| !c.is_control()).take(120).collect::<String>().trim().to_string();
        }
        self
    }

    /// Was am Display steht: eigene Texte, sonst die ab Werk
    pub fn shown(&self) -> DisplayTexts {
        let mut out = self.clone();
        let mut standard = DisplayTexts::standard();
        for (t, s) in out.each().into_iter().zip(standard.each()) {
            if t.is_empty() {
                std::mem::swap(t, s);
            }
        }
        out
    }
}

/// Automatische Ansagen (wie „Sprachausgabe“ im Fork)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SpeechConfig {
    /// Die Box spricht (Ansagen, Durchsagen, vorgelesene Namen)
    pub on: bool,
    /// Durchsagen vom Handy erlauben
    pub parents: bool,
    /// Für Ansagen die Wiedergabe anhalten (sonst wird sie nur leiser)
    pub announce_pause: bool,
    /// Vorlagen für Durchsagen
    pub templates: Vec<String>,
    /// Restzeit ansagen, so viele Minuten vorher (2, 5, 10 oder 15)
    pub rest: bool,
    pub rest_minutes: u8,
    pub bedtime: bool,
    pub sleep_end: bool,
    /// Lautstärke der Ansagen in Prozent der Musik (40, 70 oder 100)
    pub level: u8,
    /// Vor Durchsagen ein Gong
    pub gong: bool,
    /// Vorgelesene Namen: Musik so lange `duck` (leiser), `pause` (anhalten) oder `over` (wie sie ist)
    pub names_music: String,
    /// Eigene Texte (leer: ab Werk); `{min}` bzw. `{name}` setzt die Box ein
    pub text_rest: String,
    pub text_bedtime: String,
    pub text_sleep: String,
    /// Bei einem Hinweis am Display (etwas klappt nicht) einen Satz für das Kind sagen
    pub hint: bool,
    pub text_hint: String,
}

impl Default for SpeechConfig {
    fn default() -> Self {
        SpeechConfig {
            on: true,
            parents: true,
            announce_pause: true,
            templates: ["Essen ist fertig!", "Zähne putzen!", "Bitte einmal kommen!"].map(String::from).to_vec(),
            rest: false,
            rest_minutes: 5,
            bedtime: false,
            sleep_end: false,
            level: 100,
            gong: true,
            names_music: "duck".into(),
            text_rest: String::new(),
            text_bedtime: String::new(),
            text_sleep: String::new(),
            hint: true,
            text_hint: String::new(),
        }
    }
}

impl SpeechConfig {
    pub const REST: &str = "Noch {min} Minuten, dann ist für heute Schluss.";
    pub const BEDTIME: &str = "Gute Nacht! Jetzt ist {name}.";
    pub const SLEEP: &str = "Gleich ist Schluss. Schlaf gut!";
    pub const HINT: &str = "Das geht gerade nicht. Hol bitte Mama oder Papa.";
    /// Spotify startet noch: Dafür braucht es niemanden zu holen
    pub const GLEICH: &str = "Einen Moment noch. Drück gleich noch mal.";

    pub fn clamped(mut self) -> SpeechConfig {
        if ![2, 5, 10, 15].contains(&self.rest_minutes) {
            self.rest_minutes = 5;
        }
        if ![40, 70, 100].contains(&self.level) {
            self.level = 100;
        }
        if !["duck", "pause", "over"].contains(&self.names_music.as_str()) {
            self.names_music = "duck".into();
        }
        self.templates = self.templates.iter().map(|t| crate::ha::clean_text(t, 300, false)).filter(|t| !t.is_empty()).take(20).collect();
        for t in [&mut self.text_rest, &mut self.text_bedtime, &mut self.text_sleep, &mut self.text_hint] {
            *t = t.chars().filter(|c| !c.is_control()).take(300).collect::<String>().trim().to_string();
        }
        self
    }

    fn or<'a>(own: &'a str, standard: &'a str) -> &'a str {
        if own.is_empty() { standard } else { own }
    }

    pub fn rest_text(&self, minutes: u64) -> String {
        Self::or(&self.text_rest, Self::REST).replace("{min}", &minutes.to_string())
    }

    pub fn bedtime_text(&self, name: &str) -> String {
        Self::or(&self.text_bedtime, Self::BEDTIME).replace("{name}", if name.is_empty() { "Ruhezeit" } else { name })
    }

    pub fn sleep_text(&self) -> String {
        Self::or(&self.text_sleep, Self::SLEEP).to_string()
    }

    /// Der Satz zu einem Hinweis am Display, wenn die Eltern ihn wollen
    pub fn hinweis(&self, startet: bool) -> Option<String> {
        self.hint.then(|| if startet { Self::GLEICH.to_string() } else { self.hint_text() })
    }

    pub fn hint_text(&self) -> String {
        Self::or(&self.text_hint, Self::HINT).to_string()
    }
}

impl Default for DisplayConfig {
    fn default() -> Self {
        DisplayConfig { simple_view: false, brightness: 100, night_dim: false, night_from: 19, night_to: 7, night_brightness: 40,
            hidden: Vec::new(),
            start_category: "audiobook".into(),
            start_picture: crate::bilder::ZUFALL.into(),
            maintenance_picture: crate::bilder::GLEICH.into(),
            stall_retry: true,
            stage: true,
            auto_read: false,
            scrollbar: "standard".into(),
            header_band: true,
            player_panel: true,
            resume_count: 9,
            list_hold: 25,
            settings_hold: 30,
            episode_resume: true,
            episode_days: 180,
            episode_new: true,
            episode_new_days: 7,
            episode_progress: true,
            player_back: "minimize".into(),
            output_picker: true,
            texts: DisplayTexts::default(),
        }
    }
}

impl DisplayConfig {
    pub fn clamped(mut self) -> DisplayConfig {
        self.brightness = self.brightness.clamp(10, 100);
        self.night_brightness = self.night_brightness.clamp(10, 100);
        self.night_from = self.night_from.min(23);
        self.night_to = self.night_to.min(23);
        if !["standard", "full", "hide"].contains(&self.scrollbar.as_str()) {
            self.scrollbar = "standard".into();
        }
        self.resume_count = self.resume_count.clamp(1, 99);
        self.list_hold = self.list_hold.clamp(5, 50);
        self.settings_hold = self.settings_hold.clamp(10, 100);
        self.episode_days = self.episode_days.min(3650);
        if ![3, 7, 14].contains(&self.episode_new_days) {
            self.episode_new_days = 7;
        }
        self.texts = self.texts.cleaned();
        if self.player_back != "stop" {
            self.player_back = "minimize".into();
        }
        if !crate::media::CATEGORIES.contains(&self.start_category.as_str()) {
            self.start_category = "audiobook".into();
        }
        for (picture, standard) in [(&mut self.start_picture, crate::bilder::ZUFALL), (&mut self.maintenance_picture, crate::bilder::GLEICH)] {
            if picture != crate::bilder::EIGENES && !crate::bilder::gibt_es(picture) {
                *picture = standard.into();
            }
        }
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
    /// Die Eltern wurden schon gefragt (Einrichtung oder Hinweis in der Eltern-App)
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
    /// Port der Eltern-App (auf der Box 80: dann reicht „http://Adresse“)
    pub port: u16,
    /// Port für die verschlüsselte Eltern-App (auf der Box 443; 0: aus)
    pub https_port: u16,
}

impl Default for WebConfig {
    fn default() -> Self {
        let box_ = cfg!(target_os = "linux");
        WebConfig { port: if box_ { 80 } else { 8080 }, https_port: if box_ { 443 } else { 8444 } }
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
    pub volume_fixed_start: bool,
    pub speech: SpeechConfig,
    /// Bluetooth-Kopfhörer beim Einschalten von selbst verbinden
    pub bt_auto: bool,
    /// Eigenes Maximum für Bluetooth-Kopfhörer (None: das Maximum der Box)
    pub volume_bt_max: Option<u8>,
    /// Lautstärke angleichen (nicht bei Spotify): `off`, `soft` oder `strong`
    pub loudness: String,
    /// So lange den Ein-/Aus-Taster halten (1–5 s)
    pub button_hold: u32,
    /// Lampe im Ein-/Ausschalter
    pub led: LedConfig,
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
            volume_fixed_start: c.volume.fixed_start,
            speech: c.speech.clone(),
            bt_auto: c.bt_auto,
            volume_bt_max: c.volume.bt_max,
            loudness: c.volume.loudness.clone(),
            button_hold: c.power.button_hold_seconds,
            led: c.led.clone(),
        }
    }

    /// Werte in sinnvolle Grenzen bringen (die Seite schickt, was im Formular steht)
    pub fn clamped(mut self) -> ParentSettings {
        self.volume_max = self.volume_max.clamp(10, 100);
        self.volume_start = self.volume_start.min(self.volume_max);
        self.volume_bt_max = self.volume_bt_max.map(|v| v.clamp(10, 100));
        if !["soft", "strong"].contains(&self.loudness.as_str()) {
            self.loudness = "off".into();
        }
        self.idle_off_minutes = self.idle_off_minutes.min(240);
        self.display_off_minutes = self.display_off_minutes.min(120);
        if !crate::themes::exists(&self.theme) {
            self.theme = crate::themes::DEFAULT.into();
        }
        self.display = self.display.clamped();
        self.search = self.search.clamped();
        self.speech = self.speech.clamped();
        self.button_hold = self.button_hold.clamp(1, 5);
        self.led = self.led.clamped();
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumeConfig {
    /// Lautstärke beim Einschalten, in Prozent
    pub start: u8,
    /// Beim Einschalten immer `start`; sonst bleibt die Lautstärke von vor dem Ausschalten
    pub fixed_start: bool,
    /// Höchstlautstärke (Hörschutz), in Prozent
    pub max: u8,
    /// Schritt der Plus-/Minus-Knöpfe, in Prozent
    pub step: u8,
    /// Eigenes Maximum, solange über Bluetooth gespielt wird
    pub bt_max: Option<u8>,
    /// Podcasts, ARD und Radio auf eine gemeinsame Lautheit bringen: `off`, `soft` oder `strong`
    pub loudness: String,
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
            speech: SpeechConfig::default(),
            // (Wunsch 24.12.2026: Ein gekoppelter Kopfhörer, der angeht, verbindet sich von selbst)
            bt_auto: true,
            led: LedConfig::default(),
        }
    }
}

impl Default for VolumeConfig {
    fn default() -> Self {
        VolumeConfig { start: 30, fixed_start: true, max: 70, step: 5, bt_max: None, loudness: "off".into() }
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

    /// Die Einstellungen der Eltern-App übernehmen (fehlt die Datei: die aus config.toml)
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
                self.volume.fixed_start = p.volume_fixed_start;
                self.volume.bt_max = p.volume_bt_max;
                self.volume.loudness = p.loudness;
                self.speech = p.speech;
                self.bt_auto = p.bt_auto;
                self.led = p.led;
                self.power.button_hold_seconds = p.button_hold;
                crate::system::set_button_hold(p.button_hold);
                crate::led::einstellen(&self.led);
                crate::sprache::configure(self.speech_dir(), self.speech.level);
                crate::soloist::set_stall_retry(self.display.stall_retry);
            }
            Err(e) => log::warn!("settings.json unlesbar: {e}"),
        }
    }

    /// Welche Version update.sh als Nächstes holen soll (kanal.rs)
    pub fn update_wish_file(&self) -> PathBuf {
        self.data_dir.join("update-wunsch")
    }

    /// Gewählter Anschluss der Lampe im Schalter (für den Dienst zepobox-led)
    pub fn led_pin_file(&self) -> PathBuf {
        self.data_dir.join("led-pin")
    }

    /// Was von einer MuPiBox für den Weg zurück aufgehoben wird (mupibox.rs; mit deren Zugangsdaten, nur für die Box lesbar)
    pub fn mupibox_rest_file(&self) -> PathBuf {
        self.data_dir.join("mupibox-rest.json")
    }

    /// Gewünschte Adresse im Heimnetz (adresse.rs)
    pub fn adresse_file(&self) -> PathBuf {
        self.data_dir.join("adresse")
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

    /// Gemerkte Ansagen (sprache.rs)
    pub fn speech_dir(&self) -> PathBuf {
        self.cache_dir.join("ansagen")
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

    /// Eigene Cover der Eltern
    /// Startbilder: das nächste (fertig gemalt) und das eigene Foto
    pub fn bilder_dir(&self) -> PathBuf {
        self.data_dir.join("bilder")
    }

    pub fn own_cover_dir(&self) -> PathBuf {
        self.data_dir.join("cover")
    }

    pub fn cover_dir(&self) -> PathBuf {
        self.cache_dir.join("cover")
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

    #[test]
    fn kopfhoerer_von_selbst_ab_werk() {
        assert!(Config::default().bt_auto && ParentSettings::default().bt_auto);
    }
}
