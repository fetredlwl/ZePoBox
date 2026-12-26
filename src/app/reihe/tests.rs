use super::*;
use crate::app::suche::tests::{Play, play};
use crate::config::SearchConfig;

type Rx = UnboundedReceiver<SpotifyCmd>;

fn alles(rx: &mut Rx) -> Vec<String> {
    std::iter::from_fn(|| rx.try_recv().ok()).map(|c| format!("{c:?}")).collect()
}

fn play_cmd(id: &str, track: u32) -> String {
    format!("Play {{ uri: \"spotify:playlist:{id}\", track: {track}, position_ms: 0, shuffle: false }}")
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
    let alt = Playlist { lieder: (0..2).map(|n| crate::titel::Lied { name: format!("Lied {}", n + 1), platz: n }).collect(), eigen: true, ..Default::default() };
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
    assert_eq!((p.app.titel.alle.len(), anzeige(&mut p.app)), (1, ("2".into(), false)));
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
    let (mut p, _rx) = spielt("EigeneAlt").await;
    geladen(&mut p).await;
    p.app.titel.unklar = true;
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, NowPlaying { tracks_ganz: true, ..stand("Lied 2", 1, 5, Status::Playing) }));
    assert_eq!(anzeige(&mut p.app), ("2 / 5".into(), true));
}

/// Was am Display steht: „3 / 24“ oder nur „3“, und ob die Titelliste „von 24“ zeigt
fn anzeige(app: &mut App) -> (String, bool) {
    app.push_now();
    app.ui.gesendet.lock().unwrap().iter().rev().find_map(|m| if let UiMsg::Now(n) = m { Some((n.counter.clone(), !n.total_unknown)) } else { None }).expect("Player")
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
    let lieder = namen.iter().zip(0..).map(|(name, platz)| crate::titel::Lied { name: name.clone(), platz }).collect();
    p.app.on_internal(Internal::PlaylistGeladen { uri, playlist: Some(Playlist { lieder, ..Playlist::default() }) });
    assert!(alles(&mut rx).is_empty());
    assert_eq!(anzeige(&mut p.app), ("2 / 24".into(), true));
    p.app.on_command(Command::Track(8)).await;
    assert_eq!(alles(&mut rx), ["Track(8)"]);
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
    assert_eq!(alles(&mut rx), [play_cmd("EigeneSortieren", 5)]);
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
    assert_eq!(alles(&mut rx), [play_cmd("EigeneTippen", 3)]);
    // danach ist alles wie immer
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 4", 3, 0, Status::Playing)));
    p.app.on_command(Command::Next).await;
    assert_eq!(alles(&mut rx), ["Next"]);
    p.app.on_command(Command::TrackMove(0, 5)).await;
    uebernommen(&mut p).await;
    p.app.on_command(Command::Track(0)).await;
    assert_eq!(alles(&mut rx), [play_cmd("EigeneTippen", 0)]);
}

/// Der letzte Titel der alten Reihenfolge ist aus: Soloist hält an, in der neuen kommt aber noch etwas. Und umgekehrt:
/// Der letzte der neuen ist aus, Soloist will weiterspielen
#[tokio::test]
async fn ende_zaehlt_in_der_neuen_reihenfolge() {
    let (mut p, mut rx) = spielt("EigeneEnde").await;
    geladen(&mut p).await;
    let ende = |status| NowPlaying { position_ms: 179_500, ..stand("Lied 6", 5, 6, status) };
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, ende(Status::Playing)));
    p.app.on_command(Command::TrackMove(5, 0)).await;
    uebernommen(&mut p).await;
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, ende(Status::Paused)));
    assert_eq!(alles(&mut rx), [play_cmd("EigeneEnde", 1)]);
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
    assert_eq!(alles(&mut rx), [play_cmd("EigeneAlt", 3)]);
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Lied 3", 2, 6, Status::Playing)));
    assert_eq!(nummern(&p.app), (vec![6, 1, 2, 3, 4, 5], 3));
    p.app.on_command(Command::Track(0)).await;
    assert_eq!(alles(&mut rx), ["Track(5)"], "Lied 6 steht bei Soloist noch hinten");
}
