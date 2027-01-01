//! Ohne Internet, durchgespielt mit der erfundenen Gegenstelle (die Uhr läuft im Test von selbst vor)

use super::super::suche::tests::{Play, play};
use super::*;
use crate::config::SearchConfig;
use crate::player::{EngineEvent, EngineKind, NowPlaying, SpotifyState};
use crate::ui::Command;

fn app(name: &str, internet: bool) -> Play {
    INTERNET.set(Some(internet));
    let mut p = play(name, SearchConfig::default());
    p.app.screen = Screen::Home;
    p
}

fn hinweise(p: &Play) -> Vec<String> {
    p.app.popups.lock().unwrap().clone()
}

/// So lange warten und alles annehmen, was nachkommt
async fn warten(p: &mut Play, ms: u64) {
    let ende = tokio::time::Instant::now() + Duration::from_millis(ms);
    while let Ok(Some(m)) = tokio::time::timeout_at(ende, p.inbox.internal.recv()).await {
        if !matches!(m, Internal::Search(_)) {
            p.app.on_internal(m);
        }
    }
}

fn laedt(p: &mut Play) {
    p.app.now.status = Status::Loading;
}

/// Spotify und Radio: nach höchstens fünf Sekunden der Hinweis, und das Kind steht wieder, wo es war
#[tokio::test(start_paused = true)]
async fn ohne_internet_kommt_der_hinweis_schnell() {
    for id in ["a1", "r1"] {
        let mut p = app(&format!("netz-{id}"), false);
        p.app.play_item(id, false, Screen::Home);
        laedt(&mut p);
        warten(&mut p, 2000).await;
        assert!(hinweise(&p).is_empty(), "{id}: ein langsamer Start ist kein Ausfall");
        warten(&mut p, 1000).await;
        assert_eq!(hinweise(&p), [KEIN_INTERNET], "{id}");
        assert!(p.app.screen == Screen::Home && p.app.current.is_none(), "{id}: lädt nicht weiter");
        // noch einmal getippt: gleich
        p.app.popup_close();
        p.app.play_item(id, false, Screen::Home);
        laedt(&mut p);
        warten(&mut p, 100).await;
        assert_eq!(hinweise(&p), [KEIN_INTERNET], "{id}: beim zweiten Mal ohne Warten");
    }
}

/// Spielt es, oder ist das Internet da, kommt nichts dazwischen
#[tokio::test(start_paused = true)]
async fn kein_falscher_hinweis() {
    // lädt lange, das Internet ist da
    let mut p = app("netz-da", true);
    p.app.play_item("a1", false, Screen::Home);
    laedt(&mut p);
    warten(&mut p, 10_000).await;
    assert!(hinweise(&p).is_empty() && p.app.current.is_some());
    // es spielt schon, dann erst fällt das Internet aus
    let mut p = app("netz-spielt", false);
    p.app.play_item("a1", false, Screen::Home);
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, NowPlaying { status: Status::Playing, ..NowPlaying::default() }));
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, NowPlaying { status: Status::Loading, ..NowPlaying::default() }));
    warten(&mut p, 10_000).await;
    assert!(hinweise(&p).is_empty() && p.app.current.is_some(), "ein Aussetzer zählt nicht");
}

/// Ging es nicht, nennt der Hinweis den Grund: kein Internet, sonst der Satz wie bisher
#[tokio::test(start_paused = true)]
async fn fehler_nennt_den_grund() {
    for (da, satz) in [(false, KEIN_INTERNET), (true, "Das lässt sich gerade nicht abspielen.")] {
        let mut p = app(&format!("netz-fehler-{da}"), da);
        p.app.play_item("r1", false, Screen::Home);
        laedt(&mut p);
        p.app.on_event(EngineEvent::Error(EngineKind::Mpv, "erfunden".into()));
        warten(&mut p, 100).await;
        assert_eq!(hinweise(&p), [satz]);
    }
    // Spotify kommt ohne Internet gar nicht erst hoch: nicht „startet noch, gleich nochmal drücken“
    for (da, satz) in [(false, KEIN_INTERNET), (true, super::super::STARTET_NOCH)] {
        let mut p = app(&format!("netz-startet-{da}"), da);
        p.app.spotify_state = SpotifyState::Starting;
        p.app.play_item("a1", false, Screen::Home);
        warten(&mut p, 100).await;
        assert_eq!(hinweise(&p), [satz]);
    }
}

/// Eine Liste, die ohne Internet nicht kommt, führt zurück; wer schon gegangen ist, bekommt keinen Hinweis mehr
#[tokio::test(start_paused = true)]
async fn liste_ohne_internet() {
    let mut p = app("netz-liste", false);
    let item: crate::media::MediaItem = serde_json::from_value(serde_json::json!({"id":"p1","artist":"","title":"Beispiel-Podcast","category":"other","cover":"","source":{"kind":"podcast","feed":"https://podcast.example/feed"}})).unwrap();
    p.app.media.items.push(item);
    let podcast = super::super::Artist { name: "Beispiel-Podcast".into(), items: vec!["p1".into()], standalone: true };
    p.app.list_back = Screen::Home;
    p.app.list = Some(super::super::OpenList { artist: podcast, entries: Vec::new() });
    p.app.go(Screen::List);
    p.app.netz_fragen(Dann::Liste);
    warten(&mut p, 3000).await;
    assert_eq!(hinweise(&p), [KEIN_INTERNET]);
    assert!(p.app.screen == Screen::Home);
    // inzwischen zurückgegangen: kein Hinweis mehr
    p.app.popup_close();
    p.app.go(Screen::List);
    p.app.netz_fragen(Dann::Liste);
    p.app.on_command(Command::Back).await;
    warten(&mut p, 3000).await;
    assert!(hinweise(&p).is_empty());
}

/// Fünfmal getippt: fünfmal das Bild, einmal der Satz
#[tokio::test(start_paused = true)]
async fn satz_stapelt_sich_nicht() {
    let mut p = app("netz-satz", false);
    (p.app.config.speech.on, p.app.config.speech.hint) = (true, true);
    for _ in 0..5 {
        p.app.hinweis_satz(false);
    }
    assert_eq!(p.app.speech.pending, 1);
    p.app.hinweis_satz(true);
    assert_eq!(p.app.speech.pending, 2, "ein anderer Satz schon");
}

/// Der Satz liegt vorab auf der Karte, und nur wenn die Box ihn sagen soll
#[tokio::test(start_paused = true)]
async fn satz_wird_vorab_geholt() {
    let mut p = app("netz-vorab", true);
    p.app.config.speech.on = false;
    p.app.satz_vorab();
    warten(&mut p, 100).await;
    assert!(p.app.netz.satz_da.is_empty());
    (p.app.config.speech.on, p.app.config.speech.hint) = (true, true);
    p.app.satz_vorab();
    warten(&mut p, 100).await;
    assert_eq!(p.app.netz.satz_da, p.app.config.speech.hint_text());
    // ging es nicht: einmal je Start noch einmal, nicht bei jeder Meldung über den Stand
    p.app.satz_ist_da(None);
    p.app.netz.satz_da.clear();
    let spielt = |p: &mut Play| p.app.on_event(EngineEvent::Now(EngineKind::Mpv, NowPlaying { status: Status::Playing, ..NowPlaying::default() }));
    p.app.play_item("r1", false, Screen::Home);
    spielt(&mut p);
    assert!(p.app.netz.satz_kommt);
    p.app.satz_ist_da(None);
    for _ in 0..5 {
        spielt(&mut p);
    }
    assert!(!p.app.netz.satz_kommt);
    p.app.netz_egal();
    while p.inbox.internal.try_recv().is_ok() {}
    // neuer Text der Eltern: noch einmal
    p.app.config.speech.text_hint = "Ruf bitte Oma.".into();
    p.app.satz_vorab();
    warten(&mut p, 100).await;
    assert_eq!(p.app.netz.satz_da, "Ruf bitte Oma.");
}

/// Der Sender, um den es geht, zählt mit: Antwortet er, ist das Internet da
#[tokio::test(start_paused = true)]
async fn der_langsame_sender_zaehlt_mit() {
    let mut p = app("netz-ziele", true);
    p.app.play_item("r1", false, Screen::Home);
    assert_eq!(p.app.netz_ziele(), ["radio.example:443", ZIELE[0], ZIELE[1]]);
    p.app.play_item("a1", false, Screen::Home);
    assert_eq!(p.app.netz_ziele(), ZIELE);
    assert_eq!(ziel("http://sender.example:8000/live").as_deref(), Some("sender.example:8000"));
    assert_eq!((ziel("spotify:album:beispiel"), ziel("/daten/folge.mp3")), (None, None));
}

/// Die Frage selbst: Ein Ziel genügt, ein gesperrtes (0.0.0.0) zählt nicht
#[tokio::test]
async fn erreichbar_oder_nicht() {
    assert!(!erreichbar(vec!["0.0.0.0:443".into(), "127.0.0.1:443".into()], FRAGE).await);
    assert!(!erreichbar(vec!["gibt-es-nicht.invalid:443".into()], FRAGE).await);
}

/// Die erste Adresse hängt (wie bei gestörtem IPv6), die zweite antwortet: Das Internet ist da, und zwar gleich
#[cfg(target_os = "linux")]
#[tokio::test]
async fn eine_haengende_adresse_haelt_nicht_auf() {
    // (ein Anschluss, der nie annimmt: Ist seine Schlange voll, bleibt jede weitere Verbindung ohne Antwort)
    let voll = tokio::net::TcpSocket::new_v4().unwrap();
    voll.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let voll = voll.listen(0).unwrap();
    let haengt = voll.local_addr().unwrap();
    let kurz = Duration::from_millis(300);
    let mut offen = vec![];
    while let Ok(Ok(s)) = tokio::time::timeout(kurz, tokio::net::TcpStream::connect(haengt)).await {
        offen.push(s);
        assert!(offen.len() < 50, "er nimmt immer noch an");
    }
    let gut = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let beide = vec![haengt, gut.local_addr().unwrap()];
    assert!(tokio::time::timeout(kurz, tokio::net::TcpStream::connect(&beide[..])).await.is_err(), "nacheinander hinge es");
    assert_eq!(tokio::time::timeout(kurz, eine_nimmt_an(beide)).await, Ok(true));
}
