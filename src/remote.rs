//! Was die Eltern-App und Home Assistant der Box sagen, und was die Box von sich zeigt.
//!
//! Die Webseite läuft in eigenen Aufgaben; sie ändert nichts direkt am Abspielen, sondern schickt `Remote`
//! an den Kern. Der Kern legt nach jeder Änderung einen `Snapshot` ab, den die Webseite liest.

use std::sync::{Arc, RwLock};

use serde::Serialize;

/// Antwort des Kerns auf einen Befehl von Home Assistant (Err: warum es nicht geht)
pub type Reply = tokio::sync::oneshot::Sender<Result<(), String>>;

/// Steuerung von Home Assistant (mit Antwort, damit kein falsches „geklappt“ zurückgeht)
#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// Weiter; läuft nichts: das zuletzt Gehörte
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Volume(u8),
    /// Ton aus/an, die Lautstärke bleibt
    Mute(bool),
    /// An diese Stelle (ms)
    Seek(u64),
    /// Diesen Eintrag der Medienliste spielen (Podcasts: angefangene oder neueste Folge)
    Item(String),
}

#[derive(Debug)]
pub enum Remote {
    /// Eintrag der Medienliste spielen (an der gemerkten Stelle weiter), von der Eltern-App; die Antwort sagt, warum
    /// es nicht geht (gesperrt, Spotify, Eintrag fehlt)
    PlayAnswer(String, tokio::sync::oneshot::Sender<Result<(), String>>),
    /// Eine Folge einer Sendung (`show`: ihr Name)
    PlayEpisode { item: String, show: String, episode: Box<crate::episodes::Episode> },
    TogglePlay,
    /// Durchsage: dieser Text wird vorgelesen (mit Gong, die Musik wartet)
    Say(String),
    Stop,
    Next,
    Prev,
    /// Lautstärke in Prozent (höchstens das Maximum)
    Volume(u8),
    /// Schlaftimer in Minuten (0 = aus)
    Sleep(u32),
    /// Medienliste und Einstellungen neu lesen
    Reload,
    /// WLAN per WPS-Taste am Router (von der Eltern-App)
    Wps,
    /// Neu starten (true) oder ausschalten
    Power(bool),
    /// Der Einmal-Link vom Display wurde benutzt: QR-Code schließen
    LinkUsed,
    /// Soloist neu starten: neuer Schlüssel, oder die Eltern wollen es (dann hört auf, was läuft)
    RestartSpotify(crate::diagnose::ereignis::Neustart),
    /// Nur das Programm der Box neu starten (Display und Wiedergabe), nicht die ganze Box
    RestartApp,
    /// Das eigene Startbild hat sich geändert
    StartPicture,
    /// Weiterhören-Stellen aus einem Backup übernehmen
    RestoreState(Box<crate::state::State>),
    /// Home Assistant: Kopplung am Display zeigen (oder schließen)
    HaView(crate::ha::View),
    /// Home Assistant: Nachricht am Display
    HaMessage { title: String, text: String, seconds: u64 },
    /// Home Assistant: Steuerung mit Antwort
    Control(Control, Reply),
    /// Ausgang (Kopfhörer) von Home Assistant gewechselt: neu nachsehen
    OutputChanged,
    /// Einrichtung auf dem Handy abgeschlossen: das Display zeigt „Fertig“
    SetupDone,
    /// Neuer Name der Box (Eltern-App); die Box startet dafür neu
    Rename(String),
    /// Das Update wurde in der Eltern-App gestartet
    Updating,
    /// Spielzeit: Sofort-Aktion oder neue Regeln der Eltern (mit Antwort)
    Playtime(PlaytimeCmd, Reply),
    /// Hör-Verlauf jetzt sichern (die Eltern-App will ihn zeigen)
    SaveHistory(Reply),
}

/// Was die Eltern an der Spielzeit ändern
#[derive(Debug, Clone, PartialEq)]
pub enum PlaytimeCmd {
    /// + N Minuten zum heutigen Limit
    Bonus(u32),
    /// N Minuten freie Wiedergabe („Sperren aufheben“)
    Allow(u32),
    /// N Minuten Stopp („Ruhe sofort“)
    Quiet(u32),
    /// „Ruhe beenden“ / „Aufhebung beenden“
    Clear,
    /// Neue Regeln (schon geprüft)
    Rules(Box<crate::playtime::Rules>),
}

/// Zustand der Box für die Eltern-App
#[derive(Debug, Clone, Default, Serialize)]
pub struct Snapshot {
    pub box_name: String,
    pub version: String,
    /// "playing", "paused", "loading", "idle" (nichts gewählt: leer)
    pub state: String,
    pub item: String,
    pub album: String,
    pub track: String,
    /// Bild als Internet-Adresse (leer: keins)
    pub cover: String,
    /// Dasselbe Bild auf der Box (verkleinert), sobald es geladen ist
    #[serde(skip)]
    pub cover_file: Option<std::path::PathBuf>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub live: bool,
    pub volume: u8,
    pub volume_max: u8,
    /// So viele Einträge haben kein Bild, weder ein eigenes noch eins der Quelle
    pub without_cover: usize,
    pub muted: bool,
    /// Restzeit des Schlaftimers in Sekunden (0: aus)
    pub sleep_left: u64,
    /// "ready", "starting", "nokey", "notpaired", "offline", "off", "broken"
    pub spotify: String,
    pub spotify_detail: String,
    pub ssid: String,
    pub ip: String,
    pub headphones: String,
    /// Akku der Kopfhörer in Prozent (null: melden ihn nicht)
    pub headphones_battery: Option<u8>,
    /// Quelle des Gespielten: "spotify", "podcast", "ard", "radio"
    pub source: String,
    /// Künstler des Gespielten (aus der Medienliste)
    pub artist: String,
    pub display_on: bool,
    /// Einrichtung: leer, wenn die Box eingerichtet ist, sonst der Schritt am Display ("welcome", "wifi", …)
    pub setup: String,
    /// Einträge der Medienliste
    pub items: usize,
    /// Spielzeit: Zustand, Restzeit, Ruhezeit
    pub playtime: crate::playtime::Status,
    /// Fehlerberichte: Die Eltern wurden schon gefragt (sonst Hinweis auf der Startseite)
    pub diagnose_gefragt: bool,
}

pub type Shared = Arc<RwLock<Snapshot>>;
