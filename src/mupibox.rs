//! Backup einer MuPiBox lesen und schreiben (Eltern-Seite › Backup): Kacheln, Einstellungen, Spielzeit, Smart-Sync,
//! Vorrat, Wünsche, Reihenfolge des Kindes und eigene Bilder gehen in beide Richtungen.
//!
//! Das Backup der MuPiBox ist eine ZIP-Datei mit den Pfaden der Box (`etc/mupibox/mupiboxconfig.json`,
//! `…/server/config/data.json` …). Beim Einspielen nimmt die MuPiBox nur genau diese Dateien an; mehr schreibt
//! `schreiben` darum nicht hinein.
//!
//! Was die ZePoBox nicht kennt (TIDAL, NAS, MQTT, Telegram …), hebt sie auf (`mupibox-rest.json`, nur für die Box
//! lesbar): Beim Weg zurück steht es wieder im Backup. Geändert wird darin nur, was sich hier geändert hat.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::bilder;
use crate::config::{ParentSettings, SpeechConfig};
use crate::import;
use crate::media::{CATEGORIES, MediaItem, MediaList};
use crate::playtime::{GraceMode, Rules, Window};
use crate::spotify_konto::Konto;
use crate::spotify_search::Keys;
use crate::spotify_sync::{Abo, MARK, SyncSettings};
use crate::suche::Art;

const CONFIG: &str = "etc/mupibox/mupiboxconfig.json";
const SERVER: &str = "home/dietpi/.mupibox/Sonos-Kids-Controller-master/server/config/";
const COVER: &str = "home/dietpi/MuPiBox/media/cover/";
const MEDIA: &str = "home/dietpi/MuPiBox/media/";
const START: &str = "home/dietpi/MuPiBox/sysmedia/images/bootscreen-custom/";
/// Vorlage für eine MuPiBox, von der es hier noch kein Backup gab
const VORLAGE: &str = include_str!("mupibox-vorlage.json");

/// Grenzen beim Lesen: so viel darf entpackt höchstens zusammenkommen, je Textdatei, je Bild
const MAX_ALLES: u64 = 120 * 1024 * 1024;
const MAX_TEXT: u64 = 24 * 1024 * 1024;
const MAX_BILD: u64 = 10 * 1024 * 1024;
const MAX_EINTRAEGE: usize = 50_000;
const TAGE: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// Der Inhalt eines Backups der MuPiBox
#[derive(Debug, Clone, Default)]
pub struct Backup {
    pub config: Value,
    pub rows: Vec<Value>,
    pub pool: Value,
    pub wishes: Value,
    pub archive: Value,
    pub lists: Value,
    pub order: Value,
    /// Eigene Bilder: Dateiname → Inhalt
    pub covers: Vec<(String, Vec<u8>)>,
    pub startbild: Option<Vec<u8>>,
    /// So viele Musikdateien lagen im Backup (die ZePoBox spielt sie nicht)
    pub musik: usize,
}

/// Was von der MuPiBox für den Weg zurück aufgehoben wird
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rest {
    pub config: Value,
    pub rows: Vec<Value>,
    pub archive: Value,
    pub lists: Value,
    /// Name des Bildes hier → Name auf der MuPiBox
    pub covers: BTreeMap<String, String>,
}

/// Alles, was die ZePoBox aus einem Backup der MuPiBox übernimmt
#[derive(Debug, Default)]
pub struct Uebernahme {
    pub media: MediaList,
    pub settings: ParentSettings,
    pub playtime: Rules,
    pub sync: SyncSettings,
    /// Für `Suche::restore`
    pub suche: Value,
    pub keys: Option<Keys>,
    pub konto: Option<Konto>,
    pub rest: Rest,
    /// Was nicht mitkam: Grund → Anzahl
    pub ausgelassen: BTreeMap<&'static str, usize>,
    pub hinweise: Vec<String>,
}

/// Der Stand der ZePoBox für ein Backup der MuPiBox
pub struct Stand<'a> {
    pub media: &'a MediaList,
    pub settings: &'a ParentSettings,
    pub playtime: &'a Rules,
    pub sync: &'a SyncSettings,
    /// Aus `Suche::backup`
    pub suche: &'a Value,
    pub keys: Option<&'a Keys>,
    pub konto: Option<&'a Konto>,
    pub name: &'a str,
    pub mupihat: bool,
    /// Eigene Bilder (`<Name>` → Inhalt)
    pub covers: HashMap<String, Vec<u8>>,
    /// Das eigene Startbild als PNG (800 × 480) und seine Randfarbe
    pub startbild: Option<(Vec<u8>, String)>,
}

// ---------- ZIP ----------

pub fn lesen(daten: &[u8]) -> Result<Backup, String> {
    let kaputt = || "Die Datei ist kein lesbares Backup.".to_string();
    let mut zip = zip::ZipArchive::new(Cursor::new(daten)).map_err(|_| kaputt())?;
    if zip.len() > MAX_EINTRAEGE {
        return Err("Das Backup hat zu viele Dateien.".into());
    }
    let mut out = Backup::default();
    let mut alles = 0u64;
    for i in 0..zip.len() {
        let mut datei = zip.by_index(i).map_err(|_| kaputt())?;
        if datei.is_dir() {
            continue;
        }
        // (ein unlesbarer Name gehört zu keiner der Dateien, die hier gebraucht werden)
        let Ok(name) = datei.name().map(|n| n.trim_start_matches('/').to_string()) else { continue };
        // (nur bekannte Namen; geschrieben wird nie an einen Ort, den die Datei nennt)
        let text = name == CONFIG || name.strip_prefix(SERVER).is_some_and(|n| ["data.json", "search-pool.json", "wishes.json", "wishes-archive.json", "search-playlists.json", "start-order.json"].contains(&n));
        let bild = name.strip_prefix(COVER).filter(|n| bildname(n));
        let start = name.strip_prefix(START) == Some("splash.png");
        if !text && bild.is_none() && !start {
            out.musik += usize::from(name.starts_with(MEDIA) && !name.starts_with(COVER));
            continue;
        }
        let max = if text { MAX_TEXT } else { MAX_BILD };
        let mut inhalt = Vec::new();
        // (nicht der Angabe in der Datei glauben: beim Entpacken zählen)
        (&mut datei).take(max + 1).read_to_end(&mut inhalt).map_err(|_| kaputt())?;
        alles += inhalt.len() as u64;
        if inhalt.len() as u64 > max {
            if text {
                return Err("Eine Datei im Backup ist zu groß.".into());
            }
            continue;
        }
        if alles > MAX_ALLES {
            return Err("Das Backup ist zu groß. An der MuPiBox reicht das Backup der Einstellungen (ohne Musik).".into());
        }
        if let Some(n) = bild {
            out.covers.push((n.to_string(), inhalt));
        } else if start {
            out.startbild = Some(inhalt);
        } else {
            let wert: Value = serde_json::from_slice(&inhalt).map_err(|_| "Eine Datei im Backup ist beschädigt.".to_string())?;
            match name.rsplit('/').next().unwrap_or_default() {
                "mupiboxconfig.json" => out.config = wert,
                "data.json" => out.rows = wert.as_array().cloned().ok_or_else(kaputt)?,
                "search-pool.json" => out.pool = wert,
                "wishes.json" => out.wishes = wert,
                "wishes-archive.json" => out.archive = wert,
                "search-playlists.json" => out.lists = wert,
                _ => out.order = wert,
            }
        }
    }
    if !out.config.is_object() {
        return Err("Das ist kein Backup einer MuPiBox (die Einstellungen fehlen darin).".into());
    }
    Ok(out)
}

fn bildname(n: &str) -> bool {
    n.len() <= 200
        && n.rsplit_once('.').is_some_and(|(s, e)| !s.is_empty() && ["jpg", "jpeg", "png", "gif", "webp"].contains(&e.to_ascii_lowercase().as_str()))
        && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn packen(dateien: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, String> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let text = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).unix_permissions(0o644);
    let bild = text.compression_method(zip::CompressionMethod::Stored);
    for (name, inhalt) in dateien {
        let art = if name.ends_with(".json") { text } else { bild };
        zip.start_file(name, art).map_err(|e| e.to_string())?;
        zip.write_all(&inhalt).map_err(|e| e.to_string())?;
    }
    zip.finish().map(Cursor::into_inner).map_err(|e| e.to_string())
}

// ---------- Kleine Helfer ----------

/// Zahlen stehen in der MuPiBox mal als Zahl, mal als Text
fn zahl(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).filter(|n| n.is_finite())
}

fn ganz(v: &Value, von: u32, bis: u32) -> Option<u32> {
    zahl(v).map(|n| n.round().clamp(f64::from(von), f64::from(bis)) as u32)
}

fn ja(v: &Value, sonst: bool) -> bool {
    v.as_bool().unwrap_or(match v.as_str() {
        Some("true" | "1") => true,
        Some("false" | "0") => false,
        _ => sonst,
    })
}

fn wort(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_string()
}

/// Zeitpunkt (ISO) → Sekunden seit 1970
fn sekunden(v: &Value) -> u64 {
    v.as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map_or(0, |d| d.timestamp().max(0) as u64)
}

fn iso(secs: u64) -> Value {
    chrono::DateTime::from_timestamp(secs as i64, 0).map_or(Value::Null, |d| json!(d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)))
}

fn hole<'a>(v: &'a Value, pfad: &[&str]) -> &'a Value {
    pfad.iter().fold(v, |v, k| &v[*k])
}

/// Wert an einen Pfad setzen; Null nimmt den Schlüssel weg, Objekte werden zusammengeführt
fn setze(v: &mut Value, pfad: &[&str], wert: Value) {
    if !v.is_object() {
        *v = json!({});
    }
    let Some(karte) = v.as_object_mut() else { return };
    match pfad {
        [] => {}
        [k] => match (karte.get_mut(*k), wert) {
            (_, Value::Null) => drop(karte.remove(*k)),
            (Some(Value::Object(alt)), Value::Object(neu)) => alt.extend(neu),
            (_, wert) => drop(karte.insert((*k).to_string(), wert)),
        },
        [k, rest @ ..] => setze(karte.entry((*k).to_string()).or_insert_with(|| json!({})), rest, wert),
    }
}

// ---------- Einstellungen ----------

/// Ein Feld der `mupiboxconfig.json`: Pfad, von dort lesen, dorthin schreiben
struct Feld {
    pfad: &'static [&'static str],
    lies: fn(&Value, &mut ParentSettings),
    schreib: fn(&ParentSettings) -> Value,
}

macro_rules! feld {
    // Text (zuerst: „wort“ allein wäre auch ein Ausdruck)
    ([$($k:literal),+], wort, $($f:ident).+) => {
        Feld { pfad: &[$($k),+], lies: |v, s| s.$($f).+ = wort(v), schreib: |s| json!(s.$($f).+) }
    };
    ([$($k:literal),+], $lies:expr, $schreib:expr) => {
        Feld { pfad: &[$($k),+], lies: $lies, schreib: $schreib }
    };
    // Schalter mit Vorgabe
    ([$($k:literal),+], ja $sonst:literal, $($f:ident).+) => {
        Feld { pfad: &[$($k),+], lies: |v, s| s.$($f).+ = ja(v, $sonst), schreib: |s| json!(s.$($f).+) }
    };
    // ganze Zahl von–bis
    ([$($k:literal),+], zahl $von:literal $bis:literal, $($f:ident).+) => {
        Feld { pfad: &[$($k),+], lies: |v, s| if let Some(n) = ganz(v, $von, $bis) { s.$($f).+ = n as _ }, schreib: |s| json!(s.$($f).+) }
    };
    // … die in der MuPiBox als Text steht
    ([$($k:literal),+], text $von:literal $bis:literal, $($f:ident).+) => {
        Feld { pfad: &[$($k),+], lies: |v, s| if let Some(n) = ganz(v, $von, $bis) { s.$($f).+ = n as _ }, schreib: |s| json!(s.$($f).+.to_string()) }
    };
}

static FELDER: &[Feld] = &[
    feld!(["mupibox", "theme"], |v, s| if crate::themes::exists(&wort(v)) { s.theme = wort(v) }, |s| json!(s.theme)),
    // Lautstärke (beim Einschalten: ohne Angabe bleibt sie, wie sie war)
    feld!(["mupibox", "maxVolume"], |v, s| s.volume_max = ganz(v, 10, 100).unwrap_or(100) as u8, |s| json!(s.volume_max)),
    feld!(["mupibox", "startVolume"], start_lesen, start_schreiben),
    feld!(["mupibox", "startupVolume"], |v, s| if zahl(v).is_some() { start_lesen(v, s) }, start_schreiben),
    feld!(["mupibox", "btMaxVolume"], |v, s| s.volume_bt_max = ganz(v, 10, 100).map(|n| n as u8), |s| json!(s.volume_bt_max)),
    feld!(["mupibox", "loudness"], |v, s| s.loudness = if v.is_string() { wort(v) } else { "off".into() }, |s| json!(s.loudness)),
    // Zeiten
    feld!(["timeout", "idlePiShutdown"], text 0 240, idle_off_minutes),
    feld!(["timeout", "idleDisplayOff"], text 0 120, display_off_minutes),
    feld!(["timeout", "pressDelay"], text 1 5, button_hold),
    feld!(["shim", "ledPin"], text 0 27, led.pin),
    feld!(["shim", "ledBrightnessMax"], text 0 100, led.max),
    feld!(["shim", "ledBrightnessMin"], text 0 100, led.min),
    // Display
    feld!(["mupibox", "displayBrightness"], zahl 10 100, display.brightness),
    feld!(["mupibox", "nightDim", "enabled"], ja false, display.night_dim),
    feld!(["mupibox", "nightDim", "from"], |v, s| if let Some(h) = stunde(v) { s.display.night_from = h }, |s| json!(format!("{:02}:00", s.display.night_from))),
    feld!(["mupibox", "nightDim", "to"], |v, s| if let Some(h) = stunde(v) { s.display.night_to = h }, |s| json!(format!("{:02}:00", s.display.night_to))),
    feld!(["mupibox", "nightDim", "level"], zahl 10 100, display.night_brightness),
    feld!(["mupibox", "hiddenCategories"], |v, s| s.display.hidden = v.as_array().into_iter().flatten().map(wort).collect(), |s| json!(s.display.hidden)),
    feld!(["mupibox", "startCategory"], |v, s| s.display.start_category = if CATEGORIES.contains(&wort(v).as_str()) { wort(v) } else { "audiobook".into() }, |s| json!(s.display.start_category)),
    feld!(["mupibox", "spotifyStallRetry"], ja true, display.stall_retry),
    feld!(["mupibox", "themeStage"], ja true, display.stage),
    feld!(["mupibox", "themeStageAutoRead"], ja false, display.auto_read),
    feld!(["mupibox", "scrollbarStyle"], |v, s| s.display.scrollbar = if v == "full" { "full".into() } else { "standard".into() }, |s| json!(if s.display.scrollbar == "full" { "full" } else { "standard" })),
    feld!(["mupibox", "hideScrollbar"], |v, s| if ja(v, false) { s.display.scrollbar = "hide".into() }, |s| json!(s.display.scrollbar == "hide")),
    feld!(["mupibox", "headerBand"], ja true, display.header_band),
    feld!(["mupibox", "playerPanel"], ja true, display.player_panel),
    feld!(["mupibox", "resume"], zahl 1 99, display.resume_count),
    feld!(["mupibox", "listviewTimer"], |v, s| if let Some(n) = zahl(v) { s.display.list_hold = (n * 10.0).round().clamp(5.0, 50.0) as u8 }, |s| json!(f64::from(s.display.list_hold) / 10.0)),
    feld!(["mupibox", "settingsAccessTimer"], |v, s| if let Some(n) = zahl(v) { s.display.settings_hold = (n * 10.0).round().clamp(10.0, 100.0) as u8 }, |s| json!(f64::from(s.display.settings_hold) / 10.0)),
    feld!(["mupibox", "episodeResume"], ja true, display.episode_resume),
    feld!(["mupibox", "episodeResumeDays"], zahl 0 3650, display.episode_days),
    feld!(["mupibox", "newEpisodes"], ja true, display.episode_new),
    feld!(["mupibox", "newEpisodeDays"], zahl 3 14, display.episode_new_days),
    feld!(["mupibox", "episodeProgress"], ja true, display.episode_progress),
    feld!(["mupibox", "playerBack"], |v, s| s.display.player_back = if v == "stop" { "stop".into() } else { "minimize".into() }, |s| json!(s.display.player_back)),
    feld!(["mupibox", "outputPicker"], ja true, display.output_picker),
    // Startbild: die Szenen der beiden Boxen sind verschieden, „jedes Mal ein anderes“ gibt es bei beiden
    feld!(["mupibox", "bootscreen"], |_, s| s.display.start_picture = bilder::ZUFALL.into(), |_| json!("random")),
    feld!(["displayTexts", "blockedHeading"], wort, display.texts.blocked_heading),
    feld!(["displayTexts", "blockedSubheading"], wort, display.texts.blocked_sub),
    feld!(["displayTexts", "quietSubheading"], wort, display.texts.quiet_sub),
    feld!(["displayTexts", "parentsTitle"], wort, display.texts.parents_title),
    feld!(["displayTexts", "parentsHint"], wort, display.texts.parents_hint),
    feld!(["displayTexts", "parentsCountdown"], wort, display.texts.parents_countdown),
    feld!(["displayTexts", "parentsClose"], wort, display.texts.parents_close),
    // Suche am Display
    feld!(["mupibox", "displaySearch"], ja false, search.display),
    feld!(["mupibox", "appSearchPool"], ja false, search.pool),
    feld!(["mupibox", "displayWishes"], ja false, search.wishes),
    feld!(["mupibox", "displayTracks"], ja false, search.tracks),
    feld!(["mupibox", "displayPlaylists"], ja false, search.playlists),
    feld!(["mupibox", "displayPlaylistCreate"], ja false, search.playlist_create),
    feld!(["mupibox", "displayPlaylistDelete"], ja false, search.playlist_delete),
    feld!(["mupibox", "playlistsPerDay"], zahl 1 20, search.playlists_per_day),
    feld!(["mupibox", "displayPodcasts"], ja false, search.podcasts),
    feld!(["mupibox", "displayRadio"], ja false, search.radio),
    feld!(["mupibox", "displayStartSort"], ja false, search.sort_start),
    feld!(["spotify_sync", "background_request_seconds"], zahl 5 120, search.background_seconds),
    // Sprachausgabe
    feld!(["mupibox", "speech", "engine"], |v, s| s.speech.on = v != "off", |s| json!(if s.speech.on { "google" } else { "off" })),
    feld!(["mupibox", "speech", "rest", "on"], ja false, speech.rest),
    feld!(["mupibox", "speech", "rest", "minutes"], zahl 1 60, speech.rest_minutes),
    feld!(["mupibox", "speech", "bedtime", "on"], ja false, speech.bedtime),
    feld!(["mupibox", "speech", "sleepEnd", "on"], ja false, speech.sleep_end),
    feld!(["mupibox", "speech", "level"], |v, s| s.speech.level = zahl(v).map_or(100, |n| (n * 100.0).round().clamp(0.0, 100.0) as u8), |s| json!(f64::from(s.speech.level) / 100.0)),
    feld!(["mupibox", "speech", "parents", "on"], ja true, speech.parents),
    feld!(["mupibox", "speech", "parents", "gong"], ja true, speech.gong),
    feld!(["mupibox", "speech", "parents", "pause"], ja true, speech.announce_pause),
    feld!(["mupibox", "speech", "names", "music"], |v, s| s.speech.names_music = if v.is_string() { wort(v) } else { "duck".into() }, |s| json!(s.speech.names_music)),
    feld!(["mupibox", "speech", "texts", "de", "rest"], wort, speech.text_rest),
    feld!(["mupibox", "speech", "texts", "de", "bedtime"], wort, speech.text_bedtime),
    feld!(["mupibox", "speech", "texts", "de", "sleepEnd"], wort, speech.text_sleep),
    feld!(["mupibox", "speech", "templates", "de"], |v, s| s.speech.templates = v.as_array().map_or_else(|| SpeechConfig::default().templates, |l| l.iter().map(wort).collect()), |s| json!(s.speech.templates)),
];

fn start_lesen(v: &Value, s: &mut ParentSettings) {
    s.volume_fixed_start = zahl(v).is_some();
    if let Some(n) = ganz(v, 0, 100) {
        s.volume_start = n as u8;
    }
}

fn start_schreiben(s: &ParentSettings) -> Value {
    if s.volume_fixed_start { json!(s.volume_start) } else { Value::Null }
}

fn stunde(v: &Value) -> Option<u8> {
    crate::playtime::hhmm(v.as_str()?).map(|m| (m / 60) as u8)
}

/// Einstellungen einer MuPiBox, wie die ZePoBox sie versteht (was fehlt: die Vorgabe der MuPiBox)
fn einstellungen(config: &Value) -> ParentSettings {
    let mut s = ParentSettings { idle_off_minutes: 0, display_off_minutes: 10, ..ParentSettings::default() };
    for f in FELDER {
        (f.lies)(hole(config, f.pfad), &mut s);
    }
    s.clamped()
}

/// Nur was sich gegenüber dieser `config` geändert hat, hineinschreiben
fn einstellungen_schreiben(config: &mut Value, jetzt: &ParentSettings) {
    let vorher = einstellungen(config);
    for f in FELDER {
        let neu = (f.schreib)(jetzt);
        if neu != (f.schreib)(&vorher) {
            setze(config, f.pfad, neu);
        }
    }
}

// ---------- Spielzeit ----------

fn nachlauf(v: &Value) -> GraceMode {
    match v["graceMode"].as_str() {
        Some("stop") => GraceMode::Stop,
        Some("album") => GraceMode::Album,
        Some(_) => GraceMode::Track,
        // (ältere Fassungen: 0 Minuten heißt sofort)
        None => if zahl(&v["maxOverrunMinutes"]) == Some(0.0) { GraceMode::Stop } else { GraceMode::Track },
    }
}

fn spielzeit(config: &Value) -> Rules {
    let (l, q) = (&config["playtimeLimit"], &config["quietHours"]);
    let mut r = Rules::default();
    r.limit.enabled = ja(&l["enabled"], false);
    r.limit.reset_hour = ganz(&l["resetHour"], 0, 23).unwrap_or(0);
    r.limit.grace_mode = nachlauf(l);
    r.limit.grace_max_minutes = ganz(&l["graceMaxMinutes"], 1, 180).unwrap_or(15);
    r.quiet.enabled = ja(&q["enabled"], false);
    r.quiet.grace_mode = nachlauf(q);
    r.quiet.grace_max_minutes = ganz(&q["graceMaxMinutes"], 1, 180).unwrap_or(15);
    for (i, tag) in TAGE.iter().enumerate() {
        if let Some(m) = ganz(&l["limitsMinutes"][*tag], 0, 1440) {
            r.limit.minutes[i] = m;
        }
        r.quiet.schedule[i] = q["schedule"][*tag]
            .as_array()
            .into_iter()
            .flatten()
            .map(|w| Window { from: wort(&w["from"]), to: wort(&w["to"]), label: wort(&w["label"]) })
            .filter(|w| matches!((crate::playtime::hhmm(&w.from), crate::playtime::hhmm(&w.to)), (Some(a), Some(b)) if a != b))
            .take(crate::playtime::MAX_WINDOWS_PER_DAY)
            .collect();
    }
    r.checked().unwrap_or_default()
}

fn spielzeit_schreiben(config: &mut Value, jetzt: &Rules) {
    let vorher = spielzeit(config);
    if vorher.limit != jetzt.limit {
        let l = &jetzt.limit;
        let tage: Map<String, Value> = TAGE.iter().zip(l.minutes).map(|(t, m)| (t.to_string(), json!(m))).collect();
        setze(config, &["playtimeLimit"], json!({ "enabled": l.enabled, "resetHour": l.reset_hour, "graceMode": l.grace_mode, "graceMaxMinutes": l.grace_max_minutes, "limitsMinutes": tage }));
    }
    if vorher.quiet != jetzt.quiet {
        let q = &jetzt.quiet;
        let tage: Map<String, Value> = TAGE.iter().zip(&q.schedule).map(|(t, w)| (t.to_string(), json!(w))).collect();
        setze(config, &["quietHours"], json!({ "enabled": q.enabled, "graceMode": q.grace_mode, "graceMaxMinutes": q.grace_max_minutes, "schedule": tage }));
    }
}

// ---------- Smart-Sync ----------

fn abgleich(config: &Value, media: &MediaList) -> SyncSettings {
    let s = &config["spotify_sync"];
    let uris = |sync: bool| media.items.iter().filter(move |i| !sync || i.sync == MARK).filter_map(|i| match &i.source {
        crate::media::Source::Spotify { uri } => Some(uri.clone()),
        _ => None,
    });
    let abos = s["artists"].as_array().into_iter().flatten().map(|a| Abo {
        id: wort(&a["id"]),
        name: wort(&a["name"]),
        category: if a["category"].is_string() { wort(&a["category"]) } else { "audiobook".into() },
        from: ganz(&a["range_from"], 1, 9999).unwrap_or(1),
        to: ganz(&a["range_to"], 0, 9999).unwrap_or(0),
        out: a["exclude_album_ids"].as_array().into_iter().flatten().map(wort).collect(),
        singles: false,
        kid: None,
    });
    SyncSettings {
        enabled: ja(&s["enabled"], false),
        // (das vorgegebene „MuPiBox“ wird zum Namen der Box, Playlists damit gehen weiter: `clamped`)
        prefix: s["playlist_prefix"].as_str().map_or_else(|| "MuPiBox".into(), str::to_string),
        prefix_eigen: false,
        frueher: String::new(),
        gefunden_mit: Vec::new(),
        interval: ganz(&s["polling_interval_seconds"], 300, 3600).unwrap_or(900) / 60,
        playlists: s["playlist_explicit_ids"].as_array().into_iter().flatten().map(wort).collect(),
        abos: abos.collect(),
        hidden: Vec::new(),
        known: uris(true).collect(),
        // (bleibt, bis die Playlists einmal gelesen sind)
        from_playlists: uris(true).collect(),
    }
    .clamped()
}

fn abgleich_schreiben(config: &mut Value, jetzt: &SyncSettings, media: &MediaList) {
    let vorher = abgleich(config, &MediaList::default());
    let mut setz = |k: &str, wert: Value| setze(config, &["spotify_sync", k], wert);
    if vorher.enabled != jetzt.enabled {
        setz("enabled", json!(jetzt.enabled));
    }
    if vorher.prefix != jetzt.prefix && jetzt.prefix_eigen {
        setz("playlist_prefix", json!(jetzt.prefix));
    }
    if vorher.interval != jetzt.interval {
        setz("polling_interval_seconds", json!((jetzt.interval * 60).clamp(300, 3600)));
    }
    if vorher.playlists != jetzt.playlists {
        setz("playlist_explicit_ids", json!(jetzt.playlists));
    }
    // Hier gelöschte Alben kämen dort mit dem Künstler wieder: sie stehen darum bei jedem als ausgenommen
    let weg: Vec<&str> = jetzt.hidden.iter().filter_map(|u| u.strip_prefix("spotify:album:")).collect();
    if vorher.abos != jetzt.abos || !weg.is_empty() {
        let alt = config["spotify_sync"]["artists"].as_array().cloned().unwrap_or_default();
        let liste: Vec<Value> = jetzt
            .abos
            .iter()
            .map(|a| {
                let mut v = alt.iter().find(|x| x["id"] == a.id.as_str()).cloned().unwrap_or_else(|| json!({}));
                let mut out = a.out.clone();
                out.extend(weg.iter().filter(|w| !a.out.iter().any(|o| o == *w)).map(|w| w.to_string()));
                let bereich = |n: u32, leer: u32| if n == leer { Value::Null } else { json!(n) };
                for (k, w) in [
                    ("id", json!(a.id)),
                    ("name", json!(a.name)),
                    ("category", json!(a.category)),
                    ("range_from", bereich(a.from, 1)),
                    ("range_to", bereich(a.to, 0)),
                    ("exclude_album_ids", if out.is_empty() { Value::Null } else { json!(out) }),
                ] {
                    setze(&mut v, &[k], w);
                }
                v
            })
            .collect();
        setze(config, &["spotify_sync", "artists"], json!(liste));
    }
    // Einzeln angeheftete Alben: was hier nicht mehr steht, holt die MuPiBox auch nicht wieder
    if let Some(alben) = config["spotify_sync"]["explicit_albums"].as_array_mut() {
        alben.retain(|a| media.items.iter().any(|i| i.source.ident() == format!("album:{}", wort(&a["id"]))));
    }
}

// ---------- Suche am Display ----------

fn ding_lesen(v: &Value) -> Option<Map<String, Value>> {
    let art = match v["kind"].as_str()? {
        a @ ("artist" | "album" | "playlist" | "show" | "track" | "podcast") => a,
        _ => return None,
    };
    let key = if art == "podcast" { wort(&v["feedUrl"]) } else { wort(&v["spotifyId"]) };
    let mut m = Map::new();
    for (k, w) in [("art", json!(art)), ("key", json!(key)), ("name", json!(wort(&v["name"]))), ("artist", json!(wort(&v["artist"]))), ("cover", json!(wort(&v["cover"])))] {
        m.insert(k.into(), w);
    }
    let album = wort(&v["albumId"]);
    if !album.is_empty() {
        m.insert("album".into(), json!(album));
    }
    let artist = wort(&v["artistId"]);
    if !artist.is_empty() {
        m.insert("artists".into(), json!([artist]));
    }
    (!key.is_empty()).then_some(m)
}

fn ding_schreiben(v: &Value) -> Option<Map<String, Value>> {
    let art: Art = serde_json::from_value(v["art"].clone()).ok()?;
    if matches!(art, Art::Ard | Art::Radio) {
        return None;
    }
    let mut m = Map::new();
    m.insert("kind".into(), v["art"].clone());
    m.insert(if art == Art::Podcast { "feedUrl" } else { "spotifyId" }.into(), v["key"].clone());
    if art == Art::Podcast {
        m.insert("spotifyId".into(), json!(""));
    }
    for k in ["name", "artist", "cover"] {
        m.insert(k.into(), json!(wort(&v[k])));
    }
    if v["album"].is_string() {
        m.insert("albumId".into(), v["album"].clone());
    }
    if v["artists"][0].is_string() {
        m.insert("artistId".into(), v["artists"][0].clone());
    }
    Some(m)
}

fn liste(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn wuensche_lesen(v: &Value) -> Vec<Value> {
    liste(v)
        .filter_map(|w| {
            let mut m = ding_lesen(w)?;
            let stand = w["status"].as_str().filter(|s| ["open", "approved", "rejected", "revoked"].contains(s))?;
            let kategorie = w["category"].as_str().filter(|c| CATEGORIES.contains(c)).unwrap_or("audiobook");
            m.extend([("id".into(), json!(wort(&w["id"]))), ("category".into(), json!(kategorie)), ("at".into(), json!(sekunden(&w["at"]))), ("stand".into(), json!(stand)), ("decided".into(), json!(sekunden(&w["decidedAt"])))]);
            if w["target"]["id"].is_string() {
                m.insert("playlist".into(), json!({ "id": wort(&w["target"]["id"]), "name": wort(&w["target"]["name"]) }));
            }
            Some(Value::Object(m))
        })
        .collect()
}

fn wuensche_schreiben(v: &Value) -> Vec<Value> {
    liste(v)
        .filter_map(|w| {
            let mut m = ding_schreiben(w)?;
            m.extend([("id".into(), w["id"].clone()), ("category".into(), w["category"].clone()), ("at".into(), iso(w["at"].as_u64().unwrap_or(0))), ("status".into(), w["stand"].clone())]);
            if let Some(d) = w["decided"].as_u64().filter(|d| *d > 0) {
                m.insert("decidedAt".into(), iso(d));
            }
            if w["stand"] == "approved" && w["art"] != "track" {
                m.insert("pooled".into(), json!(true));
            }
            if w["playlist"].is_object() {
                m.insert("target".into(), w["playlist"].clone());
            }
            Some(Value::Object(m))
        })
        .collect()
}

/// Reihenfolge des Kindes: die MuPiBox merkt sich Kacheln ohne Künstler als `spotify:<Nummer>`, die ZePoBox als `item:<Nummer>`
fn kachel_dort(i: &MediaItem) -> Option<String> {
    let ident = i.source.ident();
    let (art, nummer) = ident.split_once(':')?;
    Some(match art {
        "podcast" => match &i.source {
            crate::media::Source::Podcast { feed } => format!("rss:{feed}"),
            _ => return None,
        },
        "ard" => format!("rss:{ident}"),
        "radio" => match &i.source {
            crate::media::Source::Radio { stream } => format!("radio:{stream}"),
            _ => return None,
        },
        _ => format!("spotify:{nummer}"),
    })
}

fn suche_lesen(b: &Backup, media: &MediaList) -> Value {
    let pool: Vec<Value> = liste(&b.pool)
        .filter_map(|p| {
            let mut m = ding_lesen(p)?;
            m.extend([("id".into(), json!(wort(&p["id"]))), ("added".into(), json!(sekunden(&p["addedAt"]))), ("own".into(), json!(ja(&p["own"], false))), ("albums_at".into(), json!(sekunden(&p["albumsAt"])))]);
            if p["albums"].is_array() {
                let alben: Vec<Value> = liste(&p["albums"]).map(|a| json!({ "id": wort(&a["id"]), "name": wort(&a["name"]), "cover": wort(&a["cover"]), "release": wort(&a["release"]) })).collect();
                m.insert("albums".into(), json!(alben));
            }
            Some(Value::Object(m))
        })
        .collect();
    let archiv = if b.archive.is_array() { &b.archive } else { &b.archive["wishes"] };
    let created: Vec<Value> = liste(&b.lists["created"]).map(|c| json!({ "id": wort(&c["id"]), "name": wort(&c["name"]), "at": sekunden(&c["at"]) })).collect();
    let mut order = Map::new();
    for (tab, keys) in b.order.as_object().into_iter().flatten().filter(|(t, _)| CATEGORIES.contains(&t.as_str())) {
        let keys: Vec<String> = liste(keys)
            .filter_map(|k| {
                let k = k.as_str()?;
                if k.starts_with("artist:") {
                    return Some(k.to_string());
                }
                media.items.iter().find(|i| kachel_dort(i).as_deref() == Some(k)).map(|i| format!("item:{}", i.id))
            })
            .collect();
        order.insert(tab.clone(), json!(keys));
    }
    json!({ "pool": pool, "wishes": wuensche_lesen(&b.wishes), "archive": wuensche_lesen(archiv), "lists": { "created": created }, "order": order })
}

fn order_schreiben(order: &Value, media: &MediaList) -> Value {
    let mut out = Map::new();
    for (tab, keys) in order.as_object().into_iter().flatten().filter(|(t, _)| CATEGORIES.contains(&t.as_str())) {
        let keys: Vec<String> = liste(keys)
            .filter_map(|k| match k.as_str()?.strip_prefix("item:") {
                Some(id) => media.item(id).and_then(kachel_dort),
                None => k.as_str().map(str::to_string),
            })
            .collect();
        out.insert(tab.clone(), json!(keys));
    }
    Value::Object(out)
}

// ---------- Kacheln ----------

/// Bild der MuPiBox (`http://<Box>/cover/<Name>`): sein Dateiname
fn cover_dort(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    let n = u.path().strip_prefix("/cover/")?.to_string();
    (bildname(&n) && ["http", "https"].contains(&u.scheme())).then_some(n)
}

fn row_ident(row: &Value) -> Option<String> {
    import::from_row(row).ok().map(|i| i.source.ident())
}

/// Einzeln angeheftete Alben des Smart-Sync (`album:<Id>`)
fn angeheftet(config: &Value) -> Vec<String> {
    liste(&config["spotify_sync"]["explicit_albums"]).map(|a| format!("album:{}", wort(&a["id"]))).collect()
}

/// Eine Zeile der `data.json` zu einem Eintrag: `alt` ist die Zeile, aus der er einmal kam;
/// `fest`: auf der MuPiBox angeheftet (dort vom Abgleich, hier den Eltern gehörend)
fn zeile(i: &MediaItem, alt: Option<&Value>, fest: bool, bild: &impl Fn(&str) -> String) -> Option<Value> {
    use crate::media::Source;
    let vorher = alt.and_then(|r| import::from_row(r).ok());
    let mut r = alt.cloned().unwrap_or_else(|| json!({}));
    let ordner = i.source.has_episodes() || i.source.show_id().is_some() || i.source.artist_id().is_some() || i.source.search_term().is_some();
    if alt.is_none() {
        let (art, feld, wert) = match &i.source {
            Source::Podcast { feed } => ("rss", "id", feed.clone()),
            Source::Ard { show } => ("rss", "id", format!("ard:{show}")),
            Source::Radio { stream } => ("radio", "id", stream.clone()),
            Source::Spotify { uri } => {
                if let Some(q) = i.source.search_term() {
                    ("spotify", "query", q)
                } else {
                    let (kind, id) = uri.strip_prefix("spotify:")?.split_once(':')?;
                    let feld = match kind {
                        "album" => "id",
                        "playlist" => "playlistid",
                        "artist" => "artistid",
                        "show" => "showid",
                        _ => return None,
                    };
                    ("spotify", feld, id.to_string())
                }
            }
        };
        setze(&mut r, &["type"], json!(art));
        setze(&mut r, &[feld], json!(wert));
    }
    // Von den Eltern geänderte Werte stehen bei abgeglichenen Einträgen in eigenen Feldern
    let mut setz = |k: &str, wert: Value| {
        let eigen = format!("{k}_override");
        let k = if r.get(&eigen).is_some_and(|v| !v.is_null()) { eigen.as_str() } else { k };
        setze(&mut r, &[k], wert);
    };
    if vorher.as_ref().is_none_or(|v| (&v.title, &v.artist) != (&i.title, &i.artist)) {
        if ordner {
            // (Sendungen, Künstler und Suchen heißen dort nach „artist“)
            setz("artist", json!(i.title));
            if alt.is_some_and(|a| a["title"].is_string()) {
                setz("title", json!(i.title));
            }
        } else {
            setz("title", json!(i.title));
            setz("artist", if i.artist.is_empty() { Value::Null } else { json!(i.artist) });
        }
    }
    if vorher.as_ref().is_none_or(|v| v.category != i.category) {
        setz("category", json!(i.category));
    }
    let cover = bild(&i.cover);
    if vorher.as_ref().map_or(!cover.is_empty(), |v| v.cover != cover) {
        setz("cover", if cover.is_empty() { Value::Null } else { json!(cover) });
    }
    let artistcover = bild(&i.options.artist_cover);
    if vorher.as_ref().map_or(!artistcover.is_empty(), |v| v.options.artist_cover != artistcover) {
        setz("artistcover", if artistcover.is_empty() { Value::Null } else { json!(artistcover) });
    }
    let (o, v) = (&i.options, vorher.as_ref().map(|v| v.options.clone()).unwrap_or_default());
    if o.sorting != v.sorting {
        setz("sorting", import::sorting_there(&o.sorting).map_or(Value::Null, |s| json!(s)));
    }
    if o.shuffle != v.shuffle {
        setz("shuffle", if o.shuffle { json!(true) } else { Value::Null });
    }
    if o.pick != v.pick {
        setz("episodePick", if o.pick.is_empty() { Value::Null } else { json!(o.pick) });
    }
    if o.offline != v.offline {
        setz("offline", if o.offline == 0 { Value::Null } else { json!(o.offline) });
    }
    if alt.is_none() || (!fest && vorher.as_ref().is_some_and(|v| v.sync != i.sync)) {
        setze(&mut r, &["source"], json!(if i.sync == MARK { "spotify-sync" } else { "manual" }));
    }
    if let Some(k) = i.kid.as_ref().filter(|_| r["kidAdded"] != true) {
        for (feld, wert) in [("kidAdded", json!(true)), ("addedAt", iso(k.at)), ("poolId", json!(k.pool)), ("own", if k.own { json!(true) } else { Value::Null })] {
            setze(&mut r, &[feld], wert);
        }
    }
    Some(r)
}

// ---------- Die beiden Richtungen ----------

/// Ein Backup der MuPiBox übersetzen. `bild` legt ein eigenes Bild ab und sagt, wie es hier heißt (`own:…`).
pub fn uebernehmen(b: Backup, bild: impl Fn(&[u8]) -> Option<String>) -> Uebernahme {
    let mut out = Uebernahme { settings: einstellungen(&b.config), playtime: spielzeit(&b.config), ..Uebernahme::default() };
    let (mut media, ausgelassen) = import::convert_rows(&b.rows);
    // Einzeln angeheftete Alben gehören hier den Eltern (sonst nähme der Abgleich sie wieder weg)
    let angeheftet = angeheftet(&b.config);
    for i in media.items.iter_mut().filter(|i| angeheftet.contains(&i.source.ident())) {
        i.sync = String::new();
    }
    // Eigene Bilder: nur die, die eine Kachel nutzt
    let mut namen: HashMap<String, String> = HashMap::new();
    let mut tausch = |feld: &mut String| {
        let Some(n) = cover_dort(feld) else { return };
        if !namen.contains_key(&n) {
            let neu = b.covers.iter().find(|(m, _)| *m == n).and_then(|(_, daten)| bild(daten)).unwrap_or_default();
            namen.insert(n.clone(), neu);
        }
        *feld = namen[&n].clone();
    };
    for i in &mut media.items {
        tausch(&mut i.cover);
        tausch(&mut i.options.artist_cover);
    }
    out.sync = abgleich(&b.config, &media);
    out.suche = suche_lesen(&b, &media);
    // Spotify-Zugang
    let sp = &b.config["spotify"];
    let teil = |k: &str| crate::spotify_search::clean_part(&wort(&sp[k]));
    if let (Some(client_id), Some(client_secret)) = (teil("clientId"), teil("clientSecret")) {
        out.keys = Some(Keys { client_id, client_secret, ..Keys::default() });
        let refresh_token = wort(&sp["refreshToken"]);
        if !refresh_token.is_empty() && refresh_token.len() <= 2048 {
            let scopes = liste(&sp["tokenScopes"]).map(wort).collect::<Vec<_>>().join(" ");
            out.konto = Some(Konto { refresh_token, scopes, verbunden: sekunden(&sp["authorizedAt"]), ..Konto::default() });
        }
    }
    if b.musik > 0 {
        out.hinweise.push(format!("{} Musikdateien im Backup: Eigene Dateien spielt die ZePoBox noch nicht.", b.musik));
    }
    let theme = wort(&b.config["mupibox"]["theme"]);
    if !theme.is_empty() && !crate::themes::exists(&theme) {
        out.hinweise.push("Das Theme der MuPiBox gibt es hier nicht, die Box nimmt ihr eigenes.".into());
    }
    if b.startbild.is_some() {
        out.settings.display.start_picture = bilder::EIGENES.into();
    }
    out.media = media;
    out.ausgelassen = ausgelassen;
    let covers = namen.into_iter().filter_map(|(dort, hier)| Some((crate::covers::own_name(&hier)?.to_string(), dort))).collect();
    out.rest = Rest { config: b.config, rows: b.rows, archive: b.archive, lists: b.lists, covers };
    out
}

/// Aus dem Stand der ZePoBox ein Backup für die MuPiBox machen. Zurück: die ZIP-Datei und wie viele Einträge fehlen
pub fn schreiben(s: &Stand, rest: &Rest) -> Result<(Vec<u8>, usize), String> {
    let bekannt = rest.config.is_object();
    let mut config = if bekannt { rest.config.clone() } else { serde_json::from_str(VORLAGE).map_err(|e| e.to_string())? };
    if !bekannt {
        let host: String = s.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let host = host.trim_matches('-');
        setze(&mut config, &["mupibox", "host"], json!(if host.is_empty() { "MuPiBox" } else { host }));
        setze(&mut config, &["mupibox", "boxName"], json!(s.name));
        if s.mupihat {
            setze(&mut config, &["mupihat", "hat_active"], json!(true));
            setze(&mut config, &["mupibox", "physicalDevice"], json!("MAX98357A bcm2835-i2s-HiFi HiFi-0"));
        }
        if let Some(k) = s.keys {
            setze(&mut config, &["spotify"], json!({ "clientId": k.client_id, "clientSecret": k.client_secret }));
            if let Some(k) = s.konto {
                let scopes: Vec<&str> = k.scopes.split_whitespace().collect();
                setze(&mut config, &["spotify"], json!({ "refreshToken": k.refresh_token, "tokenScopes": scopes, "authorizedAt": iso(k.verbunden) }));
            }
        }
    }
    einstellungen_schreiben(&mut config, s.settings);
    spielzeit_schreiben(&mut config, s.playtime);
    abgleich_schreiben(&mut config, s.sync, s.media);

    // Bilder: ihr Name dort und ihre Adresse
    let host = config["mupibox"]["host"].as_str().unwrap_or("MuPiBox").to_string();
    let name_dort = |own: &str| rest.covers.get(own).cloned().unwrap_or_else(|| own.to_string());
    let bild = |c: &str| match crate::covers::own_name(c) {
        Some(own) if s.covers.contains_key(own) => format!("http://{host}/cover/{}", name_dort(own)),
        Some(_) => String::new(),
        None => if c.starts_with("http") { c.to_string() } else { String::new() },
    };

    let mut alte: HashMap<String, &Value> = HashMap::new();
    for r in &rest.rows {
        if let Some(id) = row_ident(r) {
            alte.entry(id).or_insert(r);
        }
    }
    let mut fehlen = 0;
    let fest = angeheftet(&config);
    let mut rows: Vec<Value> = Vec::new();
    for i in &s.media.items {
        match zeile(i, alte.get(&i.source.ident()).copied(), fest.contains(&i.source.ident()), &bild) {
            Some(r) => rows.push(r),
            None => fehlen += 1,
        }
    }
    // Was die ZePoBox nicht spielen kann (Dateien, NAS, TIDAL …), geht unverändert mit zurück
    rows.extend(rest.rows.iter().filter(|r| import::from_row(r).is_err()).cloned());
    for (n, r) in rows.iter_mut().enumerate() {
        setze(r, &["index"], json!(n));
    }

    let pool: Vec<Value> = liste(&s.suche["pool"])
        .filter_map(|p| {
            let mut m = ding_schreiben(p)?;
            m.extend([("id".into(), p["id"].clone()), ("addedAt".into(), iso(p["added"].as_u64().unwrap_or(0)))]);
            if p["own"] == true {
                m.insert("own".into(), json!(true));
            }
            if p["albums"].is_array() {
                m.extend([("albums".into(), p["albums"].clone()), ("albumsAt".into(), iso(p["albums_at"].as_u64().unwrap_or(0)))]);
            }
            Some(Value::Object(m))
        })
        .collect();
    let created: Vec<Value> = liste(&s.suche["lists"]["created"])
        .map(|c| {
            let at = iso(c["at"].as_u64().unwrap_or(0));
            let tag = wort(&at).chars().take(10).collect::<String>();
            json!({ "at": at, "day": tag, "id": c["id"], "name": c["name"] })
        })
        .collect();
    let mut lists = json!({ "created": created, "tracks": [] });
    if rest.lists["tracks"].is_array() {
        lists["tracks"] = rest.lists["tracks"].clone();
    }
    let mut archive = json!({ "wishes": wuensche_schreiben(&s.suche["archive"]) });
    if rest.archive["tidied"].is_string() {
        archive["tidied"] = rest.archive["tidied"].clone();
    }

    let text = |v: &Value| serde_json::to_vec_pretty(v).map_err(|e| e.to_string());
    let mut dateien = vec![
        (CONFIG.to_string(), text(&config)?),
        (format!("{SERVER}data.json"), text(&json!(rows))?),
        (format!("{SERVER}search-pool.json"), text(&json!(pool))?),
        (format!("{SERVER}wishes.json"), text(&json!(wuensche_schreiben(&s.suche["wishes"])))?),
        (format!("{SERVER}wishes-archive.json"), text(&archive)?),
        (format!("{SERVER}search-playlists.json"), text(&lists)?),
        (format!("{SERVER}start-order.json"), text(&order_schreiben(&s.suche["order"], s.media))?),
    ];
    let mut covers: Vec<(&String, &Vec<u8>)> = s.covers.iter().collect();
    covers.sort();
    dateien.extend(covers.into_iter().map(|(own, daten)| (format!("{COVER}{}", name_dort(own)), daten.clone())));
    if let Some((png, farbe)) = &s.startbild {
        dateien.push((format!("{START}splash.png"), png.clone()));
        dateien.push((format!("{START}color"), farbe.clone().into_bytes()));
    }
    Ok((packen(dateien)?, fehlen))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::Source;

    fn zip_aus(dateien: &[(&str, Value)]) -> Vec<u8> {
        packen(dateien.iter().map(|(n, v)| (n.to_string(), serde_json::to_vec(v).unwrap())).collect()).unwrap()
    }

    /// Ein erfundenes Backup einer MuPiBox
    fn beispiel() -> Backup {
        let config = json!({
            "mupibox": { "host": "Beispielbox", "theme": "matrix", "maxVolume": "80", "startVolume": "35", "btMaxVolume": 60, "loudness": "soft", "resume": 12,
                "displaySearch": true, "displayWishes": true, "nightDim": { "enabled": true, "from": "18:30", "to": "06:00", "level": 20, "fade": 30, "withQuiet": true },
                "speech": { "engine": "piper", "rest": { "on": true, "minutes": 10 } }, "installedThemes": ["matrix"] },
            "timeout": { "idlePiShutdown": "45", "idleDisplayOff": "5", "pressDelay": "2" },
            "shim": { "poweroffPin": "4", "ledPin": "12", "ledBrightnessMax": "80", "ledBrightnessMin": "5" },
            "playtimeLimit": { "enabled": true, "resetHour": 4, "graceMode": "album", "limitsMinutes": { "mon": 60, "sun": 90 } },
            "quietHours": { "enabled": true, "schedule": { "tue": [{ "from": "19:00", "to": "07:00", "label": "Schlafenszeit" }] } },
            "mqtt": { "active": true, "broker": "beispiel.test", "password": "erfunden" },
            "spotify": { "clientId": "0123456789abcdef0123456789abcdef", "clientSecret": "abcdef0123456789abcdef0123456789", "refreshToken": "erfunden", "tokenScopes": ["playlist-read-private"], "authorizedAt": "2026-10-01T08:00:00.000Z" },
            "spotify_sync": { "enabled": true, "playlist_prefix": "MuPiBox", "polling_interval_seconds": 1800, "explicit_albums": [{ "id": "albumangeheftet" }],
                "artists": [{ "id": "kuenstler1", "name": "Erfundene Bande", "category": "audiobook", "range_from": 3, "album_types": "album" }] }
        });
        let rows = json!([
            { "index": 0, "type": "spotify", "category": "audiobook", "artist": "Erfundene Reihe", "title": "Folge 1", "id": "album1", "source": "spotify-sync", "title_override": "Eins", "spotify_sync_playlists": ["p1"] },
            { "index": 1, "type": "spotify", "category": "audiobook", "artist": "Angeheftet", "title": "Album", "id": "albumangeheftet", "source": "spotify-sync" },
            { "index": 2, "type": "spotify", "category": "music", "artist": "Erfundene Band", "artistid": "kuenstler2", "sorting": "ReleaseDateDescending", "artistcover": "https://bild.example/1.jpg" },
            { "index": 3, "type": "rss", "category": "other", "artist": "Beispiel-Podcast", "id": "https://pod.example/feed", "episodePick": "newest:5", "offline": 3 },
            { "index": 4, "type": "radio", "category": "music", "artist": "Beispiel-Radio", "title": "Beispiel-Radio", "id": "https://radio.example/live", "cover": "http://Beispielbox/cover/radio-bild.png" },
            { "index": 5, "type": "nas", "category": "audiobook", "artist": "Vom NAS", "nasPath": "/x" },
            { "index": 6, "type": "spotify", "category": "music", "title": "Meine Lieder", "playlistid": "liste1", "kidAdded": true, "addedAt": "2026-11-01T10:00:00.000Z", "poolId": "p_1", "own": true }
        ]);
        let mut png = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(320, 320, image::Rgb([200, 40, 40])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        Backup {
            config,
            rows: rows.as_array().unwrap().clone(),
            pool: json!([{ "id": "p_1", "kind": "artist", "spotifyId": "kuenstler3", "name": "Noch eine Band", "artist": "", "cover": "", "addedAt": "2026-11-02T10:00:00.000Z", "albums": [{ "id": "a", "name": "A", "cover": "", "release": "2020" }], "albumsAt": "2026-11-02T11:00:00.000Z" },
                         { "id": "p_2", "kind": "podcast", "spotifyId": "", "feedUrl": "https://pod.example/2", "name": "Pod 2", "artist": "", "cover": "", "addedAt": "2026-11-02T10:00:00.000Z" }]),
            wishes: json!([{ "id": "w1", "at": "2026-11-03T10:00:00.000Z", "kind": "track", "spotifyId": "lied1", "name": "Lied", "artist": "Band", "cover": "", "category": "music", "status": "open", "target": { "id": "liste1", "name": "Meine Lieder" }, "albumId": "al", "artistId": "ar" }]),
            archive: json!({ "tidied": "2026-Q4", "wishes": [] }),
            lists: json!({ "created": [{ "at": "2026-11-01T10:00:00.000Z", "day": "2026-11-01", "id": "liste1", "name": "Meine Lieder" }], "tracks": [{ "id": "t" }] }),
            order: json!({ "music": ["spotify:liste1", "artist:Erfundene Band", "spotify:gibtesnicht"] }),
            covers: vec![("radio-bild.png".into(), png.into_inner())],
            ..Backup::default()
        }
    }

    fn ablage(daten: &[u8]) -> Option<String> {
        crate::covers::shrink(daten).map(|(_, ext)| format!("{}0123456789abcdef.{ext}", crate::covers::OWN))
    }

    fn stand<'a>(u: &'a Uebernahme) -> Stand<'a> {
        let covers = u.rest.covers.keys().map(|k| (k.clone(), vec![1, 2, 3])).collect();
        Stand { media: &u.media, settings: &u.settings, playtime: &u.playtime, sync: &u.sync, suche: &u.suche, keys: u.keys.as_ref(), konto: u.konto.as_ref(), name: "Meine Box", mupihat: true, covers, startbild: None }
    }

    #[test]
    fn takes_over_a_mupibox() {
        let u = uebernehmen(beispiel(), ablage);
        assert_eq!(u.media.items.len(), 6);
        assert_eq!(u.ausgelassen.values().sum::<usize>(), 1);
        assert_eq!(u.media.items[0].title, "Eins");
        assert_eq!(u.media.items[0].sync, MARK);
        assert_eq!(u.media.items[1].sync, "");
        assert_eq!(u.media.items[2].source, Source::Spotify { uri: "spotify:artist:kuenstler2".into() });
        assert_eq!(u.media.items[2].options.sorting, "new");
        assert_eq!((u.media.items[3].options.pick.as_str(), u.media.items[3].options.offline), ("newest:5", 3));
        assert!(u.media.items[4].cover.starts_with(crate::covers::OWN));
        assert!(u.media.items[5].kid.as_ref().unwrap().own);
        let s = &u.settings;
        assert_eq!((s.volume_max, s.volume_start, s.volume_fixed_start, s.volume_bt_max), (80, 35, true, Some(60)));
        assert_eq!((s.idle_off_minutes, s.display_off_minutes, s.button_hold), (45, 5, 2));
        assert_eq!((s.led.pin, s.led.max, s.led.min), (12, 80, 5));
        assert_eq!((s.display.night_from, s.display.night_to, s.display.night_brightness), (18, 6, 20));
        assert!(s.search.display && s.search.wishes && !s.search.radio && s.speech.on && s.speech.rest);
        assert_eq!(s.theme, crate::themes::DEFAULT);
        assert_eq!((u.playtime.limit.minutes[0], u.playtime.limit.minutes[6], u.playtime.limit.reset_hour), (60, 90, 4));
        assert_eq!(u.playtime.quiet.schedule[1][0].label, "Schlafenszeit");
        assert_eq!((u.sync.interval, u.sync.abos[0].from, u.sync.known.len()), (1440, 3, 1));
        assert_eq!(u.suche["pool"].as_array().unwrap().len(), 2);
        assert_eq!(u.suche["order"]["music"], json!([format!("item:{}", u.media.items[5].id), "artist:Erfundene Band"]));
        assert_eq!(u.konto.as_ref().unwrap().scopes, "playlist-read-private");
        assert!(u.media.items.iter().all(|i| crate::web::check_item(i, false).is_ok()));
    }

    /// Hin und zurück ohne Änderung: die MuPiBox bekommt, was sie hatte
    #[test]
    fn there_and_back_again() {
        let b = beispiel();
        let u = uebernehmen(b.clone(), ablage);
        let (zip, fehlen) = schreiben(&stand(&u), &u.rest).unwrap();
        assert_eq!(fehlen, 0);
        let z = lesen(&zip).unwrap();
        assert_eq!(z.config, b.config);
        let sortiert = |rows: &[Value]| {
            let mut v: Vec<Value> = rows.iter().cloned().map(|mut r| { r.as_object_mut().unwrap().remove("index"); r }).collect();
            v.sort_by_key(|r| r.to_string());
            v
        };
        assert_eq!(sortiert(&z.rows), sortiert(&b.rows));
        assert_eq!(z.pool, b.pool);
        assert_eq!(z.wishes, b.wishes);
        assert_eq!(z.archive, b.archive);
        assert_eq!(z.lists, b.lists);
        assert_eq!(z.order["music"], json!(["spotify:liste1", "artist:Erfundene Band"]));
        assert_eq!(z.covers[0].0, "radio-bild.png");
    }

    /// Geändert wird nur, was hier geändert wurde
    #[test]
    fn writes_only_changes() {
        let mut u = uebernehmen(beispiel(), ablage);
        u.settings.volume_max = 55;
        u.settings.volume_start = 30;
        u.settings.volume_fixed_start = false;
        u.settings.display.night_from = 20;
        u.media.items[0].title = "Neu".into();
        u.media.items.remove(1);
        u.sync.hidden.push("spotify:album:weg".into());
        let (zip, _) = schreiben(&stand(&u), &u.rest).unwrap();
        let z = lesen(&zip).unwrap();
        let m = &z.config["mupibox"];
        assert_eq!((&m["maxVolume"], &m["startVolume"]), (&json!(55), &Value::Null));
        assert_eq!(m["nightDim"], json!({ "enabled": true, "from": "20:00", "to": "06:00", "level": 20, "fade": 30, "withQuiet": true }));
        assert_eq!((&m["theme"], &m["speech"]["engine"]), (&json!("matrix"), &json!("piper")));
        assert_eq!(z.config["mqtt"]["password"], "erfunden");
        assert_eq!((&z.rows[0]["title"], &z.rows[0]["title_override"]), (&json!("Folge 1"), &json!("Neu")));
        assert_eq!(z.config["spotify_sync"]["explicit_albums"], json!([]));
        assert_eq!(z.config["spotify_sync"]["artists"][0]["exclude_album_ids"], json!(["weg"]));
        assert_eq!(z.config["spotify_sync"]["artists"][0]["album_types"], "album");
    }

    /// Eine ZePoBox ohne frühere MuPiBox: ihr Backup ergibt, wieder eingelesen, dieselbe Box
    #[test]
    fn fresh_box_for_a_mupibox() {
        let item = |id: &str, title: &str, artist: &str, source: Source| MediaItem { id: id.into(), artist: artist.into(), title: title.into(), category: "music".into(), cover: String::new(), source, sync: String::new(), kid: None, options: Default::default() };
        let sp = |u: &str| Source::Spotify { uri: u.into() };
        let media = MediaList {
            items: vec![
                item("1", "Album", "Band", sp("spotify:album:a1")),
                item("2", "Ganze Band", "", sp("spotify:artist:k1")),
                item("3", "Suche", "", Source::Spotify { uri: Source::search_uri("zwei wörter").unwrap() }),
                item("4", "Sendung", "", Source::Ard { show: "123".into() }),
                item("5", "Titel", "", sp("spotify:track:t1")),
            ],
            ..MediaList::default()
        };
        let mut settings = ParentSettings::default();
        settings.display.brightness = 70;
        settings.search.display = true;
        let s = Stand { media: &media, settings: &settings, playtime: &Rules::default(), sync: &SyncSettings::default(), suche: &json!({}), keys: None, konto: None, name: "Lumis Box", mupihat: true, covers: HashMap::new(), startbild: Some((vec![1], "2b2a3d".into())) };
        let (zip, fehlen) = schreiben(&s, &Rest::default()).unwrap();
        assert_eq!(fehlen, 1);
        // (die MuPiBox nimmt ein Backup nur, wenn jeder Name darin zu ihr passt)
        let namen: Vec<String> = zip::ZipArchive::new(Cursor::new(&zip)).unwrap().file_names().map(|n| n.unwrap().to_string()).collect();
        assert!(namen.iter().all(|n| n == CONFIG || n.starts_with(SERVER) || n.starts_with(COVER) || n.starts_with(START)), "{namen:?}");
        let z = lesen(&zip).unwrap();
        assert_eq!(z.config["mupibox"]["host"], "Lumis-Box");
        assert_eq!(z.config["mupihat"]["hat_active"], true);
        let u = uebernehmen(z, ablage);
        assert_eq!(u.settings.display.brightness, 70);
        assert_eq!(ParentSettings { display: settings.display.clone(), ..u.settings.clone() }, settings.clone().clamped());
        assert_eq!(u.media.items.iter().map(|i| i.source.ident()).collect::<Vec<_>>(), media.items[..4].iter().map(|i| i.source.ident()).collect::<Vec<_>>());
        assert_eq!(u.media.items[2].title, "Suche");
    }

    #[test]
    fn refuses_what_is_no_backup() {
        assert!(lesen(b"kein zip").is_err());
        assert!(lesen(&zip_aus(&[("etc/passwd", json!({}))])).is_err());
        // fremde Pfade werden nicht gelesen, erst recht nicht geschrieben
        let b = lesen(&zip_aus(&[(CONFIG, json!({ "mupibox": {} })), ("../../etc/passwd", json!("x")), ("home/dietpi/MuPiBox/media/music/lied.mp3", json!("x")), ("home/dietpi/MuPiBox/media/cover/../x.png", json!("x"))])).unwrap();
        assert_eq!((b.musik, b.covers.len(), b.rows.len()), (1, 0, 0));
    }
}
