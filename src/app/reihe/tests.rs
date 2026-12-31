use super::*;
use crate::app::suche::tests::{Play, play};
use crate::config::SearchConfig;

type Rx = UnboundedReceiver<SpotifyCmd>;

fn alles(rx: &mut Rx) -> Vec<String> {
    std::iter::from_fn(|| rx.try_recv().ok()).map(|c| format!("{c:?}")).collect()
}

/// Die Playlist beginnt neu bei Zeile `track`, und dort soll „Lied `nr`“ stehen
fn play_cmd(id: &str, track: u32, nr: u32) -> String {
    format!("Weiter {{ uri: \"spotify:playlist:{id}\", track: {track}, position_ms: 0, lied: \"Lied {nr}\" }}")
}

/// Eine Box mit einer Playlist (`id`), die gerade läuft: Titel 2 von 6 (die erfundene Gegenstelle nennt sie „Lied 1“ …)
async fn spielt(id: &str) -> (Play, Rx) {
    let mut p = play(id, SearchConfig { playlist_sort: true, ..SearchConfig::default() });
    let (tx, mut rx) = unbounded_channel();
    p.app.spotify = SpotifyHandle::from_sender(tx);
    let liste = format!(r#"{{"items":[{{"id":"p1","artist":"","title":"Meine Lieder","category":"music","cover":"","source":{{"kind":"spotify","uri":"spotify:playlist:{id}"}}}}]}}"#);
    p.app.media = serde_json::from_str(&liste).unwrap();
    p.app.play_item("p1", false, Screen::Home);
    // (Soloist kennt gleich nach dem Start nur vier)
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 2", 1, 4, Status::Playing)));
    let _ = alles(&mut rx);
    (p, rx)
}

fn stand(title: &str, index: u32, bekannt: usize, status: Status) -> NowPlaying {
    NowPlaying { status, title: title.into(), track_index: Some(index), tracks: (1..=bekannt).map(|n| format!("Lied {n}")).collect(), position_ms: 60_000, duration_ms: 180_000, ..NowPlaying::default() }
}

/// Antworten im Hintergrund abarbeiten, bis `fertig`
async fn bis(p: &mut Play, fertig: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !fertig(&p.app) {
        assert!(start.elapsed() < Duration::from_secs(20), "kommt nicht an");
        if let Ok(Some(m)) = tokio::time::timeout(Duration::from_millis(50), p.inbox.internal.recv()).await {
            p.app.on_internal(m);
        }
    }
}

async fn geladen(p: &mut Play) {
    bis(p, |a| !a.titel.laedt && a.titel.playlist.is_some()).await;
}

async fn uebernommen(p: &mut Play) {
    bis(p, |a| a.umzug.offen.is_empty()).await;
}

fn nummern(app: &App) -> (Vec<u32>, usize) {
    let (l, i) = app.titelliste(true);
    (l.iter().map(|t| t.trim_start_matches("Lied ").parse().unwrap()).collect(), i)
}

/// Rückmeldung 24.12.2026: Beim Antippen einer Playlist standen erst nur 4 Songs da
#[tokio::test]
async fn playlist_zeigt_gleich_alle_titel() {
    let (mut p, _rx) = spielt("EigeneAnzahl").await;
    assert!(p.app.titel.laedt);
    assert!(p.app.titelliste(true).0.is_empty(), "keine falsche Zahl, solange die ganze Liste fehlt");
    geladen(&mut p).await;
    assert_eq!(nummern(&p.app), (vec![1, 2, 3, 4, 5, 6], 1));
    // das nächste Mal sofort, ohne zu fragen
    p.app.stop_playing();
    p.app.play_item("p1", false, Screen::Home);
    assert!(!p.app.titel.laedt);
    assert_eq!(p.app.titelliste(true).0.len(), 6);
}

/// Lässt sich die ganze Liste nicht holen, zeigt die Box Titel, aber keine Gesamtzahl
#[tokio::test]
async fn ohne_ganze_liste_keine_gesamtzahl() {
    let (mut p, _rx) = spielt("Fremd1").await;
    p.app.config.simulate = false;
    let uri = p.app.titel.uri.clone();
    p.app.playlist_geladen(&uri, None);
    assert!(p.app.titel.unklar && !p.app.titel.laedt);
    assert_eq!(p.app.titelliste(true).0.len(), 4);
}

/// Von einer langen Playlist fehlen noch Titel: Sie spielt, zeigt aber keine Gesamtzahl, auch nicht die alte
#[tokio::test]
async fn lange_playlist_zeigt_keine_falsche_gesamtzahl() {
    let (mut p, _rx) = spielt("EigeneLang2").await;
    assert!(p.app.suche.playlist_titel("EigeneLang2", None).await.is_none());
    let uri = p.app.titel.uri.clone();
    let alt = Playlist { lieder: (0..2).map(|n| crate::titel::Lied { name: format!("Lied {}", n + 1), kennung: String::new(), platz: n }).collect(), eigen: true, ..Default::default() };
    (p.app.now.tracks, p.app.titel.laedt) = (alt.namen(), false);
    (p.app.titel.alle, p.app.titel.playlist) = (alt.namen(), Some(alt));
    assert_ne!(p.app.sortieren_verboten(), Some(LAEDT));
    p.app.playlist_geladen(&uri, None);
    assert_eq!(p.app.sortieren_verboten(), Some(UNFERTIG), "erst sortieren, wenn die Liste stimmt");
    assert!(p.app.titel.unklar && p.app.current.is_some());
    assert!(!anzeige(&mut p.app).1, "keine Gesamtzahl");
    // noch einmal angetippt: schon vor der Antwort nicht die alte Zahl
    crate::titel::playlist_merken(&p.app.config.cache_dir, "EigeneLang2", p.app.titel.playlist.as_ref().unwrap());
    p.app.titel = crate::titel::Titel { uri: uri.clone(), ..Default::default() };
    p.app.playlist_holen(&uri, "EigeneLang2");
    assert!(p.app.titel.unklar && p.app.titel.alle.len() == 2);
}

/// Eine lange eigene Playlist läuft, der Hintergrund liest sie zu Ende: Die Zahl erscheint von selbst
#[tokio::test]
async fn gesamtzahl_erscheint_wenn_der_hintergrund_fertig_ist() {
    crate::titel::tests::seiten(vec![]);
    let (mut p, mut rx) = spielt("EigeneMit120").await;
    bis(&mut p, |a| !a.titel.laedt).await;
    assert_eq!(anzeige(&mut p.app), ("2".into(), false));
    alles(&mut rx);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let suche = p.app.suche.clone();
    crate::spotify_anfragen::fuer(crate::diagnose::ereignis::SpotifyVon::Vorrat, suche.playlist_schritt()).await;
    assert!(!suche.playlist_unfertig("EigeneMit120"));
    geladen(&mut p).await;
    assert_eq!(anzeige(&mut p.app), ("2 / 120".into(), true));
    assert!(alles(&mut rx).is_empty(), "die Musik läuft ungestört");

    // (zweimal angetippt sind 200 gelesen)
    // länger geworden, seit die Box sie zuletzt gelesen hat: erst keine Zahl, dann die neue
    let alt = Playlist { lieder: crate::titel::lieder(&[serde_json::json!({"item":{"name":"Lied 1"}})]), eigen: true, stand: "alt".into(), ..Default::default() };
    let (mut p, _rx) = spielt("EigeneMit210").await;
    crate::titel::playlist_merken(&p.app.config.cache_dir, "EigeneMit210", &alt);
    p.app.titel_holen("spotify:playlist:EigeneMit210", false);
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 2", 1, 4, Status::Playing)));
    bis(&mut p, |a| a.titel.nachholen.is_some()).await;
    assert_eq!(anzeige(&mut p.app), ("2".into(), false));
    tokio::time::sleep(Duration::from_millis(50)).await;
    let suche = p.app.suche.clone();
    crate::spotify_anfragen::fuer(crate::diagnose::ereignis::SpotifyVon::Vorrat, suche.playlist_schritt()).await;
    bis(&mut p, |a| !a.titel.unklar).await;
    assert_eq!(anzeige(&mut p.app), ("2 / 210".into(), true));

    // aufgegeben: Die gemerkte alte Liste gilt nicht als neue
    let (mut p, _rx) = spielt("EigeneMit130").await;
    bis(&mut p, |a| !a.titel.laedt).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    crate::titel::playlist_merken(&p.app.config.cache_dir, "EigeneMit130", &alt);
    p.app.suche.umsortieren("EigeneMit130", 0, 1, "").await.unwrap();
    tokio::time::pause();
    assert!(tokio::time::timeout(Duration::from_secs(60), p.inbox.internal.recv()).await.is_err());
    tokio::time::resume();
    assert!(p.app.titel.unklar);
}

/// Eine private eigene Playlist in der Spotify-Pause: Weder das Konto noch die öffentliche Seite hilft, Soloist schon
#[tokio::test]
async fn gesamtzahl_einer_privaten_playlist_in_der_pause() {
    crate::titel::tests::seiten(vec![]);
    let (mut p, _rx) = spielt("Privat81").await;
    p.app.config.simulate = false;
    bis(&mut p, |a| !a.titel.laedt).await;
    let mut melden = |bekannt, ganz| {
        p.app.on_event(EngineEvent::Now(EngineKind::Spotify, NowPlaying { tracks_ganz: ganz, ..stand("Lied 2", 1, bekannt, Status::Playing) }));
        anzeige(&mut p.app)
    };
    assert_eq!(melden(81, false), ("2".into(), false));
    assert_eq!(melden(81, true), ("2 / 81".into(), true));
}

/// Was sich Spotify gemerkt hat, ist veraltet, Soloist kennt alle: Es gilt seine Liste
#[tokio::test]
async fn gesamtzahl_von_soloist_statt_der_veralteten() {
    let (mut p, _rx) = spielt("EigeneVeraltet").await;
    geladen(&mut p).await;
    p.app.titel.unklar = true;
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, NowPlaying { tracks_ganz: true, ..stand("Lied 2", 1, 5, Status::Playing) }));
    assert_eq!(anzeige(&mut p.app), ("2 / 5".into(), true));
}

/// Eine fremde Playlist mit `n` Titeln läuft, die Antworten von Spotify sind da
async fn fremde(name: &str, n: usize, anzahl: Option<&str>, zufall: bool) -> (Play, Rx) {
    crate::titel::tests::fremd(n, anzahl);
    let (mut p, rx) = spielt(name).await;
    p.app.config.simulate = false;
    p.app.titel.gemischt = zufall;
    p.app.shuffle = zufall;
    bis(&mut p, |a| !a.titel.laedt).await;
    (p, rx)
}

/// Rückmeldung 26.12.2026: Eine fremde Playlist mit Zufall zeigte nie eine Gesamtzahl. Ab 100 Titeln nennt die kleine
/// öffentliche Seite nicht alle, und Soloist kennt nur den laufenden und 80 kommende
#[tokio::test]
async fn gesamtzahl_einer_langen_fremden_playlist() {
    for zufall in [false, true] {
        let name = format!("Fremd143{zufall}");
        let (mut p, mut rx) = fremde(&name, 143, Some("143"), zufall).await;
        for (index, bekannt) in [(0, 81), (21, 102), (62, 143), (142, 143)] {
            let titel = format!("Lied {}", index + 1);
            p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand(&titel, index, bekannt, Status::Playing)));
            assert_eq!(anzeige(&mut p.app), (format!("{} / 143", index + 1), true), "{zufall}");
            let (liste, bei) = p.app.titelliste(true);
            // (81 bis 143 standen da, wenn Soloist noch nicht alle genannt hatte: Rückmeldung 28.12.2026, „1 von 143“, aber nur 81
            // zum Blättern. Die ersten 100 nennt die öffentliche Seite, die übrigen Soloist beim Hören)
            assert_eq!((liste.len(), &liste[bei]), (if zufall { bekannt } else { 143 }, &titel), "{zufall}");
            let namen = liste.iter().take_while(|t| !t.ends_with("(Name kommt noch)")).count();
            assert_eq!(namen, if zufall { bekannt } else { bekannt.max(100) });
        }
        // Tippen spielt genau den angetippten
        p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 2", 1, 82, Status::Playing)));
        let _ = alles(&mut rx);
        p.app.on_command(Command::Track(57)).await;
        assert_eq!(alles(&mut rx), [r#"Lied(57, "Lied 58")"#], "{zufall}");
        // beim nächsten Mal steht sie gleich da, und nebenbei sieht die Box nach, ob sie noch stimmt (Playlists ändern sich)
        assert_eq!(crate::titel::tests::kopf_gefragt(), 1);
        p.app.stop_playing();
        p.app.play_item("p1", false, Screen::Home);
        p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 1", 0, 4, Status::Playing)));
        assert_eq!(anzeige(&mut p.app), ("1 / 143".into(), true));
        while crate::titel::tests::kopf_gefragt() < 2 {
            tokio::task::yield_now().await;
        }
        assert_eq!((anzeige(&mut p.app).0, crate::titel::tests::kopf_gefragt()), ("1 / 143".into(), 2));
    }
}

/// Um die Grenze herum: 99 nennt die kleine Seite ganz, ab 100 hilft die große
#[tokio::test]
async fn gesamtzahl_fremder_playlists_um_hundert() {
    for (n, gelesen) in [(99, 0), (100, 1), (101, 1)] {
        for zufall in [false, true] {
            let (mut p, _rx) = fremde(&format!("Fremd{n}{zufall}"), n, Some(&n.to_string()), zufall).await;
            p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 1", 0, 81, Status::Playing)));
            assert_eq!(anzeige(&mut p.app), (format!("1 / {n}"), true), "{zufall}");
            assert_eq!(crate::titel::tests::kopf_gefragt(), gelesen);
        }
    }
}

/// Fehlt die Zahl, ist sie unsinnig oder kleiner als das, was schon zu sehen ist: keine
#[tokio::test]
async fn unsinnige_gesamtzahl_zeigt_die_box_nicht() {
    for (n, anzahl) in [("fehlt", None), ("klein", Some("12")), ("wort", Some("viele")), ("weniger", Some("110"))] {
        let (mut p, _rx) = fremde(&format!("Unsinn{n}"), 143, anzahl, true).await;
        p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 41", 40, 121, Status::Playing)));
        assert_eq!(anzeige(&mut p.app), ("41".into(), false), "{n}");
        p.app.stop_playing();
    }
    // antwortet die große Seite erst später, kommt die Zahl von selbst
    let (mut p, _rx) = fremde("SpaeterZahl", 143, None, true).await;
    assert_eq!(anzeige(&mut p.app), ("2".into(), false));
    crate::titel::tests::fremd(143, Some("143"));
    tokio::time::pause();
    while p.app.titel.gesamt.is_none() {
        let m = tokio::time::timeout(Duration::from_secs(600), p.inbox.internal.recv()).await.expect("die Zahl kommt nie").unwrap();
        p.app.on_internal(m);
    }
    assert_eq!(anzeige(&mut p.app), ("2 / 143".into(), true));
}

/// Was am Display steht: „3 / 24“ oder nur „3“, und ob die Titelliste „von 24“ zeigt
fn anzeige(app: &mut App) -> (String, bool) {
    app.push_now();
    app.ui.gesendet.lock().unwrap().iter().rev().find_map(|m| if let UiMsg::Now(n) = m { Some((n.counter.clone(), n.total > 0 && n.counter.ends_with(&format!(" / {}", n.total)))) } else { None }).expect("Player")
}

/// Ein Album läuft, Spotify hat nicht geantwortet, Soloist kennt vier Titel
async fn album_ohne_liste(name: &str) -> (Play, Rx) {
    let (mut p, rx) = spielt(name).await;
    p.app.config.simulate = false;
    let uri = format!("spotify:album:{name}");
    p.app.titel = crate::titel::Titel { uri: uri.clone(), laedt: true, ..Default::default() };
    p.app.on_internal(Internal::TitelGeladen { uri, alle: vec![] });
    (p, rx)
}

/// Rückmeldung 25.12.2026: Klappte es beim ersten Mal nicht, blieb die Gesamtzahl für das ganze Album weg
#[tokio::test]
async fn gesamtzahl_erscheint_im_laufenden_album() {
    use crate::titel::tests::{gefragt, seiten};
    let namen: Vec<String> = (1..=24).map(|n| format!("Lied {n}")).collect();
    seiten(vec![None, Some(namen.clone())]);
    let (mut p, _rx) = album_ohne_liste("Spaeter").await;
    assert_eq!(anzeige(&mut p.app), ("2".into(), false), "keine falsche 4");
    assert_eq!(p.app.titelliste(true).0.len(), 4, "die Liste bleibt nicht leer");
    tokio::time::pause();
    while p.app.titel.unklar {
        let m = tokio::time::timeout(Duration::from_secs(7200), p.inbox.internal.recv()).await.expect("die Zahl kommt nie").unwrap();
        p.app.on_internal(m);
    }
    tokio::time::resume();
    assert_eq!((anzeige(&mut p.app), gefragt()), (("2 / 24".into(), true), 2));

    // Inzwischen läuft etwas anderes: Die alte Antwort ändert nichts, und die Versuche enden
    seiten(vec![]);
    let (mut p, _rx) = album_ohne_liste("Vorher").await;
    p.app.titel = crate::titel::Titel { uri: "spotify:album:Nachher".into(), unklar: true, ..Default::default() };
    p.app.on_internal(Internal::TitelGeladen { uri: "spotify:album:Vorher".into(), alle: namen });
    assert_eq!(anzeige(&mut p.app), ("2".into(), false));
    tokio::time::pause();
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(gefragt(), 0);
    tokio::time::resume();

    // Ebenso bei Playlists
    seiten(vec![Some(vec!["A".into(), "B".into(), "C".into()])]);
    let (mut p, _rx) = spielt("FremdSpaeter").await;
    p.app.config.simulate = false;
    let uri = p.app.titel.uri.clone();
    p.app.playlist_geladen(&uri, None);
    assert!(p.app.titel.nachholen.is_some());
    p.app.playlist_geladen(&uri, Some(Playlist { lieder: crate::titel::lieder(&[serde_json::json!({"item":{"name":"A"}})]), ..Playlist::default() }));
    assert!(!p.app.titel.unklar);
    p.app.stop_playing();
    assert!(p.app.titel.nachholen.is_none(), "nichts läuft: nicht weiter fragen");
}

/// Die Liste kommt mitten im Titel an: Die Musik läuft ungestört weiter, der Player bleibt, und ein Tipp trifft danach den
/// richtigen Titel
#[tokio::test]
async fn gesamtzahl_stoert_die_musik_nicht() {
    crate::titel::tests::seiten(vec![]);
    let namen: Vec<String> = (1..=24).map(|n| format!("Lied {n}")).collect();
    for (name, zufall) in [("Ruhig1", false), ("Ruhig2", true)] {
        let (mut p, mut rx) = album_ohne_liste(name).await;
        if zufall {
            p.app.on_command(Command::Shuffle).await;
            let gemischt = NowPlaying { tracks: vec!["Lied 2".into(), "Lied 7".into()], ..stand("Lied 2", 0, 0, Status::Playing) };
            p.app.on_event(EngineEvent::Now(EngineKind::Spotify, gemischt));
        }
        alles(&mut rx);
        let vorher = (p.app.screen, p.app.now.clone());
        let gesendet = p.app.ui.gesendet.lock().unwrap().len();
        p.app.on_internal(Internal::TitelGeladen { uri: format!("spotify:album:{name}"), alle: namen.clone() });
        assert!(alles(&mut rx).is_empty(), "kein Neustart, kein Spulen");
        assert_eq!((p.app.screen, p.app.now.clone()), vorher);
        assert!(p.app.ui.gesendet.lock().unwrap()[gesendet..].iter().all(|m| matches!(m, UiMsg::Now(_))), "die offene Titelliste bleibt");
        let (liste, bei) = p.app.titelliste(true);
        assert_eq!((liste.len(), liste[bei].as_str()), (24, "Lied 2"));
        // Lied 9 antippen
        let n = liste.iter().position(|t| t == "Lied 9").unwrap();
        p.app.on_command(Command::Track(n)).await;
        assert_eq!(alles(&mut rx), [if zufall { "AlbumTitel(8)" } else { "Track(8)" }]);
    }
    // Playlist
    let (mut p, mut rx) = spielt("FremdRuhig").await;
    p.app.config.simulate = false;
    let uri = p.app.titel.uri.clone();
    p.app.playlist_geladen(&uri, None);
    alles(&mut rx);
    let lieder = namen.iter().zip(0..).map(|(name, platz)| crate::titel::Lied { name: name.clone(), kennung: String::new(), platz }).collect();
    p.app.on_internal(Internal::PlaylistGeladen { uri, playlist: Some(Playlist { lieder, ..Playlist::default() }) });
    assert!(alles(&mut rx).is_empty());
    assert_eq!(anzeige(&mut p.app), ("2 / 24".into(), true));
    p.app.on_command(Command::Track(8)).await;
    assert_eq!(alles(&mut rx), [r#"Lied(8, "Lied 9")"#]);
}

/// Spotify antwortet nie: Die Zahl kommt aus der Liste von Soloist, sobald sie vollständig ist
#[tokio::test]
async fn gesamtzahl_ohne_spotify() {
    crate::titel::tests::seiten(vec![]);
    let (mut p, _rx) = album_ohne_liste("Nie").await;
    let mut melden = |bekannt, ganz| {
        p.app.on_event(EngineEvent::Now(EngineKind::Spotify, NowPlaying { tracks_ganz: ganz, ..stand("Lied 2", 1, bekannt, Status::Playing) }));
        anzeige(&mut p.app)
    };
    assert_eq!(melden(4, false), ("2".into(), false));
    assert_eq!(melden(24, false), ("2".into(), false));
    assert_eq!(melden(24, true), ("2 / 24".into(), true));
    // (noch während die Box auf Spotify wartet)
    p.app.titel.laedt = true;
    assert_eq!(p.app.titelliste(true).0.len(), 24);
}

#[tokio::test]
async fn eigene_playlist_sortieren_auch_bei_spotify() {
    let (mut p, mut rx) = spielt("EigeneSortieren").await;
    geladen(&mut p).await;
    p.app.on_command(Command::TrackHeld).await;
    assert!(p.app.popups.lock().unwrap().is_empty(), "kein Hinweis: Es geht");
    // zwei Züge kurz nacheinander: der laufende Titel spielt weiter und bleibt markiert
    p.app.on_command(Command::TrackMove(5, 0)).await;
    p.app.on_command(Command::TrackMove(2, 4)).await;
    assert_eq!(nummern(&p.app), (vec![6, 1, 3, 4, 2, 5], 4));
    assert!(alles(&mut rx).is_empty(), "die Musik läuft ungestört weiter");
    uebernommen(&mut p).await;
    // Spotify hat dieselbe Reihenfolge, und die Box merkt sie sich
    let dort = p.app.suche.playlist_titel("EigeneSortieren", None).await.unwrap();
    assert_eq!(dort.namen(), p.app.titel.alle);
    assert_eq!(crate::titel::playlist_gemerkt(&p.app.config.cache_dir, "EigeneSortieren").unwrap().namen(), dort.namen());
    // „Weiterhören“ merkt sich die neue Stelle
    p.app.save_progress(true);
    assert_eq!(p.app.state.resume["p1"].track, 4);
    // Der Titel ist aus, Soloist geht in der alten Reihenfolge weiter: Es kommt der nächste der neuen
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 3", 2, 6, Status::Playing)));
    assert_eq!(alles(&mut rx), [play_cmd("EigeneSortieren", 5, 5)]);
    assert!(p.app.titel.sortiert.is_none());
}

#[tokio::test]
async fn nach_dem_sortieren_weiter_zurueck_und_antippen() {
    let (mut p, mut rx) = spielt("EigeneTippen").await;
    geladen(&mut p).await;
    p.app.on_command(Command::TrackMove(1, 2)).await;
    // Spotify hat noch nicht geantwortet: der gewählte Titel startet erst danach
    p.app.on_command(Command::Next).await;
    assert!(alles(&mut rx).is_empty());
    uebernommen(&mut p).await;
    assert_eq!(alles(&mut rx), [play_cmd("EigeneTippen", 3, 4)]);
    // danach ist alles wie immer
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 4", 3, 0, Status::Playing)));
    p.app.on_command(Command::Next).await;
    assert_eq!(alles(&mut rx), ["Next"]);
    p.app.on_command(Command::TrackMove(0, 5)).await;
    uebernommen(&mut p).await;
    p.app.on_command(Command::Track(0)).await;
    assert_eq!(alles(&mut rx), [play_cmd("EigeneTippen", 0, 3)]);
}

/// Der letzte Titel der alten Reihenfolge ist aus: Soloist hält an, in der neuen kommt aber noch etwas. Und umgekehrt:
/// Der letzte der neuen ist aus, Soloist will weiterspielen
#[tokio::test]
async fn ende_zaehlt_in_der_neuen_reihenfolge() {
    ende_in_der_neuen_reihenfolge(false).await;
    ende_in_der_neuen_reihenfolge(true).await;
}

async fn ende_in_der_neuen_reihenfolge(laedt: bool) {
    let id = if laedt { "EigeneEndeLaedt" } else { "EigeneEnde" };
    let (mut p, mut rx) = spielt(id).await;
    geladen(&mut p).await;
    let ende = |status| NowPlaying { position_ms: 179_500, ..stand("Lied 6", 5, 6, status) };
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, ende(Status::Playing)));
    p.app.on_command(Command::TrackMove(5, 0)).await;
    uebernommen(&mut p).await;
    if laedt {
        // (Soloist meldet „lädt“ statt „fertig“)
        p.app.on_event(EngineEvent::Now(EngineKind::Spotify, ende(Status::Loading)));
        p.app.am_schluss = p.app.am_schluss.and_then(|t| t.checked_sub(SCHLUSS));
        p.app.schluss_pruefen();
    } else {
        p.app.on_event(EngineEvent::Now(EngineKind::Spotify, ende(Status::Paused)));
    }
    assert_eq!(alles(&mut rx), [play_cmd(id, 1, 1)]);
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, NowPlaying { tracks: Vec::new(), ..stand("Lied 1", 1, 0, Status::Playing) }));
    p.app.on_command(Command::TrackMove(1, 5)).await;
    uebernommen(&mut p).await;
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 2", 2, 0, Status::Playing)));
    assert!(p.app.current.is_none(), "die Playlist ist zu Ende");
    assert!(!p.app.state.resume.contains_key("p1"), "beim nächsten Mal von vorn");
}

/// Klappt es bei Spotify nicht, stehen die Lieder wieder wie vorher
#[tokio::test]
async fn sortieren_misslingt_und_geht_zurueck() {
    let (mut p, mut rx) = spielt("EigeneFehler").await;
    geladen(&mut p).await;
    p.app.on_command(Command::TrackMove(1, 4)).await;
    assert_eq!(nummern(&p.app), (vec![1, 3, 4, 5, 2, 6], 4));
    p.app.umzug.laeuft = false;
    p.app.umsortiert(Err(crate::suche::Fehler::Gesperrt));
    use crate::diagnose::ereignis::{AbsageGrund, AbsageWo};
    assert_eq!(crate::diagnose::ABSAGEN.with(|a| a.borrow().last().copied()), Some((AbsageWo::Sortieren, AbsageGrund::SpotifyPause)));
    assert_eq!(nummern(&p.app), (vec![1, 2, 3, 4, 5, 6], 1));
    assert_eq!(p.app.popups.lock().unwrap().last().unwrap(), MISSLUNGEN);
    // (für den vorgelesenen Hinweis hält sie nur kurz an)
    assert_eq!(alles(&mut rx), ["Pause"]);
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 2", 1, 4, Status::Paused)));
    p.app.spoken();
    assert_eq!(alles(&mut rx), ["Resume"], "die Musik läuft weiter");
}

/// Alles andere bleibt, wie es ist, und die Box sagt es kindgerecht
#[tokio::test]
async fn nur_eigene_playlists_sonst_ein_hinweis() {
    let letzter = |p: &Play| p.app.popups.lock().unwrap().last().cloned().unwrap_or_default();
    // Album
    let mut p = play("reihe-album", SearchConfig { playlist_sort: true, ..SearchConfig::default() });
    p.app.play_item("a1", false, Screen::Home);
    p.app.on_command(Command::TrackHeld).await;
    assert_eq!(letzter(&p), ALBUM);
    p.app.on_command(Command::PopupOk).await;
    // Folgen eines Podcasts
    p.app.list = Some(OpenList { artist: Artist { name: "Tilo".into(), items: vec!["a1".into()], standalone: false }, entries: vec![Entry::Episode("a1".into(), 0)] });
    p.app.on_command(Command::ListHeld).await;
    assert_eq!(letzter(&p), FOLGEN);
    // Playlist von jemand anderem
    let (mut p, _rx) = spielt("Fremd2").await;
    bis(&mut p, |a| !a.titel.laedt).await;
    p.app.on_command(Command::TrackHeld).await;
    assert_eq!(letzter(&p), FREMD);
    p.app.on_command(Command::PopupOk).await;
    p.app.on_command(Command::TrackMove(0, 2)).await;
    assert!(p.app.umzug.offen.is_empty() && p.app.titel.sortiert.is_none());
    // Zufall an; danach wieder aus: es geht
    let (mut p, _rx) = spielt("EigeneZufall").await;
    geladen(&mut p).await;
    p.app.on_command(Command::Shuffle).await;
    p.app.on_command(Command::TrackHeld).await;
    assert_eq!(letzter(&p), GEMISCHT);
    p.app.on_command(Command::PopupOk).await;
    p.app.on_command(Command::Shuffle).await;
    p.app.on_command(Command::TrackHeld).await;
    assert_eq!(letzter(&p), "");
    // Haben die Eltern es nicht erlaubt, tut langes Drücken nichts
    p.app.config.search.playlist_sort = false;
    p.app.on_command(Command::TrackHeld).await;
    p.app.on_command(Command::ListHeld).await;
    p.app.on_command(Command::TrackMove(0, 2)).await;
    assert_eq!((letzter(&p).as_str(), nummern(&p.app).0), ("", vec![1, 2, 3, 4, 5, 6]));
}

/// Eine zweite Playlist, während Spotify die erste noch umsortiert: erst warten, nichts landet in der falschen
#[tokio::test]
async fn zweite_playlist_wartet_auf_die_erste() {
    let (mut p, _rx) = spielt("EigeneErste").await;
    geladen(&mut p).await;
    p.app.on_command(Command::TrackMove(0, 3)).await;
    p.app.stop_playing();
    p.app.media.items[0].source = Source::Spotify { uri: "spotify:playlist:EigeneZweite".into() };
    crate::titel::playlist_merken(&p.app.config.cache_dir, "EigeneZweite", &p.app.suche.playlist_titel("EigeneZweite", None).await.unwrap());
    p.app.play_item("p1", false, Screen::Home);
    p.app.on_command(Command::TrackHeld).await;
    assert_eq!(p.app.popups.lock().unwrap().last().unwrap(), LAEDT);
    p.app.on_command(Command::PopupOk).await;
    uebernommen(&mut p).await;
    assert_eq!(nummern(&p.app).0, [1, 2, 3, 4, 5, 6], "die zweite bleibt, wie sie ist");
    p.app.on_command(Command::TrackHeld).await;
    assert!(p.app.popups.lock().unwrap().is_empty());
    let erste = p.app.suche.playlist_titel("EigeneErste", None).await.unwrap();
    assert_eq!(erste.namen()[..4], ["Lied 2", "Lied 3", "Lied 4", "Lied 1"]);
}

/// Spielt Soloist nach dem Neustart noch in der alten Reihenfolge, bleibt die des Kindes stehen, und ein Tipp trifft
/// trotzdem den richtigen Titel
#[tokio::test]
async fn soloist_kennt_noch_die_alte_reihenfolge() {
    let (mut p, mut rx) = spielt("EigeneAlt").await;
    geladen(&mut p).await;
    p.app.on_command(Command::TrackMove(5, 0)).await;
    uebernommen(&mut p).await;
    p.app.on_command(Command::Track(3)).await;
    assert_eq!(alles(&mut rx), [play_cmd("EigeneAlt", 3, 3)]);
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 3", 2, 6, Status::Playing)));
    assert_eq!(nummern(&p.app), (vec![6, 1, 2, 3, 4, 5], 3));
    p.app.on_command(Command::Track(0)).await;
    assert_eq!(alles(&mut rx), ["Track(5)"], "Lied 6 steht bei Soloist noch hinten");
}

/// Gilt immer: Die Nummer ist nie größer als die Gesamtzahl, und markiert ist das laufende Lied. Ergebnis: was unter dem
/// Cover steht
fn stimmig(app: &mut App) -> String {
    let (zahl, _) = anzeige(app);
    if let Some((n, von)) = zahl.split_once(" / ") {
        assert!(n.parse::<usize>().unwrap() <= von.parse().unwrap(), "{zahl}");
    }
    let (liste, bei) = app.titelliste(true);
    assert_eq!(liste.get(bei), Some(&app.now.title), "markiert ist das laufende Lied: {liste:?}");
    zahl
}

/// Eine Playlist des Kindes mit den Liedern 1 bis `n`, am Display angelegt und einmal geöffnet
async fn kinderliste(name: &str, n: usize) -> (Play, Rx, String, String) {
    let mut p = play(name, SearchConfig { display: true, pool: true, wishes: true, playlists: true, playlist_create: true, tracks: true, playlist_sort: true, ..SearchConfig::default() });
    let (tx, rx) = unbounded_channel();
    p.app.spotify = SpotifyHandle::from_sender(tx);
    p.app.suche.create(name, "music").await.unwrap();
    let id = p.app.suche.info().await.targets[0].id.clone();
    p.app.suche.pool_add(crate::suche::Ding::new(crate::suche::Art::Album, "Artist2Album1", "Folge 1", "", "")).unwrap();
    p.app.suche.search("band", 0).await.unwrap();
    p.app.suche.offered_alle("Artist2Album1", 12);
    for lied in 1..=n {
        hinzu(&p, &id, lied).await;
    }
    p.app.reload().await;
    let eintrag = p.app.media.items.iter().find(|i| matches!(&i.source, Source::Spotify { uri } if uri.ends_with(&id))).unwrap().id.clone();
    p.app.play_item(&eintrag, false, Screen::Home);
    geladen(&mut p).await;
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 1", 0, n, Status::Playing)));
    assert_eq!(stimmig(&mut p.app), format!("1 / {n}"));
    (p, rx, id, eintrag)
}

async fn hinzu(p: &Play, id: &str, lied: usize) {
    assert_eq!(p.app.suche.put_track(&format!("track:Artist2Album1Lied{lied}"), id).await.unwrap(), crate::suche::Put::Added);
}

fn melden(p: &mut Play, lied: usize, bekannt: usize, ganz: bool) -> String {
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, NowPlaying { tracks_ganz: ganz, ..stand(&format!("Lied {lied}"), lied as u32 - 1, bekannt, Status::Playing) }));
    stimmig(&mut p.app)
}

/// Rückmeldung 26.12.2026: Lied hinzugefügt, Playlist geöffnet, das neue Lied angetippt: „22 / 21“, markiert war Lied 21
#[tokio::test]
async fn neues_lied_in_der_playlist_zaehlt_mit() {
    let (mut p, mut rx, id, eintrag) = kinderliste("Neues", 5).await;
    p.app.stop_playing();
    hinzu(&p, &id, 6).await;
    let gefragt = crate::spotify_api::gefragt(&format!("/playlists/{id}"));
    p.app.play_item(&eintrag, false, Screen::Home);
    assert_eq!((melden(&mut p, 1, 4, false), p.app.titelliste(true).0.len()), ("1 / 6".into(), 6));
    assert_eq!(melden(&mut p, 1, 6, false), "1 / 6");
    alles(&mut rx);
    p.app.on_command(Command::Track(5)).await;
    assert_eq!(alles(&mut rx), [r#"Lied(5, "Lied 6")"#]);
    // (Soloist fängt dafür neu an und kennt erst wieder wenige Titel)
    for (bekannt, ganz) in [(0, false), (4, false), (5, false), (6, false), (6, true)] {
        assert_eq!(melden(&mut p, 6, bekannt, ganz), "6 / 6");
    }
    assert_eq!(crate::spotify_api::gefragt(&format!("/playlists/{id}")), gefragt, "keine Anfrage zusätzlich");
}

/// Am Handy hinzugefügt: Die Box weiß nichts davon, bis Soloist es meldet
#[tokio::test]
async fn am_handy_hinzugefuegt_nie_mehr_als_alle() {
    let (mut p, _rx, _, _) = kinderliste("Handy", 5).await;
    assert_eq!(melden(&mut p, 1, 6, false), "1", "nicht sicher, ob es alle sind");
    for bekannt in [0, 4, 5, 6] {
        assert_eq!(melden(&mut p, 6, bekannt, false), "6");
    }
    assert_eq!(melden(&mut p, 6, 6, true), "6 / 6");
    // bestätigt bleibt bestätigt, auch wenn Soloist für einen Titel neu anfängt
    assert_eq!(melden(&mut p, 2, 4, false), "2 / 6");
    // ohne dass Soloist je mehr gemeldet hat
    let (mut p, _rx, _, _) = kinderliste("Handy2", 5).await;
    assert_eq!(melden(&mut p, 6, 4, false), "6");
    // in der Mitte eingefügt: markiert bleibt das laufende
    let mut neu = stand("Neu", 2, 0, Status::Playing);
    neu.tracks = ["Lied 1", "Lied 2", "Neu", "Lied 3", "Lied 4", "Lied 5"].map(String::from).to_vec();
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, neu.clone()));
    assert_eq!(stimmig(&mut p.app), "3");
    neu.tracks_ganz = true;
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, neu.clone()));
    assert_eq!(stimmig(&mut p.app), "3 / 6");
    // am Handy entfernt: Was Soloist bestätigt, gilt, auch wenn von Spotify danach noch die alte Liste kommt
    let (mut p, _rx, _, _) = kinderliste("Handy3", 5).await;
    let alt = p.app.titel.playlist.clone();
    assert_eq!(melden(&mut p, 2, 4, true), "2 / 4");
    assert_eq!(melden(&mut p, 2, 2, false), "2 / 4");
    let uri = p.app.titel.uri.clone();
    p.app.playlist_geladen(&uri, alt);
    assert_eq!(stimmig(&mut p.app), "2 / 4");
}

/// Hinzugefügt, während die Playlist läuft; danach umsortiert: Die Karte verliert das neue Lied nicht
#[tokio::test]
async fn hinzugefuegt_waehrend_sie_laeuft() {
    let (mut p, _rx, id, eintrag) = kinderliste("Laeuft", 5).await;
    hinzu(&p, &id, 6).await;
    assert_eq!(melden(&mut p, 2, 5, true), "2 / 5", "Soloist spielt noch die alte");
    p.app.titel_verschieben(0, 4);
    uebernommen(&mut p).await;
    let karte = || crate::titel::playlist_gemerkt(&p.app.config.cache_dir, &id).unwrap().namen();
    assert_eq!(karte(), ["Lied 2", "Lied 3", "Lied 4", "Lied 5", "Lied 1", "Lied 6"]);
    p.app.stop_playing();
    p.app.play_item(&eintrag, false, Screen::Home);
    assert_eq!(p.app.titelliste(true).0.len(), 6);
}

/// Entfernt und neu gestartet: Die kleinere Zahl stimmt
#[tokio::test]
async fn entferntes_lied_zaehlt_nicht_mehr() {
    let (mut p, _rx, id, eintrag) = kinderliste("Weniger", 5).await;
    p.app.suche.take_out(&id, "Artist2Album1Lied5").await.unwrap();
    p.app.stop_playing();
    p.app.play_item(&eintrag, false, Screen::Home);
    for bekannt in [0, 2, 4] {
        assert_eq!(melden(&mut p, 2, bekannt, false), "2 / 4");
    }
}

/// Die Playlist ein zweites Mal öffnen, lange nach dem letzten Nachsehen; Spotify antwortet nicht
async fn veraltet_ohne_spotify(name: &str) -> (Play, Rx) {
    crate::titel::tests::seiten(vec![]);
    let (mut p, mut rx, id, eintrag) = kinderliste(name, 6).await;
    p.app.stop_playing();
    let cache = p.app.config.cache_dir.clone();
    let alt = crate::titel::playlist_gemerkt(&cache, &id).unwrap();
    crate::titel::playlist_merken(&cache, &id, &Playlist { geprueft: 1, ..alt });
    crate::spotify_api::ablehnen(600, true, crate::diagnose::ereignis::SpotifyWas::Playlists);
    p.app.play_item(&eintrag, false, Screen::Home);
    let m = tokio::time::timeout(Duration::from_secs(20), p.inbox.internal.recv()).await.unwrap().unwrap();
    assert!(matches!(&m, Internal::PlaylistGeladen { playlist: None, .. }));
    assert_eq!(melden(&mut p, 1, 4, false), "1", "noch nicht bestätigt");
    p.app.on_internal(m);
    assert_eq!(stimmig(&mut p.app), "1");
    assert_eq!(p.app.titelliste(true).0.len(), 6, "die Titel stehen trotzdem da");
    alles(&mut rx);
    (p, rx)
}

/// Spotify-Pause oder kein WLAN: Was gemerkt ist, kann veraltet sein
#[tokio::test]
async fn veraltete_liste_ohne_spotify_nennt_keine_zahl() {
    // Soloist nennt dieselben Lieder: Dann stimmt sie
    let (mut p, _rx) = veraltet_ohne_spotify("Alt1").await;
    assert_eq!(melden(&mut p, 1, 6, false), "1 / 6");
    assert_eq!(melden(&mut p, 5, 2, false), "5 / 6");
    // am Handy ein Lied herausgenommen: Liste, Platz und Tippen nach Soloist, sobald er alle kennt
    let (mut p, mut rx) = veraltet_ohne_spotify("Alt2").await;
    let mut neu = stand("Lied 4", 2, 0, Status::Playing);
    neu.tracks = ["Lied 1", "Lied 3", "Lied 4", "Lied 5", "Lied 6"].map(String::from).to_vec();
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, neu.clone()));
    let zahl = stimmig(&mut p.app);
    assert!(!zahl.contains('/'), "{zahl}");
    neu.tracks_ganz = true;
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, neu.clone()));
    assert_eq!(stimmig(&mut p.app), "3 / 5");
    let n = p.app.titelliste(true).0.iter().position(|t| t == "Lied 6").unwrap();
    p.app.on_command(Command::Track(n)).await;
    assert_eq!(alles(&mut rx), [r#"Lied(4, "Lied 6")"#], "das angetippte Lied");
}

mod ablauf;

/// Was wirklich in der Playlist steht
fn dort(id: &str) -> Vec<String> {
    ablauf::nummern_dort(id).iter().map(|l| format!("Lied {}", l.rsplit("Lied").next().unwrap())).collect()
}

fn lieder(nummern: &[u32]) -> Vec<String> {
    nummern.iter().map(|n| format!("Lied {n}")).collect()
}

/// Ablauf-Test 26.12.2026: verschoben, ein Lied herausgenommen und noch einmal verschoben, während sie läuft. Danach
/// stand das entfernte Lied wieder in der Liste, und ein Tipp spielte das Lied daneben
#[tokio::test]
async fn sortieren_und_herausnehmen_spielt_das_richtige_lied() {
    let (mut p, mut rx, id, eintrag) = kinderliste("SortiertUndWeg", 6).await;
    p.app.titel_verschieben(5, 1);
    uebernommen(&mut p).await;
    assert_eq!(dort(&id), lieder(&[1, 6, 2, 3, 4, 5]));
    p.app.suche.take_out(&id, "Artist2Album1Lied3").await.unwrap();
    // „Lied 5“ hinter das erste
    p.app.titel_verschieben(5, 1);
    uebernommen(&mut p).await;
    let soll = lieder(&[1, 5, 6, 2, 4]);
    assert_eq!(dort(&id), soll);
    assert_eq!(p.app.titelliste(true), (soll.clone(), 0));
    assert_eq!(crate::titel::playlist_gemerkt(&p.app.config.cache_dir, &id).unwrap().namen(), soll);
    alles(&mut rx);
    p.app.titel_waehlen(4);
    assert_eq!(alles(&mut rx), [play_cmd(&id, 4, 4)]);
    p.app.stop_playing();
    p.app.play_item(&eintrag, false, Screen::Home);
    assert_eq!(p.app.titelliste(true).0, soll);
}

/// Verschoben, dann ein Lied herausgenommen: Die Box startet die Playlist für den nächsten Titel neu, und dann zählt,
/// was jetzt darin steht
#[tokio::test]
async fn nach_dem_herausnehmen_zaehlt_die_neue_liste() {
    for (name, weg, tipp, platz, nr) in [("WegDavor", 2, 4, 3, 4), ("WegDanach", 5, 3, 3, 3), ("WegSelbst", 4, 4, 4, 5)] {
        let (mut p, mut rx, id, _) = kinderliste(name, 6).await;
        p.app.titel_verschieben(5, 1);
        uebernommen(&mut p).await;
        p.app.suche.take_out(&id, &format!("Artist2Album1Lied{weg}")).await.unwrap();
        alles(&mut rx);
        // gezeigt: 1 6 2 3 4 5
        p.app.titel_waehlen(tipp);
        assert_eq!(alles(&mut rx), [play_cmd(&id, platz, nr)], "{name}");
        // (Soloist fängt neu an und kennt noch keinen Titel)
        p.app.on_event(EngineEvent::Now(EngineKind::Spotify, NowPlaying { status: Status::Loading, track_index: Some(platz), ..NowPlaying::default() }));
        assert_eq!(p.app.titelliste(true), (dort(&id), platz as usize), "{name}");
    }
}

/// Wer das laufende Lied herausgenommen hat, sortiert erst nach dem nächsten Antippen wieder; nichts gerät durcheinander
#[tokio::test]
async fn laufendes_lied_herausgenommen_und_sortiert() {
    let (mut p, _rx, id, _) = kinderliste("LaufendesWeg", 5).await;
    p.app.suche.take_out(&id, "Artist2Album1Lied1").await.unwrap();
    p.app.titel_verschieben(3, 1);
    assert!(p.app.umzug.offen.is_empty());
    assert_eq!(p.app.popups.lock().unwrap().pop().as_deref(), Some(LAEDT));
    assert_eq!(dort(&id), lieder(&[2, 3, 4, 5]));
}

/// Rückmeldung 27.12.2026: nach dem Neustart eine Playlist angetippt, und sie begann mit Titel 21 von 22. Soloist kennt
/// noch die alte Reihenfolge (hier: das letzte Lied zuerst)
#[tokio::test]
async fn playlist_beginnt_mit_dem_ersten_der_gezeigten_reihenfolge() {
    let (mut p, mut rx, id, eintrag) = kinderliste("BeginntOben", 6).await;
    p.app.stop_playing();
    p.app.now = NowPlaying::default();
    alles(&mut rx);
    p.app.play_item(&eintrag, false, Screen::Home);
    assert_eq!(alles(&mut rx), [format!("Play {{ uri: \"spotify:playlist:{id}\", track: 0, position_ms: 0, shuffle: false }}")]);
    geladen(&mut p).await;
    let alte = |title: &str, mischt_vielleicht| NowPlaying { tracks: lieder(&[6, 1, 2, 3, 4, 5]), title: title.into(), mischt_vielleicht, ..stand("", 0, 0, Status::Playing) };
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, alte("Lied 6", true)));
    assert!(alles(&mut rx).is_empty(), "erst wissen, ob Soloist mischt");
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, alte("Lied 6", false)));
    assert_eq!(alles(&mut rx), ["Track(1)"]);
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, alte("Lied 6", false)));
    assert!(alles(&mut rx).is_empty(), "nur einmal");
    // schon richtig: nichts tun, auch nicht beim nächsten Lied
    p.app.titel.anfang = Some((0, Instant::now()));
    for lied in ["Lied 1", "Lied 2"] {
        p.app.on_event(EngineEvent::Now(EngineKind::Spotify, alte(lied, false)));
    }
    // inzwischen selbst geblättert: Das gilt
    p.app.titel.anfang = Some((0, Instant::now()));
    p.app.blaettern(true);
    alles(&mut rx);
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, alte("Lied 2", false)));
    assert!(alles(&mut rx).is_empty());
}

/// Der Tipp ging beim Neustart von Soloist verloren, die Box sagt „Tipp es noch einmal an“. Der nächste Tipp muss dann spielen,
/// obwohl der neue Soloist die Liste nicht kennt
#[tokio::test]
async fn nach_verlorenem_tipp_spielt_der_naechste() {
    for zufall in [false, true] {
        let id = format!("EigeneVerloren{zufall}");
        let (mut p, mut rx) = spielt(&id).await;
        geladen(&mut p).await;
        p.app.shuffle = zufall;
        p.app.titel.gemischt = zufall;
        p.app.on_event(EngineEvent::Now(EngineKind::Spotify, NowPlaying { nicht_geschafft: true, ..NowPlaying::default() }));
        assert_eq!(p.app.popups.lock().unwrap().pop().as_deref(), Some(NICHT_GESCHAFFT));
        alles(&mut rx);
        let gezeigt = p.app.titelliste(true).0;
        let nr: u32 = gezeigt[3].trim_start_matches("Lied ").parse().unwrap();
        p.app.on_command(Command::Track(3)).await;
        let mut soll = vec![play_cmd(&id, nr - 1, nr)];
        if zufall {
            soll.push("Shuffle(true)".into());
        }
        assert_eq!(alles(&mut rx), soll);
        // „Abspielen“ statt eines Tipps
        p.app.on_event(EngineEvent::Now(EngineKind::Spotify, NowPlaying { nicht_geschafft: true, ..NowPlaying::default() }));
        alles(&mut rx);
        p.app.on_command(Command::TogglePlay).await;
        let out = alles(&mut rx);
        assert!(out.iter().any(|c| c.starts_with("Play") || c.starts_with("Weiter")), "{out:?}");
    }
}
