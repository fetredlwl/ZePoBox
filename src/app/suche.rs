//! Suche am Display und Sortieren der Startseite, wie im Fork (Seiten search, search-artist, search-album).
//!
//! Drei Ebenen: die Suche selbst (Feld, Tastatur, Treffer), darüber Künstler- und Eintragsseite. Jede Ebene ist eine
//! Reihe Cover; `Tap` sagt, was ein Tipp darauf tut. Alles, was das Netz braucht, läuft nebenher und meldet sich mit
//! `SearchMsg` zurück.

use crate::spotify_anfragen::blaettern;
use std::collections::HashSet;
use std::future::Future;

use super::*;
use crate::media::CATEGORIES;
use crate::suche::{Album, Art, Ding, Fehler, Hit, ListsInfo, OnBox, Own, PoolEntry, Put, Suche, Wished, in_order, norm, rank};
use crate::ui::{Mark, SearchView, Tile};

const MAX_HITS: usize = 40;
const TOAST: Duration = Duration::from_secs(4);
/// So lange wackeln die Cover weiter, wenn niemand mehr tippt oder wischt
const WACKELN: Duration = Duration::from_secs(30);
const VON_DEN_ELTERN: &str = "Das haben deine Eltern ausgesucht.\nFrag sie, wenn es weg soll.";
const WAS_WEG: &str = "Was soll weg?";
const REST_VON_DEN_ELTERN: &str = "Das andere haben deine Eltern ausgesucht.";
/// So lange nach dem Wechsel der Seite ändert ein Tipp noch nichts: Er galt wohl der Seite davor
const DOPPELTIPP: Duration = Duration::from_millis(700);

/// Wo gesucht wird (Kacheln am Start der Suche)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Mode {
    Own,
    Spotify,
    Playlists,
    Podcasts,
    Radio,
}

impl Mode {
    fn key(self) -> &'static str {
        match self {
            Mode::Own => "own",
            Mode::Spotify => "spotify",
            Mode::Playlists => "playlists",
            Mode::Podcasts => "podcasts",
            Mode::Radio => "radio",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Mode::Own => "Meine",
            Mode::Spotify => "Spotify",
            Mode::Playlists => "Playlists",
            Mode::Podcasts => "Podcasts",
            Mode::Radio => "Radio",
        }
    }

    fn tile_name(self) -> &'static str {
        if self == Mode::Own { "Einträge verwalten" } else { self.label() }
    }

    fn tile(self) -> Tile {
        Tile::theme(match self {
            Mode::Own => "M4 6h10M4 12h10M4 18h6 M17 14l3 3-3 3M20 17h-6",
            Mode::Spotify => "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18z M7.2 9.6c3.3-1 6.9-.7 9.8.9 M7.8 12.7c2.7-.8 5.6-.5 8 .8 M8.5 15.6c2-.5 4.2-.3 5.9.6",
            Mode::Podcasts => "M4 15v-3a8 8 0 0 1 16 0v3 M4 15h3v6H5a1 1 0 0 1-1-1z M20 15h-3v6h2a1 1 0 0 0 1-1z",
            Mode::Radio => "M5 9h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2z M7 9 17 4 M15.5 12.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 1 0 0-5z M6.5 13.5h3M6.5 16.5h3",
            Mode::Playlists => "M4 6h11M4 11h11M4 16h7 M16.5 15a2.5 2.5 0 1 0 0 5a2.5 2.5 0 1 0 0-5z M19 17.5V8l2-1",
        })
    }
}

const PAUSE: &str = "Spotify macht gerade Pause – versuch es später noch einmal.";

const HEUTE_KEINE: &str = "Heute keine neue Playlist mehr.";
const NICHT_FUER_KINDER: &str = " ist nicht für Kinder.";

/// Macht die Suche bei Spotify gerade Pause?
fn pause() -> bool {
    crate::spotify_api::gesperrt(crate::diagnose::ereignis::SpotifyBereich::Suche).is_some()
}

const PLAY: &str = "M8 5v14l11-7z";
const PLUS: &str = "M12 5v14M5 12h14";
const STAR: &str = "M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9z";
const CHECK: &str = "M5 12.5l4.5 4.5L19 7.5";
const CROSS: &str = "M6 6l12 12M18 6 6 18";
const MOVE: &str = "M4 8h14l-3-3M20 16H6l3 3";
const BOOK: &str = "M12 6.5C10 5 6.5 4.3 3 4.8V18.6C6.5 18.1 10 18.7 12 20.2C14 18.7 17.5 18.1 21 18.6V4.8C17.5 4.3 14 5 12 6.5z M12 6.5V20.2";
const NOTES: &str = "M9 18V6l11-2v12 M6.5 15.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 1 0 0-5z M17.5 13.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 1 0 0-5z";

/// Treffer aus dem Netz (Spotify, Podcasts, Radio) zu einem Text
#[derive(Default)]
struct Found {
    q: String,
    hits: Vec<Hit>,
    more: bool,
    next: usize,
    busy: bool,
    failed: bool,
}

/// Was ein Tipp auf ein Cover tut
#[derive(Debug, Clone)]
enum Tap {
    Nothing,
    Mode(Mode),
    /// bei Spotify, Podcasts oder Radio nachsehen
    Ask(Mode),
    LibArtist(Artist),
    LibItem(String),
    Own(Own),
    PoolArtist(PoolEntry),
    Pool(PoolEntry, Option<Album>),
    Kids(Hit),
    Hit(Hit),
    NewPlaylist,
    /// nur ein Satz dazu
    Tell(String),
    // auf der Eintragsseite
    Play,
    Tabs,
    Targets,
    Songs,
    /// Single mit einem Titel: gleich das Lied nehmen, statt es in einem „Album“ auszusuchen
    OnlySong,
    Song(Ding),
    Remove,
    Delete,
    Yes,
    Tab(&'static str),
    Target(String, String),
}

struct Row {
    name: String,
    sub: String,
    /// Schild auf dem Cover: „Song“, „Album“, „Playlist“ … (Künstler sind rund)
    kind: &'static str,
    cover: String,
    round: bool,
    mark: Mark,
    dim: bool,
    tile: Option<Tile>,
    tap: Tap,
}

impl Row {
    fn new(name: &str, cover: &str, tap: Tap) -> Row {
        Row { name: name.into(), sub: String::new(), kind: "", cover: cover.into(), round: false, mark: Mark::None, dim: false, tile: None, tap }
    }

    fn tile(name: &str, tile: Tile, tap: Tap) -> Row {
        Row { tile: Some(tile), ..Row::new(name, "", tap) }
    }

    fn ding(d: &Ding, tap: Tap) -> Row {
        Row { sub: sub_of(d), kind: if d.art == Art::Artist { "" } else { kind_of(d) }, round: d.art == Art::Artist, ..Row::new(&d.name, &d.cover, tap) }
    }

    fn marked(mut self, mark: Mark) -> Row {
        self.mark = mark;
        self
    }

    fn dimmed(mut self, dim: bool) -> Row {
        self.dim = dim;
        self
    }
}

/// Was es ist
fn kind_of(d: &Ding) -> &'static str {
    match d.art {
        Art::Artist => "Künstler",
        Art::Radio => "Radiosender",
        // (eine Single ist bei Spotify ein Album mit einem Titel, für das Kind ein Lied)
        _ if d.is_song() => "Song",
        Art::Album | Art::Track => "Album",
        Art::Playlist => "Playlist",
        Art::Show | Art::Podcast | Art::Ard => "Podcast",
    }
}

/// Derselbe Song kommt oft zweimal: einzeln und als Single. Gezeigt wird er einmal, als Single: Die kann auf die
/// Startseite und in eine Playlist. `shown`: was darüber schon aus dem Vorrat steht.
fn merged<'a>(hits: &'a [Hit], shown: &[Ding]) -> Vec<&'a Hit> {
    let same = |song: &Ding, single: &Ding| {
        single.art == Art::Album && single.is_song() && (song.album == single.key || (norm(&song.name) == norm(&single.name) && norm(&song.artist) == norm(&single.artist)))
    };
    let mut out: Vec<&Hit> = Vec::new();
    for h in hits {
        let shown_already = shown.iter().any(|s| s.ident() == h.ding.ident() || (h.ding.art == Art::Track && same(&h.ding, s)));
        let h = if h.ding.art == Art::Track { hits.iter().find(|a| same(&h.ding, &a.ding)).unwrap_or(h) } else { h };
        if !shown_already && !shown.iter().any(|s| s.ident() == h.ding.ident()) && !out.iter().any(|o| o.ding.ident() == h.ding.ident()) {
            out.push(h);
        }
    }
    out
}

/// Was davon aus dem Vorrat kommt
fn freigegebene(rows: &[Row]) -> Vec<Ding> {
    rows.iter()
        .filter_map(|r| match &r.tap {
            Tap::Pool(p, a) => Some(Subject::Pool(p.clone(), a.clone()).ding()),
            Tap::PoolArtist(p) => Some(p.ding.clone()),
            _ => None,
        })
        .collect()
}

/// Zweite Zeile eines Treffers
fn sub_of(d: &Ding) -> String {
    let kind = kind_of(d);
    if d.artist.is_empty() || matches!(d.art, Art::Artist | Art::Radio) { kind.into() } else { format!("{kind} · {}", d.artist) }
}

/// Wie die Reiter der Startseite heißen
fn tab_name(category: &str) -> &'static str {
    match category {
        "audiobook" => "Hörspiele",
        "music" => "Musik",
        _ => "Radio & Podcasts",
    }
}

enum Subject {
    NewPlaylist(String),
    Own(Own),
    Pool(PoolEntry, Option<Album>),
    Kids(Hit),
    /// zu wünschen (oder ein Song)
    Wish(Hit),
}

impl Subject {
    fn ding(&self) -> Ding {
        match self {
            Subject::NewPlaylist(name) => Ding::new(Art::Playlist, "", name, "", ""),
            Subject::Own(o) => o.ding.clone(),
            Subject::Pool(p, None) => p.ding.clone(),
            Subject::Pool(p, Some(a)) => Ding::of_album(a, &p.ding.name),
            Subject::Kids(h) | Subject::Wish(h) => h.ding.clone(),
        }
    }
}

#[derive(Clone, PartialEq)]
enum View {
    Main,
    Tabs,
    Targets,
    Songs,
    Song(Ding),
    Remove,
    Delete,
}

struct AlbumPage {
    subject: Subject,
    view: View,
    songs: Option<Vec<Hit>>,
    /// Song: in diesen Playlists ist er schon
    containing: HashSet<String>,
    explicit: bool,
    busy: bool,
}

struct ArtistPage {
    ding: Ding,
    /// freigegeben: das Kind holt selbst
    pool: Option<PoolEntry>,
    hits: Vec<Hit>,
    more: bool,
    next: usize,
    loading: bool,
    failed: Option<String>,
    choosing: bool,
    busy: bool,
}

enum Page {
    Artist(Box<ArtistPage>),
    Album(Box<AlbumPage>),
}

pub(super) enum SearchMsg {
    Info(ListsInfo),
    Found { mode: Mode, q: String, offset: usize, result: Result<(Vec<Hit>, bool), Fehler> },
    /// Weitere Alben eines freigegebenen Künstlers
    MehrAlben { artist: String, result: Box<Result<PoolEntry, Fehler>> },
    Albums { artist: String, offset: usize, result: Result<(Vec<Hit>, bool), Fehler> },
    OnlySong { of: String, result: Result<Vec<Hit>, Fehler> },
    Songs { of: String, result: Result<Vec<Hit>, Fehler> },
    Containing { song: String, lists: HashSet<String> },
    Explicit { album: String },
    /// Eine Aktion ist fertig: der Satz dazu
    /// Eine Aktion ist fertig; `page`: Nummer der Seite, auf der sie begann (None: am Start der Suche)
    Done { page: Option<u64>, result: Result<String, Fehler> },
}

#[derive(Default)]
pub(super) struct SearchUi {
    text: String,
    mode: Option<Mode>,
    /// Name einer neuen Playlist wird getippt
    naming: bool,
    keys: bool,
    digits: bool,
    found: HashMap<&'static str, Found>,
    /// Seiten über der Suche, jede mit der Stelle, an der das Kind darunter stand
    pages: Vec<(Page, usize)>,
    /// … und ihre laufenden Nummern (eine späte Antwort schließt nur die Seite, auf der die Aktion begann)
    page_nrs: Vec<u64>,
    next_page_nr: u64,
    /// … und die Stelle am Start der Suche, während ein Bereich gewählt ist
    start_at: usize,
    taps: Vec<Tap>,
    /// Was die Reihe gerade zeigt, und ihre Nummer (`SearchView::nr`)
    reihe: (String, i32),
    /// Seit wann die Seite zu sehen ist
    seite_seit: Option<Instant>,
    /// Vom roten Kreuz der Startseite aus hier: nur entfernen, danach zurück dorthin
    vom_kreuz: bool,
    /// … bei mehreren im selben Ordner: nur diese
    nur: Vec<String>,
    /// … und im Ordner liegt auch etwas von den Eltern
    nur_teil: bool,
    // Stand der Box
    pool: Vec<PoolEntry>,
    own: Vec<Own>,
    on_box: Option<OnBox>,
    wished: HashSet<String>,
    info: ListsInfo,
    read_at: Option<Instant>,
    pub(super) sorting: bool,
    toast_until: Option<Instant>,
}

impl SearchUi {
    fn there(&self, ident: &str) -> bool {
        self.on_box.as_ref().is_some_and(|b| b.has(ident))
    }

    fn at_start(&self) -> bool {
        self.pages.is_empty() && self.mode.is_none() && self.text.is_empty() && !self.naming
    }
}

impl App {
    fn visible_tabs(&self) -> Vec<&'static str> {
        let tabs: Vec<&'static str> = CATEGORIES.iter().copied().filter(|c| !self.config.display.hidden.iter().any(|h| h == c)).collect();
        if tabs.is_empty() { CATEGORIES.to_vec() } else { tabs }
    }

    pub(super) fn toast(&mut self, text: &str) {
        self.search.toast_until = Some(Instant::now() + TOAST);
        self.ui.send(UiMsg::Toast(text.to_string()));
    }

    pub(super) fn seite_neu_zu_sehen(&mut self) {
        self.search.seite_seit = Some(Instant::now());
    }

    /// Gerade erst auf dieser Seite?
    fn eben_gewechselt(&self) -> bool {
        self.search.seite_seit.is_some_and(|t| t.elapsed() < DOPPELTIPP)
    }

    /// Für die Diagnose: wie gerade getippt wurde
    fn tipps_jetzt(&self) -> diagnose::Tipps {
        let ms = |t: Instant| t.elapsed().as_millis() as u64;
        diagnose::Tipps {
            seite_ms: self.search.seite_seit.map(ms),
            tipp_ms: self.tipps.iter().rev().nth(1).copied().map(ms),
            zahl: self.tipps.iter().filter(|t| t.elapsed() < Duration::from_secs(10)).count() as u32,
            war_dunkel: self.geweckt.is_some_and(|t| t.elapsed() < Duration::from_secs(10)),
        }
    }

    fn search_msg(&self) -> impl Fn(SearchMsg) + Send + 'static {
        let tx = self.internal.clone();
        move |m| {
            let _ = tx.send(Internal::Search(m));
        }
    }

    /// Stand der Box neu lesen (Vorrat, vom Kind Geholtes, Wünsche)
    fn search_read(&mut self) {
        let s = &mut self.search;
        s.pool = self.suche.pool();
        s.own = self.suche.own();
        s.on_box = Some(self.suche.on_box());
        s.wished = self.suche.wished();
        s.read_at = Some(Instant::now());
        let (suche, send) = (self.suche.clone(), self.search_msg());
        tokio::spawn(async move { send(SearchMsg::Info(suche.info().await)) });
    }

    pub(super) fn search_tick(&mut self) {
        if self.search.toast_until.is_some_and(|t| Instant::now() >= t) {
            self.search.toast_until = None;
            self.ui.send(UiMsg::Toast(String::new()));
        }
        if self.search.sorting && self.last_touch.elapsed() >= WACKELN {
            self.sort_end();
        }
        if self.screen == Screen::Search && self.search.read_at.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
            self.search_read();
            self.push_search(None);
        }
    }

    /// Neue Einstellungen oder Bibliothek
    pub(super) fn search_reload(&mut self) {
        self.ui.send(UiMsg::SearchOn { search: self.kind_darf(self.config.search.display), sort: self.kind_darf(self.config.search.sort_start) });
        self.ui.send(UiMsg::TrackSortable(self.kind_darf(self.config.search.playlist_sort)));
        if self.search.sorting && !self.kind_darf(true) {
            self.sort_end();
        }
        // (das Kreuz geht auch ohne Suche am Display)
        let kreuz = self.search.vom_kreuz && self.screen == Screen::Search;
        if !self.kind_darf(self.config.search.display || kreuz) {
            self.search.pages.clear();
            self.search.page_nrs.clear();
            if self.screen == Screen::Search {
                self.go(Screen::Home);
            }
        } else if self.search.read_at.is_some() {
            self.search_read();
            if self.screen == Screen::Search {
                self.push_search(None);
            }
        }
    }

    // ---------- Seite öffnen, zurück ----------

    pub(super) fn search_open_page(&mut self) {
        if !self.kind_darf(self.config.search.display) {
            return;
        }
        self.search_neu();
        self.push_search(Some(0));
        self.go(Screen::Search);
    }

    fn search_neu(&mut self) {
        let toast_until = self.search.toast_until;
        self.search = SearchUi { toast_until, next_page_nr: self.search.next_page_nr, reihe: std::mem::take(&mut self.search.reihe), ..SearchUi::default() };
        self.search_read();
    }

    /// Ein Schritt zurück: genau dorthin, wo das Kind war
    pub(super) fn search_back(&mut self) {
        let s = &mut self.search;
        if s.vom_kreuz {
            // (Frage → Auswahl im Ordner → Startseite)
            let at = s.pages.pop().map(|(_, at)| at);
            s.page_nrs.pop();
            return match at.filter(|_| s.mode.is_some()) {
                Some(at) => self.push_search(Some(at)),
                None => self.go(Screen::Home),
            };
        }
        if let Some((page, at)) = s.pages.last_mut() {
            let at = *at;
            match page {
                Page::Album(p) if p.view != View::Main && !matches!(p.subject, Subject::NewPlaylist(_)) => {
                    p.view = if matches!(p.view, View::Song(_)) { View::Songs } else { View::Main };
                    self.push_search(Some(0));
                }
                Page::Artist(p) if p.choosing => {
                    p.choosing = false;
                    self.push_search(Some(0));
                }
                _ => {
                    s.pages.pop();
                    s.page_nrs.pop();
                    self.push_search(Some(at));
                }
            }
            return;
        }
        if s.naming {
            (s.naming, s.keys) = (false, false);
            s.text.clear();
            self.push_search(Some(0));
        } else if s.mode.is_some() || !s.text.is_empty() {
            (s.mode, s.keys) = (None, false);
            s.text.clear();
            let at = s.start_at;
            self.push_search(Some(at));
        } else {
            self.go(Screen::Home);
        }
    }

    // ---------- Tippen ----------

    pub(super) fn search_field(&mut self) {
        if !self.search.keys && self.search.pages.is_empty() {
            self.search.keys = true;
            self.push_search(Some(0));
        }
    }

    pub(super) fn search_key(&mut self, key: &str) {
        let s = &mut self.search;
        if !s.pages.is_empty() {
            return;
        }
        let max = if s.naming { 40 } else { 60 };
        match key {
            "HIDE" => s.keys = false,
            "DIGITS" => s.digits = !s.digits,
            "CLEAR" => s.text.clear(),
            "BKSP" => {
                s.text.pop();
            }
            "OK" => return self.search_ok(),
            k if k.chars().count() == 1 && s.text.chars().count() < max && !(k == " " && s.text.is_empty()) => s.text.push_str(k),
            _ => return,
        }
        self.push_search(Some(0));
    }

    /// „Suchen“ bzw. „Anlegen“
    fn search_ok(&mut self) {
        if self.search.naming {
            let name = self.search.text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !name.is_empty() {
                self.search.keys = false;
                self.open_album(Subject::NewPlaylist(name), 0);
            }
            return;
        }
        if let Some(mode) = self.search.mode {
            self.search.keys = false;
            self.ask(mode, 0);
        }
    }

    // ---------- Im Netz nachsehen ----------

    fn ask(&mut self, mode: Mode, offset: usize) {
        let q = self.search.text.trim().to_string();
        let tips = q.is_empty() && matches!(mode, Mode::Podcasts | Mode::Radio);
        if !tips && q.chars().count() < 2 {
            return self.push_search(Some(0));
        }
        let f = self.search.found.entry(mode.key()).or_default();
        if f.busy && f.q == q {
            return;
        }
        if offset == 0 {
            *f = Found { q: q.clone(), ..Found::default() };
        }
        f.busy = true;
        let (suche, send) = (self.suche.clone(), self.search_msg());
        tokio::spawn(async move {
            let result = match mode {
                Mode::Spotify if offset > 0 => blaettern(suche.search(&q, offset)).await,
                Mode::Spotify => suche.search(&q, offset).await,
                m => suche.kids(m == Mode::Radio, &q).await.map(|h| (h, false)),
            };
            send(SearchMsg::Found { mode, q, offset, result });
        });
        self.push_search((offset == 0).then_some(0));
    }

    /// Das Ende der Reihe ist nah: die nächste Seite holen
    pub(super) fn search_near_end(&mut self, index: usize) {
        // (schon viel geblättert: still, bis wieder etwas geht)
        if index + 6 < self.search.taps.len() || !crate::spotify_anfragen::blaettern_frei() {
            return;
        }
        if let Some((page, _)) = self.search.pages.last() {
            if let Page::Artist(p) = page
                && p.more
                && !p.loading
                && !p.choosing
            {
                self.load_albums(true);
            }
            return;
        }
        let text = self.search.text.trim();
        if let Some(f) = self.search.found.get(Mode::Spotify.key())
            && f.more
            && !f.busy
            && f.q == text
            && matches!(self.search.mode, None | Some(Mode::Spotify))
        {
            let next = f.next;
            self.ask(Mode::Spotify, next);
        }
    }

    /// `blaettert`: Das Kind ist am Ende der Reihe (sonst hat es den Künstler gerade geöffnet)
    fn load_albums(&mut self, blaettert: bool) {
        let Some((Page::Artist(p), _)) = self.search.pages.last_mut() else { return };
        p.loading = true;
        let (id, offset, freigegeben) = (p.ding.key.clone(), p.next, p.pool.is_some());
        let (suche, send) = (self.suche.clone(), self.search_msg());
        if freigegeben {
            tokio::spawn(async move {
                let result = Box::new(if blaettert { blaettern(suche.mehr_alben(&id)).await } else { suche.mehr_alben(&id).await });
                send(SearchMsg::MehrAlben { artist: id, result });
            });
            return;
        }
        tokio::spawn(async move {
            let result = if blaettert { blaettern(suche.artist(&id, offset)).await } else { suche.artist(&id, offset).await };
            send(SearchMsg::Albums { artist: id, offset, result });
        });
    }

    fn error_text(e: &Fehler) -> &'static str {
        match e {
            Fehler::Gesperrt | Fehler::Spaeter => PAUSE,
            Fehler::Grenze => HEUTE_KEINE,
            Fehler::Text(t) => {
                log::info!("Suche am Display: {t}");
                "Das hat nicht geklappt."
            }
        }
    }

    /// Der Satz für ein Kind, das gerade etwas wollte. Lag es an Spotify, zählt die Pause mit
    fn absage(wo: AbsageWo, e: &Fehler) -> &'static str {
        if matches!(e, Fehler::Gesperrt) {
            crate::spotify_anfragen::abgewiesen();
        }
        Self::absage_melden(wo, e)
    }

    /// Beim Weiterblättern kommt nichts nach (gesucht hat das Kind da nichts: Es zählt nicht als abgewiesen)
    fn nachladen(e: &Fehler) -> &'static str {
        Self::absage_melden(AbsageWo::Nachladen, e)
    }

    fn absage_melden(wo: AbsageWo, e: &Fehler) -> &'static str {
        let grund = match e {
            Fehler::Gesperrt | Fehler::Spaeter => AbsageGrund::SpotifyPause,
            Fehler::Grenze => AbsageGrund::Grenze,
            Fehler::Text(_) => AbsageGrund::GingNicht,
        };
        diagnose::absage(wo, grund);
        Self::error_text(e)
    }

    pub(super) fn on_search(&mut self, msg: SearchMsg) {
        match msg {
            SearchMsg::Info(info) => {
                if self.search.info == info {
                    return;
                }
                self.search.info = info;
            }
            SearchMsg::Found { mode, q, offset, result } => {
                let Some(f) = self.search.found.get_mut(mode.key()).filter(|f| f.q == q) else { return };
                f.busy = false;
                match result {
                    Ok((hits, more)) => {
                        if offset == 0 && hits.is_empty() {
                            diagnose::absage(AbsageWo::Suche, AbsageGrund::Leer);
                        }
                        let known: HashSet<String> = f.hits.iter().map(|h| h.ding.ident()).collect();
                        f.hits.extend(hits.into_iter().filter(|h| !known.contains(&h.ding.ident())));
                        (f.more, f.next) = (more, offset + crate::spotify_api::PAGE);
                    }
                    // (genug geblättert: was da ist, bleibt stehen, später geht es weiter)
                    Err(Fehler::Spaeter) if offset > 0 => {}
                    Err(e) => {
                        (f.more, f.failed) = (false, true);
                        // (von selbst nachgeladen hat das Kind nichts)
                        let text = if offset == 0 { Self::absage(AbsageWo::Suche, &e) } else { Self::nachladen(&e) };
                        // (in der Pause steht der Satz schon über den Treffern, solange die Tastatur offen ist)
                        let steht_da = mode == Mode::Spotify && self.search.mode == Some(mode) && self.search.keys && pause();
                        if self.screen == Screen::Search && !steht_da {
                            self.toast(text);
                        }
                    }
                }
            }
            SearchMsg::Albums { artist, offset, result } => {
                let page = self.search.pages.iter_mut().find_map(|(p, _)| match p {
                    Page::Artist(p) if p.ding.key == artist => Some(p),
                    _ => None,
                });
                let Some(p) = page else { return };
                p.loading = false;
                match result {
                    Ok((hits, more)) => {
                        p.hits.extend(hits);
                        (p.more, p.next) = (more, offset + crate::spotify_api::PAGE);
                    }
                    Err(Fehler::Spaeter) if offset > 0 => {}
                    Err(e) => (p.more, p.failed) = (false, Some(if offset == 0 { Self::absage(AbsageWo::SucheKuenstler, &e) } else { Self::nachladen(&e) }.into())),
                }
            }
            SearchMsg::MehrAlben { artist, result } => {
                let page = self.search.pages.iter_mut().find_map(|(p, _)| match p {
                    Page::Artist(p) if p.ding.key == artist => Some(p),
                    _ => None,
                });
                let Some(p) = page else { return };
                p.loading = false;
                match *result {
                    Ok(e) => {
                        p.more = e.mehr;
                        if let Some(alt) = self.search.pool.iter_mut().find(|x| x.id == e.id) {
                            *alt = e.clone();
                        }
                        p.pool = Some(e);
                    }
                    Err(Fehler::Spaeter) => {}
                    // (was da ist, bleibt stehen)
                    Err(e) => (p.more, p.failed) = (false, Some(Self::nachladen(&e).into())),
                }
            }
            SearchMsg::OnlySong { of, result } => {
                let Some((Page::Album(p), _)) = self.search.pages.last_mut() else { return };
                let d = p.subject.ding();
                if d.ident() != of || !p.busy {
                    return;
                }
                p.busy = false;
                match result.map(|l| l.into_iter().next()) {
                    Ok(Some(song)) => {
                        let wished = self.search.wished.contains(&song.ding.ident());
                        let at = self.search.taps.iter().position(|t| matches!(t, Tap::OnlySong)).unwrap_or(0);
                        let choose = song.allowed || !wished;
                        self.open_album(Subject::Wish(song), at);
                        if choose && let Some((Page::Album(p), _)) = self.search.pages.last_mut() {
                            p.view = View::Targets;
                        }
                    }
                    Ok(None) => {
                        diagnose::absage(AbsageWo::SucheTitel, AbsageGrund::NichtFuerKinder);
                        self.toast(&format!("{}{NICHT_FUER_KINDER}", d.name));
                    }
                    Err(e) => {
                        let text = Self::absage(AbsageWo::SucheTitel, &e);
                        self.toast(text);
                    }
                }
            }
            SearchMsg::Songs { of, result } => {
                let Some((Page::Album(p), _)) = self.search.pages.last_mut() else { return };
                if p.subject.ding().ident() != of {
                    return;
                }
                match result {
                    Ok(songs) => p.songs = Some(songs),
                    Err(e) => {
                        p.view = View::Main;
                        let text = Self::absage(AbsageWo::SucheTitel, &e);
                        self.toast(text);
                    }
                }
            }
            SearchMsg::Containing { song, lists } => {
                let Some((Page::Album(p), _)) = self.search.pages.last_mut() else { return };
                if p.subject.ding().key == song {
                    p.containing = lists;
                }
            }
            SearchMsg::Explicit { album } => {
                for (page, _) in &mut self.search.pages {
                    if let Page::Album(p) = page
                        && p.subject.ding().key == album
                    {
                        p.explicit = true;
                    }
                }
            }
            SearchMsg::Done { page, result } => {
                self.search_read();
                // (ist das Kind inzwischen woanders, bleibt dessen Seite offen; der Hinweis kommt trotzdem)
                let same = page.is_some() && self.search.page_nrs.last().copied() == page;
                match result {
                    Ok(text) => {
                        self.toast(&text);
                        if same && let Some((_, at)) = self.search.pages.pop() {
                            self.search.page_nrs.pop();
                            if self.search.naming {
                                self.search.naming = false;
                                self.search.text.clear();
                            }
                            if self.screen == Screen::Search {
                                if self.search.vom_kreuz { self.go(Screen::Home) } else { self.push_search(Some(at)) }
                            }
                            return;
                        }
                    }
                    Err(e) => {
                        let text = Self::absage(AbsageWo::Wunsch, &e);
                        self.toast(text);
                        match self.search.pages.last_mut() {
                            Some((Page::Album(p), _)) if same => p.busy = false,
                            Some((Page::Artist(p), _)) if same => p.busy = false,
                            _ => {}
                        }
                    }
                }
            }
        }
        if self.screen == Screen::Search {
            self.push_search(None);
        }
    }

    // ---------- Was zu sehen ist ----------

    /// Kacheln am Start der Suche
    fn search_modes(&self) -> Vec<Mode> {
        let s = &self.config.search;
        let all = [(Mode::Own, !self.search.own.is_empty()), (Mode::Spotify, s.wishes), (Mode::Playlists, s.playlists), (Mode::Podcasts, s.podcasts), (Mode::Radio, s.radio)];
        let list: Vec<Mode> = all.into_iter().filter(|(_, on)| *on).map(|(m, _)| m).collect();
        let order = self.suche.order();
        in_order(list, order.get("search").filter(|_| s.sort_start), |m| m.key().to_string())
    }

    /// Etwas aus der Bibliothek, mit dem, was es ist
    fn lib_row(&self, item: &MediaItem, name: &str, artist: &str, cover: &str, tap: Tap) -> Row {
        let Some(mut d) = Ding::from_source(&item.source, name, artist, cover) else { return Row::new(name, cover, tap) };
        if d.art == Art::Album {
            d.tracks = self.suche.track_count(&d.key);
        }
        Row::ding(&d, tap)
    }

    /// Treffer auf der Box und im Vorrat
    fn local_rows(&self, q: &str) -> Vec<Row> {
        let mut found: Vec<(f32, Row)> = Vec::new();
        for category in self.categories() {
            for a in self.media.artists(category) {
                if let Some(r) = rank(&a.name, q) {
                    let cover = self.artist_cover(&a);
                    let standalone = a.standalone.then(|| a.items.first().and_then(|id| self.media.item(id))).flatten();
                    let mut row = match standalone {
                        Some(i) => self.lib_row(i, &a.name, "", &cover, Tap::LibArtist(a.clone())),
                        None => Row { sub: "Künstler".into(), ..Row::new(&a.name, &cover, Tap::LibArtist(a.clone())) },
                    };
                    row.round = !a.standalone;
                    found.push((f32::from(r), row));
                }
                if a.standalone {
                    continue;
                }
                for i in a.items.iter().filter_map(|id| self.media.item(id)) {
                    if let Some(r) = rank(&i.title, q) {
                        found.push((f32::from(r) + 0.5, self.lib_row(i, &i.title, &i.artist, &self.item_cover(i), Tap::LibItem(i.id.clone()))));
                    }
                }
            }
        }
        for p in &self.search.pool {
            if self.search.there(&p.ding.ident()) || p.ding.spotify_own_playlist() {
                continue;
            }
            let by_name = rank(&p.ding.name, q).map(f32::from);
            let by_artist = rank(&p.ding.artist, q).map(|r| f32::from(r) + 0.2);
            let best = [by_name, by_artist].into_iter().flatten().reduce(f32::min);
            if let Some(r) = best {
                let tap = if p.ding.art == Art::Artist { Tap::PoolArtist(p.clone()) } else { Tap::Pool(p.clone(), None) };
                found.push((r + 0.7, Row::ding(&p.ding, tap).marked(Mark::Plus)));
            } else if p.ding.art == Art::Artist {
                for a in p.albums.iter().flatten().filter(|a| !self.search.there(&format!("album:{}", a.id))) {
                    if let Some(r) = rank(&a.name, q) {
                        let row = Row::ding(&Ding::of_album(a, &p.ding.name), Tap::Pool(p.clone(), Some(a.clone())));
                        found.push((f32::from(r) + 0.8, row.marked(Mark::Plus)));
                    }
                }
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| crate::media::sort_key(&a.1.name).cmp(&crate::media::sort_key(&b.1.name))));
        found.truncate(MAX_HITS);
        found.into_iter().map(|(_, r)| r).collect()
    }

    /// Treffer aus dem Netz, oder die Kachel, mit der man dort nachsieht
    fn net_rows(&self, mode: Mode, q: &str, shown: &[Ding]) -> (Vec<Row>, &'static str) {
        let (name, busy, none) = match mode {
            Mode::Spotify => ("Bei Spotify suchen", "Suche bei Spotify …", "Bei Spotify nichts gefunden."),
            Mode::Radio => ("Radio", "Suche …", "Keine Radiosender für Kinder gefunden."),
            _ => ("Podcasts", "Suche …", "Keine Podcasts für Kinder gefunden."),
        };
        let pause = mode == Mode::Spotify && pause();
        match self.search.found.get(mode.key()).filter(|f| f.q == q && !f.failed) {
            Some(f) if f.busy && f.hits.is_empty() => (vec![Row::tile(busy, mode.tile(), Tap::Nothing).dimmed(true)], ""),
            Some(f) if f.hits.is_empty() => (Vec::new(), none),
            Some(f) => {
                let zeigen = |h: &&Hit| {
                    let there = self.search.there(&h.ding.ident());
                    if mode == Mode::Spotify { there || self.suche.geht_gerade(&h.ding) } else { !there }
                };
                (merged(&f.hits, shown).into_iter().filter(zeigen).map(|h| self.hit_row(h)).collect(), "")
            }
            // (schon gefragt, und Spotify macht Pause: nicht noch einmal anbieten)
            None if pause && self.search.found.get(mode.key()).is_some_and(|f| f.q == q && f.failed) => (vec![Row::tile("Spotify macht Pause", mode.tile(), Tap::Tell(PAUSE.into())).dimmed(true)], ""),
            None => (vec![Row::tile(name, mode.tile(), Tap::Ask(mode))], ""),
        }
    }

    fn hit_row(&self, h: &Hit) -> Row {
        let there = h.ding.art != Art::Track && self.search.there(&h.ding.ident());
        if matches!(h.ding.art, Art::Podcast | Art::Ard | Art::Radio) {
            return Row::ding(&h.ding, Tap::Kids(h.clone())).marked(Mark::Plus);
        }
        let mark = if there {
            Mark::Check
        } else if h.allowed || (h.ding.art != Art::Track && self.suche.pool_for(&h.ding).is_some()) {
            Mark::Plus
        } else {
            Mark::Star
        };
        Row::ding(&h.ding, Tap::Hit(h.clone())).marked(mark)
    }

    /// Die Suche selbst: Cover und ein Satz, wenn es keine gibt; true: Tipps
    fn search_rows(&self) -> (Vec<Row>, String, bool) {
        let s = &self.search;
        let q = s.text.trim();
        let typed = q.chars().count() >= 2;
        if s.naming {
            return (Vec::new(), String::new(), false);
        }
        match s.mode {
            Some(Mode::Own) => {
                let rows: Vec<Row> = s.own.iter().filter(|o| s.nur.is_empty() || s.nur.contains(&o.ident)).filter(|o| q.is_empty() || rank(&o.ding.name, q).is_some() || rank(&o.ding.artist, q).is_some()).map(|o| Row::ding(&o.ding, Tap::Own(o.clone()))).collect();
                let hint = if rows.is_empty() { "Nichts gefunden." } else { "" };
                (rows, hint.into(), false)
            }
            Some(Mode::Playlists) => {
                let mut rows = Vec::new();
                if s.info.create && q.is_empty() {
                    let left = s.info.left > 0;
                    let tap = if left { Tap::NewPlaylist } else { Tap::Tell(HEUTE_KEINE.into()) };
                    rows.push(Row::tile("Neue Playlist", Tile::theme(PLUS), tap).dimmed(!left));
                }
                let lists = s.pool.iter().filter(|p| p.ding.art == Art::Playlist && !p.ding.spotify_own_playlist() && (q.is_empty() || rank(&p.ding.name, q).is_some()));
                let (there, free): (Vec<&PoolEntry>, Vec<&PoolEntry>) = lists.partition(|p| s.there(&p.ding.ident()));
                rows.extend(free.into_iter().map(|p| Row::ding(&p.ding, Tap::Pool(p.clone(), None)).marked(Mark::Plus)));
                rows.extend(there.into_iter().map(|p| Row::ding(&p.ding, Tap::Tell("Schon auf der Box".into())).marked(Mark::Check)));
                let hint = if rows.is_empty() { "Nichts gefunden." } else { "" };
                (rows, hint.into(), false)
            }
            Some(Mode::Spotify) if !typed => (Vec::new(), "Tippe die ersten Buchstaben ein.".into(), false),
            // Pause: was auf der Box und freigegeben ist, dazu gemerkte Treffer, wenn das Kind auf „Suchen“ tippt
            Some(Mode::Spotify) if pause() => {
                let mut rows = self.local_rows(q);
                let shown = freigegebene(&rows);
                if s.found.get(Mode::Spotify.key()).is_some_and(|f| f.q == q && !f.failed) {
                    let da: HashSet<String> = rows.iter().map(|r| r.name.clone()).collect();
                    // (was auf der Box ist, steht schon oben)
                    let netz = self.net_rows(Mode::Spotify, q, &shown).0;
                    rows.extend(netz.into_iter().filter(|r| !(r.mark == Mark::Check && da.contains(&r.name))));
                }
                let hint = if rows.is_empty() { PAUSE } else { "" };
                (rows, hint.into(), false)
            }
            Some(mode) => {
                let (rows, hint) = self.net_rows(mode, if typed || mode == Mode::Spotify { q } else { "" }, &[]);
                (rows, hint.into(), !typed)
            }
            None if q.is_empty() => {
                let rows = self.search_modes().into_iter().map(|m| Row { round: true, ..Row::tile(m.tile_name(), m.tile(), Tap::Mode(m)) }).collect::<Vec<_>>();
                let hint = if rows.is_empty() { "Tippe die ersten Buchstaben ein." } else { "" };
                (rows, hint.into(), false)
            }
            None if !typed => (Vec::new(), "Tippe die ersten Buchstaben ein.".into(), false),
            None => {
                let mut rows = self.local_rows(q);
                let shown = freigegebene(&rows);
                let c = &self.config.search;
                for (mode, on) in [(Mode::Podcasts, c.podcasts), (Mode::Radio, c.radio), (Mode::Spotify, c.wishes)] {
                    if on {
                        rows.extend(self.net_rows(mode, q, &shown).0);
                    }
                }
                let hint = if rows.is_empty() { "Nichts gefunden." } else { "" };
                (rows, hint.into(), false)
            }
        }
    }

    fn tab_rows(&self, except: &str) -> Vec<Row> {
        self.visible_tabs()
            .into_iter()
            .filter(|c| *c != except)
            .map(|c| {
                let icon = match c {
                    "audiobook" => Tile::theme(BOOK),
                    "music" => Tile::theme(NOTES),
                    _ => Mode::Radio.tile(),
                };
                Row::tile(tab_name(c), icon, Tap::Tab(c))
            })
            .collect()
    }

    fn artist_rows(&self, p: &ArtistPage) -> (Vec<Row>, String) {
        if p.choosing {
            return (self.tab_rows("").into_iter().map(|r| r.dimmed(p.busy)).collect(), String::new());
        }
        if let Some(entry) = &p.pool {
            let rows: Vec<Row> = entry
                .albums
                .iter()
                .flatten()
                .filter(|a| !self.search.there(&format!("album:{}", a.id)))
                .map(|a| Row::ding(&Ding::of_album(a, &entry.ding.name), Tap::Pool(entry.clone(), Some(a.clone()))).marked(Mark::Plus))
                .collect();
            let hint = match (&entry.albums, rows.is_empty()) {
                (_, false) => "",
                _ if p.loading => "Die Alben werden noch geladen.",
                _ if p.failed.is_some() => p.failed.as_deref().unwrap_or_default(),
                (None, _) => "Die Alben werden noch geladen.",
                (Some(_), _) => "Alle Alben sind schon auf der Startseite.",
            };
            return (rows, hint.into());
        }
        let rows: Vec<Row> = p.hits.iter().map(|h| self.hit_row(h)).collect();
        let hint = match (&p.failed, rows.is_empty(), p.loading) {
            (_, false, _) => String::new(),
            (Some(text), _, _) => text.clone(),
            (None, _, true) => "Die Alben werden noch geladen.".into(),
            (None, _, false) => "Bei Spotify nichts gefunden.".into(),
        };
        (rows, hint)
    }

    /// Die Eintragsseite: Überschrift, Cover, Satz
    fn album_rows(&self, p: &AlbumPage) -> (String, Vec<Row>, String) {
        const WISH: (u32, u32) = (0xfff5b301, 0xff2a1d00);
        const RED: (u32, u32) = (0xffd94848, 0xffffffff);
        let d = p.subject.ding();
        let ident = d.ident();
        let s = &self.search;
        let mut rows: Vec<Row> = Vec::new();
        let mut hint = "";
        let title = match (&p.view, &p.subject) {
            (View::Tabs, subject) | (View::Main, subject @ Subject::NewPlaylist(_)) => {
                let except = if let Subject::Own(o) = subject { o.category.as_str() } else { "" };
                rows = self.tab_rows(except);
                "Wohin auf der Startseite?".to_string()
            }
            (View::Targets, _) => {
                for t in &s.info.targets {
                    let has = p.containing.contains(&t.id);
                    let tap = if has { Tap::Tell(format!("{} ist schon in {}.", d.name, t.name)) } else { Tap::Target(t.id.clone(), t.name.clone()) };
                    rows.push(Row::new(&t.name, &t.cover, tap).marked(if has { Mark::Check } else { Mark::None }).dimmed(has));
                }
                "In welche Playlist?".into()
            }
            (View::Songs, subject) => {
                let out = matches!(subject, Subject::Own(_));
                match &p.songs {
                    None => hint = "Suche bei Spotify …",
                    Some(list) if list.is_empty() => hint = "Keine Songs drin.",
                    Some(list) if out => rows = list.iter().map(|h| Row { sub: h.ding.artist.clone(), ..Row::ding(&h.ding, Tap::Song(h.ding.clone())) }).collect(),
                    Some(list) => rows = list.iter().map(|h| Row { sub: h.ding.artist.clone(), ..self.hit_row(h) }).collect(),
                }
                if out { "Songs herausnehmen".into() } else { "Songs".into() }
            }
            (View::Song(song), _) => {
                rows.push(Row::ding(song, Tap::Nothing));
                rows.push(Row::tile("Ja, herausnehmen", Tile::new(CROSS, RED), Tap::Yes));
                "Herausnehmen?".into()
            }
            (View::Remove, _) => {
                rows.push(Row::ding(&d, Tap::Nothing));
                rows.push(Row::tile("Ja, entfernen", Tile::new(CROSS, RED), Tap::Yes));
                "Entfernen?".into()
            }
            (View::Delete, _) => {
                rows.push(Row::ding(&d, Tap::Nothing));
                rows.push(Row::tile("Ja, ganz löschen", Tile::new(CROSS, RED), Tap::Yes));
                "Ganz löschen?".into()
            }
            (View::Main, Subject::Own(o)) => {
                rows.push(Row::ding(&d, Tap::Play));
                if self.visible_tabs().iter().any(|t| *t != o.category) {
                    rows.push(Row::tile("Woanders hin", Tile::theme(MOVE), Tap::Tabs));
                }
                if o.own && s.info.tracks {
                    rows.push(Row::tile("Songs herausnehmen", Tile::theme(NOTES), Tap::Songs));
                }
                rows.push(Row::tile("Entfernen", Tile::theme(CROSS), Tap::Remove));
                if s.info.deletable.contains(&d.key) {
                    rows.push(Row::tile("Ganz löschen", Tile::new(CROSS, RED), Tap::Delete));
                }
                d.name.clone()
            }
            (View::Main, Subject::Wish(h)) => {
                rows.push(Row::ding(&d, Tap::Nothing));
                let grey = |name: &str, tile: Tile| Row::tile(name, tile, Tap::Nothing).dimmed(true);
                let track = d.art == Art::Track;
                rows.push(if !track && s.there(&ident) {
                    Row::tile("Schon auf der Box", Tile::new(CHECK, (0xff2fb36b, 0xffffffff)), Tap::Tell(format!("{} ist schon auf der Box.", d.name)))
                } else if h.allowed {
                    Row::tile("In eine Playlist", Tile::theme(PLUS), Tap::Targets)
                } else if s.wished.contains(&ident) {
                    grey("Gewünscht", Tile::new(STAR, WISH))
                } else if p.explicit {
                    Row { dim: true, ..Row::tile("Nicht für Kinder", Tile::new(CROSS, (0xff7a7a7a, 0xffffffff)), Tap::Tell(format!("{}{NICHT_FUER_KINDER}", d.name))) }
                } else {
                    Row::tile("Wünschen", Tile::new(STAR, WISH), if track { Tap::Targets } else { Tap::Tabs })
                });
                if d.art == Art::Album && d.is_song() {
                    if s.info.tracks && !p.explicit {
                        rows.push(Row::tile("In eine Playlist", Tile::theme(PLUS), Tap::OnlySong));
                    }
                } else if d.art == Art::Album && s.info.tracks {
                    rows.push(Row::tile("Songs", Tile::theme(NOTES), Tap::Songs));
                }
                d.name.clone()
            }
            (View::Main, _) => {
                rows.push(Row::ding(&d, Tap::Play));
                let off = matches!(d.art, Art::Album | Art::Playlist | Art::Show) && self.spotify_problem().is_some();
                let hoeren = if matches!(d.art, Art::Show | Art::Podcast | Art::Ard) { "Folgen" } else { "Abspielen" };
                rows.push(Row::tile(hoeren, Tile { solid: true, ..Tile::theme(PLAY) }, Tap::Play).dimmed(off));
                rows.push(Row::tile("Auf die Startseite", Tile::theme(PLUS), Tap::Tabs));
                if d.art == Art::Album && d.is_song() {
                    if s.info.tracks {
                        rows.push(Row::tile("In eine Playlist", Tile::theme(NOTES), Tap::OnlySong));
                    }
                } else if d.art == Art::Album && s.info.tracks {
                    rows.push(Row::tile("Songs", Tile::theme(NOTES), Tap::Songs));
                }
                d.name.clone()
            }
        };
        if p.busy {
            rows.iter_mut().for_each(|r| r.dim = true);
        }
        (title, rows, hint.into())
    }

    /// Anzeigen. `at`: an diese Stelle springen (sonst bleibt das Cover, das in der Mitte steht)
    pub(super) fn push_search(&mut self, at: Option<usize>) {
        let mut v = SearchView { at, ..SearchView::default() };
        let rows = match self.search.pages.last() {
            Some((Page::Album(p), _)) => {
                let (title, rows, hint) = self.album_rows(p);
                (v.title, v.hint) = (title, hint);
                rows
            }
            Some((Page::Artist(p), _)) => {
                let (rows, hint) = self.artist_rows(p);
                v.hint = hint;
                v.title = if p.choosing { "Wohin auf der Startseite?".into() } else { p.ding.name.clone() };
                if !p.choosing {
                    let ident = p.ding.ident();
                    (v.button, v.button_on) = if self.search.there(&ident) {
                        ("Schon auf der Box".into(), false)
                    } else if p.pool.is_some() {
                        ("Alles holen".into(), !p.busy)
                    } else if self.search.wished.contains(&ident) {
                        ("Gewünscht".into(), false)
                    } else {
                        ("Alles wünschen".into(), !p.busy)
                    };
                }
                rows
            }
            None => {
                let (rows, hint, tips) = self.search_rows();
                let s = &self.search;
                // (vom roten Kreuz aus: nur auswählen, nichts suchen)
                v.field = !s.vom_kreuz;
                if s.vom_kreuz {
                    v.title = WAS_WEG.into();
                }
                v.hint = hint;
                v.label = if tips && !rows.is_empty() && matches!(s.mode, Some(Mode::Podcasts | Mode::Radio)) {
                    "Tipps für Kinder".into()
                } else if s.mode == Some(Mode::Spotify) && !rows.is_empty() && pause() {
                    "Spotify macht Pause. Das hier geht trotzdem:".into()
                } else if s.vom_kreuz && s.nur_teil {
                    REST_VON_DEN_ELTERN.into()
                } else {
                    String::new()
                };
                v.mode = if s.naming { "Neue Playlist".into() } else { s.mode.map(|m| m.label().to_string()).unwrap_or_default() };
                v.placeholder = if s.naming { "Name der Playlist" } else { "Was möchtest du hören?" }.into();
                v.text = s.text.clone();
                v.keys = s.keys;
                v.digits = s.digits;
                v.action = match s.mode {
                    _ if s.naming => "Anlegen",
                    Some(Mode::Spotify | Mode::Podcasts | Mode::Radio) => "Suchen",
                    _ => "",
                }
                .into();
                v.sortable = s.at_start() && !s.keys;
                rows
            }
        };
        self.search.taps = rows.iter().map(|r| r.tap.clone()).collect();
        let zeigt = format!("{:?}|{}|{:?}", self.search.page_nrs.last(), v.title, rows.iter().map(|r| (&r.name, r.kind, &r.sub)).collect::<Vec<_>>());
        if self.search.reihe.0 != zeigt {
            self.search.reihe = (zeigt, self.search.reihe.1.wrapping_add(1));
        }
        v.nr = self.search.reihe.1;
        if at.is_some() {
            self.search.seite_seit = Some(Instant::now());
        }
        v.items = rows
            .into_iter()
            .map(|r| StageData { cover: r.cover, name: r.name, sub: r.sub, kind: r.kind, round: r.round, mark: r.mark, dim: r.dim, tile: r.tile, ..StageData::default() })
            .collect();
        self.ui.send(UiMsg::Search(Box::new(v)));
    }

    // ---------- Antippen ----------

    fn open_album(&mut self, subject: Subject, at: usize) {
        let d = subject.ding();
        let mut page = AlbumPage { view: View::Main, songs: None, containing: HashSet::new(), explicit: false, busy: false, subject };
        if let Subject::Wish(h) = &page.subject {
            let (suche, send) = (self.suche.clone(), self.search_msg());
            if d.art == Art::Track {
                let song = d.key.clone();
                tokio::spawn(async move {
                    let lists = suche.containing(&song).await;
                    send(SearchMsg::Containing { song, lists });
                });
            } else if d.art == Art::Album && !h.there {
                tokio::spawn(async move {
                    if suche.album_explicit(&d.key).await.unwrap_or(false) {
                        send(SearchMsg::Explicit { album: d.key });
                    }
                });
            }
        }
        page.busy = false;
        self.search.pages.push((Page::Album(Box::new(page)), at));
        self.search.next_page_nr += 1;
        self.search.page_nrs.push(self.search.next_page_nr);
        self.push_search(Some(0));
    }

    fn open_artist(&mut self, ding: Ding, pool: Option<PoolEntry>, at: usize) {
        // (von einem freigegebenen Künstler kennt die Box vielleicht erst die ersten Alben)
        let load = pool.as_ref().is_none_or(|p| p.mehr || p.albums.is_none());
        let page = ArtistPage { ding, pool, hits: Vec::new(), more: false, next: 0, loading: false, failed: None, choosing: false, busy: false };
        self.search.pages.push((Page::Artist(Box::new(page)), at));
        self.search.next_page_nr += 1;
        self.search.page_nrs.push(self.search.next_page_nr);
        if load {
            self.load_albums(false);
        }
        self.push_search(Some(0));
    }

    fn open_hit(&mut self, h: Hit, at: usize) {
        if h.ding.art != Art::Track && !self.search.there(&h.ding.ident()) {
            // schon freigegeben: das Kind holt es sich selbst
            match self.suche.pool_for(&h.ding) {
                Some((p, None)) if p.ding.art == Art::Artist => return self.open_artist(p.ding.clone(), Some(p), at),
                Some((p, album)) => return self.open_album(Subject::Pool(p, album), at),
                None => {}
            }
        }
        if h.ding.art == Art::Artist { self.open_artist(h.ding, None, at) } else { self.open_album(Subject::Wish(h), at) }
    }

    /// `nr`: die Reihe, die das Kind beim Antippen sah. Steht dort inzwischen etwas anderes, galt der Tipp nicht dem
    pub(super) fn search_tap(&mut self, i: usize, nr: i32) {
        if nr != self.search.reihe.1 {
            return;
        }
        let Some(tap) = self.search.taps.get(i).cloned() else { return };
        match tap {
            Tap::Nothing => {}
            Tap::Tell(text) => {
                let absage = |grund| diagnose::absage(AbsageWo::Suche, grund);
                match text.as_str() {
                    PAUSE => {
                        crate::spotify_anfragen::abgewiesen();
                        absage(AbsageGrund::SpotifyPause);
                    }
                    HEUTE_KEINE => absage(AbsageGrund::Grenze),
                    t if t.ends_with(NICHT_FUER_KINDER) => absage(AbsageGrund::NichtFuerKinder),
                    _ => {}
                }
                self.toast(&text);
            }
            Tap::Mode(m) => {
                self.search.start_at = i;
                self.search.mode = Some(m);
                self.search.keys = m == Mode::Spotify;
                self.push_search(Some(0));
                if matches!(m, Mode::Podcasts | Mode::Radio) {
                    self.ask(m, 0);
                }
            }
            Tap::Ask(m) => {
                self.search.keys = false;
                self.ask(m, 0);
            }
            Tap::LibArtist(a) => {
                let item = a.items.first().and_then(|id| self.media.item(id)).cloned();
                match item {
                    Some(item) if a.standalone && !self.opens(&item) => self.play_item(&item.id, false, Screen::Search),
                    Some(_) => self.open_list(a, Screen::Search),
                    None => {}
                }
            }
            Tap::LibItem(id) => {
                let item = self.media.item(&id).cloned();
                match item {
                    Some(item) if self.opens(&item) => {
                        self.open_list(Artist { name: item.title.clone(), items: vec![id], standalone: true }, Screen::Search);
                    }
                    Some(_) => self.play_item(&id, false, Screen::Search),
                    None => {}
                }
            }
            Tap::Own(o) if self.search.vom_kreuz => self.frage_entfernen(o, i),
            Tap::Own(o) => self.open_album(Subject::Own(o), i),
            Tap::PoolArtist(p) => self.open_artist(p.ding.clone(), Some(p), i),
            Tap::Pool(p, album) => self.open_album(Subject::Pool(p, album), i),
            Tap::Kids(h) => self.open_album(Subject::Kids(h), i),
            Tap::Hit(h) => self.open_hit(h, i),
            Tap::NewPlaylist => {
                (self.search.naming, self.search.keys) = (true, true);
                self.search.text.clear();
                self.push_search(Some(0));
            }
            tap => self.page_tap(tap),
        }
    }

    /// Knopf oben auf der Künstlerseite („Alles holen“, „Alles wünschen“)
    pub(super) fn search_button(&mut self) {
        let (tabs, eben) = (self.visible_tabs(), self.eben_gewechselt());
        let Some((Page::Artist(p), _)) = self.search.pages.last_mut() else { return };
        if p.busy || p.choosing || eben {
            return;
        }
        p.choosing = true;
        if tabs.len() == 1 { self.seiten_tipp(Tap::Tab(tabs[0])) } else { self.push_search(Some(0)) }
    }

    /// Kacheln der Künstler- und Eintragsseite
    fn page_tap(&mut self, tap: Tap) {
        // (zwei schnelle Tipps auf „Auf die Startseite“ träfen sonst gleich einen Reiter)
        if !matches!(tap, Tap::Play) && self.eben_gewechselt() {
            return;
        }
        self.seiten_tipp(tap);
    }

    fn seiten_tipp(&mut self, tap: Tap) {
        let tabs = self.visible_tabs();
        let no_targets = self.search.info.targets.is_empty();
        let Some((page, _)) = self.search.pages.last_mut() else { return };
        let p = match page {
            Page::Artist(p) => {
                let Tap::Tab(tab) = tap else { return };
                if std::mem::replace(&mut p.busy, true) {
                    return;
                }
                let (ding, pool) = (p.ding.clone(), p.pool.clone());
                return self.run_action(move |s| async move {
                    match pool {
                        Some(e) => added(&ding.name, tab, s.add_from_pool(&e.id, None, tab).await?),
                        None => wished(&ding.name, None, s.wish(&ding.ident(), tab, None).await?),
                    }
                });
            }
            Page::Album(p) => p,
        };
        if p.busy {
            return;
        }
        let d = p.subject.ding();
        match tap {
            Tap::Play => return self.play_ding(&d),
            Tap::Tabs => {
                p.view = View::Tabs;
                // (nur ein Reiter: nicht erst fragen)
                if tabs.len() == 1 && !matches!(p.subject, Subject::Own(_)) {
                    return self.seiten_tipp(Tap::Tab(tabs[0]));
                }
            }
            Tap::Targets | Tap::OnlySong if no_targets => return self.toast("Hol dir zuerst eine Playlist auf die Startseite."),
            Tap::Targets => p.view = View::Targets,
            Tap::Remove => p.view = View::Remove,
            Tap::Delete => p.view = View::Delete,
            Tap::Song(song) => p.view = View::Song(song),
            Tap::OnlySong => {
                p.busy = true;
                let (suche, send) = (self.suche.clone(), self.search_msg());
                tokio::spawn(async move {
                    let result = suche.album_songs(&d.key).await;
                    send(SearchMsg::OnlySong { of: d.ident(), result });
                });
            }
            Tap::Songs => {
                p.view = View::Songs;
                p.songs = None;
                let out = matches!(p.subject, Subject::Own(_));
                let (suche, send) = (self.suche.clone(), self.search_msg());
                tokio::spawn(async move {
                    let result = if out {
                        suche.songs(&d.key).await.map(|l| l.into_iter().map(|ding| Hit { ding, there: true, allowed: true }).collect())
                    } else {
                        suche.album_songs(&d.key).await
                    };
                    send(SearchMsg::Songs { of: d.ident(), result });
                });
            }
            Tap::Tab(tab) => {
                p.busy = true;
                let ident = d.ident();
                match &p.subject {
                    Subject::NewPlaylist(name) => {
                        let name = name.clone();
                        self.run_action(move |s| async move { added(&name, tab, s.create(&name, tab).await?) });
                    }
                    Subject::Own(_) => self.run_action(move |s| async move { s.move_own(&ident, tab).await.map(|()| format!("{} ist jetzt bei {}.", d.name, tab_name(tab))) }),
                    Subject::Pool(e, album) => {
                        let (id, album) = (e.id.clone(), album.as_ref().map(|a| a.id.clone()));
                        self.run_action(move |s| async move { added(&d.name, tab, s.add_from_pool(&id, album.as_deref(), tab).await?) });
                    }
                    Subject::Kids(_) => self.run_action(move |s| async move { added(&d.name, tab, s.add_kids(&ident, tab).await?) }),
                    Subject::Wish(_) => self.run_action(move |s| async move { wished(&d.name, None, s.wish(&ident, tab, None).await?) }),
                }
            }
            Tap::Target(list, list_name) => {
                p.busy = true;
                let allowed = matches!(&p.subject, Subject::Wish(h) if h.allowed);
                self.run_action(move |s| async move {
                    if allowed {
                        return Ok(match s.put_track(&d.ident(), &list).await? {
                            Put::Added => format!("{} ist jetzt in {list_name}.", d.name),
                            Put::Already => format!("{} ist schon in {list_name}.", d.name),
                        });
                    }
                    wished(&d.name, Some(&list_name), s.wish(&d.ident(), "music", Some(&list)).await?)
                });
            }
            Tap::Yes => {
                p.busy = true;
                match p.view.clone() {
                    View::Song(song) => self.run_action(move |s| async move { s.take_out(&d.key, &song.key).await.map(|()| format!("{} ist nicht mehr in {}.", song.name, d.name)) }),
                    View::Delete => self.run_action(move |s| async move { s.delete(&d.key).await.map(|()| format!("{} ist gelöscht.", d.name)) }),
                    _ => self.run_action(move |s| async move { s.remove_own(&d.ident(), true).await.map(|_| format!("{} ist weg.", d.name)) }),
                }
            }
            _ => return,
        }
        self.push_search(Some(0));
    }

    fn run_action<F, Fut>(&mut self, f: F)
    where
        F: FnOnce(Arc<Suche>) -> Fut,
        Fut: Future<Output = Result<String, Fehler>> + Send + 'static,
    {
        *self.suche.tipps.lock().unwrap_or_else(|p| p.into_inner()) = Some(self.tipps_jetzt());
        let (send, job, page) = (self.search_msg(), f(self.suche.clone()), self.search.page_nrs.last().copied());
        tokio::spawn(async move { send(SearchMsg::Done { page, result: job.await }) });
        self.push_search(None);
    }

    /// Aus der Suche abspielen, auch was (noch) nicht auf der Startseite steht
    fn play_ding(&mut self, d: &Ding) {
        let ident = d.ident();
        let known = self.media.items.iter().find(|i| i.source.ident() == ident).cloned();
        if d.art == Art::Artist && known.is_none() {
            let artist = self.categories().into_iter().flat_map(|c| self.media.artists(c)).find(|a| !a.standalone && a.name == d.name);
            if let Some(a) = artist {
                self.open_list(a, Screen::Search);
            }
            return;
        }
        match known {
            Some(i) if self.opens(&i) => self.open_list(Artist { name: i.title.clone(), items: vec![i.id.clone()], standalone: true }, Screen::Search),
            Some(i) => self.play_item(&i.id, false, Screen::Search),
            None => {
                let id = format!("v-{:012x}", episodes::fnv1a(&ident) & 0xffff_ffff_ffff);
                self.media.extra.retain(|i| i.id != id);
                let item = MediaItem {
                    id: id.clone(),
                    artist: d.artist.clone(),
                    title: d.name.clone(),
                    category: if matches!(d.art, Art::Album | Art::Playlist) { "music" } else { "other" }.into(),
                    cover: d.cover.clone(),
                    source: d.source(),
                    sync: String::new(),
                    kid: None,
                    options: Default::default(),
                };
                let opens = self.opens(&item);
                self.media.extra.push(item);
                if opens {
                    self.open_list(Artist { name: d.name.clone(), items: vec![id], standalone: true }, Screen::Search);
                } else {
                    self.play_item(&id, false, Screen::Search);
                }
            }
        }
    }

    // ---------- Sortieren ----------

    /// Cover der Startseite in der Reihenfolge des Kindes oder der Eltern
    pub(super) fn sorted_home(&self, category: &str, artists: Vec<Artist>) -> Vec<Artist> {
        in_order(artists, crate::suche::geltende(&self.suche.order(), category, self.config.search.sort_start), Artist::key)
    }

    /// Lange auf ein Cover gedrückt: Die Cover wackeln und lassen sich ziehen (wenn die Eltern Sortieren erlauben), was
    /// das Kind selbst geholt hat, bekommt ein rotes Kreuz
    pub(super) fn sort_start(&mut self, i: usize) {
        let sortieren = self.kind_darf(self.config.search.sort_start);
        let suche = self.screen == Screen::Search && self.search.at_start() && !self.search.keys;
        if self.search.sorting || !self.kind_darf(true) || !(self.screen == Screen::Home || suche && sortieren) {
            return;
        }
        if self.screen == Screen::Home && !sortieren {
            let Some(a) = self.home.get(i) else { return };
            if self.selbst_geholt(a, &self.suche.own()).is_empty() {
                return self.von_den_eltern();
            }
        }
        self.search.sorting = true;
        if self.screen == Screen::Home {
            self.push_kreuze();
        }
        self.ui.send(UiMsg::Sorting(true));
    }

    // ---------- Wegnehmen auf der Startseite ----------

    /// Was hinter diesem Cover vom Kind ist (auch ein ganzer Künstler)
    fn selbst_geholt(&self, a: &Artist, own: &[Own]) -> Vec<Own> {
        let tab = self.categories().get(self.category).copied().unwrap_or_default();
        let darin: HashSet<String> = a.items.iter().filter_map(|id| self.media.item(id)).filter(|i| i.kid.is_some()).map(|i| i.source.ident()).collect();
        own.iter().filter(|o| o.category == tab && (darin.contains(&o.ident) || !a.standalone && o.ding.art == Art::Artist && o.ding.name == a.name)).cloned().collect()
    }

    /// Beim Wackeln auf ein Cover ohne Kreuz getippt: sagen, warum es keins hat
    pub(super) fn kein_kreuz(&mut self, i: usize) {
        if self.screen == Screen::Home && self.search.sorting && self.home.get(i).is_some_and(|a| self.selbst_geholt(a, &self.suche.own()).is_empty()) {
            self.von_den_eltern();
        }
    }

    /// (steht der Satz noch da, liest ihn die Box nicht noch einmal vor)
    fn von_den_eltern(&mut self) {
        let neu = self.search.toast_until.is_none();
        self.toast(VON_DEN_ELTERN);
        if neu {
            self.hinweis_vorlesen(VON_DEN_ELTERN);
        }
    }

    pub(super) fn push_kreuze(&self) {
        let own = self.suche.own();
        self.ui.send(UiMsg::Kreuze(self.home.iter().map(|a| !self.selbst_geholt(a, &own).is_empty()).collect()));
    }

    /// Rotes Kreuz: gleich die Frage „Entfernen?“. Liegt im Ordner noch anderes, fragt „Was soll weg?“ zuerst, was
    /// davon dem Kind gehört; der ganze Ordner geht nie auf einmal weg
    pub(super) fn wegnehmen(&mut self, i: usize) {
        if self.screen != Screen::Home || !self.kind_darf(true) {
            return;
        }
        let Some(a) = self.home.get(i).cloned() else { return };
        let own = self.selbst_geholt(&a, &self.suche.own());
        let Some(erster) = own.first().cloned() else { return };
        self.search_neu();
        self.search.vom_kreuz = true;
        if own.len() == 1 && (a.items.len() == 1 || erster.ding.art == Art::Artist) {
            self.frage_entfernen(erster, 0);
        } else {
            self.search.mode = Some(Mode::Own);
            // (Alben eines geholten Künstlers gehören auch dem Kind)
            self.search.nur_teil = own.iter().all(|o| o.ding.art != Art::Artist) && a.items.iter().filter_map(|id| self.media.item(id)).any(|i| i.kid.is_none());
            self.search.nur = own.into_iter().map(|o| o.ident).collect();
            self.push_search(Some(0));
            let satz = if self.search.nur_teil { format!("{WAS_WEG} {REST_VON_DEN_ELTERN}") } else { WAS_WEG.into() };
            self.hinweis_vorlesen(&satz);
        }
        self.go(Screen::Search);
    }

    fn frage_entfernen(&mut self, o: Own, at: usize) {
        self.open_album(Subject::Own(o), at);
        if let Some((Page::Album(p), _)) = self.search.pages.last_mut() {
            p.view = View::Remove;
        }
        self.push_search(Some(0));
    }

    pub(super) fn sort_end(&mut self) {
        if std::mem::take(&mut self.search.sorting) {
            self.ui.send(UiMsg::Sorting(false));
        }
    }

    /// Die Liste, die gerade sortiert wird: Name im Speicher und Schlüssel der Cover
    fn sort_keys(&self) -> (String, Vec<String>) {
        if self.screen == Screen::Search {
            return ("search".into(), self.search_modes().into_iter().map(|m| m.key().to_string()).collect());
        }
        let tab = self.categories().get(self.category).copied().unwrap_or_default().to_string();
        (tab, self.home.iter().map(Artist::key).collect())
    }

    pub(super) fn sort_move(&mut self, from: usize, to: usize) {
        let (tab, mut keys) = self.sort_keys();
        // (die Eltern haben es gerade abgeschaltet: Jetzt sortieren sie)
        if !self.search.sorting || !self.kind_darf(self.config.search.sort_start) || from == to || from >= keys.len() || to >= keys.len() {
            return;
        }
        let k = keys.remove(from);
        keys.insert(to, k);
        self.suche.set_order(&tab, keys);
        self.sort_show();
    }

    /// „A–Z“
    pub(super) fn sort_reset(&mut self) {
        if self.search.sorting && self.kind_darf(self.config.search.sort_start) {
            let tab = self.sort_keys().0;
            self.suche.set_order(&tab, Vec::new());
            self.sort_show();
        }
    }

    fn sort_show(&mut self) {
        if self.screen == Screen::Search {
            self.push_search(None);
        } else {
            self.build_home();
            self.push_home(false);
        }
    }
}

fn added(name: &str, tab: &str, r: Put) -> Result<String, Fehler> {
    Ok(if r == Put::Added { format!("{name} ist jetzt bei {}.", tab_name(tab)) } else { format!("{name} ist schon da.") })
}

fn wished(name: &str, playlist: Option<&str>, r: Wished) -> Result<String, Fehler> {
    Ok(match r {
        Wished::Sent => match playlist {
            Some(p) => format!("Wunsch gesendet: {name} – für {p}"),
            None => format!("Wunsch gesendet: {name}"),
        },
        Wished::Already => format!("{name} hast du dir schon gewünscht."),
        Wished::There => format!("{name} ist schon auf der Box."),
        Wished::Allowed => format!("{name} darfst du dir selbst holen."),
        Wished::Explicit => format!("{name} ist nicht für Kinder."),
    })
}

#[cfg(test)]
pub(super) mod tests;
