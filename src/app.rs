//! Der Kern der Box: hält den Zustand, nimmt die Knöpfe der Oberfläche und die Meldungen der Abspieler
//! entgegen und führt die Zeitschalter (Schlaftimer, Ausschalten ohne Wiedergabe, Display aus).
//!
//! Die Seiten sind die der MuPiBox: Startseite (Künstler je Kategorie auf der Bühne), Albumliste (die Einträge
//! eines Künstlers, bei Podcasts die Folgen), „Weiterhören“ und der Player.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

mod alben;
mod anlauf;
mod ansagen;
mod einfach;
mod folgen;
mod handy;
pub(crate) mod netz;
mod reihe;
mod settings;
mod suche;
mod taster;
mod wizard;
#[cfg(test)]
mod befund;
#[cfg(test)]
mod usability;

use crate::schreiber;
use crate::auth::Auth;
use crate::bt::Bt;
use crate::config::{Config, PowerKind};
use crate::net::Net;
use crate::ha::Ha;
use crate::diagnose::ereignis::{AbsageGrund, AbsageWo, SpotifyWas};
use crate::playtime::{self, Playtime};
use crate::remote::{Control, PlaytimeCmd, Remote, Shared, Snapshot};
use settings::{SettingsMsg, SettingsState};
use suche::{SearchMsg, SearchUi};
use wizard::Wizard;
use crate::covers::{self, Covers};
pub use einfach::zeichnung;
use crate::episodes::{self, Episode, Show};
use crate::media::{Artist, MediaItem, MediaList, Source};
use crate::mpv::{self, MpvHandle};
use crate::diagnose::{self, ereignis::Grund};
use crate::player::{EngineEvent, EngineKind, MpvCmd, NowPlaying, SpotifyCmd, SpotifyState, Status};
use crate::soloist::{self, SpotifyHandle};
use crate::state::{Resume, State};
use crate::system;
use crate::ui::{Command, LockView, Look, NowData, NowKind, NowState, Screen, StageData, Ui, UiMsg};

/// Die Lautstärke sinkt am Ende des Schlaftimers so lange bis auf null
const FADE: Duration = Duration::from_secs(20);
/// So oft wird beim Hören die Stelle gesichert (und bei Pause, Wechsel, Ausschalten)
const SAVE_EVERY: Duration = Duration::from_secs(30);
/// So lange leuchtet ein Name, der vorgelesen wird (die Box meldet kein Ende, wie bei der MuPiBox)
const SPEAKING: Duration = Duration::from_millis(1800);
/// Vor- und zurückspulen im Player
const SEEK_SECONDS: i64 = 30;

/// Ein Lied, dessen Namen noch niemand genannt hat
fn ohne_namen(n: usize) -> String {
    format!("Lied {} (Name kommt noch)", n + 1)
}

/// Was die Box gerade spielt
#[derive(Debug, Clone)]
struct Current {
    item: String,
    engine: EngineKind,
    episode: Option<Episode>,
    /// Name der Sendung (Folgen)
    show_title: String,
    live: bool,
    list: bool,
}

/// Ein Cover der Albumliste
#[derive(Debug, Clone, PartialEq)]
enum Entry {
    Item(String),
    Episode(String, usize),
}

struct OpenList {
    artist: Artist,
    entries: Vec<Entry>,
}

enum Internal {
    Settings(SettingsMsg),
    /// Suche am Display
    Search(SearchMsg),
    ShowLoaded { item: String, result: Result<Show, String> },
    AlbumsLoaded { item: String, result: Result<crate::kuenstler::Liste, String> },
    /// Alle Titel des laufenden Albums (leer: ging nicht)
    TitelGeladen { uri: String, alle: Vec<String> },
    /// Alle Titel der laufenden Playlist (None: ging nicht)
    PlaylistGeladen { uri: String, playlist: Option<crate::titel::Playlist> },
    /// Spotify hat einen Titel verschoben (der neue Stand der Playlist) oder nicht
    Umsortiert(Result<String, crate::suche::Fehler>),
    CoverUrl { item: String, url: String },
    /// Liegt es am Internet? (`netz`)
    Netz { nr: u64, dann: netz::Dann, da: bool },
    /// Der Satz zum Hinweis liegt auf der Karte (None: ging nicht)
    SatzDa(Option<String>),
    /// Einrichtung: gibt es eine neuere Version? (None: nicht herauszufinden)
    Update(Option<Option<crate::kanal::Version>>),
    /// Der Update-Dienst ist fertig, ohne dass die Box neu gestartet hat (true: mit Fehler)
    UpdateEnded(bool),
    /// Eine Ansage ist zu Ende gesprochen
    Spoken,
    /// Ein Hinweis ist aufgegangen, wo das Kind ihn sieht: den Satz dazu sagen
    HintShown { startet: bool },
    /// Hörschutz: So steht der Ausgang gerade
    /// None: nicht zu lesen
    Ausgang(Option<system::Ausgang>),
    /// Diese Abspieler stehen bei PipeWire gerade auf 0
    StummeAbspieler(Vec<u32>),
}

struct Sleep {
    until: Instant,
    fade_from: Option<(Instant, u8)>,
}

/// Einstellungen der Eltern, wie das Display sie braucht
pub fn look(d: &crate::config::DisplayConfig, speech: bool) -> Look {
    let texts = d.texts.shown();
    Look {
        simple: d.simple_view,
        speech,
        stage: d.stage,
        auto_read: d.auto_read && speech,
        scrollbar: match d.scrollbar.as_str() {
            "full" => 1,
            "hide" => 2,
            _ => 0,
        },
        header_band: d.header_band,
        player_panel: d.player_panel,
        player_stops: d.player_back == "stop",
        list_hold: Duration::from_millis(u64::from(d.list_hold) * 100),
        settings_hold: Duration::from_millis(u64::from(d.settings_hold) * 100),
        parents_title: texts.parents_title,
        parents_hint: texts.parents_hint,
        parents_countdown: texts.parents_countdown,
        parents_close: texts.parents_close,
    }
}

pub struct App {
    config: Config,
    media: MediaList,
    state: State,
    ui: Ui,
    http: reqwest::Client,
    spotify: SpotifyHandle,
    mpv: MpvHandle,
    spotify_state: SpotifyState,
    internal: UnboundedSender<Internal>,
    covers: Covers,
    /// Cover der Quelle, wenn der Eintrag keins hat (Podcast-Bild, Spotify oEmbed)
    item_covers: HashMap<String, String>,
    /// Geladene Folgen je Eintrag (None: lädt noch bzw. ging nicht)
    shows: HashMap<String, Option<Show>>,
    /// Alben je Künstler-Kachel, neueste zuerst (None: ging nicht)
    artist_albums: HashMap<String, Option<Vec<crate::suche::Album>>>,
    /// Kacheln, von deren Alben Spotify noch mehr hat
    alben_unfertig: HashSet<String>,
    /// … und die gerade eine weitere Seite holen
    alben_laden: HashSet<String>,
    /// Die offene Liste bekommt noch Alben dazu
    liste_waechst: bool,
    titel: crate::titel::Titel,
    umzug: reihe::Umzug,
    category: usize,
    home: Vec<Artist>,
    list: Option<OpenList>,
    /// Wohin die Albumliste zurückführt (Startseite oder Suche)
    list_back: Screen,
    /// Vorrat, Wünsche, Playlists des Kindes, Reihenfolge der Startseite
    suche: Arc<crate::suche::Suche>,
    search: SearchUi,
    /// Einträge der Seite „Weiterhören“
    resume_page: Vec<String>,
    screen: Screen,
    /// Wohin der Knopf im Player zurückführt
    player_back: Screen,
    current: Option<Current>,
    /// Was über Spotify läuft, spielt in zufälliger Reihenfolge
    shuffle: bool,
    now: NowPlaying,
    now_at: Instant,
    volume: u8,
    /// Ton aus (Home Assistant); die Lautstärke bleibt gemerkt
    muted: bool,
    sleep: Option<Sleep>,
    speaking_until: Option<Instant>,
    speech: ansagen::Speech,
    /// Letzte Berührung (für Display aus)
    last_touch: Instant,
    /// Die letzten Tipps am Display, höchstens 30 (Diagnose: bewusst oder wild getippt?)
    tipps: std::collections::VecDeque<Instant>,
    /// Eine Berührung hat das dunkle Display geweckt (seit)
    geweckt: Option<Instant>,
    /// Gerade angetippt und noch kein Ton: So lange hält der große Knopf nicht an (`beginnt_noch`)
    beginnt: Option<Instant>,
    netz: netz::Netz,
    /// Angehalten hat ein Mensch, nicht das Ende des Albums
    von_hand: bool,
    /// Nach dem letzten Titel meldet Soloist „lädt“ (seit)
    am_schluss: Option<Instant>,
    /// Zuletzt etwas gespielt (für Ausschalten ohne Wiedergabe)
    last_playing: Instant,
    display_on: bool,
    /// Helligkeit, die gerade gesetzt ist (Prozent)
    brightness: u8,
    last_save: Instant,
    shutting_down: bool,
    /// Start-, Wartungs- und Tschüss-Bilder
    pictures: crate::bilder::Bilder,
    /// Ausschalten oder neu starten, sobald das Betriebssystem fertig aktualisiert ist: (warum, neu starten, zuletzt nachgesehen)
    shutdown_later: Option<(String, bool, Instant)>,
    /// Wann zuletzt nachgesehen wurde, dass das System-Update dem Selbst-Ausschalten vorgeht
    system_gefragt: Option<Instant>,
    /// Wann zuletzt nachgesehen wurde, ob das angeforderte System-Update starten kann
    system_nachsehen: Option<Instant>,
    /// Seit wann das System-Update das Selbst-Ausschalten aufschiebt, und wie lange es das höchstens darf
    system_haelt_seit: Option<Instant>,
    system_hoechstens: Duration,
    /// Die Obergrenze ist erreicht: Das Ausschalten wartet nicht mehr auf das System-Update
    system_nicht_abwarten: bool,
    /// Seit wann „Ausschalten“ auf das System-Update wartet, und wie lange höchstens
    system_wartet_seit: Option<Instant>,
    system_von_hand: Duration,
    net: Net,
    bt: Bt,
    auth: Auth,
    settings: SettingsState,
    /// Zustand für die Eltern-App
    shared: Shared,
    last_volume_guard: Instant,
    /// Zuletzt gesehener Ausgang: Ändert er sich, kam z. B. ein Kopfhörer dazu
    last_sink: Option<system::Ausgang>,
    /// Der zuletzt gehörte Kopfhörer, seine Lautstärke und wann er weg war
    kopfhoerer_war: Option<(String, u8, Instant)>,
    /// Lautstärke des eingebauten Lautsprechers, bevor ein Kopfhörer kam
    lautsprecher_war: Option<u8>,
    /// Stumm oder nicht: zuletzt so gestellt (None: am neuen Ausgang noch nicht)
    stumm_gestellt: Option<bool>,
    /// Abspieler, die beim letzten Nachsehen auf 0 standen, und wann die Box wieder nachsieht (None: Es spielt nichts)
    stumme: Vec<u32>,
    abspieler_ab: Option<Instant>,
    /// Danach noch einmal nachsehen, und so oft hat sie seit dem letzten Anlass aufgedreht
    abspieler_noch: bool,
    aufgedreht: u8,
    /// So oft hintereinander wich der Ausgang schon von der Box ab
    abweichungen: u32,
    /// So oft hintereinander war der Ausgang nicht zu lesen, während Ton lief
    unlesbar: u32,
    /// Nach dem Ausblenden: erst dann wieder laut (über Bluetooth klingt noch etwas nach)
    laut_wieder: Option<Instant>,
    /// Nach dem Start: Die Lautstärke am Ausgang ist noch nicht bestätigt
    anlauf: Option<anlauf::Anlauf>,
    ha: Arc<Ha>,
    https: Arc<crate::https::Https>,
    /// Von Home Assistant gewünscht: die Folgen werden noch geladen, dann die neueste spielen
    pending_play: Option<String>,
    /// Einrichtungsassistent (neue Box)
    wizard: Wizard,
    /// Spielzeit (Tageslimit, Ruhezeiten, Sofort-Aktionen)
    playtime: Playtime,
    /// Spielzeit stoppt: leiser werden seit, von Lautstärke
    pt_fade: Option<(Instant, u8)>,
    /// (Tests: welche Hinweise das Display bekommen hat)
    #[cfg(test)]
    popups: std::sync::Mutex<Vec<String>>,
    /// Zuletzt ans Display geschickt
    lock_view: LockView,
    /// Einfache Ansicht: zuletzt gemeldete Höchstlautstärke; wann das Sperrbild zuletzt vorgelesen wurde
    grenze_gezeigt: Option<u8>,
    sperre_gesagt: Option<Instant>,
    /// Hör-Verlauf
    history: crate::history::History,
    last_history_save: Instant,
    /// Schreibt Hörstände, Verlauf und Spielzeit, ohne dass der Kern wartet
    schreiber: Arc<schreiber::Schreiber>,
    /// Diagnose: zuletzt angetippter Eintrag, seit, wie oft (dreimal kurz hintereinander = „es passiert nichts“)
    diag_tipp: Option<(String, Instant, u32)>,
    /// Vom Handy gestartet: was dort läuft (die Adresse der Playlist, nie im Protokoll)
    fremd: Option<String>,
    /// Zuletzt hier auf der Box etwas gestartet oder beendet: Meldungen vom Handy können dann noch von vorher sein
    selbst: Option<Instant>,
    /// Die gemerkte Stelle vor dem letzten Titelwechsel: Gehörte er schon zu etwas vom Handy, gilt sie wieder
    stelle_davor: Option<(Instant, String, Option<Resume>)>,
}

/// Verbindung zur Eltern-App
pub struct Links {
    pub auth: Auth,
    pub shared: Shared,
    pub remote: UnboundedReceiver<Remote>,
    pub net: Net,
    pub bt: Bt,
    pub ha: Arc<Ha>,
    pub suche: Arc<crate::suche::Suche>,
    pub https: Arc<crate::https::Https>,
    pub http: reqwest::Client,
}

/// Was die Hauptschleife abhört
struct Inbox {
    events: UnboundedReceiver<EngineEvent>,
    internal: UnboundedReceiver<Internal>,
    remote: UnboundedReceiver<Remote>,
}

fn build(config: Config, ui: Ui, links: Links) -> (App, Inbox) {
    let Links { auth, shared, remote, net, bt, ha, suche, https, http } = links;
    let media = MediaList::load(&config.media_file()).unwrap_or_else(|e| {
        log::error!("Medienliste: {e:#}");
        MediaList::default()
    });
    let state = State::load(&config.state_file());
    let setup = crate::setup::Setup::load(&config);
    let (events_tx, events) = unbounded_channel();
    let (internal_tx, internal) = unbounded_channel();
    let bilder_an = ui.clone();
    let covers = Covers::new(config.cover_dir(), config.own_cover_dir(), http.clone(), move |source, bild| bilder_an.send(UiMsg::Cover(source, bild)));

    let spotify = if !config.spotify.enabled {
        let _ = events_tx.send(EngineEvent::Spotify(SpotifyState::Off));
        SpotifyHandle::from_sender(unbounded_channel().0)
    } else if config.simulate {
        crate::sim::spawn_spotify(events_tx.clone())
    } else {
        soloist::spawn(
            soloist::Settings {
                device_name: config.device_name.clone(),
                binary: config.spotify.soloist_path.clone(),
                key_file: config.spotify.api_key_file.clone(),
                data_dir: config.soloist_data_dir(),
                cache_dir: config.soloist_cache_dir(),
                auto_update: config.spotify.auto_update,
            },
            events_tx.clone(),
            http.clone(),
        )
    };
    let mpv = if config.simulate { crate::sim::spawn_mpv(events_tx.clone()) } else { mpv::spawn(config.mpv_socket(), events_tx.clone()) };

    let playtime = Playtime::load(&config.playtime_file(), &config.playtime_state_file());
    let history_file = config.history_file();
    let pictures = crate::bilder::Bilder::neu(config.bilder_dir(), &config.display.start_picture, &config.display.maintenance_picture, &config.device_name, config.simulate);
    let app = App {
        covers,
        muted: false,
        volume: if config.volume.fixed_start { config.volume.start } else { state.volume.unwrap_or(config.volume.start).min(config.volume.max) },
        config,
        media,
        state,
        ui,
        http,
        spotify,
        mpv,
        spotify_state: SpotifyState::Starting,
        internal: internal_tx,
        item_covers: HashMap::new(),
        shows: HashMap::new(),
        artist_albums: HashMap::new(),
        alben_unfertig: HashSet::new(),
        alben_laden: HashSet::new(),
        liste_waechst: false,
        titel: Default::default(),
        umzug: Default::default(),
        category: 0,
        home: Vec::new(),
        list: None,
        list_back: Screen::Home,
        suche,
        search: SearchUi::default(),
        resume_page: Vec::new(),
        screen: Screen::Home,
        player_back: Screen::Home,
        current: None,
        shuffle: false,
        now: NowPlaying::default(),
        now_at: Instant::now(),
        sleep: None,
        speaking_until: None,
        speech: ansagen::Speech::default(),
        last_touch: Instant::now(),
        tipps: Default::default(),
        geweckt: None,
        beginnt: None,
        netz: Default::default(),
        von_hand: false,
        am_schluss: None,
        last_playing: Instant::now(),
        display_on: true,
        brightness: 100,
        last_save: Instant::now(),
        shutting_down: false,
        pictures,
        shutdown_later: None,
        system_gefragt: None,
        system_nachsehen: None,
        system_haelt_seit: None,
        system_hoechstens: SYSTEM_HOECHSTENS,
        system_nicht_abwarten: false,
        system_wartet_seit: None,
        system_von_hand: SYSTEM_VON_HAND,
        net,
        bt,
        auth,
        settings: SettingsState::default(),
        shared,
        last_volume_guard: Instant::now(),
        last_sink: None,
        kopfhoerer_war: None,
        lautsprecher_war: None,
        stumm_gestellt: None,
        stumme: Vec::new(),
        abspieler_ab: None,
        abspieler_noch: false,
        aufgedreht: 0,
        abweichungen: 0,
        unlesbar: 0,
        laut_wieder: None,
        anlauf: None,
        ha,
        https,
        pending_play: None,
        wizard: Wizard::new(setup),
        playtime,
        pt_fade: None,
        #[cfg(test)]
        popups: Default::default(),
        lock_view: LockView::default(),
        grenze_gezeigt: None,
        sperre_gesagt: None,
        history: crate::history::History::load(&history_file),
        last_history_save: Instant::now(),
        schreiber: schreiber::global().clone(),
        diag_tipp: None,
        fremd: None,
        selbst: None,
        stelle_davor: None,
    };
    (app, Inbox { events, internal, remote })
}

pub async fn run(config: Config, ui: Ui, mut commands: UnboundedReceiver<Command>, command_tx: UnboundedSender<Command>, links: Links) {
    // Ein-/Aus-Taster
    let c = Arc::new(config.clone());
    tokio::spawn(system::watch_power_button(config.power.clone(), move || {
        let (c, tx) = (c.clone(), command_tx.clone());
        tokio::spawn(async move {
            taster::gehalten(&c, &tx, || async {
                schreiber::global().warten(schreiber::FRIST);
                system::power_off(&c.power).await;
            })
            .await
        });
    }));
    let (mut app, Inbox { mut events, mut internal, remote: mut remote_rx }) = build(config, ui, links);
    app.covers.start();
    app.ui.send(UiMsg::Covers(app.covers.clone()));
    app.start().await;

    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        diagnose::kern_lebt();
        tokio::select! {
            cmd = commands.recv() => match cmd {
                Some(cmd) => app.on_command(cmd).await,
                None => break,
            },
            Some(ev) = events.recv() => app.on_event(ev),
            Some(msg) = internal.recv() => match msg {
                Internal::Settings(msg) => app.on_settings(msg).await,
                Internal::Search(msg) => app.on_search(msg),
                Internal::Update(newer) => app.setup_update_result(newer),
                Internal::UpdateEnded(failed) => app.update_ended(failed),
                Internal::Ausgang(a) => {
                    app.ausgang_lesbar(a.is_some());
                    let laut = a.as_ref().map(|a| (a.id, a.lautstaerke));
                    if let Some(a) = a {
                        app.on_ausgang(a).await;
                    }
                    app.anlauf_gelesen(laut);
                }
                Internal::StummeAbspieler(neu) => drop(app.stumme_abspieler(neu)),
                other => app.on_internal(other),
            },
            Some(r) = remote_rx.recv() => app.on_remote(r).await,
            _ = tick.tick() => app.on_tick().await,
        }
    }
    app.save_progress(true);
    app.save_playtime(true);
    app.save_history();
    schreiber::global().warten(schreiber::FRIST);
}

/// So lange hält ein System-Update die unbenutzte Box höchstens wach
const SYSTEM_HOECHSTENS: Duration = Duration::from_secs(45 * 60);

const UPDATE_TEXT: &str = "Die Box bekommt gerade ein Update.\nDanach geht sie von selbst aus.";

const SYSTEM_TEXT: &str = "Die Box aktualisiert gerade ihr Betriebssystem.\nDanach geht sie von selbst aus.";
/// So lange wartet „Ausschalten“ von Hand höchstens auf das System-Update
const SYSTEM_VON_HAND: Duration = Duration::from_secs(15 * 60);

/// Muss das Ausschalten auf ein Update warten? `system`: seit wann es schon auf das Betriebssystem wartet und wie lange
/// es das höchstens tut (`None`: gar nicht)
async fn update_haelt_auf(config: &Config, system: Option<(Instant, Duration)>) -> Option<&'static str> {
    // (nach dem Neustart in die neue Version prüft update.sh noch eine Weile, ob sie läuft: nicht abschneiden)
    if wizard::update_dienst_laeuft(config).await {
        return Some(UPDATE_TEXT);
    }
    let (seit, hoechstens) = system?;
    crate::system_update::haelt_ausschalten_auf(config, seit, hoechstens).await.then_some(SYSTEM_TEXT)
}

/// Hier merkt sich die Box, dass sie nach dem Update ausgehen soll
fn aus_nach_update_datei(config: &Config) -> std::path::PathBuf {
    config.data_dir.join("aus-nach-update")
}

/// Heute (Ortszeit) als "JJJJ-MM-TT"
fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn fmt_time(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Ist ein Kopfhörer so schnell wieder da, war es ein Abriss (Funkloch) und kein neues Aufsetzen
const ABRISS: Duration = Duration::from_secs(60);
/// So lange bleibt es nach dem Ausblenden leise
const NACHKLANG: Duration = Duration::from_millis(1500);
/// So lange hält der große Knopf beim ersten Laden nicht an
const GEDULD: Duration = Duration::from_secs(15);
/// Der eine Hinweis, der sich von selbst erledigt (`ui.rs` zeigt dazu keine traurige Wolke)
pub const STARTET_NOCH: &str = "Spotify startet noch.\nGleich nochmal drücken.";
/// So kurz vor dem Schluss gilt der letzte Titel als ausgehört
const AUSGEHOERT_MS: u64 = 1_500;
/// „Lädt“ nach dem letzten Titel: Kommt so lange nichts mehr, ist es zu Ende
const SCHLUSS: Duration = Duration::from_secs(3);

/// Der Ausgang soll genau so laut sein, wie die Box es anzeigt. Weicht er ab (auch nach unten), auf welche Lautstärke?
/// Früher griff die Box nur über der Grenze ein: War der Ausgang heimlich leiser, tat ein Tipp auf „lauter“ scheinbar
/// nichts, und der nächste sprang auf den vollen Wert (Rückmeldung 24.12.2026)
fn abweichung(am_ausgang: u8, grenze: u8, box_lautstaerke: u8) -> Option<u8> {
    let soll = box_lautstaerke.min(grenze);
    (am_ausgang.abs_diff(soll) > 1).then_some(soll)
}

/// So oft hintereinander, dann ist es kein Wechsel des Ausgangs mehr
const UNLESBAR_MAX: u32 = 5;

/// Zählt, wie oft der Ausgang hintereinander nicht zu lesen war. true: jetzt vermerken (einmal, bis er wieder zu lesen ist)
fn unlesbar(zaehler: &mut u32, lesbar: bool, hoerbar: bool) -> bool {
    if lesbar {
        *zaehler = 0;
    } else if hoerbar {
        *zaehler = zaehler.saturating_add(1);
        return *zaehler == UNLESBAR_MAX;
    }
    false
}

/// Reiter-Bild der Kategorie: 0 Buch, 1 Noten, 2 Funk (wie die MuPiBox)
fn category_icon(category: &str) -> i32 {
    match category {
        "audiobook" => 0,
        "music" => 1,
        _ => 2,
    }
}

impl App {
    async fn start(&mut self) {
        // (stellt Lautstärke und „stumm“ erst, wenn festgehalten ist, was da war; bis dahin kommt kein Ton)
        self.anlauf_beginnt();
        self.brightness = self.brightness_now();
        system::set_backlight(true, self.brightness, self.config.simulate);
        self.ui.send(UiMsg::Volume(self.volume));
        self.ui.send(UiMsg::BoxName(self.config.device_name.clone()));
        self.push_look();
        self.mpv.send(MpvCmd::Loudness(self.config.volume.loudness.clone()));
        self.start_category();
        self.artist_tiles();
        self.build_home();
        self.push_categories();
        self.push_home(true);
        self.push_now();
        self.prefetch_covers();
        self.titel_vorrat();
        self.satz_vorab();
        self.refresh_net();
        self.refresh_bt();
        self.push_output();
        self.search_reload();
        self.wizard_start();
        self.aus_nach_update_nachholen();
        self.publish();
        // (erst wenn die Startseite steht und die Box Zeit hat)
        self.prepare_picture(Duration::from_secs(if self.config.simulate { 1 } else { 20 }));
    }

    /// Das Bild für das nächste Hochfahren malen (im Hintergrund)
    fn prepare_picture(&self, wait: Duration) {
        let pictures = self.pictures.clone();
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let _ = tokio::task::spawn_blocking(move || pictures.vorbereiten()).await;
        });
    }

    /// Bild mit dem Namen der Box über alles legen; es bleibt auch stehen, wenn das Programm gleich endet.
    /// Dauert das Malen zu lange, steht so lange die schlichte Seite da.
    async fn show_picture(&self, anlass: crate::bilder::Anlass) {
        let pictures = self.pictures.clone();
        let mut malen = tokio::task::spawn_blocking(move || pictures.zeigen(anlass));
        if let Ok(Ok(bild)) = tokio::time::timeout(Duration::from_millis(600), &mut malen).await {
            self.ui.send(UiMsg::Picture(bild));
            return;
        }
        let ui = self.ui.clone();
        tokio::spawn(async move {
            if let Ok(bild) = malen.await {
                ui.send(UiMsg::Picture(bild));
            }
        });
    }

    /// Theme und Einstellungen der Eltern für das Display
    fn push_look(&self) {
        self.ui.send(UiMsg::Theme(crate::themes::find(&self.config.theme).id));
        self.ui.send(UiMsg::Look(Box::new(look(&self.config.display, self.config.speech.on))));
    }

    fn go(&mut self, screen: Screen) {
        if self.screen != screen {
            crate::sprache::namen_verwerfen();
            // (auch wenn niemand hier tippt: Am Handy oder in der Eltern-App wurde etwas gestartet)
            self.sort_end();
        }
        self.screen = screen;
        self.ui.send(UiMsg::Screen(screen));
    }

    // ---------- Startseite ----------

    /// „Startet mit“ (ist der Reiter nicht da: der erste)
    fn start_category(&mut self) {
        self.category = self.categories().iter().position(|c| *c == self.config.display.start_category).unwrap_or(0);
    }

    fn build_home(&mut self) {
        let categories = self.categories();
        self.category = self.category.min(categories.len().saturating_sub(1));
        self.home = categories.get(self.category).map(|c| self.sorted_home(c, self.media.artists(c))).unwrap_or_default();
    }

    fn push_categories(&self) {
        let icons = self.categories().iter().map(|c| category_icon(c)).collect();
        self.ui.send(UiMsg::Categories { icons, active: self.category });
    }

    /// Einfache Ansicht: Einträge ohne Bild bekommen eine eigene Zeichnung, immer dieselbe
    /// (jede Folge ihre eigene, sonst sähe ein Podcast ohne Bilder überall gleich aus)
    fn zeichnung(&self, id: &str, folge: Option<&str>, cover: &str) -> Option<crate::ui::Tile> {
        (self.config.display.simple_view && cover.is_empty()).then(|| match folge {
            Some(folge) => einfach::zeichnung(&State::episode_key(id, folge)),
            None => einfach::zeichnung(id),
        })
    }

    /// Was das Kind nur mit Lesen bedienen kann (Suche, Sortieren), ruht in der Einfachen Ansicht
    fn kind_darf(&self, eingestellt: bool) -> bool {
        eingestellt && !self.config.display.simple_view
    }

    /// Cover-Adresse eines Eintrags: eigenes, sonst das der Quelle
    fn item_cover(&self, item: &MediaItem) -> String {
        if !item.cover.is_empty() {
            return item.cover.clone();
        }
        self.item_covers.get(&item.id).cloned().unwrap_or_default()
    }

    fn artist_cover(&self, artist: &Artist) -> String {
        let own = artist.items.iter().filter_map(|id| self.media.item(id)).map(|i| i.options.artist_cover.clone()).find(|c| !c.is_empty());
        if let Some(own) = own {
            return own;
        }
        artist
            .items
            .iter()
            .filter_map(|id| self.media.item(id))
            .map(|i| self.item_cover(i))
            .find(|c| !c.is_empty())
            .unwrap_or_default()
    }

    fn push_home(&mut self, reset: bool) {
        let artists = self.home.clone();
        let items: Vec<StageData> = artists
            .iter()
            .map(|a| {
                let cover = self.artist_cover(a);
                let tile = self.zeichnung(a.items.first().map_or("", String::as_str), None, &cover);
                StageData { name: a.name.clone(), cover, tile, round: true, fresh: self.has_new_episode(&a.items), ..StageData::default() }
            })
            .collect();
        self.covers.vorrat(items.iter().map(|i| i.cover.as_str()));
        if self.search.sorting {
            self.push_kreuze();
        }
        self.ui.send(UiMsg::Home { items, reset });
    }

    // ---------- Albumliste ----------

    fn build_entries(&self, artist: &Artist) -> Vec<Entry> {
        let mut entries = Vec::new();
        for id in &artist.items {
            let Some(item) = self.media.item(id) else { continue };
            if self.is_album_tile(item) {
                entries.extend(self.shown_albums(item).into_iter().map(Entry::Item));
            } else if self.has_episodes(item) {
                entries.extend(self.shown_episodes(id).into_iter().map(|i| Entry::Episode(id.clone(), i)));
            } else {
                entries.push(Entry::Item(id.clone()));
            }
        }
        entries
    }

    fn open_list(&mut self, artist: Artist, from: Screen) {
        self.list_back = from;
        for id in &artist.items {
            if let Some(item) = self.media.item(id).cloned()
                && self.opens(&item)
                && matches!(self.shows.get(id), Some(Some(s)) if s.gemerkt)
            {
                // (die gemerkte Liste steht schon da, im Hintergrund kommt vielleicht eine frische)
                self.load_show(&item);
            } else if let Some(item) = self.media.item(id).cloned()
                && self.opens(&item)
                && !matches!(self.shows.get(id), Some(Some(_)))
            {
                // (ging es das letzte Mal nicht: wieder als „lädt“ zeigen)
                self.shows.remove(id);
                if matches!(self.artist_albums.get(id), Some(None)) {
                    self.artist_albums.remove(id);
                }
                self.load_show(&item);
            }
        }
        let entries = self.build_entries(&artist);
        self.liste_waechst = artist.items.iter().any(|id| self.alben_unfertig.contains(id));
        self.list = Some(OpenList { artist, entries });
        let leer = self.list.as_ref().is_some_and(|l| l.entries.is_empty());
        self.push_list(true);
        self.go(Screen::List);
        if leer {
            self.netz_fragen(netz::Dann::Liste);
        }
    }

    fn push_list(&mut self, reset: bool) {
        let Some(list) = &self.list else { return };
        let title = list.artist.name.clone();
        let entries = list.entries.clone();
        let loading = entries.is_empty()
            && list.artist.items.iter().any(|id| self.media.item(id).is_some_and(|i| self.opens(i) && (!self.list_loaded(i) || self.alben_unfertig.contains(id))));
        let mut items = Vec::new();
        for entry in &entries {
            match entry {
                Entry::Item(id) => {
                    let Some(item) = self.media.item(id).cloned() else { continue };
                    let cover = self.item_cover(&item);
                    let tile = self.zeichnung(id, None, &cover);
                    items.push(StageData { name: item.title.clone(), cover, tile, ..StageData::default() });
                }
                Entry::Episode(id, i) => {
                    let Some(Some(show)) = self.shows.get(id) else { continue };
                    let Some(episode) = show.episodes.get(*i).cloned() else { continue };
                    let fallback = self.media.item(id).map(|item| self.item_cover(item)).unwrap_or_default();
                    let cover = [episode.image.clone(), show.image.clone(), fallback].into_iter().find(|s| !s.is_empty()).unwrap_or_default();
                    let (progress, done) = self.episode_progress(id, &episode);
                    let tile = self.zeichnung(id, Some(&episode.id), &cover);
                    items.push(StageData { name: episode.title.clone(), cover, tile, progress, done, fresh: self.episode_is_new(id, &episode), ..StageData::default() });
                }
            }
        }
        self.covers.vorrat(items.iter().map(|i| i.cover.as_str()));
        self.ui.send(UiMsg::List { title, items, loading, reset });
    }

    fn load_show(&self, item: &MediaItem) {
        if crate::kuenstler::Woher::von(&item.source).is_some() {
            return self.load_albums_of(item);
        }
        let keys = crate::spotify_search::load(&self.config.spotify.search_file);
        let (http, cache, tx, item_id, source) =
            (self.http.clone(), self.config.cache_dir.clone(), self.internal.clone(), item.id.clone(), item.source.clone());
        tokio::spawn(async move {
            let result = match &source {
                Source::Podcast { feed } => episodes::load_podcast(&http, feed, &cache).await,
                Source::Ard { show } => episodes::load_ard(&http, show, &cache).await,
                Source::Spotify { .. } => match (source.show_id(), keys) {
                    (Some(id), Some(keys)) => episodes::load_spotify(&http, &keys, id, &cache).await,
                    _ => return,
                },
                Source::Radio { .. } => return,
            };
            let _ = tx.send(Internal::ShowLoaded { item: item_id, result: result.map_err(|e| format!("{e:#}")) });
        });
    }

    // ---------- Weiterhören ----------

    /// Steht auf der Box (bei einem Album „Künstler~Album“: der Künstler) oder kam aus der Suche („v-“). Nein: Es wurde weggenommen
    /// und behält nur noch Namen und Bild, solange es läuft
    fn noch_da(&self, id: &str) -> bool {
        id.starts_with("v-") || self.media.items.iter().any(|i| i.id == id.split('~').next().unwrap_or(id))
    }

    fn build_resume_page(&mut self) {
        let mut entries: Vec<(&String, &Resume)> =
            self.state.resume.iter().filter(|(id, _)| self.media.item(id).is_some_and(|i| !matches!(i.source, Source::Radio { .. })) && self.noch_da(id)).collect();
        entries.sort_by_key(|a| std::cmp::Reverse(a.1.updated));
        self.resume_page = entries.into_iter().take(usize::from(self.config.display.resume_count)).map(|(id, _)| id.clone()).collect();
    }

    fn push_resume(&mut self) {
        let ids = self.resume_page.clone();
        let items = ids
            .iter()
            .filter_map(|id| {
                let item = self.media.item(id)?.clone();
                let r = self.state.resume.get(id)?.clone();
                let (name, cover) = if r.episode.is_some() {
                    let cover = if r.episode_image.is_empty() { self.item_cover(&item) } else { r.episode_image.clone() };
                    (r.episode_title.clone(), cover)
                } else {
                    (item.title.clone(), self.item_cover(&item))
                };
                let progress = if r.duration_ms > 0 { (r.position_ms as f32 / r.duration_ms as f32).clamp(0.02, 1.0) } else { 0.0 };
                let tile = self.zeichnung(id, r.episode.as_deref(), &cover);
                Some(StageData { name, cover, tile, progress, ..StageData::default() })
            })
            .collect();
        self.ui.send(UiMsg::Resume(items));
    }

    // ---------- Läuft gerade / Player ----------

    fn position_now(&self) -> u64 {
        let mut pos = self.now.position_ms;
        let spotify = self.current.as_ref().is_some_and(|c| c.engine == EngineKind::Spotify);
        if self.now.status == Status::Playing && spotify && !self.config.simulate {
            pos += self.now_at.elapsed().as_millis() as u64;
        }
        if self.now.duration_ms > 0 { pos.min(self.now.duration_ms) } else { pos }
    }

    /// Was gerade läuft (Titelzeile): beim Radio das Lied, das der Sender schickt (sonst leer statt noch einmal
    /// der Sendername), sonst der Titel
    fn track_name(&self, current: &Current) -> String {
        if current.live {
            if self.now.subtitle == self.now.title { String::new() } else { self.now.subtitle.clone() }
        } else {
            self.now.title.clone()
        }
    }

    fn push_now(&mut self) {
        let Some(current) = self.current.clone() else {
            self.ui.send(UiMsg::Now(NowData::default()));
            return;
        };
        let item = self.media.item(&current.item).cloned();
        let item_cover = item.as_ref().map(|i| self.item_cover(i)).unwrap_or_default();
        let episode_cover = current.episode.as_ref().map(|e| e.image.clone()).unwrap_or_default();
        // Dasselbe Bild wie die Kachel in der Übersicht (eigenes Cover, sonst das Bild der Sendung); erst ohne
        // beides das Bild der Folge bzw. der Quelle
        let cover_source = [item.as_ref().map(|i| i.cover.clone()).unwrap_or_default(), item_cover, episode_cover, self.now.cover.clone()]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        let pos = self.position_now();
        let dur = self.now.duration_ms;
        let item_title = item.as_ref().map(|i| i.title.clone()).unwrap_or_default();
        let (tracks, index) = self.titelliste(current.list);
        // (ohne sichere Nummer steht keine da, und keine Zeile ist markiert)
        let nummer = self.now.track_index.is_some() || self.titel.sortiert.is_some() || tracks.get(index).is_some_and(|t| *t == self.now.title);
        let (album, mut track) = match &current.episode {
            Some(e) => (if current.show_title.is_empty() { item_title } else { current.show_title.clone() }, e.title.clone()),
            None => (if item.is_none() { current.show_title.clone() } else { item_title }, self.track_name(&current)),
        };
        let kind = match item.as_ref().map(|i| &i.source) {
            Some(Source::Radio { .. }) => NowKind::Radio,
            Some(Source::Podcast { .. } | Source::Ard { .. }) if cover_source.is_empty() => NowKind::Podcast,
            _ => NowKind::Cover,
        };
        // (beim Vorspulen kennt der Abspieler den Namen des Ziels nicht immer)
        if track.is_empty() && nummer && let Some(name) = tracks.get(index) {
            track.clone_from(name);
        }
        let total = self.gesamtzahl(tracks.len(), index);
        let counter = if current.engine == EngineKind::Spotify && current.list && nummer {
            if total == 0 { format!("{}", index + 1) } else { format!("{} / {total}", index + 1) }
        } else {
            String::new()
        };
        let data = NowData {
            tile: self.zeichnung(&current.item, current.episode.as_ref().map(|e| e.id.as_str()), &cover_source),
            active: true,
            state: match self.now.status {
                Status::Playing => NowState::Playing,
                Status::Loading => NowState::Loading,
                Status::Paused | Status::Idle => NowState::Paused,
            },
            kind,
            album,
            track,
            cover: cover_source,
            progress: if dur > 0 { (pos as f32 / dur as f32).clamp(0.0, 1.0) } else { 0.0 },
            position: fmt_time(pos),
            duration: if dur > 0 { fmt_time(dur) } else { String::new() },
            live: current.live,
            counter,
            total,
            tracks,
            track_index: if nummer { index } else { usize::MAX },
            can_skip: current.engine == EngineKind::Spotify && current.list,
            // (wie im Fork: nicht bei Hörspielen, da zählt die Reihenfolge)
            shuffle: (current.engine == EngineKind::Spotify && current.list && item.as_ref().is_some_and(|i| i.category != "audiobook")).then_some(self.shuffle),
        };
        self.ui.send(UiMsg::Now(data));
    }

    fn popup(&self, text: &str) {
        #[cfg(test)]
        self.popups.lock().expect("popups").push(text.to_string());
        self.ui.send(UiMsg::Popup(Some(text.to_string())));
        // (Kinder können den Text nicht lesen: dazu ein Satz, wenn die Box spricht; nicht in Einstellungen und Einrichtung)
        if matches!(self.screen, Screen::Home | Screen::List | Screen::Player | Screen::Resume | Screen::Search) {
            let _ = self.internal.send(Internal::HintShown { startet: text == STARTET_NOCH });
        }
    }

    fn popup_close(&self) {
        #[cfg(test)]
        self.popups.lock().expect("popups").clear();
        self.ui.send(UiMsg::Popup(None));
    }

    // ---------- Befehle der Oberfläche ----------

    async fn on_command(&mut self, cmd: Command) {
        if self.shutting_down {
            return;
        }
        diagnose::bedient(Grund::Display);
        self.last_touch = Instant::now();
        // (nicht jede Meldung ist ein Tipp: Tasten der Tastatur, Vorlesen und Nachladen zählen nicht)
        if !matches!(cmd, Command::PowerButton | Command::SearchKey(_) | Command::SortSeen | Command::Say(_) | Command::Volume(_) | Command::SearchNearEnd(_) | Command::ListNearEnd(_)) {
            if self.tipps.len() >= 30 {
                self.tipps.pop_front();
            }
            self.tipps.push_back(self.last_touch);
        }
        if matches!(cmd, Command::PowerButton) {
            // Der Taster schaltet immer aus, auch bei dunklem Display (wie die MuPiBox)
            self.set_display(true);
            return self.shutdown("Taster", false).await;
        }
        if !self.display_on {
            // Die erste Berührung weckt nur das Display
            self.geweckt = Some(self.last_touch);
            self.set_display(true);
            // (wer zweimal tippt, um zu wecken, trifft mit dem zweiten Tipp eine Seite, die er noch nicht gesehen hat)
            self.seite_neu_zu_sehen();
            return;
        }
        if !matches!(cmd, Command::SortStart(_) | Command::KeinKreuz(_) | Command::SortSeen | Command::SortMove(..) | Command::SortDone | Command::SortReset | Command::Say(_) | Command::Volume(_) | Command::SearchNearEnd(_) | Command::ListNearEnd(_)) {
            let sorting = self.search.sorting;
            self.sort_end();
            // („Zurück“ beim Sortieren: nur fertig)
            if sorting && matches!(cmd, Command::Back) {
                return;
            }
        }
        match cmd {
            Command::Wake => {}
            Command::Search => self.search_open_page(),
            Command::SearchField => self.search_field(),
            Command::SearchKey(k) => self.search_key(&k),
            Command::SearchTap(i, nr) => self.search_tap(i, nr),
            Command::SearchButton => self.search_button(),
            Command::SearchNearEnd(i) => self.search_near_end(i),
            Command::ListNearEnd(i) => self.list_near_end(i),
            Command::SortStart(i) => self.sort_start(i),
            Command::Wegnehmen(i) => self.wegnehmen(i),
            Command::KeinKreuz(i) => self.kein_kreuz(i),
            Command::SortSeen => {}
            Command::SortMove(from, to) => self.sort_move(from, to),
            Command::SortDone => self.sort_end(),
            Command::SortReset => self.sort_reset(),
            Command::TrackHeld => self.titel_gehalten(),
            Command::TrackMove(von, nach) => self.titel_verschieben(von, nach),
            Command::ListHeld => self.liste_gehalten(),
            Command::Category(i) => {
                if i < self.categories().len() && i != self.category {
                    self.category = i;
                    self.build_home();
                    self.push_categories();
                    self.push_home(true);
                }
            }
            Command::OpenHome(i) => {
                let Some(artist) = self.home.get(i).cloned() else { return diagnose::absage(AbsageWo::Abspielen, AbsageGrund::GingNicht) };
                let item = artist.items.first().and_then(|id| self.media.item(id)).cloned();
                match item {
                    Some(item) if artist.standalone && !self.opens(&item) => self.play_item(&item.id, false, Screen::Home),
                    Some(_) => self.open_list(artist, Screen::Home),
                    None => {}
                }
            }
            Command::OpenList(i) => {
                let Some(entry) = self.list.as_ref().and_then(|l| l.entries.get(i)).cloned() else { return };
                match entry {
                    Entry::Item(id) => self.play_item(&id, false, Screen::List),
                    Entry::Episode(id, index) => {
                        let show = self.shows.get(&id).cloned().flatten();
                        if let Some(show) = show
                            && let Some(episode) = show.episodes.get(index).cloned()
                        {
                            self.play_episode(&id, episode, show.title.clone(), Screen::List);
                        }
                    }
                }
            }
            Command::ResumePage => {
                self.build_resume_page();
                self.push_resume();
                self.go(Screen::Resume);
            }
            Command::OpenResume(i) => {
                let Some((id, r)) = self.resume_page.get(i).and_then(|id| Some((id.clone(), self.state.resume.get(id)?.clone()))) else {
                    return diagnose::absage(AbsageWo::Abspielen, AbsageGrund::GingNicht);
                };
                match r.episode.clone() {
                    Some(episode_id) => {
                        let episode = Episode {
                            id: episode_id,
                            title: r.episode_title.clone(),
                            date: String::new(), published: 0,
                            duration: r.duration_ms / 1000,
                            url: r.episode_url.clone(),
                            image: r.episode_image.clone(),
                            ..Episode::default()
                        };
                        if episode.url.is_empty() {
                            return diagnose::absage(AbsageWo::Abspielen, AbsageGrund::GingNicht);
                        }
                        let show_title = self.media.item(&id).map(|i| i.title.clone()).unwrap_or_default();
                        self.play_episode(&id, episode, show_title, Screen::Resume);
                    }
                    None => self.play_item(&id, true, Screen::Resume),
                }
            }
            Command::Say(_) | Command::Next | Command::Prev | Command::SeekBy(_) | Command::SeekTo(_) | Command::Track(_)
                if self.playtime_refuses() => {
                if !matches!(cmd, Command::Say(_)) {
                    diagnose::absage(AbsageWo::Abspielen, AbsageGrund::Spielzeit);
                }
            }
            Command::Say(text) => {
                if !self.config.speech.on {
                    return;
                }
                // (der Name eines Covers, das gerade erst stehen blieb: Inzwischen ist eine andere Seite offen)
                if !matches!(self.screen, Screen::Home | Screen::List | Screen::Search | Screen::Resume) {
                    return;
                }
                self.speaking_until = Some(Instant::now() + SPEAKING);
                self.ui.send(UiMsg::Speaking(text.clone()));
                self.speak(ansagen::Kind::Name, text);
            }
            Command::Back if self.setup_back() => {}
            Command::Back => match self.screen {
                Screen::Player => {
                    let back = match self.player_back {
                        Screen::Player => Screen::Home,
                        Screen::List if self.list.is_none() => Screen::Home,
                        b => b,
                    };
                    // („Zurück im Player: Beenden“)
                    if self.config.display.player_back == "stop" {
                        self.stop_playing();
                    } else {
                        // die Liste soll den Hörstand von eben zeigen, nicht den vom letzten Sichern
                        self.save_progress(true);
                    }
                    self.go(back);
                    match back {
                        Screen::List => self.push_list(false),
                        Screen::Resume => {
                            self.build_resume_page();
                            self.push_resume();
                        }
                        _ => {}
                    }
                }
                Screen::WifiForm => {
                    self.settings.form = None;
                    self.go(Screen::Wifi);
                }
                Screen::Wifi | Screen::Bluetooth => self.open_settings(),
                Screen::Search => self.search_back(),
                Screen::List => self.go(self.list_back),
                // (während der Einrichtung führt kein Weg an ihr vorbei)
                _ if self.setup_active() => {}
                _ => self.go(Screen::Home),
            },
            Command::OpenPlayer => {
                // (zweimal schnell auf den kleinen Player getippt: „Zurück“ führte sonst vom Player zum Player, und
                // nur das WLAN-Zeichen half heraus; Rückmeldung 24.12.2026)
                if self.current.is_some() && self.screen != Screen::Player {
                    self.player_back = self.screen;
                    self.go(Screen::Player);
                }
            }
            Command::Stop => self.stop_playing(),
            Command::Shuffle => self.toggle_shuffle(),
            // (ungeduldig noch einmal getippt: Es lädt schon, Anhalten wäre das Gegenteil)
            Command::TogglePlay if self.beginnt_noch() => diagnose::absage(AbsageWo::Abspielen, AbsageGrund::LaedtNoch),
            Command::TogglePlay => self.toggle_play(),
            Command::Next => self.blaettern(true),
            Command::Prev => self.blaettern(false),
            Command::SeekBy(secs) => self.seek_by(secs),
            Command::SeekTo(fraction) => {
                let dur = self.now.duration_ms;
                if dur == 0 {
                    return;
                }
                let ms = (f64::from(fraction.clamp(0.0, 1.0)) * dur as f64) as u64;
                match self.current.as_ref() {
                    Some(c) if c.live => {}
                    Some(c) if c.engine == EngineKind::Spotify => self.spotify.send(SpotifyCmd::Seek(ms)),
                    Some(_) => self.mpv.send(MpvCmd::SeekTo(ms)),
                    None => {}
                }
            }
            Command::Volume(steps) => {
                if self.sleep.as_ref().is_some_and(|s| s.fade_from.is_some()) || self.pt_fade.is_some() {
                    return;
                }
                self.laut_wieder = None;
                self.set_muted(false).await;
                let v = i32::from(self.volume) + steps * i32::from(self.config.volume.step);
                self.volume = v.clamp(0, i32::from(self.volume_cap())) as u8;
                self.ui.send(UiMsg::Volume(self.volume));
                system::set_volume(self.volume, self.config.simulate);
            }
            Command::Track(n) => {
                if self.current.as_ref().is_some_and(|c| c.engine == EngineKind::Spotify && c.list) {
                    self.titel_waehlen(n);
                }
            }
            Command::Settings => self.open_settings(),
            Command::PopupOk => self.popup_close(),
            Command::LockSay => self.sperre_vorlesen(),
            Command::PowerButton => self.shutdown("Taster", false).await,
            Command::SettingsTile(i) => self.settings_tile(i),
            Command::Power(reboot) => self.shutdown(if reboot { "Neustart am Display" } else { "Ausschalten am Display" }, reboot).await,
            Command::WifiScan => self.wifi_scan(),
            Command::WifiRow(i) => self.wifi_row(i),
            Command::WifiAdd => self.wifi_add(),
            Command::WifiChange(i) => self.wifi_change(i),
            Command::WifiForget(ssid) => self.wifi_forget(&ssid),
            Command::WifiSubmit { ssid, password } => self.wifi_submit(ssid, password),
            Command::WifiWps => self.wifi_wps(),
            Command::WpsCancel => self.wps_cancel(),
            Command::BtPower(on) => self.bt_power(on),
            Command::BtScan => self.bt_scan(),
            Command::BtPair(i) => self.bt_pair(i),
            Command::BtRemove(mac) => self.bt_remove(&mac),
            Command::OutputOpen => self.output_open(),
            Command::BtChoose(mac) => self.bt_choose(&mac, false),
            Command::OutputPick(mac) => self.bt_choose(&mac, true),
            Command::ParentsClose => self.close_parents(),
            Command::HaDecide(all) => self.ha.decide(all),
            Command::HaCancel => self.ha.end_pairing(),
            Command::SetupNext => self.setup_next().await,
            Command::SetupPrev => self.setup_prev(),
            Command::SetupWifi => self.setup_wifi(),
            Command::SetupName(name) => self.setup_name(name),
            Command::SetupQr => self.setup_qr(),
        }
    }

    fn set_sleep(&mut self, minutes: u32) {
        let was_fading = self.sleep.as_ref().is_some_and(|s| s.fade_from.is_some());
        self.sleep = (minutes > 0).then(|| Sleep { until: Instant::now() + Duration::from_secs(u64::from(minutes) * 60), fade_from: None });
        log::info!("Schlaftimer: {}", if minutes > 0 { format!("{minutes} min") } else { "aus".into() });
        if was_fading {
            // Abgebrochen während des Leiserwerdens: Lautstärke zurück
            system::set_volume(self.volume, self.config.simulate);
        }
        self.publish();
    }

    /// Höchstlautstärke jetzt: über Bluetooth die eigene Grenze für Kopfhörer, wenn die Eltern eine gesetzt haben
    fn volume_cap(&self) -> u8 {
        // (es zählt, worüber der Ton wirklich kommt; die Liste der Geräte ist bis zu 15 s alt)
        let bluetooth = self.last_sink.as_ref().map_or_else(|| self.settings.bt.paired.iter().any(|d| d.connected), |a| a.bluetooth);
        self.config.volume.bt_max.filter(|_| bluetooth).unwrap_or(self.config.volume.max)
    }

    /// Lautstärke am Ausgang setzen (nach einem Wechsel des Ausgangs, nach neuen Einstellungen)
    async fn apply_volume(&mut self) {
        self.laut_wieder = None;
        self.volume = self.volume.min(self.volume_cap());
        system::set_volume(self.volume, self.config.simulate);
        // (auch am neuen Ausgang: stumm bleibt stumm)
        if self.stumm_gestellt.replace(self.muted) != Some(self.muted) {
            system::set_muted(self.muted, self.config.simulate).await;
        }
        self.ui.send(UiMsg::Volume(if self.muted { 0 } else { self.volume }));
    }

    /// Den Ausgang ansehen (Auswertung in `on_ausgang`)
    fn ausgang_pruefen(&mut self) {
        self.last_volume_guard = Instant::now();
        // (am PC gibt es keinen Ausgang)
        if self.config.simulate {
            return;
        }
        let tx = self.internal.clone();
        tokio::spawn(async move {
            let _ = tx.send(Internal::Ausgang(system::ausgang(false).await));
        });
    }

    /// Beginn, Sprung, Titelwechsel, Ende einer Ansage oder ein neuer Ausgang: Nur dabei kann ein Abspieler auf 0 stehen bleiben.
    /// Bald danach nachsehen, und einmal später (der Ton kommt auf einer langsamen Box vielleicht erst dann)
    fn abspieler_nachsehen(&mut self) {
        (self.abspieler_ab, self.abspieler_noch, self.aufgedreht) = (Some(Instant::now() + Duration::from_secs(2)), true, 0);
    }

    /// Ist es jetzt so weit? Nie im Takt: Jedes Nachsehen startet ein Programm (Vorgabe 29.12.2026)
    fn abspieler_faellig(&mut self, jetzt: Instant) -> bool {
        if self.now.status != Status::Playing {
            (self.stumme, self.abspieler_ab) = (Vec::new(), None);
            return false;
        }
        if self.abspieler_ab.is_none_or(|ab| jetzt < ab) {
            return false;
        }
        self.abspieler_ab = std::mem::take(&mut self.abspieler_noch).then(|| jetzt + Duration::from_secs(6));
        true
    }

    /// Steht ein Abspieler auf 0, obwohl die Box „spielt“ zeigt? (Beim stummen Vorspulen zeigt sie „lädt“)
    fn abspieler_pruefen(&mut self) {
        if !self.abspieler_faellig(Instant::now()) || self.config.simulate {
            return;
        }
        let tx = self.internal.clone();
        tokio::spawn(async move {
            if let Some(stumme) = system::stumme_abspieler().await {
                let _ = tx.send(Internal::StummeAbspieler(stumme));
            }
        });
    }

    /// Zweimal hintereinander auf 0 (einmal kann ein Lied sein, das gerade beginnt): Die Box dreht ihn selbst wieder auf.
    /// Ergebnis: welche
    fn stumme_abspieler(&mut self, neu: Vec<u32>) -> Vec<u32> {
        use diagnose::ereignis::{Ereignis, StummWo};
        let vorher = std::mem::take(&mut self.stumme);
        let Some(engine) = self.current.as_ref().map(|c| c.engine).filter(|_| self.now.status == Status::Playing) else { return vec![] };
        let auf: Vec<u32> = neu.iter().copied().filter(|n| vorher.contains(n)).collect();
        if auf.is_empty() {
            if !neu.is_empty() {
                self.abspieler_ab = Some(Instant::now() + Duration::from_secs(1));
            }
            self.stumme = neu;
            return auf;
        }
        // (nachsehen, ob es geholfen hat, aber nicht ohne Ende)
        self.aufgedreht += 1;
        self.abspieler_ab = (self.aufgedreht < 3).then(|| Instant::now() + Duration::from_secs(2));
        log::warn!("Die Box spielt, aber {} Abspieler steht auf 0: wieder aufgedreht", auf.len());
        diagnose::ereignis(Ereignis::AbspielerStumm { wo: if engine == EngineKind::Spotify { StummWo::StreamSpotify } else { StummWo::StreamMpv } });
        if !self.config.simulate {
            let (stumme, spotify) = (auf.clone(), self.spotify.clone());
            tokio::spawn(async move {
                for nr in stumme {
                    system::abspieler_aufdrehen(nr).await;
                }
                // (hat jemand in der Spotify-App leiser gestellt, gilt das weiter)
                if engine == EngineKind::Spotify {
                    spotify.send(SpotifyCmd::LautNeu);
                }
            });
        }
        auf
    }

    /// Die Musik wird gerade leiser (Schlaftimer, Spielzeit)
    fn blendet(&self) -> bool {
        self.pt_fade.is_some() || self.sleep.as_ref().is_some_and(|s| s.fade_from.is_some())
    }

    /// Ist die Lautstärke nicht zu lesen, kann der Hörschutz nicht nachsehen: vermerken, den Ton aber nicht sperren
    fn ausgang_lesbar(&mut self, lesbar: bool) {
        let hoerbar = self.now.status == Status::Playing || crate::sprache::speaking();
        if unlesbar(&mut self.unlesbar, lesbar, hoerbar) {
            log::warn!("Lautstärke am Ausgang ist nicht zu lesen: Die Box kann die Höchstlautstärke gerade nicht nachprüfen");
            diagnose::ereignis(diagnose::ereignis::Ereignis::LautstaerkeUnlesbar);
        }
    }

    /// Alle zwei Sekunden (solange etwas zu hören ist): Der Ausgang ist so laut, wie die Box es anzeigt, nie lauter als die Grenze der Eltern.
    /// - Neu verbundener Kopfhörer oder Bluetooth-Lautsprecher: „Lautstärke beim Einschalten“, ist sie fest eingestellt
    ///   (Wunsch 24.12.2026), sonst die der Box. Nach einem kurzen Abriss bleibt es bei der Lautstärke davor.
    /// - Kopfhörer weg: Der Lautsprecher ist wieder so laut wie vorher, nicht so laut wie zuletzt der Kopfhörer.
    ///
    /// Ergebnis: was eingestellt wurde
    async fn on_ausgang(&mut self, a: system::Ausgang) -> Option<u8> {
        // (beim Leiserwerden stellt das Ausblenden jede Sekunde selbst; danach klingt es noch nach)
        if self.blendet() || self.laut_wieder.is_some() {
            return None;
        }
        let vorher = self.last_sink.replace(a.clone());
        if vorher.as_ref().is_none_or(|v| (v.id, &v.name) != (a.id, &a.name)) {
            self.abweichungen = 0;
            self.stumm_gestellt = None;
            self.anlauf_neuer_ausgang();
            self.abspieler_nachsehen();
            match &vorher {
                Some(v) if v.bluetooth => self.kopfhoerer_war = Some((v.name.clone(), self.volume, Instant::now())),
                Some(_) => self.lautsprecher_war = Some(self.volume),
                None => {}
            }
            let v = &self.config.volume;
            if a.bluetooth {
                let abriss = self.kopfhoerer_war.take().filter(|(name, _, seit)| *name == a.name && seit.elapsed() < ABRISS);
                if let Some((_, war, _)) = abriss {
                    self.volume = war;
                } else if v.fixed_start {
                    self.volume = v.start;
                }
            } else if vorher.is_some_and(|v| v.bluetooth)
                && let Some(war) = self.lautsprecher_war
            {
                self.volume = war;
            }
            self.apply_volume().await;
            log::info!("Ausgang {} ({}) mit {} %: auf {} % gestellt", a.id, if a.bluetooth { "Bluetooth" } else { "Lautsprecher" }, a.lautstaerke, self.volume);
            // (und gleich nachsehen, welcher Kopfhörer es ist)
            if !self.settings.switching && self.settings.pairing.is_none() {
                self.refresh_bt();
            }
            return Some(self.volume);
        }
        if a.stumm != self.muted {
            system::set_muted(self.muted, self.config.simulate).await;
        }
        let Some(soll) = abweichung(a.lautstaerke, self.volume_cap(), self.volume) else {
            self.abweichungen = 0;
            return None;
        };
        // (bleibt es dabei, nicht alle zwei Sekunden dieselbe Zeile)
        if self.abweichungen.is_multiple_of(100) {
            log::info!("Ausgang steht auf {} % statt {soll} %: neu gestellt", a.lautstaerke);
        }
        self.abweichungen += 1;
        system::set_volume(soll, self.config.simulate);
        Some(soll)
    }

    /// Ton aus oder an. Lauter/leiser am Display oder auf dem Handy schaltet ihn wieder an
    async fn set_muted(&mut self, on: bool) {
        if self.muted != on {
            self.muted = on;
            self.apply_volume().await;
        }
    }

    /// Befehle der Eltern-App (wecken das Display nicht)
    async fn on_remote(&mut self, r: Remote) {
        if self.shutting_down {
            return;
        }
        diagnose::bedient(match r {
            Remote::Control(..) | Remote::HaView(_) | Remote::HaMessage { .. } => Grund::HomeAssistant,
            _ => Grund::ElternSeite,
        });
        match r {
            Remote::PlayAnswer(id, reply) => {
                let _ = reply.send(self.play_from_parents(&id));
            }
            Remote::PlayEpisode { item, show, episode } => self.play_episode(&item, *episode, show, Screen::Home),
            Remote::TogglePlay => self.toggle_play(),
            Remote::Say(text) => self.speak(ansagen::Kind::Parents, text),
            Remote::Stop => self.stop_remote(),
            Remote::Next | Remote::Prev if self.playtime_refuses() => {}
            Remote::Next => self.blaettern(true),
            Remote::Prev => self.blaettern(false),
            Remote::Volume(v) => {
                if self.sleep.as_ref().is_some_and(|s| s.fade_from.is_some()) || self.pt_fade.is_some() {
                    return;
                }
                self.volume = v;
                self.muted = false;
                self.apply_volume().await;
            }
            Remote::Sleep(minutes) => self.set_sleep(minutes),
            Remote::Reload => self.reload().await,
            Remote::Wps => self.wifi_wps(),
            Remote::Power(reboot) => self.shutdown(if reboot { "Neustart (Eltern-App)" } else { "Ausschalten (Eltern-App)" }, reboot).await,
            Remote::LinkUsed => {
                self.ui.send(UiMsg::Parents(None));
                self.setup_link_used();
            }
            Remote::SetupDone => self.setup_done_remote(),
            Remote::Rename(name) => self.rename(name).await,
            Remote::Updating => {
                diagnose::ereignis(diagnose::ereignis::Ereignis::UpdateGestartet);
                self.update_started()
            }
            Remote::RestartSpotify(grund) => {
                if grund == diagnose::ereignis::Neustart::Eltern && self.current.as_ref().is_some_and(|c| c.engine == EngineKind::Spotify) {
                    self.stop_remote();
                }
                self.spotify.send(SpotifyCmd::Restart(grund));
            }
            Remote::StartPicture => self.prepare_picture(Duration::ZERO),
            Remote::RestartApp => self.restart_app("Die Box startet neu …").await,
            Remote::RestoreState(state) => {
                // (der Kern schreibt state.json selbst, sonst überschriebe er das Backup beim nächsten Sichern)
                self.state = *state;
                if let Err(e) = self.state_schreiben() {
                    log::warn!("Weiterhören-Stellen: {e}");
                }
                self.reload().await;
            }
            Remote::HaView(view) => {
                if view != crate::ha::View::Hidden {
                    // (Code und Schlüssel müssen lesbar sein)
                    self.last_touch = Instant::now();
                    self.set_display(true);
                }
                self.ui.send(UiMsg::Ha(view));
            }
            Remote::HaMessage { title, text, seconds } => {
                self.last_touch = Instant::now();
                self.set_display(true);
                self.ui.send(UiMsg::HaMessage { title, text, seconds });
            }
            Remote::Control(c, reply) => {
                let result = self.ha_control(c).await;
                let _ = reply.send(result);
            }
            Remote::Playtime(cmd, reply) => {
                let result = self.playtime_cmd(cmd).await;
                let _ = reply.send(result);
            }
            Remote::SaveHistory(reply) => {
                self.save_history();
                // (erst antworten, wenn es auf der Karte ist: Die Eltern-App liest gleich die Datei)
                let schreiber = self.schreiber.clone();
                tokio::task::spawn_blocking(move || {
                    schreiber.warten(schreiber::FRIST);
                    let _ = reply.send(Ok(()));
                });
            }
            Remote::OutputChanged => {
                // kurz warten, bis PipeWire den Ausgang gewechselt hat
                let (bt, tx) = (self.bt.clone(), self.internal.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(800)).await;
                    let _ = tx.send(Internal::Settings(SettingsMsg::Bt(bt.status().await)));
                });
            }
        }
        self.publish();
    }

    /// Stopp von der Eltern-App oder aus Home Assistant
    fn stop_remote(&mut self) {
        self.stop_playing();
        if self.screen == Screen::Player {
            self.go(Screen::Home);
        }
    }

    /// Zufall-Knopf im Player. Gemerkt wird es am Eintrag der Bibliothek (nicht an einem Album einer Künstler-Kachel)
    fn toggle_shuffle(&mut self) {
        let Some(c) = self.current.clone().filter(|c| c.engine == EngineKind::Spotify && c.list) else { return };
        self.shuffle = !self.shuffle;
        self.titel.gemischt = true;
        self.titel.anfang = None;
        (self.titel.sortiert, self.umzug.danach) = (None, None);
        self.spotify.send(SpotifyCmd::Shuffle(self.shuffle));
        self.push_now();
        let on = self.shuffle;
        if let Some(item) = self.media.items.iter_mut().find(|i| i.id == c.item) {
            item.options.shuffle = on;
            let suche = self.suche.clone();
            tokio::spawn(async move { suche.remember_shuffle(&c.item, on).await });
        }
    }

    /// Ein Titel aus der Titelliste. War „Zufall“ an, steht der angetippte vielleicht noch gar nicht in der
    /// Warteschlange von Soloist: Dann hilft kein „so viele weiter“ (es lief ein anderer), nur sein Platz im Album
    fn titel_waehlen(&mut self, n: usize) {
        self.titel.anfang = None;
        if self.neu_beginnen() {
            // (Soloist hat neu gestartet und kennt die Liste nicht mehr)
            let gezeigt = self.titelliste(true).0;
            let platz = if self.shuffle { gezeigt.get(n).and_then(|name| self.titel.alle.iter().position(|t| t == name)) } else { Some(n) };
            self.ab_titel(platz.unwrap_or(n));
            if self.shuffle {
                self.titel.gemischt = true;
                self.spotify.send(SpotifyCmd::Shuffle(true));
            }
            return;
        }
        if let Some(s) = &self.titel.sortiert {
            // (der laufende noch einmal: von vorn, dafür muss nichts neu starten)
            return if s.stelle == n { self.spotify.send(SpotifyCmd::Seek(0)) } else { self.ab_titel(n) };
        }
        // (noch unterwegs zum vorigen Tipp: Dann startet die Playlist neu, und es zählt, was jetzt darin steht)
        if !self.titel.gemischt && self.now.status == Status::Loading
            && let Some(neu) = self.playlist_geaendert()
        {
            // (gezeigt wird noch die alte)
            let Some(n) = crate::titel::umrechnen(&self.titelliste(true).0, n, &neu.namen()) else { return self.lied_nicht_mehr_da() };
            self.playlist_gilt(neu);
            return self.ab_titel(n);
        }
        let alle = &self.titel.alle;
        if self.soloist_haengt_nach()
            && let Some(dort) = alle.get(n).and_then(|name| self.now.tracks.iter().position(|t| t == name))
        {
            return self.spotify.send(SpotifyCmd::Track(dort as u32));
        }
        if !self.titel.gemischt || alle.is_empty() || (self.shuffle && n < self.now.tracks.len()) {
            // (das Lied zählt, nicht nur seine Nummer: Die Playlist kann sich geändert haben)
            let name = self.titelliste(true).0.get(n).filter(|t| **t != ohne_namen(n)).cloned();
            return self.spotify.send(match name {
                Some(name) if crate::titel::playlist_id(&self.titel.uri).is_some() => SpotifyCmd::Lied(n as u32, crate::titel::Platz { kennung: self.kennung_von(n, &name), name }),
                _ => SpotifyCmd::Track(n as u32),
            });
        }
        let platz = if self.shuffle {
            let gezeigt = crate::titel::zeigen(&self.now.tracks, alle, true);
            gezeigt.get(n).and_then(|name| alle.iter().position(|t| t == name))
        } else {
            Some(n)
        };
        let name = platz.and_then(|n| alle.get(n)).filter(|t| !t.is_empty() && crate::titel::playlist_id(&self.titel.uri).is_some()).cloned();
        let lied = platz.zip(name).map(|(n, name)| crate::titel::Platz { kennung: self.kennung_von(n, &name), name });
        // (Soloist lädt die Playlist dafür neu, so wie sie jetzt ist)
        let vorher = platz;
        let platz = match self.playlist_geaendert() {
            Some(neu) => {
                let platz = platz.and_then(|n| crate::titel::umrechnen(alle, n, &neu.namen()));
                if platz.is_some() {
                    self.playlist_gilt(neu);
                }
                platz
            }
            None => platz,
        };
        if let Some(platz) = platz {
            self.titel.gemischt = self.shuffle;
            self.spotify.send(match lied {
                Some(lied) => SpotifyCmd::AlbumLied(platz as u32, lied),
                None => SpotifyCmd::AlbumTitel(platz as u32),
            });
        } else if vorher.is_some() {
            self.lied_nicht_mehr_da();
        }
    }

    /// Spotifys Kennung des Lieds in Zeile `n`, wenn eine der Listen sie nennt
    pub(super) fn kennung_von(&self, n: usize, name: &str) -> String {
        let t = &self.titel;
        let playlist = t.playlist.as_ref().and_then(|p| p.lieder.get(n)).filter(|l| l.name == name).map(|l| l.kennung.clone());
        let lang = t.kennungen.get(n).filter(|_| t.namen.get(n).is_some_and(|da| da == name)).cloned();
        let soloist = Some(self.now.platz(n)).filter(|p| p.name == name).map(|p| p.kennung);
        [soloist, playlist, lang].into_iter().flatten().find(|k| !k.is_empty()).unwrap_or_default()
    }

    /// Soloist weiß nicht, das wievielte Lied läuft: Steht es genau einmal in einer Liste, die die Box selbst kennt? Sonst zählt sie
    /// vom Ende her: Anzahl minus die kommenden (`noch`)
    fn nummer_von(&self, name: &str, noch: Option<u32>) -> Option<u32> {
        if self.shuffle || name.is_empty() {
            return None;
        }
        let t = &self.titel;
        let liste = if t.alle.is_empty() { &t.namen } else { &t.alle };
        let mut dort = liste.iter().enumerate().filter(|(_, l)| *l == name).map(|(n, _)| n as u32);
        if let Some(n) = dort.next() {
            return dort.next().is_none().then_some(n);
        }
        let alle = if t.alle.is_empty() { t.gesamt? } else { t.alle.len() };
        // (steht dort ein anderer Name, stimmt die Anzahl nicht)
        alle.checked_sub(1 + noch? as usize).filter(|n| liste.get(*n).is_none_or(String::is_empty)).map(|n| n as u32)
    }

    /// Weder Spotify noch Soloist sagen sicher, wie viele Titel es sind: Dann steht dort keine Zahl
    fn gesamtzahl_unklar(&self) -> bool {
        let t = &self.titel;
        let laenge = t.alle.len().max(self.now.tracks.len());
        // (nie „22 / 21“)
        if self.now.track_index.is_some_and(|i| i as usize >= laenge) {
            return true;
        }
        match t.soloist {
            Some(sicher) => !sicher && !self.now.tracks_ganz,
            None => !self.now.tracks_ganz && (t.unklar || t.playlist.is_some() && !t.gemischt && self.now.tracks.len() > t.alle.len()),
        }
    }

    /// Die Zahl unter dem Cover und über der Titelliste (0: keine). Nennt niemand alle Titel, hilft die Anzahl, die
    /// Spotify öffentlich angibt; sie gilt nur, wenn sie zu dem passt, was die Box schon kennt
    fn gesamtzahl(&self, bekannt: usize, index: usize) -> usize {
        if bekannt > 0 && !self.gesamtzahl_unklar() {
            return bekannt;
        }
        self.titel.gesamt.filter(|n| *n >= bekannt && *n > index).unwrap_or(0)
    }

    /// Titelliste und der laufende Titel darin. Kennt noch niemand so viele Titel, stehen die fehlenden ohne Namen da
    fn titelliste(&self, liste: bool) -> (Vec<String>, usize) {
        let (mut l, mut bei) = self.titelliste_bekannt(liste);
        let name = &self.now.title;
        if l.is_empty() || self.titel.sortiert.is_some() {
            return (l, bei);
        }
        // (die Playlist hat sich geändert: Markiert ist das laufende Lied, wenn es eindeutig ist)
        if self.titel.playlist.is_some() && !self.titel.gemischt && !name.is_empty() && l.get(bei).is_some_and(|t| t != name) {
            let mut stellen = l.iter().enumerate().filter(|(_, t)| *t == name).map(|(n, _)| n);
            if let (Some(n), None) = (stellen.next(), stellen.next()) {
                bei = n;
            }
        }
        l.resize(l.len().max(bei + 1), String::new());
        for (n, t) in l.iter_mut().enumerate().filter(|(_, t)| t.is_empty()) {
            *t = if n == bei && !name.is_empty() && self.now.track_index.is_some() { name.clone() } else { ohne_namen(n) };
        }
        // (die Liste ist so lang wie die Zahl unter dem Cover; die übrigen nennt Soloist beim Hören)
        if self.titel.playlist.is_none() && !self.titel.gemischt && !self.titel.laedt && self.titel.soloist != Some(true) {
            for n in l.len()..self.titel.gesamt.unwrap_or(0) {
                l.push(ohne_namen(n));
            }
        }
        (l, bei)
    }

    fn titelliste_bekannt(&self, liste: bool) -> (Vec<String>, usize) {
        let index = self.now.track_index.unwrap_or(0) as usize;
        // (kennt Soloist schon das ganze Album, muss niemand auf die Antwort von Spotify warten)
        if !liste || self.titel.laedt && !self.now.tracks_ganz {
            return (Vec::new(), index);
        }
        let alle = &self.titel.alle;
        if let Some(s) = &self.titel.sortiert {
            return (alle.clone(), s.stelle);
        }
        if self.soloist_haengt_nach() {
            return (alle.clone(), alle.iter().position(|t| *t == self.now.title).unwrap_or(index));
        }
        // (eine lange fremde Playlist: so viel davon, wie die Box kennt)
        let mut namen = Vec::new();
        if alle.is_empty() && self.titel.playlist.is_none() && !self.shuffle {
            namen.clone_from(&self.titel.namen);
            if !namen.is_empty() && self.titel.gemischt {
                // (Soloist nennt inzwischen vielleicht mehr. Widerspricht er, ist es noch die gemischte Reihenfolge: Dann zählt nur, wie viele)
                let da = &self.now.tracks;
                namen.resize(namen.len().max(self.titel.gesamt.unwrap_or(0)).max(da.len()), String::new());
                if namen.iter().zip(da).all(|(a, b)| a.is_empty() || b.is_empty() || a == b) {
                    namen = crate::titel::ergaenzt(&namen, da);
                }
            }
        }
        let alle = if namen.is_empty() { alle } else { &namen };
        if self.titel.gemischt && !self.shuffle && !alle.is_empty() {
            // „Zufall“ ist wieder aus: das Album in seiner Reihenfolge
            return (alle.clone(), alle.iter().position(|t| *t == self.now.title).unwrap_or(index));
        }
        // (Spotify fehlt noch, und Soloist kennt alle: Das Gemerkte ist veraltet)
        let alle = if self.titel.unklar && self.now.tracks_ganz { &[][..] } else { alle };
        // (eine fremde, noch nicht bestätigt, und Soloist nennt etwas anderes: Was er spielt, gilt)
        if self.titel.unklar && !self.titel.gemischt && self.titel.playlist.as_ref().is_some_and(|p| !p.eigen) && !self.now.tracks.is_empty() {
            let kennungen: Vec<String> = self.titel.playlist.iter().flat_map(|p| p.lieder.iter().map(|l| l.kennung.clone())).collect();
            let mut l = crate::titel::Platz::liste(alle, &kennungen);
            crate::titel::einpflegen(&mut l, &self.now.plaetze());
            return (crate::titel::Platz::trennen(l).0, index);
        }
        (crate::titel::zeigen(&self.now.tracks, alle, self.titel.gemischt), index)
    }

    /// Eine Playlist hat sich geändert, und Spotifys Liste weiß es noch nicht (am Handy, oder keine Verbindung): Für
    /// dieses Abspielen gilt, was Soloist spielt. Das bleibt so, auch wenn er für einen Titel neu anfängt und dann erst
    /// wieder wenige nennt
    fn playlist_abgleichen(&mut self) {
        let (t, da) = (&mut self.titel, &self.now.tracks);
        // (beim Vorspulen kommt vieles durcheinander: Gelernt wird nur, wenn ein Lied wirklich läuft)
        if self.now.status != Status::Loading {
            t.namen_merken(&self.now.plaetze());
            t.namen_sichern(&self.config.cache_dir);
        } else if t.gesamt.is_some() && t.alle.is_empty() {
            // (eine lange fremde: Gälte ihre Liste schon unterwegs als ganze, käme sie danach nie auf die Karte)
            return;
        }
        if da.is_empty() || t.gemischt || t.sortiert.is_some() || !self.umzug.offen.is_empty() || crate::titel::playlist_id(&t.uri).is_none() {
            return;
        }
        let passt = da.iter().zip(&t.alle).all(|(a, b)| a == b || a.is_empty() || b.is_empty());
        let gleich = passt && da.len() == t.alle.len();
        if self.now.tracks_ganz {
            // (gleich viele, aber anders sortiert, und Spotify hat seine Liste bestätigt: Dann hängt Soloist nach)
            if !gleich && (t.unklar || t.soloist.is_some() || da.len() != t.alle.len()) {
                t.alle = if passt { crate::titel::ergaenzt(da, &t.alle) } else { da.clone() };
                t.soloist = Some(true);
            } else if gleich && (t.unklar || t.soloist.is_some()) {
                t.soloist = Some(true);
            }
        } else if gleich && t.unklar && t.soloist.is_none() && da.len() > crate::titel::ANFANGS_BEKANNT {
            // (das Gemerkte und Soloist sagen unabhängig dasselbe)
            t.soloist = Some(true);
        } else if passt && da.len() > t.alle.len() && !t.alle.is_empty() {
            t.alle = crate::titel::ergaenzt(da, &t.alle);
            t.soloist = Some(false);
        }
    }

    /// Eine lange fremde Playlist ist zu Ende: Woher die Namen kamen, für die Diagnose
    fn titel_melden(&mut self) {
        let q = std::mem::take(&mut self.titel.quellen);
        if self.titel.gesamt.is_some() && self.titel.playlist.is_none() && (q.soloist.is_some() || q.seite.is_some()) {
            diagnose::ereignis(diagnose::ereignis::Ereignis::TitelListe { soloist: q.soloist, seite: q.seite, widersprueche: q.widersprueche });
        }
    }

    fn stop_playing(&mut self) {
        self.save_progress(true);
        match self.current.as_ref().map(|c| c.engine) {
            Some(EngineKind::Spotify) => self.spotify.send(SpotifyCmd::Pause),
            Some(EngineKind::Mpv) => self.mpv.send(MpvCmd::Stop),
            None => {}
        }
        self.current = None;
        self.selbst = Some(Instant::now());
        self.titel_melden();
        self.titel.nachholen = None;
        self.now = NowPlaying::default();
        self.push_now();
    }

    /// Steuerung aus Home Assistant; Err sagt, warum es gerade nicht geht (nie ein falsches „geklappt“)
    async fn ha_control(&mut self, c: Control) -> Result<(), String> {
        let playing = matches!(self.now.status, Status::Playing | Status::Loading);
        let spotify_list = self.current.as_ref().is_some_and(|c| c.engine == EngineKind::Spotify && c.list);
        if matches!(c, Control::Play | Control::Next | Control::Previous | Control::Seek(_) | Control::Item(_)) && self.playtime_refuses() {
            return Err("Playback is blocked right now (listening time used up or quiet time)".into());
        }
        match c {
            Control::Play => match &self.current {
                Some(_) if playing => Ok(()),
                Some(_) => {
                    self.toggle_play();
                    Ok(())
                }
                None => {
                    // nichts geladen: weiter mit dem zuletzt Gehörten (wie „Weiterhören“)
                    let last = self
                        .state
                        .resume
                        .iter()
                        .filter(|(id, _)| self.media.item(id).is_some())
                        .max_by_key(|(_, r)| r.updated)
                        .map(|(id, _)| id.clone());
                    match last {
                        Some(id) => self.play_any(&id),
                        None => Err("Nothing is loaded to play - start something on the box first".into()),
                    }
                }
            },
            Control::Pause => {
                if self.current.is_some() && playing {
                    self.toggle_play();
                }
                Ok(())
            }
            Control::Stop => {
                self.stop_remote();
                Ok(())
            }
            Control::Next | Control::Previous if !spotify_list => Err("Next and previous only work with Spotify albums and playlists".into()),
            Control::Next => {
                self.blaettern(true);
                Ok(())
            }
            Control::Previous => {
                self.blaettern(false);
                Ok(())
            }
            Control::Volume(v) => {
                if self.sleep.as_ref().is_some_and(|s| s.fade_from.is_some()) || self.pt_fade.is_some() {
                    return Err("The box is fading out right now".into());
                }
                self.volume = v;
                self.muted = false;
                self.apply_volume().await;
                Ok(())
            }
            Control::Mute(on) => {
                self.set_muted(on).await;
                Ok(())
            }
            Control::Seek(ms) => match self.current.as_ref() {
                None => Err("Nothing plays".into()),
                Some(c) if c.live => Err("A live stream cannot be seeked".into()),
                Some(c) if c.engine == EngineKind::Spotify => {
                    let target = if self.now.duration_ms > 0 { ms.min(self.now.duration_ms.saturating_sub(1000)) } else { ms };
                    self.spotify.send(SpotifyCmd::Seek(target));
                    Ok(())
                }
                Some(_) => {
                    self.mpv.send(MpvCmd::SeekTo(ms));
                    Ok(())
                }
            },
            Control::Item(id) => self.play_any(&id),
        }
    }

    /// Einen Eintrag spielen, auch Podcasts und ARD-Sendungen (angefangene Folge, sonst die neueste)
    /// „Abspielen“ von der Eltern-App: Err sagt ehrlich, warum nichts läuft (statt „Läuft auf der Box“)
    fn play_from_parents(&mut self, id: &str) -> Result<(), String> {
        let Some(item) = self.media.item(id).cloned() else {
            return Err("Diesen Eintrag gibt es nicht mehr.".into());
        };
        if self.playtime.locked(chrono::Local::now().timestamp()) {
            return Err("Die Box ist gerade gesperrt (Spielzeit).".into());
        }
        if matches!(item.source, Source::Spotify { .. })
            && let Some(problem) = self.spotify_problem()
        {
            return Err(problem.replace('\n', " "));
        }
        if self.opens(&item) {
            self.play_any(id)
        } else {
            self.play_item(id, true, Screen::Home);
            Ok(())
        }
    }

    fn play_any(&mut self, id: &str) -> Result<(), String> {
        let Some(item) = self.media.item(id).cloned() else {
            return Err("Diesen Eintrag gibt es nicht mehr.".into());
        };
        if self.has_episodes(&item) {
            if let Some(r) = self.state.resume.get(id).cloned()
                && let Some(episode_id) = r.episode.clone()
                && !r.episode_url.is_empty()
            {
                let episode = Episode {
                    id: episode_id,
                    title: r.episode_title.clone(),
                    date: String::new(),
                    published: 0,
                    duration: r.duration_ms / 1000,
                    url: r.episode_url.clone(),
                    image: r.episode_image.clone(),
                    ..Episode::default()
                };
                self.play_episode(id, episode, item.title.clone(), Screen::Home);
                return Ok(());
            }
            if let Some(Some(show)) = self.shows.get(id).cloned()
                && let Some(newest) = self.newest_shown(id)
            {
                self.play_episode(id, newest, show.title.clone(), Screen::Home);
                return Ok(());
            }
            self.pending_play = Some(id.to_string());
            self.load_show(&item);
            return Ok(());
        }
        if matches!(item.source, Source::Spotify { .. })
            && let Some(problem) = self.spotify_problem()
        {
            return Err(problem.replace('\n', " "));
        }
        if self.is_album_tile(&item) {
            if !self.play_artist(&item) {
                if self.alben_unfertig.contains(id) && item.options.pick_neueste().is_none() {
                    return Err(alben::NOCH_NICHT_ALLE.replace('\n', " "));
                }
                self.pending_play = Some(id.to_string());
                self.load_show(&item);
            }
            return Ok(());
        }
        self.play_item(id, true, Screen::Home);
        Ok(())
    }

    /// Neue Medienliste oder Einstellungen von der Eltern-App
    async fn reload(&mut self) {
        let tab = self.categories().get(self.category).copied();
        let einfach = self.config.display.simple_view;
        let sortierte = self.kind_darf(self.config.search.sort_start);
        self.config.apply_parent_settings();
        self.satz_vorab();
        crate::led::anschluss_merken(&self.config.led_pin_file(), self.config.led.pin, self.config.simulate);
        let d = &self.config.display;
        if (&self.pictures.start, &self.pictures.wartung) != (&d.start_picture, &d.maintenance_picture) {
            (self.pictures.start, self.pictures.wartung) = (d.start_picture.clone(), d.maintenance_picture.clone());
            self.prepare_picture(Duration::ZERO);
        }
        self.push_look();
        self.push_output();
        self.mpv.send(MpvCmd::Loudness(self.config.volume.loudness.clone()));
        self.apply_volume().await;
        let laeuft = match MediaList::load(&self.config.media_file()) {
            Ok(media) => {
                // (läuft gerade etwas, das es nicht mehr gibt: Es spielt mit Namen und Bild weiter, bis etwas anderes kommt)
                let laeuft = self.current.as_ref().and_then(|c| self.media.item(&c.item)).filter(|i| media.item(&i.id).is_none()).cloned();
                let mut extra = std::mem::take(&mut self.media.extra);
                extra.retain(|i| media.item(&i.id).is_none() && laeuft.as_ref().is_none_or(|l| l.id != i.id));
                extra.extend(laeuft.clone());
                self.media = MediaList { extra, ..media };
                laeuft
            }
            Err(e) => {
                log::warn!("Medienliste: {e:#}");
                None
            }
        };
        diagnose::startseite::pruefen(&self.config);
        // Reiter, offene Liste und die Stelle darin bleiben, solange es sie noch gibt (auch das Kind selbst ändert
        // die Liste, wenn es in der Suche etwas holt)
        self.artist_tiles();
        // (ein Album eines Künstlers, der eben wegkam: ebenso)
        self.media.extra.extend(laeuft.filter(|l| self.media.item(&l.id).is_none()));
        self.category = tab.and_then(|t| self.categories().iter().position(|c| *c == t)).unwrap_or(0);
        self.build_home();
        self.push_categories();
        self.push_home(false);
        self.refresh_list();
        let umgestellt = einfach != self.config.display.simple_view;
        if umgestellt {
            self.push_now();
        }
        if umgestellt || self.screen == Screen::Resume {
            self.build_resume_page();
            self.push_resume();
        }
        self.search_reload();
        // (die Eltern haben das Sortieren eben übernommen: Es wackelt nichts mehr)
        if sortierte && !self.kind_darf(self.config.search.sort_start) {
            self.sort_end();
        }
        self.prefetch_covers();
        self.publish();
    }

    /// Die offene Albumliste nach einer Änderung der Bibliothek; ist nichts mehr darin, zurück
    fn refresh_list(&mut self) {
        let Some(old) = self.list.as_ref().map(|l| l.artist.clone()) else { return };
        let artist = if old.standalone {
            old.items.iter().all(|id| self.media.item(id).is_some()).then_some(old)
        } else {
            self.categories().into_iter().flat_map(|c| self.media.artists(c)).filter(|a| !a.standalone && a.name == old.name).max_by_key(|a| a.items.iter().filter(|i| old.items.contains(i)).count())
        };
        match artist {
            Some(artist) => {
                let entries = self.anhaengen(self.build_entries(&artist));
                self.list = Some(OpenList { artist, entries });
                self.push_list(false);
            }
            None => {
                self.list = None;
                if self.screen == Screen::List {
                    self.go(self.list_back);
                }
            }
        }
    }

    /// Zustand für die Eltern-App ablegen
    fn publish(&self) {
        let (album, track, cover) = match &self.current {
            Some(c) => {
                let item = self.media.item(&c.item);
                let title = item.map(|i| i.title.clone()).unwrap_or_else(|| c.show_title.clone());
                let cover = [
                    item.map(|i| i.cover.clone()).unwrap_or_default(),
                    item.map(|i| self.item_cover(i)).unwrap_or_default(),
                    c.episode.as_ref().map(|e| e.image.clone()).unwrap_or_default(),
                    self.now.cover.clone(),
                ]
                .into_iter()
                .find(|s| s.starts_with("https://") || s.starts_with("http://") || s.starts_with(covers::OWN))
                .unwrap_or_default();
                match &c.episode {
                    Some(e) => (if c.show_title.is_empty() { title } else { c.show_title.clone() }, e.title.clone(), cover),
                    None => (title, self.track_name(c), cover),
                }
            }
            None => Default::default(),
        };
        let (spotify, detail) = match &self.spotify_state {
            SpotifyState::Ready => ("ready", String::new()),
            SpotifyState::Starting => ("starting", String::new()),
            SpotifyState::NoKey => ("nokey", String::new()),
            SpotifyState::NotPaired => ("notpaired", String::new()),
            SpotifyState::OhneInternet => ("offline", String::new()),
            SpotifyState::Off => ("off", String::new()),
            SpotifyState::Broken(why) => ("broken", why.clone()),
        };
        let snapshot = Snapshot {
            box_name: self.config.device_name.clone(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            state: match (&self.current, self.now.status) {
                (None, _) => String::new(),
                (Some(_), Status::Playing) => "playing".into(),
                (Some(_), Status::Paused) => "paused".into(),
                (Some(_), Status::Loading) => "loading".into(),
                (Some(_), Status::Idle) => "idle".into(),
            },
            item: self.current.as_ref().map(|c| c.item.clone()).unwrap_or_default(),
            album,
            track,
            cover_file: self.covers.datei(&cover),
            cover,
            position_ms: self.position_now(),
            duration_ms: self.now.duration_ms,
            live: self.current.as_ref().is_some_and(|c| c.live),
            volume: self.volume,
            volume_max: self.volume_cap(),
            without_cover: self.media.items.iter().filter(|i| i.cover.is_empty() && !self.item_covers.contains_key(&i.id)).count(),
            muted: self.muted,
            sleep_left: self.sleep.as_ref().map(|s| s.until.saturating_duration_since(Instant::now()).as_secs().max(1)).unwrap_or(0),
            spotify: spotify.into(),
            spotify_detail: detail,
            ssid: self.settings.net.ssid.clone(),
            ip: self.settings.net.ip.clone(),
            headphones: self.settings.bt.paired.iter().find(|d| d.connected).map(|d| d.name.clone()).unwrap_or_default(),
            headphones_battery: self.settings.bt.paired.iter().find(|d| d.connected).and_then(|d| d.battery),
            source: self
                .current
                .as_ref()
                .and_then(|c| self.media.item(&c.item))
                .map(|i| match i.source {
                    Source::Spotify { .. } => "spotify",
                    Source::Podcast { .. } => "podcast",
                    Source::Ard { .. } => "ard",
                    Source::Radio { .. } => "radio",
                })
                .unwrap_or_default()
                .to_string(),
            artist: self.current.as_ref().and_then(|c| self.media.item(&c.item)).map(|i| i.artist.clone()).unwrap_or_default(),
            display_on: self.display_on,
            setup: self.wizard.step_name(),
            items: self.media.items.len(),
            playtime: self.playtime.status(&chrono::Local::now()),
            diagnose_gefragt: self.config.diagnose.gefragt,
        };
        if let Ok(mut s) = self.shared.write() {
            *s = snapshot;
        }
    }

    /// Der Satz für ein Kind, das gerade etwas von Spotify abspielen wollte
    fn spotify_absage(&self) -> Option<String> {
        let text = self.spotify_problem()?;
        let grund = match &self.spotify_state {
            SpotifyState::Starting | SpotifyState::OhneInternet => AbsageGrund::SpotifyStartet,
            SpotifyState::NotPaired => AbsageGrund::KeinKonto,
            SpotifyState::Off | SpotifyState::NoKey => AbsageGrund::NichtEingerichtet,
            SpotifyState::Ready | SpotifyState::Broken(_) => AbsageGrund::SpotifyGehtNicht,
        };
        diagnose::absage(AbsageWo::Abspielen, grund);
        Some(text)
    }

    /// Ein Kind wollte etwas abspielen, und die Spielzeit ist um
    fn spielzeit_absage(&self) -> bool {
        let um = self.playtime_refuses();
        if um {
            diagnose::absage(AbsageWo::Abspielen, AbsageGrund::Spielzeit);
        }
        um
    }

    fn spotify_problem(&self) -> Option<String> {
        match &self.spotify_state {
            SpotifyState::Ready => None,
            SpotifyState::Off => Some("Spotify ist ausgeschaltet.".to_string()),
            SpotifyState::NoKey => Some("Spotify ist noch nicht eingerichtet.\nDas machen die Eltern.".to_string()),
            SpotifyState::NotPaired => Some(format!(
                "Spotify ist mit keinem Konto verbunden.\nEltern: in der Spotify-App das Gerät „{}“ wählen.",
                self.config.device_name
            )),
            // (fehlt das Internet wirklich noch, sagt `netz` das statt dieses Satzes)
            SpotifyState::Starting | SpotifyState::OhneInternet => Some(STARTET_NOCH.to_string()),
            SpotifyState::Broken(why) => {
                log::warn!("Spotify geht nicht: {why}");
                Some("Spotify geht gerade nicht.".to_string())
            }
        }
    }

    /// Alle Titel des Albums für die Titelliste: gemerkt, sonst einmal bei Spotify gefragt
    fn titel_holen(&mut self, uri: &str, gemischt: bool) {
        use crate::titel::{self, Titel};
        self.titel_melden();
        self.titel = Titel { uri: uri.to_string(), gemischt, ..Titel::default() };
        self.umzug.danach = None;
        if let Some(id) = titel::playlist_id(uri) {
            return self.playlist_holen(uri, id);
        }
        let Some(id) = titel::album_id(uri).map(str::to_string) else {
            self.titel.unklar = !self.config.simulate;
            return;
        };
        if let Some(alle) = titel::gemerkt(&self.config.cache_dir, &id) {
            self.titel.alle = alle;
            return;
        }
        let keys = crate::spotify_search::load(&self.config.spotify.search_file);
        if keys.is_none() && self.config.simulate {
            return;
        }
        self.titel.laedt = true;
        let (http, cache, tx, uri) = (self.http.clone(), self.config.cache_dir.clone(), self.internal.clone(), uri.to_string());
        tokio::spawn(async move {
            let alle = titel::holen(&http, keys.as_ref(), &cache, &id).await.unwrap_or_else(|e| {
                log::warn!("Titel des Albums: {}", e.text());
                Vec::new()
            });
            let _ = tx.send(Internal::TitelGeladen { uri, alle });
        });
    }

    /// Die ganze Liste kam nicht: weiter versuchen, solange dieses Album oder diese Playlist läuft
    fn titel_nachholen(&mut self) {
        use crate::titel::{self, Nachholen};
        if self.current.is_none() || self.titel.nachholen.is_some() {
            return;
        }
        let (http, cache, tx, uri) = (self.http.clone(), self.config.cache_dir.clone(), self.internal.clone(), self.titel.uri.clone());
        let (suche, leer) = (self.suche.clone(), self.titel.alle.is_empty() && !self.config.simulate);
        let aufgabe = tokio::spawn(async move {
            if let Some(id) = titel::playlist_id(&uri) {
                // (was zuerst da ist: die öffentliche Seite, oder der Hintergrund hat die eigene zu Ende gelesen)
                let seite = async { if leer { titel::playlist_nachholen(&http, &cache, id).await } else { None } };
                let p = tokio::select! {
                    Some(p) = seite => Some(p),
                    Some(p) = suche.playlist_abwarten(id) => Some(p),
                    else => None,
                };
                if p.is_some() || titel::playlist_anzahl(&cache, id).is_some() {
                    let _ = tx.send(Internal::PlaylistGeladen { uri, playlist: p });
                }
            } else if let Some(id) = titel::album_id(&uri)
                && let Some(alle) = titel::album_nachholen(&http, &cache, id).await
            {
                let _ = tx.send(Internal::TitelGeladen { uri, alle });
            }
        });
        self.titel.nachholen = Some(Nachholen(aufgabe.abort_handle()));
    }

    /// Spielt einen Eintrag (Album, Playlist, Sender). `resume`: an der gemerkten Stelle weiter
    fn play_item(&mut self, id: &str, resume: bool, from: Screen) {
        let Some(item) = self.media.item(id).cloned() else { return diagnose::absage(AbsageWo::Abspielen, AbsageGrund::GingNicht) };
        self.diag_tippen(&item.id);
        if self.laeuft_schon(|c| c.item == item.id && c.episode.is_none(), from) || self.spielzeit_absage() {
            return;
        }
        match &item.source {
            Source::Spotify { uri } => {
                if let Some(text) = self.spotify_absage() {
                    return self.netz_fragen(netz::Dann::Satz(text));
                }
                if item.source.search_term().is_some() {
                    diagnose::absage(AbsageWo::Abspielen, AbsageGrund::NichtEingerichtet);
                    self.popup("Die Spotify-Suche ist nicht eingerichtet.\nDas machen die Eltern.");
                    return;
                }
                self.save_progress(true);
                self.mpv.send(MpvCmd::Stop);
                let list = uri.starts_with("spotify:album:") || uri.starts_with("spotify:playlist:");
                let r = if resume { self.state.resume.get(&item.id).cloned().unwrap_or_default() } else { Resume::default() };
                // (in zufälliger Reihenfolge gibt es keine Stelle, an der es weitergeht)
                let shuffle = list && item.options.shuffle;
                self.shuffle = shuffle;
                let (track, position_ms) = if shuffle { (0, 0) } else { (if list { r.track } else { 0 }, r.position_ms) };
                self.titel_holen(uri, shuffle);
                // (beim Weiterhören zählt die Stelle)
                self.titel.anfang = (!shuffle && position_ms == 0).then(|| (track as usize, Instant::now()));
                self.spotify.send(if list && !shuffle && position_ms > 0 && !r.lied.is_empty() {
                    SpotifyCmd::Weiter { uri: uri.clone(), track, position_ms, lied: crate::titel::Platz { name: r.lied, kennung: r.kennung } }
                } else {
                    SpotifyCmd::Play { uri: uri.clone(), track, position_ms, shuffle }
                });
                self.begin(Current { item: item.id.clone(), engine: EngineKind::Spotify, episode: None, show_title: String::new(), live: false, list }, from);
            }
            Source::Radio { stream } => {
                self.save_progress(true);
                self.pause_spotify_if_current();
                self.mpv.send(MpvCmd::Play { url: stream.clone(), title: item.title.clone(), subtitle: String::new(), start_ms: 0, live: true });
                self.begin(Current { item: item.id.clone(), engine: EngineKind::Mpv, episode: None, show_title: String::new(), live: true, list: false }, from);
            }
            Source::Podcast { .. } | Source::Ard { .. } => {}
        }
    }

    fn play_episode(&mut self, item_id: &str, episode: Episode, show_title: String, from: Screen) {
        self.diag_tippen(item_id);
        if self.laeuft_schon(|c| c.item == item_id && c.episode.as_ref().is_some_and(|e| e.id == episode.id), from) || self.spielzeit_absage() {
            return;
        }
        let spotify = episode.url.starts_with("spotify:");
        if spotify && let Some(text) = self.spotify_absage() {
            return self.netz_fragen(netz::Dann::Satz(text));
        }
        self.save_progress(true);
        // eine angefangene Folge läuft weiter
        let start_ms = self.episode_start_with(item_id, &episode.id, from == Screen::Resume);
        if spotify {
            self.mpv.send(MpvCmd::Stop);
            self.shuffle = false;
            self.spotify.send(SpotifyCmd::Play { uri: episode.url.clone(), track: 0, position_ms: start_ms, shuffle: false });
            let current = Current { item: item_id.to_string(), engine: EngineKind::Spotify, episode: Some(episode), show_title, live: false, list: false };
            return self.begin(current, from);
        }
        self.pause_spotify_if_current();
        // (liegt sie auf der Karte, spielt die Datei – mit und ohne Internet)
        let url = self.suche.offline.datei(&episode.url).map_or_else(|| episode.url.clone(), |p| p.to_string_lossy().into_owned());
        self.mpv.send(MpvCmd::Play { url, title: episode.title.clone(), subtitle: show_title.clone(), start_ms, live: false });
        self.begin(
            Current { item: item_id.to_string(), engine: EngineKind::Mpv, episode: Some(episode), show_title, live: false, list: false },
            from,
        );
    }

    /// Diagnose: die Art des Eintrags (nie der Inhalt)
    fn diag_quelle(&self, item: &str) -> Option<diagnose::ereignis::Quelle> {
        self.media.item(item).map(|i| diagnose::quelle_von(&i.source))
    }

    /// Diagnose: dieselbe Kachel dreimal in 20 s
    fn diag_tippen(&mut self, item: &str) {
        crate::startzeiten::tipp();
        let n = match &self.diag_tipp {
            Some((id, seit, n)) if id == item && seit.elapsed() < Duration::from_secs(20) => n + 1,
            _ => 1,
        };
        let seit = if n == 1 { Instant::now() } else { self.diag_tipp.as_ref().map(|t| t.1).unwrap_or_else(Instant::now) };
        self.diag_tipp = Some((item.to_string(), seit, n));
        if n == 3
            && let Some(quelle) = self.diag_quelle(item)
        {
            diagnose::ereignis(diagnose::ereignis::Ereignis::MehrfachGetippt { quelle });
        }
    }

    fn pause_spotify_if_current(&mut self) {
        if self.current.as_ref().is_some_and(|c| c.engine == EngineKind::Spotify) {
            self.spotify.send(SpotifyCmd::Pause);
        }
    }

    fn begin(&mut self, current: Current, from: Screen) {
        self.bt_bald();
        if let Some(quelle) = self.diag_quelle(&current.item) {
            diagnose::ereignis(diagnose::ereignis::Ereignis::WiedergabeAngefordert { quelle });
        }
        if let Some((title, artist)) = self.history_names(&current) {
            self.history.started(&today(), &current.item, &title, &artist);
        }
        self.speech_leaves_music();
        self.current = Some(current);
        (self.selbst, self.stelle_davor) = (Some(Instant::now()), None);
        self.now = NowPlaying { status: Status::Loading, ..NowPlaying::default() };
        self.now_at = Instant::now();
        self.last_save = Instant::now();
        (self.beginnt, self.von_hand, self.am_schluss) = (Some(Instant::now()), false, None);
        self.push_now();
        self.player_back = from;
        self.go(Screen::Player);
        if self.von_der_karte() {
            self.netz_egal();
        } else {
            self.netz_fragen(netz::Dann::Start);
        }
    }

    fn seek_by(&mut self, secs: i64) {
        let Some(current) = &self.current else { return };
        if current.live {
            return;
        }
        let secs = secs.signum() * SEEK_SECONDS;
        match current.engine {
            EngineKind::Mpv => self.mpv.send(MpvCmd::SeekBy(secs * 1000)),
            EngineKind::Spotify => {
                let mut target = self.position_now().saturating_add_signed(secs * 1000);
                if self.now.duration_ms > 0 {
                    target = target.min(self.now.duration_ms.saturating_sub(1000));
                }
                self.spotify.send(SpotifyCmd::Seek(target));
            }
        }
    }

    /// Gerade erst angetippt, und zu hören ist noch nichts. Dauert es zu lange, lässt es sich wieder anhalten.
    fn beginnt_noch(&self) -> bool {
        self.now.status == Status::Loading && self.beginnt.is_some_and(|t| t.elapsed() < GEDULD)
    }

    /// Dieser Eintrag läuft schon (oder ist angehalten): nur den Player zeigen. Das geht auch im Nachlauf der
    /// Spielzeit; hinter dem Sperrbildschirm öffnet sich nichts. Ergebnis: Es ist nichts mehr zu tun
    fn laeuft_schon(&mut self, dieser: impl Fn(&Current) -> bool, from: Screen) -> bool {
        if self.now.status == Status::Idle || !self.current.as_ref().is_some_and(dieser) {
            return false;
        }
        if !self.playtime.locked(chrono::Local::now().timestamp()) {
            self.player_back = from;
            self.go(Screen::Player);
        }
        true
    }

    /// Der letzte Wunsch ging bei einem Neustart von Soloist verloren, und seitdem läuft nichts
    fn neu_beginnen(&self) -> bool {
        self.now.nicht_geschafft && self.now.status == Status::Idle
    }

    fn toggle_play(&mut self) {
        let Some(current) = self.current.clone() else { return };
        let playing = matches!(self.now.status, Status::Playing | Status::Loading);
        self.beginnt = None;
        if !playing && self.spielzeit_absage() {
            return;
        }
        self.von_hand = playing;
        self.speech_leaves_music();
        if !playing {
            self.bt_bald();
        }
        if playing {
            diagnose::start_abgebrochen();
        } else if self.now.status == Status::Paused
            && let Some(quelle) = self.diag_quelle(&current.item)
        {
            // (auch wer weiterhört, wartet auf den Ton)
            diagnose::ereignis(diagnose::ereignis::Ereignis::WiedergabeAngefordert { quelle });
        }
        match (current.engine, playing) {
            (EngineKind::Spotify, true) => self.spotify.send(SpotifyCmd::Pause),
            (EngineKind::Spotify, false) if self.now.status == Status::Idle && current.episode.is_some() => {
                if let Some(e) = current.episode {
                    self.play_episode(&current.item, e, current.show_title, self.player_back);
                }
            }
            (EngineKind::Spotify, false) if self.neu_beginnen() => {
                self.current = None;
                self.play_item(&current.item, false, self.player_back);
            }
            (EngineKind::Spotify, false) => self.spotify.send(SpotifyCmd::Resume),
            (EngineKind::Mpv, true) => self.mpv.send(MpvCmd::Pause),
            (EngineKind::Mpv, false) if self.now.status == Status::Idle => {
                // Zu Ende gespielt oder abgebrochen: von vorn
                match current.episode {
                    Some(e) => self.play_episode(&current.item, e, current.show_title, self.player_back),
                    None => {
                        self.current = None;
                        self.play_item(&current.item, false, self.player_back);
                    }
                }
            }
            (EngineKind::Mpv, false) => self.mpv.send(MpvCmd::Resume),
        }
        if playing {
            self.save_progress(true);
        }
    }

    // ---------- Meldungen der Abspieler ----------

    fn on_event(&mut self, ev: EngineEvent) {
        match ev {
            EngineEvent::Spotify(s) => {
                log::info!("Spotify: {s:?}");
                diagnose::spotify_zustand(&s);
                self.spotify_state = s;
                self.publish();
            }
            EngineEvent::Now(kind, now) => {
                if kind == EngineKind::Spotify && self.vom_handy(&now) {
                    return;
                }
                let mut now = now;
                if kind == EngineKind::Spotify && now.track_index.is_none() {
                    now.track_index = self.nummer_von(&now.title, now.noch);
                }
                if let Some(an) = now.zufall {
                    self.zufall_vom_handy(an);
                }
                if self.current.as_ref().is_some_and(|c| c.engine == kind) {
                    if self.nach_sortieren(&now) {
                        return;
                    }
                    let was_playing = self.now.status == Status::Playing;
                    let track_changed = self.now.track_index != now.track_index;
                    let next_track = self.now.track_index.is_some() && now.track_index.is_some() && track_changed;
                    if was_playing != (now.status == Status::Playing) {
                        let quelle = self.current.as_ref().and_then(|c| self.diag_quelle(&c.item));
                        diagnose::wiedergabe_status(now.status == Status::Playing, quelle);
                        if now.status == Status::Playing {
                            crate::startzeiten::spielt(quelle);
                        }
                        if now.status == Status::Playing && !self.config.simulate {
                            crate::starts::ton(if kind == EngineKind::Spotify { "Spotify" } else { "mpv" });
                        }
                    }
                    let stops = was_playing && now.status != Status::Playing;
                    if stops {
                        // mit der letzten Stelle sichern: danach kann sie weg sein (Idle, z. B. nach einem Absturz von mpv)
                        self.save_progress(true);
                        // (Soloist meldet kein Ende: Ohne diesen Vermerk sähe ein ausgehörtes Album wie ein Abbruch aus)
                        if now.status != Status::Loading && self.spotify_ausgehoert() {
                            diagnose::bedient(Grund::Ende);
                        }
                        if kind == EngineKind::Spotify {
                            use diagnose::ereignis::{Ereignis, SoloistStatus};
                            let status = match now.status {
                                Status::Loading => SoloistStatus::Puffert,
                                Status::Paused => SoloistStatus::Angehalten,
                                Status::Idle | Status::Playing => SoloistStatus::Aus,
                            };
                            let am_ende = self.now.duration_ms > 0 && self.position_now() + 5_000 >= self.now.duration_ms;
                            diagnose::ereignis(Ereignis::SoloistStopp { status, letzter_titel: self.letzter_titel(), am_ende });
                            let schluss = am_ende && self.position_now() + AUSGEHOERT_MS >= self.now.duration_ms && self.letzter_bei_soloist();
                            self.am_schluss = (now.status == Status::Loading && schluss).then(Instant::now);
                        }
                    }
                    let (nicht_da, nicht_geschafft) = (now.nicht_da, now.nicht_geschafft);
                    // (eine fremde: Soloist nannte bisher genau unsere Liste und jetzt eine andere. Dann hat sie sich beim Hören
                    // geändert, und er hängt nicht nach)
                    let t = &self.titel;
                    let fremd = t.playlist.as_ref().is_some_and(|p| !p.eigen) && !t.gemischt && !self.shuffle;
                    if fremd && self.now.tracks_ganz && now.tracks_ganz && self.now.tracks == t.alle && now.tracks != t.alle {
                        self.titel.soloist = Some(true);
                    }
                    self.now = now;
                    self.now_at = Instant::now();
                    self.playlist_abgleichen();
                    self.anfang_pruefen();
                    if self.now.status == Status::Playing && (!was_playing || track_changed) {
                        self.abspieler_nachsehen();
                    }
                    if track_changed {
                        self.stelle_behalten();
                    }
                    if stops && self.now.status == Status::Paused || track_changed {
                        self.save_progress(true);
                    }
                    if self.now.status != Status::Loading {
                        self.am_schluss = None;
                    }
                    if self.now.status == Status::Playing {
                        self.last_playing = Instant::now();
                        self.netz_spielt();
                        self.beginnt = None;
                    }
                    self.push_now();
                    if nicht_da {
                        self.lied_nicht_mehr_da();
                    }
                    if nicht_geschafft {
                        self.hinweis(reihe::NICHT_GESCHAFFT);
                    }
                    // Nachlauf „Titel zu Ende“: der nächste Titel beginnt, jetzt ist Schluss
                    if next_track && self.playtime.track_ended(false).is_some() {
                        self.stop_remote();
                    }
                }
            }
            EngineEvent::Ended(kind) => {
                if let Some(c) = self.current.clone().filter(|c| c.engine == kind) {
                    diagnose::bedient(Grund::Ende);
                    self.playtime.track_ended(true);
                    // Zu Ende gehört: beim nächsten Mal von vorn
                    self.state.resume.remove(&c.item);
                    if let Some(e) = &c.episode {
                        self.mark_episode(&c.item, &e.id, 0, self.now.duration_ms, true);
                    }
                    self.save_state();
                    self.now.status = Status::Idle;
                    self.push_now();
                    if self.screen == Screen::List {
                        self.push_list(false);
                    }
                }
            }
            EngineEvent::Error(kind, text) => {
                log::warn!("{kind:?}: {text}");
                let quelle = self.current.as_ref().filter(|c| c.engine == kind).and_then(|c| self.diag_quelle(&c.item));
                diagnose::wiedergabe_fehler(kind, quelle, &text);
                if self.current.as_ref().is_some_and(|c| c.engine == kind) && matches!(self.now.status, Status::Loading | Status::Idle) {
                    let what = if kind == EngineKind::Spotify { "Spotify" } else { "Das" };
                    diagnose::absage(AbsageWo::Abspielen, AbsageGrund::GingNicht);
                    let satz = format!("{what} lässt sich gerade nicht abspielen.");
                    if self.von_der_karte() { self.popup(&satz) } else { self.netz_fragen(netz::Dann::Satz(satz)) }
                    self.now.status = Status::Idle;
                    self.push_now();
                }
            }
        }
    }

    fn on_internal(&mut self, msg: Internal) {
        match msg {
            // (kommen in der Hauptschleife zu on_settings bzw. setup_update_result)
            Internal::Settings(_) | Internal::Search(_) | Internal::Update(_) | Internal::UpdateEnded(_) | Internal::Ausgang(_) | Internal::StummeAbspieler(_) => {}
            Internal::Spoken => self.spoken(),
            Internal::HintShown { startet } => {
                self.hinweis_satz(startet);
            }
            Internal::ShowLoaded { item, result } => {
                match result {
                    Ok(show) => {
                        if !show.image.is_empty() && !self.item_covers.contains_key(&item) {
                            self.item_covers.insert(item.clone(), show.image.clone());
                            self.push_home(false);
                        }
                        let first = item.clone();
                        let title = show.title.clone();
                        // (Bilder der Folgen schon jetzt nebenbei auf die Karte, nicht erst beim Öffnen der Liste)
                        self.covers.vorrat(show.episodes.iter().map(|e| e.image.as_str()));
                        self.shows.insert(item.clone(), Some(show));
                        self.show_seen(&item);
                        self.push_home(false);
                        let newest = self.newest_shown(&first);
                        if self.pending_play.as_deref() == Some(item.as_str()) {
                            self.pending_play = None;
                            if let Some(e) = newest {
                                self.play_episode(&item, e, title, Screen::Home);
                            }
                        }
                    }
                    Err(e) => {
                        log::warn!("Folgen von {item}: {e}");
                        if self.pending_play.as_deref() == Some(item.as_str()) {
                            self.pending_play = None;
                        }
                        if !matches!(self.shows.get(&item), Some(Some(_))) {
                            self.shows.insert(item.clone(), None);
                        }
                    }
                }
                self.list_arrived(&item);
            }
            Internal::AlbumsLoaded { item, result } => self.albums_loaded(&item, result),
            Internal::TitelGeladen { uri, alle } => {
                if self.titel.uri == uri {
                    self.titel.unklar = alle.is_empty() && !self.config.simulate;
                    (self.titel.laedt, self.titel.alle) = (false, alle);
                    if self.titel.unklar {
                        self.titel_nachholen();
                    }
                    self.push_now();
                }
            }
            Internal::Netz { nr, dann, da } => self.netz_antwort(nr, dann, da),
            Internal::SatzDa(text) => self.satz_ist_da(text),
            Internal::PlaylistGeladen { uri, playlist } => self.playlist_geladen(&uri, playlist),
            Internal::Umsortiert(r) => self.umsortiert(r),
            Internal::CoverUrl { item, url } => {
                self.item_covers.insert(item, url);
                self.push_home(false);
            }
        }
    }

    /// Folgen oder Alben eines Eintrags sind da (oder nicht zu haben): die offene Liste auffrischen
    fn list_arrived(&mut self, item: &str) {
        let Some(artist) = self.list.as_ref().map(|l| l.artist.clone()).filter(|a| a.items.iter().any(|i| i == item)) else { return };
        self.liste_waechst |= artist.items.iter().any(|id| self.alben_unfertig.contains(id));
        let entries = self.anhaengen(self.build_entries(&artist));
        let empty = entries.is_empty();
        let was_empty = self.list.as_mut().is_some_and(|l| std::mem::replace(&mut l.entries, entries).is_empty());
        self.push_list(was_empty);
        let failed = empty && artist.items.iter().filter_map(|id| self.media.item(id)).all(|i| !self.opens(i) || self.list_loaded(i));
        if failed && self.screen == Screen::List {
            self.go(self.list_back);
            let what = if self.media.item(item).is_some_and(|i| crate::kuenstler::Woher::von(&i.source).is_some()) { "Alben" } else { "Folgen" };
            // geladen, aber leer (keine Folgen oder alle ausgeblendet) ist kein WLAN-Problem
            let geladen = artist.items.iter().any(|id| matches!(self.shows.get(id), Some(Some(_))) || matches!(self.artist_albums.get(id), Some(Some(_))));
            let spotify = self.media.item(item).is_some_and(|i| matches!(i.source, Source::Spotify { .. }));
            let was = if self.media.item(item).is_some_and(|i| i.source.search_term().is_some()) {
                SpotifyWas::Suche
            } else if what == "Alben" {
                SpotifyWas::KuenstlerAlben
            } else {
                SpotifyWas::Sonstiges
            };
            let grund = if self.alben_unfertig.contains(item) {
                AbsageGrund::NochNichtDa
            } else if geladen {
                AbsageGrund::Leer
            } else if spotify && crate::spotify_api::gesperrt(crate::spotify_api::bereich(was)).is_some() {
                crate::spotify_anfragen::abgewiesen();
                AbsageGrund::SpotifyPause
            } else {
                AbsageGrund::GingNicht
            };
            diagnose::absage(if what == "Alben" { AbsageWo::Alben } else { AbsageWo::Folgen }, grund);
            let text = match grund {
                AbsageGrund::NochNichtDa => alben::NOCH_NICHT_ALLE.to_string(),
                AbsageGrund::Leer => format!("Hier gibt es gerade keine {what}."),
                AbsageGrund::SpotifyPause => "Spotify macht gerade Pause.\nVersuch es später noch einmal.".to_string(),
                _ => format!("Die {what} lassen sich gerade nicht laden.\nIst die Box mit dem WLAN verbunden?"),
            };
            // (nur wenn es gar nicht ging: An einer leeren Liste ist das Internet nicht schuld)
            if grund == AbsageGrund::GingNicht { self.netz_fragen(netz::Dann::Satz(text)) } else { self.popup(&text) }
        }
    }

    /// Die Titel aller Alben der Bibliothek nebenbei holen (nicht gleich beim Einschalten, da hat die Box genug zu tun)
    fn titel_vorrat(&self) {
        if self.config.simulate {
            return;
        }
        let ids: Vec<String> = self
            .media
            .items
            .iter()
            .filter_map(|i| match &i.source {
                Source::Spotify { uri } => crate::titel::album_id(uri).map(str::to_string),
                _ => None,
            })
            .collect();
        let playlists: Vec<String> = self
            .media
            .items
            .iter()
            .filter_map(|i| match &i.source {
                Source::Spotify { uri } => crate::titel::playlist_id(uri).map(str::to_string),
                _ => None,
            })
            .collect();
        let (http, cache, suche) = (self.http.clone(), self.config.cache_dir.clone(), self.suche.clone());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(120)).await;
            for id in playlists {
                let frisch = crate::titel::lange_playlist(&cache, &id).is_some_and(|l| l.frisch(crate::state::now_secs()));
                if !frisch && crate::titel::playlist_gemerkt(&cache, &id).is_none() {
                    // (nebenbei: nur solange das Budget reicht, sonst holt sie das erste Antippen)
                    let holen = async {
                        if crate::spotify_anfragen::frei() {
                            suche.playlist_titel(&id, None).await;
                        }
                    };
                    crate::spotify_anfragen::fuer(crate::diagnose::ereignis::SpotifyVon::Vorrat, holen).await;
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
            crate::titel::vorrat(&http, &cache, ids).await;
        });
    }

    /// Einträge ohne eigenes Cover: Bild des Podcasts bzw. Cover von Spotify holen (eins nach dem anderen)
    fn prefetch_covers(&self) {
        let todo: Vec<MediaItem> = self.media.items.iter().filter(|i| i.cover.is_empty()).cloned().collect();
        if todo.is_empty() {
            return;
        }
        let (http, cache, tx, simulate) = (self.http.clone(), self.config.cache_dir.clone(), self.internal.clone(), self.config.simulate);
        let keys = crate::spotify_search::load(&self.config.spotify.search_file);
        tokio::spawn(async move {
            for item in todo {
                // Podcast bei Spotify: Das Bild kommt wie bei Alben ohne die Schnittstelle. Nach neuen Folgen (Punkt an der
                // Kachel) sieht die Box nur im Budget nach, und nur, wenn sie die Sendung kennt: Das ist meist eine Anfrage
                if let (Some(id), Some(keys)) = (item.source.show_id(), &keys)
                    && episodes::spotify_bekannt(id, &cache)
                {
                    let holen = async { if crate::spotify_anfragen::frei() { Some(episodes::load_spotify(&http, keys, id, &cache).await) } else { None } };
                    if let Some(result) = crate::spotify_anfragen::fuer(crate::diagnose::ereignis::SpotifyVon::Vorrat, holen).await {
                        let _ = tx.send(Internal::ShowLoaded { item: item.id.clone(), result: result.map_err(|e| format!("{e:#}")) });
                    }
                }
                match &item.source {
                    _ if item.source.search_term().is_some() => {}
                    Source::Podcast { feed } => {
                        let result = episodes::load_podcast(&http, feed, &cache).await;
                        let _ = tx.send(Internal::ShowLoaded { item: item.id.clone(), result: result.map_err(|e| format!("{e:#}")) });
                    }
                    Source::Ard { show } => {
                        let result = episodes::load_ard(&http, show, &cache).await;
                        let _ = tx.send(Internal::ShowLoaded { item: item.id.clone(), result: result.map_err(|e| format!("{e:#}")) });
                    }
                    Source::Spotify { uri } if !simulate => match covers::spotify_cover(&http, uri).await {
                        Ok(url) => {
                            let _ = tx.send(Internal::CoverUrl { item: item.id.clone(), url });
                        }
                        Err(e) => log::info!("Spotify-Cover für {}: {e:#}", item.id),
                    },
                    _ => {}
                }
            }
        });
    }

    // ---------- Merken ----------

    /// Der letzte Titel des Albums, der Playlist oder die Spotify-Folge ist bis zum Schluss gespielt
    fn spotify_ausgehoert(&self) -> bool {
        let spotify = self.current.as_ref().is_some_and(|c| c.engine == EngineKind::Spotify);
        // (ist nicht sicher, wie viele Titel es sind, kann nach dem vierten noch etwas kommen: Hat jemand angehalten, bleibt
        // die Stelle; hält das Album selbst an, ist es zu Ende)
        spotify && self.letzter_titel() && !(self.von_hand && self.gesamtzahl_unklar()) && self.now.duration_ms > 0 && self.position_now() + AUSGEHOERT_MS >= self.now.duration_ms
    }

    /// Nach diesem Titel hat Soloist nichts mehr (umsortiert kann in der neuen Reihenfolge trotzdem noch etwas kommen)
    fn letzter_bei_soloist(&self) -> bool {
        self.letzter_titel() || self.titel.sortiert.is_some() && self.letzter_der_alten()
    }

    /// Soloist meldet nach dem letzten Titel „lädt“ und danach vielleicht nichts mehr: Der Player zeigte es sonst weiter
    /// an, und der nächste Tipp auf „Abspielen“ hielte an, statt zu spielen
    fn schluss_pruefen(&mut self) {
        if self.am_schluss.is_some_and(|t| t.elapsed() >= SCHLUSS) {
            let now = NowPlaying { status: Status::Idle, ..self.now.clone() };
            self.on_event(EngineEvent::Now(EngineKind::Spotify, now));
            self.am_schluss = None;
        }
    }

    fn letzter_titel(&self) -> bool {
        // (Soloist kennt anfangs nur die nächsten Titel: Ist die ganze Liste des Albums da, zählt sie)
        // (`namen` nur bei einer langen fremden: Kennt die Box die ganze Liste, sind sie veraltet)
        let lang = if self.titel.playlist.is_none() { self.titel.gesamt.unwrap_or(0).max(if self.titel.alle.is_empty() { self.titel.namen.len() } else { 0 }) } else { 0 };
        let anzahl = self.now.tracks.len().max(self.titel.alle.len()).max(lang);
        let liste = self.current.as_ref().is_some_and(|c| c.list);
        if let Some(s) = self.titel.sortiert.as_ref().filter(|_| liste) {
            return s.stelle + 1 == self.titel.alle.len();
        }
        // (ohne Nummer: Soloist nennt kein weiteres Lied mehr)
        !liste || !self.titel.laedt && self.now.track_index.map_or(self.now.noch == Some(0), |i| i as usize + 1 == anzahl)
    }

    fn save_progress(&mut self, write: bool) {
        let Some(c) = &self.current else { return };
        // (ohne Eintrag: vom Handy, „Weiterhören“ bleibt unberührt)
        if c.live || c.item.is_empty() || !matches!(self.now.status, Status::Playing | Status::Paused) {
            return;
        }
        if self.spotify_ausgehoert() {
            // Zu Ende gehört: beim nächsten Mal von vorn (wie EngineEvent::Ended bei mpv)
            let (item, folge) = (c.item.clone(), c.episode.as_ref().map(|e| e.id.clone()));
            self.state.resume.remove(&item);
            if let Some(id) = folge {
                self.mark_episode(&item, &id, 0, self.now.duration_ms, true);
            }
            if write {
                self.save_state();
            }
            return;
        }
        // (ohne sichere Nummer bleibt die Stelle von vorher; sonst begänne „Weiterhören“ mit einem anderen Lied)
        if c.engine == EngineKind::Spotify && c.list && self.now.track_index.is_none() && !self.shuffle && self.titel.sortiert.is_none() {
            return;
        }
        let episode = c.episode.clone();
        // (bei Zufall gibt es keine Stelle, an der es weitergeht)
        let mixed = self.shuffle && c.engine == EngineKind::Spotify;
        // (die Nummer allein bringt ein anderes Lied, sobald sich die Playlist ändert)
        let lied = if c.engine == EngineKind::Spotify && c.list && !mixed { self.now.title.clone() } else { String::new() };
        let dort = self.now.track_index.map(|n| self.now.platz(n as usize)).filter(|p| !lied.is_empty() && p.name == lied);
        let resume = Resume {
            kennung: dort.map(|p| p.kennung).unwrap_or_default(),
            lied,
            track: if mixed { 0 } else { self.titel.sortiert.as_ref().filter(|_| c.list).map_or(self.now.track_index.unwrap_or(0), |s| s.stelle as u32) },
            episode: episode.as_ref().map(|e| e.id.clone()),
            episode_title: episode.as_ref().map(|e| e.title.clone()).unwrap_or_default(),
            episode_url: episode.as_ref().map(|e| e.url.clone()).unwrap_or_default(),
            episode_image: episode.as_ref().map(|e| e.image.clone()).unwrap_or_default(),
            duration_ms: if episode.is_some() { self.now.duration_ms } else { 0 },
            position_ms: if mixed { 0 } else { self.position_now() },
            updated: 0,
        };
        let item = c.item.clone();
        if let Some(e) = &episode {
            self.mark_episode(&item, &e.id, resume.position_ms, resume.duration_ms, false);
        }
        self.state.set_resume(&item, resume);
        if write {
            self.save_state();
        }
    }

    /// Lautstärke merken, wenn die Box nicht immer gleich laut beginnen soll
    fn keep_volume(&mut self) {
        if !self.config.volume.fixed_start && self.state.volume != Some(self.volume) && self.last_save.elapsed() >= Duration::from_secs(10) {
            self.state.volume = Some(self.volume);
            self.save_state();
        }
    }

    fn save_state(&mut self) {
        self.last_save = Instant::now();
        if let Err(e) = self.state_schreiben() {
            log::warn!("state.json nicht geschrieben: {e}");
        }
    }

    /// (nie im Kern auf die Karte warten: [`schreiber`])
    fn state_schreiben(&self) -> serde_json::Result<()> {
        self.schreiber.auftrag(self.config.state_file(), serde_json::to_vec_pretty(&self.state)?);
        Ok(())
    }

    // ---------- Zeitschalter ----------

    fn set_display(&mut self, on: bool) {
        if self.display_on == on {
            return;
        }
        self.display_on = on;
        self.brightness = self.brightness_now();
        system::set_backlight(on, self.brightness, self.config.simulate);
        crate::led::display(on);
        self.ui.send(UiMsg::DisplayOff(!on));
    }

    /// Helligkeit jetzt (abends dunkler nach der Uhr der Box)
    fn brightness_now(&self) -> u8 {
        use chrono::Timelike;
        self.config.display.brightness_at(chrono::Local::now().hour() as u8)
    }

    /// Neue Helligkeit (Eltern-App oder Abend): gleich setzen, wenn das Display an ist
    fn update_brightness(&mut self) {
        let now = self.brightness_now();
        if self.display_on && now != self.brightness {
            self.brightness = now;
            system::set_backlight(true, now, self.config.simulate);
        }
    }

    /// Rubriken, die das Display zeigt (ohne die ausgeblendeten; sind alle leer, alle)
    fn categories(&self) -> Vec<&'static str> {
        let all = self.media.categories();
        let shown: Vec<&'static str> = all.iter().copied().filter(|c| !self.config.display.hidden.iter().any(|h| h == c)).collect();
        if shown.is_empty() { all } else { shown }
    }

    async fn on_tick(&mut self) {
        crate::startzeiten::tick();
        crate::spotify_anfragen::tageswechsel();
        if self.shutting_down {
            return;
        }
        // Ausschalten wartet auf die Aktualisierung des Betriebssystems: alle 10 Sekunden nachsehen
        if let Some((why, reboot, checked)) = self.shutdown_later.clone()
            && checked.elapsed() >= Duration::from_secs(10)
        {
            self.shutdown_later = None;
            if self.update_laeuft().await.is_some() {
                self.shutdown_later = Some((why, reboot, Instant::now()));
            } else {
                self.shutdown(&why, reboot).await;
                return;
            }
        }
        // Sicherheits-Updates, die die Eltern angefordert haben: sofort, auch während etwas spielt (nach einer ZePoBox)
        if crate::system_update::vorgemerkt(&self.config.data_dir) && self.system_nachsehen.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
            self.system_nachsehen = Some(Instant::now());
            let zepobox = wizard::update_dienst_laeuft(&self.config).await;
            crate::system_update::los(&self.config, zepobox).await;
        }
        self.update_brightness();
        self.search_tick();
        if self.speaking_until.is_some_and(|t| Instant::now() >= t) {
            self.speaking_until = None;
            self.ui.send(UiMsg::Speaking(String::new()));
        }
        self.schluss_pruefen();
        self.playtime_tick().await;
        // Hör-Verlauf: jede Sekunde, die wirklich spielt
        if self.now.status == Status::Playing
            && let Some(c) = self.current.clone()
            && let Some((title, artist)) = self.history_names(&c)
        {
            self.history.second(&today(), &c.item, &title, &artist);
        }
        if self.last_history_save.elapsed() >= Duration::from_secs(60) {
            self.save_history();
        }
        let playing = matches!(self.now.status, Status::Playing | Status::Loading) && self.current.is_some();
        // (auch vom Handy gestartet: Der neue Soloist lädt nur, wenn es still ist)
        soloist::set_spielt(matches!(self.now.status, Status::Playing | Status::Loading));
        if self.now.status == Status::Playing {
            self.push_now();
            if self.last_save.elapsed() >= SAVE_EVERY {
                self.save_progress(true);
            }
        }

        // Schlaftimer
        if let Some(sleep) = &mut self.sleep {
            let now = Instant::now();
            if now >= sleep.until {
                let (start, from) = *sleep.fade_from.get_or_insert((now, self.volume));
                let t = now.duration_since(start).as_secs_f32() / FADE.as_secs_f32();
                if t >= 1.0 || !playing {
                    self.shutdown("Schlaftimer", false).await;
                    return;
                }
                let v = (f32::from(from) * (1.0 - t)).round() as u8;
                system::set_volume(v, self.config.simulate);
            }
        }

        // (vor der Einrichtung und dem Update: Auch dabei darf nichts zu laut sein)
        // (ist nichts zu hören, genügt es seltener: Jede Prüfung startet zwei Programme)
        let hoerbar = playing || crate::sprache::speaking();
        self.anlauf_frist();
        // (im Anlauf sieht die Box von selbst laufend nach)
        if self.anlauf.is_none() && self.last_volume_guard.elapsed() >= Duration::from_secs(if hoerbar { 2 } else { 10 }) {
            self.ausgang_pruefen();
        }

        self.abspieler_pruefen();

        // Während der Einrichtung und eines Updates bleibt die Box an (Display und Strom)
        if self.setup_active() || self.wizard.updating {
            self.setup_tick();
            self.settings_tick();
            self.publish();
            return;
        }

        // Display aus
        let display_after = self.config.timers.display_off_minutes;
        if display_after > 0 && self.display_on && self.last_touch.elapsed() >= Duration::from_secs(u64::from(display_after) * 60) {
            self.set_display(false);
        }

        // Ausschalten, wenn nichts läuft und niemand die Box bedient
        let idle_after = self.config.timers.idle_off_minutes;
        if idle_after > 0
            && !playing
            && self.sleep.is_none()
            && self.last_touch.elapsed() >= Duration::from_secs(u64::from(idle_after) * 60)
            && self.last_playing.elapsed() >= Duration::from_secs(u64::from(idle_after) * 60)
            && !self.system_update_zuerst().await
        {
            self.shutdown("nichts lief", false).await;
            self.system_nicht_abwarten = false;
            return;
        }

        self.speech_tick();
        self.keep_volume();
        self.settings_tick();
        self.publish();
    }

    // ---------- Hör-Verlauf ----------

    /// Name und Künstler für den Verlauf (Folgen: die Sendung)
    fn history_names(&self, c: &Current) -> Option<(String, String)> {
        let item = self.media.item(&c.item)?;
        Some((item.title.clone(), item.artist.clone()))
    }

    fn save_history(&mut self) {
        self.last_history_save = Instant::now();
        if let Some(data) = self.history.take_changes() {
            self.schreiber.auftrag(self.config.history_file(), data);
        }
    }

    // ---------- Spielzeit ----------

    /// Nichts Neues anfangen: Tageslimit oder Ruhezeit (auch im Nachlauf), „Ruhe sofort“
    fn playtime_refuses(&self) -> bool {
        self.playtime.blocks_new(chrono::Local::now().timestamp())
    }

    /// Was gerade läuft, für Zähler und Nachlauf
    fn pt_playing(&self) -> playtime::Playing {
        let Some(c) = &self.current else { return playtime::Playing::default() };
        let spotify_show = self
            .media
            .item(&c.item)
            .is_some_and(|i| matches!(&i.source, Source::Spotify { uri } if uri.starts_with("spotify:show:") || uri.starts_with("spotify:episode:")));
        playtime::Playing { active: self.now.status == Status::Playing, live: c.live, episode: c.episode.is_some() || spotify_show, album: c.list }
    }

    async fn playtime_tick(&mut self) {
        if self.laut_wieder.is_some_and(|t| Instant::now() >= t) {
            self.apply_volume().await;
        }
        let now = chrono::Local::now();
        self.playtime.clock_synced = playtime::clock_synced();
        if let Some(playtime::Action::Stop { now: at_once }) = self.playtime.tick(&now, self.pt_playing()) {
            self.playtime_stop(at_once).await;
        }
        // leiser werden wie im Fork (20 s), dann stoppen und die Lautstärke zurück
        if let Some((start, from)) = self.pt_fade {
            let t = start.elapsed().as_secs_f32() / FADE.as_secs_f32();
            let still = self.current.is_some() && self.now.status == Status::Playing;
            if t >= 1.0 || !still {
                self.pt_fade = None;
                diagnose::bedient(Grund::Spielzeit);
                self.stop_remote();
                // (einen Moment nach dem Stopp, damit nichts mehr in der alten Lautstärke spielt)
                self.laut_wieder = Some(Instant::now() + NACHKLANG);
            } else {
                system::set_volume((f32::from(from) * (1.0 - t)).round() as u8, self.config.simulate);
            }
        }
        self.save_playtime(false);
        self.push_lock(&now);
    }

    /// Die Spielzeit stoppt: ausblenden, außer sofort (der nächste Titel hatte schon begonnen) oder es spielt nichts
    async fn playtime_stop(&mut self, at_once: bool) {
        diagnose::bedient(Grund::Spielzeit);
        let playing = self.current.is_some() && matches!(self.now.status, Status::Playing | Status::Loading);
        if at_once || !playing {
            if let Some((_, from)) = self.pt_fade.take() {
                system::set_volume(from, self.config.simulate);
            }
            self.stop_remote();
        } else if self.pt_fade.is_none() {
            self.pt_fade = Some((Instant::now(), self.volume));
        }
    }

    fn save_playtime(&mut self, force: bool) {
        if let Some(data) = self.playtime.checkpoint(chrono::Local::now().timestamp(), force) {
            self.schreiber.zuerst(self.config.playtime_state_file(), data);
        }
    }

    /// Sperrbildschirm und Restzeit am Display (Texte wie im Fork, display-texts.json)
    fn push_lock(&mut self, now: &chrono::DateTime<chrono::Local>) {
        let st = self.playtime.status(now);
        let locked = self.playtime.locked(now.timestamp());
        let quiet = matches!(st.block_source.as_str(), "quiet" | "override");
        let (heading, sub) = if !locked {
            (String::new(), String::new())
        } else if quiet {
            // ein Zeitfenster mit Namen („Gute Nacht“) zeigt den Namen; „Ruhe sofort“ der Eltern die Ruhezeit
            let label = if st.block_source == "quiet" { st.quiet_label.trim() } else { "" };
            (if label.is_empty() { "Ruhezeit".to_string() } else { label.to_string() }, self.config.display.texts.shown().quiet_sub)
        } else {
            let texts = self.config.display.texts.shown();
            (texts.blocked_heading, texts.blocked_sub)
        };
        let view = LockView {
            locked,
            quiet: locked && quiet,
            heading,
            sub,
            clock: if locked { now.format("%H:%M").to_string() } else { String::new() },
            clock_hint: locked && !st.clock_synced,
            chip: (st.limit_enabled && st.state == "normal").then(|| st.remaining_seconds.div_ceil(60) as u32),
        };
        let grenze = self.volume_cap();
        if self.grenze_gezeigt.replace(grenze) != Some(grenze) {
            self.ui.send(UiMsg::VolumeMax(grenze));
        }
        if view != self.lock_view {
            self.lock_view = view.clone();
            self.ui.send(UiMsg::Playtime(view));
        }
    }

    /// Sofort-Aktionen und neue Regeln der Eltern
    async fn playtime_cmd(&mut self, cmd: PlaytimeCmd) -> Result<(), String> {
        let now = chrono::Local::now();
        match cmd {
            PlaytimeCmd::Bonus(_) if !self.playtime.rules.limit.enabled => {
                // (sonst meldete die Seite „15 Minuten mehr“, und nichts ändert sich)
                return Err("Ohne Tageslimit gibt es keine Bonus-Zeit.".into());
            }
            PlaytimeCmd::Bonus(m) => self.playtime.add_bonus(&now, m.clamp(1, 1440)),
            PlaytimeCmd::Allow(m) => self.playtime.allow_for(now.timestamp(), m.clamp(1, 1440)),
            PlaytimeCmd::Quiet(m) => self.playtime.block_for(now.timestamp(), m.clamp(1, 1440)),
            PlaytimeCmd::Clear => self.playtime.clear_override(),
            PlaytimeCmd::Rules(rules) => {
                let text = serde_json::to_vec_pretty(&rules).map_err(|e| e.to_string())?;
                crate::state::write_atomic(&self.config.playtime_file(), &text).map_err(|e| format!("Nicht gespeichert: {e}"))?;
                self.playtime.set_rules(*rules);
            }
        }
        self.save_playtime(true);
        // (gleich auswerten, nicht erst in einer Sekunde)
        self.playtime_tick_now().await;
        // Wieder frei (erlaubt, Bonus, Ruhe beendet, neue Regeln): ein laufendes Ausblenden abbrechen, die Musik bleibt
        if !self.playtime.locked(chrono::Local::now().timestamp())
            && let Some((_, from)) = self.pt_fade.take()
        {
            system::set_volume(from, self.config.simulate);
        }
        Ok(())
    }

    /// Nach einer Änderung der Eltern sofort auswerten, ohne eine Sekunde zu zählen
    async fn playtime_tick_now(&mut self) {
        let now = chrono::Local::now();
        if let Some(playtime::Action::Stop { now: at_once }) = self.playtime.evaluate(&now, self.pt_playing()) {
            self.playtime_stop(at_once).await;
        }
        self.push_lock(&now);
        self.publish();
    }

    /// Läuft gerade ein Update (ZePoBox oder Betriebssystem)? Dann der Hinweis fürs Display.
    async fn update_laeuft(&mut self) -> Option<&'static str> {
        if self.wizard.updating {
            return Some(UPDATE_TEXT);
        }
        let seit = *self.system_wartet_seit.get_or_insert_with(Instant::now);
        let system = (!self.system_nicht_abwarten).then_some((seit, self.system_von_hand));
        let text = update_haelt_auf(&self.config, system).await;
        if text.is_none() {
            self.system_wartet_seit = None;
        }
        text
    }

    /// Vorgemerkte Sicherheits-Updates gehen dem Selbst-Ausschalten vor. Kein Ausschalt-Wunsch wird gemerkt: Wer die
    /// Box währenddessen benutzt, benutzt sie ganz normal
    async fn system_update_zuerst(&mut self) -> bool {
        if self.system_gefragt.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
            return true;
        }
        let zepobox = wizard::update_dienst_laeuft(&self.config).await;
        let mut bleibt = crate::system_update::vor_dem_ausschalten(&self.config, zepobox).await;
        // (wurde die Box inzwischen benutzt, zählt die Zeit neu)
        self.system_haelt_seit = self.system_haelt_seit.filter(|s| *s >= self.last_touch && *s >= self.last_playing);
        if bleibt && self.system_haelt_seit.get_or_insert_with(Instant::now).elapsed() >= self.system_hoechstens {
            log::warn!("System-Update dauert zu lange: Die Box geht trotzdem aus, der nächste Start bringt es zu Ende");
            self.system_nicht_abwarten = true;
            bleibt = false;
        }
        self.system_gefragt = bleibt.then(Instant::now);
        bleibt
    }

    /// Hier merkt sich die Box, dass sie nach dem Update ausgehen soll
    fn aus_nach_update_datei(&self) -> std::path::PathBuf {
        aus_nach_update_datei(&self.config)
    }

    /// Nach dem Start: wurde während des Updates ausgeschaltet? Dann jetzt (höchstens 30 Minuten alt).
    fn aus_nach_update_nachholen(&mut self) {
        let datei = self.aus_nach_update_datei();
        let Ok(text) = std::fs::read_to_string(&datei) else { return };
        let frisch = std::fs::metadata(&datei)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|alter| alter < Duration::from_secs(30 * 60));
        let _ = std::fs::remove_file(&datei);
        if frisch {
            log::warn!("Ausschalten nach dem Update wird nachgeholt");
            let warte = Instant::now().checked_sub(Duration::from_secs(10)).unwrap_or_else(Instant::now);
            self.shutdown_later = Some(("nach dem Update".into(), text.trim() == "neustart", warte));
        }
    }

    async fn shutdown(&mut self, why: &str, reboot: bool) {
        if self.shutting_down || self.shutdown_later.is_some() {
            return;
        }
        // Mitten in einem Update ginge das Programm oder die SD-Karte kaputt: erst fertig werden lassen
        if let Some(text) = self.update_laeuft().await {
            log::warn!("Ausschalten ({why}) wartet auf das Update");
            self.stop_remote();
            if why == "Taster" {
                diagnose::absage(AbsageWo::Ausschalten, AbsageGrund::Update);
            }
            self.popup(text);
            self.shutdown_later = Some((why.to_string(), reboot, Instant::now()));
            // (startet das Programm nach dem Update neu, holt es das Ausschalten nach)
            if let Err(e) = std::fs::write(self.aus_nach_update_datei(), if reboot { "neustart" } else { "aus" }) {
                log::warn!("Ausschalten nach dem Update merken: {e}");
            }
            return;
        }
        let _ = std::fs::remove_file(self.aus_nach_update_datei());
        log::warn!("Ausschalten ({why})");
        self.shutting_down = true;
        self.von_hand = true;
        diagnose::bedient(if why == "Schlaftimer" { Grund::Schlaftimer } else { Grund::Ausschalten });
        if self.config.power.kind != PowerKind::Simulated {
            diagnose::beenden(if reboot { Grund::Neustart } else { Grund::Ausschalten });
            crate::starts::ende(reboot);
        }
        self.save_progress(true);
        self.save_playtime(true);
        self.save_history();
        self.mpv.send(MpvCmd::Stop);
        if self.current.as_ref().is_some_and(|c| c.engine == EngineKind::Spotify) {
            self.spotify.send(SpotifyCmd::Pause);
        }
        self.set_display(true);
        self.ui.send(UiMsg::Popup(None));
        self.show_picture(if reboot { crate::bilder::Anlass::Neustart } else { crate::bilder::Anlass::Aus }).await;
        self.ui.send(UiMsg::Goodbye(true, reboot));
        tokio::time::sleep(Duration::from_secs(2)).await;
        self.schreiber.warten(schreiber::FRIST);
        if reboot {
            system::reboot(&self.config.power).await;
        } else {
            system::power_off(&self.config.power).await;
        }
        if self.config.power.kind == PowerKind::Simulated {
            // Am PC geht es weiter, damit man weiter ausprobieren kann
            tokio::time::sleep(Duration::from_secs(2)).await;
            self.sleep = None;
            self.current = None;
            self.now = NowPlaying::default();
            self.push_now();
            self.ui.send(UiMsg::Goodbye(false, false));
            self.ui.send(UiMsg::Picture(None));
            self.ui.send(UiMsg::Parents(None));
            self.go(Screen::Home);
            system::set_volume(self.volume, true);
            self.last_touch = Instant::now();
            self.last_playing = Instant::now();
            self.shutting_down = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Der Ausgang ist so laut, wie die Box es anzeigt: Zu laut und zu leise werden gerichtet, höchstens die Grenze
    #[test]
    fn ausgang_folgt_der_box() {
        assert_eq!(abweichung(95, 40, 30), Some(30));
        assert_eq!(abweichung(95, 40, 60), Some(40));
        assert_eq!(abweichung(10, 40, 30), Some(30), "heimlich leiser: der nächste Tipp auf „lauter“ spränge sonst");
        assert_eq!(abweichung(30, 40, 30), None);
        assert_eq!(abweichung(31, 40, 30), None, "gerundet");
    }

    #[test]
    fn unlesbarer_ausgang_wird_einmal_vermerkt() {
        let mut n = 0;
        let mut mal = |lesbar, hoerbar, wie_oft: usize| (0..wie_oft).filter(|_| unlesbar(&mut n, lesbar, hoerbar)).count();
        assert_eq!(mal(false, false, 50), 0, "ohne Ton ist es egal");
        assert_eq!(mal(false, true, 4), 0, "beim Wechsel zum Kopfhörer kurz normal");
        assert_eq!(mal(true, true, 1), 0);
        assert_eq!(mal(false, true, 4), 0, "beginnt von vorn");
        assert_eq!(mal(false, true, 1), 1);
        assert_eq!(mal(false, true, 100), 0, "nicht alle zwei Sekunden");
        assert_eq!(mal(true, true, 1), 0);
        assert_eq!(mal(false, true, 5), 1, "danach wieder");
    }

    #[test]
    fn time_and_icons() {
        assert_eq!(fmt_time(0), "0:00");
        assert_eq!(fmt_time(61_500), "1:01");
        assert_eq!(fmt_time(3_723_000), "1:02:03");
        assert_eq!(category_icon("audiobook"), 0);
        assert_eq!(category_icon("music"), 1);
        assert_eq!(category_icon("other"), 2);
    }
}

#[cfg(test)]
mod karte_tests {
    use super::*;
    use crate::schreiber::Schreiber;

    /// Hängt die Karte, arbeitet der Kern weiter; danach steht der neueste Stand darauf
    #[tokio::test]
    async fn der_kern_wartet_nicht_auf_die_karte() {
        let (weiter, warte) = std::sync::mpsc::channel::<()>();
        let mut p = suche::tests::play("traege-karte", crate::config::SearchConfig::default());
        p.app.schreiber = Schreiber::start(move |pfad, daten| {
            let _ = warte.recv();
            crate::state::write_atomic(pfad, daten).unwrap();
        });
        let seit = Instant::now();
        for v in 1..=20 {
            p.app.state.volume = Some(v);
            p.app.save_state();
        }
        assert!(seit.elapsed() < Duration::from_secs(1), "{:?}", seit.elapsed());
        drop(weiter);
        assert!(p.app.schreiber.warten(schreiber::FRIST));
        assert_eq!(State::load(&p.app.config.state_file()).volume, Some(20));
    }
}
