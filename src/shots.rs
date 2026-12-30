//! Display-Prüfung ohne Display: `zepobox --screenshots ORDNER` zeichnet alle Seiten mit erfundenen Daten
//! in den Größen 800×480 und 1024×600 als PNG. Läuft auch ohne Bildschirm (z. B. in GitHub Actions).

use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, PhysicalSize, PlatformError, Rgb8Pixel};

use crate::AppWindow;
use crate::ha::View;
use crate::config::DisplayConfig;
use crate::ui::{BtData, LockView, Mark, NetData, NowData, NowKind, NowState, Screen, SearchView, SetupData, StageData, Tile, UiMsg, WifiData, apply_now};

struct ShotPlatform {
    window: Rc<MinimalSoftwareWindow>,
}

impl Platform for ShotPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }
}

/// Wie die MuPiBox: gebaut für 800 × 480, größere Displays bekommen mehr Rand
const SIZES: [(u32, u32); 2] = [(800, 480), (1024, 600)];

/// `only`: nur Szenen, deren Name eines dieser Worte enthält (leer: alle)
pub fn run(dir: &Path, only: &[String]) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(ShotPlatform { window: window.clone() })).map_err(|e| anyhow::anyhow!("{e}"))?;
    let ui = AppWindow::new()?;
    ui.show()?;

    let mut written = 0;
    for (w, h) in SIZES {
        window.set_size(PhysicalSize::new(w, h));
        for (name, msgs) in scenes() {
            if !only.is_empty() && !only.iter().any(|o| format!("{w}x{h}-{name}").contains(o.as_str())) {
                continue;
            }
            // Jede Szene beginnt vom Grundzustand
            ui.set_ha_msg_visible(false);
            apply_now(&ui, UiMsg::Ha(View::Hidden));
            apply_now(&ui, UiMsg::Playtime(LockView::default()));
            apply_now(&ui, UiMsg::Theme(crate::themes::DEFAULT));
            for msg in base().into_iter().chain(msgs) {
                apply_now(&ui, msg);
            }
            ui.set_track_list_open(name.ends_with("titelliste"));
            // (Fenster über den Seiten: nur in ihrer Szene)
            ui.set_power_dialog(name.ends_with("ausschalten"));
            ui.set_confirm_kind(if name == "wlan-loeschen" { 1 } else { 0 });
            ui.set_confirm_text(if name == "wlan-loeschen" { "„Nachbar-WLAN“ löschen?".into() } else { "".into() });
            ui.set_form_password(if name == "wlan-passwort" { "geheim12".into() } else { "".into() });
            let path = dir.join(format!("{w}x{h}-{name}.png"));
            // (der Finger liegt so lange auf dem Cover; die Haltezeit der Szene ist eine Sekunde)
            let halten = [("player-ring-voll", 120), ("player-ring-halb", 500)].into_iter().find(|(n, _)| *n == name);
            let (position, button) = (slint::LogicalPosition::new(190.0, 270.0), slint::platform::PointerEventButton::Left);
            if let Some((_, ms)) = halten {
                // (einmal vorher zeichnen: Erst dann gibt es die Seite, auf die der Finger drückt)
                render(&window, w, h, &path)?;
                window.dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
                let bis = std::time::Instant::now() + std::time::Duration::from_millis(ms);
                while std::time::Instant::now() < bis {
                    slint::platform::update_timers_and_animations();
                    std::thread::sleep(std::time::Duration::from_millis(4));
                }
            }
            render(&window, w, h, &path)?;
            if halten.is_some() {
                window.dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
            }
            written += 1;
        }
    }
    println!("{written} Bilder in {}", dir.display());
    Ok(())
}

fn render(window: &MinimalSoftwareWindow, w: u32, h: u32, path: &PathBuf) -> anyhow::Result<()> {
    slint::platform::update_timers_and_animations();
    let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; (w * h) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, w as usize);
    });
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, w, h);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    let bytes: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    writer.write_image_data(&bytes)?;
    Ok(())
}

fn picture(scene: &str, anlass: crate::bilder::Anlass) -> UiMsg {
    UiMsg::Picture(crate::bilder::malen(scene, None, "Lumis Box", anlass, 800, 480))
}

fn cover(n: usize) -> String {
    format!("fixtures/covers/cover-{n}.svg")
}

fn stage(names: &[(&str, usize)], round: bool) -> Vec<StageData> {
    names.iter().map(|(name, c)| StageData { name: name.to_string(), cover: cover(*c), round, ..StageData::default() }).collect()
}

fn home() -> Vec<StageData> {
    stage(&[("Lumi", 1), ("Tilo", 2), ("Professorin Pimpelbart", 3), ("Nuri", 4), ("Ivo", 5), ("Sami", 6)], true)
}

fn now(kind: &str) -> NowData {
    let mut n = NowData {
        active: true,
        state: NowState::Playing,
        kind: NowKind::Cover,
        album: "Lumi 1: Der Mondgarten".into(),
        track: "03 Kapitel 3".into(),
        cover: cover(1),
        progress: 0.38,
        position: "2:32".into(),
        duration: "6:40".into(),
        counter: "3 / 8".into(),
        tracks: (1..=8).map(|n| format!("{n:02} Kapitel {n}")).collect(),
        track_index: 2,
        total: 8,
        can_skip: true,
        ..NowData::default()
    };
    if kind == "radio" {
        n = NowData {
            active: true,
            state: NowState::Playing,
            kind: NowKind::Radio,
            album: "Beispiel-Radio".into(),
            track: "Ein erfundenes Lied".into(),
            live: true,
            ..NowData::default()
        };
    }
    n
}

/// Angetippt, noch nichts zu hören
fn laedt(kind: &str) -> UiMsg {
    UiMsg::Now(NowData { state: NowState::Loading, progress: 0.0, position: String::new(), duration: String::new(), ..now(kind) })
}

/// Aussehen ab Werk, einzelnes geändert
fn look(change: impl FnOnce(&mut DisplayConfig)) -> UiMsg {
    let mut d = DisplayConfig::default();
    change(&mut d);
    UiMsg::Look(Box::new(crate::app::look(&d, true)))
}

fn base() -> Vec<UiMsg> {
    vec![
        look(|_| {}),
        UiMsg::SearchOn { search: false, sort: false },
        UiMsg::Sorting(false),
        UiMsg::Kreuze(Vec::new()),
        UiMsg::Toast(String::new()),
        UiMsg::Categories { icons: vec![0, 1, 2], active: 0 },
        UiMsg::Home { items: home(), reset: true },
        UiMsg::Now(NowData::default()),
        UiMsg::Volume(40),
        UiMsg::Speaking(String::new()),
        UiMsg::Popup(None),
        UiMsg::DisplayOff(false),
        UiMsg::Goodbye(false, false),
        UiMsg::Updating(false),
        UiMsg::Picture(None),
        UiMsg::Parents(None),
        UiMsg::Busy(String::new()),
        UiMsg::Wps(0),
        UiMsg::Output { field: false, state: 0, choosable: false, battery: None, devices: vec![] },
        UiMsg::Screen(Screen::Home),
    ]
}

fn wifi() -> WifiData {
    let net = |ssid: &str, bars, current, saved, detail: &str| NetData { ssid: ssid.into(), bars, secured: true, current, saved, detail: detail.into() };
    WifiData {
        name: "Beispiel-WLAN".into(),
        detail: "Signal sehr gut".into(),
        ip: "192.168.178.42".into(),
        gateway: "192.168.178.1".into(),
        rows: vec![
            net("Beispiel-WLAN", 4, true, true, ""),
            net("Nachbar-WLAN", 2, false, true, ""),
            NetData { ssid: "Gast".into(), bars: 1, secured: false, current: false, saved: false, detail: String::new() },
        ],
        hint: String::new(),
    }
}

fn headphones(connected: bool) -> Vec<BtData> {
    vec![BtData { name: "Beispiel-Kopfhörer".into(), mac: "00:11:22:33:44:55".into(), connected, busy: false, ..BtData::default() }]
}

/// Kacheln in „Hören mit“: die Box und ein Kopfhörer, der spielt
fn hoeren_mit(anders: impl Fn(&mut Vec<BtData>)) -> Vec<BtData> {
    let mut d = vec![BtData { name: "Box".into(), ..BtData::default() }, BtData { battery: Some(80), ..headphones(true).remove(0) }];
    anders(&mut d);
    d
}

fn fenster_hoeren_mit(state: i32, devices: Vec<BtData>) -> Vec<UiMsg> {
    let battery = devices.iter().find_map(|d| d.battery);
    vec![UiMsg::Output { field: true, state, choosable: true, battery, devices }, UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player), UiMsg::OutputWindow(true)]
}

/// Erfundener Schlüssel für die Bilder (vier Zeichen je Gruppe wie in der Eltern-App)
const KEY: &str = "3f2a 9c41 d0b7 5e88 a1c6 7f30 2b9d e4a5 0c7e 81f2 46ad 9b13 c5e0 7a2f d816 3e94";

/// Ein Schritt der Einrichtung (erfundene Adresse)
fn setup(step: i32, change: impl FnOnce(&mut SetupData)) -> Vec<UiMsg> {
    let mut d = SetupData {
        step,
        wifi: "Beispiel-WLAN".into(),
        update: 1,
        update_text: "Die Box ist auf dem neuesten Stand.".into(),
        spotify_text: "noch nicht eingerichtet".into(),
        address: "192.168.178.42".into(),
        code: "482 913".into(),
        ..SetupData::default()
    };
    change(&mut d);
    vec![UiMsg::Setup(d), UiMsg::Screen(Screen::Setup)]
}

fn setup_scenes() -> Vec<(&'static str, Vec<UiMsg>)> {
    let qr = format!("http://192.168.178.42/#login={}", "0".repeat(64));
    vec![
        ("einrichtung-willkommen", setup(0, |_| {})),
        ("einrichtung-wlan", setup(1, |d| d.wifi.clear())),
        ("einrichtung-wlan-verbunden", setup(1, |_| {})),
        ("einrichtung-wps", [setup(1, |d| d.wifi.clear()), vec![UiMsg::Wps(87)]].concat()),
        ("einrichtung-name", [vec![UiMsg::SetupName("ZePoBox".into())], setup(2, |_| {})].concat()),
        (
            "einrichtung-update",
            setup(3, |d| {
                d.update = 2;
                d.update_text = "Neue Version wird geladen.\nDie Box startet danach von selbst neu (5–15 Minuten).".into();
            }),
        ),
        ("einrichtung-handy", setup(4, |d| d.url = qr.clone())),
        (
            "einrichtung-handy-verbunden",
            setup(4, |d| {
                d.phone = true;
                d.spotify_ok = true;
                d.spotify_text = "verbunden".into();
                d.items = 12;
            }),
        ),
        ("einrichtung-fertig", setup(5, |_| {})),
    ]
}

/// Suche am Display: Start, Tippen, Treffer, Eintrags- und Künstlerseite, Sortieren
fn search_scenes() -> Vec<(&'static str, Vec<UiMsg>)> {
    let tile = |name: &str, icon: &'static str| StageData { name: name.into(), tile: Some(Tile::theme(icon)), round: true, ..StageData::default() };
    let note = "M9 18V6l11-2v12";
    let plus = "M12 5v14M5 12h14";
    let mut hits = stage(&[("Lumi", 1), ("Lumi 1: Der Mondgarten", 1), ("Lumi 9: Neue Folge", 3), ("Lummerland-Lied", 4), ("Lumi und Freunde", 5), ("Lumi 12", 6), ("Lumi 13", 2)], false);
    hits[0].round = true;
    for (h, (sub, mark)) in hits.iter_mut().zip([("Künstler", Mark::None), ("Lumi", Mark::None), ("Album · Lumi", Mark::Plus), ("Song · Die Probesinger", Mark::Star), ("Album · Lumi", Mark::Check), ("Album · Lumi", Mark::Star), ("Album · Lumi", Mark::Star)]) {
        (h.sub, h.mark) = (sub.into(), mark);
        h.kind = if sub.starts_with("Song") { "Song" } else if sub.starts_with("Künstler") { "" } else { "Album" };
    }
    let field = SearchView { field: true, placeholder: "Was möchtest du hören?".into(), at: Some(0), ..SearchView::default() };
    let start = SearchView { items: vec![tile("Einträge verwalten", plus), tile("Spotify", note), tile("Playlists", note), tile("Podcasts", note)], sortable: true, ..field.clone() };
    let typing = SearchView { text: "LUM".into(), keys: true, items: hits.clone(), ..field.clone() };
    let action = |name: &str, colors, dim| StageData { name: name.into(), tile: Some(Tile { icon: plus, colors, solid: false }), dim, ..StageData::default() };
    let mut entry = stage(&[("Lumi 12", 6)], false);
    entry[0].sub = "Album · Lumi".into();
    entry[0].kind = "Album";
    entry.push(action("Wünschen", Some((0xfff5b301, 0xff2a1d00)), false));
    entry.push(action("Songs", None, true));
    let mut ja = action("Ja, entfernen", Some((0xffd94848, 0xffffffff)), false);
    ja.tile = Some(Tile { icon: "M6 6l12 12M18 6 6 18", colors: Some((0xffd94848, 0xffffffff)), solid: false });
    let mut eigene = hits[1..].to_vec();
    eigene.iter_mut().for_each(|e| (e.mark, e.dim) = (Default::default(), false));
    let show = |v: SearchView| vec![UiMsg::SearchOn { search: true, sort: true }, UiMsg::Search(Box::new(v)), UiMsg::Screen(Screen::Search)];
    vec![
        ("start-mit-lupe", vec![UiMsg::SearchOn { search: true, sort: true }]),
        ("start-mit-lupe-laeuft", vec![UiMsg::SearchOn { search: true, sort: true }, UiMsg::Now(now("spotify"))]),
        ("wegnehmen", vec![UiMsg::Kreuze(vec![true, false, true]), UiMsg::Sorting(true)]),
        (
            "wegnehmen-eltern",
            vec![UiMsg::Kreuze(vec![true, false, true]), UiMsg::Sorting(true), UiMsg::Toast("Das haben deine Eltern ausgesucht.\nFrag sie, wenn es weg soll.".into())],
        ),
        (
            "wegnehmen-auswahl",
            show(SearchView { title: "Was soll weg?".into(), label: "Das andere haben deine Eltern ausgesucht.".into(), items: eigene, at: Some(0), ..SearchView::default() }),
        ),
        (
            "wegnehmen-frage",
            show(SearchView { title: "Entfernen?".into(), items: vec![entry[0].clone(), ja], at: Some(0), ..SearchView::default() }),
        ),
        ("sortieren", vec![UiMsg::SearchOn { search: true, sort: true }, UiMsg::Sorting(true)]),
        ("suche", show(start)),
        ("suche-tippen", show(typing.clone())),
        ("suche-spotify", show(SearchView { mode: "Spotify".into(), text: "BANDE".into(), action: "Suchen".into(), digits: true, ..typing })),
        ("suche-leer", show(SearchView { mode: "Spotify".into(), keys: true, action: "Suchen".into(), hint: "Tippe die ersten Buchstaben ein.".into(), ..field.clone() })),
        ("suche-treffer", show(SearchView { text: "LUM".into(), items: hits.clone(), at: Some(2), ..field })),
        ("suche-eintrag", show(SearchView { title: "Lumi 12".into(), items: entry, at: Some(1), ..SearchView::default() })),
        (
            "suche-kuenstler",
            [
                show(SearchView { title: "Professorin Pimpelbart".into(), items: hits[1..].to_vec(), button: "Alles wünschen".into(), button_on: true, at: Some(1), ..SearchView::default() }),
                vec![UiMsg::Toast("Wunsch gesendet: Lumi 12".into())],
            ]
            .concat(),
        ),
    ]
}

/// Einfache Ansicht: Einträge, zwei davon ohne Bild (eigene Zeichnung)
fn einfach_start() -> Vec<StageData> {
    let mut l = home();
    for i in [2, 3] {
        (l[i].cover, l[i].tile) = (String::new(), Some(crate::app::zeichnung(&l[i].name)));
    }
    l
}

/// Einfache Ansicht (alle Szenen heißen „einfach-…“)
fn einfach_scenes() -> Vec<(String, Vec<UiMsg>)> {
    let an = || look(|d| d.simple_view = true);
    let rest = |m| UiMsg::Playtime(LockView { chip: Some(m), ..LockView::default() });
    let liste = |items: Vec<StageData>| UiMsg::List { title: "Lumi".into(), items, loading: false, reset: true };
    let mut folgen = stage(&[("Folge 3: Der Mond hat Schluckauf", 6), ("Folge 2", 6), ("Folge 1", 6)], false);
    (folgen[0].progress, folgen[1].done, folgen[0].fresh) = (0.4, true, true);
    let ohne_bild = NowData { cover: String::new(), tile: Some(crate::app::zeichnung("Nuri")), can_skip: false, ..now("spotify") };
    let popup = "Spotify ist mit keinem Konto verbunden.\nEltern: in der Spotify-App das Gerät „ZePoBox“ wählen.";
    let mut list: Vec<(&str, Vec<UiMsg>)> = vec![
        ("start", vec![an(), UiMsg::Home { items: einfach_start(), reset: true }]),
        ("start-laeuft", vec![an(), UiMsg::Categories { icons: vec![0, 1, 2], active: 1 }, UiMsg::Now(now("spotify")), rest(42)]),
        ("start-eine-rubrik", vec![an(), UiMsg::Categories { icons: vec![2], active: 0 }, UiMsg::Home { items: home()[..1].to_vec(), reset: true }]),
        ("start-leer", vec![an(), UiMsg::Home { items: vec![], reset: true }]),
        ("start-stumm", vec![UiMsg::Look(Box::new(crate::app::look(&DisplayConfig { simple_view: true, ..DisplayConfig::default() }, false)))]),
        ("liste", vec![an(), liste(folgen), UiMsg::Now(now("radio")), UiMsg::Screen(Screen::List)]),
        ("liste-laedt", vec![an(), UiMsg::List { title: "Lumi".into(), items: vec![], loading: true, reset: true }, UiMsg::Screen(Screen::List)]),
        ("weiterhoeren", vec![an(), UiMsg::Resume(einfach_start()), UiMsg::Screen(Screen::Resume)]),
        ("player", vec![an(), UiMsg::Now(now("spotify")), rest(15), UiMsg::Screen(Screen::Player)]),
        ("player-ohne-bild", vec![an(), UiMsg::Now(ohne_bild), UiMsg::Volume(100), rest(1), UiMsg::Output { field: true, state: 1, choosable: true, battery: Some(80), devices: hoeren_mit(|_| {}) }, UiMsg::Screen(Screen::Player)]),
        ("player-radio", vec![an(), UiMsg::Now(NowData { state: NowState::Paused, ..now("radio") }), UiMsg::Volume(0), UiMsg::Screen(Screen::Player)]),
        ("hinweis", vec![an(), UiMsg::Popup(Some(popup.into()))]),
        ("player-laedt", vec![an(), laedt("spotify"), UiMsg::Screen(Screen::Player)]),
        ("player-radio-laedt", vec![an(), laedt("radio"), UiMsg::Screen(Screen::Player)]),
        ("hinweis-startet-noch", vec![an(), UiMsg::Popup(Some(crate::app::STARTET_NOCH.into()))]),
        ("sperre", vec![an(), UiMsg::Playtime(LockView { locked: true, heading: "Heute war genug Musik".into(), sub: "Morgen geht's weiter".into(), clock: "18:42".into(), ..LockView::default() })]),
    ];
    list.push(("rest-gleich", vec![an(), rest(3)]));
    // (die Einstellungen sehen aus wie sonst)
    list.push(("einstellungen", vec![an(), UiMsg::Screen(Screen::Settings)]));
    list.push(("ausschalten", vec![an(), UiMsg::Screen(Screen::Settings)]));
    let mut alle: Vec<(String, Vec<UiMsg>)> = list.into_iter().map(|(n, m)| (format!("einfach-{n}"), m)).collect();
    for t in &crate::themes::THEMES[1..] {
        alle.push((format!("einfach-design-{}-start", t.id), vec![an(), UiMsg::Theme(t.id), UiMsg::Now(now("spotify")), rest(8)]));
        alle.push((format!("einfach-design-{}-player", t.id), vec![an(), UiMsg::Theme(t.id), UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player)]));
    }
    alle
}

fn scenes() -> Vec<(String, Vec<UiMsg>)> {
    let albums = stage(&[("Lumi 1: Der Mondgarten", 1), ("Lumi 2: Sternschnuppen", 1), ("Lumi 3: Die Nachtwolke", 1)], false);
    let mut episodes = stage(
        &[
            ("Folge 3: Der Mond hat Schluckauf", 6),
            ("Folge 2: Die Wolke, die nicht regnen wollte und deshalb sehr lange unterwegs war", 6),
            ("Folge 1: Ein Igel lernt Fahrrad fahren", 6),
        ],
        false,
    );
    episodes[0].progress = 0.4;
    episodes[1].done = true;
    let mut fresh = home();
    fresh[0].fresh = true;
    fresh[1].fresh = true;
    let mut resume = albums.clone();
    resume[0].progress = 0.3;
    let mut list: Vec<(String, Vec<UiMsg>)> = vec![
        ("start", vec![]),
        ("start-musik", vec![UiMsg::Categories { icons: vec![0, 1, 2], active: 1 }, UiMsg::Home { items: stage(&[("Morgenlied", 3), ("Regentanz", 4), ("Sonnenstrahl", 5)], true), reset: true }]),
        ("start-drei-cover", vec![look(|d| d.stage = false), UiMsg::Now(now("spotify"))]),
        ("start-breite-leiste", vec![look(|d| d.scrollbar = "full".into())]),
        ("start-ohne-leiste", vec![look(|d| d.scrollbar = "hide".into())]),
        ("start-neue-folge", vec![UiMsg::Home { items: fresh, reset: true }]),
        ("start-laeuft", vec![UiMsg::Now(now("spotify"))]),
        ("start-vorlesen", vec![UiMsg::Speaking("Lumi".into())]),
        ("albumliste", vec![UiMsg::List { title: "Lumi".into(), items: albums, loading: false, reset: true }, UiMsg::Screen(Screen::List)]),
        ("albumliste-laedt", vec![UiMsg::List { title: "Beispiel-Podcast".into(), items: vec![], loading: true, reset: true }, UiMsg::Screen(Screen::List)]),
        ("folgen", vec![UiMsg::List { title: "Beispiel-Podcast".into(), items: episodes, loading: false, reset: true }, UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::List)]),
        ("weiterhoeren", vec![UiMsg::Resume(resume), UiMsg::Screen(Screen::Resume)]),
        ("player", vec![UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player)]),
        ("player-ring-voll", vec![look(|d| d.list_hold = 10), UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player)]),
        ("player-ring-halb", vec![look(|d| d.list_hold = 10), UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player)]),
        ("titelliste", vec![UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player)]),
        ("sortieren-titelliste", vec![UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player), UiMsg::TrackSortable(true), UiMsg::TrackSorting(true)]),
        ("player-radio", vec![UiMsg::Now(now("radio")), UiMsg::Screen(Screen::Player)]),
        ("hinweis", vec![UiMsg::Popup(Some("Spotify ist mit keinem Konto verbunden.\nEltern: in der Spotify-App das Gerät „ZePoBox“ wählen.".into()))]),
        ("player-laedt", vec![laedt("spotify"), UiMsg::Screen(Screen::Player)]),
        ("player-radio-laedt", vec![laedt("radio"), UiMsg::Screen(Screen::Player)]),
        ("hinweis-startet-noch", vec![UiMsg::Popup(Some(crate::app::STARTET_NOCH.into()))]),
        ("tschuess", vec![UiMsg::Goodbye(true, false), picture("mond", crate::bilder::Anlass::Aus)]),
        ("neustart", vec![UiMsg::Goodbye(true, true), picture("eisenbahn", crate::bilder::Anlass::Neustart)]),
        ("update-laeuft", vec![UiMsg::Updating(true), picture("burg", crate::bilder::Anlass::Update)]),
        ("update-laeuft-ohne-bild", vec![UiMsg::Updating(true)]),
        ("hoeren-mit-kopfhoerer", vec![UiMsg::Output { field: true, state: 1, choosable: true, battery: Some(80), devices: hoeren_mit(|_| {}) }, UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player)]),
        ("hoeren-mit-fenster", fenster_hoeren_mit(1, hoeren_mit(|_| {}))),
        (
            "hoeren-mit-verbindet",
            fenster_hoeren_mit(2, hoeren_mit(|d| {
                d[0].connected = true;
                d[1] = BtData { connected: false, busy: true, battery: None, ..d[1].clone() };
            })),
        ),
        (
            "hoeren-mit-nicht-gefunden",
            fenster_hoeren_mit(3, hoeren_mit(|d| {
                d[0].connected = true;
                d[1] = BtData { connected: false, missing: true, battery: None, ..d[1].clone() };
                d.push(BtData { name: "Beispiel-Lautsprecher".into(), mac: "66:77:88:99:AA:BB".into(), ..BtData::default() });
                d.push(BtData { name: "Noch ein Kopfhörer".into(), mac: "66:77:88:99:AA:CC".into(), ..BtData::default() });
            })),
        ),
        (
            "player-zufall",
            vec![
                look(|d| d.player_back = "stop".into()),
                UiMsg::Output { field: true, state: 1, choosable: false, battery: Some(10), devices: vec![] },
                UiMsg::Now(NowData { shuffle: Some(true), ..now("spotify") }),
                UiMsg::Screen(Screen::Player),
            ],
        ),
        ("einstellungen", vec![UiMsg::SettingsTitle("zepobox · 192.168.178.42".into()), UiMsg::Screen(Screen::Settings)]),
        ("ausschalten", vec![UiMsg::Screen(Screen::Settings)]),
        ("eltern-qr", vec![UiMsg::Screen(Screen::Settings), UiMsg::Parents(Some(crate::ui::LoginLink {
                url: format!("http://192.168.178.42/#login={}", "0".repeat(64)),
                address: "192.168.178.42".into(),
                code: "482 913".into(),
            }))]),
        ("ha-warten", vec![UiMsg::Ha(View::Waiting { seconds: 54, fingerprint: KEY.into() })]),
        (
            "ha-rechte",
            vec![UiMsg::Ha(View::Approve {
                client: "Home Assistant".into(),
                scopes: vec!["read".into(), "control".into()],
                extra: vec!["notify".into(), "power".into()],
                seconds: 280,
                fingerprint: KEY.into(),
            })],
        ),
        (
            "ha-code",
            vec![UiMsg::Ha(View::Code {
                client: "Home Assistant".into(),
                code: "482913".into(),
                scopes: vec!["read".into(), "control".into()],
                seconds: 268,
                fingerprint: KEY.into(),
            })],
        ),
        ("ha-nachricht", vec![UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player), UiMsg::HaMessage { title: "Abendessen".into(), text: "In fünf Minuten gibt es Essen!".into(), seconds: 30 }]),
        ("spielzeit-rest", vec![UiMsg::Playtime(LockView { chip: Some(8), ..LockView::default() })]),
        (
            "spielzeit-limit",
            vec![UiMsg::Playtime(LockView {
                locked: true,
                heading: "Heute war genug Musik".into(),
                sub: "Morgen geht's weiter".into(),
                clock: "18:42".into(),
                ..LockView::default()
            })],
        ),
        (
            "spielzeit-ruhe",
            vec![UiMsg::Playtime(LockView {
                locked: true,
                quiet: true,
                heading: "Gute Nacht".into(),
                sub: "Bald gibt es wieder Musik".into(),
                clock: "19:31".into(),
                clock_hint: true,
                ..LockView::default()
            })],
        ),
        ("wlan", vec![UiMsg::Wifi(wifi()), UiMsg::Screen(Screen::Wifi)]),
        ("wlan-loeschen", vec![UiMsg::Wifi(wifi()), UiMsg::Screen(Screen::Wifi)]),
        ("wlan-passwort", vec![UiMsg::WifiForm { title: "Nachbar-WLAN".into(), ssid: "Nachbar-WLAN".into(), ask_ssid: false, secured: true }, UiMsg::Screen(Screen::WifiForm)]),
        ("wlan-neu", vec![UiMsg::WifiForm { title: "WLAN hinzufügen".into(), ssid: String::new(), ask_ssid: true, secured: true }, UiMsg::Screen(Screen::WifiForm)]),
        ("wlan-verbinde", vec![UiMsg::Wifi(wifi()), UiMsg::Screen(Screen::Wifi), UiMsg::Busy("Verbinde mit „Nachbar-WLAN“ …".into())]),
        ("bluetooth", vec![UiMsg::Bt { powered: true, paired: headphones(true), found: vec![], scanning: false }, UiMsg::Screen(Screen::Bluetooth)]),
        ("bluetooth-suche", vec![UiMsg::Bt { powered: true, paired: headphones(false), found: vec![BtData { name: "Neuer Kopfhörer".into(), mac: "66:77:88:99:AA:BB".into(), connected: false, busy: false, ..BtData::default() }], scanning: true }, UiMsg::Screen(Screen::Bluetooth)]),
        ("bluetooth-aus", vec![UiMsg::Bt { powered: false, paired: vec![], found: vec![], scanning: false }, UiMsg::Screen(Screen::Bluetooth)]),
    ]
    .into_iter()
    .chain(setup_scenes())
    .chain(search_scenes())
    .map(|(name, msgs)| (name.to_string(), msgs))
    .collect();
    // Farb-Theme ohne Kopfband und ohne Fläche im Player
    let plain = || look(|d| (d.header_band, d.player_panel) = (false, false));
    list.push(("ohne-band-start".into(), vec![UiMsg::Theme("dark"), plain(), UiMsg::Now(now("spotify"))]));
    list.push(("ohne-flaeche-player".into(), vec![UiMsg::Theme("dark"), plain(), UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player)]));
    // die anderen Themes: Startseite und Player, bei einigen auch Titelliste und Sperrbildschirm
    for t in &crate::themes::THEMES[1..] {
        let id = t.id;
        list.push((format!("design-{id}-start"), vec![UiMsg::Theme(id), UiMsg::Now(now("spotify"))]));
        list.push((format!("design-{id}-player"), vec![UiMsg::Theme(id), UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player)]));
        if ["earth", "red", "dark", "light", "danger"].contains(&id) {
            list.push((format!("design-{id}-titelliste"), vec![UiMsg::Theme(id), UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player)]));
            let lock = LockView { locked: true, heading: "Heute war genug Musik".into(), sub: "Morgen geht's weiter".into(), clock: "18:42".into(), ..LockView::default() };
            list.push((format!("design-{id}-sperre"), vec![UiMsg::Theme(id), UiMsg::Playtime(lock)]));
        }
    }
    for id in ["light", "dark"] {
        for (name, einfach) in [("", false), ("einfach-", true)] {
            for kind in ["spotify", "radio"] {
                let bild = vec![look(|d| d.simple_view = einfach), UiMsg::Theme(id), laedt(kind), UiMsg::Screen(Screen::Player)];
                list.push((format!("{name}design-{id}-laedt-{kind}"), bild));
            }
        }
    }
    list.extend(einfach_scenes());
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::{PointerEventButton, WindowEvent};
    use slint::LogicalPosition;
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    /// Höchstens drei Display-Tests zugleich: Zeichnen lastet in der Prüffassung einen ganzen Kern aus. Liefen alle auf
    /// einmal, käme „eine Sekunde gedrückt“ auf einem vollen Rechner nicht mehr rechtzeitig an.
    fn platz() {
        static BELEGT: (std::sync::Mutex<u8>, std::sync::Condvar) = (std::sync::Mutex::new(0), std::sync::Condvar::new());
        struct Platz;
        impl Drop for Platz {
            fn drop(&mut self) {
                *BELEGT.0.lock().unwrap() -= 1;
                BELEGT.1.notify_one();
            }
        }
        thread_local! {
            // (jeder Test hat seinen Thread: Mit ihm wird der Platz frei, auch wenn der Test fehlschlägt)
            static MEINER: Platz = {
                *BELEGT.1.wait_while(BELEGT.0.lock().unwrap(), |n| *n >= 3).unwrap() += 1;
                Platz
            };
        }
        MEINER.with(|_| ());
    }

    /// Eine Weile vergehen lassen, wie auf der Box Bild für Bild
    fn frames(window: &MinimalSoftwareWindow, buffer: &mut [Rgb8Pixel], millis: u64) {
        let end = Instant::now() + Duration::from_millis(millis);
        while Instant::now() < end {
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(buffer, 800);
            });
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// Ein Finger zieht Cover an ihren Platz: um einen Platz, an den Rand (die Liste läuft mit), und ohne Ziel zurück
    #[test]
    fn sort_by_dragging() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        platz();
        slint::platform::set_platform(Box::new(ShotPlatform { window: window.clone() })).unwrap();
        let ui = AppWindow::new().unwrap();
        window.set_size(PhysicalSize::new(800, 480));
        ui.show().unwrap();
        for msg in base().into_iter().chain([UiMsg::SearchOn { search: false, sort: true }, UiMsg::Sorting(true)]) {
            apply_now(&ui, msg);
        }
        let moves: Rc<RefCell<Vec<(i32, i32)>>> = Rc::default();
        let (seen, weak) = (moves.clone(), ui.as_weak());
        let names = Rc::new(RefCell::new(home()));
        ui.on_sort_move(move |from, to| {
            seen.borrow_mut().push((from, to));
            let mut names = names.borrow_mut();
            let item = names.remove(from as usize);
            names.insert(to as usize, item);
            apply_now(&weak.unwrap(), UiMsg::Home { items: names.clone(), reset: false });
        });
        let ohne: Rc<RefCell<Vec<i32>>> = Rc::default();
        let gemeldet = ohne.clone();
        ui.on_home_no_cross(move |i| gemeldet.borrow_mut().push(i));
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 700);
        let button = PointerEventButton::Left;
        // `bis`: so weit muss die Liste gelaufen sein, bevor der Finger loslässt. Gewartet wird auf die Liste und nicht eine
        // feste Zeit: Ein Bild bringt sie höchstens 0,4 Cover weiter, und auf einem beschäftigten Rechner sind es wenige
        let stelle = ui.as_weak();
        let mut drag = |from: f32, to: f32, bis: Option<f32>| {
            window.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(from, 230.0), button });
            for step in 1..=10 {
                window.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(from + (to - from) * step as f32 / 10.0, 235.0) });
                frames(&window, &mut buffer, 16);
            }
            if let Some(bis) = bis {
                let start = Instant::now();
                while stelle.unwrap().get_home_at() < bis {
                    assert!(start.elapsed() < Duration::from_secs(120), "die Liste läuft am Rand nicht mit: {}", stelle.unwrap().get_home_at());
                    frames(&window, &mut buffer, 16);
                }
            }
            window.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(to, 235.0), button });
            frames(&window, &mut buffer, 500);
        };
        // (drei Cover in der Mitte: 138, 400 und 662; das mittlere ist das zweite)
        drag(400.0, 662.0, None);
        assert_eq!(moves.borrow().as_slice(), [(1, 2)], "ein Platz nach rechts");
        drag(400.0, 420.0, None);
        assert_eq!(moves.borrow().len(), 1, "kaum bewegt: bleibt");
        // (sechs Cover, das letzte steht rechts: weiter als 4,2 läuft die Mitte nicht)
        drag(400.0, 790.0, Some(4.19));
        let last = moves.borrow().last().copied().unwrap();
        assert_eq!(last.1, 5, "am Rand läuft die Liste bis zum Ende: {last:?}");
        // Ziehen ist kein Tipp auf ein Cover ohne Kreuz, ein Tipp schon
        assert!(ohne.borrow().is_empty(), "{:?}", ohne.borrow());
        tipp(&window, 400, 235);
        assert_eq!(ohne.borrow().len(), 1);
    }

    /// Titelliste: lange drücken, dann ohne abzusetzen an den neuen Platz ziehen; am Rand läuft die Liste mit. Ein
    /// kurzer Tipp spielt den Titel wie bisher, beim Sortieren nicht
    #[test]
    fn lieder_mit_dem_finger_sortieren() {
        use crate::ui::Command;
        use slint::Model;
        let (window, ui, mut rx) = fenster();
        for m in base().into_iter().chain([UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player), UiMsg::TrackSortable(true)]) {
            apply_now(&ui, m);
        }
        ui.set_track_list_open(true);
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 100);
        let warte = |ms: u64| {
            let bis = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < bis {
                slint::platform::update_timers_and_animations();
                std::thread::sleep(Duration::from_millis(4));
            }
        };
        let zeile = |n: f32| 156.0 + 66.0 * n + 28.0;
        let button = PointerEventButton::Left;
        let an = |y: f32| LogicalPosition::new(500.0, y);
        let druecken = |y: f32| window.dispatch_event(WindowEvent::PointerPressed { position: an(y), button });
        let ziehen = |y: f32| window.dispatch_event(WindowEvent::PointerMoved { position: an(y) });
        let los = |y: f32| window.dispatch_event(WindowEvent::PointerReleased { position: an(y), button });
        let mut befehle = || std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<_>>();
        let namen = || ui.get_tracks().iter().map(|t| t.name.to_string()[..2].to_string()).collect::<Vec<_>>().join(" ");

        // kurzer Tipp
        druecken(zeile(1.0));
        warte(150);
        los(zeile(1.0));
        assert!(matches!(befehle()[..], [Command::Track(1)]));
        // lange drücken: Die Box erlaubt es, und derselbe Finger zieht gleich weiter
        druecken(zeile(1.0));
        warte(2000);
        assert!(matches!(befehle()[..], [Command::TrackHeld]));
        apply_now(&ui, UiMsg::TrackSorting(true));
        for s in 1..=10 {
            ziehen(zeile(1.0 + 0.2 * s as f32));
            warte(16);
        }
        frames(&window, &mut buffer, 50);
        los(zeile(3.0));
        let b = befehle();
        assert!(matches!(b[..], [Command::TrackMove(1, 3)]), "{b:?}");
        assert_eq!(namen(), "01 03 04 02 05 06 07 08", "die Zeile liegt gleich an ihrem Platz");
        // an den unteren Rand: Die Liste läuft bis zum Ende mit
        druecken(zeile(0.0));
        warte(150);
        ziehen(zeile(1.0));
        ziehen(462.0);
        warte(2500);
        los(462.0);
        let b = befehle();
        assert!(matches!(b[..], [Command::TrackMove(0, 7)]), "{b:?}");
        // beim Sortieren spielt ein Tipp nichts
        druecken(zeile(1.0));
        warte(150);
        los(zeile(1.0));
        assert!(befehle().is_empty());
        // „Fertig“ (derselbe Knopf wie „Zu“), dann lässt sich die Liste wieder wischen
        tipp(&window, 116, 340);
        assert!(!ui.get_track_sorting() && ui.get_track_list_open());
        // Verboten: Die Box schaltet das Sortieren nicht ein, Ziehen verschiebt nichts
        // (wie am Display: Zwischen zwei Berührungen wird gezeichnet)
        frames(&window, &mut buffer, 50);
        druecken(zeile(1.0) - 20.0);
        warte(2000);
        assert_eq!(ui.get_track_list_y(), -220.0, "die Liste steht noch, wo sie war");
        ziehen(zeile(2.0));
        los(zeile(2.0));
        let b = befehle();
        assert!(matches!(b[..], [Command::TrackHeld]), "{b:?}");
    }

    /// Fehlt die ganze Liste, steht keine falsche Gesamtzahl da; Folgen und Alben melden langes Drücken nur, wenn die
    /// Eltern das Sortieren erlaubt haben
    #[test]
    fn langes_druecken_auf_eine_folge() {
        use crate::ui::Command;
        let (window, ui, mut rx) = fenster();
        for m in base().into_iter().chain([UiMsg::List { title: "Podcast".into(), items: home(), loading: false, reset: true }, UiMsg::Screen(Screen::List)]) {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 100);
        let (position, button) = (LogicalPosition::new(400.0, 230.0), PointerEventButton::Left);
        let lange = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Command>| {
            window.dispatch_event(WindowEvent::PointerPressed { position, button });
            let bis = Instant::now() + Duration::from_millis(2000);
            while Instant::now() < bis {
                slint::platform::update_timers_and_animations();
                std::thread::sleep(Duration::from_millis(4));
            }
            window.dispatch_event(WindowEvent::PointerReleased { position, button });
            std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<_>>()
        };
        let b = lange(&mut rx);
        assert!(matches!(b[..], [Command::OpenList(0)]), "{b:?}");
        apply_now(&ui, UiMsg::TrackSortable(true));
        let b = lange(&mut rx);
        assert!(matches!(b[..], [Command::ListHeld]), "{b:?}");
    }

    /// Wischen auf der Bühne: Die Meldungen des Touchscreens kommen gebündelt und mit Lücken. Die Bühne folgt
    /// trotzdem gleichmäßig, ohne Sprung von einem Bild zum nächsten (Rückmeldung 23.12.2026: Wischen wackelte, die
    /// Leiste lief flüssig), und landet dort, wo der Finger sie hingeschoben hat
    #[test]
    fn wischen_auf_der_buehne_ohne_sprung() {
        let (window, ui, _rx) = fenster();
        for m in base() {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 300);
        let start = ui.get_home_at();
        let button = PointerEventButton::Left;
        let zu = |x: f32| WindowEvent::PointerMoved { position: LogicalPosition::new(x, 230.0) };
        window.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(640.0, 230.0), button });
        window.dispatch_event(zu(630.0));
        window.dispatch_event(zu(620.0));
        frames(&window, &mut buffer, 60);
        // gebündelt: 270 px (anderthalb Cover) auf einmal, dann eine Lücke
        // (ohne zu zeichnen: Ein Bild dauert hier in der Prüffassung eine halbe Sekunde, auf der Box wenige ms)
        let takt = || {
            let bis = Instant::now() + Duration::from_millis(16);
            while Instant::now() < bis {
                slint::platform::update_timers_and_animations();
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let mut stellen = vec![ui.get_home_at()];
        for x in [560.0, 500.0, 440.0, 380.0, 350.0] {
            window.dispatch_event(zu(x));
        }
        for _ in 0..20 {
            takt();
            stellen.push(ui.get_home_at());
        }
        let groesster = stellen.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        let weg = (stellen.last().unwrap() - stellen[0]).abs();
        assert!(weg > 1.3, "die Bühne folgt dem Finger nicht ({weg:.2} Cover)");
        assert!(groesster < 0.75 * weg, "Sprung von {groesster:.2} Cover in einem Bild (ganzer Weg {weg:.2}): {stellen:.2?}");
        window.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(350.0, 230.0), button });
        frames(&window, &mut buffer, 600);
        assert_eq!(ui.get_home_index(), (start.round() as i32 + 2).min(5), "landet, wo der Finger sie hinschob");
    }

    /// Eine Folgenliste mit 300 Bildern, und ständig kommt eins an: Die Bedienung stockt nie, ein Finger auf dem
    /// Cover oder auf „Zurück“ zählt, und im Speicher sind nur die Bilder, die man gleich sehen kann.
    #[test]
    fn usable_while_pictures_load() {
        use slint::Model;
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        platz();
        slint::platform::set_platform(Box::new(ShotPlatform { window: window.clone() })).unwrap();
        let ui = AppWindow::new().unwrap();
        window.set_size(PhysicalSize::new(800, 480));
        ui.show().unwrap();
        crate::ui::bind(&ui, tokio::sync::mpsc::unbounded_channel().0);
        // (ein Bilder-Speicher, der nichts liefert: Hier kommen die Bilder von Hand)
        let leer = std::env::temp_dir().join("zepobox-gibt-es-nicht");
        let covers = crate::covers::Covers::new(leer.clone(), leer, crate::episodes::http_client(), |_, _| ());
        for msg in base().into_iter().chain([UiMsg::Covers(covers)]) {
            apply_now(&ui, msg);
        }
        let source = |i: usize| format!("https://bilder.example/{i}.jpg");
        let folgen = |gehoert: f32| -> Vec<StageData> { (0..300).map(|i| StageData { name: format!("Folge {i}"), cover: source(i), progress: if i == 3 { gehoert } else { 0.0 }, ..StageData::default() }).collect() };
        apply_now(&ui, UiMsg::List { title: "Lumi".into(), items: folgen(0.0), loading: false, reset: true });
        apply_now(&ui, UiMsg::Screen(Screen::List));
        let (geoeffnet, zurueck): (Rc<RefCell<Vec<i32>>>, Rc<RefCell<u32>>) = Default::default();
        let (g, z) = (geoeffnet.clone(), zurueck.clone());
        ui.on_list_open(move |i| g.borrow_mut().push(i));
        ui.on_back(move || *z.borrow_mut() += 1);
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 300);
        let punkte = crate::covers::Bildpunkte::new(400, 400);
        let sprung = ui.get_list_jump();
        let button = PointerEventButton::Left;
        let mut dauer = Vec::new();
        for i in 0..300 {
            // Der Finger liegt auf, während Bilder ankommen und eine Folge weiterläuft
            let ort = if i % 2 == 0 { LogicalPosition::new(400.0, 230.0) } else { LogicalPosition::new(44.0, 36.0) };
            window.dispatch_event(WindowEvent::PointerPressed { position: ort, button });
            let t = Instant::now();
            apply_now(&ui, UiMsg::Cover(source(i), punkte.clone()));
            apply_now(&ui, UiMsg::List { title: "Lumi".into(), items: folgen(i as f32 / 300.0), loading: false, reset: false });
            dauer.push(t.elapsed());
            slint::platform::update_timers_and_animations();
            window.dispatch_event(WindowEvent::PointerReleased { position: ort, button });
        }
        assert_eq!(geoeffnet.borrow().len(), 150, "jeder Tipp auf das Cover zählt");
        assert_eq!(*zurueck.borrow(), 150, "jeder Tipp auf „Zurück“ zählt");
        assert_eq!(ui.get_list_jump(), sprung, "die Liste wurde nie neu aufgebaut");
        // (19 von 20 Bildern: ein einzelner Ausreißer kommt vom Rechner, auf dem noch anderes läuft, nicht von der Box)
        dauer.sort();
        let (meist, laengste) = (dauer[285], dauer[299]);
        assert!(meist < Duration::from_millis(50) && laengste < Duration::from_secs(1), "die Oberfläche stand {meist:?}, höchstens {laengste:?}");
        let bilder = |ui: &AppWindow| ui.get_list_items().iter().enumerate().filter(|(_, z)| z.has_cover).map(|(i, _)| i).collect::<Vec<_>>();
        assert_eq!(bilder(&ui), (0..=14).collect::<Vec<_>>(), "nur um die Mitte");
        // Weiter hinten: die Bilder dort (noch im Speicher) sind gleich da, die vorn werden wieder frei
        ui.set_list_index(290);
        for _ in 0..5 {
            frames(&window, &mut buffer, 1);
        }
        assert_eq!(bilder(&ui), (282..=298).collect::<Vec<_>>());
        let t = Instant::now();
        let mut n = 0;
        while t.elapsed() < Duration::from_millis(1000) {
            ui.set_list_index(if n % 2 == 0 { 285 } else { 295 });
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(&mut buffer, 800);
            });
            n += 1;
        }
        println!("MESSUNG längste {laengste:?}, {n} Bilder je Sekunde");
    }

    /// 300 Folgen, jede mit eigenem Bild, einmal ganz durch und zurück: Jedes Bild kommt genau einmal aus dem Netz. Beim
    /// Zurückblättern sind die vorderen nicht mehr im Speicher (dort sind höchstens 64), aber auf der Karte.
    #[test]
    fn zurueckblaettern_holt_kein_bild_neu() {
        use slint::Model;
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let _drin = rt.enter();
        let (server, geholt, _) = rt.block_on(crate::covers::tests::server(Duration::ZERO));
        let dir = std::env::temp_dir().join(format!("zepobox-blaettern-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (tx, da) = std::sync::mpsc::channel();
        let covers = crate::covers::Covers::new(dir.join("cover"), dir.join("eigen"), crate::episodes::http_client(), move |s, b| drop(tx.send((s, b))));
        covers.start();
        let (window, ui, _rx) = fenster();
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        for m in base().into_iter().chain([UiMsg::Covers(covers)]) {
            apply_now(&ui, m);
        }
        // (ab hier zählt nur die Folgenliste)
        let items = (0..300).map(|i| StageData { name: format!("Folge {i}"), cover: format!("{server}/folge{i}"), ..StageData::default() }).collect();
        apply_now(&ui, UiMsg::List { title: "Lumi".into(), items, loading: false, reset: true });
        apply_now(&ui, UiMsg::Screen(Screen::List));
        let hin: Vec<i32> = (0..300).step_by(8).chain([299]).collect();
        let mut laengste = Duration::ZERO;
        let mut gehe = |stellen: &mut dyn Iterator<Item = i32>| {
            for i in stellen {
                ui.set_list_index(i);
                // (erst eine gezeichnete Seite merkt, dass eine andere Folge in der Mitte ist)
                frames(&window, &mut buffer, 1);
                slint::platform::update_timers_and_animations();
                let bis = Instant::now() + Duration::from_secs(20);
                // bis das Bild in der Mitte und alle bis zur nächsten Stelle zu sehen sind
                let fertig = |ui: &AppWindow| (i - 8..=i + 8).filter(|n| (0..300).contains(n)).all(|n| ui.get_list_items().row_data(n as usize).unwrap().has_cover);
                while !fertig(&ui) {
                    assert!(Instant::now() < bis, "Folge {i}: kein Bild");
                    let t = Instant::now();
                    slint::platform::update_timers_and_animations();
                    while let Ok((s, b)) = da.try_recv() {
                        apply_now(&ui, UiMsg::Cover(s, b));
                    }
                    laengste = laengste.max(t.elapsed());
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        };
        gehe(&mut hin.iter().copied());
        let einmal: Vec<String> = geholt.lock().unwrap().clone();
        let folgen = |alle: &[String]| alle.iter().filter(|n| n.starts_with("folge")).cloned().collect::<Vec<_>>();
        let verschieden: std::collections::HashSet<String> = folgen(&einmal).into_iter().collect();
        assert_eq!((folgen(&einmal).len(), verschieden.len()), (300, 300), "jedes genau einmal");
        gehe(&mut hin.iter().rev().copied());
        assert_eq!(geholt.lock().unwrap().len(), einmal.len(), "beim Zurückblättern neu aus dem Netz geholt");
        // die Einfache Ansicht blättert durch dieselben Bilder
        apply_now(&ui, einfach_an());
        gehe(&mut hin.iter().copied().step_by(6));
        assert_eq!(geholt.lock().unwrap().len(), einmal.len());
        println!("MESSUNG längste {laengste:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn fenster() -> (Rc<MinimalSoftwareWindow>, AppWindow, tokio::sync::mpsc::UnboundedReceiver<crate::ui::Command>) {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        platz();
        slint::platform::set_platform(Box::new(ShotPlatform { window: window.clone() })).unwrap();
        let ui = AppWindow::new().unwrap();
        window.set_size(PhysicalSize::new(800, 480));
        ui.show().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        crate::ui::bind(&ui, tx);
        (window, ui, rx)
    }

    fn tipp(window: &MinimalSoftwareWindow, x: i32, y: i32) {
        let (position, button) = (LogicalPosition::new(x as f32, y as f32), PointerEventButton::Left);
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    }

    // ---------- Einfache Ansicht ----------

    fn einfach_an() -> UiMsg {
        look(|d| d.simple_view = true)
    }

    fn warten(ms: u64) {
        let bis = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < bis {
            slint::platform::update_timers_and_animations();
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    fn halten(window: &MinimalSoftwareWindow, x: f32, y: f32, ms: u64) {
        let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        warten(ms);
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    }

    /// Lange auf das Cover drücken öffnet die Titelliste: Album und Playlist (ohne bekannte Gesamtzahl), spielend und
    /// angehalten, auch wenn der Finger wackelt und die Box dabei ständig Neues meldet. Zu früh losgelassen: bleibt zu
    #[test]
    fn cover_halten_oeffnet_die_titelliste() {
        let (window, ui, _rx) = fenster();
        let button = PointerEventButton::Left;
        for (counter, state) in [("3 / 8", NowState::Playing), ("3 / 8", NowState::Paused), ("120", NowState::Playing), ("120", NowState::Paused)] {
            let meldung = |n: u64| UiMsg::Now(NowData { counter: counter.into(), state, progress: 0.3 + n as f32 / 1000.0, ..now("spotify") });
            for m in base().into_iter().chain([meldung(0), UiMsg::Screen(Screen::Player)]) {
                apply_now(&ui, m);
            }
            let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
            frames(&window, &mut buffer, 50);
            window.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(190.0, 270.0), button });
            let start = Instant::now();
            let mut n = 0;
            while !ui.get_track_list_open() && start.elapsed() < Duration::from_secs(6) {
                n += 1;
                let (dx, dy) = ((n % 7) as f32 - 3.0, (n % 5) as f32 - 2.0);
                window.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(190.0 + dx, 270.0 + dy) });
                apply_now(&ui, meldung(n));
                warten(40);
            }
            let dauer = start.elapsed();
            assert!(ui.get_track_list_open(), "„{counter}“ {:?}: bleibt zu", state as i32);
            assert!(dauer >= Duration::from_millis(1900) && dauer < Duration::from_millis(3500), "„{counter}“: offen nach {dauer:?}");
            window.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(190.0, 270.0), button });
            warten(50);
            assert!(ui.get_track_list_open(), "bleibt nach dem Loslassen offen");
        }
        ui.set_track_list_open(false);
        halten(&window, 190.0, 270.0, 1200);
        warten(1200);
        assert!(!ui.get_track_list_open(), "zu früh losgelassen");
        // Radio hat keine Titelliste
        apply_now(&ui, UiMsg::Now(now("radio")));
        halten(&window, 190.0, 270.0, 2800);
        assert!(!ui.get_track_list_open());
    }

    /// Der Ring auf dem Cover: da, solange der Finger liegt, läuft in der eingestellten Haltezeit leer, beim Loslassen
    /// sofort weg. Danach und davor zeichnet er nichts, und ohne Titelliste (Radio) gibt es ihn nicht
    #[test]
    fn ring_beim_halten_des_covers() {
        let (window, ui, _rx) = fenster();
        let (position, button) = (LogicalPosition::new(190.0, 270.0), PointerEventButton::Left);
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        let bild = |buffer: &mut Vec<Rgb8Pixel>| {
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(buffer, 800);
            });
            buffer.clone()
        };
        // Mitte des Covers 192 / 274, der Ring liegt 48 davon weg: rechts bei einem Viertel, links bei drei Vierteln
        let (rechts, links) = (274 * 800 + 240, 274 * 800 + 144);
        let seite = |quelle: &str| [look(|d| d.list_hold = 40), UiMsg::Now(now(quelle)), UiMsg::Screen(Screen::Player)];
        for m in base().into_iter().chain(seite("spotify")) {
            apply_now(&ui, m);
        }
        frames(&window, &mut buffer, 700);
        let vorher = bild(&mut buffer);
        let zeichnet = |ms: u64| {
            let bis = Instant::now() + Duration::from_millis(ms);
            let mut n = 0;
            while Instant::now() < bis {
                slint::platform::update_timers_and_animations();
                n += u32::from(window.draw_if_needed(|_| ()));
                std::thread::sleep(Duration::from_millis(4));
            }
            n
        };
        assert_eq!(zeichnet(400), 0, "im Ruhezustand");

        // (die Box ruhte: Der Ring fängt trotzdem voll an)
        std::thread::sleep(Duration::from_millis(1500));
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        let start = Instant::now();
        warten(60);
        let voll = bild(&mut buffer);
        assert!(voll[rechts] != vorher[rechts] && voll[rechts] == voll[links], "fast voll: {:?} {:?}", voll[rechts], voll[links]);
        assert!(voll[rechts + 4] == voll[rechts] && voll[rechts - 4] == voll[rechts], "der Bogen liegt nicht auf seiner Bahn");
        // nach der Hälfte ist die linke Seite leer, die rechte noch da
        while start.elapsed() < Duration::from_millis(2000) {
            warten(20);
        }
        let halb = bild(&mut buffer);
        assert!(halb[rechts] == voll[rechts] && halb[links] != voll[links], "halb: {:?} {:?}", halb[rechts], halb[links]);
        assert!(!ui.get_track_list_open());
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        assert!(bild(&mut buffer) == vorher, "losgelassen: sofort weg");
        assert_eq!(zeichnet(400), 0, "nach dem Loslassen");

        // bis zum Ende: Die Liste geht auf, und auch mit liegendem Finger zeichnet nichts weiter
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        let start = Instant::now();
        while !ui.get_track_list_open() && start.elapsed() < Duration::from_secs(8) {
            warten(20);
        }
        assert!(ui.get_track_list_open());
        bild(&mut buffer);
        assert_eq!(zeichnet(300), 0, "die Liste ist offen, der Finger liegt noch");
        window.dispatch_event(WindowEvent::PointerReleased { position, button });

        // Radio: kein Ring
        for m in base().into_iter().chain(seite("radio")) {
            apply_now(&ui, m);
        }
        frames(&window, &mut buffer, 700);
        let radio = bild(&mut buffer);
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        warten(300);
        assert!(bild(&mut buffer) == radio, "Radio: kein Ring");
    }

    /// Tippt das ganze Display ab und misst so jeden Knopf: mindestens 88 × 80, mindestens 12 Abstand
    #[test]
    fn einfach_knoepfe_gross_genug() {
        use crate::ui::Command;
        const S: i32 = 10;
        let (window, ui, mut rx) = fenster();
        for m in base() {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        let geraet = || UiMsg::Output { field: true, state: 0, choosable: true, battery: None, devices: hoeren_mit(|_| {}) };
        let rest = || UiMsg::Playtime(LockView { chip: Some(8), ..LockView::default() });
        let liste = UiMsg::List { title: "Lumi".into(), items: home(), loading: false, reset: true };
        type Seite = (&'static str, Vec<UiMsg>, Vec<&'static str>);
        let seiten: Vec<Seite> = vec![
            ("Startseite", vec![UiMsg::Now(now("spotify")), rest(), UiMsg::Screen(Screen::Home)], vec!["Category(0)", "Category(1)", "Category(2)", "OpenHome(2)", "OpenPlayer", "ResumePage", "Say", "mehr", "weniger"]),
            ("Liste", vec![liste, UiMsg::Screen(Screen::List)], vec!["Back", "OpenList(2)", "OpenPlayer", "Say", "mehr", "weniger"]),
            ("Weiterhören", vec![UiMsg::Resume(home()), UiMsg::Screen(Screen::Resume)], vec!["Back", "OpenPlayer", "OpenResume(2)", "Say", "mehr", "weniger"]),
            ("Player", vec![geraet(), UiMsg::Screen(Screen::Player)], vec!["Back", "Next", "OutputOpen", "Prev", "TogglePlay", "Volume(-1)", "Volume(1)"]),
            ("Player bei Radio", vec![UiMsg::Now(now("radio")), geraet(), UiMsg::Screen(Screen::Player)], vec!["Back", "OutputOpen", "TogglePlay", "Volume(-1)", "Volume(1)"]),
            ("Hinweis", vec![UiMsg::Popup(Some("Erfunden".into()))], vec!["PopupOk"]),
        ];
        for (seite, msgs, soll) in seiten {
            for m in [einfach_an()].into_iter().chain(msgs) {
                apply_now(&ui, m);
            }
            let mitte = |ui: &AppWindow| {
                ui.set_home_index(2);
                ui.set_list_index(2);
                ui.set_resume_index(2);
            };
            mitte(&ui);
            frames(&window, &mut buffer, 700);
            // Was ein Tipp an dieser Stelle tut
            let mut was = |x: i32, y: i32| {
                // (die Stelle in der Liste ist kein Tipp)
                let mut befehl = || std::iter::from_fn(|| rx.try_recv().ok()).find(|c| !matches!(c, Command::ListNearEnd(_)));
                tipp(&window, x, y);
                ui.set_simple_rest(false);
                ui.set_out_pick_open(false);
                let mut name = befehl().map(|c| match c {
                    Command::Say(_) => "Say".to_string(),
                    c => format!("{c:?}"),
                });
                let stelle = [ui.get_home_index(), ui.get_list_index(), ui.get_resume_index()].into_iter().find(|i| *i != 2);
                if let Some(i) = stelle {
                    // (Nachbar-Cover und Pfeil sind zwei Knöpfe mit derselben Wirkung)
                    let pfeil = !(120..680).contains(&x);
                    name = Some(format!("{}{}", if i > 2 { "mehr" } else { "weniger" }, if pfeil { "" } else { " (Cover)" }));
                    mitte(&ui);
                }
                assert!(befehl().is_none(), "{seite}: ein Tipp, zwei Befehle bei {x},{y}");
                name
            };
            // Erst grob, dann die Ränder jedes Knopfs auf den Pixel genau
            let mut felder: std::collections::BTreeMap<String, [i32; 4]> = Default::default();
            for y in (0..480).step_by(S as usize) {
                for x in (0..800).step_by(S as usize) {
                    if let Some(n) = was(x, y) {
                        let f = felder.entry(n).or_insert([x, y, x, y]);
                        *f = [f[0].min(x), f[1].min(y), f[2].max(x), f[3].max(y)];
                    }
                }
            }
            for (n, f) in &mut felder {
                let (mx, my) = ((f[0] + f[2]) / 2, (f[1] + f[3]) / 2);
                let mut hier = |x: i32, y: i32| (0..800).contains(&x) && (0..480).contains(&y) && was(x, y).as_ref() == Some(n);
                let [mut l, mut o, mut r, mut u] = *f;
                while hier(l - 1, my) { l -= 1; }
                while hier(r + 1, my) { r += 1; }
                while hier(mx, o - 1) { o -= 1; }
                while hier(mx, u + 1) { u += 1; }
                *f = [l, o, r, u];
            }
            let da: Vec<&str> = felder.keys().map(String::as_str).filter(|n| !n.ends_with("(Cover)")).collect();
            assert_eq!(da, soll, "{seite}");
            let alle: Vec<(&String, &[i32; 4])> = felder.iter().collect();
            for (i, (n, a)) in alle.iter().enumerate() {
                let (b, h) = (a[2] - a[0] + 1, a[3] - a[1] + 1);
                let hoch = if *n == "Say" { 64 } else { 80 };
                assert!(b >= 88 && h >= hoch, "{seite}: {n} ist nur {b} × {h}");
                for (m, c) in &alle[i + 1..] {
                    let (dx, dy) = ((c[0] - a[2]).max(a[0] - c[2]) - 1, (c[1] - a[3]).max(a[1] - c[3]) - 1);
                    assert!(dx.max(dy) >= 12, "{seite}: {n} und {m} sind nur {} auseinander", dx.max(dy));
                }
            }
        }
    }

    /// Blättern mit Pfeilen, Nachbar-Cover und Wischen erreicht alles; am Ende fehlt der Pfeil
    #[test]
    fn einfach_blaettern() {
        let (window, ui, mut rx) = fenster();
        for m in base().into_iter().chain([einfach_an(), UiMsg::SearchOn { search: false, sort: false }]) {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        let mut tippe = |x, y| {
            tipp(&window, x, y);
            // (auslaufen lassen, dann zeichnen: In der Prüffassung dauert ein Bild eine halbe Sekunde)
            warten(700);
            frames(&window, &mut buffer, 10);
            ui.get_home_index()
        };
        assert_eq!(tippe(62, 242), 0, "links vom ersten ist kein Pfeil");
        for i in 1..=5 {
            assert_eq!(tippe(738, 242), i);
        }
        assert_eq!(tippe(738, 242), 5, "rechts vom letzten auch nicht");
        assert_eq!(tippe(186, 242), 4, "das kleine Cover blättert auch");
        assert_eq!(tippe(62, 242), 3);
        assert!(rx.try_recv().is_err(), "Blättern öffnet nichts und liest nichts vor");
        let button = PointerEventButton::Left;
        let an = |x: f32| LogicalPosition::new(x, 242.0);
        window.dispatch_event(WindowEvent::PointerPressed { position: an(500.0), button });
        for x in [480.0, 440.0, 390.0, 340.0, 300.0] {
            window.dispatch_event(WindowEvent::PointerMoved { position: an(x) });
            warten(16);
        }
        window.dispatch_event(WindowEvent::PointerReleased { position: an(300.0), button });
        warten(500);
        assert_eq!(ui.get_home_index(), 4, "Wischen geht weiter");
        assert!(rx.try_recv().is_err());
    }

    /// Dreimal schnell auf ein Cover getippt: einmal starten, nicht gleich wieder Pause. Danach geht Pause sofort
    #[test]
    fn einfach_dreimal_tippen_startet_einmal() {
        use crate::ui::Command;
        let (window, ui, mut rx) = fenster();
        for m in base().into_iter().chain([einfach_an()]) {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 100);
        // (an dieser Stelle liegen Cover und Pausenknopf übereinander; ist der Rechner gerade so beschäftigt, dass
        // „schnell getippt“ nicht mehr schnell war, zählt der Versuch nicht)
        let mut versuch = || {
            apply_now(&ui, UiMsg::Screen(Screen::Home));
            warten(700);
            frames(&window, &mut buffer, 10);
            let seit = Instant::now();
            tipp(&window, 515, 200);
            apply_now(&ui, UiMsg::Now(now("spotify")));
            apply_now(&ui, UiMsg::Screen(Screen::Player));
            for _ in 0..2 {
                warten(150);
                tipp(&window, 530, 200);
            }
            let schnell = seit.elapsed() < Duration::from_millis(550);
            (schnell, std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<Command>>())
        };
        let befehle = (0..20).map(|_| versuch()).find(|(schnell, _)| *schnell).expect("Rechner zu beschäftigt").1;
        assert!(matches!(befehle[..], [Command::OpenHome(0)]), "{befehle:?}");
        warten(500);
        frames(&window, &mut buffer, 30);
        tipp(&window, 530, 200);
        assert!(matches!(rx.try_recv(), Ok(Command::TogglePlay)));
    }

    /// Langes Drücken auf ein Cover meldet, welches, auch wenn die Eltern das Sortieren nicht erlauben. Ein Kreuz hat nur,
    /// was das Kind selbst geholt hat; es öffnet nichts und verschiebt nichts
    #[test]
    fn kreuz_nach_langem_druecken() {
        use crate::ui::Command;
        let (window, ui, mut rx) = fenster();
        for sort in [false, true] {
            for m in base().into_iter().chain([UiMsg::SearchOn { search: false, sort }]) {
                apply_now(&ui, m);
            }
            let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
            frames(&window, &mut buffer, 200);
            halten(&window, 400.0, 242.0, 1300);
            let b: Vec<Command> = std::iter::from_fn(|| rx.try_recv().ok()).filter(|c| !matches!(c, Command::Say(_))).collect();
            assert!(matches!(b[..], [Command::SortStart(0)]), "{b:?}");
            for kreuze in [vec![true, false, false], vec![false, true, false]] {
                let wo = kreuze.iter().position(|k| *k).unwrap();
                apply_now(&ui, UiMsg::Kreuze(kreuze));
                apply_now(&ui, UiMsg::Sorting(true));
                frames(&window, &mut buffer, 700);
                let mut treffer = Vec::new();
                let mut ohne = std::collections::BTreeSet::new();
                for y in (100..400).step_by(16) {
                    for x in (8..800).step_by(16) {
                        tipp(&window, x, y);
                        while let Ok(c) = rx.try_recv() {
                            match c {
                                Command::Wegnehmen(i) => treffer.push((i, x, y)),
                                Command::KeinKreuz(i) => _ = ohne.insert(i),
                                Command::OpenHome(_) | Command::SortMove(..) => panic!("{c:?} bei {x}, {y}"),
                                _ => {}
                            }
                        }
                    }
                }
                assert!(!ohne.contains(&wo) && !ohne.is_empty(), "Antwort nur auf Covern ohne Kreuz: {ohne:?}");
                assert!(treffer.iter().all(|t| t.0 == wo) && treffer.len() >= 9, "Kreuz nur am eigenen Cover, groß genug: {treffer:?}");
                apply_now(&ui, UiMsg::Sorting(false));
                frames(&window, &mut buffer, 700);
            }
        }
    }

    /// „Neustart / Ausschalten“ und „Eltern-App“ sind Seiten mit „Zurück“ wie WLAN und Bluetooth; ein doppelter Tipp auf
    /// die Kachel schaltet nichts aus
    #[test]
    fn einstellungen_als_seiten() {
        use crate::ui::Command;
        let (window, ui, mut rx) = fenster();
        for m in base().into_iter().chain([UiMsg::Screen(Screen::Settings)]) {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 700);
        let mut tippe = |x, y| {
            tipp(&window, x, y);
            frames(&window, &mut buffer, 60);
            std::iter::from_fn(|| rx.try_recv().ok()).filter(|c| !matches!(c, Command::Wake)).collect::<Vec<Command>>()
        };
        // die Kachel, noch einmal an derselben Stelle, dann „Zurück“: nichts geht aus
        for (x, y) in [(200, 336), (200, 336), (32, 35)] {
            let b = tippe(x, y);
            assert!(b.is_empty(), "{b:?}");
        }
        assert!(!ui.get_power_dialog());
        for (x, neu) in [(200, true), (600, false)] {
            tippe(200, 336);
            assert!(ui.get_power_dialog());
            let b = tippe(x, 160);
            assert!(matches!(b[..], [Command::Power(r)] if r == neu), "{b:?}");
        }
        // offen gelassen und woanders hin: beim nächsten Mal wieder die vier Kacheln
        tippe(200, 336);
        apply_now(&ui, UiMsg::Screen(Screen::Home));
        assert!(!ui.get_power_dialog());
        // Eltern-App: „Zurück“ oben links und „Schließen“, daneben bleibt sie offen
        let link = crate::ui::LoginLink { url: "http://192.0.2.7/#login=0".into(), address: "192.0.2.7".into(), code: "482 913".into() };
        apply_now(&ui, UiMsg::Screen(Screen::Settings));
        apply_now(&ui, UiMsg::Parents(Some(link)));
        assert!(tippe(790, 470).is_empty());
        assert!(matches!(tippe(32, 35)[..], [Command::ParentsClose]));
        assert!(matches!(tippe(600, 415)[..], [Command::ParentsClose]));
    }

    /// Langes Drücken sortiert nichts und öffnet keine Titelliste, auch wenn die Eltern beides erlaubt haben; lange auf
    /// das WLAN-Zeichen führt weiter in die Einstellungen
    #[test]
    fn einfach_langes_druecken() {
        use crate::ui::Command;
        let (window, ui, mut rx) = fenster();
        for m in base().into_iter().chain([UiMsg::TrackSortable(true), UiMsg::SearchOn { search: false, sort: true }, einfach_an(), UiMsg::Now(now("spotify"))]) {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 100);
        halten(&window, 400.0, 242.0, 1300);
        let b: Vec<Command> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(b.iter().all(|c| matches!(c, Command::OpenHome(0))) && b.len() <= 1, "{b:?}");
        apply_now(&ui, UiMsg::Screen(Screen::Player));
        warten(650);
        frames(&window, &mut buffer, 50);
        halten(&window, 190.0, 270.0, 2800);
        assert!(rx.try_recv().is_err() && !ui.get_track_list_open());
        halten(&window, 764.0, 46.0, 3200);
        assert!(matches!(rx.try_recv(), Ok(Command::Settings)));
        // die Titelliste war offen, als die Eltern umschalten: zu
        apply_now(&ui, look(|_| {}));
        ui.set_track_list_open(true);
        apply_now(&ui, einfach_an());
        assert!(!ui.get_track_list_open());
    }

    /// Vorlesen: von selbst nur, wenn die Eltern es wollen, und dann nur das letzte; ein Tipp auf den Namen immer,
    /// außer die Box spricht nicht
    #[test]
    fn einfach_vorlesen() {
        use crate::ui::Command;
        let (window, ui, mut rx) = fenster();
        for m in base().into_iter().chain([einfach_an()]) {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 50);
        let mut befehle = || std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<Command>>();
        tipp(&window, 738, 242);
        warten(1200);
        assert!(befehle().is_empty(), "Blättern bleibt still");
        tipp(&window, 400, 434);
        assert!(matches!(&befehle()[..], [Command::Say(t)] if t == "Tilo"));
        apply_now(&ui, look(|d| (d.simple_view, d.auto_read) = (true, true)));
        for _ in 0..4 {
            tipp(&window, 738, 242);
            warten(120);
            frames(&window, &mut buffer, 10);
        }
        warten(1200);
        let b = befehle();
        assert!(matches!(&b[..], [Command::Say(t)] if t == "Sami"), "nur das letzte: {b:?}");
        let stumm = DisplayConfig { simple_view: true, auto_read: true, ..DisplayConfig::default() };
        apply_now(&ui, UiMsg::Look(Box::new(crate::app::look(&stumm, false))));
        frames(&window, &mut buffer, 50);
        tipp(&window, 62, 242);
        warten(1200);
        tipp(&window, 400, 434);
        assert!(befehle().is_empty(), "die Box spricht nicht");
    }

    /// Fünf Balken: voll ist die Grenze der Eltern, leise ist noch einer, stumm keiner
    #[test]
    fn einfach_lautstaerke_balken() {
        let (_window, ui, _rx) = fenster();
        apply_now(&ui, einfach_an());
        for (laut, grenze, soll) in [(0, 60, 0), (3, 60, 1), (30, 60, 3), (55, 60, 4), (60, 60, 5), (60, 100, 3), (100, 100, 5), (60, 40, 5)] {
            apply_now(&ui, UiMsg::VolumeMax(grenze));
            apply_now(&ui, UiMsg::Volume(laut));
            assert_eq!(ui.get_simple_loud(), soll, "{laut} von {grenze}");
        }
    }

    /// Sperrbild: Beim Tageslimit meldet ein Tipp auf die Figur das Vorlesen, in der Ruhezeit und ohne Einfache Ansicht nicht
    #[test]
    fn einfach_figur_im_sperrbild() {
        use crate::ui::Command;
        let (window, ui, mut rx) = fenster();
        for m in base() {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        for (an, quiet, soll) in [(false, false, 0), (true, true, 0), (true, false, 1)] {
            apply_now(&ui, look(|d| d.simple_view = an));
            apply_now(&ui, UiMsg::Playtime(LockView { locked: true, quiet, heading: "Heute war genug Musik".into(), sub: "Morgen geht's weiter".into(), ..LockView::default() }));
            frames(&window, &mut buffer, 40);
            tipp(&window, 180, 260);
            let b: Vec<Command> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
            assert!(b.len() == soll && b.iter().all(|c| matches!(c, Command::LockSay)), "{an} {quiet}: {b:?}");
        }
    }

    /// An und wieder aus: Jede Seite sieht danach genau so aus wie vorher
    #[test]
    fn einfach_an_und_aus_ist_wie_vorher() {
        let (window, ui, _rx) = fenster();
        let bild = |msgs: &[UiMsg], umweg: bool| {
            for m in base().into_iter().chain([UiMsg::Playtime(LockView::default())]).chain(msgs.iter().cloned()) {
                apply_now(&ui, m);
            }
            warten(30);
            if umweg {
                apply_now(&ui, einfach_an());
                window.request_redraw();
                window.draw_if_needed(|r| {
                    r.render(&mut vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480], 800);
                });
                apply_now(&ui, look(|_| {}));
            }
            let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(&mut buffer, 800);
            });
            buffer
        };
        let sperre = LockView { locked: true, heading: "Heute war genug Musik".into(), sub: "Morgen geht's weiter".into(), clock: "18:42".into(), ..LockView::default() };
        // (das laufende Lied auf der Startseite hat hüpfende Striche: angehalten vergleichen)
        let pause = NowData { state: NowState::Paused, ..now("spotify") };
        for (name, msgs) in [
            ("Startseite", vec![UiMsg::Now(pause), UiMsg::Playtime(LockView { chip: Some(8), ..LockView::default() })]),
            ("Player", vec![UiMsg::Now(now("spotify")), UiMsg::Screen(Screen::Player)]),
            ("Weiterhören", vec![UiMsg::Resume(home()), UiMsg::Screen(Screen::Resume)]),
            ("Hinweis", vec![UiMsg::Popup(Some("Erfunden".into()))]),
            ("Sperrbild", vec![UiMsg::Playtime(sperre)]),
        ] {
            assert!(bild(&msgs, false) == bild(&msgs, true), "{name} sieht nach dem Umschalten anders aus");
        }
    }

    /// Nachfrage „löschen?“ offen, dann ändert sich die Liste (neuer Suchlauf): Es muss das gemeinte Netz bleiben
    #[test]
    fn b19_nachfrage_trifft_das_gemeinte_netz() {
        let (window, ui, mut rx) = fenster();
        for m in base().into_iter().chain([UiMsg::Wifi(wifi()), UiMsg::Screen(Screen::Wifi)]) {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 60);
        'suche: for y in (100..480).step_by(8) {
            for x in (400..800).step_by(8) {
                tipp(&window, x, y);
                if ui.get_confirm_kind() == 1 && ui.get_confirm_text().contains("Nachbar") {
                    break 'suche;
                }
                ui.set_confirm_kind(0);
            }
        }
        assert_eq!(ui.get_confirm_kind(), 1, "Nachfrage offen: {}", ui.get_confirm_text());
        let mut neu = wifi();
        neu.rows.swap(0, 1);
        apply_now(&ui, UiMsg::Wifi(neu));
        while rx.try_recv().is_ok() {}
        let mut befehl = None;
        'ja: for y in (100..480).step_by(8) {
            for x in (100..700).step_by(8) {
                tipp(&window, x, y);
                while let Ok(c) = rx.try_recv() {
                    if let crate::ui::Command::WifiForget(ssid) = c {
                        befehl = Some(ssid);
                    }
                }
                if befehl.is_some() {
                    break 'ja;
                }
                ui.set_confirm_kind(1);
            }
        }
        assert_eq!(befehl.expect("Löschen kommt an"), "Nachbar-WLAN", "gelöscht würde ein anderes Netz");
    }

    /// BUG-24: „Netz hinzufügen“ bei offener Tastatur: „Verbinden“ liegt über der Tastatur und lässt sich antippen
    #[test]
    fn b24_verbinden_liegt_ueber_der_tastatur() {
        let (window, ui, mut rx) = fenster();
        let form = UiMsg::WifiForm { title: "WLAN hinzufügen".into(), ssid: String::new(), ask_ssid: true, secured: true };
        for m in base().into_iter().chain([form, UiMsg::Screen(Screen::WifiForm)]) {
            apply_now(&ui, m);
        }
        ui.set_form_ssid("Erfundenes-WLAN".into());
        ui.set_form_password("geheim123".into());
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 60);
        // (die Tastatur ist 228 px hoch: getippt wird nur darüber, unter der Kopfzeile)
        let mut gesendet = None;
        'suche: for y in (64..480 - 228).step_by(6) {
            for x in (8..800).step_by(10) {
                tipp(&window, x, y);
                while let Ok(c) = rx.try_recv() {
                    if let crate::ui::Command::WifiSubmit { ssid, .. } = c {
                        gesendet = Some(ssid);
                        break 'suche;
                    }
                }
                // (ein Tipp ins Feld nimmt nur den Fokus; die Eingaben bleiben)
                assert_eq!(ui.get_screen(), Screen::WifiForm as i32, "Tipp bei {x},{y} verlässt das Formular");
            }
        }
        assert_eq!(gesendet.as_deref(), Some("Erfundenes-WLAN"), "„Verbinden“ über der Tastatur nicht erreichbar");
    }

    fn zwei_geraete() -> Vec<BtData> {
        vec![
            BtData { name: "Beispiel-Kopfhörer".into(), mac: "00:11:22:33:44:55".into(), connected: false, busy: false, ..BtData::default() },
            BtData { name: "Beispiel-Lautsprecher".into(), mac: "66:77:88:99:AA:BB".into(), connected: true, busy: false, ..BtData::default() },
        ]
    }

    /// U-01: Auf der Bluetooth-Seite verbindet ein Tipp auf die Zeile oder auf „Verbinden“; der Papierkorb fragt nach
    #[test]
    fn u01_bluetooth_zeile_verbindet() {
        let (window, ui, mut rx) = fenster();
        for m in base().into_iter().chain([UiMsg::Bt { powered: true, paired: zwei_geraete(), found: vec![], scanning: false }, UiMsg::Screen(Screen::Bluetooth)]) {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 60);
        let erste = |c: &crate::ui::Command| matches!(c, crate::ui::Command::BtChoose(m) if m == "00:11:22:33:44:55");
        // (die Zeile links, wo nur der Name steht)
        tipp(&window, 120, 150);
        assert!(rx.try_recv().is_ok_and(|c| erste(&c)), "Tipp auf die Zeile verbindet nicht");
        // „Verbinden“ rechts, Papierkorb daneben: jeder Tipp rechts in der Zeile verbindet oder fragt nach dem Löschen
        let (mut verbinden, mut loeschen) = (0, 0);
        for x in (560..800).step_by(4) {
            tipp(&window, x, 154);
            while let Ok(c) = rx.try_recv() {
                verbinden += usize::from(erste(&c));
            }
            if ui.get_confirm_kind() == 2 {
                assert_eq!(ui.get_confirm_id(), "00:11:22:33:44:55");
                loeschen += 1;
                ui.set_confirm_kind(0);
            }
        }
        assert!(verbinden > 0 && loeschen > 0, "Verbinden {verbinden}×, Löschen {loeschen}×");
    }

    /// U-08: Ein Tipp auf das Zeichen oder die Prozente öffnet immer „Hören mit“, auch bei nur einem Kopfhörer, und
    /// wechselt nichts. Eine Kachel wählt das Gerät, das Fenster bleibt bis zum Ergebnis offen; X schließt es
    #[test]
    fn u08_hoeren_mit_auswahl() {
        use crate::ui::Command;
        let (window, ui, mut rx) = fenster();
        let output = |state, choosable, devices| UiMsg::Output { field: true, state, choosable, battery: Some(80), devices };
        for m in base().into_iter().chain([output(1, true, hoeren_mit(|_| {})), UiMsg::Screen(Screen::Player)]) {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 60);
        // wo öffnet ein Tipp das Fenster? Über Zeichen und Prozent hinweg ohne Lücke
        let oeffnet = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<Command>| {
            let mut xs = Vec::new();
            for x in (300..800).step_by(4) {
                tipp(&window, x, 36);
                if ui.get_out_pick_open() {
                    xs.push(x);
                    ui.set_out_pick_open(false);
                }
                while let Ok(c) = rx.try_recv() {
                    assert!(!matches!(c, Command::OutputPick(_)), "wechselt direkt statt zu fragen");
                }
            }
            xs
        };
        let xs = oeffnet(&mut rx);
        assert!(xs.len() >= 34, "Zeichen und Prozent (147 px breit) öffnen: {xs:?}");
        assert!(xs.windows(2).all(|w| w[1] - w[0] == 4), "Lücke: {xs:?}");
        let mut tippen = |x, y| {
            ui.set_out_pick_open(true);
            frames(&window, &mut buffer, 2);
            tipp(&window, x, y);
            let mut wahl = None;
            while let Ok(c) = rx.try_recv() {
                if let Command::OutputPick(m) = c {
                    wahl = Some(m);
                }
            }
            (wahl, ui.get_out_pick_open())
        };
        // links die Box, rechts der Kopfhörer, der schon spielt (nur schließen), oben rechts X, daneben zu
        assert_eq!(tippen(250, 260), (Some(String::new()), true), "Box: Das Fenster wartet auf das Ergebnis");
        assert_eq!(tippen(550, 260), (None, false), "spielt schon");
        assert_eq!(tippen(656, 127), (None, false), "X");
        assert_eq!(tippen(40, 400), (None, false), "daneben");
        assert_eq!(tippen(400, 110), (None, true), "Überschrift");
        // hat es geklappt, schließt die Box das Fenster; auch ein Seitenwechsel schließt es
        for zu in [UiMsg::OutputWindow(false), UiMsg::Screen(Screen::Player), output(0, false, vec![])] {
            ui.set_out_pick_open(true);
            apply_now(&ui, zu);
            assert!(!ui.get_out_pick_open());
        }
        // dürfen die Kinder nicht wechseln, öffnet sich nichts
        frames(&window, &mut buffer, 2);
        assert!(oeffnet(&mut rx).is_empty());
    }

    /// U-03: Ab dem zweiten Schritt der Einrichtung führt ein Pfeil oben links zurück, auch beim Namen
    #[test]
    fn u03_einrichtung_hat_einen_zurueck_pfeil() {
        let (window, ui, mut rx) = fenster();
        let zurueck = |b: &[crate::ui::Command]| b.iter().any(|c| matches!(c, crate::ui::Command::SetupPrev));
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        for (step, soll) in [(0, false), (1, true), (2, true), (3, true), (4, true), (5, false)] {
            for m in base().into_iter().chain(setup(step, |_| {})) {
                apply_now(&ui, m);
            }
            frames(&window, &mut buffer, 30);
            while rx.try_recv().is_ok() {}
            tipp(&window, 34, 28);
            let mut befehle = Vec::new();
            while let Ok(c) = rx.try_recv() {
                befehle.push(c);
            }
            assert_eq!(zurueck(&befehle), soll, "Schritt {step}");
        }
    }

    /// U-02: Beim verbundenen WLAN warnt die Nachfrage, dass die Box danach offline ist; beim anderen nicht
    #[test]
    fn u02_warnung_beim_verbundenen_wlan() {
        let (window, ui, _rx) = fenster();
        for m in base().into_iter().chain([UiMsg::Wifi(wifi()), UiMsg::Screen(Screen::Wifi)]) {
            apply_now(&ui, m);
        }
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 60);
        let mut texte = std::collections::BTreeMap::new();
        for y in (212..480).step_by(8) {
            for x in (400..800).step_by(8) {
                tipp(&window, x, y);
                if ui.get_confirm_kind() == 1 {
                    texte.insert(ui.get_confirm_id().to_string(), ui.get_confirm_text().to_string());
                    ui.set_confirm_kind(0);
                }
            }
        }
        let warnung = "Die Box ist dann ohne Internet und vom Handy nicht mehr erreichbar. Neu verbinden geht nur am Display der Box.";
        assert!(texte["Beispiel-WLAN"].contains(warnung), "{texte:?}");
        assert!(!texte["Nachbar-WLAN"].contains("ohne Internet"), "{texte:?}");
        assert!(texte.values().all(|t| t.contains("löschen?") && !t.contains("vergessen")));
    }

    /// Die Seite `bild` überall antippen: welche Befehle kommen, und wo
    fn abtippen(bild: &str) -> Vec<(crate::ui::Command, i32, i32)> {
        let (window, ui, mut rx) = fenster();
        let seite = scenes().into_iter().find(|(name, _)| name == bild).unwrap_or_else(|| panic!("Bild „{bild}“ gibt es nicht")).1;
        let zeigen = || {
            for m in base().into_iter().chain(seite.clone()) {
                apply_now(&ui, m);
            }
        };
        zeigen();
        let mut buffer = vec![Rgb8Pixel { r: 0, g: 0, b: 0 }; 800 * 480];
        frames(&window, &mut buffer, 400);
        let mut alle = Vec::new();
        for y in (6..480).step_by(14) {
            for x in (6..800).step_by(14) {
                tipp(&window, x, y);
                let vorher = alle.len();
                while let Ok(c) = rx.try_recv() {
                    alle.push((c, x, y));
                }
                if alle.len() > vorher {
                    zeigen();
                }
                ui.set_confirm_kind(0);
                ui.set_power_dialog(false);
            }
        }
        alle
    }

    /// Jeder Knopf schickt beim Antippen seinen Befehl (was die Box dann tut: app/befund.rs)
    #[test]
    fn knoepfe_am_display() {
        use crate::ui::Command;
        type Passt = fn(&Command) -> bool;
        let soll: Vec<(&str, Vec<(&str, Passt)>)> = vec![
            ("weiterhoeren", vec![("Cover", |c| matches!(c, Command::OpenResume(_))), ("Name", |c| matches!(c, Command::Say(t) if !t.is_empty()))]),
            (
                "player",
                vec![
                    ("voriger Titel", |c| matches!(c, Command::Prev)),
                    ("zurückspulen", |c| matches!(c, Command::SeekBy(-30))),
                    ("vorspulen", |c| matches!(c, Command::SeekBy(30))),
                    ("Balken vorn", |c| matches!(c, Command::SeekTo(f) if *f < 0.2)),
                    ("Balken hinten", |c| matches!(c, Command::SeekTo(f) if *f > 0.8)),
                ],
            ),
            ("player-zufall", vec![("Zufall", |c| matches!(c, Command::Shuffle))]),
            ("hoeren-mit-kopfhoerer", vec![("Hören mit", |c| matches!(c, Command::OutputOpen))]),
            ("hinweis", vec![("OK", |c| matches!(c, Command::PopupOk))]),
            (
                "einstellungen",
                vec![
                    ("Netzwerk", |c| matches!(c, Command::SettingsTile(0))),
                    ("Bluetooth", |c| matches!(c, Command::SettingsTile(1))),
                    ("Eltern-App", |c| matches!(c, Command::SettingsTile(3))),
                ],
            ),
            ("eltern-qr", vec![("schließen", |c| matches!(c, Command::ParentsClose))]),
            ("ha-warten", vec![("Abbrechen", |c| matches!(c, Command::HaCancel))]),
            (
                "wlan",
                vec![
                    ("Netz hinzufügen", |c| matches!(c, Command::WifiAdd)),
                    ("WPS", |c| matches!(c, Command::WifiWps)),
                    ("Passwort ändern", |c| matches!(c, Command::WifiChange(_))),
                ],
            ),
            ("bluetooth", vec![("ausschalten", |c| matches!(c, Command::BtPower(false))), ("Suchen", |c| matches!(c, Command::BtScan))]),
            ("bluetooth-aus", vec![("einschalten", |c| matches!(c, Command::BtPower(true)))]),
            ("bluetooth-suche", vec![("Koppeln", |c| matches!(c, Command::BtPair(0)))]),
            ("einrichtung-willkommen", vec![("Los geht's", |c| matches!(c, Command::SetupNext))]),
            ("einrichtung-wlan", vec![("WLAN wählen", |c| matches!(c, Command::SetupWifi)), ("WPS", |c| matches!(c, Command::WifiWps))]),
            ("einrichtung-wps", vec![("Abbrechen", |c| matches!(c, Command::WpsCancel))]),
            ("einrichtung-handy", vec![("weiter", |c| matches!(c, Command::SetupNext))]),
            ("einrichtung-handy-verbunden", vec![("neuer QR-Code", |c| matches!(c, Command::SetupQr))]),
            ("einrichtung-fertig", vec![("fertig", |c| matches!(c, Command::SetupNext))]),
            ("sortieren", vec![("Fertig", |c| matches!(c, Command::SortDone))]),
            ("wegnehmen", vec![("Kreuz", |c| matches!(c, Command::Wegnehmen(0))), ("Fertig", |c| matches!(c, Command::SortDone))]),
        ];
        // (jede Seite in ihrem eigenen Faden, höchstens vier zugleich)
        let mut fehlt = Vec::new();
        for teil in soll.chunks(4) {
            let laeufe: Vec<_> = teil.iter().map(|(bild, _)| { let bild = bild.to_string(); std::thread::spawn(move || abtippen(&bild)) }).collect();
            for ((bild, knoepfe), lauf) in teil.iter().zip(laeufe) {
                let alle = lauf.join().unwrap_or_else(|_| panic!("Seite „{bild}“ abgebrochen"));
                for (name, passt) in knoepfe {
                    if !alle.iter().any(|(c, ..)| passt(c)) {
                        let mut gesehen: Vec<_> = alle.iter().map(|(c, ..)| format!("{c:?}")).collect();
                        gesehen.sort();
                        gesehen.dedup();
                        fehlt.push(format!("{bild}: „{name}“ schickt nichts (gesehen: {})", gesehen.join(", ")));
                    }
                }
            }
        }
        assert!(fehlt.is_empty(), "{}", fehlt.join("\n"));
    }
}
