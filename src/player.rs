//! Gemeinsame Sprache der beiden Abspieler: Soloist (Spotify) und mpv (Podcasts, ARD, Radio).

use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineKind {
    Spotify,
    Mpv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
}

/// Was gerade läuft, so wie es ein Abspieler meldet
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NowPlaying {
    pub status: Status,
    pub title: String,
    pub subtitle: String,
    /// Cover-Adresse der Quelle (Spotify liefert es mit), oder leer
    pub cover: String,
    pub position_ms: u64,
    /// 0 = unbekannt oder Live (Radio)
    pub duration_ms: u64,
    /// Spotify: Nummer des Titels im Album / in der Playlist
    pub track_index: Option<u32>,
    /// So viele Titel kommen danach noch (nur, wenn `track_index` unbekannt und das Ende der Liste zu sehen ist)
    pub noch: Option<u32>,
    /// Spotify: die Titel des Albums / der Playlist (für die Titelliste), leer = unbekannt
    pub tracks: Vec<String>,
    /// Spotifys Kennungen dazu (nur zum Vergleichen; gilt nur, wenn es gleich viele sind)
    pub kennungen: Vec<String>,
    /// `tracks` ist das ganze Album: Seine Länge ist die Gesamtzahl
    pub tracks_ganz: bool,
    /// Gerade gestartet, und Soloist hat noch nicht gesagt, ob er mischt
    pub mischt_vielleicht: bool,
    /// Spotify: nicht von der Box gestartet, sondern am Handy. Die Adresse der Playlist oder des Albums, leer: unbekannt
    pub fremd: Option<String>,
    /// Am Handy wurde „Zufall“ umgestellt (nur in der einen Meldung, die es sagt)
    pub zufall: Option<bool>,
    /// Das angetippte Lied gibt es in der Playlist nicht mehr (nur in der einen Meldung, die es sagt)
    pub nicht_da: bool,
    /// Spotify kam nicht rechtzeitig beim angetippten Lied an, die Box hat angehalten (nur in der einen Meldung, die es sagt)
    pub nicht_geschafft: bool,
}

impl NowPlaying {
    /// Was an Stelle `n` steht (leer: unbekannt)
    pub fn platz(&self, n: usize) -> crate::titel::Platz {
        let kennung = self.kennungen.get(n).filter(|_| self.kennungen.len() == self.tracks.len()).cloned().unwrap_or_default();
        crate::titel::Platz { name: self.tracks.get(n).cloned().unwrap_or_default(), kennung }
    }

    pub fn plaetze(&self) -> Vec<crate::titel::Platz> {
        (0..self.tracks.len()).map(|n| self.platz(n)).collect()
    }
}

/// Wie weit Spotify bereit ist
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotifyState {
    /// In den Einstellungen ausgeschaltet
    Off,
    /// Kein Soloist-Schlüssel hinterlegt
    NoKey,
    /// Soloist wird geladen oder startet
    Starting,
    /// Wartet auf das Internet
    OhneInternet,
    /// Läuft, aber noch mit keinem Konto verbunden (in der Spotify-App die Box als Gerät wählen)
    NotPaired,
    Ready,
    /// Geht gerade nicht (Grund für das Protokoll)
    Broken(String),
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    Now(EngineKind, NowPlaying),
    /// Folge oder Album zu Ende gespielt
    Ended(EngineKind),
    Error(EngineKind, String),
    Spotify(SpotifyState),
}

pub type Events = UnboundedSender<EngineEvent>;

#[derive(Debug, Clone)]
pub enum SpotifyCmd {
    /// Ab Titel `track` (0 = erster) an Stelle `position_ms`
    Play { uri: String, track: u32, position_ms: u64, shuffle: bool },
    /// Weiterhören: Dieses Lied soll an Stelle `track` stehen. Steht es inzwischen anderswo, sucht die Box es dort
    Weiter { uri: String, track: u32, position_ms: u64, lied: crate::titel::Platz },
    Pause,
    Resume,
    Next,
    Prev,
    /// An diese Stelle im Titel
    Seek(u64),
    /// Titel Nummer n des Albums / der Playlist (0 = der erste)
    Track(u32),
    /// Dieses Lied der Playlist: Es soll an Stelle n stehen. Kommt dort ein anderes, zählt der Name
    Lied(u32, crate::titel::Platz),
    /// Diesen Titel des Albums, gezählt in dessen eigener Reihenfolge (auch wenn gerade gemischt wird)
    AlbumTitel(u32),
    /// Dasselbe in einer Playlist: Sie kann sich geändert haben, also zählt das Lied und nicht nur sein Platz
    AlbumLied(u32, crate::titel::Platz),
    /// Zufällige Reihenfolge an oder aus, die Wiedergabe läuft weiter
    Shuffle(bool),
    /// Während einer Ansage leiser (true), danach zurück
    Duck(bool),
    /// Der Stream stand auf 0, die Box hat ihn aufgedreht: Soloist soll seine eigene Lautstärke noch einmal stellen
    LautNeu,
    /// Soloist neu starten (neuer Schlüssel, oder die Eltern wollen es)
    Restart(crate::diagnose::ereignis::Neustart),
}

#[derive(Debug, Clone)]
pub enum MpvCmd {
    Play { url: String, title: String, subtitle: String, start_ms: u64, live: bool },
    Pause,
    Resume,
    /// Springt um so viele Millisekunden (negativ = zurück)
    SeekBy(i64),
    /// An diese Stelle (Millisekunden)
    SeekTo(u64),
    /// Während einer Ansage leiser (true), danach zurück
    Duck(bool),
    /// Lautstärke angleichen: `off`, `soft` oder `strong`
    Loudness(String),
    Stop,
}

/// Millisekunden seit 1970
pub fn now_ms() -> u64 {
    let jetzt = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    #[cfg(test)]
    let jetzt = ANGEHALTEN.get().unwrap_or(jetzt) + VORGESTELLT.get();
    jetzt
}

// (im Test die Uhr vorstellen statt warten; jeder Test hat seinen eigenen Faden)
#[cfg(test)]
thread_local!(pub static VORGESTELLT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
// (die echte Uhr steht: Auf einem vollen Rechner dauert ein Test lange, und die Fristen der Box liefen zu früh ab)
#[cfg(test)]
thread_local!(pub static ANGEHALTEN: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) });
