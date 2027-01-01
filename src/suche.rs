//! Suche am Display, wie im Fork (Branch „wishes“): Vorrat, Wünsche, Playlists des Kindes, Reihenfolge der Startseite.
//!
//! - **Vorrat** („Nur in der Suche“): Was die Eltern hier freigeben, findet das Kind mit der Lupe und stellt es sich
//!   selbst auf die Startseite. Von Künstlern liest die Box die Alben nach und nach im Hintergrund.
//! - **Wünsche:** Das Kind sucht bei Spotify und wünscht sich etwas; erst die Freigabe der Eltern bringt es auf die
//!   Box. Songs mit dem Hinweis „explicit“ zeigt die Box nie, Alben damit lassen sich nicht wünschen.
//! - **Playlists:** im verbundenen Spotify-Konto anlegen, Songs hinein- und herausnehmen.
//! - **Podcasts und Radio für Kinder:** ohne Freigabe, aber nur aus den Kinder-Rubriken der Verzeichnisse.
//!
//! Regel für alles, was vom Display kommt: Die Box nimmt nur an, was sie selbst in den letzten 24 Stunden angeboten
//! hat (`offered`), und entfernt nur, was das Kind selbst geholt hat (`MediaItem::kid`, `Abo::kid`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;

use crate::config::{Config, SearchConfig};
use crate::media::{CATEGORIES, Kid, MediaItem, MediaList, Source};
use crate::remote::Remote;
use crate::diagnose::ereignis::{SpotifyBereich as Bereich, SpotifyVon};
use crate::spotify_api::{self, ApiError, PAGE};
use crate::spotify_search::{self, Keys};
use crate::spotify_sync::{Abo, SyncSettings, Wanted, valid_spotify_id};
use crate::state::now_secs;

const DAY: u64 = 86_400;
/// Freigegebene Künstler: So oft sieht die Box nach neuen Alben. Und so lange gelten gemerkte Suchseiten, solange Spotify
/// Pause macht (sonst einen Tag)
const WOCHE: u64 = 7 * DAY;
/// Playlists des Kontos beim Öffnen der Suche: so lange gemerkt
const MEINE_GELTEN: Duration = Duration::from_secs(6 * 3600);
/// … und wo es genau stimmen soll (Eltern-App, Aufräumen)
const MEINE_FRISCH: Duration = Duration::from_secs(600);
const MAX_POOL: usize = 1000;
const MAX_ITEMS: usize = 2000;
const MAX_OPEN: usize = 200;
const MAX_DECIDED: usize = 1000;
const MAX_ARCHIVE: usize = 5000;
const MAX_PAGES: usize = 400;
const MAX_EVENTS: usize = 50;
const MAX_ALBUMS: usize = 400;
const MAX_SONGS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Art {
    Artist,
    Album,
    Playlist,
    Show,
    Track,
    Podcast,
    Ard,
    Radio,
}

/// Etwas, das man finden, wünschen oder holen kann
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ding {
    pub art: Art,
    /// Spotify-Nummer, Adresse des Feeds bzw. Streams oder Nummer der ARD-Sendung
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub cover: String,
    /// Songs: Nummer des Albums und der Künstler (daran hängt, ob das Kind ihn schon nehmen darf)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub album: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<String>,
    /// Alben: Anzahl der Titel (0: unbekannt). Eine Single ist bei Spotify auch ein „Album“
    #[serde(default, skip_serializing_if = "null")]
    pub tracks: u32,
}

fn null(n: &u32) -> bool {
    *n == 0
}

impl Ding {
    pub fn new(art: Art, key: &str, name: &str, artist: &str, cover: &str) -> Ding {
        Ding { art, key: key.into(), name: name.into(), artist: artist.into(), cover: cover.into(), album: String::new(), artists: Vec::new(), tracks: 0 }
    }

    /// Ein Album aus der Liste seines Künstlers
    pub fn of_album(a: &Album, artist: &str) -> Ding {
        Ding { tracks: a.tracks, ..Ding::new(Art::Album, &a.id, &a.name, artist, &a.cover) }
    }

    /// Für ein Kind ein Lied: ein Song oder ein „Album“ mit nur einem Titel
    pub fn is_song(&self) -> bool {
        self.art == Art::Track || (self.art == Art::Album && self.tracks == 1)
    }

    pub fn source(&self) -> Source {
        let spotify = |kind: &str| Source::Spotify { uri: format!("spotify:{kind}:{}", self.key) };
        match self.art {
            Art::Artist => spotify("artist"),
            Art::Album => spotify("album"),
            Art::Playlist => spotify("playlist"),
            Art::Show => spotify("show"),
            Art::Track => spotify("track"),
            Art::Podcast => Source::Podcast { feed: self.key.clone() },
            Art::Ard => Source::Ard { show: self.key.clone() },
            Art::Radio => Source::Radio { stream: self.key.clone() },
        }
    }

    pub fn from_source(source: &Source, name: &str, artist: &str, cover: &str) -> Option<Ding> {
        let (art, key) = match source {
            Source::Spotify { uri } => {
                let mut parts = uri.split(':').skip(1);
                let art = match parts.next()? {
                    "artist" => Art::Artist,
                    "album" => Art::Album,
                    "playlist" => Art::Playlist,
                    "show" => Art::Show,
                    "track" => Art::Track,
                    _ => return None,
                };
                (art, parts.next()?.to_string())
            }
            Source::Podcast { feed } => (Art::Podcast, feed.clone()),
            Source::Ard { show } => (Art::Ard, show.clone()),
            Source::Radio { stream } => (Art::Radio, stream.clone()),
        };
        Some(Ding::new(art, &key, name, artist, cover))
    }

    pub fn ident(&self) -> String {
        self.source().ident()
    }

    /// Von Spotify selbst gemachte Playlists spielt die Schnittstelle nicht heraus
    pub fn spotify_own_playlist(&self) -> bool {
        self.art == Art::Playlist && self.key.starts_with("37i9dQZF")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Album {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub cover: String,
    #[serde(default)]
    pub release: String,
    /// EP oder Single
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub single: bool,
    /// Zusammenstellung (ein Abo nur für Alben lässt sie weg)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compilation: bool,
    /// Anzahl der Titel (0: unbekannt)
    #[serde(default)]
    pub tracks: u32,
}

/// Eine Playlist des verbundenen Kontos für „Meine Playlists“ der Eltern
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MyList {
    pub id: String,
    pub name: String,
    pub cover: String,
    pub owner: String,
    pub own: bool,
    pub tracks: u64,
    /// Von Spotify selbst zusammengestellt (spielt oft nicht)
    pub by_spotify: bool,
    /// Kommt schon über Smart-Sync auf die Box
    pub via_sync: bool,
}

/// Ein Eintrag des Vorrats
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PoolEntry {
    pub id: String,
    #[serde(flatten)]
    pub ding: Ding,
    pub added: u64,
    /// Künstler: seine Alben (None: noch nicht gelesen)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub albums: Option<Vec<Album>>,
    #[serde(default)]
    pub albums_at: u64,
    /// Die Liste ist mit Singles und EPs gelesen (ältere ohne: gleich noch einmal lesen)
    #[serde(default)]
    pub singles: bool,
    /// Es gibt noch mehr Alben: Die nächsten holt die Box, wenn das Kind den Künstler öffnet
    #[serde(default)]
    pub mehr: bool,
    /// Playlist des eigenen Kontos
    #[serde(default)]
    pub own: bool,
}

/// Was das Kind getan hat (Home Assistant fragt danach)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// fortlaufend (Home Assistant fragt nach allem nach der letzten Nummer)
    pub id: u64,
    pub at: u64,
    /// `added`, `removed`, `wish`, `created`
    pub what: String,
    #[serde(flatten)]
    pub ding: Ding,
    #[serde(default)]
    pub category: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub playlist: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stand {
    Open,
    Approved,
    Rejected,
    /// Freigabe zurückgenommen
    Revoked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wish {
    pub id: String,
    #[serde(flatten)]
    pub ding: Ding,
    pub category: String,
    pub at: u64,
    pub stand: Stand,
    #[serde(default)]
    pub decided: u64,
    /// Songs: für diese Playlist
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist: Option<Target>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Created {
    id: String,
    name: String,
    at: u64,
    /// wieder gelöscht (zählt an dem Tag trotzdem)
    #[serde(default)]
    gone: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Lists {
    created: Vec<Created>,
    /// Wann zuletzt nachgesehen wurde, ob es sie bei Spotify noch gibt
    geprueft: u64,
}

/// Eine Seite Treffer im Zwischenspeicher
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Page {
    at: u64,
    items: Vec<Ding>,
    #[serde(default)]
    more: bool,
    /// Album mit Songs „explicit“
    #[serde(default)]
    explicit: bool,
    /// Album: Anzahl aller Titel
    #[serde(default)]
    total: u32,
}

/// Ein Treffer, wie das Display ihn zeigt
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    #[serde(flatten)]
    pub ding: Ding,
    /// schon auf der Box
    pub there: bool,
    /// Song: darf das Kind schon in eine Playlist tun
    pub allowed: bool,
}

/// Vom Kind selbst geholt („Einträge verwalten“)
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Own {
    #[serde(flatten)]
    pub ding: Ding,
    pub ident: String,
    pub category: String,
    /// Playlist des eigenen Kontos
    pub own: bool,
    /// wann geholt
    pub at: u64,
    /// `Kid::woher`
    pub woher: &'static str,
}

/// Playlist, in die Songs dürfen
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TargetList {
    pub id: String,
    pub name: String,
    pub cover: String,
    /// vom Kind geholt: es darf Songs herausnehmen
    pub kid: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ListsInfo {
    pub on: bool,
    pub create: bool,
    pub tracks: bool,
    /// So viele neue Playlists darf es heute noch geben
    pub left: usize,
    pub targets: Vec<TargetList>,
    pub deletable: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    Added,
    Already,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wished {
    Sent,
    Already,
    There,
    Allowed,
    Explicit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fehler {
    /// Spotify bremst
    Gesperrt,
    /// Das Budget des Hintergrunds ist aufgebraucht: später weiter
    Spaeter,
    /// Heute keine neue Playlist mehr
    Grenze,
    Text(String),
}

impl Fehler {
    pub fn text(&self) -> String {
        match self {
            Fehler::Gesperrt => spotify_api::gesperrt_bis().map_or_else(|| "Spotify bremst gerade. Bitte gleich noch einmal.".into(), spotify_api::gesperrt_text),
            Fehler::Spaeter => ApiError::Spaeter.text(),
            Fehler::Grenze => "Heute keine neue Playlist mehr.".into(),
            Fehler::Text(t) => t.clone(),
        }
    }
}

impl From<ApiError> for Fehler {
    fn from(e: ApiError) -> Fehler {
        match e {
            ApiError::Blocked(_) => Fehler::Gesperrt,
            ApiError::Spaeter => Fehler::Spaeter,
            e => Fehler::Text(e.text()),
        }
    }
}

fn err<T>(text: &str) -> Result<T, Fehler> {
    Err(Fehler::Text(text.into()))
}

type R<T> = Result<T, Fehler>;

/// Reihenfolge der Kacheln je Reiter (und `search`: Start der Suche)
pub type Order = BTreeMap<String, Vec<String>>;
/// Unter diesem Namen steht in `Order`, für welche Reiter die Reihenfolge auch gilt, wenn das Kind nicht sortieren darf:
/// Die Eltern haben sie gemacht oder vom Kind übernommen. Eine alte, abgeschaltete Reihenfolge steht nicht darin, und die
/// Startseite sieht nach dem Update aus wie vorher
const ELTERN: &str = "eltern";

/// Playlists des verbundenen Kontos
#[derive(Clone)]
struct Mine {
    at: Instant,
    /// Wann das Konto verbunden wurde (ein anderes hat andere Playlists)
    konto: u64,
    /// Playlists, die da schon auf der Box oder freigegeben waren
    kannte: HashSet<String>,
    /// (Nummer, darf hinein)
    lists: Vec<(String, bool)>,
    /// … für die Eltern, die eigenen zuerst
    all: Vec<MyList>,
}

#[derive(Default)]
struct Data {
    pool: Vec<PoolEntry>,
    events: VecDeque<Event>,
    wishes: Vec<Wish>,
    archive: Vec<Wish>,
    lists: Lists,
    order: Order,
    pages: HashMap<String, Page>,
    /// In den letzten 24 Stunden gezeigt: nur das lässt sich wünschen oder holen
    offered: HashMap<String, (u64, Ding)>,
    /// Songs einer Playlist und wann gelesen (None: Die Reihenfolge stimmt nicht mehr, beim nächsten Mal neu lesen)
    songs: HashMap<String, (Option<Instant>, Vec<Ding>)>,
    mine: Option<Mine>,
    /// Nummer des Kontos, das seit dann verbunden ist
    ich: Option<(u64, String)>,
    /// Playlists, deren Bild bald neu zu lesen ist
    covers_due: HashMap<String, Instant>,
    /// Lange eigene Playlists, deren Titel der Hintergrund noch zu Ende liest
    playlists_offen: Vec<String>,
    /// So oft hat die Box Lieder hinzugefügt oder herausgenommen
    aenderungen: u64,
}

/// Was schon auf der Box ist
pub struct OnBox(HashSet<String>);

impl OnBox {
    fn of(media: &MediaList, sync: &SyncSettings) -> OnBox {
        OnBox(media.items.iter().map(|i| i.source.ident()).chain(sync.abos.iter().map(|a| format!("artist:{}", a.id))).collect())
    }

    pub fn has(&self, ident: &str) -> bool {
        self.0.contains(ident)
    }
}

pub struct Suche {
    config: Config,
    http: reqwest::Client,
    remote: UnboundedSender<Remote>,
    media_lock: Arc<tokio::sync::Mutex<()>>,
    data: Mutex<Data>,
    /// Änderungen des Kindes und der Eltern nacheinander (Doppeltippen, zwei Handys)
    work: tokio::sync::Mutex<()>,
    wake: tokio::sync::Notify,
    /// Dateien, deren letztes Schreiben scheiterte
    nicht_geschrieben: Mutex<BTreeMap<PathBuf, BTreeSet<Grund>>>,
    /// Diagnose: wie das Kind gerade tippte, als es etwas holte
    pub tipps: Mutex<Option<crate::diagnose::Tipps>>,
    /// Podcast-Folgen auf der Karte
    pub offline: Arc<crate::offline::Offline>,
}

// ---------- Text ----------

/// Zum Vergleichen: klein, ohne Umlautpunkte und Akzente, ß als ss
pub fn norm(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.to_lowercase().chars() {
        let plain = match c {
            'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => 'a',
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => 'o',
            'ü' | 'ú' | 'ù' | 'û' => 'u',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ç' => 'c',
            'ñ' => 'n',
            'ß' => {
                out.push('s');
                's'
            }
            // (einzelne Akzente nach dem Buchstaben)
            '\u{300}'..='\u{36f}' => continue,
            c => c,
        };
        out.push(plain);
    }
    out
}

/// Wie gut passt ein Name: 0 fängt so an, 1 ein Wort fängt so an, 2 enthält alles; None: gar nicht
pub fn rank(name: &str, query: &str) -> Option<u8> {
    let (n, q) = (norm(name), norm(query));
    let q = q.trim();
    let mut words = q.split_whitespace();
    let first = words.next()?;
    if !n.contains(first) || !words.all(|w| n.contains(w)) {
        return None;
    }
    if n.starts_with(q) {
        return Some(0);
    }
    Some(if n.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(first)) { 1 } else { 2 })
}

fn text(v: &Value, max: usize) -> String {
    crate::search::clean(v.as_str().unwrap_or_default(), max)
}

fn new_id(prefix: &str) -> String {
    let mut b = [0u8; 6];
    let _ = getrandom::fill(&mut b);
    format!("{prefix}{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}

// ---------- Antworten von Spotify lesen ----------

fn artist_ids(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|a| a["id"].as_str()).filter(|i| valid_spotify_id(i)).map(str::to_string).collect()
}

fn ding(v: &Value, art: Art) -> Option<Ding> {
    let id = v["id"].as_str().filter(|i| valid_spotify_id(i))?;
    let name = text(&v["name"], 200);
    if name.is_empty() {
        return None;
    }
    let artist = match art {
        Art::Album | Art::Track => text(&v["artists"][0]["name"], 200),
        Art::Show => text(&v["publisher"], 200),
        _ => String::new(),
    };
    let images = if art == Art::Track { &v["album"]["images"] } else { &v["images"] };
    let mut d = Ding::new(art, id, &name, &artist, &spotify_search::cover(images));
    if matches!(art, Art::Album | Art::Track) {
        d.artists = artist_ids(&v["artists"]);
    }
    if art == Art::Album {
        d.tracks = v["total_tracks"].as_u64().unwrap_or(0) as u32;
    }
    if art == Art::Track {
        d.album = v["album"]["id"].as_str().filter(|i| valid_spotify_id(i)).unwrap_or_default().to_string();
    }
    Some(d)
}

/// Treffer einer Suchseite in der Reihenfolge des Forks: drei Songs (nur vorn), Künstler, Alben, übrige Songs, Podcasts
fn parse_search(v: &Value, first_page: bool) -> (Vec<Ding>, bool) {
    let list = |kind: &str| v[kind]["items"].as_array().cloned().unwrap_or_default();
    let clean = |kind: &str, art: Art| -> Vec<Ding> {
        list(kind).iter().filter(|x| x["explicit"].as_bool() != Some(true)).filter_map(|x| ding(x, art)).collect()
    };
    let mut tracks = clean("tracks", Art::Track);
    let rest = if first_page { tracks.split_off(tracks.len().min(3)) } else { std::mem::take(&mut tracks) };
    let mut out = tracks;
    out.extend(clean("artists", Art::Artist));
    out.extend(clean("albums", Art::Album));
    out.extend(rest);
    out.extend(clean("shows", Art::Show));
    let more = ["tracks", "artists", "albums", "shows"].iter().any(|k| v[*k]["next"].is_string());
    (out, more)
}

/// Erlaubt das, was schon freigegeben ist, diesen Song?
fn track_allowed(d: &Data, box_: &OnBox, t: &Ding) -> bool {
    let ident = t.ident();
    let approved = d.wishes.iter().chain(&d.archive).any(|w| w.stand == Stand::Approved && w.ding.ident() == ident);
    approved || track_source_allowed(d, box_, t)
}

/// … über sein Album oder seinen Künstler
fn track_source_allowed(d: &Data, box_: &OnBox, t: &Ding) -> bool {
    let album = format!("album:{}", t.album);
    let ok = |ident: &str| box_.has(ident) || d.pool.iter().any(|p| p.ding.ident() == ident);
    (!t.album.is_empty() && (ok(&album) || pool_album(&d.pool, &t.album).is_some())) || t.artists.iter().any(|a| ok(&format!("artist:{a}")))
}

fn pool_album<'a>(pool: &'a [PoolEntry], album: &str) -> Option<(&'a PoolEntry, &'a Album)> {
    pool.iter().find_map(|p| p.albums.iter().flatten().find(|a| a.id == album).map(|a| (p, a)))
}

fn load<T: serde::de::DeserializeOwned + Default>(path: PathBuf) -> T {
    match std::fs::read(&path) {
        Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
            log::warn!("{} unlesbar ({e}), beginne leer", path.display());
            crate::schaden::beiseite(&path);
            T::default()
        }),
        Err(_) => T::default(),
    }
}

/// Was nicht gespeichert ist, wenn die Karte nichts annimmt (Hinweis in der Eltern-App; am Display ändert sich nichts)
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grund {
    Wunsch,
    Entscheidung,
    Zurueck,
    Aufraeumen,
    Reihenfolge,
    /// Vorrat und Playlists
    Freigabe,
}

impl Grund {
    pub fn text(self) -> String {
        let was = match self {
            Grund::Wunsch => "Ein neuer Wunsch ist nicht gespeichert. Nach einem Neustart könnte er fehlen.",
            Grund::Entscheidung => "Deine Entscheidung ist nicht gespeichert. Nach einem Neustart könnte der Wunsch wieder offen sein.",
            Grund::Zurueck => "Zurückgenommen, aber nicht gespeichert. Nach einem Neustart könnte die Freigabe wieder gelten.",
            Grund::Aufraeumen => "Aufgeräumt, aber nicht gespeichert. Nach einem Neustart könnten die Wünsche wieder da sein.",
            Grund::Reihenfolge => "Die neue Reihenfolge ist nicht gespeichert. Nach einem Neustart könnte die alte wieder gelten.",
            Grund::Freigabe => "Das gilt jetzt, ist aber nicht gespeichert. Nach einem Neustart könnte es wieder wie vorher sein.",
        };
        format!("{was} Vielleicht ist die Speicherkarte voll oder defekt.")
    }
}

/// Welche Dateien nach einer Änderung zu schreiben sind
#[derive(Clone, Copy)]
enum File {
    Pool,
    Events,
    Wishes,
    Lists,
    Order,
    Pages,
}

impl Suche {
    pub fn new(config: Config, http: reqwest::Client, remote: UnboundedSender<Remote>, media_lock: Arc<tokio::sync::Mutex<()>>) -> Suche {
        spotify_api::init(config.data_dir.join("spotify-sperre.json"), config.simulate);
        let dir = &config.data_dir;
        let mut data = Data {
            pool: load(dir.join("suche-vorrat.json")),
            events: load(dir.join("suche-ereignisse.json")),
            wishes: load(dir.join("wuensche.json")),
            archive: load(dir.join("wuensche-archiv.json")),
            lists: load(dir.join("suche-playlists.json")),
            order: load(dir.join("startreihenfolge.json")),
            pages: load(config.cache_dir.join("suche-seiten.json")),
            ..Data::default()
        };
        data.pages.retain(|_, p| p.at + WOCHE > now_secs());
        let offline = crate::offline::Offline::new(&config, http.clone());
        let s = Suche { offline, tipps: Mutex::default(), config, http, remote, media_lock, data: Mutex::new(data), nicht_geschrieben: Default::default(), work: tokio::sync::Mutex::new(()), wake: tokio::sync::Notify::new() };
        s.playlists_vormerken();
        s
    }

    fn data(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn offene(&self) -> MutexGuard<'_, BTreeMap<PathBuf, BTreeSet<Grund>>> {
        self.nicht_geschrieben.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Was gerade gilt, aber nicht auf der Karte steht: Nach einem Neustart könnte es wieder wie vorher sein. Jeder Grund
    /// einmal, bis das Speichern klappt oder die Eltern den Hinweis angetippt haben
    pub fn ungespeichert(&self) -> BTreeSet<Grund> {
        self.offene().values().flatten().copied().collect()
    }

    /// Die Eltern haben den Hinweis angetippt. false: diesen Grund gibt es nicht
    pub fn hinweis_gesehen(&self, was: &str) -> bool {
        let Ok(grund) = serde_json::from_value::<Grund>(was.into()) else { return false };
        self.offene().values_mut().for_each(|g| _ = g.remove(&grund));
        true
    }

    /// Ein Backup ist zurückgenommen, die Dateien sind wieder die von vorher
    pub fn steht_auf_der_karte(&self) {
        self.offene().clear();
    }

    /// true: alles steht auf der Karte
    fn save(&self, d: &Data, files: &[File], grund: Grund) -> bool {
        let mut alles = true;
        let dir = &self.config.data_dir;
        for f in files {
            let list: Vec<(PathBuf, Vec<u8>)> = match f {
                File::Pool => vec![(dir.join("suche-vorrat.json"), serde_json::to_vec(&d.pool).unwrap_or_default())],
                File::Events => vec![(dir.join("suche-ereignisse.json"), serde_json::to_vec(&d.events).unwrap_or_default())],
                File::Wishes => vec![
                    (dir.join("wuensche.json"), serde_json::to_vec(&d.wishes).unwrap_or_default()),
                    (dir.join("wuensche-archiv.json"), serde_json::to_vec(&d.archive).unwrap_or_default()),
                ],
                File::Lists => vec![(dir.join("suche-playlists.json"), serde_json::to_vec(&d.lists).unwrap_or_default())],
                File::Order => vec![(dir.join("startreihenfolge.json"), serde_json::to_vec(&d.order).unwrap_or_default())],
                File::Pages => vec![(self.config.cache_dir.join("suche-seiten.json"), serde_json::to_vec(&d.pages).unwrap_or_default())],
            };
            for (path, bytes) in list {
                if let Err(e) = crate::state::write_atomic(&path, &bytes) {
                    log::warn!("{} nicht geschrieben: {e}", path.display());
                    alles = false;
                    // (die gemerkten Seiten holt sich die Box wieder: kein Verlust für die Eltern)
                    if !matches!(f, File::Pages) {
                        self.offene().entry(path).or_default().insert(grund);
                    }
                } else {
                    self.offene().remove(&path);
                }
            }
        }
        alles
    }

    pub fn settings(&self) -> SearchConfig {
        let mut c = self.config.clone();
        c.apply_parent_settings();
        c.search
    }

    fn keys(&self) -> R<Keys> {
        spotify_search::load(&self.config.spotify.search_file).ok_or(Fehler::Text("Die Spotify-Suche ist noch nicht eingerichtet.".into()))
    }

    async fn catalog(&self, path: &str) -> R<Value> {
        Ok(spotify_search::catalog(&self.http, &self.keys()?, path).await?)
    }

    /// Eine Anfrage mit dem verbundenen Konto
    async fn account(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> R<Value> {
        let keys = self.keys()?;
        for attempt in 0..2 {
            let token = crate::spotify_konto::access(&self.http, &keys, &self.config.spotify.konto_file).await.map_err(Fehler::Text)?;
            match spotify_api::call(&self.http, &token, method.clone(), path, body.clone()).await {
                Err(ApiError::Unauthorized) if attempt == 0 => crate::spotify_konto::forget_token(),
                r => return Ok(r?),
            }
        }
        err("Spotify hat den Zugang abgelehnt.")
    }

    fn library(&self) -> (MediaList, SyncSettings) {
        (MediaList::load(&self.config.media_file()).unwrap_or_default(), SyncSettings::load(&self.config.spotify.sync_file))
    }

    pub fn on_box(&self) -> OnBox {
        let (media, sync) = self.library();
        OnBox::of(&media, &sync)
    }

    /// Bibliothek und Abos ändern (eine Änderung zur Zeit), speichern, der Box melden
    async fn change<T>(&self, wer: crate::diagnose::ereignis::Ausloeser, f: impl FnOnce(&mut MediaList, &mut SyncSettings) -> R<T>) -> R<T> {
        let _lock = self.media_lock.lock().await;
        let mut media = MediaList::load(&self.config.media_file()).map_err(|e| Fehler::Text(e.to_string()))?;
        let mut sync = SyncSettings::lesen(&self.config.spotify.sync_file).map_err(|e| Fehler::Text(format!("Die Abos lassen sich nicht lesen: {e}")))?;
        let (old_media, old_sync) = (serde_json::to_vec(&media).unwrap_or_default(), sync.clone());
        let out = f(&mut media, &mut sync)?;
        let _schreibt = crate::diagnose::startseite::Schreibt::neu(&self.config, wer);
        let io = |e: std::io::Error| Fehler::Text(format!("Nicht gespeichert: {e}"));
        if sync != old_sync {
            sync.save(&self.config.spotify.sync_file).map_err(io)?;
        }
        if serde_json::to_vec(&media).unwrap_or_default() != old_media {
            crate::state::write_atomic(&self.config.media_file(), &serde_json::to_vec_pretty(&media).unwrap_or_default()).map_err(io)?;
            let _ = self.remote.send(Remote::Reload);
        }
        if sync.abos != old_sync.abos {
            crate::spotify_sync::trigger();
        }
        Ok(out)
    }

    /// Zufall-Knopf im Player: am Eintrag merken
    pub async fn remember_shuffle(&self, id: &str, on: bool) {
        let _lock = self.media_lock.lock().await;
        let path = self.config.media_file();
        let Ok(mut media) = MediaList::load(&path) else { return };
        let Some(item) = media.items.iter_mut().find(|i| i.id == id && i.options.shuffle != on) else { return };
        item.options.shuffle = on;
        if let Err(e) = crate::state::write_atomic(&path, &serde_json::to_vec_pretty(&media).unwrap_or_default()) {
            log::warn!("Zufall nicht gemerkt: {e}");
        }
    }

    fn event(&self, d: &mut Data, what: &str, ding: &Ding, category: &str, playlist: &str) {
        d.events.push_back(Event { id: d.events.back().map_or(0, |e| e.id) + 1, at: now_secs(), what: what.into(), ding: ding.clone(), category: category.into(), playlist: playlist.into() });
        while d.events.len() > MAX_EVENTS {
            d.events.pop_front();
        }
        self.save(d, &[File::Events], Grund::Freigabe);
    }

    pub fn events(&self) -> Vec<Event> {
        self.data().events.iter().cloned().collect()
    }

    // ---------- Vorrat ----------

    pub fn pool(&self) -> Vec<PoolEntry> {
        self.data().pool.clone()
    }

    /// Künstler, die die Eltern für die Suche freigegeben haben, und wie viele davon noch nicht ganz gelesen sind
    pub fn freigegebene_kuenstler(&self) -> (usize, usize) {
        let d = self.data();
        let alle = || d.pool.iter().filter(|p| p.ding.art == Art::Artist);
        (alle().count(), alle().filter(|p| !p.singles || p.mehr).count())
    }

    /// Eltern: „Nur in der Suche“
    pub fn pool_add(&self, ding: Ding) -> R<Put> {
        if ding.art == Art::Track || ding.art == Art::Radio {
            return err("Das lässt sich nicht für die Suche freigeben.");
        }
        if ding.spotify_own_playlist() {
            return err("Playlists, die Spotify selbst zusammenstellt, kann die Box nicht abspielen.");
        }
        let mut d = self.data();
        let ident = ding.ident();
        if d.pool.iter().any(|p| p.ding.ident() == ident) {
            return Ok(Put::Already);
        }
        if d.pool.len() >= MAX_POOL {
            return err("Es sind schon sehr viele Sachen freigegeben.");
        }
        d.pool.push(PoolEntry { id: new_id("p_"), ding, added: now_secs(), albums: None, albums_at: 0, singles: false, mehr: false, own: false });
        self.save(&d, &[File::Pool], Grund::Freigabe);
        self.wake.notify_one();
        Ok(Put::Added)
    }

    pub fn pool_remove(&self, id: &str) -> bool {
        let mut d = self.data();
        let before = d.pool.len();
        d.pool.retain(|p| p.id != id);
        let gone = d.pool.len() != before;
        if gone {
            self.save(&d, &[File::Pool], Grund::Freigabe);
        }
        gone
    }

    pub fn pool_clear(&self) {
        let mut d = self.data();
        d.pool.clear();
        self.save(&d, &[File::Pool], Grund::Freigabe);
    }

    /// Schon freigegeben: der Eintrag, bei Alben eines freigegebenen Künstlers mit dem Album
    pub fn pool_for(&self, ding: &Ding) -> Option<(PoolEntry, Option<Album>)> {
        let d = self.data();
        let ident = ding.ident();
        if let Some(p) = d.pool.iter().find(|p| p.ding.ident() == ident) {
            return Some((p.clone(), None));
        }
        (ding.art == Art::Album).then(|| pool_album(&d.pool, &ding.key).map(|(p, a)| (p.clone(), Some(a.clone())))).flatten()
    }

    /// In die Bibliothek stellen, als vom Kind geholt
    async fn put(&self, ding: &Ding, category: &str, pool_id: &str, own: bool, albums: &[Album]) -> R<Put> {
        let neu = own && self.data().lists.created.iter().any(|c| c.id == ding.key && !c.gone && now_secs().saturating_sub(c.at) < 60);
        if !CATEGORIES.contains(&category) {
            return err("Unbekannte Rubrik");
        }
        let kid = Kid { at: now_secs(), pool: pool_id.into(), own };
        let wer = if pool_id.starts_with("w_") { crate::diagnose::ereignis::Ausloeser::Wunsch } else { crate::diagnose::ereignis::Ausloeser::Display };
        let da = self.change(wer, |media, sync| {
            let ident = ding.ident();
            if OnBox::of(media, sync).has(&ident) {
                return Ok(Put::Already);
            }
            if media.items.len() >= MAX_ITEMS {
                return err("Auf der Box ist kein Platz mehr für neue Einträge.");
            }
            if ding.art == Art::Artist {
                if sync.abos.len() >= 50 {
                    return err("Höchstens 50 Künstler-Abos");
                }
                sync.abos.push(Abo { id: ding.key.clone(), name: ding.name.clone(), category: category.into(), kid: Some(kid), ..Abo::default() });
                // (was schon bekannt ist, sofort; den Rest holt der Abgleich)
                let wanted: Vec<Wanted> = albums
                    .iter()
                    .map(|a| Wanted { uri: format!("spotify:album:{}", a.id), artist: ding.name.clone(), title: a.name.clone(), category: category.into(), cover: a.cover.clone() })
                    .collect();
                crate::spotify_sync::apply(media, &wanted, &HashSet::new(), sync, false, MAX_ITEMS);
                return Ok(Put::Added);
            }
            let base = format!("k-{:012x}", crate::episodes::fnv1a(&ident) & 0xffff_ffff_ffff);
            let mut id = base.clone();
            let mut n = 1;
            while media.items.iter().any(|i| i.id == id) {
                id = format!("{base}-{n}");
                n += 1;
            }
            // (Playlists, Podcasts und Sender stehen für sich allein auf der Startseite)
            let artist = if matches!(ding.art, Art::Album | Art::Track) { ding.artist.clone() } else { String::new() };
            media.items.push(MediaItem { id, artist, title: ding.name.clone(), category: category.into(), cover: ding.cover.clone(), source: ding.source(), sync: String::new(), kid: Some(kid), options: Default::default() });
            Ok(Put::Added)
        })
        .await?;
        if da == Put::Added {
            use crate::diagnose::ereignis::KindWeg;
            let weg = match pool_id {
                "kids" => KindWeg::KinderAngebot,
                w if w.starts_with("w_") => KindWeg::Wunsch,
                _ if neu => KindWeg::EigenePlaylist,
                _ => KindWeg::Vorrat,
            };
            let tipps = self.tipps.lock().unwrap_or_else(|p| p.into_inner()).take().filter(|_| weg != KindWeg::Wunsch);
            crate::diagnose::vom_kind(weg, crate::diagnose::quelle_von(&ding.source()), category, tipps);
        }
        Ok(da)
    }

    /// Kind: etwas aus dem Vorrat auf die Startseite (album: nur dieses Album des Künstlers)
    pub async fn add_from_pool(&self, pool_id: &str, album: Option<&str>, category: &str) -> R<Put> {
        let _work = self.work.lock().await;
        let Some(entry) = self.data().pool.iter().find(|p| p.id == pool_id).cloned() else { return err("Nicht mehr freigegeben") };
        let ding = match album {
            None => entry.ding.clone(),
            Some(id) => {
                let Some(a) = entry.albums.iter().flatten().find(|a| a.id == id) else { return err("Unbekanntes Album") };
                Ding::of_album(a, &entry.ding.name)
            }
        };
        let r = self.put(&ding, category, &entry.id, entry.own, entry.albums.as_deref().unwrap_or_default()).await?;
        if r == Put::Added {
            self.event(&mut self.data(), "added", &ding, category, "");
        }
        Ok(r)
    }

    /// So viele Titel hat ein Album, soweit die Box es schon weiß (0: unbekannt)
    fn counted(&self, d: &Data, album: &str) -> u32 {
        let known = d.pool.iter().map(|p| &p.ding).chain(d.wishes.iter().chain(&d.archive).map(|w| &w.ding)).find(|x| x.art == Art::Album && x.key == album && x.tracks > 0);
        known
            .map(|x| x.tracks)
            .or_else(|| pool_album(&d.pool, album).map(|(_, a)| a.tracks).filter(|n| *n > 0))
            .or_else(|| crate::titel::gemerkt(&self.config.cache_dir, album).map(|t| t.len() as u32))
            .unwrap_or(0)
    }

    pub fn track_count(&self, album: &str) -> u32 {
        self.counted(&self.data(), album)
    }

    /// Freigegebene Alben, von denen die Box die Anzahl der Titel noch nicht kennt (aus der Eltern-App, aus älteren Versionen)
    fn uncounted(&self, tried: &HashSet<String>) -> Option<String> {
        self.data().pool.iter().find(|p| p.ding.art == Art::Album && p.ding.tracks == 0 && !tried.contains(&p.ding.key)).map(|p| p.ding.key.clone())
    }

    async fn count_tracks(&self, album: &str) -> R<()> {
        let page = self.album(album).await?;
        let mut d = self.data();
        for p in d.pool.iter_mut().filter(|p| p.ding.art == Art::Album && p.ding.key == album) {
            p.ding.tracks = page.total.max(page.items.len() as u32);
        }
        self.save(&d, &[File::Pool], Grund::Freigabe);
        Ok(())
    }

    /// Was das Kind selbst geholt hat, das Neueste zuerst
    pub fn own(&self) -> Vec<Own> {
        let (media, sync) = self.library();
        let d = self.data();
        let mut out: Vec<(u64, Own)> = Vec::new();
        for i in &media.items {
            if let Some(kid) = &i.kid
                && let Some(mut ding) = Ding::from_source(&i.source, &i.title, &i.artist, &i.cover)
            {
                if ding.art == Art::Album {
                    ding.tracks = self.counted(&d, &ding.key);
                }
                out.push((kid.at, Own { ident: ding.ident(), ding, category: i.category.clone(), own: kid.own, at: kid.at, woher: kid.woher() }));
            }
        }
        for a in &sync.abos {
            if let Some(kid) = &a.kid {
                let known = d.pool.iter().map(|p| &p.ding).chain(d.wishes.iter().map(|w| &w.ding)).find(|x| x.art == Art::Artist && x.key == a.id);
                let cover = known.map(|x| x.cover.clone()).filter(|c| !c.is_empty()).or_else(|| media.items.iter().find(|i| i.artist == a.name).map(|i| i.cover.clone())).unwrap_or_default();
                let ding = Ding::new(Art::Artist, &a.id, &a.name, "", &cover);
                out.push((kid.at, Own { ident: ding.ident(), ding, category: a.category.clone(), own: false, at: kid.at, woher: kid.woher() }));
            }
        }
        out.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        out.into_iter().map(|(_, o)| o).collect()
    }

    pub async fn move_own(&self, ident: &str, category: &str) -> R<()> {
        if !CATEGORIES.contains(&category) {
            return err("Unbekannte Rubrik");
        }
        self.change(crate::diagnose::ereignis::Ausloeser::Display, |media, sync| {
            if let Some(a) = sync.abos.iter_mut().find(|a| a.kid.is_some() && format!("artist:{}", a.id) == ident) {
                a.category = category.into();
                for i in media.items.iter_mut().filter(|i| i.sync == crate::spotify_sync::MARK && i.artist == a.name) {
                    i.category = category.into();
                }
                return Ok(());
            }
            let Some(i) = media.items.iter_mut().find(|i| i.kid.is_some() && i.source.ident() == ident) else { return err("Nicht gefunden") };
            i.category = category.into();
            Ok(())
        })
        .await
    }

    /// Von der Startseite nehmen (nur, was das Kind selbst geholt hat). `tell`: Home Assistant erfährt es
    pub async fn remove_own(&self, ident: &str, tell: bool) -> R<bool> {
        let gone = self
            .change(if tell { crate::diagnose::ereignis::Ausloeser::Display } else { crate::diagnose::ereignis::Ausloeser::ElternApp }, |media, sync| {
                if let Some(at) = sync.abos.iter().position(|a| a.kid.is_some() && format!("artist:{}", a.id) == ident) {
                    let abo = sync.abos.remove(at);
                    let keep: HashSet<String> = sync.from_playlists.iter().cloned().collect();
                    let mut removed = HashSet::new();
                    media.items.retain(|i| {
                        let Source::Spotify { uri } = &i.source else { return true };
                        let stays = i.sync != crate::spotify_sync::MARK || i.artist != abo.name || keep.contains(uri);
                        if !stays {
                            removed.insert(uri.clone());
                        }
                        stays
                    });
                    // (sonst hielte der Abgleich sie für von den Eltern gelöscht)
                    sync.known.retain(|k| !removed.contains(k));
                    return Ok(Some((Ding::new(Art::Artist, &abo.id, &abo.name, "", ""), abo.category)));
                }
                let Some(at) = media.items.iter().position(|i| i.kid.is_some() && i.source.ident() == ident) else { return Ok(None) };
                let i = media.items.remove(at);
                Ok(Ding::from_source(&i.source, &i.title, &i.artist, &i.cover).map(|d| (d, i.category)))
            })
            .await?;
        if let Some((ding, category)) = &gone
            && tell
        {
            self.event(&mut self.data(), "removed", ding, category, "");
        }
        Ok(gone.is_some())
    }

    // ---------- Suchen ----------

    /// Eine gemerkte Seite: einen Tag lang, und solange Spotify diesen Bereich bremst, eine Woche
    fn page(&self, key: &str, bereich: Bereich) -> Option<Page> {
        let gilt = if spotify_api::gesperrt(bereich).is_some() { WOCHE } else { DAY };
        self.seite_bis(key, gilt)
    }

    fn seite_bis(&self, key: &str, gilt: u64) -> Option<Page> {
        self.data().pages.get(key).filter(|p| p.at + gilt > now_secs()).cloned()
    }

    /// Lässt sich dieser Treffer trotz einer Pause holen oder wünschen? Bei einem Album prüft die Box vorher, ob es für
    /// Kinder ist: Weiß sie das noch nicht, braucht sie Spotify dafür
    pub fn geht_gerade(&self, ding: &Ding) -> bool {
        match ding.art {
            Art::Track => spotify_api::gesperrt(Bereich::Playlists).is_none(),
            Art::Album => spotify_api::gesperrt(Bereich::Rest).is_none() || self.page(&format!("l|{}", ding.key), Bereich::Rest).is_some() || self.pool_for(ding).is_some(),
            _ => true,
        }
    }

    fn keep_page(&self, key: String, page: Page) {
        let mut d = self.data();
        if d.pages.len() >= MAX_PAGES {
            let mut by_age: Vec<(u64, String)> = d.pages.iter().map(|(k, p)| (p.at, k.clone())).collect();
            by_age.sort();
            for (_, k) in by_age.into_iter().take(MAX_PAGES / 10) {
                d.pages.remove(&k);
            }
        }
        d.pages.insert(key, page);
        self.save(&d, &[File::Pages], Grund::Freigabe);
    }

    /// Treffer zeigen: merken, dass sie angeboten wurden, und was schon da ist
    fn offer(&self, items: Vec<Ding>) -> Vec<Hit> {
        let box_ = self.on_box();
        let tracks = self.settings().tracks;
        let mut d = self.data();
        let now = now_secs();
        d.offered.retain(|_, (at, _)| *at + DAY > now);
        items
            .into_iter()
            .filter(|x| x.art != Art::Track || tracks)
            .map(|x| {
                let ident = x.ident();
                d.offered.insert(ident.clone(), (now, x.clone()));
                Hit { there: x.art != Art::Track && box_.has(&ident), allowed: x.art == Art::Track && track_allowed(&d, &box_, &x), ding: x }
            })
            .collect()
    }

    fn offered(&self, ident: &str) -> Option<Ding> {
        self.data().offered.get(ident).filter(|(at, _)| *at + DAY > now_secs()).map(|(_, d)| d.clone())
    }

    /// Bei Spotify suchen, eine Seite ab `offset` (je Seite 10 von jeder Art); (Treffer, gibt es mehr?)
    pub async fn search(&self, q: &str, offset: usize) -> R<(Vec<Hit>, bool)> {
        let q = norm(&crate::search::clean(q, 100)).trim().to_string();
        if q.chars().count() < 2 {
            return Ok((Vec::new(), false));
        }
        let key = format!("suche|{q}|{offset}");
        let page = match self.page(&key, Bereich::Suche) {
            Some(p) => p,
            None => {
                let (limit, off) = (PAGE.to_string(), offset.min(990).to_string());
                let query = spotify_api::query(&[("q", &q), ("type", "track,artist,album,show"), ("market", "DE"), ("limit", &limit), ("offset", &off)]);
                let v = self.catalog(&format!("/search?{query}")).await?;
                let (items, more) = parse_search(&v, offset == 0);
                let p = Page { at: now_secs(), items, more: more && offset < 100, explicit: false, total: 0 };
                self.keep_page(key, p.clone());
                p
            }
        };
        Ok((self.offer(page.items), page.more))
    }

    /// Alben eines Künstlers, eine Seite
    pub async fn artist(&self, id: &str, offset: usize) -> R<(Vec<Hit>, bool)> {
        if !valid_spotify_id(id) {
            return err("Unbekannter Künstler");
        }
        let key = format!("alben|{id}|{offset}");
        let page = match self.page(&key, Bereich::KuenstlerAlben) {
            Some(p) => p,
            None => {
                let pfad = format!("/artists/{id}/albums?include_groups={}&market=DE&limit={PAGE}&offset={offset}", crate::spotify_sync::ALLES);
                let v = if offset == 0 { crate::spotify_anfragen::erste(self.catalog(&pfad)).await? } else { self.catalog(&pfad).await? };
                let items = v["items"].as_array().into_iter().flatten().filter_map(|x| ding(x, Art::Album)).collect();
                let p = Page { at: now_secs(), items, more: v["next"].is_string(), explicit: false, total: 0 };
                self.keep_page(key, p.clone());
                p
            }
        };
        Ok((self.offer(page.items), page.more))
    }

    async fn album(&self, id: &str) -> R<Page> {
        if !valid_spotify_id(id) {
            return err("Unbekanntes Album");
        }
        let key = format!("l|{id}");
        if let Some(p) = self.page(&key, Bereich::Rest) {
            return Ok(p);
        }
        let v = self.catalog(&format!("/albums/{id}?market=DE")).await?;
        let songs: Vec<&Value> = v["tracks"]["items"].as_array().into_iter().flatten().collect();
        let explicit = songs.iter().any(|s| s["explicit"].as_bool() == Some(true));
        let items = songs
            .iter()
            .filter(|s| s["explicit"].as_bool() != Some(true))
            .filter_map(|s| {
                let mut s = (*s).clone();
                s["album"] = json!({ "id": id, "images": v["images"] });
                ding(&s, Art::Track)
            })
            .collect();
        let p = Page { at: now_secs(), items, more: false, explicit, total: (songs.len() as u64).max(v["total_tracks"].as_u64().unwrap_or(0)) as u32 };
        self.keep_page(key, p.clone());
        Ok(p)
    }

    /// Songs eines Albums (höchstens 50)
    pub async fn album_songs(&self, id: &str) -> R<Vec<Hit>> {
        Ok(self.offer(self.album(id).await?.items))
    }

    /// Hat das Album Songs, die nicht für Kinder sind?
    pub async fn album_explicit(&self, id: &str) -> R<bool> {
        Ok(self.album(id).await?.explicit)
    }

    /// Podcasts (Apple und ARD) bzw. Radiosender für Kinder; leerer Text: Tipps
    pub async fn kids(&self, radio: bool, q: &str) -> R<Vec<Hit>> {
        let s = self.settings();
        if !(if radio { s.radio } else { s.podcasts }) {
            return err("Ausgeschaltet");
        }
        let q = norm(&crate::search::clean(q, 100)).trim().to_string();
        let key = format!("k|{radio}|{q}");
        let (found, max) = match (q.is_empty(), self.seite_bis(&key, DAY)) {
            (false, Some(p)) => (p.items, 24),
            (tips, _) => {
                let hits = self.directory(radio, &q).await?;
                let items: Vec<Ding> = hits.iter().filter_map(|h| Ding::from_source(&serde_json::from_value(h.source.clone()).ok()?, &h.title, &h.sub, &h.cover)).collect();
                if !tips {
                    self.keep_page(key, Page { at: now_secs(), items: items.clone(), more: false, explicit: false, total: 0 });
                }
                (items, if tips { 20 } else { 24 })
            }
        };
        // (was schon auf der Box ist, bietet die Suche nicht noch einmal an)
        Ok(self.offer(found).into_iter().filter(|h| !h.there).take(max).collect())
    }

    async fn directory(&self, radio: bool, q: &str) -> R<Vec<crate::search::Hit>> {
        use crate::search::{Kind, search, suggestions};
        if spotify_api::simulated() {
            let hit = |title: &str, source: Value| crate::search::Hit { title: title.into(), sub: "Testfunk".into(), cover: String::new(), category: String::new(), source };
            return Ok(if radio {
                vec![hit("Kinderfunk Test", json!({ "kind": "radio", "stream": "https://radio.example/kinder" }))]
            } else {
                vec![hit("Forscherbande", json!({ "kind": "podcast", "feed": "https://podcast.example/forscher.xml" })), hit("Gute-Nacht-Funk", json!({ "kind": "ard", "show": "12345678" }))]
            });
        }
        match (q.is_empty(), radio) {
            (true, true) => suggestions(&self.http, Kind::Radio).await.map_err(Fehler::Text),
            (true, false) => suggestions(&self.http, Kind::Podcast).await.map_err(Fehler::Text),
            (false, true) => search(&self.http, Kind::Radio, q, true).await.map_err(Fehler::Text),
            (false, false) => {
                let (apple, ard) = tokio::join!(search(&self.http, Kind::Podcast, q, true), search(&self.http, Kind::Ard, q, true));
                match (apple, ard) {
                    (Err(e), Err(_)) => Err(Fehler::Text(e)),
                    (a, b) => {
                        let mut out = a.unwrap_or_default();
                        for h in b.unwrap_or_default() {
                            if !out.iter().any(|o| norm(&o.title) == norm(&h.title)) {
                                out.push(h);
                            }
                        }
                        Ok(out)
                    }
                }
            }
        }
    }

    /// Kind: ein Podcast oder Sender für Kinder auf die Startseite (ohne Freigabe, nur gerade Angebotenes)
    pub async fn add_kids(&self, ident: &str, category: &str) -> R<Put> {
        let _work = self.work.lock().await;
        let Some(ding) = self.offered(ident).filter(|d| matches!(d.art, Art::Podcast | Art::Ard | Art::Radio)) else { return err("Nicht angeboten") };
        let s = self.settings();
        if !(if ding.art == Art::Radio { s.radio } else { s.podcasts }) {
            return err("Ausgeschaltet");
        }
        let r = self.put(&ding, category, "kids", false, &[]).await?;
        if r == Put::Added {
            self.event(&mut self.data(), "added", &ding, category, "");
        }
        Ok(r)
    }

    // ---------- Wünsche ----------

    pub fn wishes(&self) -> (Vec<Wish>, Vec<Wish>) {
        let d = self.data();
        (d.wishes.clone(), d.archive.clone())
    }

    /// Offene Wünsche (Kennungen), damit das Display „Gewünscht“ zeigt
    pub fn wished(&self) -> HashSet<String> {
        self.data().wishes.iter().filter(|w| w.stand == Stand::Open).map(|w| w.ding.ident()).collect()
    }

    pub fn open_wishes(&self) -> usize {
        self.data().wishes.iter().filter(|w| w.stand == Stand::Open).count()
    }

    /// Kind: etwas wünschen. Songs brauchen eine Playlist, für die sie gedacht sind
    pub async fn wish(&self, ident: &str, category: &str, playlist: Option<&str>) -> R<Wished> {
        let _work = self.work.lock().await;
        let settings = self.settings();
        if !settings.wishes {
            return err("Ausgeschaltet");
        }
        let Some(ding) = self.offered(ident).filter(|d| matches!(d.art, Art::Artist | Art::Album | Art::Show | Art::Track)) else { return err("Nicht angeboten") };
        if !CATEGORIES.contains(&category) {
            return err("Unbekannte Rubrik");
        }
        let target = if ding.art == Art::Track {
            if !settings.tracks {
                return err("Ausgeschaltet");
            }
            let list = self.info().await.targets.into_iter().find(|t| Some(t.id.as_str()) == playlist);
            let Some(t) = list else { return err("Keine passende Playlist") };
            Some(Target { id: t.id, name: t.name })
        } else {
            None
        };
        let box_ = self.on_box();
        {
            let d = self.data();
            if ding.art == Art::Track {
                if track_allowed(&d, &box_, &ding) {
                    return Ok(Wished::Allowed);
                }
            } else if box_.has(ident) {
                return Ok(Wished::There);
            }
        }
        if ding.art != Art::Track && self.pool_for(&ding).is_some() {
            return Ok(Wished::Allowed);
        }
        if ding.art == Art::Album {
            match self.album_explicit(&ding.key).await {
                Ok(true) => return Ok(Wished::Explicit),
                // (ob es für Kinder ist, weiß die Box erst nach der Pause)
                Err(Fehler::Gesperrt) => return Err(Fehler::Gesperrt),
                _ => {}
            }
        }
        let mut d = self.data();
        let same = |w: &Wish| w.stand == Stand::Open && w.ding.ident() == ident && w.playlist.as_ref().map(|p| &p.id) == target.as_ref().map(|p| &p.id);
        if d.wishes.iter().any(same) {
            return Ok(Wished::Already);
        }
        if d.wishes.iter().filter(|w| w.stand == Stand::Open).count() >= MAX_OPEN {
            return err("Zu viele offene Wünsche");
        }
        let name = target.as_ref().map(|t| t.name.clone()).unwrap_or_default();
        d.wishes.push(Wish { id: new_id("w_"), ding: ding.clone(), category: category.into(), at: now_secs(), stand: Stand::Open, decided: 0, playlist: target });
        self.save(&d, &[File::Wishes], Grund::Wunsch);
        self.event(&mut d, "wish", &ding, category, &name);
        Ok(Wished::Sent)
    }

    /// Eltern: freigeben oder ablehnen (gleiche offene Wünsche mit)
    pub async fn decide(&self, id: &str, approve: bool) -> R<()> {
        let _work = self.work.lock().await;
        self.decide_inner(id, approve).await
    }

    async fn decide_inner(&self, id: &str, approve: bool) -> R<()> {
        let Some(wish) = self.data().wishes.iter().find(|w| w.id == id && w.stand == Stand::Open).cloned() else {
            return err("Dieser Wunsch ist schon entschieden.");
        };
        let ident = wish.ding.ident();
        if approve {
            match (&wish.playlist, wish.ding.art) {
                (Some(p), Art::Track) => {
                    self.song_to_playlist(&p.id, &wish.ding).await?;
                }
                (None, Art::Track) => return err("Dem Wunsch fehlt die Playlist."),
                _ => {
                    self.pool_add(wish.ding.clone())?;
                    self.put(&wish.ding, &wish.category, &wish.id, false, &[]).await?;
                }
            }
        }
        let mut d = self.data();
        let now = now_secs();
        for w in d.wishes.iter_mut().filter(|w| w.stand == Stand::Open && w.ding.ident() == ident && w.playlist == wish.playlist) {
            w.stand = if approve { Stand::Approved } else { Stand::Rejected };
            w.decided = now;
        }
        self.save(&d, &[File::Wishes], Grund::Entscheidung);
        Ok(())
    }

    /// Alle offenen freigeben; (freigegeben, erster Fehler)
    pub async fn approve_all(&self) -> (usize, Option<String>) {
        let _work = self.work.lock().await;
        let open: Vec<String> = self.data().wishes.iter().filter(|w| w.stand == Stand::Open).map(|w| w.id.clone()).collect();
        let (mut done, mut problem) = (0, None);
        for id in open {
            // (gleiche Wünsche sind mit dem ersten schon entschieden)
            if !self.data().wishes.iter().any(|w| w.id == id && w.stand == Stand::Open) {
                continue;
            }
            match self.decide_inner(&id, true).await {
                Ok(()) => done += 1,
                Err(e) => problem = problem.or(Some(e.text())),
            }
        }
        (done, problem)
    }

    /// Eine Freigabe zurücknehmen: aus dem Vorrat und von der Startseite; Songs aus den Playlists des Kindes, außer
    /// ihr Album oder Künstler ist weiter erlaubt
    pub async fn revoke(&self, id: &str) -> R<()> {
        let _work = self.work.lock().await;
        let wish = {
            let d = self.data();
            d.wishes.iter().chain(&d.archive).find(|w| w.id == id && w.stand == Stand::Approved).cloned()
        };
        let Some(wish) = wish else { return err("Diese Freigabe gibt es nicht mehr.") };
        let ident = wish.ding.ident();
        if wish.ding.art == Art::Track {
            let still = track_source_allowed(&self.data(), &self.on_box(), &wish.ding);
            if !still {
                let targets: HashSet<String> = {
                    let d = self.data();
                    d.wishes.iter().chain(&d.archive).filter(|w| w.stand == Stand::Approved && w.ding.ident() == ident).filter_map(|w| w.playlist.as_ref().map(|p| p.id.clone())).collect()
                };
                let mut all = targets.clone();
                all.extend(self.info().await.targets.into_iter().map(|t| t.id));
                for list in all {
                    match self.songs(&list).await {
                        Ok(songs) if songs.iter().any(|s| s.key == wish.ding.key) => self.out_of_playlist(&list, &wish.ding.key).await?,
                        Ok(_) => {}
                        // (eine inzwischen gelöschte Playlist hält das Zurücknehmen nicht auf)
                        Err(Fehler::Gesperrt) => return Err(Fehler::Gesperrt),
                        Err(e) => log::info!("Freigabe zurücknehmen: {}", e.text()),
                    }
                }
            }
        } else {
            self.remove_own(&ident, false).await?;
        }
        let mut d = self.data();
        if wish.ding.art != Art::Track {
            d.pool.retain(|p| p.ding.ident() != ident);
        }
        let now = now_secs();
        for w in d.wishes.iter_mut().filter(|w| w.stand == Stand::Approved && w.ding.ident() == ident) {
            w.stand = Stand::Revoked;
            w.decided = now;
        }
        d.archive.retain(|w| w.ding.ident() != ident);
        self.save(&d, &[File::Wishes, File::Pool], Grund::Zurueck);
        Ok(())
    }

    /// Aus der Liste nehmen: einer, alle entschiedenen (`decided`) oder alle abgelehnten (`rejected`).
    /// Freigaben wandern ins Archiv (dort weiter zurücknehmbar)
    pub fn forget(&self, what: &str) -> usize {
        let hit = |w: &Wish| {
            w.stand != Stand::Open
                && match what {
                    "decided" => true,
                    "rejected" => w.stand != Stand::Approved,
                    id => w.id == id,
                }
        };
        self.archive_where(hit)
    }

    fn archive_where(&self, hit: impl Fn(&Wish) -> bool) -> usize {
        let mut d = self.data();
        let (gone, stay): (Vec<Wish>, Vec<Wish>) = std::mem::take(&mut d.wishes).into_iter().partition(hit);
        d.wishes = stay;
        let n = gone.len();
        d.archive.extend(gone.into_iter().filter(|w| w.stand == Stand::Approved));
        let over = d.archive.len().saturating_sub(MAX_ARCHIVE);
        d.archive.drain(..over);
        if n > 0 {
            self.save(&d, &[File::Wishes], Grund::Aufraeumen);
        }
        n
    }

    /// Entschiedenes nach einem Vierteljahr ins Archiv, und nie mehr als `MAX_DECIDED`
    fn tidy(&self) {
        let now = now_secs();
        let limit = {
            let mut when: Vec<u64> = self.data().wishes.iter().filter(|w| w.stand != Stand::Open).map(|w| w.decided).collect();
            when.sort_unstable_by(|a, b| b.cmp(a));
            when.get(MAX_DECIDED).copied().unwrap_or(0)
        };
        self.archive_where(|w| w.stand != Stand::Open && (w.decided + 91 * DAY < now || w.decided <= limit));
    }

    // ---------- Playlists ----------

    /// Nummern der Playlists auf der Box und im Vorrat
    fn playlists_der_box(&self) -> HashSet<String> {
        let media = self.library().0;
        let box_ = media.items.iter().filter_map(|i| Ding::from_source(&i.source, "", "", "")).filter(|d| d.art == Art::Playlist).map(|d| d.key);
        box_.chain(self.data().pool.iter().filter(|p| p.ding.art == Art::Playlist).map(|p| p.ding.key.clone())).collect()
    }

    /// Playlists des Kontos (höchstens alle zehn Minuten neu)
    async fn refresh_mine(&self, gilt: Duration) -> R<()> {
        let konto = crate::spotify_konto::load(&self.config.spotify.konto_file).map_or(0, |k| k.verbunden);
        let kannte = self.playlists_der_box();
        // (kam seitdem eine dazu, sieht die Box nach, ob sie zum Konto gehört)
        if self.data().mine.as_ref().is_some_and(|m| {
            m.konto == konto && m.at.elapsed() < gilt && (m.at.elapsed() < MEINE_FRISCH || kannte.iter().all(|k| m.kannte.contains(k) || m.lists.iter().any(|(i, _)| i == k)))
        }) {
            return Ok(());
        }
        let me = self.ich().await?;
        let mut lists = Vec::new();
        let mut all = Vec::new();
        for page in 0..10 {
            let v = self.account(reqwest::Method::GET, &format!("/me/playlists?limit=50&offset={}", page * 50), None).await?;
            for p in v["items"].as_array().into_iter().flatten() {
                if let Some(id) = p["id"].as_str().filter(|i| valid_spotify_id(i)) {
                    let mine = p["owner"]["id"].as_str() == Some(&me) || p["collaborative"].as_bool() == Some(true);
                    lists.push((id.to_string(), mine));
                    all.extend(ding(p, Art::Playlist).map(|d| MyList {
                        by_spotify: d.spotify_own_playlist() || p["owner"]["id"].as_str() == Some("spotify"),
                        own: p["owner"]["id"].as_str() == Some(&me),
                        owner: text(&p["owner"]["display_name"], 200),
                        tracks: spotify_search::playlist_len(p),
                        via_sync: false,
                        id: d.key,
                        name: d.name,
                        cover: d.cover,
                    }));
                }
            }
            if !v["next"].is_string() {
                all.sort_by_key(|l| !l.own);
                self.data().mine = Some(Mine { at: Instant::now(), konto, kannte, lists, all });
                return Ok(());
            }
        }
        // (mehr als 500 Playlists: die Liste ist nicht vollständig, also nichts daraus schließen)
        err("Zu viele Playlists")
    }

    /// Eltern: „Meine Playlists“, die eigenen zuerst
    pub async fn my_playlists(&self) -> R<Vec<MyList>> {
        self.refresh_mine(MEINE_FRISCH).await?;
        let sync = crate::spotify_sync::SyncSettings::load(&self.config.spotify.sync_file).clamped();
        let prefix = sync.prefix.to_lowercase();
        let mut lists: Vec<MyList> = self.data().mine.iter().flat_map(|m| m.all.iter()).cloned().collect();
        for l in &mut lists {
            l.via_sync = sync.enabled && l.name.to_lowercase().starts_with(&prefix);
        }
        Ok(lists)
    }

    pub async fn info(&self) -> ListsInfo {
        let s = self.settings();
        if !s.playlists && !s.tracks {
            return ListsInfo::default();
        }
        if let Err(e) = self.refresh_mine(MEINE_GELTEN).await {
            log::info!("Playlists des Kontos: {}", e.text());
        }
        let (media, _) = self.library();
        let d = self.data();
        let owned = |id: &str| d.mine.as_ref().is_some_and(|m| m.lists.iter().any(|(i, mine)| i == id && *mine));
        let mut targets: Vec<TargetList> = Vec::new();
        for i in &media.items {
            if let Some(x) = Ding::from_source(&i.source, &i.title, "", &i.cover)
                && x.art == Art::Playlist
                && (owned(&x.key) || i.kid.as_ref().is_some_and(|k| k.own))
            {
                targets.push(TargetList { id: x.key, name: x.name, cover: x.cover, kid: i.kid.is_some() });
            }
        }
        for p in d.pool.iter().filter(|p| p.ding.art == Art::Playlist) {
            if (p.own || owned(&p.ding.key)) && !targets.iter().any(|t| t.id == p.ding.key) {
                targets.push(TargetList { id: p.ding.key.clone(), name: p.ding.name.clone(), cover: p.ding.cover.clone(), kid: false });
            }
        }
        let today = day(now_secs());
        let made = d.lists.created.iter().filter(|c| day(c.at) == today).count();
        ListsInfo {
            on: s.playlists,
            create: s.playlist_create,
            tracks: s.tracks,
            left: usize::from(s.playlists_per_day).saturating_sub(made),
            targets,
            deletable: if s.playlist_delete { d.lists.created.iter().filter(|c| !c.gone).map(|c| c.id.clone()).collect() } else { Vec::new() },
        }
    }

    /// Kind: neue Playlist im Konto, gleich auf der Startseite
    pub async fn create(&self, name: &str, category: &str) -> R<Put> {
        let _work = self.work.lock().await;
        let s = self.settings();
        if !s.playlist_create {
            return err("Ausgeschaltet");
        }
        let name: String = crate::search::clean(name, 40).split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() || !CATEGORIES.contains(&category) {
            return err("Bitte einen Namen eingeben.");
        }
        let today = day(now_secs());
        {
            let d = self.data();
            let made: Vec<&Created> = d.lists.created.iter().filter(|c| day(c.at) == today).collect();
            // (doppelt getippt: nicht zweimal dieselbe)
            if made.iter().any(|c| !c.gone && norm(&c.name) == norm(&name)) {
                return Ok(Put::Already);
            }
            if made.len() >= usize::from(s.playlists_per_day) {
                return Err(Fehler::Grenze);
            }
        }
        let v = self.account(reqwest::Method::POST, "/me/playlists", Some(json!({ "name": name, "public": false, "description": "Auf der Kinderbox angelegt" }))).await?;
        let Some(id) = v["id"].as_str().filter(|i| valid_spotify_id(i)).map(str::to_string) else { return err("Spotify hat keine Playlist angelegt.") };
        let ding = Ding::new(Art::Playlist, &id, &name, "", "");
        let pool_id = new_id("p_");
        {
            let mut d = self.data();
            d.lists.created.push(Created { id: id.clone(), name: name.clone(), at: now_secs(), gone: false });
            d.pool.push(PoolEntry { id: pool_id.clone(), ding: ding.clone(), added: now_secs(), albums: None, albums_at: 0, singles: false, mehr: false, own: true });
            if let Some(m) = &mut d.mine {
                m.lists.push((id.clone(), true));
            }
            self.save(&d, &[File::Lists, File::Pool], Grund::Freigabe);
        }
        self.put(&ding, category, &pool_id, true, &[]).await?;
        self.event(&mut self.data(), "created", &ding, category, "");
        Ok(Put::Added)
    }

    /// Songs einer Playlist (höchstens 200, zehn Minuten gemerkt)
    pub async fn songs(&self, playlist: &str) -> R<Vec<Ding>> {
        if !valid_spotify_id(playlist) {
            return err("Unbekannte Playlist");
        }
        if let Some((Some(at), songs)) = self.data().songs.get(playlist)
            && at.elapsed() < Duration::from_secs(600)
        {
            return Ok(songs.clone());
        }
        let fields = "items(item(id,type,name,artists(id,name),album(id,images))),next";
        let mut out = Vec::new();
        while out.len() < MAX_SONGS {
            let offset = out.len();
            let v = self.account(reqwest::Method::GET, &format!("/playlists/{playlist}/items?{}&limit=50&offset={offset}", spotify_api::query(&[("fields", fields)])), None).await?;
            let page = v["items"].as_array().cloned().unwrap_or_default();
            out.extend(page.iter().map(|e| ding(&e["item"], Art::Track)));
            if page.is_empty() || !v["next"].is_string() {
                break;
            }
        }
        let songs: Vec<Ding> = out.into_iter().flatten().collect();
        self.data().songs.insert(playlist.into(), (Some(Instant::now()), songs.clone()));
        Ok(songs)
    }

    /// Nummer des verbundenen Kontos (einmal je Anmeldung gefragt)
    async fn ich(&self) -> R<String> {
        let Some(konto) = crate::spotify_konto::load(&self.config.spotify.konto_file) else { return err("Das Spotify-Konto ist nicht verbunden.") };
        if let Some((seit, id)) = &self.data().ich
            && *seit == konto.verbunden
        {
            return Ok(id.clone());
        }
        let me = self.account(reqwest::Method::GET, "/me", None).await?;
        let Some(id) = me["id"].as_str().filter(|i| !i.is_empty()).map(str::to_string) else { return err("Spotify nennt das Konto nicht.") };
        self.data().ich = Some((konto.verbunden, id.clone()));
        Ok(id)
    }

    /// Alle Titel einer Playlist für die Titelliste, in ihrer Reihenfolge. `alt`: die gemerkte; hat sie sich nicht
    /// geändert, kostet das Nachsehen eine einzige Anfrage, sonst höchstens drei (dazu einmal das Konto). None auch, solange von einer langen
    /// noch Titel fehlen ([`Suche::playlist_unfertig`]). Fremde Playlists kommen von der öffentlichen Seite.
    pub async fn playlist_titel(&self, id: &str, alt: Option<crate::titel::Playlist>) -> Option<crate::titel::Playlist> {
        let aenderungen = self.data().aenderungen;
        let neu = match self.eigene_playlist(id, alt.as_ref()).await {
            Ok(Some(p)) => Some(p),
            Ok(None) => crate::titel::fremde_playlist(&self.http, &self.config.cache_dir, id).await,
            Err(e) => {
                log::info!("Titel einer Playlist: {}", e.text());
                // (eine gemerkte eigene nicht durch die öffentliche ersetzen: die lässt sich nicht sortieren)
                if alt.as_ref().is_some_and(|a| a.eigen) { None } else { crate::titel::fremde_playlist(&self.http, &self.config.cache_dir, id).await }
            }
        }?;
        // (inzwischen hat die Box selbst etwas geändert: Die Antwort kann von davor sein)
        if self.data().aenderungen != aenderungen {
            return None;
        }
        crate::titel::playlist_merken(&self.config.cache_dir, id, &neu);
        Some(neu)
    }

    /// None: gehört jemand anderem
    async fn eigene_playlist(&self, id: &str, alt: Option<&crate::titel::Playlist>) -> R<Option<crate::titel::Playlist>> {
        let ich = self.ich().await?;
        let kopf = self.account(reqwest::Method::GET, &format!("/playlists/{id}?{}", spotify_api::query(&[("fields", "snapshot_id,owner(id)")])), None).await?;
        if kopf["owner"]["id"].as_str() != Some(&ich) {
            return Ok(None);
        }
        let stand = kopf["snapshot_id"].as_str().unwrap_or_default().to_string();
        let geprueft = now_secs();
        if let Some(a) = alt.filter(|a| a.eigen && !stand.is_empty() && a.stand == stand) {
            return Ok(Some(crate::titel::Playlist { geprueft, ..a.clone() }));
        }
        // Wer tippt, holt höchstens zwei Seiten; bei mehr als 100 Titeln liest der Hintergrund den Rest
        if crate::titel::teil_gemerkt(&self.config.cache_dir, id).is_none_or(|t| t.stand != stand) {
            crate::titel::teil_merken(&self.config.cache_dir, id, Some(&crate::titel::Teil { stand, eintraege: Vec::new() }));
        }
        // (vorher vormerken: Kommt eine Pause oder das Zeitlimit dazwischen, liest der Hintergrund weiter)
        if !self.playlist_unfertig(id) {
            self.data().playlists_offen.push(id.into());
        }
        for _ in 0..2 {
            if let Some(p) = self.playlist_seite(id).await? {
                self.data().playlists_offen.retain(|i| i != id);
                return Ok(Some(crate::titel::Playlist { geprueft, ..p }));
            }
        }
        Err(Fehler::Spaeter)
    }

    /// Die nächste Seite einer angefangenen Playlist, eine Anfrage. Some: Das war die letzte
    async fn playlist_seite(&self, id: &str) -> R<Option<crate::titel::Playlist>> {
        let cache = &self.config.cache_dir;
        let Some(mut teil) = crate::titel::teil_gemerkt(cache, id) else { return Ok(None) };
        let fields = spotify_api::query(&[("fields", "items(is_local,item(name,is_playable)),next")]);
        let da = teil.eintraege.len();
        if da >= 2000 {
            self.data().playlists_offen.retain(|i| i != id);
            return err("Die Playlist ist zu lang.");
        }
        let v = self.account(reqwest::Method::GET, &format!("/playlists/{id}/items?{fields}&market=DE&limit=50&offset={da}"), None).await?;
        // (Kind und Hintergrund lesen dieselbe: Der andere war schneller)
        if crate::titel::teil_gemerkt(cache, id).is_none_or(|t| t.stand != teil.stand || t.eintraege.len() != da) {
            return Ok(None);
        }
        let seite = v["items"].as_array().cloned().unwrap_or_default();
        let ende = seite.is_empty() || !v["next"].is_string();
        teil.eintraege.extend(seite);
        if ende {
            crate::titel::teil_merken(cache, id, None);
            // (`geprueft` 0: Beim nächsten Antippen sieht die Box nach, ob sie sich inzwischen geändert hat)
            return Ok(Some(crate::titel::Playlist { lieder: crate::titel::lieder(&teil.eintraege), eigen: true, stand: teil.stand, geprueft: 0 }));
        }
        crate::titel::teil_merken(cache, id, Some(&teil));
        Ok(None)
    }

    /// Nach dem Einschalten: angefangene Playlists, die es auf der Box noch gibt, weiterlesen
    fn playlists_vormerken(&self) {
        let offen: Vec<String> = self.playlists_der_box().into_iter().filter(|id| crate::titel::teil_gemerkt(&self.config.cache_dir, id).is_some()).collect();
        self.data().playlists_offen = offen;
    }

    /// Fehlen von dieser Playlist noch Titel?
    pub fn playlist_unfertig(&self, id: &str) -> bool {
        self.data().playlists_offen.iter().any(|i| i == id)
    }

    /// Warten, bis der Hintergrund eine angefangene Playlist zu Ende gelesen hat (fragt Spotify nicht). None: Es fehlte
    /// nichts, oder er hat aufgegeben
    pub async fn playlist_abwarten(&self, id: &str) -> Option<crate::titel::Playlist> {
        let stand = crate::titel::teil_gemerkt(&self.config.cache_dir, id)?.stand;
        while self.playlist_unfertig(id) {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        crate::titel::playlist_gemerkt(&self.config.cache_dir, id).filter(|p| p.eigen && (p.stand == stand || p.stand.is_empty() && p.geprueft == 0))
    }

    /// Hintergrund: eine Seite der ersten angefangenen Playlist. false: Es gibt keine
    pub(crate) async fn playlist_schritt(&self) -> bool {
        let Some(id) = self.data().playlists_offen.first().cloned() else { return false };
        if spotify_api::gesperrt(Bereich::Playlists).is_some() {
            return false;
        }
        let fertig = match self.playlist_seite(&id).await {
            Ok(Some(p)) => {
                crate::titel::playlist_merken(&self.config.cache_dir, &id, &p);
                true
            }
            // (inzwischen hat sie jemand beim Antippen zu Ende gelesen)
            Ok(None) => crate::titel::teil_gemerkt(&self.config.cache_dir, &id).is_none(),
            Err(Fehler::Gesperrt | Fehler::Spaeter) => false,
            // (nicht immer wieder: beim nächsten Antippen weiter)
            Err(e) => {
                log::info!("Titel einer Playlist: {}", e.text());
                true
            }
        };
        if fertig {
            self.data().playlists_offen.retain(|i| *i != id);
        }
        true
    }

    /// Einen Titel einer eigenen Playlist bei Spotify verschieben. Ergebnis: der neue Stand
    pub async fn umsortieren(&self, id: &str, von: u32, vor: u32, stand: &str) -> R<String> {
        let _work = self.work.lock().await;
        if !self.settings().playlist_sort {
            return err("Ausgeschaltet");
        }
        let mut body = json!({ "range_start": von, "insert_before": vor, "range_length": 1 });
        if !stand.is_empty() {
            body["snapshot_id"] = stand.into();
        }
        let v = self.account(reqwest::Method::PUT, &format!("/playlists/{id}/items"), Some(body)).await?;
        let mut d = self.data();
        // (welche Songs darin sind, weiß die Box noch: Das braucht sie, wenn das Kind gleich einen herausnimmt)
        if let Some((at, _)) = d.songs.get_mut(id) {
            *at = None;
        }
        // (was der Hintergrund gerade liest, ist jetzt veraltet und darf die neue Reihenfolge nicht ersetzen)
        d.playlists_offen.retain(|i| i != id);
        crate::titel::teil_merken(&self.config.cache_dir, id, None);
        // (das Bild einer Playlist entsteht aus ihren ersten Songs)
        d.covers_due.insert(id.into(), Instant::now() + Duration::from_secs(60));
        Ok(v["snapshot_id"].as_str().unwrap_or_default().to_string())
    }

    /// Darf die Box mit dem verbundenen Konto Playlists ändern?
    pub fn darf_sortieren(&self) -> bool {
        use crate::spotify_konto::{SCOPE_WRITE, SCOPE_WRITE_PUBLIC};
        crate::spotify_konto::load(&self.config.spotify.konto_file).is_some_and(|k| {
            self.config.simulate || [SCOPE_WRITE, SCOPE_WRITE_PUBLIC].iter().all(|r| k.scopes.split(' ').any(|h| h == *r))
        })
    }

    /// Songs eines erfundenen Albums, als hätte das Kind sie gesehen
    #[cfg(test)]
    pub fn offered_alle(&self, album: &str, n: usize) {
        let mut d = self.data();
        for lied in 1..=n {
            let ding = Ding { album: album.into(), ..Ding::new(Art::Track, &format!("{album}Lied{lied}"), &format!("Lied {lied}"), "", "") };
            d.offered.insert(ding.ident(), (now_secs(), ding));
        }
    }

    async fn song_to_playlist(&self, playlist: &str, song: &Ding) -> R<Put> {
        if self.songs(playlist).await?.iter().any(|s| s.key == song.key) {
            return Ok(Put::Already);
        }
        let vorher = crate::titel::playlist_gemerkt(&self.config.cache_dir, playlist);
        self.account(reqwest::Method::POST, &format!("/playlists/{playlist}/items"), Some(json!({ "uris": [format!("spotify:track:{}", song.key)] }))).await?;
        let mut d = self.data();
        if let Some((_, songs)) = d.songs.get_mut(playlist) {
            songs.push(song.clone());
        }
        let geaendert = vorher.map(|mut p| {
            p.anhaengen(&song.name);
            p
        });
        self.titelliste_anpassen(&mut d, playlist, geaendert, false);
        d.covers_due.insert(playlist.into(), Instant::now() + Duration::from_secs(60));
        Ok(Put::Added)
    }

    /// Die Box hat an einer Playlist etwas geändert: Das gilt gleich auch für die gemerkte Titelliste, ohne zu fragen.
    /// `geaendert` None: Es ist nicht zu erkennen, wie sie jetzt aussieht
    fn titelliste_anpassen(&self, d: &mut Data, id: &str, geaendert: Option<crate::titel::Playlist>, von_vorn: bool) {
        use crate::titel;
        let cache = &self.config.cache_dir;
        d.aenderungen += 1;
        match geaendert {
            Some(p) => titel::playlist_merken(cache, id, &p),
            None => titel::playlist_vergessen(cache, id),
        }
        // Eine angefangene liest der Hintergrund weiter (Hinzugefügtes steht am Ende); was gerade unterwegs ist, gilt nicht
        if let Some(mut teil) = titel::teil_gemerkt(cache, id) {
            teil.stand.clear();
            if von_vorn {
                teil.eintraege.clear();
            }
            titel::teil_merken(cache, id, Some(&teil));
        }
    }

    async fn out_of_playlist(&self, playlist: &str, song: &str) -> R<()> {
        let vorher = crate::titel::playlist_gemerkt(&self.config.cache_dir, playlist);
        self.account(reqwest::Method::DELETE, &format!("/playlists/{playlist}/items"), Some(json!({ "items": [{ "uri": format!("spotify:track:{song}") }] }))).await?;
        let mut d = self.data();
        let mut weg = Vec::new();
        if let Some((_, songs)) = d.songs.get_mut(playlist) {
            weg = songs.extract_if(.., |s| s.key == song).collect();
        }
        let geaendert = vorher.zip(weg.first()).and_then(|(mut p, s)| p.herausnehmen(&s.name, weg.len()).then_some(p));
        self.titelliste_anpassen(&mut d, playlist, geaendert, true);
        d.covers_due.insert(playlist.into(), Instant::now() + Duration::from_secs(60));
        Ok(())
    }

    /// Kind: ein erlaubter Song in eine seiner Playlists
    pub async fn put_track(&self, ident: &str, playlist: &str) -> R<Put> {
        let _work = self.work.lock().await;
        let Some(song) = self.offered(ident).filter(|d| d.art == Art::Track) else { return err("Nicht angeboten") };
        if !self.settings().tracks || !track_allowed(&self.data(), &self.on_box(), &song) {
            return err("Noch nicht erlaubt");
        }
        if !self.info().await.targets.iter().any(|t| t.id == playlist) {
            return err("Keine passende Playlist");
        }
        self.song_to_playlist(playlist, &song).await
    }

    /// In welchen seiner Playlists ist der Song schon?
    pub async fn containing(&self, song: &str) -> HashSet<String> {
        let mut out = HashSet::new();
        for t in self.info().await.targets {
            match self.songs(&t.id).await {
                Ok(songs) if songs.iter().any(|s| s.key == song) => drop(out.insert(t.id)),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        out
    }

    /// Kind: ein Song aus einer Playlist, die es selbst geholt hat
    pub async fn take_out(&self, playlist: &str, song: &str) -> R<()> {
        let _work = self.work.lock().await;
        if !valid_spotify_id(song) || !self.settings().tracks || !self.info().await.targets.iter().any(|t| t.id == playlist && t.kid) {
            return err("Das geht mit dieser Playlist nicht.");
        }
        self.out_of_playlist(playlist, song).await
    }

    /// Kind: eine selbst angelegte Playlist ganz löschen
    pub async fn delete(&self, playlist: &str) -> R<()> {
        let _work = self.work.lock().await;
        if !self.info().await.deletable.iter().any(|i| i == playlist) {
            return err("Diese Playlist hat das Kind nicht selbst angelegt.");
        }
        let uris = spotify_api::query(&[("uris", &format!("spotify:playlist:{playlist}"))]);
        self.account(reqwest::Method::DELETE, &format!("/me/library?{uris}"), None).await?;
        self.gone(playlist).await
    }

    /// Eine vom Kind angelegte Playlist gibt es nicht mehr
    async fn gone(&self, playlist: &str) -> R<()> {
        let ident = format!("playlist:{playlist}");
        self.remove_own(&ident, false).await?;
        let mut d = self.data();
        d.pool.retain(|p| p.ding.ident() != ident);
        for c in d.lists.created.iter_mut().filter(|c| c.id == playlist) {
            c.gone = true;
        }
        d.songs.remove(playlist);
        if let Some(m) = &mut d.mine {
            m.lists.retain(|(i, _)| i != playlist);
        }
        self.save(&d, &[File::Pool, File::Lists], Grund::Freigabe);
        Ok(())
    }

    // ---------- Reihenfolge der Startseite ----------

    pub fn order(&self) -> Order {
        self.data().order.clone()
    }

    /// Eltern-App: neue Reihenfolge eines Reiters (leer: wieder von A bis Z). Falsch: steht nicht auf der Karte
    pub fn set_order_eltern(&self, tab: &str, keys: Vec<String>) -> bool {
        let mut d = self.data();
        if keys.is_empty() {
            d.order.remove(tab);
        } else {
            d.order.insert(tab.into(), keys.into_iter().take(MAX_ITEMS).collect());
            let gilt = d.order.entry(ELTERN.into()).or_default();
            if !gilt.iter().any(|t| t == tab) {
                gilt.push(tab.into());
            }
        }
        self.save(&d, &[File::Order], Grund::Reihenfolge)
    }

    /// Das Kind darf nicht mehr sortieren: Seine Reihenfolge bleibt stehen, die Eltern machen damit weiter
    pub fn order_uebernehmen(&self) {
        let mut d = self.data();
        let tabs: Vec<String> = CATEGORIES.iter().filter(|c| d.order.contains_key(**c)).map(|c| c.to_string()).collect();
        d.order.insert(ELTERN.into(), tabs);
        self.save(&d, &[File::Order], Grund::Reihenfolge);
    }

    /// Neue Reihenfolge eines Reiters (leer: wieder von A bis Z)
    pub fn set_order(&self, tab: &str, keys: Vec<String>) {
        let mut d = self.data();
        if keys.is_empty() {
            d.order.remove(tab);
        } else {
            d.order.insert(tab.into(), keys.into_iter().take(MAX_ITEMS).collect());
        }
        self.save(&d, &[File::Order], Grund::Reihenfolge);
    }

    // ---------- Sichern ----------

    /// Was `restore` ersetzt
    pub fn dateien(&self) -> Vec<PathBuf> {
        ["suche-vorrat.json", "wuensche.json", "wuensche-archiv.json", "suche-playlists.json", "startreihenfolge.json"].iter().map(|n| self.config.data_dir.join(n)).collect()
    }

    pub fn backup(&self) -> Value {
        let d = self.data();
        json!({ "pool": d.pool, "wishes": d.wishes, "archive": d.archive, "lists": d.lists, "order": d.order })
    }

    /// Err: passt nicht, nichts geändert. Ok(false): gilt, steht aber nicht (ganz) auf der Karte
    pub fn restore(&self, v: &Value) -> Result<bool, String> {
        fn part<T: serde::de::DeserializeOwned + Default>(v: &Value) -> Result<T, String> {
            if v.is_null() { Ok(T::default()) } else { serde_json::from_value(v.clone()).map_err(|e| format!("Suche: {e}")) }
        }
        let (mut pool, mut wishes, mut archive): (Vec<PoolEntry>, Vec<Wish>, Vec<Wish>) = (part(&v["pool"])?, part(&v["wishes"])?, part(&v["archive"])?);
        let (lists, order): (Lists, Order) = (part(&v["lists"])?, part(&v["order"])?);
        pool.retain(|p| valid(&p.ding));
        wishes.retain(|w| valid(&w.ding) && CATEGORIES.contains(&w.category.as_str()));
        archive.retain(|w| valid(&w.ding));
        pool.truncate(MAX_POOL);
        wishes.truncate(MAX_DECIDED + MAX_OPEN);
        archive.truncate(MAX_ARCHIVE);
        let mut d = self.data();
        (d.pool, d.wishes, d.archive, d.lists, d.order) = (pool, wishes, archive, lists, order);
        // (die Playlists aus dem Backup gleich einmal prüfen)
        d.lists.geprueft = 0;
        Ok(self.save(&d, &[File::Pool, File::Wishes, File::Lists, File::Order], Grund::Freigabe))
    }

    // ---------- Im Hintergrund ----------

    /// Wessen Alben als Nächstes dran sind: erst neue Künstler, dann der, bei dem es am längsten her ist
    fn next_artist(&self) -> Option<String> {
        let now = now_secs();
        self.data().pool.iter().filter(|p| p.ding.art == Art::Artist && (!p.singles || p.albums_at + WOCHE < now)).min_by_key(|p| (p.singles, p.albums_at)).map(|p| p.ding.key.clone())
    }

    /// `complete`: Das sind alle Alben. Sonst bleiben die, die schon da waren.
    pub(crate) fn keep_albums(&self, artist: &str, mut albums: Vec<Album>, complete: bool) {
        let mut d = self.data();
        let Some(p) = d.pool.iter_mut().find(|p| p.ding.art == Art::Artist && p.ding.key == artist) else { return };
        if !complete {
            let da: HashSet<String> = albums.iter().map(|a| a.id.clone()).collect();
            albums.extend(p.albums.take().unwrap_or_default().into_iter().filter(|a| !da.contains(&a.id)));
        }
        albums.truncate(MAX_ALBUMS);
        (p.mehr, p.singles, p.albums_at) = (!complete && albums.len() < MAX_ALBUMS, true, now_secs());
        p.albums = Some(albums);
        self.save(&d, &[File::Pool], Grund::Freigabe);
    }

    /// Das Kind hat einen freigegebenen Künstler geöffnet oder ist am Ende seiner Alben: die nächsten holen
    pub async fn mehr_alben(&self, artist: &str) -> R<PoolEntry> {
        let eintrag = || self.data().pool.iter().find(|p| p.ding.art == Art::Artist && p.ding.key == artist).cloned();
        let zahl = |p: &PoolEntry| p.albums.as_ref().map_or(0, Vec::len);
        let Some(vorher) = eintrag() else { return err("Nicht mehr freigegeben") };
        // (ist der angefangene Rest zu alt, beginnt er von vorn: Dann bringt die erste Seite nichts Neues)
        for _ in 0..3 {
            let (alben, alle) = crate::kuenstler::naechste_seite(&self.http, &self.keys()?, &self.config.cache_dir, artist).await?;
            self.keep_albums(artist, alben, alle);
            if alle || eintrag().is_none_or(|p| !p.mehr || zahl(&p) > zahl(&vorher)) {
                break;
            }
        }
        eintrag().ok_or(Fehler::Text("Nicht mehr freigegeben".into()))
    }

    /// Selbst angelegte Playlists, die im Konto fehlen, auch von der Box nehmen
    async fn prune(&self) -> R<()> {
        self.refresh_mine(MEINE_FRISCH).await?;
        let missing: Vec<String> = {
            let d = self.data();
            let Some(m) = &d.mine else { return Ok(()) };
            d.lists.created.iter().filter(|c| !c.gone && c.at + 3600 < now_secs() && !m.lists.iter().any(|(i, _)| *i == c.id)).map(|c| c.id.clone()).collect()
        };
        for id in missing {
            log::info!("Eine Playlist des Kindes gibt es bei Spotify nicht mehr");
            self.gone(&id).await?;
        }
        Ok(())
    }

    /// Einmal am Tag genügt, auch über das Ausschalten hinaus. Es zählt nur, wenn es geklappt hat; liegt der Zeitpunkt
    /// in der Zukunft, ging die Uhr falsch.
    fn pruefen_faellig(&self) -> bool {
        let d = self.data();
        let (jetzt, zuletzt) = (now_secs(), d.lists.geprueft);
        d.lists.created.iter().any(|c| !c.gone) && (zuletzt > jetzt || jetzt - zuletzt >= DAY)
    }

    async fn taeglich_pruefen(&self) {
        if !self.pruefen_faellig() || spotify_api::gesperrt(Bereich::Playlists).is_some() || !crate::spotify_anfragen::frei() {
            return;
        }
        match self.prune().await {
            Ok(()) => {
                let mut d = self.data();
                d.lists.geprueft = now_secs();
                self.save(&d, &[File::Lists], Grund::Freigabe);
            }
            // (in einer Stunde oder nach dem nächsten Einschalten noch einmal)
            Err(e) => log::info!("Playlists des Kindes: {}", e.text()),
        }
    }

    /// Bild einer Playlist neu lesen (es entsteht aus den ersten Songs)
    async fn refresh_cover(&self, playlist: &str) -> R<()> {
        let v = self.account(reqwest::Method::GET, &format!("/playlists/{playlist}?{}", spotify_api::query(&[("fields", "images")])), None).await?;
        let cover = spotify_search::cover(&v["images"]);
        if cover.is_empty() {
            return Ok(());
        }
        let ident = format!("playlist:{playlist}");
        {
            let mut d = self.data();
            for p in d.pool.iter_mut().filter(|p| p.ding.ident() == ident) {
                p.ding.cover = cover.clone();
            }
            self.save(&d, &[File::Pool], Grund::Freigabe);
        }
        self.change(crate::diagnose::ereignis::Ausloeser::Abgleich, |media, _| {
            for i in media.items.iter_mut().filter(|i| i.kid.is_some() && i.source.ident() == ident) {
                i.cover = cover.clone();
            }
            Ok(())
        })
        .await
    }

    /// Ein Schritt des Vorrats: neue Alben eines freigegebenen Künstlers, sonst die Titelzahl eines Albums. Geht es gerade
    /// nicht (Budget, Pause), bleibt er still und beim nächsten Mal dran.
    async fn vorrat_schritt(&self, tried: &mut HashSet<String>) {
        use crate::kuenstler::Woher;
        // (Playlists und Abos gehen vor)
        if crate::spotify_anfragen::abgleich_wartet(None) {
            return;
        }
        let Ok(keys) = self.keys() else { return };
        // Was Kinder und Eltern geöffnet haben, zuerst; Abos auch, während der Vorrat nach einer Pause noch ruht
        if crate::kuenstler::offen() > 0 {
            let abos: HashSet<String> = self.library().1.abos.into_iter().map(|a| a.id).collect();
            let abo = |w: &Woher| matches!(w, Woher::Kuenstler(id) if abos.contains(id));
            let mut gelesen = None;
            if crate::spotify_anfragen::frei_in(SpotifyVon::Abgleich) == 0 {
                gelesen = crate::spotify_anfragen::fuer(SpotifyVon::Abgleich, crate::kuenstler::nachlesen(&self.http, &keys, &self.config.cache_dir, abo)).await;
            }
            if gelesen.is_none() && crate::spotify_anfragen::frei() {
                gelesen = crate::kuenstler::nachlesen(&self.http, &keys, &self.config.cache_dir, |w| !abo(w)).await;
            }
            match gelesen {
                Some(Ok(Some(woher))) => {
                    if abo(&woher) {
                        crate::spotify_sync::trigger_leise();
                    }
                    // (die Kachel zeigt jetzt alle)
                    let _ = self.remote.send(Remote::Reload);
                    return;
                }
                Some(Ok(None) | Err(ApiError::Blocked(_) | ApiError::Spaeter)) => return,
                Some(Err(e)) => return log::info!("Alben eines Künstlers: {}", e.text()),
                None => {}
            }
        }
        if !crate::spotify_anfragen::frei() || self.playlist_schritt().await {
            return;
        }
        if spotify_api::gesperrt(Bereich::KuenstlerAlben).is_none()
            && let Some(artist) = self.next_artist()
        {
            match crate::kuenstler::fuer_den_vorrat(&self.http, &keys, &self.config.cache_dir, &artist).await {
                Ok((albums, complete)) => self.keep_albums(&artist, albums, complete),
                Err(ApiError::Blocked(_) | ApiError::Spaeter) => {}
                Err(e) => {
                    log::info!("Alben eines Künstlers: {}", e.text());
                    // (nicht sofort wieder derselbe: morgen noch einmal)
                    let mut d = self.data();
                    for p in d.pool.iter_mut().filter(|p| p.ding.art == Art::Artist && p.ding.key == artist) {
                        (p.singles, p.albums_at) = (true, now_secs().saturating_sub(WOCHE - DAY));
                    }
                    self.save(&d, &[File::Pool], Grund::Freigabe);
                }
            }
            return;
        }
        if spotify_api::gesperrt(Bereich::Rest).is_none()
            && let Some(album) = self.uncounted(tried)
        {
            match self.count_tracks(&album).await {
                Err(Fehler::Gesperrt | Fehler::Spaeter) => return,
                Err(e) => log::info!("Titel eines freigegebenen Albums: {}", e.text()),
                Ok(()) => {}
            }
            tried.insert(album);
        }
    }

    /// Läuft die ganze Zeit: Alben der freigegebenen Künstler lesen, aufräumen
    pub async fn run(self: Arc<Self>) {
        let mut hourly: Option<Instant> = None;
        let mut tried: HashSet<String> = HashSet::new();
        // (erst fertig hochfahren)
        let start = Instant::now();
        tokio::time::sleep(Duration::from_secs(45)).await;
        let (kuenstler, offen) = self.freigegebene_kuenstler();
        crate::spotify_anfragen::eingeschaltet(start.elapsed(), kuenstler, offen);
        loop {
            if hourly.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
                hourly = Some(Instant::now());
                self.tidy();
                self.taeglich_pruefen().await;
            }
            let due: Vec<String> = self.data().covers_due.iter().filter(|(_, at)| **at <= Instant::now()).map(|(k, _)| k.clone()).collect();
            for id in due {
                self.data().covers_due.remove(&id);
                // (das Kind hat sie gerade geändert: kein Hintergrund)
                if let Err(e) = crate::spotify_anfragen::fuer(SpotifyVon::Wunsch, self.refresh_cover(&id)).await {
                    log::info!("Playlist-Bild: {}", e.text());
                }
            }
            self.vorrat_schritt(&mut tried).await;
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(u64::from(self.settings().background_seconds))) => {}
                _ = self.wake.notified() => {}
            }
        }
    }
}

/// Aus einem Backup: nur, was die Box auch selbst anlegen würde
pub fn valid(d: &Ding) -> bool {
    let item = MediaItem {
        id: "x".into(),
        artist: d.artist.clone(),
        title: d.name.clone(),
        category: CATEGORIES[0].into(),
        cover: d.cover.clone(),
        source: d.source(),
        sync: String::new(),
        kid: None,
        options: Default::default(),
    };
    crate::web::check_item(&item, false).is_ok()
}

/// Tag nach der Uhr der Box
fn day(secs: u64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(secs as i64, 0).single().map(|t| t.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

/// Die Reihenfolge, die für diesen Reiter der Startseite gerade gilt (None: von A bis Z)
pub fn geltende<'a>(order: &'a Order, tab: &str, kind_sortiert: bool) -> Option<&'a Vec<String>> {
    order.get(tab).filter(|_| kind_sortiert || order.get(ELTERN).is_some_and(|t| t.iter().any(|t| t == tab)))
}

/// Kacheln in der Reihenfolge des Kindes: neue vorn, dann wie gemerkt
pub fn in_order<T>(list: Vec<T>, keys: Option<&Vec<String>>, key: impl Fn(&T) -> String) -> Vec<T> {
    let Some(keys) = keys.filter(|k| !k.is_empty()) else { return list };
    let at: HashMap<&str, usize> = keys.iter().enumerate().map(|(i, k)| (k.as_str(), i)).collect();
    let mut list: Vec<(usize, T)> = list.into_iter().map(|x| (at.get(key(&x).as_str()).map_or(0, |i| i + 1), x)).collect();
    list.sort_by_key(|(i, _)| *i);
    list.into_iter().map(|(_, x)| x).collect()
}

#[cfg(test)]
mod tests;
