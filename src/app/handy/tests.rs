//! App und Soloist-Sitzung zusammen, mit erfundenen Meldungen von Soloist

use serde_json::{Value, json};

use crate::app::suche::tests::{Play, play};
use crate::app::*;
use crate::config::SearchConfig;
use crate::soloist::probe::Probe;

const EIGEN: &str = "spotify:playlist:Eigen1";
const FREMD: &str = "spotify:playlist:Handy1";

struct Paar {
    p: Play,
    rx: UnboundedReceiver<SpotifyCmd>,
    mpv: UnboundedReceiver<MpvCmd>,
    s: Probe,
    /// Was an Soloist ging
    gesendet: Vec<Value>,
}

fn lied(liste: &str, n: usize) -> Value {
    json!({ "source": "context", "item": { "uri": format!("spotify:track:{liste}{n}"), "decorations": { "identity": { "name": format!("{liste} {n}") }, "playback": { "duration_ms": 200_000 },
        "visual_identity": { "cover": [{ "url": format!("https://example.org/{liste}.jpg"), "size": "large" }] } } } })
}

impl Paar {
    fn neu(name: &str) -> Paar {
        let mut p = play(name, SearchConfig::default());
        let (tx, rx) = unbounded_channel();
        p.app.spotify = SpotifyHandle::from_sender(tx);
        let (tx, mpv) = unbounded_channel();
        p.app.mpv = crate::mpv::MpvHandle::from_sender(tx);
        p.app.media = serde_json::from_value(json!({ "items": [
            { "id": "p1", "artist": "", "title": "Eigene Lieder", "category": "music", "cover": "", "source": { "kind": "spotify", "uri": EIGEN } },
            { "id": "p2", "artist": "", "title": "Zweite Liste", "category": "music", "cover": "", "source": { "kind": "spotify", "uri": "spotify:playlist:Zweite" } },
            { "id": "r1", "artist": "", "title": "Radio", "category": "radio", "cover": "", "source": { "kind": "radio", "stream": "http://127.0.0.1:9/r" } }] }))
        .unwrap();
        Paar { p, rx, mpv, s: Probe::neu(), gesendet: vec![] }
    }

    /// Befehle und Ereignisse hin und her, bis nichts mehr kommt
    fn ruhe(&mut self) {
        loop {
            let mut etwas = false;
            while let Ok(c) = self.rx.try_recv() {
                self.gesendet.extend(self.s.befehl(c));
                etwas = true;
            }
            while let Some(e) = self.s.ereignis() {
                self.p.app.on_event(e);
                etwas = true;
            }
            if !etwas {
                return;
            }
        }
    }

    fn sagt(&mut self, v: Value) {
        self.gesendet.extend(self.s.meldung(&v.to_string()));
        self.ruhe();
    }

    fn vor(&mut self, ms: u64) {
        crate::player::VORGESTELLT.set(crate::player::VORGESTELLT.get() + ms);
        self.gesendet.extend(self.s.warten(0));
        self.ruhe();
    }

    /// Titel `bei` von `von` läuft in dieser Liste
    fn laeuft(&mut self, liste: &str, bei: usize, von: usize) {
        self.sagt(json!({ "type": "track_changed", "item": lied(liste, bei + 1)["item"] }));
        self.sagt(json!({ "type": "playback_changed", "status": "playing" }));
        self.schlange(liste, bei, von);
    }

    fn schlange(&mut self, liste: &str, bei: usize, von: usize) {
        let davor: Vec<Value> = (0..bei).rev().map(|n| lied(liste, n + 1)).collect();
        let danach: Vec<Value> = (bei + 1..von).take(80).map(|n| lied(liste, n + 1)).collect();
        self.sagt(json!({ "type": "queue_changed", "previous": davor, "upcoming": danach }));
    }

    fn zustand(&mut self, liste: &str, bei: usize, zufall: bool) {
        self.sagt(json!({ "type": "playback_state", "status": "playing", "volume": 100, "item": lied(liste, bei + 1)["item"], "options": { "shuffle": zufall },
            "position": { "position_ms": 60_000, "timestamp_ms": 0, "speed": 1.0 } }));
    }

    /// Die Box spielt ihre eigene Playlist, Titel 3
    fn eigene(name: &str) -> Paar {
        let mut a = Paar::neu(name);
        a.p.app.play_item("p1", false, Screen::Home);
        a.ruhe();
        a.sagt(json!({ "type": "context_changed", "context": { "uri": EIGEN } }));
        a.laeuft("Eigen", 0, 20);
        a.zustand("Eigen", 0, false);
        a.vor(60_000);
        a.laeuft("Eigen", 2, 20);
        a.zustand("Eigen", 2, false);
        (a.p.app.selbst, a.p.app.stelle_davor, a.p.app.titel.laedt) = (None, None, false);
        a.p.app.save_progress(true);
        assert_eq!(a.p.app.current.as_ref().unwrap().item, "p1");
        assert_eq!(a.p.app.state.resume["p1"].track, 2);
        a
    }

    fn handy(&mut self, uri: &str) {
        self.sagt(json!({ "type": "context_changed", "context": { "uri": uri } }));
    }

    fn snapshot(&self) -> Snapshot {
        self.p.app.publish();
        self.p.app.shared.read().unwrap().clone()
    }

    fn anzeige(&self) -> (String, String) {
        let s = self.snapshot();
        (s.album, s.track)
    }
}

#[tokio::test]
async fn andere_playlist_vom_handy_wird_gezeigt() {
    let mut a = Paar::eigene("handy-andere");
    // (erst der Titel, dann die Playlist: Die Stelle der eigenen darf nicht verloren gehen)
    a.laeuft("Handy", 7, 30);
    a.handy(FREMD);
    a.laeuft("Handy", 7, 30);
    assert_eq!(a.anzeige(), ("Vom Handy gestartet".into(), "Handy 8".into()));
    assert_eq!(a.snapshot().cover, "https://example.org/Handy.jpg");
    a.p.app.save_progress(true);
    assert_eq!(a.p.app.state.resume["p1"].track, 2, "„Weiterhören“ bleibt unberührt");
    assert_eq!(a.p.app.state.resume.len(), 1);
    assert!(a.p.app.titel.nachholen.is_none() && !a.p.app.titel.laedt, "keine Anfrage bei Spotify");
    // Die eigene Kachel startet jetzt wirklich die eigene Playlist
    a.gesendet.clear();
    a.p.app.play_item("p1", true, Screen::Home);
    a.ruhe();
    assert!(a.gesendet.iter().any(|v| v["command"] == "play" && v["uri"] == EIGEN), "{:?}", a.gesendet);
    assert_eq!(a.anzeige().0, "Eigene Lieder");
}

#[tokio::test]
async fn titel_antippen_springt_in_dem_was_laeuft() {
    let mut a = Paar::eigene("handy-tippen");
    a.handy(FREMD);
    a.laeuft("Handy", 7, 30);
    a.gesendet.clear();
    a.p.app.on_command(Command::Track(10)).await;
    a.ruhe();
    let weiter = a.gesendet.iter().filter(|v| v["command"] == "skip_next").count();
    assert_eq!(weiter, 3, "von Lied 8 zu Lied 11: {:?}", a.gesendet);
}

/// Am Handy auf Zufall gestellt: Die Liste zeigt die neue Reihenfolge, und ein Tipp trifft das gezeigte Lied
#[tokio::test]
async fn zufall_am_handy_gilt_auch_auf_der_box() {
    let mut a = Paar::eigene("handy-zufall");
    a.vor(10_000);
    a.sagt(json!({ "type": "options_changed", "options": { "shuffle": true } }));
    let e = |n: usize| lied("Eigen", n);
    a.sagt(json!({ "type": "queue_changed", "previous": [e(2), e(1)], "upcoming": [e(17), e(5), e(9), e(12)] }));
    assert!(a.p.app.shuffle);
    // (die gemischte Reihenfolge beginnt mit dem laufenden Lied: Was Soloist davor nennt, kann bloß das zuletzt Gehörte sein)
    let (liste, bei) = a.p.app.titelliste(true);
    assert_eq!((bei, &liste[..4]), (0, &["Eigen 3".to_string(), "Eigen 17".into(), "Eigen 5".into(), "Eigen 9".into()][..]));
    assert!(!a.p.app.media.item("p1").unwrap().options.shuffle, "die Einstellung der Eltern bleibt");
    a.gesendet.clear();
    a.p.app.on_command(Command::Track(2)).await;
    a.ruhe();
    assert_eq!(a.gesendet.iter().filter(|v| v["command"] == "skip_next").count(), 2);
}

/// Der Sprung landet bei einem anderen Lied, obwohl die Nummer stimmt: Dann startet die Box die Playlist selbst neu
#[tokio::test]
async fn sprung_zum_falschen_lied_faellt_auf() {
    let mut a = Paar::eigene("handy-falsch");
    a.p.app.on_command(Command::Track(5)).await;
    a.ruhe();
    a.gesendet.clear();
    // Nummer 6 ist erreicht, es läuft aber „Eigen 15“
    (2..=5).for_each(|n| a.sagt(json!({ "type": "track_changed", "item": lied("Eigen", n)["item"] })));
    a.sagt(json!({ "type": "track_changed", "item": lied("Eigen", 15)["item"] }));
    a.schlange("Eigen", 5, 20);
    a.vor(3_100);
    a.schlange("Eigen", 5, 20);
    assert!(a.gesendet.iter().any(|v| v["command"] == "play" && v["uri"] == EIGEN), "{:?}", a.gesendet);
}

/// Kommt der Name erst nach der Warteschlange, ist das kein Fehler
#[tokio::test]
async fn name_kommt_spaeter() {
    let mut a = Paar::eigene("handy-spaeter");
    a.p.app.on_command(Command::Track(5)).await;
    a.ruhe();
    a.gesendet.clear();
    (2..=5).for_each(|n| a.sagt(json!({ "type": "track_changed", "item": lied("Eigen", n)["item"] })));
    a.schlange("Eigen", 5, 20);
    a.sagt(json!({ "type": "track_changed", "item": lied("Eigen", 6)["item"] }));
    a.schlange("Eigen", 5, 20);
    assert!(!a.s.unterwegs());
    assert!(!a.gesendet.iter().any(|v| v["command"] == "play"), "{:?}", a.gesendet);
}

/// Nichts läuft auf der Box, oder ein Sender: Musik vom Handy gehört trotzdem dazu, und es spielt nur eines
#[tokio::test]
async fn aus_der_ruhe_und_statt_radio() {
    for radio in [false, true] {
        let mut a = Paar::neu(&format!("handy-ruhe-{radio}"));
        if radio {
            a.p.app.play_item("r1", false, Screen::Home);
            a.p.app.selbst = None;
            while a.mpv.try_recv().is_ok() {}
        }
        a.handy(FREMD);
        a.laeuft("Handy", 0, 30);
        assert_eq!(a.anzeige(), ("Vom Handy gestartet".into(), "Handy 1".into()));
        assert!(a.p.app.pt_playing().active, "die Spielzeit zählt");
        assert_eq!(a.p.app.screen, Screen::Player);
        assert_eq!(matches!(a.mpv.try_recv(), Ok(MpvCmd::Stop)), radio);
        // Anhalten geht, und eine späte Meldung holt es nicht zurück
        a.gesendet.clear();
        a.p.app.stop_remote();
        a.ruhe();
        assert_eq!(a.gesendet.iter().filter(|v| v["command"] == "pause").count(), 1);
        a.sagt(json!({ "type": "playback_changed", "status": "playing" }));
        assert!(a.p.app.current.is_none());
        // am Handy weiter
        a.sagt(json!({ "type": "playback_changed", "status": "paused" }));
        a.p.app.selbst = None;
        a.sagt(json!({ "type": "playback_changed", "status": "playing" }));
        assert_eq!(a.anzeige().0, "Vom Handy gestartet");
    }
}

/// Was die Box schon kennt, zeigt sie mit ihrem Namen
#[tokio::test]
async fn eintrag_der_box_vom_handy() {
    let mut a = Paar::eigene("handy-eintrag");
    a.handy("spotify:user:erfunden:playlist:Zweite");
    a.laeuft("Zwei", 0, 12);
    assert_eq!(a.anzeige(), ("Zweite Liste".into(), "Zwei 1".into()));
    assert_eq!(a.p.app.state.resume["p1"].track, 2);
}

/// Ruhezeit: Auch vom Handy beginnt nichts Neues
#[tokio::test]
async fn spielzeit_gilt_auch_fuer_das_handy() {
    let mut a = Paar::neu("handy-spielzeit");
    a.p.app.playtime.block_for(chrono::Local::now().timestamp(), 60);
    assert!(a.p.app.playtime_refuses());
    a.handy(FREMD);
    a.laeuft("Handy", 0, 30);
    assert!(a.p.app.current.is_none());
    assert!(a.gesendet.iter().any(|v| v["command"] == "pause"));
}

/// Nach dem Ende spielt Spotify von selbst Ähnliches: Das hat niemand am Handy gestartet. Auch Unlesbares ändert nichts
#[tokio::test]
async fn von_selbst_weiter_ist_nicht_das_handy() {
    for v in [json!({ "uri": "spotify:station:playlist:Eigen1" }), json!(null), json!({}), json!(7), json!({ "uri": "seltsam" })] {
        let mut a = Paar::eigene("handy-selbst");
        a.sagt(json!({ "type": "context_changed", "context": v }));
        a.sagt(json!({ "type": "playback_changed", "status": "playing" }));
        assert_eq!(a.anzeige().0, "Eigene Lieder");
    }
}

/// Eine Folge startet die Box unter ihrer Adresse; nennt Soloist dafür die Sendung, ist das kein Handy
#[tokio::test]
async fn eigene_folge_mit_anderem_zusammenhang() {
    let mut a = Paar::neu("handy-folge");
    let e = Episode { id: "f1".into(), title: "Folge 1".into(), url: "spotify:episode:f1".into(), ..Default::default() };
    a.p.app.play_episode("p1", e, "Erfundene Sendung".into(), Screen::Home);
    a.ruhe();
    a.p.app.selbst = None;
    a.handy("spotify:show:s1");
    a.sagt(json!({ "type": "track_changed", "item": lied("Folge", 1)["item"] }));
    a.sagt(json!({ "type": "playback_changed", "status": "playing" }));
    a.vor(30_000);
    a.handy("spotify:show:s1");
    assert_eq!(a.anzeige().0, "Erfundene Sendung");
}

/// Fremde Playlist mit 143 Liedern: Soloist nennt 80 voraus. Die Liste ist so lang wie die Zahl, und nach einem
/// Neustart der Playlist sind die Namen noch da
#[tokio::test]
async fn lange_fremde_playlist() {
    let mut a = Paar::neu("handy-lang");
    a.p.app.play_item("p1", false, Screen::Home);
    a.ruhe();
    a.p.app.titel.laedt = false;
    a.p.app.titel.unklar = true;
    a.p.app.titel.gesamt = Some(143);
    a.laeuft("Eigen", 0, 143);
    a.zustand("Eigen", 0, false);
    a.vor(3_000);
    a.schlange("Eigen", 0, 143);
    let (liste, _) = a.p.app.titelliste(true);
    assert_eq!(liste.len(), 143, "1 von 143, aber nur {} zum Blättern", liste.len());
    assert_eq!(liste[80], "Eigen 81");
    assert!(!liste[100].starts_with("Titel "), "{}", liste[100]);
    // Sprung kommt nicht an, die Playlist startet neu, Soloist kennt erst vier
    let stand = NowPlaying { status: Status::Playing, title: "Eigen 15".into(), track_index: Some(14), tracks: (1..=4).map(|n| format!("Eigen {n}")).collect(), ..NowPlaying::default() };
    a.p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand));
    let (liste, bei) = a.p.app.titelliste(true);
    assert_eq!((liste.len(), bei, liste[13].as_str(), liste[77].as_str()), (143, 14, "Eigen 14", "Eigen 78"));
}

/// Langsames Netz: Was Soloist spät oder in anderer Schreibweise nennt, bleibt der eigene Start der Box
#[tokio::test]
async fn eigener_start_ist_nie_vom_handy() {
    let zuerst: [(&str, &[&str]); 5] = [
        ("dieselbe Adresse", &[EIGEN]),
        ("mit dem Namen des Kontos", &["spotify:user:jemand:playlist:Eigen1"]),
        ("eine ganz andere Adresse", &["spotify:album:Ersatz"]),
        ("erst noch die alte", &["spotify:playlist:Vorher", EIGEN]),
        ("von selbst Gespieltes", &["spotify:station:playlist:Eigen1"]),
    ];
    for (nr, (was, adressen)) in zuerst.iter().enumerate() {
        for neu_geladen in [false, true] {
            let mut a = Paar::neu(&format!("handy-spaet{nr}{neu_geladen}"));
            a.p.app.play_item("p1", false, Screen::Home);
            if neu_geladen {
                // (Soloist antwortete nicht, die Box hat ihn neu gestartet und holt den Wunsch nach)
                a.ruhe();
                a.s = Probe::neu();
                a.gesendet.extend(a.s.befehl(SpotifyCmd::Play { uri: EIGEN.into(), track: 0, position_ms: 0, shuffle: false }));
            }
            a.ruhe();
            // (die App rechnet mit der echten Uhr: Auch dort ist der Tipp schon lange her)
            a.p.app.selbst = None;
            a.vor(7_000);
            a.laeuft("Eigen", 0, 20);
            a.zustand("Eigen", 0, false);
            a.vor(9_000);
            for adresse in *adressen {
                a.handy(adresse);
                a.zustand("Eigen", 0, false);
                a.vor(8_000);
            }
            a.laeuft("Eigen", 2, 20);
            a.p.app.save_progress(true);
            assert_eq!(a.p.app.current.as_ref().unwrap().item, "p1", "{was}, neu geladen {neu_geladen}");
            assert_eq!(a.p.app.state.resume.get("p1").map(|r| r.track), Some(2), "{was}: Weiterhören merkt es sich");
            // Danach gilt das Handy trotzdem
            a.p.app.titel.laedt = false;
            a.laeuft("Handy", 7, 30);
            if *was == "von selbst Gespieltes" {
                // (Soloist hat den eigenen Start nie genannt: Dann gilt die erste Adresse noch als der eigene, erst die nächste nicht)
                a.handy("spotify:playlist:Handy0");
                assert_eq!(a.anzeige().0, "Eigene Lieder");
                a.vor(8_000);
            }
            a.handy(FREMD);
            a.laeuft("Handy", 7, 30);
            assert_eq!(a.anzeige().0, "Vom Handy gestartet", "{was}, neu geladen {neu_geladen}");
        }
    }
}

/// Das Kind ordnet gerade Cover, da startet jemand am Handy etwas: Das Wackeln ist zu Ende, und „Zurück“ im Player geht
/// beim ersten Tipp
#[tokio::test]
async fn wackeln_endet_wenn_das_handy_startet() {
    let mut b = Paar::eigene("handy-wackeln");
    b.p.app.go(Screen::Home);
    b.p.app.config.search.sort_start = true;
    b.p.app.build_home();
    b.p.app.on_command(Command::SortStart(0)).await;
    assert!(b.p.app.search.sorting && b.p.app.screen == Screen::Home);
    b.handy(FREMD);
    b.laeuft("Handy", 7, 30);
    assert_eq!(b.p.app.screen, Screen::Player);
    assert!(!b.p.app.search.sorting);
    b.p.app.on_command(Command::Back).await;
    assert_eq!(b.p.app.screen, Screen::Home);
}

/// Ohne Internet, App und Soloist zusammen: Nach dem Hinweis bestellt die Box nichts mehr nach. Kommt das Internet und der
/// alte Start doch noch an, hält sie ihn an; tippt das Kind dann selbst, spielt es
#[tokio::test(start_paused = true)]
async fn nach_dem_hinweis_spielt_nichts_von_selbst() {
    netz::INTERNET.set(Some(false));
    let mut a = Paar::neu("handy-ohne-netz");
    let play = |a: &Paar| a.gesendet.iter().filter(|v| v["command"] == "play").count();
    a.p.app.screen = Screen::Home;
    a.p.app.play_item("p1", false, Screen::Home);
    a.ruhe();
    assert_eq!(play(&a), 1);
    let ende = tokio::time::Instant::now() + Duration::from_secs(5);
    while let Ok(Some(m)) = tokio::time::timeout_at(ende, a.p.inbox.internal.recv()).await {
        if !matches!(m, Internal::Search(_)) {
            a.p.app.on_internal(m);
        }
    }
    assert_eq!(*a.p.app.popups.lock().unwrap(), [netz::KEIN_INTERNET]);
    a.ruhe();
    a.gesendet.clear();
    for _ in 0..40 {
        a.vor(1_000);
    }
    assert_eq!(play(&a), 0, "{:?}", a.gesendet);
    netz::INTERNET.set(Some(true));
    a.p.app.selbst = None;
    a.gesendet.clear();
    a.laeuft("Eigen", 0, 20);
    assert!(a.gesendet.iter().any(|v| v["command"] == "pause"), "{:?}", a.gesendet);
    assert!(a.p.app.current.is_none() && a.p.app.screen == Screen::Home, "am Display ändert sich nichts");
    a.gesendet.clear();
    a.p.app.play_item("p1", false, Screen::Home);
    a.ruhe();
    a.laeuft("Eigen", 0, 20);
    a.handy(EIGEN);
    a.zustand("Eigen", 0, false);
    assert!(play(&a) == 1 && !a.gesendet.iter().any(|v| v["command"] == "pause"), "{:?}", a.gesendet);
    assert_eq!(a.p.app.now.status, Status::Playing);
    let laut = a.gesendet.iter().rev().find(|v| v["command"] == "set_volume").map(|v| v["volume"].clone());
    assert_eq!(laut, Some(json!(100)), "nicht stumm zurückgelassen");
}
