//! Suche am Display, durchgespielt wie ein Kind sie bedient, mit der erfundenen Gegenstelle (ohne Netz, ohne Fenster)

use super::*;
use crate::config::{ParentSettings, SearchConfig};

pub(in crate::app) struct Play {
    pub(in crate::app) app: App,
    pub(in crate::app) inbox: Inbox,
    dir: std::path::PathBuf,
}

impl Drop for Play {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const MEDIA: &str = r#"{"items":[
  {"id":"a1","artist":"Lumi","title":"Mondgarten","category":"audiobook","cover":"","source":{"kind":"spotify","uri":"spotify:album:Eltern1"}},
  {"id":"a2","artist":"Lumi","title":"Sternschnuppen","category":"audiobook","cover":"","source":{"kind":"spotify","uri":"spotify:album:Eltern2"}},
  {"id":"a3","artist":"Tilo","title":"Der Drache","category":"audiobook","cover":"","source":{"kind":"spotify","uri":"spotify:album:Eltern3"}},
  {"id":"r1","artist":"","title":"Beispielfunk","category":"other","cover":"","source":{"kind":"radio","stream":"https://radio.example/1"}}]}"#;

pub(in crate::app) fn play(name: &str, search: SearchConfig) -> Play {
    let dir = std::env::temp_dir().join(format!("zepobox-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = Config { data_dir: dir.clone(), cache_dir: dir.join("cache"), runtime_dir: dir.join("run"), simulate: true, media_file: Some(dir.join("media.json")), search, ..Config::default() };
    config.power.kind = PowerKind::Simulated;
    config.spotify.search_file = dir.join("spotify-suche.json");
    config.spotify.konto_file = dir.join("spotify-konto.json");
    config.spotify.sync_file = dir.join("spotify-sync.json");
    let id = "0123456789abcdef0123456789abcdef";
    std::fs::write(&config.spotify.search_file, format!(r#"{{"client_id":"{id}","client_secret":"{id}"}}"#)).unwrap();
    std::fs::write(&config.spotify.konto_file, r#"{"refresh_token":"x"}"#).unwrap();
    std::fs::write(dir.join("media.json"), MEDIA).unwrap();
    std::fs::write(config.parent_settings_file(), serde_json::to_vec(&ParentSettings::from_config(&config)).unwrap()).unwrap();
    let (tx, remote) = unbounded_channel();
    let http = reqwest::Client::new();
    let (shared, bt) = (Shared::default(), Bt::new(true));
    let suche = Arc::new(Suche::new(config.clone(), http.clone(), tx.clone(), Arc::new(tokio::sync::Mutex::new(()))));
    let ha = Ha::new(config.clone(), shared.clone(), tx, bt.clone(), http.clone(), Ui::detached(), suche.clone());
    let https = crate::https::Https::new(&config);
    let links = Links { auth: Auth::load(Some(dir.join("auth.json"))), shared, remote, net: Net::new(true), bt, ha, suche, https, http };
    let (app, inbox) = build(config, Ui::detached(), links);
    let mut p = Play { app, inbox, dir };
    p.app.spotify_state = SpotifyState::Ready;
    p.app.build_home();
    p
}

fn all_on() -> SearchConfig {
    SearchConfig { display: true, pool: true, wishes: true, tracks: true, playlists: true, playlist_create: true, playlist_delete: true, podcasts: true, radio: true, sort_start: true, ..SearchConfig::default() }
}

impl Play {
    async fn cmd(&mut self, c: Command) {
        self.app.on_command(c).await;
        // warten, bis nichts mehr nachkommt (eine laufende Aktion schreibt Dateien, und alle Tests teilen sich den Abstand zwischen
        // zwei Anfragen: Auf einem vollen Rechner reichten 10 s nicht, 29.12.2026)
        let start = Instant::now();
        loop {
            tokio::select! {
                Some(Internal::Search(m)) = self.inbox.internal.recv() => self.app.on_search(m),
                Some(r) = self.inbox.remote.recv() => self.app.on_remote(r).await,
                () = tokio::time::sleep(Duration::from_millis(60)) => {
                    let page = match self.app.search.pages.last() {
                        Some((Page::Album(p), _)) => p.busy || (p.view == View::Songs && p.songs.is_none()),
                        Some((Page::Artist(p), _)) => p.busy || p.loading,
                        None => false,
                    };
                    if !(page || self.app.search.found.values().any(|f| f.busy)) || start.elapsed() > Duration::from_secs(90) {
                        break;
                    }
                }
            }
        }
    }

    async fn write(&mut self, text: &str) {
        for c in text.chars() {
            self.app.on_command(Command::SearchKey(c.to_string())).await;
        }
    }

    /// Die Cover, die gerade zu sehen sind
    fn names(&self) -> Vec<String> {
        self.rows().iter().map(|r| r.name.clone()).collect()
    }

    fn rows(&self) -> Vec<Row> {
        match self.app.search.pages.last() {
            Some((Page::Album(p), _)) => self.app.album_rows(p).1,
            Some((Page::Artist(p), _)) => self.app.artist_rows(p).0,
            None => self.app.search_rows().0,
        }
    }

    async fn tap(&mut self, name: &str) {
        let at = self.names().iter().position(|n| n == name).unwrap_or_else(|| panic!("„{name}“ fehlt in {:?}", self.names()));
        // (ein Kind, das erst hinsieht)
        self.app.search.seite_seit = None;
        self.cmd(Command::SearchTap(at, self.app.search.reihe.1)).await;
    }

    /// Auf eine Antwort warten, die von selbst kommt
    async fn until(&mut self, name: &str) {
        for _ in 0..200 {
            if self.names().iter().any(|n| n == name) {
                return;
            }
            self.cmd(Command::Wake).await;
        }
        panic!("„{name}“ kommt nicht: {:?}", self.names());
    }

    fn on_box(&self, title: &str) -> bool {
        self.app.media.items.iter().any(|i| i.title == title)
    }
}

#[tokio::test]
async fn off_means_no_search() {
    let mut p = play("aus", SearchConfig::default());
    p.cmd(Command::Search).await;
    assert_eq!(p.app.screen, Screen::Home);
    p.cmd(Command::SortStart(0)).await;
    assert!(!p.app.search.sorting);
}

#[tokio::test]
async fn child_wishes_an_album_and_steps_back() {
    let mut p = play("wunsch", all_on());
    p.cmd(Command::Search).await;
    assert_eq!(p.names(), ["Spotify", "Playlists", "Podcasts", "Radio"], "„Einträge verwalten“ erst, wenn es welche gibt");
    p.tap("Spotify").await;
    assert!(p.app.search.keys, "bei Spotify gleich die Tastatur");
    p.write("BANDE").await;
    assert_eq!(p.names(), ["Bei Spotify suchen"]);
    p.cmd(Command::SearchKey("OK".into())).await;
    assert!(!p.app.search.keys);
    let first = p.names().len();
    assert!(first > 10);
    // Nahe am Ende: die nächste Seite
    p.cmd(Command::SearchNearEnd(first - 2)).await;
    assert!(p.names().len() > first);
    p.tap("Folge 3: Der Test").await;
    assert_eq!(p.names(), ["Folge 3: Der Test", "Wünschen", "Songs"]);
    p.tap("Wünschen").await;
    assert_eq!(p.names(), ["Hörspiele", "Musik", "Radio & Podcasts"]);
    p.cmd(Command::Back).await;
    assert_eq!(p.names().len(), 3, "ein Schritt zurück, nicht gleich ganz");
    p.tap("Wünschen").await;
    p.tap("Hörspiele").await;
    assert_eq!(p.app.suche.open_wishes(), 1);
    assert!(p.app.search.pages.is_empty() && !p.on_box("Folge 3: Der Test"));
    p.tap("Folge 3: Der Test").await;
    assert_eq!(p.names()[1], "Gewünscht");
    p.cmd(Command::Back).await;
    // Folge 13 hat Songs, die nicht für Kinder sind
    p.tap("Folge 13: Der Test").await;
    p.until("Nicht für Kinder").await;
    p.cmd(Command::Back).await;
    p.cmd(Command::Back).await;
    assert!(p.app.search.at_start() && p.app.screen == Screen::Search);
    p.cmd(Command::Back).await;
    assert_eq!(p.app.screen, Screen::Home);
}

#[tokio::test]
async fn child_fetches_moves_and_removes() {
    let mut p = play("holen", all_on());
    let show = Ding::new(Art::Playlist, "Liste1", "Regentage", "", "");
    p.app.suche.pool_add(show).unwrap();
    p.cmd(Command::Search).await;
    p.cmd(Command::SearchField).await;
    p.write("REG").await;
    assert_eq!(p.names()[0], "Regentage");
    assert!(p.rows()[0].mark == Mark::Plus);
    p.tap("Regentage").await;
    assert_eq!(p.names(), ["Regentage", "Abspielen", "Auf die Startseite"]);
    // Abspielen, ohne es zu holen; der Weg zurück führt wieder hierher
    p.tap("Abspielen").await;
    assert_eq!((p.app.screen, p.app.current.is_some(), p.on_box("Regentage")), (Screen::Player, true, false));
    p.cmd(Command::Back).await;
    assert_eq!((p.app.screen, p.names().len()), (Screen::Search, 3));
    p.tap("Auf die Startseite").await;
    p.tap("Musik").await;
    assert!(p.on_box("Regentage"));
    // Jetzt gibt es „Einträge verwalten“
    p.cmd(Command::Back).await;
    p.tap("Einträge verwalten").await;
    p.tap("Regentage").await;
    assert_eq!(p.names(), ["Regentage", "Woanders hin", "Entfernen"]);
    p.tap("Woanders hin").await;
    assert_eq!(p.names(), ["Hörspiele", "Radio & Podcasts"], "nicht dorthin, wo es schon ist");
    p.tap("Hörspiele").await;
    assert_eq!(p.app.media.items.iter().find(|i| i.title == "Regentage").unwrap().category, "audiobook");
    p.tap("Regentage").await;
    p.tap("Entfernen").await;
    p.tap("Ja, entfernen").await;
    // (erst die Datei: So zeigt ein roter Lauf, ob falsch gespeichert wurde oder nur die Anzeige noch fehlt)
    let datei = MediaList::load(&p.app.config.media_file()).unwrap();
    let mal = |titel: &str| datei.items.iter().filter(|i| i.title == titel).count();
    assert_eq!((mal("Regentage"), mal("Mondgarten")), (0, 1), "gespeichert");
    assert!(!p.on_box("Regentage") && p.on_box("Mondgarten"));
}

#[tokio::test]
async fn whole_artist_from_the_pool() {
    let mut p = play("kuenstler", all_on());
    p.app.suche.pool_add(Ding::new(Art::Artist, "Artist1", "Erfundene Bande", "", "")).unwrap();
    p.cmd(Command::Search).await;
    p.write("ERF").await;
    p.tap("Erfundene Bande").await;
    assert_eq!(p.names().len(), 10, "die Box kannte noch keine Alben: Beim Öffnen holt sie die ersten");
    // schon zu viel geblättert: still, und später geht es weiter
    crate::spotify_anfragen::geblaettert_bis(true);
    p.app.search_near_end(9);
    p.app.load_albums(true);
    p.cmd(Command::Wake).await;
    let Some((Page::Artist(seite), _)) = p.app.search.pages.last() else { panic!("Künstler offen") };
    assert!(seite.more && !seite.loading && seite.failed.is_none());
    assert_eq!(p.names().len(), 10);
    crate::spotify_anfragen::geblaettert_bis(false);
    p.app.search_near_end(9);
    p.cmd(Command::Wake).await;
    assert_eq!(p.names().len(), 14, "am Ende der Reihe die nächsten");
    p.app.search.seite_seit = None;
    p.cmd(Command::SearchButton).await;
    p.tap("Hörspiele").await;
    assert_eq!(p.app.suche.own().len(), 1);
}

#[tokio::test]
async fn new_playlist_and_a_song() {
    let mut p = play("liste", all_on());
    p.cmd(Command::Search).await;
    p.tap("Playlists").await;
    p.tap("Neue Playlist").await;
    p.write("LIEDER").await;
    p.cmd(Command::SearchKey("OK".into())).await;
    p.tap("Musik").await;
    assert!(p.on_box("LIEDER") && !p.app.search.naming);
    assert_eq!(p.names(), ["Neue Playlist", "LIEDER"]);
    p.cmd(Command::Back).await;
    p.write("PROBE").await;
    p.tap("Bei Spotify suchen").await;
    p.tap("Lied 1").await;
    p.tap("Wünschen").await;
    p.tap("LIEDER").await;
    let wish = p.app.suche.wishes().0[0].clone();
    assert_eq!(wish.playlist.unwrap().name, "LIEDER");
    p.app.suche.decide(&wish.id, true).await.unwrap();
    // Wieder löschen (die erfundene Gegenstelle merkt sich Playlists)
    p.cmd(Command::Back).await;
    p.tap("Einträge verwalten").await;
    p.tap("LIEDER").await;
    assert_eq!(p.names(), ["LIEDER", "Woanders hin", "Songs herausnehmen", "Entfernen", "Ganz löschen"]);
    p.tap("Songs herausnehmen").await;
    p.tap("Lied 1").await;
    p.tap("Ja, herausnehmen").await;
    p.tap("LIEDER").await;
    p.tap("Ganz löschen").await;
    p.tap("Ja, ganz löschen").await;
    assert!(!p.on_box("LIEDER"));
}

#[tokio::test]
async fn podcasts_without_approval() {
    let mut p = play("podcasts", all_on());
    p.cmd(Command::Search).await;
    p.tap("Podcasts").await;
    assert_eq!(p.names(), ["Forscherbande", "Gute-Nacht-Funk"], "Tipps");
    p.tap("Forscherbande").await;
    p.tap("Auf die Startseite").await;
    p.tap("Radio & Podcasts").await;
    assert!(p.on_box("Forscherbande"));
    assert_eq!(p.names(), ["Gute-Nacht-Funk"]);
}

#[tokio::test]
async fn library_hits_and_way_back() {
    let mut p = play("treffer", SearchConfig { display: true, ..SearchConfig::default() });
    p.cmd(Command::Search).await;
    p.write("LU").await;
    assert_eq!(p.names(), ["Lumi"]);
    p.tap("Lumi").await;
    assert_eq!(p.app.screen, Screen::List);
    // Die Eltern ändern etwas: die offene Liste bleibt offen
    p.app.on_remote(Remote::Reload).await;
    assert_eq!((p.app.screen, p.app.list.as_ref().unwrap().entries.len()), (Screen::List, 2));
    p.cmd(Command::Back).await;
    assert_eq!((p.app.screen, p.names()), (Screen::Search, vec!["Lumi".to_string()]));
    // … und verschwindet erst, wenn es sie nicht mehr gibt
    p.tap("Lumi").await;
    std::fs::write(p.dir.join("media.json"), r#"{"items":[]}"#).unwrap();
    p.app.on_remote(Remote::Reload).await;
    assert_eq!(p.app.screen, Screen::Search);
}

#[tokio::test]
async fn child_sorts_the_start_page() {
    let mut p = play("sortieren", all_on());
    let home = |p: &Play| p.app.home.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
    assert_eq!(home(&p), ["Lumi", "Tilo"]);
    p.cmd(Command::SortMove(1, 0)).await;
    assert_eq!(home(&p), ["Lumi", "Tilo"], "nur beim Sortieren");
    p.cmd(Command::SortStart(0)).await;
    p.cmd(Command::SortMove(1, 0)).await;
    assert_eq!(home(&p), ["Tilo", "Lumi"]);
    p.cmd(Command::Back).await;
    assert!(!p.app.search.sorting);
    p.app.build_home();
    assert_eq!(home(&p), ["Tilo", "Lumi"]);
    // Dürfen sie es nicht mehr: wieder A bis Z
    p.app.config.search.sort_start = false;
    p.app.build_home();
    assert_eq!(home(&p), ["Lumi", "Tilo"]);
    p.app.config.search.sort_start = true;
    p.cmd(Command::SortStart(0)).await;
    p.cmd(Command::SortReset).await;
    assert_eq!(home(&p), ["Lumi", "Tilo"]);
}

/// Die Eltern schalten das Sortieren ab, während die Cover wackeln: Das Kind verschiebt nichts mehr, seine Reihenfolge
/// bleibt stehen; und was die Eltern sortieren, steht so am Display
#[tokio::test]
async fn eltern_uebernehmen_das_sortieren() {
    let mut p = play("sort-eltern", all_on());
    let home = |p: &Play| p.app.home.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
    p.app.build_home();
    p.cmd(Command::SortStart(0)).await;
    let vorher = home(&p);
    p.cmd(Command::SortMove(0, 1)).await;
    let vom_kind = home(&p);
    assert_ne!(vorher, vom_kind);
    p.app.suche.order_uebernehmen();
    let mut neu = p.app.config.clone();
    neu.search.sort_start = false;
    std::fs::write(neu.parent_settings_file(), serde_json::to_vec(&ParentSettings::from_config(&neu)).unwrap()).unwrap();
    p.app.on_remote(Remote::Reload).await;
    assert!(!p.app.config.search.sort_start && !p.app.search.sorting, "das Wackeln ist zu Ende");
    p.cmd(Command::SortMove(0, 1)).await;
    p.cmd(Command::SortReset).await;
    assert_eq!(home(&p), vom_kind);
    let tab = p.app.sort_keys().0;
    let mut keys: Vec<String> = p.app.home.iter().map(Artist::key).collect();
    keys.reverse();
    assert!(p.app.suche.set_order_eltern(&tab, keys));
    p.app.build_home();
    assert_eq!(home(&p), vorher);
}

/// Tester-Befund: Während „Wünschen“ noch läuft, geht das Kind zurück und öffnet etwas anderes.
/// Die späte Antwort darf die neue Seite nicht schließen.
#[tokio::test]
async fn b11_zurueck_waehrend_eine_aktion_laeuft() {
    let mut p = play("b11", all_on());
    p.cmd(Command::Search).await;
    p.tap("Spotify").await;
    p.write("BANDE").await;
    p.cmd(Command::SearchKey("OK".into())).await;
    p.tap("Folge 3: Der Test").await;
    p.tap("Wünschen").await;
    let at = p.names().iter().position(|n| n == "Hörspiele").unwrap();
    // antippen, aber die Antwort noch nicht abwarten
    p.app.search.seite_seit = None;
    p.app.on_command(Command::SearchTap(at, p.app.search.reihe.1)).await;
    for _ in 0..3 {
        if !p.app.search.pages.is_empty() {
            p.app.on_command(Command::Back).await;
        }
    }
    assert!(p.app.search.pages.is_empty(), "zurück bei den Treffern");
    let at = p.names().iter().position(|n| n == "Folge 4: Der Test").unwrap();
    p.app.search.seite_seit = None;
    p.app.on_command(Command::SearchTap(at, p.app.search.reihe.1)).await;
    assert_eq!(p.app.search.pages.len(), 1, "Folge 4 ist offen");
    p.cmd(Command::Wake).await;
    p.cmd(Command::Wake).await;
    assert_eq!(p.app.search.pages.len(), 1, "die Seite von Folge 4 ist von selbst zugegangen");
}

/// Eine Single ist bei Spotify ein „Album“ mit einem Titel. Für das Kind bleibt es ein Song: vor und nach der Freigabe
/// des Künstlers, nur einmal in der Reihe, und ohne ihn in einem „Album“ aussuchen zu müssen
#[tokio::test]
async fn single_bleibt_ein_song() {
    let mut p = play("single", all_on());
    // (die erfundene Playlist gibt es, sobald jemand nach ihr fragt)
    p.app.suche.songs("EigeneSingles").await.unwrap();
    let was = |p: &Play| p.rows().into_iter().filter(|r| r.tile.is_none()).map(|r| (r.name, r.kind, r.sub)).collect::<Vec<_>>();
    p.cmd(Command::Search).await;
    p.write("solo").await;
    p.tap("Bei Spotify suchen").await;
    let song = ("Regenlied".to_string(), "Song", "Song · Tina Solo".to_string());
    let vorher = was(&p);
    assert_eq!(vorher.iter().filter(|r| r.0 == "Regenlied").collect::<Vec<_>>(), [&song], "{vorher:?}");
    assert!(vorher.contains(&("Folge 2: Der Test".into(), "Album", "Album · Tina Solo".into())), "{vorher:?}");
    assert!(vorher.contains(&("Tina Solo".into(), "", "Künstler".into())), "Künstler: rund, ohne Schild");
    // noch nicht freigegeben: wünschen, für die Startseite oder eine Playlist
    p.tap("Regenlied").await;
    assert_eq!(p.names(), ["Regenlied", "Wünschen", "In eine Playlist"], "kein „Songs“ mit einem einzigen Titel");
    p.tap("In eine Playlist").await;
    assert_eq!(p.names().len(), 3, "ohne Playlist auf der Startseite nur ein Hinweis");
    p.cmd(Command::Back).await;

    // der Künstler ist freigegeben: Der Song bleibt ein Song und steht nicht doppelt da
    p.app.suche.pool_add(Ding::new(Art::Artist, "Solo", "Tina Solo", "", "")).unwrap();
    let single = Album { id: "SoloAlbum1".into(), name: "Regenlied".into(), single: true, tracks: 1, ..Album::default() };
    p.app.suche.keep_albums("Solo", vec![single], true);
    let playlist = Ding::new(Art::Playlist, "EigeneSingles", "Meine Lieder", "", "");
    p.app.suche.pool_add(playlist).unwrap();
    let id = p.app.suche.pool().iter().find(|e| e.ding.art == Art::Playlist).unwrap().id.clone();
    p.app.suche.add_from_pool(&id, None, "music").await.unwrap();
    p.app.on_remote(Remote::Reload).await;
    p.app.search.info = p.app.suche.info().await;
    p.cmd(Command::Back).await;
    p.cmd(Command::Back).await;
    p.cmd(Command::Search).await;
    p.write("regen solo").await;
    p.tap("Bei Spotify suchen").await;
    let nachher = was(&p);
    assert_eq!(nachher.iter().filter(|r| r.0 == "Regenlied").collect::<Vec<_>>(), [&song], "{nachher:?}");
    p.tap("Regenlied").await;
    assert_eq!(p.names(), ["Regenlied", "Abspielen", "Auf die Startseite", "In eine Playlist"]);
    p.tap("In eine Playlist").await;
    assert_eq!(p.names(), ["Meine Lieder"], "gleich die Playlist aussuchen, nicht erst den Titel");
    p.tap("Meine Lieder").await;
    assert!(p.app.suche.containing("SoloAlbum1Lied1").await.contains("EigeneSingles"));
}

/// Spotify macht Pause: „Bei Spotify suchen“ zeigt trotzdem, was auf der Box, freigegeben oder gemerkt ist
#[tokio::test]
async fn spotify_pause_zeigt_was_trotzdem_geht() {
    use crate::diagnose::ereignis::SpotifyWas;
    let mut p = play("spotifypause", all_on());
    p.app.suche.pool_add(Ding::new(Art::Artist, "Solo", "Lumi und die Bande", "", "")).unwrap();
    p.cmd(Command::Search).await;
    p.tap("Spotify").await;
    p.write("bande").await;
    p.app.ask(Mode::Spotify, 0);
    p.until("Folge 1: Der Test").await;
    // (nur von Folge 1 weiß die Box, dass sie für Kinder ist)
    p.app.suche.album_explicit("Artist1Album1").await.unwrap();
    crate::spotify_api::ablehnen(600, false, SpotifyWas::Suche);
    p.app.push_search(None);
    let namen = p.names();
    for da in ["Lumi und die Bande", "Erfundene Bande", "Folge 1: Der Test"] {
        assert!(namen.iter().any(|n| n == da), "{da} fehlt: {namen:?}");
    }
    assert!(!namen.iter().any(|n| n == "Folge 2: Der Test" || n.starts_with("Lied")), "scheitert in der Pause: {namen:?}");
    // etwas, wonach noch niemand gesucht hat: was auf der Box ist, und die Diagnose erfährt von der Absage
    crate::diagnose::ABSAGEN.with(|a| a.borrow_mut().clear());
    p.cmd(Command::Back).await;
    p.cmd(Command::Search).await;
    p.tap("Spotify").await;
    p.write("lumi").await;
    p.app.ask(Mode::Spotify, 0);
    p.cmd(Command::Wake).await;
    assert_eq!(p.names(), ["Lumi", "Lumi und die Bande"]);
    use crate::diagnose::ereignis::{AbsageGrund, AbsageWo};
    assert_eq!(crate::diagnose::ABSAGEN.with(|a| a.borrow().clone()), [(AbsageWo::Suche, AbsageGrund::SpotifyPause)]);
    // … und ganz ohne Treffer nur der Satz
    p.app.search.text = "gibtsnirgends".into();
    p.app.push_search(None);
    assert!(p.names().is_empty() && p.app.search_rows().1 == PAUSE);
    // „Suchen“ schließt die Tastatur und mit ihr die Zeile über den Treffern: dann kurz als Hinweis
    let hinweise = |p: &Play| p.app.ui.gesendet.lock().unwrap().iter().filter(|m| matches!(m, UiMsg::Toast(t) if t == PAUSE)).count();
    let vorher = hinweise(&p);
    (p.app.search.text, p.app.search.keys) = ("mond".into(), true);
    p.app.ask(Mode::Spotify, 0);
    p.cmd(Command::Wake).await;
    assert_eq!(hinweise(&p), vorher, "steht schon da");
    p.app.search.text = "sterne".into();
    p.cmd(Command::SearchKey("OK".into())).await;
    assert!(!p.app.search.keys);
    assert_eq!(hinweise(&p), vorher + 1);
}

/// 26.12.2026: Auf der Startseite standen Podcasts, die niemand bewusst geholt hatte. Zwei schnelle Tipps auf „Auf die
/// Startseite“ trafen mit dem zweiten schon einen Reiter
#[tokio::test]
async fn doppeltipp_holt_nichts_auf_die_startseite() {
    let mut p = play("doppeltipp", all_on());
    p.cmd(Command::Search).await;
    p.tap("Podcasts").await;
    p.tap("Forscherbande").await;
    let at = p.names().iter().position(|n| n == "Auf die Startseite").unwrap();
    p.tap("Auf die Startseite").await;
    // (der zweite Tipp, bevor die neue Seite zu sehen ist: Er gehört noch zur alten Reihe)
    p.cmd(Command::SearchTap(at, p.app.search.reihe.1 - 1)).await;
    // (… und kurz danach)
    // (auf einem langsamen Rechner wäre die Sperre sonst schon vorbei: Jeder Tipp kommt gleich nach dem Seitenwechsel)
    for i in 0..3 {
        p.app.seite_neu_zu_sehen();
        p.cmd(Command::SearchTap(i, p.app.search.reihe.1)).await;
    }
    assert!(!p.on_box("Forscherbande"));
    assert_eq!(p.names().len(), 3, "die Reiter stehen noch zur Wahl: {:?}", p.names());
    // … und erst der bewusste Tipp danach. Die Diagnose sagt, wie getippt wurde
    use crate::diagnose::{VOM_KIND, ereignis::{Ereignis, KindWeg, Quelle}};
    let gemeldet = || VOM_KIND.with(|v| std::mem::take(&mut *v.borrow_mut()));
    assert!(gemeldet().is_empty());
    p.app.set_display(false);
    p.app.search.seite_seit = None;
    p.cmd(Command::SearchTap(0, p.app.search.reihe.1)).await;
    assert!(p.app.search.seite_seit.is_some(), "nach dem Wecken gilt die Seite als neu");
    assert!(p.app.display_on && !p.on_box("Forscherbande"), "der Tipp weckt nur das Display");
    // (zweimal getippt, um zu wecken: Auch der zweite holt nichts)
    p.app.seite_neu_zu_sehen();
    p.cmd(Command::SearchTap(0, p.app.search.reihe.1)).await;
    assert!(!p.on_box("Forscherbande"), "gleich nach dem Wecken");
    p.tap("Radio & Podcasts").await;
    assert!(p.on_box("Forscherbande"), "bewusst getippt");
    let g = gemeldet();
    let [Ereignis::VomKind { weg: KindWeg::KinderAngebot, quelle: Quelle::Podcast, rubrik: 3, tipp_ms: Some(ms), tipps: Some(n), war_dunkel: Some(true), .. }] = g[..] else { panic!("{g:?}") };
    assert!(ms < 5_000 && n >= 8, "{g:?}");
    // nur ein Reiter: Schon „Auf die Startseite“ stellt es hin, also zählt auch hier der zweite schnelle Tipp nicht
    p.app.config.display.hidden = vec!["audiobook".into(), "music".into()];
    p.tap("Gute-Nacht-Funk").await;
    let at = p.names().iter().position(|n| n == "Auf die Startseite").unwrap();
    p.app.seite_neu_zu_sehen();
    p.cmd(Command::SearchTap(at, p.app.search.reihe.1)).await;
    assert!(!p.on_box("Gute-Nacht-Funk"));
    p.tap("Auf die Startseite").await;
    assert!(p.on_box("Gute-Nacht-Funk"));
}

/// Dieselbe Reihe neu gezeichnet: Der Tipp zählt. Andere Cover an der Stelle: Er zählt nicht
#[tokio::test]
async fn tipp_gilt_der_gezeigten_reihe() {
    let mut p = play("reihennummer", all_on());
    p.cmd(Command::Search).await;
    p.tap("Podcasts").await;
    let nr = p.app.search.reihe.1;
    p.app.push_search(None);
    assert_eq!(p.app.search.reihe.1, nr);
    p.app.search.found.get_mut("podcasts").unwrap().hits.remove(0);
    p.app.push_search(None);
    p.cmd(Command::SearchTap(0, nr)).await;
    assert!(p.app.search.pages.is_empty(), "da stand vorher ein anderer Podcast");
    p.cmd(Command::SearchTap(0, p.app.search.reihe.1)).await;
    assert_eq!(p.app.search.pages.len(), 1);
    // neu geöffnet: Die Nummern fangen nicht von vorn an
    let nr = p.app.search.reihe.1;
    p.app.search_open_page();
    assert!(p.app.search.reihe.1 > nr);
}

/// Podcasts und Radio lassen sich gleich in der Suche hören, ohne sie auf die Startseite zu holen
#[tokio::test]
async fn podcast_und_radio_gleich_hoeren() {
    let mut p = play("gleichhoeren", all_on());
    let vorher = p.app.media.items.len();
    p.cmd(Command::Search).await;
    p.tap("Podcasts").await;
    p.tap("Forscherbande").await;
    assert_eq!(p.names(), ["Forscherbande", "Folgen", "Auf die Startseite"]);
    p.tap("Folgen").await;
    assert_eq!((p.app.screen, p.app.list.as_ref().unwrap().artist.name.as_str()), (Screen::List, "Forscherbande"));
    // … eine Folge spielt, auch nachdem die Eltern etwas geändert haben
    let id = p.app.list.as_ref().unwrap().artist.items[0].clone();
    let folge = episodes::Episode { id: "f1".into(), title: "Folge 1".into(), url: "https://feed.example/1.mp3".into(), ..Default::default() };
    p.app.shows.insert(id.clone(), Some(episodes::Show { episodes: vec![folge], ..Default::default() }));
    p.app.on_remote(Remote::Reload).await;
    assert_eq!((p.app.screen, p.app.list.as_ref().unwrap().entries.len()), (Screen::List, 1));
    p.cmd(Command::OpenList(0)).await;
    assert_eq!((p.app.screen, p.app.current.as_ref().unwrap().item.clone()), (Screen::Player, id));
    p.cmd(Command::Back).await;
    p.cmd(Command::Back).await;
    assert_eq!((p.app.screen, p.names().len()), (Screen::Search, 3), "zurück auf der Seite des Podcasts");
    p.cmd(Command::Back).await;
    p.cmd(Command::Back).await;
    p.tap("Radio").await;
    let sender = p.names()[0].clone();
    p.tap(&sender).await;
    assert_eq!(p.names(), [sender.as_str(), "Abspielen", "Auf die Startseite"]);
    p.tap("Abspielen").await;
    assert!(p.app.screen == Screen::Player && p.app.current.as_ref().unwrap().live);
    assert_eq!((p.app.media.items.len(), p.app.suche.own().len()), (vorher, 0));
}

// ---------- Rotes Kreuz auf der Startseite ----------

/// Eigenes des Kindes neben dem der Eltern: Lumi (zwei Alben der Eltern) bekommt ein drittes, „Mira“ ist ganz vom Kind
async fn mit_eigenem(name: &str, search: SearchConfig) -> Play {
    let mut p = play(name, search);
    for (artist, id, album) in [("Lumi", "KindLumi1", "Regentage"), ("Mira", "KindMira1", "Seifenblasen")] {
        let ding = Ding::new(Art::Album, id, album, artist, "");
        p.app.suche.pool_add(ding).unwrap();
        let pool = p.app.suche.pool().iter().find(|e| e.ding.key == id).unwrap().id.clone();
        p.app.suche.add_from_pool(&pool, None, "audiobook").await.unwrap();
    }
    p.app.on_remote(Remote::Reload).await;
    assert_eq!(start(&p), ["Lumi", "Mira", "Tilo"].iter().map(|s| s.to_string()).collect::<std::collections::BTreeSet<_>>());
    p
}

fn start(p: &Play) -> std::collections::BTreeSet<String> {
    p.app.home.iter().map(|a| a.name.clone()).collect()
}

impl Play {
    fn cover(&self, name: &str) -> usize {
        self.app.home.iter().position(|a| a.name == name).unwrap_or_else(|| panic!("„{name}“ fehlt auf der Startseite"))
    }

    async fn kreuz(&mut self, name: &str) {
        let i = self.cover(name);
        self.cmd(Command::SortStart(i)).await;
        assert!(self.app.search.sorting, "die Cover wackeln");
        self.cmd(Command::Wegnehmen(i)).await;
        assert!(!self.app.search.sorting);
    }
}

/// Lange drücken → Kreuz → „Entfernen?“ → Startseite; ohne Suche am Display, mit und ohne Sortieren
#[tokio::test]
async fn kreuz_nimmt_selbst_geholtes_weg() {
    for sort_start in [false, true] {
        let mut p = mit_eigenem(&format!("kreuz-{sort_start}"), SearchConfig { sort_start, ..SearchConfig::default() }).await;
        p.kreuz("Mira").await;
        assert_eq!((p.app.screen, p.names()), (Screen::Search, vec!["Seifenblasen".to_string(), "Ja, entfernen".into()]));
        // Zurück: nichts passiert
        p.cmd(Command::Back).await;
        assert!(p.app.screen == Screen::Home && p.on_box("Seifenblasen"));
        p.kreuz("Mira").await;
        // (ändern die Eltern währenddessen etwas, bleibt die Frage stehen)
        p.app.on_remote(Remote::Reload).await;
        assert!(p.app.screen == Screen::Search);
        p.tap("Ja, entfernen").await;
        assert_eq!(p.app.screen, Screen::Home);
        assert!(!p.on_box("Seifenblasen") && !start(&p).contains("Mira"));
        assert!(p.on_box("Regentage") && p.on_box("Mondgarten") && p.on_box("Der Drache"));
    }
}

/// Was die Eltern ausgesucht haben, bekommt kein Kreuz: ein kurzer Satz, und auch ein Befehl nimmt nichts weg
#[tokio::test]
async fn kreuz_nie_bei_eintraegen_der_eltern() {
    let mut p = mit_eigenem("kreuz-eltern", SearchConfig::default()).await;
    let tilo = p.cover("Tilo");
    p.cmd(Command::SortStart(tilo)).await;
    assert!(!p.app.search.sorting && p.app.search.toast_until.is_some());
    p.cmd(Command::KeinKreuz(tilo)).await;
    assert!(!p.app.search.sorting);
    p.cmd(Command::Wegnehmen(tilo)).await;
    assert!(p.app.screen == Screen::Home && p.on_box("Der Drache"));
    // mit Sortieren wackeln alle, das Kreuz fehlt hier trotzdem
    p.app.config.search.sort_start = true;
    p.cmd(Command::SortStart(tilo)).await;
    assert!(p.app.search.sorting);
    let own = p.app.suche.own();
    let mit: Vec<&str> = p.app.home.iter().filter(|a| !p.app.selbst_geholt(a, &own).is_empty()).map(|a| a.name.as_str()).collect();
    assert_eq!(mit.iter().copied().collect::<std::collections::BTreeSet<_>>(), ["Lumi", "Mira"].into());
}

/// Beim Wackeln auf ein Cover ohne Kreuz getippt: ein Satz, einmal vorgelesen; am eigenen Cover nichts. Es wackelt weiter
#[tokio::test]
async fn wackeln_antwortet_auf_covern_der_eltern() {
    let mut p = mit_eigenem("kreuz-antwort", SearchConfig::default()).await;
    (p.app.config.speech.on, p.app.config.speech.hint) = (true, true);
    let (mira, tilo) = (p.cover("Mira"), p.cover("Tilo"));
    p.cmd(Command::SortStart(mira)).await;
    p.cmd(Command::KeinKreuz(mira)).await;
    assert!(p.app.search.toast_until.is_none() && p.app.speech.pending == 0);
    p.cmd(Command::KeinKreuz(tilo)).await;
    p.cmd(Command::KeinKreuz(tilo)).await;
    assert!(p.app.search.toast_until.is_some() && p.app.search.sorting);
    assert_eq!(p.app.speech.pending, 1, "zweimal getippt: ein Satz");
    assert_eq!(p.app.screen, Screen::Home);
    // Hinweise nicht vorlesen: nur der Satz auf dem Display
    p.app.search.toast_until = None;
    p.app.config.speech.hint = false;
    p.cmd(Command::KeinKreuz(tilo)).await;
    assert!(p.app.search.toast_until.is_some() && p.app.speech.pending == 1);
}

/// Das Wackeln hört ohne Bedienung von selbst auf; wer wischt, ist noch dabei
#[tokio::test]
async fn wackeln_endet_von_selbst() {
    let mut p = mit_eigenem("kreuz-ende", SearchConfig::default()).await;
    let mira = p.cover("Mira");
    p.cmd(Command::SortStart(mira)).await;
    let vor = |s| Instant::now().checked_sub(Duration::from_secs(s)).unwrap();
    p.app.last_touch = vor(29);
    p.app.search_tick();
    assert!(p.app.search.sorting);
    p.cmd(Command::SortSeen).await;
    p.app.search_tick();
    assert!(p.app.search.sorting && p.app.last_touch.elapsed() < Duration::from_secs(5));
    p.app.last_touch = vor(31);
    p.app.search_tick();
    assert!(!p.app.search.sorting);
}

/// Ordner mit Einträgen der Eltern: erst auswählen, zu sehen ist nur das Eigene, und nur das geht weg
#[tokio::test]
async fn kreuz_am_ordner_zeigt_nur_eigenes() {
    let mut p = mit_eigenem("kreuz-ordner", SearchConfig::default()).await;
    (p.app.config.speech.on, p.app.config.speech.hint) = (true, true);
    p.kreuz("Lumi").await;
    assert_eq!((p.app.screen, p.names()), (Screen::Search, vec!["Regentage".to_string()]));
    assert!(p.app.search.nur_teil && p.app.speech.pending == 1, "„Das andere haben deine Eltern ausgesucht.“");
    p.tap("Regentage").await;
    assert_eq!(p.names(), ["Regentage", "Ja, entfernen"]);
    // ein Schritt zurück: wieder die Auswahl, dann die Startseite
    p.cmd(Command::Back).await;
    assert_eq!((p.app.screen, p.names()), (Screen::Search, vec!["Regentage".to_string()]));
    p.cmd(Command::Back).await;
    assert_eq!(p.app.screen, Screen::Home);
    p.kreuz("Lumi").await;
    p.tap("Regentage").await;
    p.tap("Ja, entfernen").await;
    assert_eq!(p.app.screen, Screen::Home);
    assert!(!p.on_box("Regentage") && p.on_box("Mondgarten") && p.on_box("Sternschnuppen"));
    assert!(start(&p).contains("Lumi"));
}

/// Der Eintrag läuft gerade: Er spielt mit seinem Namen weiter. Holt das Kind ihn wieder, ist seine Hörstelle noch da
#[tokio::test]
async fn kreuz_waehrend_der_eintrag_laeuft() {
    let mut p = mit_eigenem("kreuz-laeuft", SearchConfig::default()).await;
    let id = p.app.media.items.iter().find(|i| i.title == "Seifenblasen").unwrap().id.clone();
    let mira = p.cover("Mira");
    p.app.play_item(&id, false, Screen::Home);
    p.app.state.set_resume(&id, crate::state::Resume { track: 2, position_ms: 61_000, ..Default::default() });
    p.app.go(Screen::Home);
    assert_eq!(mira, p.cover("Mira"));
    p.kreuz("Mira").await;
    p.tap("Ja, entfernen").await;
    assert!(!p.on_box("Seifenblasen"));
    assert_eq!(p.app.current.as_ref().map(|c| c.item.as_str()), Some(id.as_str()), "spielt weiter");
    assert_eq!(p.app.media.item(&id).map(|i| i.title.as_str()), Some("Seifenblasen"), "mit Namen");
    p.app.build_resume_page();
    assert!(!p.app.resume_page.contains(&id), "aber nicht mehr unter Weiterhören");
    // wieder geholt
    let pool = p.app.suche.pool().iter().find(|e| e.ding.key == "KindMira1").unwrap().id.clone();
    p.app.suche.add_from_pool(&pool, None, "audiobook").await.unwrap();
    p.app.on_remote(Remote::Reload).await;
    assert_eq!(p.app.media.items.iter().find(|i| i.title == "Seifenblasen").unwrap().id, id);
    p.app.build_resume_page();
    assert!(p.app.resume_page.contains(&id));
    let r = &p.app.state.resume[&id];
    assert_eq!((r.track, r.position_ms), (2, 61_000));
}

/// Nehmen die Eltern weg, was gerade läuft, spielt es mit Namen weiter, steht aber nicht mehr unter „Weiterhören“
#[tokio::test]
async fn von_den_eltern_weggenommen_nicht_mehr_unter_weiterhoeren() {
    let mut p = play("eltern-weg", SearchConfig::default());
    let id = p.app.media.items.iter().find(|i| i.title == "Der Drache").unwrap().id.clone();
    p.app.play_item(&id, false, Screen::Home);
    p.app.state.set_resume(&id, crate::state::Resume { track: 2, position_ms: 61_000, ..Default::default() });
    p.app.build_resume_page();
    assert!(p.app.resume_page.contains(&id));
    let mut media: serde_json::Value = serde_json::from_str(MEDIA).unwrap();
    media["items"].as_array_mut().unwrap().retain(|i| i["id"] != id.as_str());
    std::fs::write(p.app.config.media_file(), media.to_string()).unwrap();
    p.app.on_remote(Remote::Reload).await;
    assert!(!p.on_box("Der Drache"));
    assert_eq!(p.app.media.item(&id).map(|i| i.title.as_str()), Some("Der Drache"), "spielt mit Namen weiter");
    p.app.build_resume_page();
    assert!(!p.app.resume_page.contains(&id), "steht noch unter Weiterhören");
}
