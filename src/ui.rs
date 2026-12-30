//! Brücke zur Slint-Oberfläche: Knöpfe → Befehle an den Kern, Zustand des Kerns → Anzeige.
//!
//! Der Kern läuft in tokio und schickt einfache Daten (`UiMsg`); erst hier, im Oberflächen-Thread,
//! werden daraus Slint-Modelle und Bilder.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use tokio::sync::mpsc::UnboundedSender;

use crate::diagnose::ereignis::{UiArbeit, UiStelle};
use crate::{AppWindow, BtRow, Key, KeyRow, NetRow, Opt, StageItem, T, TrackRow};

/// Was die Oberfläche dem Kern meldet
#[derive(Debug, Clone)]
pub enum Command {
    /// Einfache Ansicht: Figur auf dem Sperrbild angetippt
    LockSay,
    /// Reiter der Startseite (Nummer unter den gezeigten)
    Category(usize),
    /// Cover in der Mitte der Bühne angetippt: Startseite, Albumliste, Weiterhören
    OpenHome(usize),
    OpenList(usize),
    OpenResume(usize),
    /// Knopf „Weiterhören“ links oben
    ResumePage,
    /// Name unter dem Cover angetippt: vorlesen
    Say(String),
    /// Runder Knopf links oben (zurück bzw. Player klein machen)
    Back,
    /// „Läuft gerade“ angetippt
    OpenPlayer,
    /// Stopp in „Läuft gerade“
    Stop,
    TogglePlay,
    Next,
    Prev,
    SeekBy(i64),
    /// Schieber im Player losgelassen (0…1)
    SeekTo(f32),
    Volume(i32),
    /// Titel aus der Titelliste
    Track(usize),
    /// WLAN-Zeichen lange gedrückt: Einstellungen
    Settings,
    Wake,
    PopupOk,
    PowerButton,
    /// Kachel der Einstellungen: 0 WLAN, 1 Bluetooth, 3 Eltern-App (2 ist die Nachfrage am Display)
    SettingsTile(usize),
    /// Neu starten (true) oder ausschalten
    Power(bool),
    WifiScan,
    /// Netz in der Liste angetippt
    WifiRow(usize),
    WifiAdd,
    WifiChange(usize),
    /// SSID aus der Nachfrage
    WifiForget(String),
    WifiSubmit { ssid: String, password: String },
    /// WLAN per WPS-Taste am Router
    WifiWps,
    WpsCancel,
    BtPower(bool),
    BtScan,
    BtPair(usize),
    /// Bluetooth-Adresse aus der Nachfrage
    BtRemove(String),
    /// Das Fenster „Hören mit“ ist aufgegangen
    OutputOpen,
    /// Bluetooth-Seite: diesen gekoppelten Kopfhörer verbinden, ist er schon verbunden: trennen
    BtChoose(String),
    /// „Hören mit“ im Player: über diesen hören; leer: Lautsprecher der Box
    OutputPick(String),
    /// Zufall-Knopf im Player
    Shuffle,
    ParentsClose,
    /// Kopplung mit Home Assistant am Display: auch Nachrichten und Ausschalten erlauben?
    HaDecide(bool),
    /// Kopplung mit Home Assistant am Display abbrechen
    HaCancel,
    /// Einrichtung: weiter zum nächsten Schritt
    SetupNext,
    /// Einrichtung: einen Schritt zurück (ab dem zweiten Schritt)
    SetupPrev,
    /// Einrichtung: WLAN wählen
    SetupWifi,
    /// Einrichtung: Name der Box übernehmen
    SetupName(String),
    /// Einrichtung: neuer QR-Code (noch ein Handy)
    SetupQr,
    /// Lupe auf der Startseite
    Search,
    /// Suchfeld angetippt: Tastatur
    SearchField,
    /// Taste der Suche: ein Zeichen, oder BKSP, CLEAR, DIGITS, HIDE, OK
    SearchKey(String),
    /// Stelle in der Reihe und welche Reihe das Kind dabei sah (`SearchView::nr`)
    SearchTap(usize, i32),
    /// Knopf oben auf der Künstlerseite
    SearchButton,
    /// Dieses Cover ist jetzt zu sehen (nahe am Ende: mehr holen)
    SearchNearEnd(usize),
    /// Dieselbe Stelle in der offenen Albumliste
    ListNearEnd(usize),
    /// Lange auf ein Cover gedrückt (welches): sortieren und wegnehmen
    SortStart(usize),
    /// Rotes Kreuz an einem Cover der Startseite
    Wegnehmen(usize),
    /// Beim Wackeln auf ein Cover ohne Kreuz getippt
    KeinKreuz(usize),
    /// Beim Wackeln gewischt
    SortSeen,
    SortMove(usize, usize),
    SortDone,
    SortReset,
    /// Titel in der Titelliste lange gedrückt: sortieren (oder sagen, warum nicht)
    TrackHeld,
    TrackMove(usize, usize),
    /// Cover einer Albumliste oder Folge lange gedrückt
    ListHeld,
}

/// Zeichen in der Ecke eines Covers
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None = 0,
    /// freigegeben, noch nicht auf der Startseite
    Plus = 1,
    /// schon da
    Check = 2,
    /// zu wünschen
    Star = 3,
}

/// Farbige Kachel mit Zeichen statt eines Covers
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub icon: &'static str,
    /// Fläche und Zeichen (0xAARRGGBB; None: Farben des Themes)
    pub colors: Option<(u32, u32)>,
    pub solid: bool,
}

impl Tile {
    pub fn theme(icon: &'static str) -> Tile {
        Tile { icon, colors: None, solid: false }
    }

    pub fn new(icon: &'static str, colors: (u32, u32)) -> Tile {
        Tile { icon, colors: Some(colors), solid: false }
    }
}

/// Die Seite der Suche (auch Künstler- und Eintragsseite)
#[derive(Debug, Clone, Default)]
pub struct SearchView {
    /// Suchfeld statt Überschrift
    pub field: bool,
    pub title: String,
    pub mode: String,
    pub placeholder: String,
    pub text: String,
    /// Tastatur offen
    pub keys: bool,
    pub digits: bool,
    /// Beschriftung der letzten Taste (leer: keine)
    pub action: String,
    pub items: Vec<StageData>,
    /// Satz, wenn es keine Cover gibt
    pub hint: String,
    /// Zeile über den Covern
    pub label: String,
    /// Knopf oben rechts (leer: keiner)
    pub button: String,
    pub button_on: bool,
    pub sortable: bool,
    /// An diese Stelle springen (None: beim selben Cover bleiben)
    pub at: Option<usize>,
    /// Zählt weiter, sobald andere Cover in der Reihe stehen
    pub nr: i32,
}

/// Ein Cover auf der Bühne
#[derive(Debug, Clone, Default)]
pub struct StageData {
    pub name: String,
    /// Adresse, eigenes Bild (`eigen:…`) oder Datei; leer: keins. Geladen wird es erst, wenn es zu sehen ist
    pub cover: String,
    /// rund mit Rand (Startseite) statt eckig
    pub round: bool,
    /// Folge: so weit gehört (0…1), oder ganz
    pub progress: f32,
    pub done: bool,
    /// Podcast mit neuer Folge bzw. neue Folge: roter Punkt
    pub fresh: bool,
    /// Zweite Zeile unter dem Namen (Suche)
    pub sub: String,
    /// Suche: Schild auf dem Cover („Song“, „Album“ …)
    pub kind: &'static str,
    pub mark: Mark,
    /// grau: geht gerade nicht
    pub dim: bool,
    pub tile: Option<Tile>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NowKind {
    /// Cover zeigen
    #[default]
    Cover = 0,
    Radio = 1,
    Podcast = 2,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NowState {
    #[default]
    Playing = 0,
    Paused = 1,
    Loading = 2,
}

#[derive(Debug, Clone, Default)]
pub struct NowData {
    /// Einfache Ansicht: eigene Zeichnung, wenn es kein Cover gibt
    pub tile: Option<Tile>,
    pub active: bool,
    pub state: NowState,
    pub kind: NowKind,
    /// Kopf des Players: Album bzw. Sendung
    pub album: String,
    /// Titel bzw. Folge (auch in „Läuft gerade“)
    pub track: String,
    pub cover: String,
    pub progress: f32,
    pub position: String,
    pub duration: String,
    pub live: bool,
    /// „3 / 8“ (leer: kein Titelknopf)
    pub counter: String,
    /// So viele Titel hat es (0: nicht sicher, dann keine Zahl zeigen). Kann mehr sein, als `tracks` nennt
    pub total: usize,
    pub tracks: Vec<String>,
    pub track_index: usize,
    pub can_skip: bool,
    /// Zufall-Knopf (Spotify, nur Musik und Sonstiges): None = keiner, sonst an/aus
    pub shuffle: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home = 0,
    List = 1,
    Player = 2,
    Resume = 3,
    Settings = 4,
    Wifi = 5,
    WifiForm = 6,
    Bluetooth = 7,
    /// Einrichtungsassistent einer neuen Box
    Setup = 8,
    /// Suche am Display
    Search = 9,
}

#[derive(Debug, Clone, Default)]
pub struct NetData {
    pub ssid: String,
    pub bars: i32,
    pub secured: bool,
    pub current: bool,
    pub saved: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Default)]
pub struct WifiData {
    pub name: String,
    pub detail: String,
    pub ip: String,
    pub gateway: String,
    pub rows: Vec<NetData>,
    /// Warum die Liste leer ist (leer: nichts Besonderes)
    pub hint: String,
}

#[derive(Debug, Clone, Default)]
pub struct BtData {
    pub name: String,
    pub mac: String,
    pub connected: bool,
    pub busy: bool,
    /// Akku in Prozent, wenn das Gerät ihn meldet
    pub battery: Option<u8>,
    /// beim letzten Versuch nicht gefunden
    pub missing: bool,
}

fn bt_row(d: BtData) -> BtRow {
    BtRow { name: d.name.into(), mac: d.mac.into(), connected: d.connected, busy: d.busy, battery: d.battery.map_or(-1, i32::from), missing: d.missing }
}

/// Ein Schritt des Einrichtungsassistenten
#[derive(Debug, Clone, Default)]
pub struct SetupData {
    /// 0 Willkommen, 1 WLAN, 2 Name, 3 Update, 4 Handy, 5 Fertig
    pub step: i32,
    /// Verbundenes WLAN (leer: keins)
    pub wifi: String,
    /// 0 prüft, 1 aktuell, 2 lädt, 3 ging nicht
    pub update: i32,
    pub update_text: String,
    /// Einmal-Link für den QR-Code (leer: keiner, z. B. ohne WLAN)
    pub url: String,
    /// Ein Handy hat den QR-Code benutzt
    pub phone: bool,
    pub spotify_ok: bool,
    pub spotify_text: String,
    /// Kacheln auf der Box
    pub items: usize,
    /// Ohne Kamera: Adresse und Code zum Abtippen
    pub address: String,
    pub code: String,
}

/// Anmeldung am Handy: QR-Code, und für Handys ohne QR-Scanner Adresse und Code zum Abtippen
#[derive(Debug, Clone, Default)]
pub struct LoginLink {
    pub url: String,
    /// z. B. „192.168.178.42“
    pub address: String,
    /// z. B. „482 913“
    pub code: String,
}

#[derive(Debug, Clone)]
pub enum UiMsg {
    /// Theme des Displays (Kennung aus src/themes.rs)
    Theme(&'static str),
    Look(Box<Look>),
    /// Gezeigte Reiter (0 Hörspiele, 1 Musik, 2 Sonstiges) und der gewählte
    Categories { icons: Vec<i32>, active: usize },
    /// Bühne der Startseite; `reset`: wieder beim ersten Cover anfangen
    Home { items: Vec<StageData>, reset: bool },
    /// Woher die Oberfläche ihre Bilder bekommt
    Covers(crate::covers::Covers),
    /// Ein Bild ist da (ausgepackt)
    Cover(String, crate::covers::Bildpunkte),
    List { title: String, items: Vec<StageData>, loading: bool, reset: bool },
    Resume(Vec<StageData>),
    Now(NowData),
    Volume(u8),
    /// Lauter geht es gerade nicht (Grenze der Eltern; Einfache Ansicht: dann ist der Balken voll)
    VolumeMax(u8),
    /// Name, der gerade vorgelesen wird (leer: keiner)
    Speaking(String),
    Popup(Option<String>),
    Screen(Screen),
    DisplayOff(bool),
    /// „Tschüss!“: an, und ob die Box nur neu startet
    Goodbye(bool, bool),
    /// Bild über allem beim Ausschalten, Neustart und Update (None: weg)
    Picture(Option<crate::bilder::Bild>),
    /// Name der Box (Update-, Neustart- und Ausschaltbild, Dialoge)
    BoxName(String),
    /// „Update läuft – bitte nicht ausschalten“
    Updating(bool),
    /// Name und Adresse der Box, klein unten auf der Seite der Einstellungen (leer: ohne WLAN)
    SettingsTitle(String),
    /// WLAN-Zeichen oben rechts (verbunden?)
    WifiOn(bool),
    Wifi(WifiData),
    WifiLoading(bool),
    /// Formular zum Verbinden: Titel, vorgegebener Name (leer: abfragen), Passwort nötig?
    WifiForm { title: String, ssid: String, ask_ssid: bool, secured: bool },
    Bt { powered: bool, paired: Vec<BtData>, found: Vec<BtData>, scanning: bool },
    /// „Hören mit“: Feld zeigen? 0 Lautsprecher, 1 Kopfhörer, 2 verbindet, 3 nicht gefunden
    /// `choosable`: das Kind darf wechseln; `battery`: Akku der Kopfhörer (None: unbekannt)
    Output { field: bool, state: i32, choosable: bool, battery: Option<u8>, devices: Vec<BtData> },
    /// Fenster „Hören mit“ auf oder zu
    OutputWindow(bool),
    /// QR-Code mit Einmal-Link (None: zu)
    Parents(Option<LoginLink>),
    /// „Bitte warten“ (leer: weg)
    Busy(String),
    /// WPS: Sekunden, bis die Box aufgibt (0: Hinweis weg)
    Wps(u32),
    /// Kopplung mit Home Assistant
    Ha(crate::ha::View),
    /// Nachricht von Home Assistant (zeigt sich `seconds` lang, ein Tipp schließt sie)
    HaMessage { title: String, text: String, seconds: u64 },
    /// Einrichtungsassistent
    Setup(SetupData),
    /// Einrichtung: Feld für den Namen (mit Tastatur) vorbelegen
    SetupName(String),
    /// Spielzeit: Sperrbildschirm und Restzeit
    Playtime(LockView),
    /// Lupe auf der Startseite? Darf das Kind sortieren?
    SearchOn { search: bool, sort: bool },
    Search(Box<SearchView>),
    /// Sortieren: Leiste über der Kopfzeile, Pfeile am Cover
    Sorting(bool),
    /// Welche Cover der Startseite dabei ein rotes Kreuz haben
    Kreuze(Vec<bool>),
    /// Darf das Kind Titel einer eigenen Playlist umsortieren? (sonst tut langes Drücken nichts)
    TrackSortable(bool),
    /// Titelliste: Die Titel lassen sich jetzt ziehen
    TrackSorting(bool),
    /// Kurzer Satz oben (leer: weg)
    Toast(String),
}

/// Was die Spielzeit am Display zeigt (wie die MuPiBox: Sperrbildschirm, Restzeit oben rechts)
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LockView {
    pub locked: bool,
    /// Ruhezeit oder „Ruhe sofort“ (Zzz statt Sanduhr)
    pub quiet: bool,
    pub heading: String,
    pub sub: String,
    /// Uhrzeit links oben ("19:42")
    pub clock: String,
    /// Die Uhr kam noch nicht aus dem Netz
    pub clock_hint: bool,
    /// Restzeit in Minuten (None: kein Hinweis)
    pub chip: Option<u32>,
}

/// Aussehen und Bedienung, wie die Eltern es eingestellt haben
#[derive(Debug, Clone)]
pub struct Look {
    /// Einfache Ansicht (eigene Seiten für Startseite, Listen, Player und Hinweise)
    pub simple: bool,
    /// Die Box spricht (sonst trägt der Name kein Lautsprecherzeichen)
    pub speech: bool,
    pub stage: bool,
    pub auto_read: bool,
    /// 0 wie im Theme, 1 durchgehend, 2 keine
    pub scrollbar: i32,
    pub header_band: bool,
    pub player_panel: bool,
    /// Zurück im Player hält die Musik an
    pub player_stops: bool,
    pub list_hold: std::time::Duration,
    pub settings_hold: std::time::Duration,
    pub parents_title: String,
    pub parents_hint: String,
    pub parents_countdown: String,
    pub parents_close: String,
}

#[derive(Clone)]
pub struct Ui {
    weak: slint::Weak<AppWindow>,
    /// Was das Display bekommen hätte
    #[cfg(test)]
    pub gesendet: std::sync::Arc<std::sync::Mutex<Vec<UiMsg>>>,
}

impl Ui {
    pub fn new(window: &AppWindow) -> Ui {
        Ui {
            weak: window.as_weak(),
            #[cfg(test)]
            gesendet: Default::default(),
        }
    }

    pub fn send(&self, msg: UiMsg) {
        #[cfg(test)]
        self.gesendet.lock().unwrap().push(msg.clone());
        let _ = self.weak.upgrade_in_event_loop(move |w| apply_now(&w, msg));
    }

    /// Ohne Display (Tests): Nachrichten landen nur in `gesendet`
    #[cfg(test)]
    pub fn detached() -> Ui {
        Ui { weak: slint::Weak::default(), gesendet: Default::default() }
    }

    /// Bild vom Display als PNG für Home Assistant. Err(true): das Display zeigt gerade etwas Geheimes (Code zum
    /// Koppeln, QR-Code der Eltern-App, WLAN-Passwort) – dann gibt es kein Bild; Err(false): ging nicht.
    pub async fn screenshot_png(&self) -> Result<Vec<u8>, bool> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.weak
            .upgrade_in_event_loop(move |w| {
                // (Code zum Koppeln, QR-Code mit Anmelde-Link, WLAN-Passwort im Klartext)
                let secret = w.get_parents_visible()
                    || w.get_ha_stage() != 0
                    || w.get_screen() == Screen::WifiForm as i32
                    || (w.get_screen() == Screen::Setup as i32 && w.get_setup_url() != "");
                let shot = if secret { Err(true) } else { w.window().take_snapshot().map_err(|_| false) };
                let _ = tx.send(shot);
            })
            .map_err(|_| false)?;
        let buffer = rx.await.map_err(|_| false)??;
        tokio::task::spawn_blocking(move || {
            let mut out = Vec::new();
            {
                let mut enc = png::Encoder::new(&mut out, buffer.width(), buffer.height());
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                let mut writer = enc.write_header().map_err(|_| false)?;
                writer.write_image_data(buffer.as_bytes()).map_err(|_| false)?;
            }
            Ok(out)
        })
        .await
        .map_err(|_| false)?
    }
}

/// Rechte für Menschen
fn scope_text(scopes: &[String]) -> String {
    scopes
        .iter()
        .map(|s| match s.as_str() {
            "read" => "Anzeigen",
            "control" => "Steuern",
            "notify" => "Nachrichten und Ansagen",
            "power" => "Neu starten und Ausschalten",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Der Fingerabdruck in zwei Zeilen zu je acht Vierergruppen
fn key_lines(grouped: &str) -> String {
    let groups: Vec<&str> = grouped.split(' ').collect();
    groups.chunks(8).map(|c| c.join(" ")).collect::<Vec<_>>().join("\n")
}

thread_local! {
    static BILDER: RefCell<Bilder> = RefCell::new(Bilder::default());
    /// Ebene der Bildschirmtastatur: 0 klein, 1 groß für einen Buchstaben, 2 Zahlen und Zeichen, 3 dauerhaft groß
    static KEY_MODE: Cell<u8> = const { Cell::new(0) };
}

/// Tastatur wie im Fork (simple-keyboard, deutsches Layout); dazu < > | und ` (kommen in WLAN-Passwörtern vor)
fn keyboard(mode: u8) -> ModelRc<KeyRow> {
    let rows: [&str; 4] = match mode {
        1 | 3 => ["Q W E R T Z U I O P Ü", "A S D F G H J K L Ö Ä", "{shift} Y X C V B N M ß {shift}", "{alt} , {space} . {bksp}"],
        2 => ["1 2 3 4 5 6 7 8 9 0 =", "% @ # $ § & * ° ^ / \\ ' \"", "_ ~ - + ; : { } [ ] ( )", "{default} ! < > | ` {space} ? {bksp}"],
        _ => ["q w e r t z u i o p ü", "a s d f g h j k l ö ä", "{shift} y x c v b n m ß {shift}", "{alt} , {space} . {bksp}"],
    };
    model(
        rows.iter()
            .map(|row| KeyRow {
                keys: model(
                    row.split(' ')
                        .map(|k| {
                            let (label, value, wide, special) = match k {
                                "{shift}" => (if mode == 3 { "⇪" } else { "⇧" }, "SHIFT", 1.5, true),
                                "{bksp}" => ("⌫", "BKSP", 1.5, true),
                                "{alt}" => ("123", "ALT", 1.5, true),
                                "{default}" => ("ABC", "ABC", 1.5, true),
                                "{space}" => ("", " ", 5.0, false),
                                k => (k, k, 1.0, false),
                            };
                            Key { label: label.into(), value: value.into(), wide, special, active: matches!(mode, 1 | 3) && value == "SHIFT" }
                        })
                        .collect(),
                ),
            })
            .collect(),
    )
}

/// Tastatur der Suche wie im Fork: Großbuchstaben, letzte Taste „Suchen“ bzw. „Anlegen“
fn search_keyboard(digits: bool, action: &str) -> ModelRc<KeyRow> {
    let rows: [&str; 4] = if digits {
        ["1 2 3 4 5 6 7 8 9 0", "- . , ! ? ' & ( ) :", "DIGITS BKSP", "HIDE SPACE CLEAR OK"]
    } else {
        ["Q W E R T Z U I O P Ü", "A S D F G H J K L Ö Ä", "DIGITS Y X C V B N M ß BKSP", "HIDE SPACE CLEAR OK"]
    };
    let key = |k: &str| {
        let (label, value, wide, special) = match k {
            "DIGITS" => (if digits { "ABC" } else { "123" }, k, 1.5, true),
            "BKSP" | "HIDE" | "CLEAR" => ("", k, 1.5, true),
            "SPACE" => ("", " ", 5.0, false),
            "OK" => (action, k, 2.5, false),
            k => (k, k, 1.0, false),
        };
        Key { label: label.into(), value: value.into(), wide, special, active: value == "OK" }
    };
    model(rows.iter().map(|row| KeyRow { keys: model(row.split(' ').filter(|k| *k != "OK" || !action.is_empty()).map(key).collect()) }).collect())
}

/// Stelle nach einer Änderung der Liste: beim selben Cover (nach seinem Namen), sonst so nah wie möglich
fn keep_index(old: &ModelRc<StageItem>, index: i32, new: &[StageData]) -> i32 {
    use slint::Model;
    let last = new.len().saturating_sub(1) as i32;
    let name = usize::try_from(index).ok().and_then(|i| old.row_data(i)).map(|i| i.name);
    let same = name.and_then(|n| {
        // (gleiche Namen: das nächstgelegene)
        new.iter().enumerate().filter(|(_, d)| d.name == n.as_str()).map(|(i, _)| i as i32).min_by_key(|i| (i - index).abs())
    });
    same.unwrap_or(index).clamp(0, last.max(0))
}

/// QR-Code als Bild: ein Bildpunkt je Modul (Slint vergrößert ihn ohne Weichzeichnen)
pub fn qr_image(text: &str) -> Image {
    let Ok(qr) = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium) else { return Image::default() };
    let size = qr.size().max(1) as u32;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(size, size);
    for (i, px) in buffer.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % size) as i32, (i as u32 / size) as i32);
        let v = if qr.get_module(x, y) { 0 } else { 255 };
        *px = Rgba8Pixel { r: v, g: v, b: v, a: 255 };
    }
    Image::from_rgba8(buffer)
}

// ---------- Bilder ----------
//
// Eine Kachel kennt nur, woher ihr Bild kommt. Geladen werden allein die Bilder um die Mitte der offenen Liste,
// und zwar außerhalb dieses Threads (src/covers.rs). Kommt eins an, ändert sich nur seine Kachel: Die Liste wird
// nie neu aufgebaut, sonst verlöre der Finger, was er gerade tut.

/// So weit neben der Mitte werden Bilder geladen; weiter weg als `FERN` gibt eine Kachel ihres wieder her
const NAH: usize = 8;
const FERN: usize = 14;
/// So viele ausgepackte Bilder bleiben im Speicher (je höchstens 640 KB)
const IM_SPEICHER: usize = 64;

/// Die Listen mit Bildern
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Liste {
    Home,
    List,
    Resume,
    Search,
}

#[derive(Default)]
struct Bilder {
    covers: Option<crate::covers::Covers>,
    /// Woher das Bild jeder Kachel kommt (je Liste)
    quellen: [Vec<String>; 4],
    /// Das Bild im Player
    player: String,
    fertig: HashMap<String, (Image, u64)>,
    uhr: u64,
}

impl Bilder {
    /// Das Bild, wenn es im Speicher ist
    fn holen(&mut self, source: &str) -> Option<Image> {
        if source.is_empty() {
            return None;
        }
        self.uhr += 1;
        if let Some((bild, zuletzt)) = self.fertig.get_mut(source) {
            *zuletzt = self.uhr;
            return Some(bild.clone());
        }
        if self.covers.is_some() {
            return None;
        }
        // (Display-Prüfung ohne Box: hier darf es dauern)
        let bild = Image::load_from_path(std::path::Path::new(source)).ok()?;
        self.merken(source.to_string(), bild.clone());
        Some(bild)
    }

    fn merken(&mut self, source: String, bild: Image) {
        self.uhr += 1;
        self.fertig.insert(source, (bild, self.uhr));
        if self.fertig.len() > IM_SPEICHER
            && let Some(alt) = self.fertig.iter().filter(|(s, _)| **s != self.player).min_by_key(|(_, (_, t))| *t).map(|(s, _)| s.clone())
        {
            self.fertig.remove(&alt);
        }
    }
}

/// Die Zeilen einer Liste und welche gerade in der Mitte steht
fn zeilen(w: &AppWindow, liste: Liste) -> (ModelRc<StageItem>, i32) {
    match liste {
        Liste::Home => (w.get_home_items(), w.get_home_index()),
        Liste::List => (w.get_list_items(), w.get_list_index()),
        Liste::Resume => (w.get_resume_items(), w.get_resume_index()),
        // (mit offener Tastatur stehen die Cover in einer Zeile, die man schiebt)
        Liste::Search => (w.get_search_items(), if w.get_search_keys() { ((-w.get_search_row_x() / 126.0) as i32).max(0) + 3 } else { w.get_search_index() }),
    }
}

/// Bilder um die Mitte der offenen Liste einsetzen, fehlende bestellen (das nächste zuerst), ferne hergeben
fn bilder_nachladen(w: &AppWindow) {
    use slint::Model;
    let offen = match w.get_screen() {
        s if s == Screen::Home as i32 => Some(Liste::Home),
        s if s == Screen::List as i32 => Some(Liste::List),
        s if s == Screen::Resume as i32 => Some(Liste::Resume),
        s if s == Screen::Search as i32 => Some(Liste::Search),
        _ => None,
    };
    BILDER.with_borrow_mut(|b| {
        let mut bestellen: Vec<String> = Vec::new();
        if !b.player.is_empty() {
            let player = b.player.clone();
            match b.holen(&player) {
                Some(bild) if !w.get_now_has_cover() => {
                    w.set_now_cover(bild);
                    w.set_now_has_cover(true);
                }
                Some(_) => {}
                None => bestellen.push(player),
            }
        }
        if let Some(liste) = offen {
            let (model, mitte) = zeilen(w, liste);
            let mitte = mitte.max(0) as usize;
            let mut nah: Vec<usize> = (mitte.saturating_sub(NAH)..(mitte + NAH + 1).min(model.row_count())).collect();
            nah.sort_by_key(|i| i.abs_diff(mitte));
            for i in nah {
                let Some(source) = b.quellen[liste as usize].get(i).filter(|s| !s.is_empty()).cloned() else { continue };
                let bild = b.holen(&source);
                match (bild, model.row_data(i)) {
                    (Some(bild), Some(mut zeile)) if !zeile.has_cover => {
                        (zeile.cover, zeile.has_cover) = (bild, true);
                        model.set_row_data(i, zeile);
                    }
                    (None, Some(zeile)) if !zeile.has_cover && !bestellen.contains(&source) => bestellen.push(source),
                    _ => {}
                }
            }
            for i in (0..model.row_count()).filter(|i| i.abs_diff(mitte) > FERN) {
                if let Some(mut zeile) = model.row_data(i).filter(|z| z.has_cover) {
                    (zeile.cover, zeile.has_cover) = (Image::default(), false);
                    model.set_row_data(i, zeile);
                }
            }
        }
        if let Some(covers) = &b.covers {
            covers.zeigen(bestellen);
        }
    });
}

/// Ein Bild ist da: in seine Kacheln und den Player
fn bild_da(w: &AppWindow, source: String, punkte: crate::covers::Bildpunkte) {
    use slint::Model;
    let bild = Image::from_rgba8(punkte);
    BILDER.with_borrow_mut(|b| {
        if b.player == source {
            w.set_now_cover(bild.clone());
            w.set_now_has_cover(true);
        }
        for liste in [Liste::Home, Liste::List, Liste::Resume, Liste::Search] {
            let (model, mitte) = zeilen(w, liste);
            for (i, _) in b.quellen[liste as usize].iter().enumerate().filter(|(i, s)| **s == source && i.abs_diff(mitte.max(0) as usize) <= FERN) {
                if let Some(mut zeile) = model.row_data(i).filter(|z| !z.has_cover) {
                    (zeile.cover, zeile.has_cover) = (bild.clone(), true);
                    model.set_row_data(i, zeile);
                }
            }
        }
        b.merken(source, bild);
    });
}

/// Dieselben Einträge wie bisher (nur Fortschritt, Punkt oder Bild anders)? Dann bleibt die Liste stehen, und nur
/// die geänderten Kacheln werden neu gesetzt. false: Die Liste muss neu aufgebaut werden.
fn gleiche_liste(liste: Liste, alt: &ModelRc<StageItem>, neu: &[StageData]) -> bool {
    use slint::Model;
    if alt.row_count() != neu.len() || !alt.iter().zip(neu).all(|(a, n)| a.name == n.name.as_str() && a.round == n.round) {
        return false;
    }
    BILDER.with_borrow_mut(|b| {
        let quellen = &mut b.quellen[liste as usize];
        quellen.resize(neu.len(), String::new());
        for (i, n) in neu.iter().enumerate() {
            let Some(vorher) = alt.row_data(i) else { continue };
            let mut zeile = stage_item(n);
            if quellen[i] == n.cover {
                (zeile.cover, zeile.has_cover) = (vorher.cover.clone(), vorher.has_cover);
            } else {
                quellen[i] = n.cover.clone();
            }
            if zeile != vorher {
                alt.set_row_data(i, zeile);
            }
        }
    });
    true
}

/// Höhe einer Zeile der Titelliste (`step` in app.slint)
const ZEILE: f32 = 66.0;

/// Vor der obersten sichtbaren Zeile kamen Lieder dazu oder weg: Um so viele Zeilen muss die offene Liste mit, damit unter
/// dem Finger dasselbe Lied bleibt (0: nichts zu erkennen)
fn rueckt(alt: &ModelRc<TrackRow>, neu: &[TrackRow], oben: usize) -> isize {
    let hier: Vec<_> = (oben..oben + 4).map_while(|n| alt.row_data(n)).map(|z| z.name).collect();
    let passt = |d: isize| hier.len() >= 3 && hier.iter().enumerate().all(|(n, name)| (oben + n).checked_add_signed(d).and_then(|n| neu.get(n)).is_some_and(|z| z.name == *name));
    if passt(0) {
        return 0;
    }
    let mut stellen = (-20..=20).filter(|d| passt(*d));
    match (stellen.next(), stellen.next()) {
        (Some(d), None) => d,
        _ => 0,
    }
}

/// Titelliste auffrischen, ohne die Zeilen neu anzulegen: Beim Spielen kommt das jede Sekunde, und liegt gerade ein
/// Finger auf einer Zeile, ginge sein Tippen sonst verloren. Zurück kommt sie nur, wenn es eine andere Liste ist.
fn zeilen_angleichen(alt: &ModelRc<TrackRow>, neu: Vec<TrackRow>) -> Option<Vec<TrackRow>> {
    if alt.row_count() != neu.len() {
        return Some(neu);
    }
    for (i, z) in neu.into_iter().enumerate() {
        if alt.row_data(i).as_ref() != Some(&z) {
            alt.set_row_data(i, z);
        }
    }
    None
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(items)))
}

/// Eine Kachel, noch ohne Bild
fn stage_item(d: &StageData) -> StageItem {
    let tile = d.tile.clone().unwrap_or(Tile::theme(""));
    let (fill, ink) = tile.colors.unwrap_or_default();
    StageItem {
        name: d.name.as_str().into(),
        cover: Image::default(),
        has_cover: false,
        round: d.round,
        progress: d.progress,
        done: d.done,
        fresh: d.fresh,
        sub: d.sub.as_str().into(),
        kind: d.kind.into(),
        mark: d.mark as i32,
        dim: d.dim,
        icon: tile.icon.into(),
        icon_solid: tile.solid,
        own_colors: tile.colors.is_some(),
        fill: slint::Color::from_argb_encoded(fill),
        ink: slint::Color::from_argb_encoded(ink),
    }
}

/// Eine neue Liste (die Bilder setzt danach `bilder_nachladen` ein)
fn stage(liste: Liste, items: Vec<StageData>) -> ModelRc<StageItem> {
    let zeilen = items.iter().map(stage_item).collect();
    BILDER.with_borrow_mut(|b| b.quellen[liste as usize] = items.into_iter().map(|d| d.cover).collect());
    model(zeilen)
}

/// Farb-Themes ohne Band hinter der Kopfzeile: die Schrift dort nimmt die Farbe für den Hintergrund (km-noband)
fn apply_band(w: &AppWindow) {
    let t = w.global::<T>();
    let theme = w.global::<Opt>().get_theme();
    let c = &crate::themes::find(&theme).colors;
    let col = slint::Color::from_argb_encoded;
    let plain = t.get_legacy() && !w.global::<Opt>().get_band();
    t.set_on_band(col(if plain { c.on_bg } else { c.on_band }));
    t.set_on_band_2(col(if plain { c.on_bg } else { c.on_band_2 }));
    let o = w.global::<Opt>();
    o.set_panel_ink(col(c.on_band_2));
    o.set_panel_btn_ink(col(c.on_band));
    o.set_light(crate::themes::find(&theme).light);
}

/// Farben und Bilder eines Themes setzen
fn apply_theme(w: &AppWindow, id: &str) {
    let theme = crate::themes::find(id);
    w.global::<Opt>().set_theme(theme.id.into());
    let c = &theme.colors;
    let t = w.global::<T>();
    let col = slint::Color::from_argb_encoded;
    t.set_night(col(c.night));
    t.set_night_2(col(c.night_2));
    t.set_night_3(col(c.night_3));
    t.set_night_4(col(c.night_4));
    t.set_shadow(col(c.shadow));
    t.set_cream(col(c.cream));
    t.set_ring(col(c.ring));
    t.set_ink(col(c.ink));
    t.set_lavender(col(c.lavender));
    t.set_apricot(col(c.apricot));
    t.set_apricot_shadow(col(c.apricot_shadow));
    t.set_moon(col(c.moon));
    t.set_rose(col(c.rose));
    t.set_on_bg(col(c.on_bg));
    t.set_overlay(col(c.overlay));
    t.set_band(col(c.band));
    t.set_on_band(col(c.on_band));
    t.set_on_band_2(col(c.on_band_2));
    t.set_btn(col(c.btn));
    t.set_on_btn(col(c.on_btn));
    t.set_tab_idle(col(c.tab_idle));
    t.set_on_pill(col(c.on_pill));
    t.set_range_track(col(c.range_track));
    t.set_row(col(c.row));
    t.set_on_row(col(c.on_row));
    t.set_sheet(col(c.sheet));
    t.set_seek(col(c.seek));
    t.set_on_seek(col(c.on_seek));
    t.set_lock_bg(col(c.lock_bg));
    t.set_lock_shade(col(c.lock_shade));
    t.set_lock_ink(col(crate::themes::lock_ink(c)));
    t.set_simple_edge(col(crate::themes::simple_edge(theme)));
    t.set_simple_play_ink(col(crate::themes::simple_play_ink(c)));
    t.set_accent_edge(col(crate::themes::accent_edge(c)));
    t.set_legacy(theme.legacy);
    let svg = |data: &[u8]| Image::load_from_svg_data(data).unwrap_or_default();
    t.set_background(crate::themes::background(theme.id).map(svg).unwrap_or_default());
    t.set_cover_placeholder(svg(theme.cover));
    t.set_mascot_sleeping(svg(theme.mascot));
}

/// Zeigt eine Meldung an (nur im Oberflächen-Thread)
pub fn apply_now(w: &AppWindow, msg: UiMsg) {
    gemessen(arbeit(&msg), || anzeigen(w, msg));
}

/// Für die Diagnose: Hängt die Oberfläche, soll sie wissen, wobei
fn gemessen(art: UiArbeit, tun: impl FnOnce()) {
    let seit = std::time::Instant::now();
    crate::diagnose::ui_stelle(UiStelle::Meldung);
    tun();
    crate::diagnose::ui_stelle(UiStelle::Sonstiges);
    crate::diagnose::ui_arbeit(art, seit.elapsed());
}

/// Die Kacheln der Startseite sind eingesetzt: Das nächste Bild zeigt sie
static STARTSEITE_DA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Für die Diagnose: Wann wird gezeichnet, wann geht das Bild an das Display? (Ohne Grafikeinheit meldet Slint das nicht)
pub fn zeichnen_melden(w: &AppWindow) {
    let ergebnis = w.window().set_rendering_notifier(|wann, _| match wann {
        slint::RenderingState::BeforeRendering => crate::diagnose::ui_stelle(UiStelle::Zeichnen),
        slint::RenderingState::AfterRendering => {
            if STARTSEITE_DA.load(std::sync::atomic::Ordering::Relaxed) {
                crate::startzeiten::marke(crate::startzeiten::Marke::Bild);
            }
            crate::diagnose::ui_stelle(UiStelle::Ausgabe);
        }
        _ => {}
    });
    if let Err(e) = ergebnis {
        log::debug!("Diagnose: Zeichnen wird nicht gemessen ({e})");
    }
}

/// Für die Diagnose: welche Art Arbeit eine Meldung macht
fn arbeit(msg: &UiMsg) -> UiArbeit {
    match msg {
        UiMsg::Home { .. } | UiMsg::Categories { .. } => UiArbeit::Start,
        UiMsg::List { .. } => UiArbeit::Liste,
        UiMsg::Resume(_) => UiArbeit::Weiterhoeren,
        UiMsg::Search(_) => UiArbeit::Suche,
        UiMsg::Now(_) => UiArbeit::Player,
        UiMsg::Cover(..) | UiMsg::Covers(_) => UiArbeit::Cover,
        UiMsg::Picture(_) => UiArbeit::Vollbild,
        UiMsg::Theme(_) | UiMsg::Look(_) => UiArbeit::Thema,
        UiMsg::Screen(_) => UiArbeit::Seite,
        _ => UiArbeit::Sonstiges,
    }
}

fn anzeigen(w: &AppWindow, msg: UiMsg) {
    match msg {
        UiMsg::Categories { icons, active } => {
            w.set_categories(model(icons));
            w.set_category(active as i32);
        }
        UiMsg::Covers(covers) => {
            BILDER.with_borrow_mut(|b| b.covers = Some(covers));
            bilder_nachladen(w);
        }
        UiMsg::Cover(source, punkte) => bild_da(w, source, punkte),
        UiMsg::Home { items, reset } => {
            STARTSEITE_DA.store(true, std::sync::atomic::Ordering::Relaxed);
            if reset || w.get_sorting() || !gleiche_liste(Liste::Home, &w.get_home_items(), &items) {
                let index = if reset { 0 } else { keep_index(&w.get_home_items(), w.get_home_index(), &items) };
                w.set_home_items(stage(Liste::Home, items));
                w.set_home_index(index);
                w.set_home_jump(w.get_home_jump().wrapping_add(1));
            }
            bilder_nachladen(w);
        }
        UiMsg::List { title, items, loading, reset } => {
            w.set_list_title(title.into());
            w.set_list_loading(loading);
            if reset || !gleiche_liste(Liste::List, &w.get_list_items(), &items) {
                let index = if reset { 0 } else { keep_index(&w.get_list_items(), w.get_list_index(), &items) };
                w.set_list_items(stage(Liste::List, items));
                w.set_list_index(index);
                w.set_list_jump(w.get_list_jump().wrapping_add(1));
            }
            bilder_nachladen(w);
        }
        UiMsg::Resume(items) => {
            if !gleiche_liste(Liste::Resume, &w.get_resume_items(), &items) {
                w.set_resume_items(stage(Liste::Resume, items));
                w.set_resume_index(0);
            }
            bilder_nachladen(w);
        }
        UiMsg::Now(n) => {
            let neu = BILDER.with_borrow_mut(|b| std::mem::replace(&mut b.player, n.cover.clone()) != n.cover);
            let bild = BILDER.with_borrow_mut(|b| b.holen(&n.cover));
            let (img, has) = (bild.clone().unwrap_or_default(), bild.is_some());
            let tile = n.tile.unwrap_or(Tile::theme(""));
            let (fill, ink) = tile.colors.unwrap_or_default();
            w.set_now_icon(tile.icon.into());
            w.set_now_icon_fill(slint::Color::from_argb_encoded(fill));
            w.set_now_icon_ink(slint::Color::from_argb_encoded(ink));
            w.set_now_active(n.active);
            w.set_now_state(n.state as i32);
            w.set_now_kind(n.kind as i32);
            w.set_now_album(n.album.into());
            w.set_now_track(n.track.into());
            w.set_now_cover(img);
            w.set_now_has_cover(has);
            w.set_now_progress(n.progress);
            w.set_now_position(n.position.into());
            w.set_now_duration(n.duration.into());
            w.set_now_live(n.live);
            w.set_now_counter(n.counter.into());
            w.set_tracks_total(n.total as i32);
            w.set_now_can_skip(n.can_skip);
            w.set_now_shuffle(match n.shuffle {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            });
            let current = n.track_index;
            let zeilen: Vec<TrackRow> = n.tracks.into_iter().enumerate().map(|(i, name)| TrackRow { name: name.into(), current: i == current }).collect();
            let y = w.get_track_list_y();
            let d = if w.get_track_list_open() { rueckt(&w.get_tracks(), &zeilen, (-y / ZEILE).max(0.0) as usize) } else { 0 };
            if let Some(neu) = zeilen_angleichen(&w.get_tracks(), zeilen) {
                w.set_tracks(model(neu));
            }
            if d != 0 {
                w.set_track_list_y((y - d as f32 * ZEILE).min(0.0));
            }
            w.set_track_index(current as i32);
            if neu {
                bilder_nachladen(w);
            }
        }
        UiMsg::Volume(v) => w.set_volume(i32::from(v)),
        UiMsg::VolumeMax(v) => w.set_volume_max(i32::from(v)),
        UiMsg::Speaking(name) => w.set_speaking(name.into()),
        UiMsg::Popup(text) => {
            w.set_popup_visible(text.is_some());
            w.set_popup_wait(text.as_deref() == Some(crate::app::STARTET_NOCH));
            w.set_popup_text(SharedString::from(text.unwrap_or_default()));
        }
        UiMsg::Screen(s) => {
            w.set_track_list_open(false);
            w.set_track_sorting(false);
            w.set_out_pick_open(false);
            w.set_power_dialog(false);
            w.set_screen(s as i32);
            bilder_nachladen(w);
        }
        UiMsg::DisplayOff(off) => w.set_display_off(off),
        UiMsg::Goodbye(on, reboot) => {
            w.set_goodbye_reboot(reboot);
            w.set_goodbye(on);
        }
        UiMsg::Picture(bild) => {
            w.set_picture_on(bild.is_some());
            w.set_picture(bild.map(|b| Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&b.rgba, b.breite, b.hoehe))).unwrap_or_default());
        }
        UiMsg::BoxName(name) => w.set_box_name(name.into()),
        UiMsg::Updating(on) => w.set_updating(on),
        UiMsg::SettingsTitle(t) => w.set_settings_title(t.into()),
        UiMsg::WifiOn(on) => w.set_wifi(on),
        UiMsg::Wifi(d) => {
            w.set_wifi_name(d.name.into());
            w.set_wifi_detail(d.detail.into());
            w.set_wifi_ip(d.ip.into());
            w.set_wifi_gateway(d.gateway.into());
            w.set_wifi_hint(d.hint.into());
            w.set_wifi_rows(model(
                d.rows
                    .into_iter()
                    .map(|n| NetRow { ssid: n.ssid.into(), bars: n.bars, secured: n.secured, current: n.current, saved: n.saved, detail: n.detail.into() })
                    .collect(),
            ));
        }
        UiMsg::WifiLoading(on) => w.set_wifi_loading(on),
        UiMsg::WifiForm { title, ssid, ask_ssid, secured } => {
            KEY_MODE.with(|m| m.set(0));
            w.set_keyboard(keyboard(0));
            w.set_form_title(title.into());
            w.set_form_ssid(ssid.into());
            w.set_form_password(SharedString::new());
            w.set_form_ask_ssid(ask_ssid);
            w.set_form_secured(secured);
            w.set_form_focus(if ask_ssid { 0 } else { 1 });
        }
        UiMsg::Bt { powered, paired, found, scanning } => {
            let rows = |list: Vec<BtData>| model(list.into_iter().map(bt_row).collect());
            w.set_bt_powered(powered);
            w.set_bt_paired(rows(paired));
            w.set_bt_found(rows(found));
            w.set_bt_scanning(scanning);
        }
        UiMsg::Output { field, state, choosable, battery, devices } => {
            if devices.is_empty() {
                w.set_out_pick_open(false);
            }
            w.set_out_devices(model(devices.into_iter().map(bt_row).collect()));
            w.set_out_field(field);
            w.set_out_state(state);
            w.set_out_choosable(choosable);
            w.set_out_battery(battery.map_or(-1, i32::from));
        }
        UiMsg::OutputWindow(open) => w.set_out_pick_open(open),
        UiMsg::Parents(link) => match link {
            Some(link) => {
                w.set_parents_qr(qr_image(&link.url));
                w.set_parents_url(link.url.into());
                w.set_parents_address(link.address.into());
                w.set_parents_code(link.code.into());
                w.set_parents_seconds(120);
                w.set_parents_visible(true);
            }
            None => {
                w.set_parents_visible(false);
                w.set_parents_url(SharedString::new());
                w.set_parents_qr(Image::default());
            }
        },
        UiMsg::Busy(text) => w.set_busy_text(text.into()),
        UiMsg::Wps(seconds) => w.set_wps_seconds(seconds as i32),
        UiMsg::Ha(view) => {
            use crate::ha::View;
            let (stage, client, scopes, extra, code, key, seconds) = match view {
                View::Hidden => (0, String::new(), String::new(), String::new(), String::new(), String::new(), 0),
                View::Waiting { seconds, fingerprint } => (1, String::new(), String::new(), String::new(), String::new(), fingerprint, seconds),
                View::Approve { client, scopes, extra, seconds, fingerprint } => {
                    (2, client, scope_text(&scopes), scope_text(&extra), String::new(), fingerprint, seconds)
                }
                View::Code { client, code, scopes, seconds, fingerprint } => {
                    let spaced = if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]) } else { code };
                    (3, client, scope_text(&scopes), String::new(), spaced, fingerprint, seconds)
                }
            };
            w.set_ha_client(client.into());
            w.set_ha_scopes(scopes.into());
            w.set_ha_extra(extra.into());
            w.set_ha_code(code.into());
            w.set_ha_key(key_lines(&key).into());
            w.set_ha_seconds(seconds as i32);
            w.set_ha_stage(stage);
        }
        UiMsg::HaMessage { title, text, seconds } => {
            w.set_ha_msg_title(title.into());
            w.set_ha_msg_text(text.into());
            w.set_ha_msg_seconds(seconds as i32);
            w.set_ha_msg_visible(true);
        }
        UiMsg::Setup(d) => {
            // (QR-Code nur neu zeichnen, wenn sich der Link ändert)
            if w.get_setup_url().as_str() != d.url {
                w.set_setup_qr(if d.url.is_empty() { Image::default() } else { qr_image(&d.url) });
                w.set_setup_url(d.url.into());
            }
            w.set_setup_wifi(d.wifi.into());
            w.set_setup_update(d.update);
            w.set_setup_update_text(d.update_text.into());
            w.set_setup_phone(d.phone);
            w.set_setup_spotify_ok(d.spotify_ok);
            w.set_setup_spotify_text(d.spotify_text.into());
            w.set_setup_items(d.items as i32);
            w.set_setup_address(d.address.into());
            w.set_setup_code(d.code.into());
            w.set_setup_step(d.step);
        }
        UiMsg::SetupName(name) => {
            KEY_MODE.with(|m| m.set(0));
            w.set_keyboard(keyboard(0));
            w.set_setup_name(name.into());
            w.set_form_focus(2);
        }
        UiMsg::Theme(id) => {
            apply_theme(w, id);
            apply_band(w);
        }
        UiMsg::Look(l) => {
            let o = w.global::<Opt>();
            o.set_simple(l.simple);
            o.set_speech(l.speech);
            if l.simple {
                w.set_track_list_open(false);
                w.set_track_sorting(false);
            }
            o.set_stage(l.stage);
            o.set_auto_read(l.auto_read);
            o.set_scrollbar(l.scrollbar);
            o.set_band(l.header_band);
            o.set_panel(l.player_panel);
            o.set_player_stops(l.player_stops);
            o.set_list_hold(l.list_hold.as_millis() as i64);
            o.set_settings_hold(l.settings_hold.as_millis() as i64);
            let (before, after) = l.parents_countdown.split_once("{s}").unwrap_or((l.parents_countdown.as_str(), ""));
            o.set_parents_before(before.into());
            o.set_parents_after(after.into());
            o.set_parents_title(l.parents_title.into());
            o.set_parents_hint(l.parents_hint.into());
            o.set_parents_close(l.parents_close.into());
            apply_band(w);
        }
        UiMsg::TrackSortable(an) => w.set_track_sortable(an),
        UiMsg::TrackSorting(an) => w.set_track_sorting(an),
        UiMsg::SearchOn { search, sort } => {
            w.set_search_on(search);
            w.set_sort_on(sort);
        }
        UiMsg::Sorting(on) => w.set_sorting(on),
        UiMsg::Kreuze(da) => w.set_home_crosses(model(da)),
        UiMsg::Toast(text) => w.set_toast_text(text.into()),
        UiMsg::Search(v) => {
            let index = match v.at {
                Some(i) => (i as i32).clamp(0, v.items.len().saturating_sub(1) as i32),
                None => keep_index(&w.get_search_items(), w.get_search_index(), &v.items),
            };
            // (die Tastatur nur neu aufbauen, wenn sich ihre Tasten ändern: sonst verlöre sie den Finger)
            let kind = format!("{}|{}", v.digits, v.action);
            if w.get_search_keys_kind() != kind.as_str() {
                w.set_search_keyboard(search_keyboard(v.digits, &v.action));
                w.set_search_keys_kind(kind.into());
            }
            w.set_search_field_on(v.field);
            w.set_search_title(v.title.into());
            w.set_search_mode(v.mode.into());
            w.set_search_placeholder(v.placeholder.into());
            w.set_search_text(v.text.into());
            w.set_search_keys(v.keys);
            w.set_search_hint(v.hint.into());
            w.set_search_label(v.label.into());
            w.set_search_button_text(v.button.into());
            w.set_search_button_on(v.button_on);
            w.set_search_sortable(v.sortable);
            w.set_search_nr(v.nr);
            let bleibt = v.at.is_none() && !w.get_sorting() && gleiche_liste(Liste::Search, &w.get_search_items(), &v.items);
            if !bleibt {
                w.set_search_items(stage(Liste::Search, v.items));
                w.set_search_index(index);
            }
            if v.at.is_some() {
                w.set_search_row_x(0.0);
            }
            if !bleibt {
                w.set_search_jump(w.get_search_jump().wrapping_add(1));
            }
            bilder_nachladen(w);
        }
        UiMsg::Playtime(v) => {
            w.set_lock_visible(v.locked);
            w.set_lock_quiet(v.quiet);
            w.set_lock_heading(v.heading.into());
            w.set_lock_sub(v.sub.into());
            w.set_lock_clock(v.clock.into());
            w.set_lock_clock_hint(v.clock_hint);
            w.set_chip_visible(v.chip.is_some());
            let m = v.chip.unwrap_or(0);
            w.set_chip_minutes(m as i32);
            // (Stufen wie im Fork: ab 10 Minuten Akzent, unter 5 rot)
            w.set_chip_level(if m < 5 { 2 } else if m <= 10 { 1 } else { 0 });
        }
    }
}

/// Bildschirmtastatur: schreibt in das gewählte Feld (nur im Oberflächen-Thread)
fn key_pressed(w: &AppWindow, value: &str) {
    let mode = KEY_MODE.with(Cell::get);
    let set_mode = |m: u8| {
        KEY_MODE.with(|c| c.set(m));
        w.set_keyboard(keyboard(m));
    };
    match value {
        // wie am Handy: einmal tippen = ein großer Buchstabe, zweimal = dauerhaft groß, dann wieder klein
        "SHIFT" => set_mode(next_shift_mode(mode)),
        "ALT" => set_mode(2),
        "ABC" => set_mode(0),
        _ if mode == 1 && value != "BKSP" => {
            set_mode(0);
            type_key(w, value);
        }
        _ => type_key(w, value),
    }
}

/// Ebene nach einem Tipp auf ⇧
fn next_shift_mode(mode: u8) -> u8 {
    match mode {
        0 | 2 => 1,
        1 => 3,
        _ => 0,
    }
}

/// Schreibt eine Taste in das gewählte Feld
fn type_key(w: &AppWindow, value: &str) {
    match value {
        _ if w.get_form_focus() == 2 => {
            // Name der Box (Einrichtung)
            let mut text = w.get_setup_name().to_string();
            if value == "BKSP" {
                text.pop();
            } else if text.chars().count() < 30 {
                text.push_str(value);
            }
            w.set_setup_name(text.into());
        }
        _ => {
            let ssid = w.get_form_focus() == 0 && w.get_form_ask_ssid();
            let mut text = if ssid { w.get_form_ssid().to_string() } else { w.get_form_password().to_string() };
            if value == "BKSP" {
                text.pop();
            } else if (ssid && text.len() + value.len() <= 32) || (!ssid && text.chars().count() < 64) {
                text.push_str(value);
            }
            if ssid { w.set_form_ssid(text.into()) } else { w.set_form_password(text.into()) }
        }
    }
}

/// Verbindet die Knöpfe der Oberfläche mit dem Kern
pub fn bind(w: &AppWindow, tx: UnboundedSender<Command>) {
    let send = move |c: Command| {
        let _ = tx.send(c);
    };
    macro_rules! on {
        ($setter:ident, |$($arg:ident),*| $cmd:expr) => {{
            let send = send.clone();
            w.$setter(move |$($arg),*| send($cmd));
        }};
    }
    let weak = w.as_weak();
    w.on_cover_seen(move || {
        // (gleich danach: hier rechnet Slint gerade noch an der Liste)
        let weak = weak.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(w) = weak.upgrade() {
                gemessen(UiArbeit::Cover, || bilder_nachladen(&w));
            }
        });
    });
    on!(on_category_chosen, |i| Command::Category(i.max(0) as usize));
    on!(on_home_open, |i| Command::OpenHome(i.max(0) as usize));
    on!(on_list_open, |i| Command::OpenList(i.max(0) as usize));
    on!(on_resume_open, |i| Command::OpenResume(i.max(0) as usize));
    on!(on_resume_page, | | Command::ResumePage);
    on!(on_say, |t| Command::Say(t.to_string()));
    on!(on_back, | | Command::Back);
    on!(on_open_player, | | Command::OpenPlayer);
    on!(on_stop, | | Command::Stop);
    on!(on_toggle_play, | | Command::TogglePlay);
    on!(on_next_track, | | Command::Next);
    on!(on_prev_track, | | Command::Prev);
    on!(on_seek_by, |s| Command::SeekBy(i64::from(s)));
    on!(on_seek_to, |f| Command::SeekTo(f));
    on!(on_volume_step, |d| Command::Volume(d));
    on!(on_track_chosen, |i| Command::Track(i.max(0) as usize));
    on!(on_settings, | | Command::Settings);
    on!(on_wake, | | Command::Wake);
    on!(on_popup_ok, | | Command::PopupOk);
    on!(on_settings_tile, |i| Command::SettingsTile(i.max(0) as usize));
    on!(on_power, |reboot| Command::Power(reboot));
    on!(on_wifi_scan, | | Command::WifiScan);
    on!(on_wifi_row, |i| Command::WifiRow(i.max(0) as usize));
    on!(on_wifi_add, | | Command::WifiAdd);
    on!(on_wifi_wps, | | Command::WifiWps);
    on!(on_wps_cancel, | | Command::WpsCancel);
    on!(on_wifi_change, |i| Command::WifiChange(i.max(0) as usize));
    on!(on_wifi_forget, |id| Command::WifiForget(id.to_string()));
    on!(on_bt_power, |on| Command::BtPower(on));
    on!(on_bt_scan, | | Command::BtScan);
    on!(on_bt_pair, |i| Command::BtPair(i.max(0) as usize));
    on!(on_bt_remove, |id| Command::BtRemove(id.to_string()));
    on!(on_output_open, | | Command::OutputOpen);
    on!(on_bt_choose, |mac| Command::BtChoose(mac.to_string()));
    on!(on_output_pick, |mac| Command::OutputPick(mac.to_string()));
    on!(on_shuffle, | | Command::Shuffle);
    on!(on_parents_close, | | Command::ParentsClose);
    on!(on_ha_decide, |all| Command::HaDecide(all));
    on!(on_ha_cancel, | | Command::HaCancel);
    on!(on_setup_next, | | Command::SetupNext);
    on!(on_setup_prev, | | Command::SetupPrev);
    on!(on_setup_choose_wifi, | | Command::SetupWifi);
    on!(on_setup_new_qr, | | Command::SetupQr);
    on!(on_search, | | Command::Search);
    on!(on_search_field, | | Command::SearchField);
    on!(on_search_key, |k| Command::SearchKey(k.to_string()));
    on!(on_search_open, |i, nr| Command::SearchTap(i.max(0) as usize, nr));
    on!(on_search_button, | | Command::SearchButton);
    on!(on_search_seen, |i| Command::SearchNearEnd(i.max(0) as usize));
    on!(on_list_seen, |i| Command::ListNearEnd(i.max(0) as usize));
    on!(on_sort_start, |i| Command::SortStart(i.max(0) as usize));
    on!(on_home_cross, |i| Command::Wegnehmen(i.max(0) as usize));
    on!(on_home_no_cross, |i| Command::KeinKreuz(i.max(0) as usize));
    on!(on_sort_seen, | | Command::SortSeen);
    on!(on_sort_move, |a, b| Command::SortMove(a.max(0) as usize, b.max(0) as usize));
    on!(on_sort_done, | | Command::SortDone);
    on!(on_sort_reset, | | Command::SortReset);
    on!(on_lock_say, | | Command::LockSay);
    on!(on_track_held, | | Command::TrackHeld);
    on!(on_list_held, | | Command::ListHeld);
    {
        let (send, weak) = (send.clone(), w.as_weak());
        w.on_track_move(move |von, nach| {
            let (von, nach) = (von.max(0) as usize, nach.max(0) as usize);
            // (gleich hier umstellen: Bis die Box antwortet, spränge die Zeile sonst kurz zurück)
            if let Some(w) = weak.upgrade() {
                let mut zeilen: Vec<TrackRow> = w.get_tracks().iter().collect();
                if von < zeilen.len() && nach < zeilen.len() {
                    let z = zeilen.remove(von);
                    zeilen.insert(nach, z);
                    zeilen_angleichen(&w.get_tracks(), zeilen);
                }
            }
            send(Command::TrackMove(von, nach));
        });
    }
    {
        let send = send.clone();
        let weak = w.as_weak();
        w.on_setup_name_done(move || {
            if let Some(w) = weak.upgrade() {
                send(Command::SetupName(w.get_setup_name().to_string()));
            }
        });
    }
    {
        let send = send.clone();
        let weak = w.as_weak();
        w.on_wifi_submit(move || {
            if let Some(w) = weak.upgrade() {
                send(Command::WifiSubmit { ssid: w.get_form_ssid().to_string(), password: w.get_form_password().to_string() });
            }
        });
    }
    let weak = w.as_weak();
    w.on_key_pressed(move |v| {
        if let Some(w) = weak.upgrade() {
            key_pressed(&w, &v);
        }
    });
    w.set_keyboard(keyboard(0));
}

#[cfg(test)]
mod keyboard_tests {
    use super::{keyboard, next_shift_mode};
    use slint::Model;

    /// Name der Box, WLAN-Name und -Passwort: alle deutschen Buchstaben, klein wie groß; jede Reihe gleich breit
    #[test]
    fn tastatur_hat_umlaute_und_eszett() {
        for (mode, umlaute) in [(0, "äöüß"), (1, "ÄÖÜß"), (3, "ÄÖÜß")] {
            let reihen: Vec<Vec<_>> = keyboard(mode).iter().map(|r| r.keys.iter().collect()).collect();
            for c in umlaute.chars() {
                assert!(reihen.iter().flatten().any(|k| k.value == c.to_string() && k.label == c.to_string()), "{c} fehlt (Ebene {mode})");
            }
            let breite = |i: usize| reihen[i].iter().map(|k| k.wide).sum::<f32>();
            assert_eq!((breite(0), breite(1), breite(2)), (11.0, 11.0, 11.0));
        }
    }

    #[test]
    fn shift_like_a_phone() {
        // klein → ein großer Buchstabe → dauerhaft groß → klein; aus Zahlen direkt zu einem großen Buchstaben
        assert_eq!(next_shift_mode(0), 1);
        assert_eq!(next_shift_mode(1), 3);
        assert_eq!(next_shift_mode(3), 0);
        assert_eq!(next_shift_mode(2), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offene_titelliste_bleibt_unter_dem_finger() {
        let zeilen = |von: usize, bis: usize| (von..=bis).map(|n| TrackRow { name: format!("Lied {n}").into(), current: false }).collect::<Vec<_>>();
        let da = model(zeilen(1, 40));
        let mit = |mut l: Vec<TrackRow>, n: usize| {
            l.insert(n, TrackRow { name: "Neu".into(), current: false });
            l
        };
        assert_eq!(rueckt(&da, &mit(zeilen(1, 40), 0), 20), 1, "vorn dazu");
        assert_eq!(rueckt(&da, &mit(zeilen(1, 40), 30), 20), 0, "weiter hinten dazu");
        assert_eq!(rueckt(&da, &zeilen(3, 40), 20), -2, "vorn weg");
        assert_eq!(rueckt(&da, &zeilen(100, 140), 20), 0, "ganz anders");
        assert_eq!(rueckt(&model(vec![]), &zeilen(1, 4), 0), 0);
    }

    #[test]
    fn titelzeilen_bleiben_stehen() {
        let zeilen = |namen: &[&str], laeuft: usize| namen.iter().enumerate().map(|(i, n)| TrackRow { name: (*n).into(), current: i == laeuft }).collect::<Vec<_>>();
        let da = model(zeilen(&["Eins", "Zwei", "Drei"], 0));
        // der nächste Titel läuft: dieselbe Liste, nur zwei Zeilen anders
        assert!(zeilen_angleichen(&da, zeilen(&["Eins", "Zwei", "Drei"], 1)).is_none());
        assert_eq!(da.iter().map(|z| z.current).collect::<Vec<_>>(), [false, true, false]);
        // anderes Album
        assert!(zeilen_angleichen(&da, zeilen(&["A", "B", "C"], 0)).is_none());
        assert_eq!(da.row_data(2).unwrap().name, "C");
        assert_eq!(zeilen_angleichen(&da, zeilen(&["A"], 0)).unwrap().len(), 1);
    }
}
