//! Alles, was in einer Diagnose-Datei stehen darf: feste Listen, Zahlen, Ja/Nein.
//!
//! **Regel:** Hier gibt es keine Text-Felder, außer den drei, die mit `// geprüft:` markiert sind (ein Test
//! achtet darauf). Kein Titel, kein Name, keine Adresse, keine Uhrzeit. Neue Felder nur mit Eintrag in
//! docs/diagnose-konzept.md.

use serde::{Deserialize, Serialize};

/// Format der Datei (steigt, wenn sich Felder ändern)
pub const FORMAT: u32 = 1;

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
    Befund(BefundZeile),
    Zaehler(Zaehler),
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

/// Wo es hakt, wenn die Eltern ein Problem melden (Auswahl auf der Eltern-Seite, kein freier Text)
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
    Keine,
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

/// Was passiert ist (Flugschreiber)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "e", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Ereignis {
    // ----- Programm -----
    AppStart { vorher: Vorher },
    AppEnde { grund: Grund },
    Panik {
        /// Stelle im Quellcode, z. B. "src/soloist.rs" (Code außerhalb: "extern")
        datei: String, // geprüft: nur "src/….rs" oder "extern" (siehe panik_datei)
        zeile: u32,
    },
    UiHaengt { ms: u64 },
    SdFehler { datei: DateiArt },

    // ----- Bedienung und Wiedergabe -----
    WiedergabeAngefordert { quelle: Quelle },
    /// Die gleiche Kachel dreimal in kurzer Zeit: Hinweis auf „es passiert nichts“
    MehrfachGetippt { quelle: Quelle },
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
    SoloistKeinSchluessel,
    SoloistAnderesGeraet,
    SoloistKeineAntwort { versuch: u8 },
    SoloistWeiterhoerenHing,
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

    // ----- Selbstheilung -----
    Heilung { fuer: Befund, massnahme: Massnahme },
    HeilungErgebnis { fuer: Befund, massnahme: Massnahme, geholfen: bool, ms: u64 },
    UpdateGestartet,

    // ----- Eltern -----
    /// Die Eltern melden ein akutes Problem und senden die Diagnose einmal sofort
    ProblemGemeldet { bereich: Bereich },
}

impl Ereignis {
    /// Name wie in der Datei (für Auswertung und Anzeige)
    pub fn name(&self) -> String {
        serde_json::to_value(self).ok().and_then(|v| v["e"].as_str().map(str::to_string)).unwrap_or_default()
    }
}

/// Erkannte Fehlerbilder
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Befund {
    StoppUnerwartet,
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
    MpvAbsturz,
    Panik,
    UnsauberBeendet,
    UiHaengt,
    SdFehler,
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
