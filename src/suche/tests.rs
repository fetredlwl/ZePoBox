//! Alles mit der erfundenen Gegenstelle (`spotify_api::erfunden`), ohne Netz

use super::*;

struct Box_ {
    s: Suche,
    dir: PathBuf,
    _rx: tokio::sync::mpsc::UnboundedReceiver<Remote>,
}

impl Drop for Box_ {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Box_ {
    fn media(&self) -> MediaList {
        self.s.library().0
    }

    fn abos(&self) -> Vec<Abo> {
        self.s.library().1.abos
    }
}

fn all_on() -> SearchConfig {
    SearchConfig {
        display: true,
        pool: true,
        wishes: true,
        tracks: true,
        playlists: true,
        playlist_create: true,
        playlist_delete: true,
        playlists_per_day: 2,
        podcasts: true,
        radio: true,
        sort_start: true,
        playlist_sort: true,
        background_seconds: 15,
    }
}

fn box_with(name: &str, search: SearchConfig) -> Box_ {
    let dir = std::env::temp_dir().join(format!("zepobox-suche-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = Config { data_dir: dir.clone(), cache_dir: dir.join("cache"), simulate: true, media_file: Some(dir.join("media.json")), ..Config::default() };
    config.spotify.search_file = dir.join("spotify-suche.json");
    config.spotify.konto_file = dir.join("spotify-konto.json");
    config.spotify.sync_file = dir.join("spotify-sync.json");
    let keys = Keys { client_id: "0123456789abcdef0123456789abcdef".into(), client_secret: "0123456789abcdef0123456789abcdef".into(), ..Default::default() };
    std::fs::write(&config.spotify.search_file, serde_json::to_vec(&keys).unwrap()).unwrap();
    let konto = crate::spotify_konto::Konto { refresh_token: "x".into(), name: "Erfunden".into(), scopes: String::new(), verbunden: 1, abgelehnt: false };
    std::fs::write(&config.spotify.konto_file, serde_json::to_vec(&konto).unwrap()).unwrap();
    std::fs::write(dir.join("media.json"), r#"{"items":[]}"#).unwrap();
    config.search = search;
    let settings = crate::config::ParentSettings::from_config(&config);
    std::fs::write(config.parent_settings_file(), serde_json::to_vec(&settings).unwrap()).unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    Box_ { s: Suche::new(config, reqwest::Client::new(), tx, Arc::new(tokio::sync::Mutex::new(()))), dir, _rx: rx }
}

#[test]
fn ranking_ignores_accents_and_word_order() {
    assert_eq!(rank("Die Mäusebande", "die mau"), Some(0));
    assert_eq!(rank("Die Mäusebande", "MÄUSE"), Some(1));
    assert_eq!(rank("Die Mäusebande", "bande"), Some(2));
    assert_eq!(rank("Straßenfest 12", "12 strass"), Some(1));
    assert_eq!(rank("Die Mäusebande", "katze"), None);
    assert_eq!(rank("Die Mäusebande", "  "), None);
}

#[test]
fn order_puts_new_tiles_in_front() {
    let keys = vec!["c".to_string(), "a".to_string(), "weg".to_string()];
    assert_eq!(in_order(vec!["a", "b", "c", "d"], Some(&keys), |x| x.to_string()), ["b", "d", "c", "a"]);
    assert_eq!(in_order(vec!["a", "b"], None, |x| x.to_string()), ["a", "b"]);
}

#[tokio::test]
async fn child_takes_from_the_pool_and_gives_back() {
    let b = box_with("pool", all_on());
    let own = Ding::new(Art::Playlist, "37i9dQZF1DX", "Von Spotify", "", "");
    assert!(b.s.pool_add(own).is_err(), "von Spotify zusammengestellt: nicht spielbar");
    let artist = Ding::new(Art::Artist, "Artist1", "Erfundene Bande", "", "https://i.example/a.jpg");
    assert_eq!(b.s.pool_add(artist.clone()).unwrap(), Put::Added);
    assert_eq!(b.s.pool_add(artist).unwrap(), Put::Already);
    b.s.keep_albums("Artist1", vec![Album { id: "Artist1Album1".into(), name: "Folge 1".into(), cover: String::new(), release: "2001".into(), ..Album::default() }, Album { id: "Artist1Album2".into(), name: "Folge 2".into(), cover: String::new(), release: "2002".into(), ..Album::default() }], true);
    let pool = b.s.pool();
    // Nur ein Album des Künstlers
    assert_eq!(b.s.add_from_pool(&pool[0].id, Some("Artist1Album2"), "audiobook").await.unwrap(), Put::Added);
    assert_eq!(b.s.add_from_pool(&pool[0].id, Some("Artist1Album2"), "audiobook").await.unwrap(), Put::Already);
    assert!(b.s.add_from_pool(&pool[0].id, Some("Artist1Album9"), "audiobook").await.is_err(), "nicht im Vorrat");
    assert!(b.s.add_from_pool("p_x", None, "audiobook").await.is_err());
    // Alles von ihm: ein Abo, das andere Album gleich dabei
    assert_eq!(b.s.add_from_pool(&pool[0].id, None, "music").await.unwrap(), Put::Added);
    assert_eq!((b.abos().len(), b.media().items.len()), (1, 2));
    assert_eq!(b.s.own().len(), 2, "Album und Künstler");
    b.s.move_own("artist:Artist1", "other").await.unwrap();
    assert_eq!(b.abos()[0].category, "other");
    // Weg damit: der Künstler samt abgeglichener Alben, das einzeln geholte bleibt – und nichts gilt als „ausgeblendet“
    crate::diagnose::startseite::tests::zuletzt();
    assert!(b.s.remove_own("artist:Artist1", true).await.unwrap());
    assert_eq!(crate::diagnose::startseite::tests::zuletzt(), Some(crate::diagnose::ereignis::Ausloeser::Display));
    assert_eq!((b.abos().len(), b.media().items.len()), (0, 1));
    let sync = b.s.library().1;
    assert!(sync.hidden.is_empty() && sync.known.is_empty());
    let what: Vec<String> = b.s.events().iter().map(|e| e.what.clone()).collect();
    assert_eq!(what, ["added", "added", "removed"]);
}

/// Bei Musik sind die meisten Lieder Singles: freigegebene Künstler kommen mit ihnen
#[tokio::test]
async fn freigegebener_kuenstler_mit_singles() {
    let b = box_with("singles", all_on());
    let (mut alle, mut mehr) = (Vec::new(), true);
    while mehr {
        let (hits, more) = b.s.artist("Artist1", alle.len()).await.unwrap();
        alle.extend(hits);
        mehr = more;
    }
    assert!(alle.iter().any(|h| h.ding.key == "Artist1Album13"), "die Single fehlt");
    assert_eq!(alle.len(), 14);

    // Eine Liste aus einer älteren Version (nur Alben) liest die Box gleich neu, nicht erst morgen
    b.s.pool_add(Ding::new(Art::Artist, "Artist1", "Erfundene Bande", "", "")).unwrap();
    b.s.keep_albums("Artist1", Vec::new(), true);
    assert_eq!(b.s.next_artist(), None);
    b.s.data().pool[0].singles = false;
    assert_eq!(b.s.next_artist().as_deref(), Some("Artist1"));
}

#[tokio::test]
async fn child_never_removes_what_the_parents_put_there() {
    let b = box_with("parents", all_on());
    std::fs::write(b.dir.join("media.json"), r#"{"items":[{"id":"e1","artist":"","title":"Von den Eltern","category":"music","cover":"","source":{"kind":"spotify","uri":"spotify:album:Eltern1"}}]}"#).unwrap();
    assert!(!b.s.remove_own("album:Eltern1", true).await.unwrap());
    assert!(b.s.move_own("album:Eltern1", "other").await.is_err());
    assert_eq!(b.media().items.len(), 1);
}

#[tokio::test]
async fn wishes_need_approval() {
    let b = box_with("wishes", all_on());
    // Nur, was die Box selbst angeboten hat
    assert!(b.s.wish("album:Artist1Album3", "audiobook", None).await.is_err());
    let (hits, more) = b.s.search("band", 0).await.unwrap();
    assert!(more);
    let arts: Vec<Art> = hits.iter().map(|h| h.ding.art).collect();
    assert_eq!(arts[..5], [Art::Track, Art::Track, Art::Track, Art::Artist, Art::Artist]);
    assert_eq!(b.s.search("band", 10).await.unwrap().0[0].ding.art, Art::Album, "weitere Seiten ohne Songs vorn");
    assert_eq!(b.s.wish("album:Artist1Album3", "audiobook", None).await.unwrap(), Wished::Sent);
    assert_eq!(b.s.wish("album:Artist1Album3", "audiobook", None).await.unwrap(), Wished::Already);
    b.s.artist("Artist1", 10).await.unwrap();
    assert_eq!(b.s.wish("album:Artist1Album13", "audiobook", None).await.unwrap(), Wished::Explicit);
    assert_eq!((b.s.open_wishes(), b.media().items.len()), (1, 0), "ohne Freigabe kommt nichts auf die Box");
    // Freigeben: auf die Startseite und in den Vorrat
    let id = b.s.wishes().0[0].id.clone();
    b.s.decide(&id, true).await.unwrap();
    assert_eq!(crate::diagnose::startseite::tests::zuletzt(), Some(crate::diagnose::ereignis::Ausloeser::Wunsch));
    assert!(b.s.decide(&id, true).await.is_err(), "schon entschieden");
    assert_eq!((b.media().items.len(), b.s.pool().len()), (1, 1));
    assert!(b.media().items[0].kid.is_some());
    assert_eq!(b.s.own()[0].woher, "wunsch");
    let e = serde_json::to_value(crate::diagnose::VOM_KIND.with(|v| v.borrow_mut().pop()).unwrap()).unwrap();
    assert_eq!(e, json!({ "e": "VOM_KIND", "weg": "wunsch", "quelle": "spotify_album", "rubrik": 1 }), "nur Nummern und feste Wörter");
    assert_eq!(b.s.wish("album:Artist1Album3", "audiobook", None).await.unwrap(), Wished::There);
    // Kind nimmt es weg: es darf es sich selbst wieder holen
    b.s.remove_own("album:Artist1Album3", true).await.unwrap();
    assert_eq!(b.s.wish("album:Artist1Album3", "audiobook", None).await.unwrap(), Wished::Allowed);
    // Aus der Liste ins Archiv, von dort widerrufen
    assert_eq!(b.s.forget("decided"), 1);
    assert_eq!((b.s.wishes().0.len(), b.s.wishes().1.len()), (0, 1));
    b.s.revoke(&id).await.unwrap();
    assert!(b.s.pool().is_empty() && b.s.wishes().1.is_empty());
    assert_eq!(b.s.wish("album:Artist1Album3", "music", None).await.unwrap(), Wished::Sent);
    let id = b.s.wishes().0[0].id.clone();
    b.s.decide(&id, false).await.unwrap();
    assert!(b.media().items.is_empty());
}

#[tokio::test]
async fn switched_off_means_off() {
    let b = box_with("off", SearchConfig::default());
    b.s.search("band", 0).await.unwrap();
    assert!(b.s.wish("artist:Artist1", "music", None).await.is_err());
    assert!(b.s.create("Meine Lieder", "music").await.is_err());
    assert!(b.s.kids(false, "").await.is_err());
    assert_eq!(b.s.info().await, ListsInfo::default());
}

#[tokio::test]
async fn songs_go_into_the_childs_playlist() {
    let b = box_with("songs", all_on());
    assert_eq!(b.s.create("  Meine   Lieder ", "music").await.unwrap(), Put::Added);
    assert_eq!(b.s.create("meine lieder", "music").await.unwrap(), Put::Already, "doppelt getippt");
    assert_eq!(b.media().items[0].title, "Meine Lieder");
    let info = b.s.info().await;
    assert_eq!((info.left, info.targets.len(), info.deletable.len()), (1, 1, 1));
    let list = info.targets[0].id.clone();
    b.s.search("band", 0).await.unwrap();
    let song = "track:Artist2Album1Lied1";
    assert!(b.s.put_track(song, &list).await.is_err(), "noch nicht erlaubt");
    assert!(b.s.wish(song, "music", None).await.is_err(), "ohne Playlist geht es nicht");
    assert_eq!(b.s.wish(song, "music", Some(&list)).await.unwrap(), Wished::Sent);
    let id = b.s.wishes().0[0].id.clone();
    b.s.decide(&id, true).await.unwrap();
    assert_eq!(b.s.songs(&list).await.unwrap().len(), 1);
    assert_eq!(b.s.put_track(song, &list).await.unwrap(), Put::Already);
    assert!(b.s.containing("Artist2Album1Lied1").await.contains(&list));
    // Erlaubt ist erlaubt: heraus und wieder hinein, ohne neuen Wunsch
    b.s.take_out(&list, "Artist2Album1Lied1").await.unwrap();
    assert!(b.s.songs(&list).await.unwrap().is_empty());
    assert_eq!(b.s.put_track(song, &list).await.unwrap(), Put::Added);
    // Widerrufen: auch aus der Playlist
    b.s.revoke(&id).await.unwrap();
    assert!(b.s.songs(&list).await.unwrap().is_empty());
    assert!(b.s.put_track(song, &list).await.is_err());
    // Das Album ist freigegeben: seine Songs auch
    b.s.pool_add(Ding::new(Art::Album, "Artist2Album1", "Folge 1", "", "")).unwrap();
    assert_eq!(b.s.put_track(song, &list).await.unwrap(), Put::Added);
    // Löschen geht nur mit selbst angelegten; die Grenze je Tag zählt trotzdem weiter
    assert!(b.s.delete("ListeGuteNacht").await.is_err());
    b.s.delete(&list).await.unwrap();
    assert!(b.media().items.is_empty());
    b.s.create("Zwei", "music").await.unwrap();
    assert_eq!(b.s.create("Drei", "music").await, Err(Fehler::Grenze));
    let two = b.s.info().await.targets[0].id.clone();
    b.s.delete(&two).await.unwrap();
}

#[tokio::test]
async fn podcasts_and_radio_for_children() {
    let b = box_with("kids", all_on());
    let tips = b.s.kids(false, "").await.unwrap();
    assert_eq!(tips.len(), 2);
    assert!(b.s.add_kids("podcast:boese.example/feed", "other").await.is_err(), "nicht angeboten");
    let ident = tips[0].ding.ident();
    assert_eq!(b.s.add_kids(&ident, "other").await.unwrap(), Put::Added);
    assert_eq!(b.s.kids(false, "").await.unwrap().len(), 1, "schon auf der Box: nicht noch einmal anbieten");
    let radio = b.s.kids(true, "kinder").await.unwrap();
    assert_eq!(b.s.add_kids(&radio[0].ding.ident(), "other").await.unwrap(), Put::Added);
    assert!(b.s.own().iter().all(|o| o.woher == "display"));
    assert_eq!(b.media().items.len(), 2);
}

#[tokio::test]
async fn everything_survives_a_restart_and_a_backup() {
    let b = box_with("backup", all_on());
    b.s.pool_add(Ding::new(Art::Show, "Show1", "Erfundenes Wissen", "Testfunk", "")).unwrap();
    b.s.search("band", 0).await.unwrap();
    b.s.wish("artist:Artist1", "audiobook", None).await.unwrap();
    b.s.set_order("music", vec!["artist:B".into(), "artist:A".into()]);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let again = Suche::new(b.s.config.clone(), reqwest::Client::new(), tx, Arc::new(tokio::sync::Mutex::new(())));
    assert_eq!((again.pool(), again.wishes(), again.order()), (b.s.pool(), b.s.wishes(), b.s.order()));
    let other = box_with("backup2", all_on());
    other.s.restore(&b.s.backup()).unwrap();
    assert_eq!((other.s.pool(), other.s.wishes(), other.s.order()), (b.s.pool(), b.s.wishes(), b.s.order()));
    // Untergeschobenes fällt weg
    let mut v = b.s.backup();
    v["pool"][0]["art"] = "podcast".into();
    v["pool"][0]["key"] = "file:///etc/passwd".into();
    other.s.restore(&v).unwrap();
    assert!(other.s.pool().is_empty());
    b.s.set_order("music", Vec::new());
    assert!(b.s.order().is_empty());
}

/// Titelliste einer Playlist: eine eigene mit allen Liedern; hat sich nichts geändert, liest die Box sie nicht noch einmal
#[tokio::test]
async fn playlist_titel_und_umsortieren() {
    let b = box_with("reihe", all_on());
    let p = b.s.playlist_titel("EigeneSuche", None).await.unwrap();
    assert!(p.eigen && p.lieder.len() == 6);
    let gelesen = || crate::spotify_api::gefragt("/playlists/EigeneSuche/items");
    let vorher = gelesen();
    assert_eq!(b.s.playlist_titel("EigeneSuche", Some(p.clone())).await.unwrap().lieder, p.lieder);
    assert_eq!(gelesen(), vorher, "der Stand ist gleich geblieben");
    let stand = b.s.umsortieren("EigeneSuche", 0, 3, &p.stand).await.unwrap();
    assert_ne!(stand, p.stand);
    let neu = b.s.playlist_titel("EigeneSuche", Some(p)).await.unwrap();
    assert_eq!(neu.namen()[..3], ["Lied 2", "Lied 3", "Lied 1"]);
    assert_eq!(neu.stand, stand);
    // eine fremde lässt sich nicht lesen und nicht sortieren
    assert!(b.s.playlist_titel("Fremd9", None).await.is_none());
    assert!(b.s.umsortieren("Fremd9", 0, 1, "").await.is_err());
    // ausgeschaltet heißt aus
    let b = box_with("reihe-aus", SearchConfig::default());
    assert!(b.s.umsortieren("EigeneSuche", 0, 1, "").await.is_err());
}

/// Eigene Playlists bis 100 Titel stehen beim ersten Antippen ganz da
#[tokio::test]
async fn playlist_bis_hundert_titel_gleich_ganz() {
    let b = box_with("bis-hundert", all_on());
    for (n, seiten) in [(50, 1), (51, 2), (81, 2), (100, 2)] {
        let id = format!("EigeneMit{n}");
        let p = b.s.playlist_titel(&id, None).await.expect("ganz");
        assert_eq!((p.lieder.len(), p.eigen, b.s.playlist_unfertig(&id)), (n, true, false));
        assert_eq!(spotify_api::gefragt(&format!("/playlists/{id}/items")), seiten);
    }
    assert!(b.s.playlist_titel("EigeneMit101", None).await.is_none() && b.s.playlist_unfertig("EigeneMit101"));
}

/// Hinzufügen und Herausnehmen ändern die gemerkte Titelliste mit, ohne Spotify zu fragen
#[tokio::test]
async fn gemerkte_titelliste_geht_mit() {
    let b = box_with("gehtmit", all_on());
    b.s.offered_alle("Artist2Album1", 90);
    let lied = |n: usize| b.s.offered(&format!("track:Artist2Album1Lied{n}")).unwrap();
    let karte = |id: &str| crate::titel::playlist_gemerkt(&b.s.config.cache_dir, id).map(|p| p.namen());
    // (sechs Lieder)
    b.s.playlist_titel("EigeneGeht1", None).await.unwrap();
    b.s.songs("EigeneGeht1").await.unwrap();
    let gefragt = spotify_api::gefragt("/playlists/EigeneGeht1");
    b.s.song_to_playlist("EigeneGeht1", &lied(9)).await.unwrap();
    assert_eq!(karte("EigeneGeht1").unwrap().last().unwrap(), "Lied 9");
    assert_eq!(b.s.song_to_playlist("EigeneGeht1", &lied(9)).await.unwrap(), Put::Already);
    b.s.out_of_playlist("EigeneGeht1", "Artist2Album1Lied2").await.unwrap();
    assert_eq!(karte("EigeneGeht1").unwrap(), ["Lied 1", "Lied 3", "Lied 4", "Lied 5", "Lied 6", "Lied 9"]);
    let alt = crate::titel::playlist_gemerkt(&b.s.config.cache_dir, "EigeneGeht1").unwrap();
    assert_eq!(alt.lieder.iter().map(|l| l.platz).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5]);
    assert_eq!(spotify_api::gefragt("/playlists/EigeneGeht1"), gefragt + 2, "nur hinzufügen und herausnehmen");
    // beim nächsten Nachsehen liest die Box sie neu (inzwischen kann auch jemand am Handy etwas geändert haben)
    assert_eq!(b.s.playlist_titel("EigeneGeht1", Some(alt)).await.unwrap().lieder.len(), 6);
    assert_eq!(spotify_api::gefragt("/playlists/EigeneGeht1"), gefragt + 4);

    // ein Lied doppelt (am Handy): Spotify nimmt beide heraus
    let uri = json!({ "uris": ["spotify:track:Artist2Album1Lied3"] });
    b.s.account(reqwest::Method::GET, "/playlists/EigeneGeht2", None).await.unwrap();
    b.s.account(reqwest::Method::POST, "/playlists/EigeneGeht2/items", Some(uri)).await.unwrap();
    assert_eq!(b.s.playlist_titel("EigeneGeht2", None).await.unwrap().lieder.len(), 7);
    b.s.songs("EigeneGeht2").await.unwrap();
    b.s.out_of_playlist("EigeneGeht2", "Artist2Album1Lied3").await.unwrap();
    assert_eq!(karte("EigeneGeht2").unwrap(), ["Lied 1", "Lied 2", "Lied 4", "Lied 5", "Lied 6"]);
    // nicht zu erkennen, welche es waren: lieber keine gemerkte Liste als eine falsche
    b.s.data().songs.clear();
    b.s.out_of_playlist("EigeneGeht2", "Artist2Album1Lied1").await.unwrap();
    assert_eq!(karte("EigeneGeht2"), None);

    // eine angefangene lange bringt den alten Stand nicht zurück
    assert!(b.s.playlist_titel("EigeneMit140", None).await.is_none());
    b.s.data().songs.insert("EigeneMit140".into(), (Some(Instant::now()), Vec::new()));
    b.s.song_to_playlist("EigeneMit140", &lied(9)).await.unwrap();
    im_vorrat(b.s.playlist_schritt()).await;
    let p = crate::titel::playlist_gemerkt(&b.s.config.cache_dir, "EigeneMit140").unwrap();
    assert_eq!((p.lieder.len(), p.lieder[140].name.as_str(), p.stand.as_str()), (141, "Lied 9", ""));
    assert!(b.s.playlist_titel("EigeneMit150", None).await.is_none());
    b.s.out_of_playlist("EigeneMit150", "Artist2Album1Lied7").await.unwrap();
    for _ in 0..3 {
        im_vorrat(b.s.playlist_schritt()).await;
    }
    let namen = karte("EigeneMit150").unwrap();
    assert!(namen.len() == 149 && !namen.contains(&"Lied 7".into()) && namen.contains(&"Lied 101".into()));

    // beim Lesen geändert: Die Antwort von davor ersetzt die neue Liste nicht
    let neues = lied(9);
    for n in 0..36 {
        let (warten, dauer, bekannt) = (n / 4, if n % 2 == 0 { (3, 1) } else { (1, 6) }, n % 4 < 2);
        spotify_api::DAUER.set(dauer);
        let id = format!("EigeneGeht4x{n}");
        b.s.playlist_titel(&id, None).await.unwrap();
        b.s.songs(&id).await.unwrap();
        let hinzu = async {
            for _ in 0..warten {
                tokio::task::yield_now().await;
            }
            b.s.song_to_playlist(&id, &neues).await.unwrap()
        };
        let alt = crate::titel::playlist_gemerkt(&b.s.config.cache_dir, &id).filter(|_| bekannt);
        tokio::join!(b.s.playlist_titel(&id, alt), hinzu);
        assert!(karte(&id).is_none_or(|k| k.len() == 7), "nach {warten} {dauer:?}: {:?}", karte(&id));
    }
    spotify_api::DAUER.set((0, 0));

    // in der Spotify-Pause: Es klappt nicht, und die Box tut auch nicht so
    b.s.playlist_titel("EigeneGeht3", None).await.unwrap();
    b.s.songs("EigeneGeht3").await.unwrap();
    spotify_api::ablehnen(600, true, crate::diagnose::ereignis::SpotifyWas::Playlists);
    assert!(b.s.song_to_playlist("EigeneGeht3", &lied(9)).await.is_err());
    assert_eq!(karte("EigeneGeht3").unwrap().len(), 6);
}

/// Eine Playlist mit 400 Titeln: Antippen kostet höchstens drei Anfragen, den Rest liest der Hintergrund
#[tokio::test]
async fn lange_playlist_kostet_beim_antippen_wenig() {
    let b = box_with("lange-reihe", all_on());
    let gefragt = || spotify_api::gefragt("/playlists/EigeneLang1");
    assert!(b.s.playlist_titel("EigeneLang1", None).await.is_none() && b.s.playlist_unfertig("EigeneLang1"));
    assert_eq!((gefragt(), spotify_api::gefragt("/playlists/EigeneLang1/items")), (3, 2), "dazu einmal das Konto");
    assert!(b.s.playlist_titel("EigeneLang1", None).await.is_none());
    assert_eq!(gefragt(), 6);
    // (ein Schritt des Hintergrunds je Seite, dann ist sie ganz da)
    for _ in 0..4 {
        assert!(b.s.playlist_unfertig("EigeneLang1"));
        im_vorrat(b.s.vorrat_schritt(&mut HashSet::new())).await;
    }
    assert!(!b.s.playlist_unfertig("EigeneLang1") && gefragt() == 10);
    let alt = crate::titel::playlist_gemerkt(&b.s.config.cache_dir, "EigeneLang1").unwrap();
    assert_eq!((alt.lieder.len(), alt.lieder[399].name.as_str(), alt.lieder[399].platz), (400, "Lied 400", 399));
    // beim nächsten Mal nur nachsehen
    assert_eq!(b.s.playlist_titel("EigeneLang1", Some(alt)).await.unwrap().lieder.len(), 400);
    assert_eq!(gefragt(), 11);
    // „kommt noch“, nicht „gehört jemand anderem“: Sonst käme die öffentliche Seite, und die lässt sich nicht sortieren
    assert!(matches!(b.s.eigene_playlist("EigeneLang4", None).await, Err(Fehler::Spaeter)));
    // Budget aufgebraucht: Sie bleibt vorgemerkt
    while im_vorrat(b.s.account(reqwest::Method::GET, "/me", None)).await.is_ok() {}
    assert!(im_vorrat(b.s.playlist_schritt()).await && b.s.playlist_unfertig("EigeneLang4"));
    // aus und wieder an: Was auf der Box ist, liest der Hintergrund weiter; bis dahin gilt die alte Gesamtzahl nicht
    b.s.pool_add(Ding::new(Art::Playlist, "EigeneLang4", "Lang", "", "")).unwrap();
    assert!(b.s.playlist_titel("EigeneLang5", None).await.is_none());
    let neu = Suche::new(b.s.config.clone(), b.s.http.clone(), b.s.remote.clone(), b.s.media_lock.clone());
    assert!(neu.playlist_unfertig("EigeneLang4") && !neu.playlist_unfertig("EigeneLang5"), "die andere gibt es hier nicht mehr");
    // umsortiert, während der Hintergrund liest: Das Angefangene gilt nicht mehr
    assert!(b.s.playlist_titel("EigeneLang3", None).await.is_none());
    b.s.umsortieren("EigeneLang3", 0, 3, "").await.unwrap();
    assert!(!b.s.playlist_unfertig("EigeneLang3") && crate::titel::teil_gemerkt(&b.s.config.cache_dir, "EigeneLang3").is_none());
}

/// Playlists des Kindes: einmal am Tag nachsehen, auch über das Ausschalten hinaus; nur was klappt, zählt
#[tokio::test]
async fn playlists_des_kindes_einmal_am_tag_pruefen() {
    let b = box_with("taeglich", all_on());
    assert!(!b.s.pruefen_faellig(), "ohne eigene Playlists gibt es nichts zu prüfen");
    let weg = |id: &str| Created { id: id.into(), name: "Alte Lieder".into(), at: 1, gone: false };
    b.s.data().lists.created.push(weg("WegBeiSpotify1"));
    assert!(b.s.pruefen_faellig());
    // Konto nicht erreichbar: Das zählt nicht, die Playlist bleibt
    let konto = b.s.config.spotify.konto_file.clone();
    let daten = std::fs::read(&konto).unwrap();
    std::fs::remove_file(&konto).unwrap();
    b.s.taeglich_pruefen().await;
    assert!(b.s.pruefen_faellig() && !b.s.data().lists.created[0].gone);
    // … beim nächsten Mal klappt es: Sie geht von der Box
    std::fs::write(&konto, daten).unwrap();
    b.s.taeglich_pruefen().await;
    assert!(b.s.data().lists.created[0].gone);
    b.s.data().lists.created.push(weg("WegBeiSpotify2"));
    assert!(!b.s.pruefen_faellig(), "heute war sie schon dran");
    // Aus und wieder an: Der Zeitpunkt steht auf der Karte
    let neu: Lists = load(b.dir.join("suche-playlists.json"));
    assert!(neu.geprueft > 0 && neu.geprueft == b.s.data().lists.geprueft);
    // nach einem Tag wieder, und auch, wenn die Uhr falsch ging
    b.s.data().lists.geprueft = now_secs() - DAY + 100;
    assert!(!b.s.pruefen_faellig());
    b.s.data().lists.geprueft = now_secs() - DAY;
    assert!(b.s.pruefen_faellig());
    b.s.data().lists.geprueft = now_secs() + 5 * DAY;
    assert!(b.s.pruefen_faellig());
    // aus einem Backup: gleich prüfen
    b.s.data().lists.geprueft = now_secs();
    let sicherung = b.s.backup();
    b.s.restore(&sicherung).unwrap();
    assert!(b.s.pruefen_faellig());
}

/// Wem das Konto gehört, fragt die Box einmal, nicht vor jeder Liste der Playlists
#[tokio::test]
async fn konto_nummer_wird_gemerkt() {
    let b = box_with("konto-nummer", all_on());
    // (nur diese eine ansehen: Andere Tests legen im selben erfundenen Konto nebenher Playlists an)
    let eigen = async || b.s.my_playlists().await.unwrap().iter().find(|l| l.id == "Autofahrt").unwrap().own;
    assert!(eigen().await && b.s.data().ich.is_some());
    // (eine andere gemerkte Nummer: Sie gilt, solange die Verbindung dieselbe ist – also wurde nicht neu gefragt)
    b.s.data().ich.as_mut().unwrap().1 = "niemand".into();
    b.s.data().mine = None;
    assert!(!eigen().await);
    // neu verbunden: Die Box fragt wieder
    let mut konto = crate::spotify_konto::load(&b.s.config.spotify.konto_file).unwrap();
    konto.verbunden += 1;
    std::fs::write(&b.s.config.spotify.konto_file, serde_json::to_vec(&konto).unwrap()).unwrap();
    b.s.data().mine = None;
    assert!(eigen().await);
}

/// Eltern geben eine Single frei: Die Box zählt die Titel nach, sonst hieße das Lied am Display „Album“
#[tokio::test]
async fn freigegebenes_album_wird_gezaehlt() {
    let b = box_with("zaehlen", all_on());
    b.s.pool_add(Ding::new(Art::Album, "SoloAlbum1", "Regenlied", "Tina Solo", "")).unwrap();
    b.s.pool_add(Ding::new(Art::Album, "SoloAlbum2", "Folge 2", "Tina Solo", "")).unwrap();
    let mut tried = HashSet::new();
    while let Some(id) = b.s.uncounted(&tried) {
        b.s.count_tracks(&id).await.unwrap();
        tried.insert(id);
    }
    let pool = b.s.pool();
    assert_eq!(pool.iter().map(|p| (p.ding.tracks, p.ding.is_song())).collect::<Vec<_>>(), [(1, true), (8, false)]);
    // Auf der Startseite und bei „Einträge verwalten“ weiß die Box es auch noch
    b.s.add_from_pool(&pool[0].id, None, "music").await.unwrap();
    assert!(b.s.own()[0].ding.is_song());
}

/// Karte voll: Jede Entscheidung gilt, die alte Datei bleibt, wie sie ist, und die Eltern erfahren genau, was nicht
/// gespeichert ist. Klappt es wieder, ist der Hinweis weg
#[tokio::test]
async fn karte_voll_jeder_fall_hat_seinen_hinweis() {
    let b = box_with("karte-voll", all_on());
    b.s.artist("Artist1", 0).await.unwrap();
    let sperre = |an: bool| {
        for n in ["wuensche", "startreihenfolge"] {
            let ort = b.dir.join(format!("{n}.neu"));
            if an { std::fs::create_dir_all(ort.join("x")).unwrap() } else { std::fs::remove_dir_all(ort).unwrap() }
        }
    };
    let datei = |n: &str| std::fs::read(b.dir.join(n)).ok();
    let offen = |soll: Grund| {
        assert_eq!(b.s.ungespeichert().into_iter().collect::<Vec<_>>(), [soll]);
        b.s.hinweis_gesehen(serde_json::to_value(soll).unwrap().as_str().unwrap());
        assert!(b.s.ungespeichert().is_empty());
    };
    let wunsch = |n: u8| format!("album:Artist1Album{n}");
    let nummer = |n: u8| b.s.wishes().0.iter().find(|w| w.ding.ident() == wunsch(n)).unwrap().id.clone();
    for n in [3, 4] {
        assert_eq!(b.s.wish(&wunsch(n), "audiobook", None).await.unwrap(), Wished::Sent);
    }
    b.s.set_order("music", vec!["artist:A".into()]);
    assert!(b.s.ungespeichert().is_empty());
    let vorher = (datei("wuensche.json"), datei("startreihenfolge.json"));
    assert!(vorher.0.is_some() && vorher.1.is_some());
    sperre(true);
    assert_eq!(b.s.wish(&wunsch(5), "audiobook", None).await.unwrap(), Wished::Sent);
    offen(Grund::Wunsch);
    b.s.decide(&nummer(3), true).await.unwrap();
    offen(Grund::Entscheidung);
    b.s.decide(&nummer(4), false).await.unwrap();
    offen(Grund::Entscheidung);
    assert_eq!(b.s.approve_all().await.0, 1);
    offen(Grund::Entscheidung);
    b.s.revoke(&nummer(3)).await.unwrap();
    offen(Grund::Zurueck);
    assert!(b.s.forget("rejected") > 0);
    offen(Grund::Aufraeumen);
    b.s.set_order("music", vec!["artist:B".into()]);
    offen(Grund::Reihenfolge);
    b.s.set_order("music", Vec::new());
    assert_eq!((datei("wuensche.json"), datei("startreihenfolge.json")), vorher, "die alten Dateien bleiben ganz");
    sperre(false);
    b.s.set_order("music", vec!["artist:C".into()]);
    assert!(b.s.ungespeichert().is_empty(), "es hat geklappt");
}

async fn im_vorrat<T>(arbeit: impl Future<Output = T>) -> T {
    crate::spotify_anfragen::fuer(crate::diagnose::ereignis::SpotifyVon::Vorrat, arbeit).await
}

/// Viele neue Künstler: Der Hintergrund hört beim Budget auf, auch nach dem Ausschalten. Das Kind sucht weiter.
#[tokio::test]
async fn hintergrund_hoert_auf_das_kind_sucht_weiter() {
    let b = box_with("budget", all_on());
    for n in 0..15 {
        b.s.pool_add(Ding::new(Art::Artist, &format!("Budget{n}"), &format!("Bande {n}"), "", "")).unwrap();
    }
    let gelesen = || b.s.pool().iter().filter(|p| p.albums.is_some()).count();
    let mut tried = HashSet::new();
    for _ in 0..30 {
        im_vorrat(b.s.vorrat_schritt(&mut tried)).await;
    }
    assert_eq!(gelesen(), 10, "zehn je Stunde");
    assert!(b.s.pool().iter().filter(|p| p.albums.is_some()).all(|p| p.mehr && p.albums.as_ref().unwrap().len() == 10), "von jedem nur die erste Seite");
    spotify_api::init(b.dir.join("spotify-sperre.json"), true);
    im_vorrat(b.s.vorrat_schritt(&mut tried)).await;
    assert_eq!(gelesen(), 10, "Aus und Ein bringt kein neues Budget");
    // wer tippt, wartet nie: suchen, einen Künstler öffnen
    assert!(!b.s.search("bande", 0).await.unwrap().0.is_empty());
    let p = b.s.mehr_alben("Budget0").await.unwrap();
    assert_eq!((p.albums.unwrap().len(), p.mehr), (14, false));
    assert_eq!(b.s.mehr_alben("Budget14").await.unwrap().albums.unwrap().len(), 10);
}

/// Freigegebene Künstler: erst die erste Seite, den Rest beim Öffnen, danach eine Woche Ruhe
#[tokio::test]
async fn kuenstler_seite_fuer_seite() {
    let b = box_with("seiten", all_on());
    let gefragt = || spotify_api::gefragt("/artists/Seiten1/albums");
    let schritt = async || im_vorrat(b.s.vorrat_schritt(&mut HashSet::new())).await;
    let her = |sekunden: u64| b.s.data().pool[0].albums_at = now_secs() - sekunden;
    let zahl = || b.s.pool()[0].albums.as_ref().map_or(0, Vec::len);
    b.s.pool_add(Ding::new(Art::Artist, "Seiten1", "Erfundene Bande", "", "")).unwrap();
    schritt().await;
    schritt().await;
    assert_eq!((zahl(), gefragt()), (10, 1));
    her(WOCHE - 60);
    schritt().await;
    assert_eq!(gefragt(), 1);
    // eine Woche später: eine Anfrage, und nichts geht verloren
    her(WOCHE + 60);
    schritt().await;
    assert_eq!((zahl(), gefragt(), b.s.pool()[0].mehr), (10, 2, true));
    let p = b.s.mehr_alben("Seiten1").await.unwrap();
    assert_eq!((p.albums.unwrap().len(), p.mehr, gefragt()), (14, false, 3));
    b.s.mehr_alben("Seiten1").await.unwrap();
    her(WOCHE + 60);
    schritt().await;
    assert_eq!((zahl(), gefragt(), b.s.pool()[0].mehr), (14, 3, false), "ganz gelesen und eben nachgesehen");
    // solange Spotify die Alben bremst: still, und danach wieder dran
    b.s.pool_add(Ding::new(Art::Artist, "Seiten2", "Andere Bande", "", "")).unwrap();
    spotify_api::ablehnen(600, true, crate::diagnose::ereignis::SpotifyWas::KuenstlerAlben);
    schritt().await;
    assert_eq!(b.s.next_artist().as_deref(), Some("Seiten2"));
    assert!(matches!(b.s.mehr_alben("Seiten2").await, Err(Fehler::Gesperrt)));
    assert!(!b.s.search("bande", 0).await.unwrap().0.is_empty(), "die Suche ruht nicht mit");
}

/// Während der Pause: Gemerktes bis zu einer Woche, und nichts Ungeprüftes
#[tokio::test]
async fn pause_zeigt_gemerktes_und_prueft_weiter() {
    use crate::diagnose::ereignis::SpotifyWas;
    let b = box_with("pause", all_on());
    let (hits, _) = b.s.search("bande", 0).await.unwrap();
    let album = |id: &str| hits.iter().find(|h| h.ding.key == id).unwrap().ding.clone();
    let (bekannt, unbekannt) = (album("Artist1Album1"), album("Artist1Album2"));
    assert!(!b.s.album_explicit(&bekannt.key).await.unwrap());
    let alter = |tage: u64| b.s.data().pages.values_mut().for_each(|p| p.at = now_secs() - tage * DAY - 60);
    alter(3);
    spotify_api::ablehnen(600, false, SpotifyWas::Suche);
    assert_eq!(b.s.search("bande", 0).await.unwrap().0.len(), hits.len());
    assert!(matches!(b.s.search("anderes", 0).await, Err(Fehler::Gesperrt)));
    assert!(b.s.geht_gerade(&bekannt) && !b.s.geht_gerade(&unbekannt));
    assert!(!b.s.geht_gerade(&hits.iter().find(|h| h.ding.art == Art::Track).unwrap().ding), "Songs brauchen die Playlists");
    // wünschen geht ohne Spotify, aber nur, wenn feststeht, dass es für Kinder ist
    assert_eq!(b.s.wish(&bekannt.ident(), "audiobook", None).await.unwrap(), Wished::Sent);
    assert!(matches!(b.s.wish(&unbekannt.ident(), "audiobook", None).await, Err(Fehler::Gesperrt)));
    assert_eq!(b.s.wish("artist:Artist1", "audiobook", None).await.unwrap(), Wished::Sent);
    // freigeben und holen auch
    for w in b.s.wishes().0 {
        b.s.decide(&w.id, true).await.unwrap();
    }
    assert_eq!((b.abos().len(), b.media().items.len()), (1, 1));
    alter(7);
    assert!(matches!(b.s.search("bande", 0).await, Err(Fehler::Gesperrt)), "nach einer Woche nicht mehr");
}

/// Playlists beim Öffnen der Suche: alle sechs Stunden, außer es kam eine dazu oder ein anderes Konto
#[tokio::test]
async fn playlists_beim_oeffnen_selten() {
    let b = box_with("oeffnen", all_on());
    b.s.info().await;
    let her = |s: &Suche, sekunden: u64| s.data().mine.as_mut().unwrap().at = Instant::now().checked_sub(Duration::from_secs(sekunden)).unwrap();
    let frisch = || b.s.data().mine.as_ref().unwrap().at.elapsed() < Duration::from_secs(60);
    her(&b.s, 3600);
    b.s.info().await;
    assert!(!frisch(), "eine Stunde später: keine Anfrage");
    b.s.my_playlists().await.unwrap();
    assert!(frisch(), "die Eltern sehen den neuen Stand");
    her(&b.s, 3600);
    b.s.pool_add(Ding::new(Art::Playlist, "NeueListe", "Neue Lieder", "", "")).unwrap();
    b.s.info().await;
    assert!(frisch(), "eine neue Playlist: gehört sie zum Konto?");
    her(&b.s, 3600);
    let konto = crate::spotify_konto::Konto { refresh_token: "y".into(), name: "Anderes".into(), scopes: String::new(), verbunden: 2, abgelehnt: false };
    std::fs::write(b.dir.join("spotify-konto.json"), serde_json::to_vec(&konto).unwrap()).unwrap();
    b.s.info().await;
    assert!(frisch(), "ein anderes Konto");
}
