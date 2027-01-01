//! Alles, was in einer Diagnose-Datei stehen darf: feste Listen, Zahlen, Ja/Nein.
//!
//! **Regel:** Hier gibt es keine Text-Felder, außer den drei, die mit `// geprüft:` markiert sind (ein Test
//! achtet darauf). Kein Titel, kein Name, keine Adresse, keine Uhrzeit. Neue Felder nur mit Eintrag in
//! docs/diagnose-konzept.md.

use serde::{Deserialize, Serialize};

/// Format der Datei (steigt, wenn sich Felder ändern)
pub const FORMAT: u32 = 19;

/// Eine Zeile der Diagnose-Datei
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Zeile {
    /// Nummer des Programmstarts
    pub lauf: u32,
    /// Millisekunden seit Programmstart
    pub t: u64,
    #[serde(flatten)]
    pub inhalt: Inhalt,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "art", rename_all = "lowercase")]
pub enum Inhalt {
    Kopf(Kopf),
    Ereignis(Ereignis),
    Zustand(Zustand),
    Geraet(Geraet),
    Befund(BefundZeile),
    Zaehler(Zaehler),
    Leistung(Leistung),
}

/// Steht am Anfang jedes Tages und jedes Programmstarts
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kopf {
    pub v: u32,
    /// Kurz-Kennung der Programmversion (7 Zeichen 0-9a-f) oder "entwicklung"
    pub version: String, // geprüft: nur 0-9a-f oder "entwicklung" (siehe kopf_version)
    pub board: Board,
    pub display: Display,
    pub mupihat: bool,
    /// Alter des Soloist-Builds in Tagen (fehlt: kein Soloist da)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soloist_alter_tage: Option<u16>,
    /// Die Box testet sich selbst (Poweruser-Modus des Entwicklers); fehlt bei allen anderen
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub poweruser: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Board {
    Zero2w,
    Pi3,
    Pi4,
    Pi5,
    Sonstiges,
    Pc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Display {
    #[serde(rename = "ws-43")]
    Ws43,
    Keins,
    Sonstiges,
}

/// Was abgespielt wird: nur die Art, nie der Inhalt
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quelle {
    SpotifyAlbum,
    SpotifyPlaylist,
    SpotifyTitel,
    SpotifySonstiges,
    Podcast,
    Ard,
    Radio,
}

impl Quelle {
    pub fn spotify(self) -> bool {
        matches!(self, Quelle::SpotifyAlbum | Quelle::SpotifyPlaylist | Quelle::SpotifyTitel | Quelle::SpotifySonstiges)
    }
}

/// Wo es hakt, wenn die Eltern ein Problem melden (Auswahl in der Eltern-App, kein freier Text)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bereich {
    Spotify,
    Hoerspiel,
    Radio,
    Display,
    Ton,
    Bluetooth,
    Wlan,
    Sonstiges,
}

/// Warum die Wiedergabe endete oder wer bedient hat
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grund {
    /// Inhalt zu Ende gehört
    Ende,
    Display,
    ElternSeite,
    HomeAssistant,
    Schlaftimer,
    Spielzeit,
    Ausschalten,
    /// Spotify wurde auf ein anderes Gerät geholt
    AnderesGeraet,
    /// Vom System beendet (Dienst gestoppt, Fenster geschlossen)
    System,
    /// Neustart für einen neuen Namen oder ein Update
    Neustart,
    /// Angehalten, solange die Box etwas ansagt
    Ansage,
}

/// Womit die Oberfläche beschäftigt war, als sie hing (Art der Meldung, nie ihr Inhalt)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiArbeit {
    /// Bühne der Startseite
    Start,
    /// Folgen oder Alben
    Liste,
    Weiterhoeren,
    Suche,
    /// Was gerade läuft, mit der Titelliste
    Player,
    /// Ein Cover ist da
    Cover,
    /// Bild über allem (Ausschalten, Update)
    Vollbild,
    /// Theme und Aussehen
    Thema,
    /// Seite wechseln
    Seite,
    Sonstiges,
}

/// An welcher Stelle die Oberfläche gerade hängt
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiStelle {
    /// Eine Meldung anzeigen (welche: `UiArbeit`)
    Meldung,
    /// Das Bild wird gezeichnet
    Zeichnen,
    /// Gezeichnet ist es; es geht an das Display
    Ausgabe,
    /// Dazwischen (Berührung, Zeitgeber, Warten auf Neues)
    Sonstiges,
}

/// Was stand, als die Box ausging
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stillstand {
    Display,
    Kern,
    Beide,
}

/// Was der Faden der Oberfläche dabei meistens tat
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiFaden {
    Rechnet,
    /// Wartet auf etwas (Treiber, Sperre, anderer Faden)
    Wartet,
    /// Wartet fest im System, meist auf die Speicherkarte
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vorher {
    /// Erster Start mit Diagnose
    Erst,
    Sauber,
    /// Absturz, Speichermangel, Strom weg oder hart beendet
    Unsauber,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WsEnde {
    /// Soloist hat die Verbindung geschlossen
    Close,
    Fehler,
    /// Verbindung einfach weg
    Ende,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rueckweg {
    Absturz,
    KeineAdresse,
    NichtAngemeldet,
    /// Angemeldet, aber „play“ blieb ohne Antwort
    OhneAntwort,
    /// Der neue meldete sich auf Probe als abgelaufen
    Abgelaufen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Laden {
    Ok,
    Netz,
    Archiv,
    Datei,
    /// Kein Build für diese Architektur
    Architektur,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Neustart {
    NeuerSchluessel,
    KeineAntwort,
    /// Antwortet gar nicht mehr oder ein Titel steht mitten im Lied
    Haengt,
    /// „Spotify neu starten“ in der Eltern-App
    Eltern,
    /// Abgemeldet, obwohl das Internet da ist (seit Format 19)
    Abgemeldet,
}

/// Wie sich Spotify wieder angemeldet hat, nachdem das Internet fehlte oder die Anmeldung weg war
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnmeldungWie {
    VonSelbst,
    /// Erst nach einem Neustart von Soloist
    Neustart,
    /// Erst mit der gesicherten Anmeldung
    Gesichert,
    /// Gar nicht, auch nach allen Neustarts
    Nicht,
}

/// Wie Soloist hängt: sagt nichts mehr, oder meldet „spielt“ und kommt nicht voran
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Haengt {
    Stumm,
    Steht,
}

/// Was Soloist zuletzt über die Wiedergabe gemeldet hat
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoloistStatus {
    /// Seit dem Befehl kam kein Status
    Keiner,
    Spielt,
    Angehalten,
    Puffert,
    Aus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Herkunft {
    /// Ausgabe von Soloist (stderr)
    Soloist,
    /// Fehlermeldung über den WebSocket
    SoloistWs,
    Mpv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Massnahme {
    BefehlWiederholt,
    SoloistNeustart,
    Neuverbinden,
    /// Den stummen Abspieler wieder aufgedreht (seit Format 13)
    Aufgedreht,
    Keine,
}

/// Wodurch die Box zu einem Titel vorgespult hat
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SprungWeg {
    /// In der Titelliste angetippt
    Tipp,
    Weiterhoeren,
}

/// Über wie viele Titel
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SprungWeite {
    /// 1 bis 9
    Nah,
    /// 10 bis 29
    Mittel,
    /// Ab 30
    Weit,
}

impl SprungWeite {
    /// None: kein Sprung
    pub fn aus(titel: u32) -> Option<SprungWeite> {
        match titel {
            0 => None,
            1..=9 => Some(SprungWeite::Nah),
            10..=29 => Some(SprungWeite::Mittel),
            _ => Some(SprungWeite::Weit),
        }
    }
}

/// Wie ein Sprung zu einem anderen Titel zu Ende ging
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SprungEnde {
    /// Angekommen: Das gewählte Lied läuft
    Lied,
    /// Angekommen, der Nummer nach (der Name des Lieds war unbekannt)
    Nummer,
    /// Aufgegeben: Es dauerte zu lange
    ZuLange,
    /// Aufgegeben: Das Lied steht nicht mehr in der Playlist
    Fehlt,
    /// Aufgegeben: Bei Zufall kam es nicht an, es läuft, was gerade kommt
    KamNichtAn,
}

impl SprungEnde {
    pub fn text(self) -> &'static str {
        match self {
            SprungEnde::Lied => "angekommen, das gewählte Lied läuft",
            SprungEnde::Nummer => "angekommen, die Nummer stimmt",
            SprungEnde::ZuLange => "aufgegeben, es dauerte zu lange",
            SprungEnde::Fehlt => "aufgegeben, das Lied steht nicht mehr in der Playlist",
            SprungEnde::KamNichtAn => "aufgegeben, bei Zufall kam es nicht an",
        }
    }
}

/// Warum sich Bluetooth nicht einschalten ließ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BtGrund {
    /// Der Funk ist gesperrt (rfkill)
    Gesperrt,
    /// Der Bluetooth-Dienst oder der Chip antwortet nicht
    KeineAntwort,
    /// Bluetooth hat geantwortet, blieb aber aus
    Abgelehnt,
    /// Es ist kein Bluetooth-Chip da
    KeinChip,
}

/// Hat die Suche das zuletzt entfernte Bluetooth-Gerät wieder gesehen?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Wiedergefunden {
    Nein,
    /// Gesehen, aber nicht als Tongerät erkannt
    Aussortiert,
    /// Gezeigt, der Name fehlt
    OhneNamen,
    Ja,
}

/// Wo die 0 stand
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StummWo {
    /// Soloist meldet Lautstärke 0
    Soloist,
    /// Der Stream bei PipeWire, während Spotify spielt
    StreamSpotify,
    /// Der Stream bei PipeWire, während ein Podcast oder Radio spielt
    StreamMpv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateiArt {
    Zustand,
    Einstellungen,
    Medienliste,
    Verlauf,
    Spielzeit,
    Anmeldung,
    Sonstige,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalStufe {
    Gut,
    Mittel,
    Schwach,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ausgang {
    Lautsprecher,
    Bluetooth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SpotifyZ {
    Aus,
    KeinSchluessel,
    #[default]
    Startet,
    NichtGekoppelt,
    Bereit,
    Defekt,
}

/// Bekannte Meldungen von Soloist und mpv (siehe muster.rs)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Muster {
    Anmeldung,
    Schluessel,
    Abgelaufen,
    KeinPremium,
    Audio,
    Zeitueberschreitung,
    Dns,
    Netz,
    RateLimit,
    DateiFehlt,
    LadenFehlgeschlagen,
    Format,
    KeineDaten,
    Unbekannt,
}

/// Eintrag für das Display in der config.txt
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overlay {
    Waveshare,
    Offiziell,
    Keins,
    Sonstiges,
}

/// Wer die Bilder zeichnet
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zeichnet {
    Grafikeinheit,
    Prozessor,
}

/// Wo der WLAN-Empfänger steckt
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anschluss {
    Usb,
    Eingebaut,
    Sonstiger,
}

/// Bauart des WLAN-Empfängers (aus dem Namen des Treibers)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Empfaenger {
    Broadcom,
    Rtl8822bu,
    Rtl8821cu,
    Rtl8812au,
    Rtl8188,
    Realtek,
    Mediatek,
    Atheros,
    Sonstiger,
}

/// Wie der Versuch ausging, sich mit einem WLAN zu verbinden
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WlanErgebnis {
    Ok,
    Passwort,
    NichtGefunden,
    Adresse,
    KeinEmpfaenger,
    Gesperrt,
    Zeit,
    Sonstiges,
}

/// Wie WPS (Taste am Router) ausging
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WpsErgebnis {
    Ok,
    Zeit,
    Abgebrochen,
    MehrereRouter,
    KeinEmpfaenger,
    Fehler,
}

/// Wie ein Update ausging (`Zurueck`: die neue Version lief nicht, die vorige ist wieder da)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateErgebnis {
    Ok,
    Laden,
    Einspielen,
    Zurueck,
}

/// Tage seit den letzten erfolgreichen Sicherheits-Updates
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemAlter {
    Nie,
    Bis7,
    Bis30,
    Bis90,
    Aelter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemErgebnis {
    Ok,
    Uhr,
    Platz,
    Netz,
    Paket,
    /// Ein Update der ZePoBox lief zu lange
    Belegt,
    /// Entwickler-Box im Testmodus
    Testmodus,
}

/// Zahl der heiklen Pakete, die noch warten
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemWartend {
    Keine,
    Bis5,
    Bis20,
    Mehr,
}

/// Dienste im Internet, die die Box fragt (nur welcher, nie wonach)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dienst {
    SpotifyApi,
    SpotifyAnmeldung,
    GoogleStimme,
    Apple,
    Ard,
    RadioBrowser,
    Podcast,
    CoverSuche,
    Github,
}

/// Welche Art Anfrage an Spotify (nie, wonach)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpotifyWas {
    KuenstlerAlben,
    Suche,
    Playlists,
    Album,
    Konto,
    Sonstiges,
}

/// Was gemeinsam ruht, wenn Spotify ein Kontingent für aufgebraucht erklärt
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpotifyBereich {
    Suche,
    KuenstlerAlben,
    Playlists,
    Rest,
}

impl SpotifyBereich {
    pub fn name(self) -> &'static str {
        match self {
            SpotifyBereich::Suche => "suche",
            SpotifyBereich::KuenstlerAlben => "kuenstler_alben",
            SpotifyBereich::Playlists => "playlists",
            SpotifyBereich::Rest => "rest",
        }
    }
}

/// Warum die Box fragte: täglicher Abgleich, Vorrat für die Suche am Display, oder jemand hat etwas angetippt
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpotifyVon {
    Abgleich,
    Vorrat,
    Wunsch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotifyAnfragen {
    pub was: SpotifyWas,
    pub von: SpotifyVon,
    pub n: u32,
}

/// Welchen Grund Spotify für eine Pause nennt (nie den Text der Antwort)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpotifyGrund {
    /// „QUOTA_EXCEEDED“
    Kontingent,
    Anderer,
    Keiner,
}

/// Welche Anfrage eine Pause auslöste, und wie viele es bis dahin waren (sie selbst zählt mit)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotifyDavor {
    pub grund: SpotifyGrund,
    pub was: SpotifyWas,
    pub von: SpotifyVon,
    /// Seite der Liste; 0: keine Liste
    pub seite: u32,
    pub in_30_s: u32,
    pub in_5_min: u32,
    pub in_60_min: u32,
    pub in_24_h: u32,
    /// So viele verschiedene Künstler in der letzten Stunde
    pub kuenstler_60_min: u32,
}

/// Was nicht klappte: keine Verbindung, zu langsam, Fehler-Status, unverständliche Antwort
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DienstFehlerArt {
    KeinNetz,
    Zeit,
    Status,
    Antwort,
}

/// Wo in der Eltern-App ein Programmfehler war (`Server`: in der Box)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stelle {
    Server,
    App,
    Suche,
    Mehr,
    Https,
    Icons,
    Bibliothek,
    Sonstige,
}

/// Gerät: Anzeige, WLAN-Empfänger, Meldungen des Kernels (geraet.rs); bei Änderung und einmal am Tag
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Geraet {
    /// Bildmodus, wie er wirklich läuft
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breite: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hoehe: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hz: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takt_khz: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zeichnet: Option<Zeichnet>,
    /// Helligkeit und größter Wert (Stufen des Displays)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licht: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licht_max: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<Overlay>,
    /// `display_auto_detect` in der config.txt
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_erkennung: Option<bool>,
    /// Meldungen des Kernels seit dem Hochfahren (nur die Anzahl)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dsi_fehler: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grafik_fehler: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usb_getrennt: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware_fehlt: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub karte_fehler: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub funk_gesperrt: Option<bool>,
    /// Anzahl der WLAN-Empfänger; Bauart und Anschluss des benutzten
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wlan_empfaenger: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wlan_treiber: Option<Empfaenger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wlan_anschluss: Option<Anschluss>,
    /// So oft hat das WLAN die Anmeldung abgelehnt bzw. getrennt (seit dem Hochfahren)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wlan_abgelehnt: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wlan_abbrueche: Option<u32>,
    /// So oft hat das System die ZePoBox neu gestartet
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dienst_neustarts: Option<u32>,
}

/// Was passiert ist (Flugschreiber)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "e", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Ereignis {
    // ----- Programm -----
    AppStart {
        vorher: Vorher,
        /// Nach „unsauber“: Wurde auch das System neu hochgefahren (Strom weg)? Nein: Nur das Programm war weg
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hochgefahren: Option<bool>,
    },
    AppEnde { grund: Grund },
    /// Einmal nach dem Hochfahren das erste Lied, das läuft. `nach_tipp`: so lange nach dem letzten Antippen am Display
    /// (fehlt: ohne Antippen, z. B. vom Handy aus gestartet); seit Format 19
    ErstesLied {
        seit_start: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nach_tipp: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quelle: Option<Quelle>,
    },
    /// Einmal nach dem Hochfahren: wann das System vor der ZePoBox was fertig hatte, in Millisekunden seit dem Start des
    /// Kernels; seit Format 19
    VorDemProgramm {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        initrd: Option<u64>,
        /// Der Kernel ist fertig, die Dienste beginnen
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kern: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        netzwerk: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        online: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nutzer: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dienst: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cloud: Option<u64>,
    },
    /// Einmal nach dem Hochfahren: wann was so weit war, in Millisekunden seit dem Einschalten des Systems (seit Format 14;
    /// was fehlt, war nach zwei Minuten noch nicht so weit)
    StartZeiten {
        programm: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fenster: Option<u64>,
        /// Das erste Bild mit der Startseite
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bild: Option<u64>,
        /// Die Lautstärke stimmt, Ton darf kommen
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ton: Option<u64>,
        /// Soloist ist angemeldet
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spotify: Option<u64>,
        /// Alles zusammen: voll nutzbar
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alles: Option<u64>,
        /// Das Programm Soloist ist gestartet (seit Format 19)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        soloist_start: Option<u64>,
        /// Soloist ist geladen: Die Box ist mit ihm verbunden (seit Format 19)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        soloist_da: Option<u64>,
    },
    Panik {
        /// Stelle im Quellcode, z. B. "src/soloist.rs" (Code außerhalb: "extern")
        datei: String, // geprüft: nur "src/….rs" oder "extern" (siehe panik_datei)
        zeile: u32,
    },
    UiHaengt {
        ms: u64,
        /// Längste einzelne Arbeit in dieser Zeit und ihre Dauer (fehlt: keine; dann hing das Zeichnen oder das System)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bei: Option<UiArbeit>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bei_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stelle: Option<UiStelle>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        faden: Option<UiFaden>,
        /// So oft musste die Oberfläche dabei Speicherseiten von der Karte nachladen
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nachgeladen: Option<u64>,
        /// So lange kam dabei auch der Wächter nicht dran (dann stand das ganze System)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        system_ms: Option<u64>,
    },
    /// Die Oberfläche steht seit 10 s und steht noch (seit Format 8). Lebt sie wieder, folgt `UiHaengt` mit der Dauer
    UiSteht {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stelle: Option<UiStelle>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        faden: Option<UiFaden>,
    },
    /// Der Kern (Bedienung, Wiedergabe, Taster) gibt seit 15 s kein Lebenszeichen (seit Format 8)
    KernSteht,
    /// Der Kern lebt wieder, nach so langer Zeit (seit Format 8)
    KernHaengt { ms: u64 },
    /// Der Lauf davor endete, während etwas stand (seit Format 8)
    ImStillstandAus { was: Stillstand },
    SdFehler { datei: DateiArt },
    /// Die Karte brauchte für ein Schreiben so lange (ab 500 ms, höchstens 3 je Stunde; seit Format 19)
    LangsamGeschrieben { datei: DateiArt, ms: u64 },

    // ----- Bedienung und Wiedergabe -----
    WiedergabeAngefordert { quelle: Quelle },
    /// Die gleiche Kachel dreimal in kurzer Zeit: Hinweis auf „es passiert nichts“
    MehrfachGetippt { quelle: Quelle },
    /// Am Display ging etwas nicht, und die Box hat es gesagt: wo und warum, nie was (seit Format 11)
    Absage { wo: AbsageWo, grund: AbsageGrund },
    /// Ein Eintrag kam als „vom Kind“ auf die Startseite: auf welchem Weg und wie gerade getippt wurde, nie welcher
    /// (seit Format 12). Ohne Tippen am Display (Wunsch, Backup) fehlen die Angaben zu den Tipps
    VomKind {
        weg: KindWeg,
        quelle: Quelle,
        /// 1 Hörspiele, 2 Musik, 3 Radio & Podcasts
        rubrik: u8,
        /// Seit dem Wechsel auf die Seite, auf der getippt wurde
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seite_ms: Option<u64>,
        /// Seit dem Tipp davor
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tipp_ms: Option<u64>,
        /// Tipps in den letzten 10 s, mit diesem (Tasten der Tastatur zählen nicht)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tipps: Option<u32>,
        /// In den letzten 10 s hat eine Berührung das dunkle Display geweckt
        #[serde(default, skip_serializing_if = "Option::is_none")]
        war_dunkel: Option<bool>,
    },
    /// Ein Eintrag kam auf die Startseite oder verschwand, auf welchem Weg auch immer (seit Format 12)
    Startseite {
        ausloeser: Ausloeser,
        /// Nein: verschwunden
        dazu: bool,
        quelle: Quelle,
        rubrik: u8,
        vom_kind: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alter: Option<Alter>,
        /// War schon einmal da und wurde entfernt (fehlt: unbekannt; nein: nicht, seit die Box mitschreibt)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schon_einmal: Option<bool>,
        /// Erster Programmstart nach einem Update
        nach_update: bool,
    },
    /// Dasselbe für viele Einträge auf einmal, nur als Anzahl (seit Format 12)
    StartseiteViele { ausloeser: Ausloeser, dazu: u32, entfernt: u32, vom_kind: u32, wieder_da: u32, nach_update: bool },
    /// Mitten im Titel war es still, danach ging es weiter oder jemand hat eingegriffen (seit Format 11)
    Stockung {
        quelle: Quelle,
        ms: u64,
        /// Die Bedienung davor und wie viele Sekunden vor der Stille (keine in den letzten 10 Minuten: fehlt)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bedient: Option<Grund>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        davor_s: Option<u64>,
        /// Gleichzeitig war das WLAN oder das Internet weg
        ohne_netz: bool,
        /// Gleichzeitig hat der Ton den Ausgang gewechselt
        ausgang_neu: bool,
        /// Es spielte wieder (sonst hat jemand eingegriffen)
        weiter: bool,
    },
    WiedergabeLaeuft { quelle: Quelle, ms: u64 },
    WiedergabeEnde { quelle: Quelle, grund: Grund },
    WiedergabeFehler { quelle: Quelle, muster: Muster },
    StreamPuffert { ms: u64 },

    // ----- Spotify (Soloist) -----
    SoloistStart,
    SoloistWsAdresse { ms: u64 },
    SoloistKeineWsAdresse,
    SoloistWsVerbunden,
    SoloistWsGetrennt { wie: WsEnde },
    SoloistAnmeldung { angemeldet: bool },
    SoloistEnde {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signal: Option<i32>,
        laufzeit_s: u64,
    },
    SoloistNeustart { grund: Neustart },
    SoloistLaden { ergebnis: Laden },
    SoloistAbgelaufen,
    /// Beim Einschalten lag ein neuer Stand bereit: übernommen, oder verworfen, weil er nicht lief (seit Format 16)
    SoloistGewechselt { gut: bool },
    /// Der neue Stand lief nicht: wieder der alte (seit Format 19)
    SoloistZurueck { grund: Rueckweg },
    /// Der neue Stand hat die Probe bestanden: angemeldet, und ein Lied lief (seit Format 19)
    SoloistBestanden,
    /// Das Internet fehlt: Soloist wartet mit dem Start, oder er ist deshalb abgemeldet (seit Format 19)
    SoloistOhneInternet,
    /// Wie es danach mit der Anmeldung ging. `blind`: gestartet, obwohl das Internet zu fehlen schien (seit Format 19)
    SoloistWiederDa {
        wie: AnmeldungWie,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        blind: bool,
    },
    SoloistKeinSchluessel,
    SoloistAnderesGeraet,
    SoloistKeineAntwort { versuch: u8 },
    /// Spotify hielt an: gemeldeter Status, beim letzten Titel, höchstens 5 s vor dem Ende des Titels
    SoloistStopp { status: SoloistStatus, letzter_titel: bool, am_ende: bool },
    SoloistWeiterhoerenHing,
    /// 14 s nach „play“ ist noch nichts zu hören: Was hat Soloist seither gemeldet?
    SoloistStartHaengt {
        status: SoloistStatus,
        /// Ein Titelwechsel kam (darauf wartet das Weiterhören)
        titel_gewechselt: bool,
        /// Die Box wartet stumm auf Titel und Stelle zum Weiterhören
        vorspulen: bool,
        /// So viele Titel fehlen dabei noch
        titel_offen: u32,
    },
    SoloistHaengt { wie: Haengt },
    /// Zu einem anderen Titel vorgespult: die Weite nur in drei Klassen, und wie lange es bis zum Ton dauerte (seit Format 15).
    /// Nur, was jemand ausgelöst hat: Was die Box von selbst neu lädt, zählt nicht
    SoloistSprung {
        weg: SprungWeg,
        weite: SprungWeite,
        ms: u64,
        /// Der Sprung kam nicht an, und die Playlist begann dafür neu (seit Format 16; fehlt sonst, damit Zeilen aus Format 15
        /// lesbar bleiben)
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        neustart: bool,
    },
    /// Ein Sprung ist zu Ende (seit Format 18): zu welcher Nummer, bei welcher die Box nach eigenem Zählen ist (fehlt: unbekannt), und
    /// wie viele vorige und kommende Titel Soloist dort nennt. Zeigt, ob er die Liste kürzt. Nie Titel oder Adressen
    SoloistSprungEnde {
        ziel: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gezaehlt: Option<u32>,
        davor: u32,
        danach: u32,
        ende: SprungEnde,
    },
    /// Eine lange fremde Playlist lief (seit Format 16): Nennen Soloist und die öffentliche Seite je Lied eine Kennung (fehlt: nicht
    /// gesehen), und an wie vielen Plätzen widersprachen sich die Namen? Nie Titel, Adressen oder Kennungen
    TitelListe {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        soloist: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seite: Option<bool>,
        widersprueche: u32,
    },
    /// Meldung von Soloist oder mpv: bekannt (muster) oder als Abdruck (nur Wörter aus der Wortliste)
    Meldung {
        von: Herkunft,
        muster: Muster,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        abdruck: Option<String>, // geprüft: nur Wörter aus muster::WORTLISTE, "#" und "‹›"
    },

    // ----- mpv -----
    MpvStart,
    MpvBereit,
    MpvEnde {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signal: Option<i32>,
    },

    // ----- Netz und System -----
    WlanWeg,
    WlanDa { signal: Option<SignalStufe> },
    InternetWeg,
    InternetDa,
    Unterspannung,
    Drosselung,
    SpeicherKnapp { frei_mb: u32 },
    OomKill { anzahl: u32 },
    Ausgang { ausgang: Ausgang },
    /// Die Lautstärke am Ausgang war mehrmals hintereinander nicht zu lesen, während Ton lief: Der Hörschutz konnte
    /// nicht nachsehen (seit Format 8)
    LautstaerkeUnlesbar,
    /// Nach dem Start war der Ausgang lauter als eingestellt oder nicht rechtzeitig zu lesen (seit Format 12)
    StartZuLaut {
        /// Wie viel zu laut, nur grob: Sonst ließe sich die eingestellte Lautstärke errechnen (fehlt: nie zu laut gelesen)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mehr: Option<ZuLaut>,
        /// Vom Start, bis es stimmte (ab 60 000: Es stimmte da immer noch nicht)
        ms: u64,
        /// Der Ton war da schon frei; sonst hat die Box ihn so lange zurückgehalten
        hoerbar: bool,
    },
    /// Die Box zeigte „spielt“, aber der Abspieler stand auf 0. Sie hat ihn selbst wieder aufgedreht (seit Format 13)
    AbspielerStumm { wo: StummWo },
    /// Spotify spielt etwas, das am Handy gestartet wurde (seit Format 14). `adresse`: Soloist nennt, was es ist; `eintrag`:
    /// Es gehört zu einem Eintrag der Box
    VomHandy { adresse: bool, eintrag: bool },
    /// Suche nach Kopfhörern, nur Anzahlen (seit Format 14)
    BtSuche {
        /// Die Suche ließ sich nicht starten
        gescheitert: bool,
        /// Nicht gekoppelte Geräte in der Nähe, davon aussortiert (kein Ton), davon gezeigt, aber ohne Namen
        gesamt: u32,
        kein_ton: u32,
        ohne_namen: u32,
        /// Das zuletzt entfernte Gerät (fehlt: Seit dem Start wurde keines entfernt)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entferntes: Option<Wiedergefunden>,
    },
    /// Bluetooth ließ sich nicht einschalten (seit Format 17)
    BtEinschalten {
        grund: BtGrund,
        /// Seit dem Start war der Strom einmal zu schwach (fehlt: nicht zu messen)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unterspannung: Option<bool>,
    },
    WlanVerbinden { ergebnis: WlanErgebnis, ms: u64 },
    Wps { ergebnis: WpsErgebnis },
    /// Der WLAN-Wächter hat neu verbunden (der Router antwortete nicht mehr)
    WlanWaechter { geholfen: bool },
    /// Das Betriebssystem wurde aktualisiert
    SystemUpdate { geklappt: bool },
    /// Wie alt der Stand des Betriebssystems ist, wie der letzte Lauf ausging und wie viele heikle Pakete warten, alles
    /// nur in Stufen (seit Format 19; einmal je Start und nach jedem Lauf)
    SystemStand {
        alter: SystemAlter,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ergebnis: Option<SystemErgebnis>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wartend: Option<SystemWartend>,
    },
    /// Ein Dienst im Internet antwortete nicht wie erwartet
    DienstFehler {
        dienst: Dienst,
        was: DienstFehlerArt,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<u16>,
    },
    /// Spotify nimmt so lange keine Anfragen an. `davor`: die Anfragen der 24 Stunden vorher (seit Format 7)
    /// `genau`: Auslöser, Grund und Tempo (seit Format 9)
    SpotifyBremst {
        minuten: u64,
        davor: Vec<SpotifyAnfragen>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        genau: Option<SpotifyDavor>,
    },
    /// Die erste Anfrage nach einer Pause. `abgewiesen`: So oft kam ein Kind am Display deswegen nicht weiter (seit Format 9)
    SpotifyPauseEnde { abgewiesen: u32 },
    /// Die Anfragen an Spotify vom vorigen Tag, einmal je Tag (seit Format 19)
    SpotifyTag { zahl: Vec<SpotifyAnfragen> },
    /// Während ein Bereich ruht, hat Spotify eine Anfrage aus einem anderen beantwortet: Die Kontingente sind getrennt
    /// (einmal je Pause; seit Format 10)
    SpotifyTrotzPause { ruht: SpotifyBereich, geht: SpotifyBereich },
    /// Der Ton einer Ansage ließ sich nicht abspielen
    AnsageStumm,
    /// Angetippt war ein bestimmtes Lied, 5 s nach dem Ankommen lief ein anderes (fehlt: kein Sprung). Nie Titel (seit Format 19)
    LiedFalsch {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weite: Option<SprungWeite>,
    },
    /// Die Box zeigte etwas anderes, als lief: eine andere Liste, oder (`liste: false`) die markierte Zeile passte nicht
    AnzeigeAnders { liste: bool },
    /// Programmfehler in der Eltern-App (Datei und Zeile)
    SeiteFehler {
        stelle: Stelle,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zeile: Option<u32>,
    },

    // ----- Selbstheilung -----
    Heilung { fuer: Befund, massnahme: Massnahme },
    HeilungErgebnis { fuer: Befund, massnahme: Massnahme, geholfen: bool, ms: u64 },
    UpdateGestartet,
    UpdateErgebnis { ergebnis: UpdateErgebnis },

    // ----- Eltern -----
    /// Die Eltern melden ein akutes Problem und senden die Diagnose einmal sofort
    ProblemGemeldet { bereich: Bereich },

    // ----- Poweruser-Modus (nur die Box des Entwicklers) -----
    /// Ein Test beginnt; was bis zum Ergebnis passiert, gehört dazu
    TestStart { test: Test },
    Test {
        test: Test,
        ergebnis: TestErgebnis,
        /// Zeile in src/poweruser/pruefungen.rs, an der es nicht stimmte
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zeile: Option<u32>,
        ms: u64,
    },
    /// Ein Schritt von `titel_lang`: was Soloist nannte (src/poweruser/messung.rs). Alle Nummern ab 1, nur Zahlen und ja/nein
    SoloistMisst {
        schritt: MessSchritt,
        /// Zu diesem Lied (bei der Auswahl: der wievielte Kandidat)
        ziel: u32,
        /// Zeile in src/poweruser/pruefungen.rs, an der der Schritt nicht stimmte
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zeile: Option<u32>,
        /// Später zu hören als die geschätzte Grenze (für sich allein kein falsches Lied)
        #[serde(default)]
        zu_spaet: bool,
        /// Der Schritt lief nicht zu Ende: Seine Zahlen sagen nichts über das Lied
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offen: Option<MessOffen>,
        /// Welches Lied wirklich läuft, laut der Reihenfolge der Playlist (None: unbekannt)
        laeuft: Option<u32>,
        richtig: Option<bool>,
        /// Welche Nummer die Box anzeigt
        box_nummer: u32,
        hinweis: bool,
        /// Vom Tippen bis zum Ton; beim Start, bis die Box „spielt“ meldet (None: nicht gemessen)
        ms: Option<u64>,
        /// So oft meldete Soloist ein neues Lied
        wechsel: u32,
        /// Die längste erfragte Antwort zum laufenden Lied: vorige und kommende
        davor: Option<u32>,
        danach: Option<u32>,
        /// So viele der vorigen, vom laufenden an, stehen wie in der Playlist und wie gehört
        wie_liste: Option<u32>,
        wie_gehoert: Option<u32>,
        /// Einträge, die nicht aus der Playlist kommen, und solche ohne Namen
        andere: Option<u32>,
        ohne_namen: Option<u32>,
        davor_max: u32,
        danach_max: u32,
        /// Antworten auf eine Frage der Box, und ungefragte (davon die meisten vorigen)
        erfragt: u32,
        ungefragt: u32,
        ungefragt_davor: u32,
        /// (vorige, kommende) je erfragter Antwort: die ersten drei und die letzten sechs
        folge: Vec<(u32, u32)>,
    },
    /// Kam am digitalen Ausgang wirklich Ton? (src/poweruser/hoeren.rs; ob der Lautsprecher tönt, weiß die Box nicht)
    TestTon {
        schritt: TonSchritt,
        ergebnis: TonErgebnis,
        /// Lautester gemessener Pegel (dBFS)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pegel_db: Option<i8>,
        /// Vom Tippen bis zum Ton
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bis_ton_ms: Option<u64>,
    },
    /// Eine Runde ist fertig. `saat`: Mit ihr tippt „toben“ noch einmal genauso
    TestRunde { runde: u32, ok: u32, fehler: u32, wackelig: u32, uebersprungen: u32, saat: u32 },
}

impl Ereignis {
    /// Name wie in der Datei (für Auswertung und Anzeige)
    pub fn name(&self) -> String {
        serde_json::to_value(self).ok().and_then(|v| v["e"].as_str().map(str::to_string)).unwrap_or_default()
    }
}

/// Was die Box im Poweruser-Modus an sich selbst testet (src/poweruser/pruefungen.rs)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Test {
    // mit dem Finger am Display
    Reiter,
    KachelOeffnen,
    PlayerKnoepfe,
    Weiterhoeren,
    /// Titel aus der Liste antippen: richtiger Titel, bald zu hören
    TitelListe,
    /// Die Titelliste bleibt in der Reihenfolge des Albums
    TitelReihenfolge,
    /// Lange Playlists: weit springen, zurück, schnell hintereinander, Weiterhören und Zufall
    TitelLang,
    /// Etwas anderes antippen, während Spotify noch stumm vorspult
    Vorspulen,
    SucheTippen,
    Einstellungen,
    ElternCode,
    Toben,
    // Wiedergabe, bedient von der Eltern-App
    /// Lässt sich der Ton am Ausgang hier überhaupt messen?
    TonMessbar,
    /// Nach Pause und Stopp wieder zu hören, in jeder Reihenfolge der Quellen
    Aufwachen,
    PodcastSpielt,
    ArdSpielt,
    RadioSpielt,
    SpotifySpielt,
    PauseWeiter,
    Lautstaerke,
    TitelWechsel,
    Stopp,
    SchnellerWechsel,
    BeideZugleich,
    Dauerlauf,
    // Eltern-App
    SeitenLesen,
    OhneAnmeldung,
    OhneSchutz,
    FalscheEingaben,
    EinstellungenSpeichern,
    BibliothekAendern,
    BibliothekKonflikt,
    Folgen,
    Schlaftimer,
    RuheSofort,
    Durchsage,
    Backup,
    DisplayBild,
    // Dienste im Internet
    SuchePodcast,
    SucheArd,
    SucheRadio,
    SucheSpotify,
    /// Freigegebener Künstler: Am Display stehen alle seine Alben, auch Singles und EPs
    KuenstlerAlben,
    // Box
    Speicher,
    Neustart,
    /// Gleich nach dem Hochfahren der ganzen Box
    NachHochfahren,
}

/// Warum ein Schritt von `titel_lang` nicht zu Ende lief
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessOffen {
    /// Der ganze Test dauerte zu lange: gar nicht erst begonnen
    Ausgelassen,
    /// Mittendrin: Ein Mensch hat die Box angefasst, oder die Zeit war um
    Unterbrochen,
}

/// Schritte von `titel_lang`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessSchritt {
    /// Playlist aus dem Befehl, aus der Suche oder aus der festen Liste: Nennt Soloist genug kommende?
    AuswahlBefehl,
    AuswahlSuche,
    AuswahlFest,
    /// Die Liste mit rund 40 Liedern
    AuswahlKurz,
    Sprung,
    /// Zwei Lieder schnell hintereinander
    Doppelt,
    AusPause,
    Weiterhoeren,
    /// Springen und gleich zur Startseite: Was sagt der kleine Player oben?
    KleinerPlayer,
    /// Zwölfmal schnell „Weiter“
    Weiterdruecken,
    ZufallAn,
    ZufallTitel,
    ZufallAus,
    /// Ein Lied wählen, nachdem „Zufall“ wieder aus ist
    NachZufall,
    KurzeListe,
    /// Dieselbe Playlist noch einmal von vorn
    Neustart,
}

/// Wobei der Ton gemessen wurde
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TonSchritt {
    Spielt,
    /// Titel aus der Liste
    Titel1,
    Titel3,
    TitelHinten,
    Titel2,
    TitelNochmal,
    TitelAusPause,
    /// Lange Playlists (`titel_lang`)
    LangVor,
    LangZurueck,
    LangDoppelt,
    LangAusPause,
    LangWeiterhoeren,
    LangZufall,
    /// Beim stummen Vorspulen etwas anderes gewählt
    StattTitel,
    StattWeiterhoeren,
    NachPause,
    NachStopp,
    NachHochfahren,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TonErgebnis {
    Hoerbar,
    /// Es kommt nur Stille
    Still,
    AusgangStumm,
    /// PipeWire hat kein echtes Tongerät und verschluckt alles
    AusgangErsatz,
    /// Das Tongerät läuft nicht oder bewegt sich nicht
    GeraetSteht,
    /// Das Messen selbst ging nicht
    NichtGemessen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestErgebnis {
    Ok,
    Fehler,
    /// Beim ersten Mal nicht, beim zweiten doch
    Wackelig,
    /// Ging nicht zu prüfen (kein Internet, kein Spotify)
    Uebersprungen,
    /// Das Programm endete mitten im Test
    Abgebrochen,
}

/// Wie viel lauter als eingestellt
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZuLaut {
    /// Bis 10 Prozentpunkte
    Etwas,
    /// Bis 25
    Deutlich,
    Viel,
}

impl ZuLaut {
    pub fn aus(prozentpunkte: u8) -> ZuLaut {
        match prozentpunkte {
            0..=10 => ZuLaut::Etwas,
            11..=25 => ZuLaut::Deutlich,
            _ => ZuLaut::Viel,
        }
    }
}

/// Wer Bibliothek oder Abos geändert hat
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ausloeser {
    Display,
    ElternApp,
    /// Wunsch, von den Eltern freigegeben
    Wunsch,
    /// Abgleich mit Spotify
    Abgleich,
    Backup,
    /// Eine Sicherungskopie ersetzt die beschädigte Datei
    Kopie,
    MupiboxImport,
    /// „Zurücksetzen“, auch die Beispiele einer neuen Box
    Zuruecksetzen,
    /// Die Box schreibt zum ersten Mal mit
    ErsteAufnahme,
    Unbekannt,
}

impl Ausloeser {
    /// Gehört in der Auswertung nach oben (`wieder`: war entfernt und ist wieder da)
    pub fn ungeklaert(self, wieder: bool) -> bool {
        matches!(self, Ausloeser::Unbekannt | Ausloeser::Kopie) || (wieder && self == Ausloeser::Abgleich)
    }
}

/// Wann das Kind einen Eintrag geholt hat, laut gespeichertem Datum
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alter {
    Heute,
    /// 1 bis 7 Tage
    Woche,
    Aelter,
    /// Kein Datum, oder die Uhr der Box ging noch falsch
    Unklar,
}

/// Wie ein Eintrag „vom Kind“ auf die Startseite kam
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindWeg {
    /// Freigegebenes, am Display geholt
    Vorrat,
    /// Podcast oder Radio für Kinder, am Display geholt
    KinderAngebot,
    /// Am Display neu angelegt
    EigenePlaylist,
    /// Wunsch, von den Eltern freigegeben
    Wunsch,
    /// Mit einem Backup oder den Kacheln einer MuPiBox gekommen
    Backup,
}

/// Was das Kind am Display gerade wollte
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbsageWo {
    Suche,
    /// Künstler in der Suche öffnen
    SucheKuenstler,
    /// Titel eines Treffers ansehen oder einen auswählen
    SucheTitel,
    /// Wünschen, hinzufügen, in eine Playlist legen
    Wunsch,
    /// Künstler-Kachel öffnen
    Alben,
    /// Podcast oder Sendung öffnen
    Folgen,
    Abspielen,
    /// Weiterblättern: Der Rest der Liste kommt nicht
    Nachladen,
    /// Titel einer Playlist verschieben: springt zurück
    Sortieren,
    /// „Hören mit“
    Kopfhoerer,
    Ausschalten,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbsageGrund {
    SpotifyPause,
    SpotifyStartet,
    SpotifyGehtNicht,
    /// Mit keinem Konto verbunden
    KeinKonto,
    NichtEingerichtet,
    /// Die Box liest die Alben noch
    NochNichtDa,
    /// Keine oder eine falsche Antwort, Datei nicht gespeichert, Abspielen misslungen
    GingNicht,
    /// Geladen, aber es gibt nichts
    Leer,
    /// Getippt, während es noch lädt
    LaedtNoch,
    /// Während eines Updates schaltet die Box nicht aus
    Update,
    /// Nachgesehen, weil nichts kam: Das Internet fehlt
    KeinInternet,
    // was die Eltern so wollen
    Spielzeit,
    Grenze,
    NichtFuerKinder,
}

impl AbsageGrund {
    /// Eine Regel der Eltern: kein Fehler
    pub fn gewollt(self) -> bool {
        matches!(self, AbsageGrund::Spielzeit | AbsageGrund::Grenze | AbsageGrund::NichtFuerKinder)
    }

    /// Zählt, wenn es sich wiederholt, als Befund (nichts gefunden, Ungeduld und Warten aufs Update nicht: Das ist richtig so)
    pub fn zaehlt(self, wo: AbsageWo) -> bool {
        !self.gewollt() && !matches!(self, AbsageGrund::LaedtNoch | AbsageGrund::Update) && !(self == AbsageGrund::Leer && wo == AbsageWo::Suche)
    }
}

/// Erkannte Fehlerbilder
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Befund {
    StoppUnerwartet,
    /// Ein anderes Lied als angetippt
    LiedFalsch,
    /// Die Box zeigt etwas anderes, als läuft
    AnzeigeAnders,
    StartOhneTon,
    WiedergabeFehler,
    TonStumm,
    SpotifyStartetNicht,
    SpotifyAbsturz,
    SpotifyWsAbbruch,
    SpotifyNichtAngemeldet,
    SpotifyBefehlOhneAntwort,
    SpotifyAbgelaufen,
    SpotifyErneuernFehler,
    SpotifyWeiterhoerenHing,
    SpotifyHaengt,
    MpvAbsturz,
    Panik,
    UnsauberBeendet,
    UiHaengt,
    KernHaengt,
    SdFehler,
    AnzeigeFehler,
    WlanVerbindenFehler,
    DienstGestoert,
    AnsageStumm,
    SeiteFehler,
    UpdateFehler,
    /// Ein Kind kam am Display mehrmals aus demselben Grund nicht weiter
    KindKommtNichtWeiter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Ursache {
    Speicher,
    KeinInternet,
    WlanWeg,
    WlanSchwach,
    Unterspannung,
    Hitze,
    Abgelaufen,
    Schluessel,
    NichtGekoppelt,
    AnderesGeraet,
    SoloistFehler,
    SoloistHaengt,
    StreamFehler,
    TonAusgang,
    SdKarte,
    Programmfehler,
    FalschesPasswort,
    NichtGefunden,
    KeinEmpfaenger,
    Gegenstelle,
    AnzeigeTreiber,
    /// Ausgegangen, ohne herunterzufahren (Stecker, Akku)
    StromWeg,
    /// Spotify verlangt eine Pause
    SpotifyPause,
    Unklar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sicher {
    Hoch,
    Mittel,
    Unklar,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BefundZeile {
    pub b: Befund,
    pub ursache: Ursache,
    pub sicher: Sicher,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quelle: Option<Quelle>,
    /// Die Ereignisse davor beginnen bei dieser Zeit (für die Auswertung)
    pub vorher_ab_t: u64,
    pub zustand: Zustand,
}

/// Umstände (alle 10 s gemessen, in Stufen gerundet)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Zustand {
    pub netz: Netz,
    pub system: System,
    pub ton: Ton,
    pub spotify: SpotifyZustand,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wiedergabe: Option<Quelle>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Netz {
    pub wlan: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<SignalStufe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub internet: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct System {
    /// in 5-°C-Stufen
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<u32>,
    /// in 25-MB-Stufen
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_frei_mb: Option<u32>,
    /// Last der letzten Minute × 10, auf 5 gerundet
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last10: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unterspannung: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unterspannung_seit_start: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gedrosselt: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ton {
    pub ausgang: Ausgang,
    /// Das Tongerät spielt gerade (fehlt: nicht feststellbar, z. B. bei Bluetooth)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub laeuft: Option<bool>,
}

impl Default for Ton {
    fn default() -> Self {
        Ton { ausgang: Ausgang::Lautsprecher, laeuft: None }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SpotifyZustand {
    pub zustand: SpotifyZ,
    /// Soloist läuft seit (Stufen: 0, 60, 600, 3600 s)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub laeuft_seit_s: Option<u64>,
}

/// Tagessummen, die nicht als einzelne Zeilen stehen
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Zaehler {
    /// Ereignisse, die wegen der Größengrenze nicht gespeichert wurden
    pub verworfen: u32,
    /// Gleiche Befunde kurz hintereinander (nur einmal gespeichert)
    pub wiederholt: u32,
    /// Meldungen von Soloist/mpv, die nicht gespeichert wurden (gleich wie kurz davor)
    pub meldungen_wiederholt: u32,
    /// Kopfhörer von selbst verbinden: Versuche, verbunden, vergeblich (seit Format 11)
    #[serde(default, skip_serializing_if = "null")]
    pub bt_versucht: u32,
    #[serde(default, skip_serializing_if = "null")]
    pub bt_verbunden: u32,
    #[serde(default, skip_serializing_if = "null")]
    pub bt_vergeblich: u32,
    /// Ein Kopfhörer war verbunden, ohne dass die Box ihn gerufen hat (seit Format 17)
    #[serde(default, skip_serializing_if = "null")]
    pub bt_von_allein: u32,
    /// Bilder, die sich nicht laden ließen
    #[serde(default, skip_serializing_if = "null")]
    pub bild_fehler: u32,
    /// Angetippte Lieder, bei denen das richtige kam, und solche, bei denen es nicht zu prüfen war (seit Format 19).
    /// Sonst hieße „kein Befund“ auch „nichts geprüft“
    #[serde(default, skip_serializing_if = "null")]
    pub lied_richtig: u32,
    #[serde(default, skip_serializing_if = "null")]
    pub lied_nicht_pruefbar: u32,
}

fn null(n: &u32) -> bool {
    *n == 0
}

/// Höchst- und Tiefstwerte einer Viertelstunde (leistung.rs)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Leistung {
    /// So viele Messungen stecken darin (alle 10 s eine)
    pub messungen: u32,
    /// In dieser Zeit wurde etwas abgespielt (nur ja/nein)
    pub wiedergabe: bool,
    pub ram_gesamt_mb: u32,
    pub ram_frei_min_mb: u32,
    pub ram_frei_mittel_mb: u32,
    pub swap_gesamt_mb: u32,
    pub ausgelagert_max_mb: u32,
    /// Ausgelagert wird in gepackten Arbeitsspeicher, nicht auf die SD-Karte
    pub zram: bool,
    /// Prozessor in Prozent, alle Kerne zusammen = 100
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_mittel: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_max: Option<u32>,
    /// Last der letzten Minute × 100
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last100_max: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_max_c: Option<u32>,
    /// Verbrauch der eigenen Programme (alle 5 Minuten gemessen)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zepobox_max_mb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spotify_max_mb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mpv_max_mb: Option<u32>,
}

/// Version für den Kopf: nur 0-9a-f, sonst "entwicklung"
pub fn kopf_version(raw: &str) -> String {
    let v = raw.trim();
    if !v.is_empty() && v.len() <= 40 && v.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
        v.chars().take(7).collect()
    } else {
        "entwicklung".into()
    }
}

/// Stelle einer Panik: nur Dateien aus src/, sonst "extern"
pub fn panik_datei(file: &str) -> String {
    let f = file.replace('\\', "/");
    let ok = f.starts_with("src/")
        && f.ends_with(".rs")
        && f.len() <= 60
        && f.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '/' | '.'));
    if ok { f } else { "extern".into() }
}

/// Auf Stufen runden
pub fn stufe(v: u64, schritt: u64) -> u64 {
    (v + schritt / 2).checked_div(schritt).map_or(v, |n| n * schritt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_markierte_text_felder() {
        // Jede Zeile mit „String“ muss als geprüft markiert sein (außer in Funktionen und Tests unten)
        let quelle = include_str!("ereignis.rs");
        let typen = quelle.split("/// Version für den Kopf").next().unwrap();
        for zeile in typen.lines() {
            if zeile.contains("String") && !zeile.trim_start().starts_with("//") && !zeile.contains("fn name") && !zeile.contains("str::to_string") {
                assert!(zeile.contains("// geprüft:"), "Text-Feld ohne Prüfung: {zeile}");
            }
        }
    }

    #[test]
    fn version_und_stelle() {
        assert_eq!(kopf_version("c392d72aa\n"), "c392d72");
        assert_eq!(kopf_version("Entwicklung"), "entwicklung");
        assert_eq!(kopf_version("Lea's Box"), "entwicklung");
        assert_eq!(panik_datei("src/soloist.rs"), "src/soloist.rs");
        assert_eq!(panik_datei("src\\app\\wizard.rs"), "src/app/wizard.rs");
        assert_eq!(panik_datei("/home/runner/.cargo/registry/src/x/lib.rs"), "extern");
        assert_eq!(panik_datei("src/Hans Müller.rs"), "extern");
    }

    #[test]
    fn zeile_hin_und_zurueck() {
        let z = Zeile { lauf: 3, t: 1234, inhalt: Inhalt::Ereignis(Ereignis::SoloistEnde { code: None, signal: Some(9), laufzeit_s: 42 }) };
        let text = serde_json::to_string(&z).unwrap();
        assert_eq!(text, r#"{"lauf":3,"t":1234,"art":"ereignis","e":"SOLOIST_ENDE","signal":9,"laufzeit_s":42}"#);
        assert_eq!(serde_json::from_str::<Zeile>(&text).unwrap(), z);
        assert_eq!(Ereignis::SoloistStart.name(), "SOLOIST_START");
    }
}
