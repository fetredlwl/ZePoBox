//! Was die Eltern-Seite (und später Home Assistant) der Box sagt, und was die Box von sich zeigt.
//!
//! Die Webseite läuft in eigenen Aufgaben; sie ändert nichts direkt am Abspielen, sondern schickt `Remote`
//! an den Kern. Der Kern legt nach jeder Änderung einen `Snapshot` ab, den die Webseite liest.

use std::sync::{Arc, RwLock};

use serde::Serialize;

#[derive(Debug, Clone)]
pub enum Remote {
    /// Eintrag der Medienliste spielen (an der gemerkten Stelle weiter)
    Play(String),
    TogglePlay,
    Stop,
    Next,
    Prev,
    /// Lautstärke in Prozent (höchstens das Maximum)
    Volume(u8),
    /// Schlaftimer in Minuten (0 = aus)
    Sleep(u32),
    /// Medienliste und Einstellungen neu lesen
    Reload,
    /// Neu starten (true) oder ausschalten
    Power(bool),
    /// Der Einmal-Link vom Display wurde benutzt: QR-Code schließen
    LinkUsed,
    /// Soloist neu starten (neuer Schlüssel)
    RestartSpotify,
    /// Weiterhören-Stellen aus einem Backup übernehmen
    RestoreState(Box<crate::state::State>),
}

/// Zustand der Box für die Eltern-Seite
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
    pub position_ms: u64,
    pub duration_ms: u64,
    pub live: bool,
    pub volume: u8,
    pub volume_max: u8,
    /// Restzeit des Schlaftimers in Sekunden (0: aus)
    pub sleep_left: u64,
    /// "ready", "starting", "nokey", "notpaired", "off", "broken"
    pub spotify: String,
    pub spotify_detail: String,
    pub ssid: String,
    pub ip: String,
    pub headphones: String,
}

pub type Shared = Arc<RwLock<Snapshot>>;
