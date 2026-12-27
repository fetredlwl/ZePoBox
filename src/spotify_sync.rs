//! Smart-Sync und Künstler-Abos (wie im MuPiBox-Fork):
//!
//! - **Smart-Sync:** Playlists des verbundenen Spotify-Kontos, deren Name mit dem Präfix beginnt (z. B.
//!   „ZePoBox Hörspiele“), landen auf der Box: jedes Album darin als Eintrag, Podcast-Folgen als ihr Podcast.
//!   Die Rubrik ergibt sich aus dem Namen der Playlist (Hörspiel/Hörbuch → Hörspiele, Musik/Lieder → Musik,
//!   Podcast/Radio → Sonstiges) oder aus `[zepobox:category=…]` in ihrer Beschreibung.
//! - **Künstler-Abo:** alle Alben eines Künstlers (z. B. einer Hörspielreihe), wahlweise nur Folge von–bis;
//!   neue Folgen kommen von selbst dazu. Braucht kein verbundenes Konto, nur die Zugangsdaten der Suche.
//!
//! Von Hand angelegte Einträge rührt der Abgleich nie an. Löschen die Eltern einen abgeglichenen Eintrag,
//! merkt sich die Box das und holt ihn nicht wieder („ausgeblendet“, zurückholbar).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::diagnose::ereignis::SpotifyVon;
use crate::media::{Kid, MediaItem, MediaList, Source};
use crate::spotify_api::{self, ApiError};

/// Kennzeichen abgeglichener Einträge in `media.json`
pub const MARK: &str = "spotify";
/// So viele Playlists, Einträge je Playlist und Alben je Künstler liest die Box höchstens
const MAX_PLAYLISTS: usize = 200;
const MAX_TRACKS: usize = 1000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Abo {
    /// Spotify-Nummer des Künstlers
    pub id: String,
    pub name: String,
    pub category: String,
    /// Folge von (1 = die älteste Veröffentlichung)
    pub from: u32,
    /// Folge bis (0 = bis zur neuesten)
    pub to: u32,
    /// Alben, die nicht mitkommen (Spotify-Nummern)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub out: Vec<String>,
    /// Auch Singles, EPs und Zusammenstellungen
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub singles: bool,
    /// Vom Kind über die Suche am Display geholt („Alles von … holen“, freigegebener Wunsch)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kid: Option<Kid>,
}

impl Default for Abo {
    fn default() -> Self {
        Abo { id: String::new(), name: String::new(), category: "audiobook".into(), from: 1, to: 0, out: Vec::new(), singles: false, kid: None }
    }
}

impl Abo {
    /// Was Spotify liefern soll. Holt das Kind „Alles von …“, ist es alles, was im Vorrat stand
    fn gruppen(&self) -> &'static str {
        if self.singles || self.kid.is_some() { ALLES } else { "album" }
    }
}

/// Alles, was ein Künstler selbst veröffentlicht hat (`include_groups`). Nur „album“ ließe Singles und EPs weg, bei
/// Musik oft das meiste
pub const ALLES: &str = "album,single,compilation";

/// Einmal am Tag genügt: Playlists ändern sich selten, und jede Anfrage zählt bei Spotify. Für sofort gibt es den Knopf
pub const TAG: u32 = 1440;
/// Öfter geht nicht von selbst (früher bis alle 5 Minuten)
const MINDESTENS: u32 = 360;
const HOECHSTENS: u32 = 7 * TAG;

/// `spotify-sync.json`: Einstellungen und was der Abgleich schon angelegt hat
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SyncSettings {
    /// Playlists abgleichen (braucht das verbundene Konto)
    pub enabled: bool,
    /// Eigene Wörter der Eltern am Anfang des Playlist-Namens; leer: der Name der Box
    pub prefix: String,
    /// Haben die Eltern `prefix` selbst gewählt? (früher stand dort „ZePoBox“ oder „MuPiBox“, ohne dass es jemand wollte)
    pub prefix_eigen: bool,
    /// Das Wort von früher („MuPiBox“, „ZePoBox“): Playlists damit gehen weiter, bis die Eltern eigene Wörter wählen
    #[serde(skip_serializing_if = "String::is_empty")]
    pub frueher: String,
    /// Mit welchen Wörtern die Playlists zuletzt gefunden wurden
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gefunden_mit: Vec<String>,
    /// Minuten zwischen zwei Abgleichen
    pub interval: u32,
    pub abos: Vec<Abo>,
    /// Von den Eltern gelöschte Einträge (Spotify-Adressen): kommen nicht wieder
    pub hidden: Vec<String>,
    /// Vom Abgleich angelegte Einträge (Spotify-Adressen): fehlen sie später, haben die Eltern sie gelöscht
    pub known: Vec<String>,
    /// Was zuletzt in den Playlists stand: bleibt, solange die Playlists nicht gelesen werden (aus, Konto getrennt)
    pub from_playlists: Vec<String>,
    /// Nur genau diese Playlists abgleichen (Spotify-Nummern; aus einer MuPiBox übernommen, `playlist_explicit_ids`)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub playlists: Vec<String>,
}

impl Default for SyncSettings {
    fn default() -> Self {
        SyncSettings { enabled: true, prefix: String::new(), prefix_eigen: false, frueher: String::new(), gefunden_mit: Vec::new(), interval: TAG, abos: Vec::new(), hidden: Vec::new(), known: Vec::new(), from_playlists: Vec::new(), playlists: Vec::new() }
    }
}

impl SyncSettings {
    /// Was die Eltern-App als Wörter am Anfang zeigt
    pub fn anfang<'a>(&'a self, box_name: &'a str) -> &'a str {
        if self.prefix_eigen { &self.prefix } else { box_name }
    }

    /// Neue Wörter von der Eltern-App. Der Name der Box ist keine eigene Wahl: Heißt sie später anders, gilt der neue
    pub fn setze_anfang(&mut self, text: &str, box_name: &str) {
        let text = text.trim();
        if text != self.anfang(box_name) {
            self.prefix_eigen = text != box_name;
            self.prefix = if self.prefix_eigen { text.into() } else { String::new() };
            self.frueher.clear();
        }
    }

    fn woerter(&self, box_name: &str) -> Vec<String> {
        [self.anfang(box_name), &self.frueher].into_iter().filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
    }

    /// Keine Playlist gefunden: Liegt es daran, dass jetzt nach anderen Wörtern gesucht wird als beim letzten Mal?
    fn nur_umbenannt(&self, box_name: &str) -> bool {
        !self.from_playlists.is_empty() && self.gefunden_mit != self.woerter(box_name)
    }

    /// Der Rest des Playlist-Namens hinter den Wörtern (None: gehört nicht zur Box)
    fn rest(&self, box_name: &str, playlist: &str) -> Option<String> {
        let name = playlist.trim().to_lowercase();
        self.woerter(box_name).iter().find_map(|w| {
            let rest = name.strip_prefix(w.as_str())?;
            // (beim Namen der Box nur ganze Wörter: „Leo“ meint nicht „Leonies Lieder“)
            (self.prefix_eigen || *w == self.frueher.to_lowercase() || !rest.starts_with(char::is_alphanumeric)).then(|| rest.to_string())
        })
    }

    /// Zum Ansehen (unlesbar: wie leer)
    pub fn load(path: &Path) -> SyncSettings {
        Self::lesen(path).unwrap_or_default()
    }

    /// Wer danach speichert oder abgleicht: Eine unlesbare Datei ist nicht „keine Abos“, sonst ginge weg, was sie angelegt
    /// haben
    pub fn lesen(path: &Path) -> std::io::Result<SyncSettings> {
        match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b).map_err(std::io::Error::other),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SyncSettings::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::state::write_atomic(path, &serde_json::to_vec_pretty(self).unwrap_or_default())
    }

    pub fn clamped(mut self) -> SyncSettings {
        self.prefix = self.prefix.trim().chars().filter(|c| !c.is_control()).take(40).collect();
        if self.prefix.chars().count() < 2 {
            self.prefix.clear();
        }
        if !self.prefix_eigen && !self.prefix.is_empty() {
            // (Datei von früher oder aus einer MuPiBox: Das vorgegebene Wort weicht dem Namen der Box)
            if ["mupibox", "zepobox"].contains(&self.prefix.to_lowercase().as_str()) {
                self.frueher = std::mem::take(&mut self.prefix);
            } else {
                self.prefix_eigen = true;
            }
        }
        self.prefix_eigen &= !self.prefix.is_empty();
        if self.prefix_eigen {
            self.frueher.clear();
        }
        self.interval = if self.interval < MINDESTENS { TAG } else { self.interval.min(HOECHSTENS) };
        self.abos.retain(|a| valid_spotify_id(&a.id));
        for a in &mut self.abos {
            a.name = a.name.chars().filter(|c| !c.is_control()).take(120).collect();
            if !crate::media::CATEGORIES.contains(&a.category.as_str()) {
                a.category = "audiobook".into();
            }
            a.from = a.from.max(1);
            a.out.retain(|id| valid_spotify_id(id));
            a.out.truncate(500);
        }
        self.hidden.truncate(5000);
        self.playlists.retain(|id| valid_spotify_id(id));
        self.playlists.truncate(MAX_PLAYLISTS);
        self
    }
}

pub fn valid_spotify_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Ein Eintrag, den der Abgleich auf der Box haben möchte
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wanted {
    pub uri: String,
    pub artist: String,
    pub title: String,
    pub category: String,
    pub cover: String,
}

/// Rubrik aus dem Namen und der Beschreibung einer Playlist
pub fn category_of(name: &str, description: &str) -> &'static str {
    let desc = description.to_lowercase();
    for (tag, cat) in [("audiobook", "audiobook"), ("music", "music"), ("other", "other")] {
        if desc.contains(&format!("[zepobox:category={tag}]")) || desc.contains(&format!("[mupibox:category={tag}]")) {
            return cat;
        }
    }
    let n = name.to_lowercase();
    if ["hörspiel", "hoerspiel", "hörbuch", "hoerbuch", "geschichte", "audio"].iter().any(|w| n.contains(w)) {
        "audiobook"
    } else if ["podcast", "radio", "sonstig", "wissen"].iter().any(|w| n.contains(w)) {
        "other"
    } else {
        // (wie im Fork: ohne Hinweis Musik)
        "music"
    }
}

fn text(v: &Value, max: usize) -> String {
    v.as_str().unwrap_or_default().trim().chars().filter(|c| !c.is_control()).take(max).collect()
}

/// Ein mittelgroßes Bild aus `images`
fn image(images: &Value) -> String {
    let list = images.as_array().cloned().unwrap_or_default();
    let fitting = list.iter().rfind(|i| i["width"].as_u64().is_none_or(|w| w >= 200)).or(list.first());
    fitting.and_then(|i| i["url"].as_str()).filter(|u| u.starts_with("https://")).unwrap_or_default().to_string()
}

/// Einträge einer Playlist (Antwort von `/playlists/{id}/items`) → gewünschte Einträge (je Album bzw. Podcast)
pub fn wanted_from_items(items: &Value, category: &str) -> Vec<Wanted> {
    let mut out: Vec<Wanted> = Vec::new();
    for entry in items.as_array().into_iter().flatten() {
        // (seit 2026 heißt das Feld „item“, vorher „track“)
        let t = if entry["item"].is_object() { &entry["item"] } else { &entry["track"] };
        let (uri, artist, title, cover) = match t["type"].as_str() {
            Some("track") => {
                let album = &t["album"];
                (text(&album["uri"], 80), text(&album["artists"][0]["name"], 200), text(&album["name"], 200), image(&album["images"]))
            }
            Some("episode") => {
                let show = &t["show"];
                (text(&show["uri"], 80), String::new(), text(&show["name"], 200), image(&show["images"]))
            }
            _ => continue,
        };
        if !crate::web::valid_spotify_uri(&uri) || title.is_empty() || out.iter().any(|w| w.uri == uri) {
            continue;
        }
        out.push(Wanted { uri, artist, title, category: category.to_string(), cover });
    }
    out
}

/// Alben eines Künstlers (Antworten von `/artists/{id}/albums`), älteste zuerst, nur Folge `from`–`to`
pub fn wanted_from_albums(albums: &[Value], abo: &Abo) -> Vec<Wanted> {
    let mut list: Vec<&Value> = albums.iter().filter(|a| a["uri"].is_string()).collect();
    list.sort_by(|a, b| {
        let (da, db) = (a["release_date"].as_str().unwrap_or_default(), b["release_date"].as_str().unwrap_or_default());
        da.cmp(db).then_with(|| a["name"].as_str().unwrap_or_default().cmp(b["name"].as_str().unwrap_or_default()))
    });
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (i, a) in list.into_iter().enumerate() {
        let number = i as u32 + 1;
        if number < abo.from || (abo.to > 0 && number > abo.to) {
            continue;
        }
        let uri = text(&a["uri"], 80);
        if uri.rsplit(':').next().is_some_and(|id| abo.out.iter().any(|o| o == id)) {
            continue;
        }
        if !crate::web::valid_spotify_uri(&uri) || !seen.insert(uri.clone()) {
            continue;
        }
        let artist = if abo.name.is_empty() { text(&a["artists"][0]["name"], 200) } else { abo.name.clone() };
        out.push(Wanted { uri, artist, title: text(&a["name"], 200), category: abo.category.clone(), cover: image(&a["images"]) });
    }
    out
}

/// Was ein Abgleich geändert hat
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Changes {
    pub added: usize,
    pub removed: usize,
    pub newly_hidden: usize,
}

pub fn uri_of(item: &MediaItem) -> Option<&str> {
    match &item.source {
        Source::Spotify { uri } => Some(uri),
        _ => None,
    }
}

fn item_id(uri: &str) -> String {
    // (Nummern der Liste haben höchstens 64 Zeichen; mit „sp-“ und Anhängseln bei Gleichheit bleibt Platz)
    let id: String = uri.rsplit(':').next().unwrap_or_default().chars().filter(char::is_ascii_alphanumeric).take(40).collect();
    format!("sp-{id}")
}

/// Den Abgleich auf die Medienliste anwenden. `complete`: alle Quellen ließen sich lesen (nur dann wird auch
/// gelöscht, sonst fehlten Einträge nur wegen eines Netzfehlers). `keep`: bleibt, auch wenn nicht gewünscht
pub fn apply(list: &mut MediaList, wanted: &[Wanted], keep: &HashSet<String>, settings: &mut SyncSettings, complete: bool, max_items: usize) -> Changes {
    let mut changes = Changes::default();
    let present: HashSet<String> = list.items.iter().filter_map(|i| uri_of(i).map(str::to_string)).collect();
    let wanted_uris: HashSet<&str> = wanted.iter().map(|w| w.uri.as_str()).collect();
    let mut known: Vec<String> = settings.known.clone();
    // Von den Eltern gelöscht: war angelegt, fehlt jetzt
    for uri in settings.known.iter().filter(|u| !present.contains(*u)) {
        if wanted_uris.contains(uri.as_str()) && !settings.hidden.contains(uri) {
            settings.hidden.push(uri.clone());
            changes.newly_hidden += 1;
        }
        known.retain(|k| k != uri);
    }
    // Nicht mehr gewünscht: abgeglichene Einträge entfernen
    if complete {
        let before = list.items.len();
        list.items.retain(|i| i.sync != MARK || uri_of(i).is_some_and(|u| wanted_uris.contains(u) || keep.contains(u)));
        changes.removed = before - list.items.len();
        let still: HashSet<String> = list.items.iter().filter_map(|i| uri_of(i).map(str::to_string)).collect();
        known.retain(|k| still.contains(k));
    }
    // Neu: anlegen
    let mut ids: HashSet<String> = list.items.iter().map(|i| i.id.clone()).collect();
    let mut present: HashSet<String> = list.items.iter().filter_map(|i| uri_of(i).map(str::to_string)).collect();
    for w in wanted {
        if present.contains(&w.uri) || settings.hidden.contains(&w.uri) || list.items.len() >= max_items {
            continue;
        }
        let mut id = item_id(&w.uri);
        let mut n = 1;
        while ids.contains(&id) {
            id = format!("{}-{n}", item_id(&w.uri));
            n += 1;
        }
        ids.insert(id.clone());
        present.insert(w.uri.clone());
        list.items.push(MediaItem {
            id,
            artist: w.artist.clone(),
            title: w.title.clone(),
            category: w.category.clone(),
            cover: w.cover.clone(),
            source: Source::Spotify { uri: w.uri.clone() },
            sync: MARK.into(),
            kid: None,
            options: Default::default(),
        });
        known.push(w.uri.clone());
        changes.added += 1;
    }
    known.sort();
    known.dedup();
    settings.known = known;
    changes
}

// ---------- Ablauf ----------

/// Stand für die Eltern-App
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// läuft gerade
    pub running: bool,
    /// Zeit des letzten Abgleichs (Sekunden seit 1970)
    pub last: u64,
    /// Ergebnis in einem Satz
    pub text: String,
    pub ok: bool,
    /// Gefundene Playlists: Name, Rubrik, Anzahl Einträge
    pub playlists: Vec<(String, String, usize)>,
    /// Aus welchen Playlists ein Eintrag kommt (Spotify-Adresse, Name der Playlist)
    #[serde(skip)]
    pub herkunft: Vec<(String, String)>,
    /// Zeit des nächsten Abgleichs (Sekunden seit 1970; 0: keiner)
    pub next: u64,
}

/// Der letzte gelungene Abgleich, über das Ausschalten hinweg: Sonst fragte die Box Spotify nach jedem Einschalten neu
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Merker {
    status: Status,
    herkunft: Vec<(String, String)>,
}

fn merker_datei(cache: &Path) -> PathBuf {
    cache.join("spotify-abgleich.json")
}

impl Merker {
    fn load(cache: &Path) -> Option<Merker> {
        std::fs::read(merker_datei(cache)).ok().and_then(|b| serde_json::from_slice(&b).ok())
    }

    fn save(s: &Status, cache: &Path) {
        let m = Merker { status: s.clone(), herkunft: s.herkunft.clone() };
        if let Err(e) = crate::state::write_atomic(&merker_datei(cache), &serde_json::to_vec(&m).unwrap_or_default()) {
            log::warn!("Smart-Sync: letzter Abgleich nicht gemerkt: {e}");
        }
    }
}

/// Sekunden bis zum nächsten Abgleich. Geht die Uhr falsch (letzter Abgleich in der Zukunft), nie länger als ein Abstand
fn noch_warten(letzter: u64, minuten: u32, jetzt: u64) -> u64 {
    let abstand = u64::from(minuten) * 60;
    if letzter == 0 { 0 } else { (letzter + abstand).saturating_sub(jetzt).min(abstand) }
}

/// Von Hand angelegte Einträge, die auch in einer abgeglichenen Playlist stehen (wie „Konflikte“ im Fork)
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Konflikt {
    pub uri: String,
    pub artist: String,
    pub title: String,
    /// Namen der Playlists (leer: seit dem Start noch nicht abgeglichen)
    pub playlists: Vec<String>,
}

pub fn konflikte(list: &MediaList, settings: &SyncSettings, herkunft: &[(String, String)]) -> Vec<Konflikt> {
    if !settings.enabled {
        return Vec::new();
    }
    list.items
        .iter()
        .filter(|i| i.sync.is_empty())
        .filter_map(|i| Some((i, uri_of(i)?)))
        .filter(|(_, uri)| settings.from_playlists.iter().any(|u| u == uri))
        .map(|(i, uri)| {
            let mut playlists: Vec<String> = herkunft.iter().filter(|(u, _)| u == uri).map(|(_, n)| n.clone()).collect();
            playlists.dedup();
            Konflikt { uri: uri.into(), artist: i.artist.clone(), title: i.title.clone(), playlists }
        })
        .collect()
}

/// „Vom Sync verwalten“: Der Eintrag bleibt, wie er ist, gehört aber ab jetzt dem Abgleich (geht er aus der Playlist,
/// geht er auch von der Box). false: diesen Konflikt gibt es nicht (mehr)
pub fn uebergeben(list: &mut MediaList, settings: &mut SyncSettings, uri: &str) -> bool {
    if !settings.enabled || !settings.from_playlists.iter().any(|u| u == uri) {
        return false;
    }
    let mut da = false;
    for i in list.items.iter_mut().filter(|i| i.sync.is_empty()) {
        if uri_of(i) == Some(uri) {
            i.sync = MARK.into();
            da = true;
        }
    }
    if da {
        settings.hidden.retain(|u| u != uri);
        if !settings.known.iter().any(|u| u == uri) {
            settings.known.push(uri.into());
        }
    }
    da
}

static STATUS: Mutex<Option<Status>> = Mutex::new(None);
/// Beim nächsten Abgleich wartet ein Mensch darauf
static MENSCH: AtomicBool = AtomicBool::new(false);
static NOW: tokio::sync::Notify = tokio::sync::Notify::const_new();

pub fn status() -> Status {
    STATUS.lock().expect("status").clone().unwrap_or_default()
}

fn set_status(f: impl FnOnce(&mut Status)) {
    let mut s = STATUS.lock().expect("status");
    f(s.get_or_insert_with(Status::default));
}

/// Gleich abgleichen (Knopf „Jetzt abgleichen“, neue Einstellungen, neues Abo)
pub fn trigger() {
    MENSCH.store(true, Ordering::Relaxed);
    NOW.notify_one();
}

/// Dasselbe, aber es eilt nicht: Das Budget des Hintergrunds gilt (ein Backup kann sehr viele Abos mitbringen)
pub fn trigger_leise() {
    NOW.notify_one();
}

pub struct Files {
    pub settings: PathBuf,
    pub konto: PathBuf,
    pub keys: PathBuf,
    pub media: PathBuf,
    /// Zwischenspeicher: Alben der Künstler und gelesene Playlists
    pub cache: PathBuf,
    /// Name der Box: Playlists, die so anfangen, gehören ihr
    pub box_name: String,
}

/// Zuletzt gelesene Playlists: Ändert sich eine nicht (gleicher `snapshot_id`), liest die Box ihre Seiten nicht noch einmal
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
struct Gelesen(std::collections::BTreeMap<String, (String, Vec<Wanted>)>);

impl Gelesen {
    fn datei(cache: &Path) -> PathBuf {
        cache.join("playlists-abgleich.json")
    }

    fn load(cache: &Path) -> Gelesen {
        std::fs::read(Self::datei(cache)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self, cache: &Path) {
        let _ = std::fs::create_dir_all(cache);
        if let Err(e) = crate::state::write_atomic(&Self::datei(cache), &serde_json::to_vec(self).unwrap_or_default()) {
            log::warn!("Gelesene Playlists nicht gemerkt: {e}");
        }
    }

    /// Die Einträge, wenn die Playlist noch dieselbe ist (die Rubrik kommt immer frisch aus ihrem Namen)
    fn holen(&self, id: &str, stand: &str, category: &str) -> Option<Vec<Wanted>> {
        let (alt, list) = self.0.get(id)?;
        (!stand.is_empty() && alt == stand).then(|| list.iter().cloned().map(|w| Wanted { category: category.into(), ..w }).collect())
    }
}

/// Gemerkte Alben eines Künstlers in der Form von Spotify, nur die Arten des Abos
fn als_antwort(alben: &[crate::suche::Album], name: &str, gruppen: &str) -> Vec<Value> {
    alben
        .iter()
        .filter(|a| gruppen == ALLES || !(a.single || a.compilation))
        .map(|a| serde_json::json!({ "uri": format!("spotify:album:{}", a.id), "name": a.name, "release_date": a.release, "artists": [{ "name": name }], "images": [{ "url": a.cover }] }))
        .collect()
}

impl Files {
    pub fn of(config: &crate::config::Config) -> Files {
        Files {
            settings: config.spotify.sync_file.clone(),
            konto: config.spotify.konto_file.clone(),
            keys: config.spotify.search_file.clone(),
            media: config.media_file(),
            cache: config.cache_dir.clone(),
            box_name: config.device_name.clone(),
        }
    }
}

/// Im Hintergrund still warten, bis wieder gefragt werden darf. Tippt inzwischen jemand auf „Jetzt abgleichen“ oder kommt
/// ein Künstler dazu, geht es gleich von vorn los, dann ohne Budget.
async fn budget_abwarten() -> Result<(), Fail> {
    let sekunden = || crate::spotify_anfragen::frei_in(SpotifyVon::Abgleich);
    let mut noch = sekunden();
    if noch == 0 {
        return Ok(());
    }
    log::info!("Smart-Sync: Budget aufgebraucht, weiter in etwa {} min", noch.div_ceil(60));
    // (der Vorrat der Suche lässt ihm den Vortritt)
    crate::spotify_anfragen::abgleich_wartet(Some(true));
    let mut ergebnis = Ok(());
    while noch > 0 && ergebnis.is_ok() {
        let weiter = crate::state::now_secs() + noch;
        set_status(|s| (s.running, s.next) = (false, weiter));
        ergebnis = tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(noch.min(600))) => Ok(()),
            _ = NOW.notified() => Err(Fail::Gewollt),
        };
        noch = sekunden();
    }
    set_status(|s| s.running = true);
    crate::spotify_anfragen::abgleich_wartet(Some(false));
    ergebnis
}

enum Fail {
    /// Beim Warten hat jemand einen neuen Abgleich verlangt
    Gewollt,
    /// Spotify bremst: so lange warten
    Slow(u64),
    Other(String),
}

/// Zugang des Kontos. Bei jeder Anfrage neu geholt (meist aus dem Speicher): Er gilt eine Stunde, und auf das Budget
/// wartet der Abgleich vielleicht länger
struct Zugang<'a> {
    http: &'a reqwest::Client,
    keys: &'a crate::spotify_search::Keys,
    konto: &'a Path,
}

async fn get_json(z: &Zugang<'_>, url: &str) -> Result<Value, Fail> {
    let antwort = loop {
        let token = crate::spotify_konto::access(z.http, z.keys, z.konto).await.map_err(Fail::Other)?;
        match spotify_api::get(z.http, &token, url).await {
            Err(ApiError::Spaeter) => budget_abwarten().await?,
            a => break a,
        }
    };
    antwort.map_err(|e| match e {
        ApiError::Blocked(secs) => Fail::Slow(secs),
        ApiError::Unauthorized => {
            crate::spotify_konto::forget_token();
            crate::spotify_search::forget_token();
            Fail::Other(e.text())
        }
        e => Fail::Other(e.text()),
    })
}

/// Alle Seiten einer Liste (`items`, `next`), höchstens `max` Einträge
async fn all_pages(z: &Zugang<'_>, first: String, max: usize) -> Result<Vec<Value>, Fail> {
    let mut out = Vec::new();
    let mut next = Some(first);
    while let Some(url) = next.take() {
        if !url.starts_with("https://api.spotify.com/") {
            break;
        }
        let page = get_json(z, &url).await?;
        out.extend(page["items"].as_array().cloned().unwrap_or_default());
        if out.len() >= max {
            out.truncate(max);
            break;
        }
        next = page["next"].as_str().map(str::to_string);
    }
    Ok(out)
}

fn abos_lesen(files: &Files) -> Result<SyncSettings, Fail> {
    SyncSettings::lesen(&files.settings).map(SyncSettings::clamped).map_err(|e| {
        log::error!("Smart-Sync: Abos unlesbar: {e}");
        Fail::Other("Die Abos lassen sich nicht lesen, es bleibt alles, wie es ist. Bitte starte die Box neu.".into())
    })
}

/// Ein Abgleich. Ok: Satz für die Eltern; Err(Fail)
async fn run_once(http: &reqwest::Client, files: &Files, media_lock: &tokio::sync::Mutex<()>) -> Result<(String, Vec<(String, String, usize)>, bool), Fail> {
    let mut settings = abos_lesen(files)?;
    let Some(keys) = crate::spotify_search::load(&files.keys) else {
        return Err(Fail::Other("Für Spotify fehlen Client ID und Secret (Spotify-Seite › Suchen).".into()));
    };
    let konto = crate::spotify_konto::load(&files.konto);
    let mut wanted: Vec<Wanted> = Vec::new();
    let mut complete = true;
    let mut playlists = Vec::new();
    let mut herkunft: Vec<(String, String)> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut from_playlists: Vec<String> = Vec::new();
    let mut gefunden_mit: Option<Vec<String>> = None;

    // Playlists des Kontos (werden sie nicht gelesen, bleibt, was zuletzt darin stand)
    let playlists_read = settings.enabled && konto.is_some();
    if playlists_read {
        let z = Zugang { http, keys: &keys, konto: &files.konto };
        let lists = if settings.playlists.is_empty() {
            let mut all = all_pages(&z, "https://api.spotify.com/v1/me/playlists?limit=50".into(), MAX_PLAYLISTS).await?;
            all.retain(|p| p["name"].as_str().is_some_and(|n| settings.rest(&files.box_name, n).is_some()));
            all
        } else {
            let mut out = Vec::new();
            for id in &settings.playlists {
                match get_json(&z, &format!("https://api.spotify.com/v1/playlists/{id}?fields=id,name,description,snapshot_id")).await {
                    Ok(p) => out.push(p),
                    Err(e @ (Fail::Slow(_) | Fail::Gewollt)) => return Err(e),
                    Err(Fail::Other(e)) => {
                        log::warn!("Smart-Sync: Playlist nicht lesbar: {e}");
                        complete = false;
                    }
                }
            }
            out
        };
        let woerter = settings.woerter(&files.box_name);
        if lists.is_empty() && complete {
            notes.push(format!("keine Playlist beginnt mit „{}“", settings.anfang(&files.box_name)));
            // (die Box heißt neu oder die Wörter sind andere, und die Playlists heißen noch wie vorher: nichts wegnehmen)
            if settings.nur_umbenannt(&files.box_name) {
                notes.push("darum bleibt alles, wie es ist".into());
                complete = false;
            }
        }
        if complete {
            gefunden_mit = Some(woerter);
        }
        let alt = Gelesen::load(&files.cache);
        let mut zwischen = alt.clone();
        let mut neu = Gelesen::default();
        for pl in &lists {
            let (Some(id), name) = (pl["id"].as_str().filter(|i| valid_spotify_id(i)), text(&pl["name"], 120)) else { continue };
            // (nur nach dem, was hinter den Wörtern steht: Eine Box darf „Hörspielkiste“ heißen)
            let category = category_of(&settings.rest(&files.box_name, &name).unwrap_or_else(|| name.clone()), pl["description"].as_str().unwrap_or_default());
            let url = format!("https://api.spotify.com/v1/playlists/{id}/items?limit=50&market=DE");
            let stand = text(&pl["snapshot_id"], 200);
            let read = match alt.holen(id, &stand, category) {
                Some(found) => Ok(found),
                None => all_pages(&z, url, MAX_TRACKS).await.map(|items| wanted_from_items(&Value::Array(items), category)),
            };
            match read {
                Ok(found) => {
                    if !stand.is_empty() && !found.is_empty() {
                        neu.0.insert(id.to_string(), (stand.clone(), found.clone()));
                        // (gleich merken: Geht die Box beim Warten auf das Budget aus, liest sie diese nicht noch einmal)
                        if zwischen.0.get(id).is_none_or(|(s, _)| *s != stand) {
                            zwischen.0.insert(id.to_string(), (stand, found.clone()));
                            zwischen.save(&files.cache);
                        }
                    }
                    herkunft.extend(found.iter().map(|w| (w.uri.clone(), name.clone())));
                    playlists.push((name, category.to_string(), found.len()));
                    from_playlists.extend(found.iter().map(|w| w.uri.clone()));
                    wanted.extend(found);
                }
                Err(e @ (Fail::Slow(_) | Fail::Gewollt)) => return Err(e),
                Err(Fail::Other(e)) => {
                    log::warn!("Smart-Sync: Playlist nicht lesbar: {e}");
                    notes.push(format!("„{name}“ ließ sich nicht lesen"));
                    complete = false;
                }
            }
        }
        if neu != zwischen {
            neu.save(&files.cache);
        }
    }

    // Künstler-Abos (Zugang der Suche genügt). Die Alben sind gemerkt: Nachsehen kostet höchstens alle 6 Stunden eine
    // Anfrage je Künstler. Von einem neuen kommt gleich die erste Seite, den Rest liest der Hintergrund; danach meldet er
    // sich mit `trigger_leise`
    let mut unfertig: Vec<String> = Vec::new();
    for abo in settings.abos.clone() {
        let gelesen = loop {
            match crate::kuenstler::oeffnen(http, &keys, &files.cache, &crate::kuenstler::Woher::Kuenstler(abo.id.clone())).await {
                Err(ApiError::Spaeter) => budget_abwarten().await?,
                g => break g,
            }
        };
        let liste = match gelesen {
            Ok(a) => a,
            Err(ApiError::Blocked(s)) => return Err(Fail::Slow(s)),
            Err(e) => {
                log::warn!("Künstler-Abo nicht lesbar: {}", e.text());
                complete = false;
                notes.push(format!("„{}“ ließ sich nicht lesen", abo.name));
                continue;
            }
        };
        if !(liste.alle && liste.arten) {
            notes.push(format!("„{}“ kommt nach und nach", if abo.name.is_empty() { &liste.name } else { &abo.name }));
            unfertig.push(if abo.name.is_empty() { liste.name.clone() } else { abo.name.clone() });
            // („Folge von–bis“ zählt ab der ältesten: Das geht erst, wenn alle da sind)
            if !liste.arten || abo.from > 1 || abo.to > 0 {
                continue;
            }
        }
        for w in wanted_from_albums(&als_antwort(&liste.alben, &liste.name, abo.gruppen()), &abo) {
            if !wanted.iter().any(|x| x.uri == w.uri) {
                wanted.push(w);
            }
        }
    }

    // Anwenden (wie das Speichern der Eltern-App: eine Änderung zur Zeit)
    let _lock = media_lock.lock().await;
    let _schreibt = crate::diagnose::startseite::Schreibt::neu(crate::diagnose::startseite::Orte::neu(&files.media, &files.settings), crate::diagnose::ereignis::Ausloeser::Abgleich);
    // (während des Lesens kann ein Abo oder eine Einstellung geändert worden sein: dann gilt das Gelesene nicht mehr)
    let fresh = abos_lesen(files)?;
    if (&fresh.abos, fresh.enabled, &fresh.prefix, &fresh.frueher, &fresh.playlists) != (&settings.abos, settings.enabled, &settings.prefix, &settings.frueher, &settings.playlists) {
        if crate::spotify_anfragen::im_hintergrund() { trigger_leise() } else { trigger() }
        return Ok(("Die Einstellungen haben sich geändert, gleich noch einmal …".into(), playlists, false));
    }
    settings = fresh;
    // (nicht lesbar: nichts anfassen. Mit einer leeren Liste weiterzumachen, überschriebe die Bibliothek der Eltern)
    let mut list = MediaList::load(&files.media).map_err(|e| Fail::Other(e.to_string()))?;
    let before = serde_json::to_vec(&list).unwrap_or_default();
    // (ohne Konto und ohne Abos: nichts mehr gewünscht, alles Abgeglichene geht)
    let mut keep: HashSet<String> = if playlists_read { HashSet::new() } else { settings.from_playlists.iter().cloned().collect() };
    // (von einem Künstler, den die Box noch liest, bleibt, was schon da ist, z. B. nach dem Einspielen eines Backups)
    keep.extend(list.items.iter().filter(|i| i.sync == MARK && unfertig.contains(&i.artist)).filter_map(|i| uri_of(i).map(str::to_string)));
    if playlists_read && complete {
        settings.from_playlists = from_playlists;
        if let Some(w) = gefunden_mit {
            settings.gefunden_mit = w;
        }
    }
    let changes = apply(&mut list, &wanted, &keep, &mut settings, complete, 2000);
    let after = serde_json::to_vec(&list).unwrap_or_default();
    let changed = before != after;
    if changed {
        let text = serde_json::to_vec_pretty(&list).map_err(|e| Fail::Other(e.to_string()))?;
        crate::state::write_atomic(&files.media, &text).map_err(|e| Fail::Other(e.to_string()))?;
    }
    settings.save(&files.settings).map_err(|e| Fail::Other(e.to_string()))?;
    let mut sentence = format!("{} Einträge von Spotify", list.items.iter().filter(|i| i.sync == MARK).count());
    if changes.added > 0 {
        sentence.push_str(&format!(", {} neu", changes.added));
    }
    if changes.removed > 0 {
        sentence.push_str(&format!(", {} entfernt", changes.removed));
    }
    if !notes.is_empty() {
        sentence.push_str(&format!(" ({})", notes.join(", ")));
    }
    log::info!("Smart-Sync: {sentence}");
    if playlists_read && complete {
        set_status(|s| s.herkunft = herkunft);
    }
    Ok((sentence, playlists, changed))
}

/// Nach einem Fehler (kein Internet, Anmeldung): so viele Sekunden bis zum nächsten Versuch
const NACH_FEHLER: u64 = 3600;

/// Läuft die ganze Zeit: gleicht im eingestellten Abstand (auch über das Ausschalten hinweg) und auf Knopfdruck ab
pub async fn run(web: std::sync::Arc<crate::web::Web>) {
    let files = Files::of(&web.config);
    let http = web.http.clone();
    // (eine Minute nach dem Start, damit die Box erst fertig hochfährt)
    let mut wait = Duration::from_secs(60);
    if let Some(m) = Merker::load(&files.cache) {
        set_status(|s| *s = Status { running: false, next: 0, herkunft: m.herkunft, ..m.status });
    }
    let zeit = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    // (wann die Box zuletzt ohne Fehler fertig wurde; nach einem Fehler gilt `fruehestens`)
    let mut letzter = status().last;
    loop {
        let gewollt = tokio::select! {
            _ = tokio::time::sleep(wait) => false,
            _ = NOW.notified() => true,
        };
        let settings = SyncSettings::load(&files.settings).clamped();
        let active = crate::spotify_search::load(&files.keys).is_some()
            && (!settings.abos.is_empty() || !settings.known.is_empty() || (settings.enabled && crate::spotify_konto::load(&files.konto).is_some()));
        if !active {
            // (ein neu verbundenes Konto oder Abo meldet sich über `trigger`)
            wait = Duration::from_secs(3600);
            set_status(|s| s.next = 0);
            continue;
        }
        let rest = noch_warten(letzter, settings.interval, zeit());
        if !gewollt && rest > 0 {
            // (stundenweise: Stellt sich die Uhr der Box erst nach dem Start richtig, wird daraus kein ganzer Tag)
            wait = Duration::from_secs(rest.min(3600));
            set_status(|s| s.next = zeit() + rest);
            continue;
        }
        set_status(|s| s.running = true);
        // (hat es jemand gerade verlangt, wartet er nicht auf das Budget des Hintergrunds)
        let lauf = run_once(&http, &files, &web.media_lock);
        let result = if gewollt && MENSCH.swap(false, Ordering::Relaxed) {
            crate::spotify_anfragen::gewuenschter_abgleich(lauf).await
        } else {
            crate::spotify_anfragen::fuer(SpotifyVon::Abgleich, lauf).await
        };
        let now = zeit();
        match result {
            Ok((text, playlists, changed)) => {
                letzter = now;
                let rest = noch_warten(letzter, settings.interval, now);
                wait = Duration::from_secs(rest.min(3600));
                set_status(|s| *s = Status { running: false, last: now, text, ok: true, playlists, herkunft: std::mem::take(&mut s.herkunft), next: now + rest });
                Merker::save(&status(), &files.cache);
                if changed {
                    let _ = web.remote.send(crate::remote::Remote::Reload);
                }
            }
            Err(Fail::Gewollt) => {
                set_status(|s| s.running = false);
                NOW.notify_one();
                wait = Duration::from_secs(3600);
            }
            Err(Fail::Slow(secs)) => {
                log::warn!("Smart-Sync: Spotify bremst, warte {secs} s");
                set_status(|s| {
                    s.running = false;
                    s.ok = false;
                    s.text = spotify_api::gesperrt_text(now + secs);
                    s.next = now + secs + 60;
                });
                // (gleich danach, nicht erst nach einem ganzen Abstand: Der Abgleich steht ja noch aus)
                letzter = 0;
                wait = Duration::from_secs(secs + 60);
            }
            Err(Fail::Other(e)) => {
                log::warn!("Smart-Sync: {e}");
                set_status(|s| {
                    s.running = false;
                    s.ok = false;
                    s.text = e;
                    s.next = now + NACH_FEHLER;
                });
                letzter = 0;
                wait = Duration::from_secs(NACH_FEHLER);
            }
        }
    }
}

/// Für die Eltern-App: die Alben eines Künstlers mit ihrer Nummer, älteste zuerst (zum Wählen von–bis). Sind es noch
/// nicht alle, stimmen die Nummern nicht: dann nur, wie viele da sind und wie viele es werden
pub async fn artist_albums(http: &reqwest::Client, keys: &crate::spotify_search::Keys, cache: &Path, id: &str, singles: bool) -> Result<Result<Vec<(u32, String, String)>, (usize, usize)>, String> {
    if !valid_spotify_id(id) {
        return Err("Unbekannter Künstler".into());
    }
    let abo = Abo { id: id.into(), singles, ..Abo::default() };
    let l = crate::kuenstler::oeffnen(http, keys, cache, &crate::kuenstler::Woher::Kuenstler(id.into())).await.map_err(|e| e.text())?;
    if !(l.alle && l.arten) {
        return Ok(Err((l.alben.len(), l.gesamt)));
    }
    let albums = als_antwort(&l.alben, &l.name, abo.gruppen());
    Ok(Ok(wanted_from_albums(&albums, &abo).into_iter().enumerate().map(|(i, w)| (i as u32 + 1, w.title, w.uri.rsplit(':').next().unwrap_or_default().to_string())).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn album(id: &str, name: &str, date: &str) -> Value {
        json!({"uri": format!("spotify:album:{id}"), "name": name, "release_date": date, "artists": [{"name": "Erfundene Bande"}],
               "images": [{"url": "https://i.example/640", "width": 640}, {"url": "https://i.example/300", "width": 300}]})
    }

    #[test]
    fn categories_from_names() {
        assert_eq!(category_of("ZePoBox Hörspiele", ""), "audiobook");
        assert_eq!(category_of("ZePoBox Lieder", "[zepobox:category=other]"), "other");
        assert_eq!(category_of("ZePoBox Kinderlieder", ""), "music");
        assert_eq!(category_of("ZePoBox Podcasts", ""), "other");
    }

    #[test]
    fn playlist_items_become_albums_and_shows() {
        let items = json!([
            {"item": {"type": "track", "album": album("A1", "Folge 1", "2001-01-01")}},
            {"item": {"type": "track", "album": album("A1", "Folge 1", "2001-01-01")}},
            {"track": {"type": "track", "album": album("A2", "Folge 2", "2002-01-01")}},
            {"item": {"type": "episode", "show": {"uri": "spotify:show:S1", "name": "Wissen", "images": []}}},
            {"item": {"type": "track", "album": {"uri": "spotify:album:x;y", "name": "Kaputt"}}},
            {"item": null}
        ]);
        let w = wanted_from_items(&items, "audiobook");
        assert_eq!(w.iter().map(|x| x.uri.as_str()).collect::<Vec<_>>(), ["spotify:album:A1", "spotify:album:A2", "spotify:show:S1"]);
        assert_eq!(w[0].artist, "Erfundene Bande");
        assert_eq!(w[0].cover, "https://i.example/300");
        assert_eq!(w[2].artist, "");
    }

    #[test]
    fn artist_range_oldest_first() {
        let albums = vec![album("C", "Drei", "2003-01-01"), album("A", "Eins", "2001-01-01"), album("B", "Zwei", "2002-05-01")];
        let abo = Abo { id: "art".into(), name: "Reihe".into(), category: "audiobook".into(), from: 2, to: 3, ..Abo::default() };
        let w = wanted_from_albums(&albums, &abo);
        assert_eq!(w.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), ["Zwei", "Drei"]);
        assert_eq!(w[0].artist, "Reihe");
        let without = Abo { from: 1, to: 0, out: vec!["A2".into()], ..abo.clone() };
        assert!(wanted_from_albums(&albums, &without).iter().all(|w| w.uri != "spotify:album:A2"), "einzelne Alben ausgeschlossen");
        let all = Abo { from: 1, to: 0, ..abo };
        assert_eq!(wanted_from_albums(&albums, &all).len(), 3);
    }

    #[test]
    fn abo_mit_singles() {
        let eltern = Abo { id: "a".into(), ..Abo::default() };
        assert_eq!(eltern.gruppen(), "album", "bestehende Abos zählen weiter wie bisher");
        assert_eq!(Abo { singles: true, ..eltern.clone() }.gruppen(), ALLES);
        assert_eq!(Abo { kid: Some(Kid { at: 1, pool: String::new(), own: false }), ..eltern }.gruppen(), ALLES);
    }

    /// Budget aufgebraucht: Der Abgleich wartet still. Tippt jemand auf „Jetzt abgleichen“, geht es sofort und ohne Budget
    #[tokio::test]
    async fn abgleich_wartet_auf_sein_budget() {
        let _allein = WECKEN.lock().await;
        let dir = std::env::temp_dir().join(format!("zepobox-sync-budget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::spotify_api::init(dir.join("sperre.json"), true);
        let files = Files { settings: dir.join("sync.json"), konto: dir.join("konto.json"), keys: dir.join("keys.json"), media: dir.join("media.json"), cache: dir.clone(), box_name: "Testbox".into() };
        let id = "0123456789abcdef0123456789abcdef";
        std::fs::write(&files.keys, format!(r#"{{"client_id":"{id}","client_secret":"{id}"}}"#)).unwrap();
        std::fs::write(&files.media, r#"{"items":[]}"#).unwrap();
        SyncSettings { abos: vec![Abo { id: "BudgetAbo".into(), name: "Reihe".into(), category: "audiobook".into(), from: 1, ..Abo::default() }], ..SyncSettings::default() }.save(&files.settings).unwrap();
        let (http, lock) = (reqwest::Client::new(), tokio::sync::Mutex::new(()));
        let lauf = |von| crate::spotify_anfragen::fuer(von, run_once(&http, &files, &lock));
        crate::spotify_anfragen::fuer(SpotifyVon::Vorrat, async { while crate::spotify_anfragen::nehmen(crate::diagnose::ereignis::SpotifyWas::KuenstlerAlben, "").is_some() {} }).await;
        assert!(crate::spotify_anfragen::frei_in(SpotifyVon::Abgleich) > 0);
        trigger();
        let r = tokio::time::timeout(Duration::from_secs(20), lauf(SpotifyVon::Abgleich)).await.expect("hört nicht auf den Menschen");
        assert!(matches!(r, Err(Fail::Gewollt)), "kein Fehler, sondern gleich noch einmal");
        // (ein stiller Auftrag danach nimmt dem Menschen den Vorrang nicht weg)
        trigger();
        trigger_leise();
        assert!(MENSCH.load(Ordering::Relaxed));
        assert!(MediaList::load(&files.media).unwrap().items.is_empty());
        assert!(matches!(lauf(SpotifyVon::Wunsch).await, Ok((_, _, true))));
        assert!(!MediaList::load(&files.media).unwrap().items.is_empty(), "das Hinzufügen eines Künstlers hält das Budget nie auf");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Geht dem Abgleich mittendrin das Budget aus, sind die schon gelesenen Playlists gemerkt
    #[tokio::test]
    async fn gelesene_playlists_sind_gleich_gemerkt() {
        let _allein = WECKEN.lock().await;
        let dir = std::env::temp_dir().join(format!("zepobox-sync-zwischen-{}", std::process::id()));
        let id = "0".repeat(32);
        let mut gemerkt = false;
        for frei in 1..9 {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            spotify_api::init(dir.join("sperre.json"), true);
            let files = Files { settings: dir.join("sync.json"), konto: dir.join("konto.json"), keys: dir.join("keys.json"), media: dir.join("media.json"), cache: dir.clone(), box_name: "Testbox".into() };
            std::fs::write(&files.keys, format!(r#"{{"client_id":"{id}","client_secret":"{id}"}}"#)).unwrap();
            std::fs::write(&files.konto, r#"{"refresh_token":"x"}"#).unwrap();
            std::fs::write(&files.media, r#"{"items":[]}"#).unwrap();
            let abo = Abo { id: format!("Zwischen{frei}"), name: "Reihe".into(), ..Abo::default() };
            SyncSettings { enabled: true, playlists: vec![format!("EigeneZwischen{frei}")], abos: vec![abo], ..SyncSettings::default() }.save(&files.settings).unwrap();
            let (http, lock) = (reqwest::Client::new(), tokio::sync::Mutex::new(()));
            crate::spotify_anfragen::fuer(SpotifyVon::Abgleich, async {
                for _ in frei..10 {
                    crate::spotify_anfragen::nehmen(crate::diagnose::ereignis::SpotifyWas::KuenstlerAlben, "").unwrap();
                }
                trigger();
                let r = tokio::time::timeout(Duration::from_secs(20), run_once(&http, &files, &lock)).await.expect("hängt");
                gemerkt |= matches!(r, Err(Fail::Gewollt)) && !Gelesen::load(&files.cache).0.is_empty();
            })
            .await;
        }
        assert!(gemerkt);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `NOW` gibt es nur einmal: Wer darauf wartet, nähme einem anderen Test das Wecken weg
    static WECKEN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn mit_abos(name: &str, abos: Vec<Abo>, items: Value) -> Files {
        let dir = std::env::temp_dir().join(format!("zepobox-sync-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        spotify_api::init(dir.join("sperre.json"), true);
        let files = Files { settings: dir.join("sync.json"), konto: dir.join("konto.json"), keys: dir.join("keys.json"), media: dir.join("media.json"), cache: dir, box_name: "Testbox".into() };
        std::fs::write(&files.keys, json!({ "client_id": "0".repeat(32), "client_secret": "0".repeat(32) }).to_string()).unwrap();
        std::fs::write(&files.media, json!({ "items": items }).to_string()).unwrap();
        SyncSettings { abos, ..SyncSettings::default() }.save(&files.settings).unwrap();
        files
    }

    /// Viele neue Abos auf einmal: Die ersten Anfragen gehen sofort hinaus, der Rest wartet auf das Budget
    #[tokio::test]
    async fn gewuenschter_abgleich_fragt_nur_wenig_sofort() {
        let _allein = WECKEN.lock().await;
        let abos = (0..9).map(|n| Abo { id: format!("GleichAbo{n}"), name: format!("Reihe {n}"), ..Abo::default() }).collect();
        let files = mit_abos("gleich", abos, json!([]));
        let (http, lock) = (reqwest::Client::new(), tokio::sync::Mutex::new(()));
        crate::spotify_anfragen::fuer(SpotifyVon::Vorrat, async { while crate::spotify_anfragen::nehmen(crate::diagnose::ereignis::SpotifyWas::KuenstlerAlben, "").is_some() {} }).await;
        trigger();
        let r = tokio::time::timeout(Duration::from_secs(20), crate::spotify_anfragen::gewuenschter_abgleich(run_once(&http, &files, &lock))).await.expect("hängt");
        assert!(matches!(r, Err(Fail::Gewollt)));
        assert_eq!(spotify_api::gefragt("/artists/GleichAbo"), crate::spotify_anfragen::GLEICH as usize);
        let _ = std::fs::remove_dir_all(&files.cache);
    }

    /// „Folge von–bis“ zählt ab der ältesten: Solange Alben fehlen, kommt nichts Falsches dazu, und nichts verschwindet
    #[tokio::test]
    async fn folge_von_bis_wartet_auf_alle_alben() {
        let abo = Abo { id: "RieseVonBis".into(), name: "Reihe".into(), category: "audiobook".into(), from: 1, to: 3, ..Abo::default() };
        let da = json!([{ "id": "sp-a", "artist": "Reihe", "title": "Folge 2", "category": "audiobook", "source": { "kind": "spotify", "uri": "spotify:album:RieseVonBisAlbum2" }, "sync": "spotify" }]);
        let files = mit_abos("vonbis", vec![abo], da);
        let (http, lock) = (reqwest::Client::new(), tokio::sync::Mutex::new(()));
        let folgen = || {
            let mut f: Vec<String> = MediaList::load(&files.media).unwrap().items.iter().map(|i| uri_of(i).unwrap().rsplit("Album").next().unwrap().to_string()).collect();
            f.sort();
            f
        };
        assert!(run_once(&http, &files, &lock).await.is_ok());
        assert_eq!((folgen(), spotify_api::gefragt("/artists/RieseVonBis/")), (vec!["2".to_string()], 1));
        let keys = crate::spotify_search::load(&files.keys).unwrap();
        while let Some(r) = crate::kuenstler::nachlesen(&http, &keys, &files.cache, |_| true).await {
            r.unwrap();
        }
        assert!(run_once(&http, &files, &lock).await.is_ok());
        assert_eq!(folgen(), ["100", "200", "300"], "die ältesten nach dem Erscheinen; Folge 2 gehört nicht dazu");
        assert_eq!(crate::diagnose::startseite::tests::zuletzt(), Some(crate::diagnose::ereignis::Ausloeser::Abgleich));
        let _ = std::fs::remove_dir_all(&files.cache);
    }

    /// Der Abgleich läuft alle paar Minuten: Ohne Änderung darf er Spotify fast nichts fragen
    #[tokio::test]
    async fn zweiter_abgleich_fragt_fast_nichts() {
        let dir = std::env::temp_dir().join(format!("zepobox-sync-sparsam-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        spotify_api::init(dir.join("sperre.json"), true);
        let files = Files { settings: dir.join("sync.json"), konto: dir.join("konto.json"), keys: dir.join("suche.json"), media: dir.join("media.json"), cache: dir.join("cache"), box_name: "Wolkenschloss".into() };
        std::fs::write(&files.keys, json!({ "client_id": "0".repeat(32), "client_secret": "0".repeat(32) }).to_string()).unwrap();
        std::fs::write(&files.media, r#"{"items":[]}"#).unwrap();
        let abo = |id: &str, singles| Abo { id: id.into(), name: "Sparsam".into(), singles, ..Abo::default() };
        SyncSettings { enabled: false, abos: vec![abo("SparsamA", false), abo("SparsamB", true)], ..SyncSettings::default() }.save(&files.settings).unwrap();
        let (http, lock) = (reqwest::Client::new(), tokio::sync::Mutex::new(()));
        let lauf = || run_once(&http, &files, &lock);
        let keys = crate::spotify_search::load(&files.keys).unwrap();
        // zuerst je eine Seite, die gleich auf der Box ist; den Rest liest der Hintergrund
        assert!(lauf().await.is_ok_and(|(text, _, changed)| changed && text.contains("nach und nach")));
        assert_eq!((spotify_api::gefragt("/artists/Sparsam"), MediaList::load(&files.media).unwrap().items.len()), (2, 20));
        assert_eq!(artist_albums(&http, &keys, &files.cache, "SparsamA", false).await.unwrap(), Err((10, 14)));
        while let Some(r) = crate::kuenstler::nachlesen(&http, &keys, &files.cache, |_| true).await {
            r.unwrap();
        }
        assert!(lauf().await.is_ok_and(|(_, _, changed)| changed));
        let zahl = |list: &MediaList, id: &str| list.items.iter().filter(|i| uri_of(i).unwrap().contains(id)).count();
        let list = MediaList::load(&files.media).unwrap();
        assert_eq!((zahl(&list, "SparsamA"), zahl(&list, "SparsamB")), (13, 14), "ohne und mit Single");
        let vorher = spotify_api::gefragt("/artists/Sparsam");
        assert_eq!(vorher, 4, "zwei Künstler mit je zwei Seiten");
        for _ in 0..5 {
            assert!(lauf().await.is_ok_and(|(_, _, changed)| !changed));
        }
        assert_eq!(spotify_api::gefragt("/artists/Sparsam"), vorher, "die Alben sind gemerkt");
        // auch die Eltern-App nimmt die gemerkten
        assert_eq!(artist_albums(&http, &keys, &files.cache, "SparsamA", false).await.unwrap().unwrap().len(), 13);
        assert_eq!(spotify_api::gefragt("/artists/Sparsam"), vorher);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unveraenderte_playlist_wird_nicht_neu_gelesen() {
        let dir = std::env::temp_dir().join(format!("zepobox-sync-listen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut g = Gelesen::default();
        g.0.insert("P1".into(), ("v1".into(), vec![want("spotify:album:A")]));
        g.save(&dir);
        let g = Gelesen::load(&dir);
        let da = g.holen("P1", "v1", "music").expect("gleicher Stand");
        assert_eq!((da.len(), da[0].category.as_str()), (1, "music"), "umbenannt: neue Rubrik ohne neue Anfrage");
        assert!(g.holen("P1", "v2", "music").is_none(), "geändert");
        assert!(g.holen("P1", "", "music").is_none() && g.holen("P2", "v1", "music").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn abo_nur_alben_laesst_zusammenstellungen_weg() {
        let a = |id: &str, single, compilation| crate::suche::Album { id: id.into(), name: id.into(), single, compilation, ..Default::default() };
        let alle = [a("A", false, false), a("S", true, false), a("C", false, true)];
        assert_eq!(als_antwort(&alle, "X", "album").len(), 1);
        assert_eq!(als_antwort(&alle, "X", ALLES).len(), 3);
    }

    fn manual(id: &str, uri: &str) -> MediaItem {
        MediaItem { id: id.into(), artist: String::new(), title: "Von Hand".into(), category: "music".into(), cover: String::new(), options: Default::default(), source: Source::Spotify { uri: uri.into() }, sync: String::new(), kid: None }
    }

    fn want(uri: &str) -> Wanted {
        Wanted { uri: uri.into(), artist: "A".into(), title: uri.into(), category: "audiobook".into(), cover: String::new() }
    }

    #[test]
    fn apply_adds_removes_and_remembers_deletions() {
        let mut list = MediaList { items: vec![manual("m1", "spotify:album:M")], ..MediaList::default() };
        let mut s = SyncSettings::default();
        // neu: angelegt; von Hand vorhandenes bleibt von Hand
        let c = apply(&mut list, &[want("spotify:album:M"), want("spotify:album:N"), want("spotify:album:O")], &HashSet::new(), &mut s, true, 2000);
        assert_eq!(c.added, 2);
        assert_eq!(list.items.len(), 3);
        assert_eq!(list.items[0].sync, "");
        assert_eq!(s.known, ["spotify:album:N", "spotify:album:O"]);
        // die Eltern löschen N: kommt nicht wieder
        list.items.retain(|i| i.id != "sp-N");
        let c = apply(&mut list, &[want("spotify:album:N"), want("spotify:album:O")], &HashSet::new(), &mut s, true, 2000);
        assert_eq!((c.added, c.newly_hidden), (0, 1));
        assert_eq!(s.hidden, ["spotify:album:N"]);
        // O nicht mehr gewünscht: geht – aber nicht bei unvollständigem Abgleich
        let c = apply(&mut list, &[], &HashSet::new(), &mut s, false, 2000);
        assert_eq!(c.removed, 0);
        let c = apply(&mut list, &[], &HashSet::new(), &mut s, true, 2000);
        assert_eq!(c.removed, 1);
        assert_eq!(list.items.len(), 1, "der Eintrag von Hand bleibt immer");
        assert!(s.known.is_empty());
        // „keep“: Playlists gerade nicht gelesen – was darin stand, bleibt
        let mut s = SyncSettings::default();
        apply(&mut list, &[want("spotify:album:K")], &HashSet::new(), &mut s, true, 2000);
        let keep: HashSet<String> = ["spotify:album:K".to_string()].into();
        let c = apply(&mut list, &[], &keep, &mut s, true, 2000);
        assert_eq!(c.removed, 0);
        list.items.retain(|i| i.id != "sp-K");
        // Höchstzahl
        let mut s = SyncSettings::default();
        let c = apply(&mut list, &[want("spotify:album:P"), want("spotify:album:Q")], &HashSet::new(), &mut s, true, 2);
        assert_eq!(c.added, 1);
    }

    #[test]
    fn settings_are_clamped() {
        let s = SyncSettings { prefix: " x".into(), interval: 1, abos: vec![Abo { id: "bad id".into(), ..Abo::default() }, Abo { id: "ok1".into(), category: "evil".into(), from: 0, ..Abo::default() }], ..SyncSettings::default() }.clamped();
        assert_eq!((s.prefix.as_str(), s.anfang("Wolkenschloss")), ("", "Wolkenschloss"));
        assert_eq!(s.interval, TAG, "öfter als alle sechs Stunden geht nicht mehr");
        assert_eq!(SyncSettings { interval: 99_999, ..SyncSettings::default() }.clamped().interval, 7 * TAG);
        assert_eq!(s.abos.len(), 1);
        assert_eq!((s.abos[0].category.as_str(), s.abos[0].from), ("audiobook", 1));
    }

    /// Am Anfang gilt der Name der Box; das Wort von früher geht weiter, eigene Wörter der Eltern bleiben
    #[test]
    fn woerter_am_anfang_sind_der_name_der_box() {
        let von = |text: &str| serde_json::from_str::<SyncSettings>(text).unwrap().clamped();
        let mut s = von(r#"{"prefix":"MuPiBox","interval":240}"#);
        assert_eq!((s.anfang("Leo"), s.frueher.as_str(), s.interval), ("Leo", "MuPiBox", TAG));
        assert_eq!(s.clone().clamped(), s, "noch einmal laden ändert nichts");
        for (name, rest) in [("MuPiBox Hörspiele", Some(" hörspiele")), ("Leo", Some("")), ("leo-Musik", Some("-musik")), ("Leonies Lieder", None), ("Party", None)] {
            assert_eq!(s.rest("Leo", name).as_deref(), rest, "{name}");
        }
        // unverändert gespeichert: keine eigene Wahl, das alte Wort bleibt
        s.setze_anfang("Leo", "Leo");
        assert!(!s.prefix_eigen && s.frueher == "MuPiBox");
        s.setze_anfang("ZePoBox", "Leo");
        let s = s.clamped();
        assert_eq!((s.anfang("Leo"), s.frueher.as_str()), ("ZePoBox", ""), "selbst gewählt gilt auch „ZePoBox“");
        assert!(s.rest("Leo", "Leo Musik").is_none());
        assert_eq!(von(r#"{"prefix":"Kinder"}"#).anfang("Leo"), "Kinder");
        // der Name der Box entscheidet nicht über die Rubrik
        assert_eq!(category_of(&SyncSettings::default().rest("Hörspielkiste", "Hörspielkiste Lieder").unwrap(), ""), "music");
    }

    /// Die Box heißt neu, die Playlists noch wie vorher: Was auf der Box ist, bleibt. Mit denselben Wörtern gilt „leer“
    #[test]
    fn umbenennen_nimmt_nichts_weg() {
        let s = SyncSettings { from_playlists: vec!["spotify:album:A".into()], gefunden_mit: vec!["leo".into()], ..SyncSettings::default() };
        assert!(s.nur_umbenannt("Mia") && !s.nur_umbenannt("Leo"));
        assert!(!SyncSettings { from_playlists: Vec::new(), ..s }.nur_umbenannt("Mia"));
    }

    /// Ausschalten und einschalten löst keinen Abgleich aus
    #[test]
    fn nach_dem_einschalten_nicht_gleich_neu() {
        let (t, tag) = (1_800_000_000, u64::from(TAG) * 60);
        assert_eq!(noch_warten(0, TAG, t), 0, "noch nie");
        assert_eq!(noch_warten(t - 3600, TAG, t), tag - 3600);
        assert_eq!(noch_warten(t - tag - 5, TAG, t), 0);
        assert_eq!(noch_warten(t + 50 * tag, TAG, t), tag, "falsche Uhr");
        let dir = std::env::temp_dir().join(format!("zepobox-merker-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Merker::save(&Status { last: t, ok: true, herkunft: vec![("a".into(), "b".into())], ..Status::default() }, &dir);
        let m = Merker::load(&dir).unwrap();
        assert_eq!((m.status.last, m.herkunft.len()), (t, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parents_hand_an_item_to_the_sync() {
        let mut list = MediaList { items: vec![manual("m1", "spotify:album:A1"), manual("m2", "spotify:album:A2")], ..MediaList::default() };
        let mut s = SyncSettings { from_playlists: vec!["spotify:album:A1".into()], ..SyncSettings::default() };
        let herkunft = [("spotify:album:A1".to_string(), "ZePoBox Musik".to_string())];
        let k = konflikte(&list, &s, &herkunft);
        assert_eq!((k.len(), k[0].uri.as_str(), k[0].playlists.as_slice()), (1, "spotify:album:A1", ["ZePoBox Musik".to_string()].as_slice()));
        assert!(!uebergeben(&mut list, &mut s, "spotify:album:A2"), "steht in keiner Playlist");
        assert!(uebergeben(&mut list, &mut s, "spotify:album:A1"));
        assert_eq!((list.items[0].sync.as_str(), list.items[0].id.as_str(), list.items[1].sync.as_str()), (MARK, "m1", ""));
        assert!(konflikte(&list, &s, &herkunft).is_empty() && !uebergeben(&mut list, &mut s, "spotify:album:A1"));
        // aus der Playlist genommen: Der übergebene Eintrag geht, der von Hand angelegte bleibt
        apply(&mut list, &[], &HashSet::new(), &mut s, true, 100);
        assert_eq!(list.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["m2"]);
    }
}
