//! Nach jedem stummen Vorspulen ist der Ton wieder an, wo es auch abbricht (28.12.2026: Nach einem Sprung in einer langen
//! Playlist blieb alles still, bis jemand in der Spotify-App lauter stellte)

use super::*;
use crate::player::VORGESTELLT;

/// Ein Soloist, der nur seine Lautstärke kennt. `verliert`: So viele „lauter“ kommen nicht an
struct Regler {
    s: Session,
    _rx: UnboundedReceiver<EngineEvent>,
    laut: u64,
    spielt: bool,
    verliert: u8,
    /// Er sagt nicht, ob er mischt / die Verbindung ist weg: Nichts kommt an, in keiner Richtung
    schweigt: bool,
    getrennt: bool,
}

impl Regler {
    fn neu(verliert: u8) -> Regler {
        diagnose::NICHT_MITSCHREIBEN.set(true);
        let (tx, rx) = unbounded_channel();
        let mut r = Regler { s: Session::new(tx), _rx: rx, laut: 80, spielt: false, verliert, schweigt: false, getrennt: false };
        r.meldung(json!({ "type": "auth_state", "logged_in": true, "is_active": false, "device_name": "Test" }));
        r.befehl(play("anfang", 0, 0));
        r.wechsel();
        r.meldung(schlange(0, 143));
        r.vergeht(20);
        assert!((r.laut, r.s.stumm()) == (80, false), "am Anfang ist er zu hören");
        r
    }

    fn stand(&self) -> Value {
        json!({ "type": "playback_state", "status": if self.spielt { "playing" } else { "paused" }, "volume": self.laut,
            "options": { "shuffle": self.s.shuffle }, "position": { "position_ms": 50_000, "timestamp_ms": 0, "speed": f64::from(u8::from(self.spielt)) } })
    }

    fn meldung(&mut self, v: Value) {
        if self.getrennt {
            return;
        }
        let out = self.s.on_message(&v.to_string());
        self.ausfuehren(out);
    }

    fn befehl(&mut self, c: SpotifyCmd) {
        let out = self.s.befehl(c);
        self.ausfuehren(out);
    }

    fn ausfuehren(&mut self, out: Vec<Value>) {
        for v in out {
            if self.getrennt {
                continue;
            }
            match v["command"].as_str().unwrap() {
                "set_volume" => {
                    let neu = v["volume"].as_u64().unwrap();
                    if neu > 0 && self.verliert > 0 {
                        self.verliert -= 1;
                        continue;
                    }
                    self.laut = neu;
                    self.meldung(json!({ "type": "volume_changed", "volume": neu }));
                }
                "play" => self.spielt = true,
                "pause" => self.spielt = false,
                "get_state" if !self.schweigt => self.meldung(self.stand()),
                _ => {}
            }
        }
    }

    /// Die Verbindung reißt ab, solange `tun` läuft, und ist dann wieder da. Soloist selbst läuft weiter
    fn abriss(&mut self, tun: fn(&mut Regler)) {
        self.getrennt = true;
        tun(self);
        VORGESTELLT.set(VORGESTELLT.get() + 1_000);
        self.getrennt = false;
        self.s.getrennt(vec![]);
    }

    /// Hat die Box angehalten, weil das angetippte Lied nicht kam, tippt das Kind auf „Abspielen“
    fn weiter_nach_absage(&mut self) {
        if self.s.now.status == Status::Paused && self.s.pause != Pause::Nein {
            self.befehl(SpotifyCmd::Resume);
            self.meldung(json!({ "type": "playback_changed", "status": "playing" }));
            self.vergeht(30);
        }
    }

    fn wechsel(&mut self) {
        self.meldung(json!({ "type": "track_changed", "item": { "decorations": { "identity": { "name": "Lied" } } } }));
        self.meldung(json!({ "type": "playback_changed", "status": "playing" }));
    }

    fn vergeht(&mut self, sekunden: u32) {
        for _ in 0..sekunden {
            VORGESTELLT.set(VORGESTELLT.get() + 1_000);
            if self.s.needs_tick() {
                let out = self.s.on_tick();
                self.ausfuehren(out);
            }
            // (wie im Betrieb: neu gestartet, mit voller Lautstärke)
            if self.s.neustart.take().is_some() {
                *self = Regler::neu(0);
            }
        }
    }
}

fn play(name: &str, track: u32, position_ms: u64) -> SpotifyCmd {
    SpotifyCmd::Play { uri: format!("spotify:playlist:{name}"), track, position_ms, shuffle: false }
}

fn schlange(bei: usize, alle: usize) -> Value {
    let e = |n: usize| json!({ "source": "context", "item": { "decorations": { "identity": { "name": format!("Titel {n}") } } } });
    json!({ "type": "queue_changed", "previous": (0..bei).rev().map(e).collect::<Vec<_>>(), "upcoming": (bei + 1..alle).take(80).map(e).collect::<Vec<_>>() })
}

/// Jeder Weg ins stumme Vorspulen, an jeder Stelle abgebrochen, auf jede Art
#[test]
fn kein_abbruch_laesst_die_box_stumm() {
    type Tun = fn(&mut Regler);
    let hinein: [(&str, Tun); 7] = [
        ("Sprung zu Lied 78", |r| r.befehl(SpotifyCmd::Track(77))),
        ("Weiterhören", |r| r.befehl(play("anfang", 5, 42_000))),
        ("Titel in Album-Reihenfolge", |r| r.befehl(SpotifyCmd::AlbumTitel(5))),
        ("andere Reihenfolge", |r| {
            r.s.mischt = Some(true);
            r.befehl(play("neu", 0, 0));
        }),
        ("Sprung zurück", |r| {
            r.meldung(schlange(20, 143));
            r.befehl(SpotifyCmd::Track(3));
        }),
        ("Listenanfang, er sagt nicht, ob er mischt", |r| {
            (r.s.mischt, r.schweigt) = (None, true);
            r.befehl(play("neu", 0, 0));
        }),
        ("Weiterhören, er sagt nicht, ob er mischt", |r| {
            (r.s.mischt, r.schweigt) = (None, true);
            r.befehl(play("neu", 2, 9_000));
        }),
    ];
    let abbruch: [(&str, Tun); 16] = [
        ("nichts kommt mehr", |_| {}),
        ("falscher Titel", |r| r.meldung(schlange(40, 143))),
        ("Spotify meldet einen Fehler", |r| r.meldung(json!({ "type": "error", "message": "skip failed" }))),
        ("abgemeldet", |r| r.meldung(json!({ "type": "error", "message": "authentication failed" }))),
        ("abgemeldet und wieder da", |r| {
            r.meldung(json!({ "type": "auth_state", "logged_in": false }));
            r.vergeht(30);
            r.meldung(json!({ "type": "auth_state", "logged_in": true }));
        }),
        ("anderes Gerät", |r| r.meldung(json!({ "type": "device_changed", "is_active": false }))),
        ("am Ende der Liste", |r| r.meldung(json!({ "type": "playback_changed", "status": "stopped" }))),
        ("angehalten und weiter", |r| {
            r.befehl(SpotifyCmd::Pause);
            r.vergeht(1);
            r.befehl(SpotifyCmd::Resume);
        }),
        ("weiter gedrückt", |r| r.befehl(SpotifyCmd::Next)),
        ("zurück gedrückt", |r| r.befehl(SpotifyCmd::Prev)),
        ("Zufall an", |r| r.befehl(SpotifyCmd::Shuffle(true))),
        ("noch ein Titel", |r| r.befehl(SpotifyCmd::Track(9))),
        ("anderes angetippt", |r| r.befehl(play("anderes", 0, 0))),
        ("Verbindung weg", |r| r.abriss(|r| (0..4).for_each(|_| r.wechsel()))),
        ("Soloist neu gestartet", |r| {
            let wunsch = r.s.weiter();
            *r = Regler::neu(r.verliert);
            wunsch.into_iter().for_each(|w| r.befehl(w));
        }),
        ("Ansage dazwischen", |r| {
            r.befehl(SpotifyCmd::Duck(true));
            r.vergeht(1);
            r.befehl(SpotifyCmd::Duck(false));
        }),
    ];
    let mut stumm = Vec::new();
    for (weg, hin) in &hinein {
        for (art, ab) in &abbruch {
            // (so viele Titelwechsel kommen noch, bevor es abbricht)
            for wechsel in [0, 1, 3] {
                for verliert in [0, 1, 2] {
                    let mut r = Regler::neu(0);
                    r.verliert = verliert;
                    hin(&mut r);
                    (0..wechsel).for_each(|_| r.wechsel());
                    ab(&mut r);
                    r.vergeht(60);
                    let noch_stumm = r.s.stumm();
                    r.weiter_nach_absage();
                    // (abgemeldet spielt nichts. Es zählt, dass nach der nächsten Anmeldung alles zu hören ist)
                    if !r.s.logged_in {
                        r.meldung(json!({ "type": "auth_state", "logged_in": true }));
                        r.befehl(play("danach", 0, 0));
                        r.wechsel();
                        r.vergeht(30);
                    }
                    // (es spielt nichts: das Handy hat übernommen, die Liste ist zu Ende. „Lauter“ träfe jetzt vielleicht das Handy.
                    // Es zählt, dass es beim Weiterspielen zu hören ist, auch wenn das Handy es zurückgibt)
                    match r.s.now.status {
                        Status::Playing => {}
                        Status::Paused => {
                            r.spielt = true;
                            r.meldung(json!({ "type": "playback_changed", "status": "playing" }));
                            r.vergeht(30);
                        }
                        _ => {
                            r.befehl(play("danach", 0, 0));
                            r.wechsel();
                            r.vergeht(30);
                        }
                    }
                    if noch_stumm || r.laut == 0 || r.s.stumm() {
                        stumm.push(format!("{weg}, {art} nach {wechsel} Wechseln, {verliert} verloren"));
                    }
                }
            }
        }
    }
    assert!(stumm.is_empty(), "{} Fälle bleiben stumm:\n{}", stumm.len(), stumm.join("\n"));
}

/// Eine späte Meldung „0“ galt als Wunsch aus der Spotify-App: Früher blieb danach jedes Album still, das von vorn begann
#[test]
fn jedes_abspielen_stellt_die_lautstaerke() {
    let mut r = Regler::neu(0);
    r.laut = 0;
    r.meldung(json!({ "type": "volume_changed", "volume": 0 }));
    r.befehl(play("naechstes", 0, 0));
    assert_eq!(r.laut, 80, "wie vorher eingestellt");
    // Was jemand in der Spotify-App leiser gestellt hat, bleibt
    r.laut = 40;
    r.meldung(json!({ "type": "volume_changed", "volume": 40 }));
    r.befehl(play("noch eins", 0, 0));
    assert_eq!(r.laut, 40);
}

/// Meldet Soloist beim Spielen Lautstärke 0, stellt die Box sie zurück, aber nicht mitten im gewollten Vorspulen
#[test]
fn spielt_mit_lautstaerke_null() {
    let mut r = Regler::neu(0);
    r.laut = 0;
    r.meldung(r.stand());
    assert_eq!(r.laut, 0, "nicht sofort: Es kann eine alte Meldung sein");
    r.vergeht(4);
    assert!(r.laut > 0);
    r.befehl(SpotifyCmd::Track(77));
    r.vergeht(2);
    assert_eq!(r.laut, 0, "unterwegs bleibt es still");
}

/// Listenanfang, Weiterhören und Sprung, in jeder Reihenfolge und unterschiedlich schnell hintereinander: Danach gilt wieder die
/// Lautstärke von vorher. Eine 0 merkt sich die Box nie, auch nicht, wenn die Meldung darüber erst später kommt
#[test]
fn von_einem_stummen_weg_in_den_naechsten() {
    type Tun = fn(&mut Regler);
    let wege: [(&str, Tun); 5] = [
        ("Listenanfang", |r| r.befehl(play("eins", 0, 0))),
        ("Weiterhören", |r| r.befehl(play("zwei", 4, 7_000))),
        ("Sprung", |r| r.befehl(SpotifyCmd::Track(9))),
        ("Album-Reihenfolge", |r| r.befehl(SpotifyCmd::AlbumTitel(3))),
        ("Ansage", |r| r.befehl(SpotifyCmd::Duck(true))),
    ];
    let mut falsch = Vec::new();
    for (a, erst) in &wege {
        for (b, dann) in &wege {
            for (c, zuletzt) in &wege {
                for pause in [0, 1, 4, 20] {
                    for schweigt in [false, true] {
                        for spaet in [false, true] {
                            let mut r = Regler::neu(0);
                            (r.s.mischt, r.schweigt) = (None, schweigt);
                            for tun in [erst, dann, zuletzt] {
                                tun(&mut r);
                                r.wechsel();
                                r.vergeht(pause);
                                let gemerkt = [r.s.resume.as_ref().map(|x| x.restore_volume), r.s.sprung.as_ref().map(|x| x.restore_volume), r.s.anfang.as_ref().and_then(|x| x.stumm), r.s.duck_from];
                                assert!(!gemerkt.contains(&Some(0)), "{a}, {b}, {c}: {gemerkt:?}");
                            }
                            r.vergeht(30);
                            r.befehl(SpotifyCmd::Duck(false));
                            if spaet {
                                r.vergeht(6);
                                r.meldung(json!({ "type": "volume_changed", "volume": 0 }));
                                r.laut = 0;
                            }
                            r.vergeht(30);
                            r.weiter_nach_absage();
                            if r.laut != 80 || r.s.stumm() {
                                falsch.push(format!("{a}, {b}, {c}, je {pause} s, schweigt {schweigt}, spät {spaet}: {}", r.laut));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(falsch.is_empty(), "{} Fälle:\n{}", falsch.len(), falsch[..falsch.len().min(12)].join("\n"));
}

/// Beim Abriss ging „lauter“ verloren, und keine Meldung sagt es: Danach fragt die Box nach
#[test]
fn nach_dem_abriss_fragt_sie_nach() {
    let mut r = Regler::neu(0);
    r.vergeht(10);
    r.laut = 0;
    r.abriss(|_| {});
    r.vergeht(8);
    assert_eq!(r.laut, 80);
}

/// Soloist-Fehler 23: Kurz nach dem ersten „spielt“ übernimmt er die 100 % seines neuen Streams und meldet sie. Das stumme
/// Vorspulen bleibt trotzdem still, und danach ist es wieder so laut wie vorher
#[test]
fn neuer_stream_meldet_100_mitten_im_vorspulen() {
    type Tun = fn(&mut Regler);
    let wege: [(&str, Tun); 3] = [
        ("Weiterhören", |r| r.befehl(play("neu", 3, 42_000))),
        ("Sprung", |r| r.befehl(SpotifyCmd::Track(3))),
        ("Listenanfang", |r| {
            (r.s.mischt, r.schweigt) = (None, true);
            r.befehl(play("neu", 0, 0));
        }),
    ];
    for (weg, hin) in wege {
        // (mehrmals: Vielleicht macht er das bei jedem Lied)
        for mal in [1, 2, 20] {
            let mut r = Regler::neu(0);
            hin(&mut r);
            assert_eq!(r.laut, 0, "{weg}");
            r.meldung(json!({ "type": "playback_changed", "status": "playing" }));
            for n in 0..mal {
                r.laut = 100;
                r.meldung(json!({ "type": "volume_changed", "volume": 100 }));
                assert!(n >= 3 || !r.s.stumm() || r.laut == 0, "{weg}: beim Vorspulen zu hören");
            }
            (0..4).for_each(|_| r.wechsel());
            r.meldung(schlange(3, 143));
            r.vergeht(30);
            assert_eq!((r.laut, r.s.stumm()), (80, false), "{weg}, {mal}-mal");
        }
    }
}

/// Soloist-Fehler 46: Nach skip_next kommt nichts mehr, er sagt aber weiter „spielt“ oder „lädt“. Der Ton kommt trotzdem
/// wieder, nach 16 s (Weiterhören) oder 30 s (Sprung: erst der Sprung, dann noch einmal von vorn, höchstens `TIPP_MAX_MS`)
/// (30 statt früher 22 s: Beim zweiten Mal sucht die Box das angetippte Lied und nicht bloß irgendeins, das kostet Nachfragen. Nur im
/// Störfall, wenn Soloist hängt; sonst endet die Stille mit der Ankunft)
#[test]
fn haengt_nach_skip_next() {
    for status in ["playing", "buffering"] {
        for weg in [play("neu", 5, 42_000), play("neu", 5, 0), SpotifyCmd::Track(77)] {
            for wechsel in [0, 1, 3] {
                let mut r = Regler::neu(0);
                r.befehl(weg.clone());
                for _ in 0..wechsel {
                    r.wechsel();
                }
                r.meldung(json!({ "type": "playback_changed", "status": status }));
                let mut nach = 0;
                while r.s.stumm() && nach < 60 {
                    r.vergeht(1);
                    nach += 1;
                }
                assert!(!r.s.stumm() && r.laut == 80 && nach <= 30, "{status}, {weg:?}, {wechsel}: {nach} s, {}", r.laut);
            }
        }
    }
}

fn laut_befehle(out: &[Value]) -> Vec<&str> {
    out.iter().filter_map(|v| v["command"].as_str()).collect()
}

/// „play“ ist unterwegs, Spotify antwortet nicht, und jemand drückt Pause oder wählt etwas anderes: Der Start ist zurückgenommen.
/// Die Box schickt ihn nicht noch einmal, startet deshalb nichts neu, und kommt er doch noch an, hält sie ihn an
#[test]
fn pause_nimmt_einen_offenen_start_zurueck() {
    for (was, start) in [("von vorn", play("neu", 0, 0)), ("Weiterhören", play("neu", 4, 42_000))] {
        for nach in [0, 3, 12] {
            let mut r = Regler::neu(0);
            r.schweigt = true;
            r.befehl(start.clone());
            r.vergeht(nach);
            let out = r.s.on_command(SpotifyCmd::Pause);
            assert_eq!(laut_befehle(&out).first(), Some(&"pause"), "{was}: als Erstes anhalten");
            r.ausfuehren(out);
            let mut danach = Vec::new();
            for _ in 0..40 {
                VORGESTELLT.set(VORGESTELLT.get() + 1_000);
                danach.extend(r.s.on_tick());
            }
            assert!(!laut_befehle(&danach).iter().any(|c| ["play", "skip_next"].contains(c)), "{was}, Pause nach {nach} s: {danach:?}");
            assert!(r.s.neustart.is_none() && r.s.weiter().is_none(), "{was}: auch kein Neustart, der ihn nachholt");
            assert!(!r.s.stumm() && r.laut == 80, "{was}: nicht stumm zurückgelassen");
            // Kommt er doch noch an: anhalten, und es war niemand am Handy
            let mut spaet = r.s.on_message(&json!({ "type": "track_changed", "item": { "decorations": { "identity": { "name": "Lied" } } } }).to_string());
            spaet.extend(r.s.on_message(&json!({ "type": "playback_changed", "status": "playing" }).to_string()));
            assert!(laut_befehle(&spaet).contains(&"pause") && !laut_befehle(&spaet).contains(&"skip_next"), "{was}, Pause nach {nach} s: {spaet:?}");
            r.s.on_message(&r.stand().to_string());
            assert!(r.s.now.fremd.is_none());
            // Danach darf das Handy wieder
            r.meldung(json!({ "type": "playback_changed", "status": "paused" }));
            let out = r.s.on_message(&json!({ "type": "playback_changed", "status": "playing" }).to_string());
            assert!(!laut_befehle(&out).contains(&"pause") && r.s.now.fremd.is_some(), "{was}: beim zweiten Mal war es das Handy");
        }
    }
}

/// Pause gedrückt, und bevor Soloist es bestätigt, stürzt er ab: Danach spielt nichts von selbst weiter
#[test]
fn absturz_gleich_nach_der_pause() {
    let mut r = Regler::neu(0);
    assert!(r.s.weiter().is_some());
    r.befehl(SpotifyCmd::Pause);
    assert!(r.s.weiter().is_none());
    r.befehl(SpotifyCmd::Resume);
    assert!(r.s.weiter().is_some());
}

/// Nach der Pause wieder „Weiter“ (oder die Ansage ist zu Ende): Der zurückgenommene Start kommt von vorn, mit seiner Stelle
#[test]
fn weiter_holt_den_zurueckgenommenen_start_nach() {
    for wechsel in [0, 2] {
        let mut r = Regler::neu(0);
        r.befehl(play("neu", 4, 42_000));
        (0..wechsel).for_each(|_| r.wechsel());
        r.befehl(SpotifyCmd::Pause);
        assert_eq!(r.s.now.status, Status::Paused);
        // (Soloist nennt noch, wo das Vorspulen gerade war: Gezeigt und gemerkt wird der gewählte Titel)
        while r._rx.try_recv().is_ok() {}
        r.meldung(schlange(wechsel, 20));
        r.meldung(r.stand());
        while let Ok(e) = r._rx.try_recv() {
            let EngineEvent::Now(_, now) = e else { continue };
            assert_eq!((now.status, now.track_index, now.position_ms), (Status::Paused, Some(4), 42_000));
        }
        r.vergeht(5);
        let out = r.s.on_command(SpotifyCmd::Resume);
        let ziel = out.iter().find(|v| v["command"] == "play").unwrap();
        assert_eq!(ziel["uri"], "spotify:playlist:neu");
        assert_eq!(r.s.resume.as_ref().map(|x| (x.ziel, x.skips_left, x.position_ms)), Some((4, 4, 42_000)), "nach {wechsel} Wechseln");
    }
}

/// Noch nicht angemeldet: Auch der Wunsch aus dem Lauf davor ist mit „Pause“ vom Tisch
#[test]
fn pause_vor_der_anmeldung() {
    let (tx, _rx) = unbounded_channel();
    let mut s = Session::new(tx);
    s.nachholen = Some(play("neu", 0, 0));
    s.on_command(SpotifyCmd::Pause);
    let out = s.on_message(&json!({ "type": "auth_state", "logged_in": true }).to_string());
    assert!(!laut_befehle(&out).contains(&"play"), "{out:?}");
}

/// Wie weit und wie lange wurde vorgespult? Nur Klassen und Millisekunden, und nur, was jemand ausgelöst hat
#[test]
fn spruenge_werden_gezaehlt() {
    use {SprungWeg::*, SprungWeite::*};
    let sprung = |weg, weite, ms| D::SoloistSprung { weg, weite, ms, neustart: false };
    // Tipp in der Titelliste, bis Soloist dort ist
    for (n, weite) in [(9, Nah), (10, Mittel), (29, Mittel), (30, Weit), (77, Weit)] {
        let mut r = Regler::neu(0);
        assert!(r.s.gemessen.is_empty(), "von vorn ist kein Sprung");
        r.befehl(SpotifyCmd::Track(n));
        assert!(r.s.gemessen.is_empty(), "noch still");
        VORGESTELLT.set(VORGESTELLT.get() + 2_500);
        for n in 1..=n {
            r.meldung(json!({ "type": "track_changed", "item": { "decorations": { "identity": { "name": format!("Titel {n}") } } } }));
        }
        r.meldung(schlange(n as usize, 143));
        r.vergeht(5);
        let [D::SoloistSprung { weg: Tipp, weite: w, ms, neustart: false }] = r.s.gemessen[..] else { panic!("{:?}", r.s.gemessen) };
        assert!(w == weite && (2_500..2_900).contains(&ms), "{n}: {w:?}, {ms} ms");
    }
    // Er kam nicht an, die Playlist begann neu
    let mut r = Regler::neu(0);
    r.befehl(SpotifyCmd::Track(77));
    r.vergeht(20);
    (0..77).for_each(|_| r.wechsel());
    r.meldung(json!({ "type": "track_changed", "item": { "decorations": { "identity": { "name": "Titel 77" } } } }));
    r.vergeht(3);
    r.meldung(schlange(77, 143));
    r.vergeht(5);
    assert!(matches!(r.s.gemessen[..], [D::SoloistSprung { weite: Weit, neustart: true, .. }]), "{:?}", r.s.gemessen);
    // Weiterhören, Titel für Titel
    let mut r = Regler::neu(0);
    r.befehl(play("neu", 12, 42_000));
    for _ in 0..13 {
        VORGESTELLT.set(VORGESTELLT.get() + 200);
        r.wechsel();
    }
    r.vergeht(5);
    assert!(matches!(r.s.gemessen[..], [D::SoloistSprung { weg: Weiterhoeren, weite: Mittel, ms: 2_600..3_000, neustart: false }]), "{:?}", r.s.gemessen);
    // Nur an eine Stelle im ersten Titel, denselben Titel noch einmal, angehalten, etwas anderes gewählt: nichts
    for tun in [vec![play("neu", 0, 42_000)], vec![SpotifyCmd::Track(0)], vec![SpotifyCmd::Track(40), SpotifyCmd::Pause], vec![play("neu", 5, 0), play("anderes", 0, 0)]] {
        let mut r = Regler::neu(0);
        tun.iter().cloned().for_each(|c| r.befehl(c));
        (0..3).for_each(|_| r.wechsel());
        r.vergeht(60);
        assert!(r.s.gemessen.is_empty(), "{tun:?}: {:?}", r.s.gemessen);
    }
    // Ihre eigenen Neustarts zählt die Box nicht
    let mut r = Regler::neu(0);
    r.meldung(schlange(20, 143));
    let out = r.s.neu_laden();
    r.ausfuehren(out);
    (0..21).for_each(|_| r.wechsel());
    r.vergeht(5);
    assert!(r.s.gemessen.is_empty(), "{:?}", r.s.gemessen);
    let text = serde_json::to_string(&sprung(Tipp, Weit, 3_210)).unwrap();
    assert!(text.contains("SOLOIST_SPRUNG") && text.contains("WEIT") && text.contains("3210"), "{text}");
}

/// Soloist kommt nie beim gewählten Lied an, meldet aber ohne Ende neue Titel: Das Laden hört trotzdem auf, und der Ton ist wieder an
#[test]
fn sprung_hat_immer_ein_ende() {
    // (alle so viele Sekunden ein neuer Titel)
    for alle in [1, 2, 5, 11] {
        for ziel in [3, 77, 142] {
            // (die Warteschlange bleibt stehen, läuft im Kreis oder nennt das Ziel, aber es läuft ein anderes Lied)
            for wie in ["steht", "kreis", "falsches Lied"] {
                let mut r = Regler::neu(0);
                r.befehl(SpotifyCmd::Track(ziel));
                let mut nach = 0;
                while (r.s.sprung.is_some() || r.s.resume.is_some() || r.s.stumm()) && nach < 7_200 {
                    r.vergeht(1);
                    nach += 1;
                    if nach % alle == 0 {
                        let name = format!("Kreis {}", nach % 7);
                        r.meldung(json!({ "type": "track_changed", "item": { "decorations": { "identity": { "name": name } } } }));
                    }
                    if r.s.queue_requested {
                        let bei = match wie {
                            "steht" => 1,
                            "kreis" => nach as usize % 3,
                            _ => ziel as usize,
                        };
                        r.meldung(schlange(bei, 143));
                    }
                }
                println!("alle {alle} s, Ziel {ziel}, {wie}: {nach} s");
                assert!(r.s.now.status != Status::Loading, "alle {alle} s, Ziel {ziel}, {wie}: lädt noch");
                assert!(nach <= (TIPP_MAX_MS / 1_000) as u32 && r.laut == 80, "alle {alle} s, Ziel {ziel}, {wie}: nach {nach} s, {}", r.laut);
            }
        }
    }
}
