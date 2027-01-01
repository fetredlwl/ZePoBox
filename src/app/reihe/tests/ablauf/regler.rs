//! Prüfplan zur 0.0.25: Was Soloist als vorige Lieder nennt und in welchem Takt er meldet, ist nur zum Teil belegt. Jeder Fall läuft
//! deshalb mit jeder Grenze und jedem Takt, und mit den übrigen Reglern einzeln.

use super::*;

mod geduld;
mod schnell;
use crate::titel::tests as seite;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Regler {
    grenze: usize,
    takt: Takt,
    vorige: Vorige,
    namenlos: bool,
    /// Nach jedem Titel kommt ungefragt eine Warteschlange
    meldet: bool,
    /// Die öffentliche Seite antwortet nicht: Die Box kennt nur Namen, die Soloist genannt hat
    ohne_seite: bool,
}

const NORMAL: Regler = Regler { grenze: 20, takt: Takt::Langsam, vorige: Vorige::Playlist, namenlos: false, meldet: false, ohne_seite: false };

/// Alle Grenzen mal „0,15 s“ und „Warteschlange zuerst“, die übrigen Regler einzeln bei Grenze 20. Das dauert viele Minuten: Ohne
/// PRUEFPLAN=1 laufen nur die, bei denen es schon Fehler gab
fn alle() -> Vec<Regler> {
    if std::env::var("PRUEFPLAN").is_err() {
        return vec![NORMAL, Regler { takt: Takt::Voraus, ..NORMAL }, Regler { vorige: Vorige::Gehoert, meldet: true, ohne_seite: true, ..NORMAL }];
    }
    let mut r: Vec<Regler> = [10, 20, 50, usize::MAX].into_iter().flat_map(|grenze| [Takt::Langsam, Takt::Voraus].map(|takt| Regler { grenze, takt, ..NORMAL })).collect();
    r.extend([Vorige::Gehoert, Vorige::Reste].into_iter().flat_map(|vorige| [Takt::Langsam, Takt::Voraus].map(|takt| Regler { vorige, takt, ..NORMAL })));
    // (so wenige Reste, dass sie wie der Anfang der Liste aussehen)
    r.extend([3, 10].map(|grenze| Regler { vorige: Vorige::Reste, grenze, ..NORMAL }));
    // (so fand der Testexperte falsche Lieder: Ohne die Seite lernte die Box falsche Namen aus der Reihenfolge des Hörens)
    r.extend([Vorige::Playlist, Vorige::Gehoert, Vorige::Reste].into_iter().flat_map(|vorige| [false, true].map(|ohne_seite| Regler { vorige, ohne_seite, meldet: true, ..NORMAL })));
    r.extend([Regler { namenlos: true, ..NORMAL }, Regler { takt: Takt::Sofort, ..NORMAL }]);
    r
}

fn lieder(anzahl: usize) -> Vec<String> {
    (1..=anzahl).map(|n| format!("Lied {n}")).collect()
}

fn einstellen(w: &mut Welt, r: Regler) {
    (w.sp.zufall, w.sp.grenze, w.sp.vorige, w.sp.namenlos, w.sp.meldet) = (false, r.grenze, r.vorige, r.namenlos, r.meldet);
    w.ohne_gesamt = r.ohne_seite;
}

/// Eine fremde Playlist mit diesen Liedern läuft bei Lied 1
async fn fremde(nr: u64, r: Regler, liste: Vec<String>) -> Welt {
    let mut w = Welt::neu(lang::eigene(nr), Lage::FremdLang { zufall: false }).await;
    einstellen(&mut w, r);
    w.sp.fremd = liste;
    if r.ohne_seite { seite::seiten(vec![]) } else { seite::fremd_mit(&w.sp.fremd) }
    w.p.app.play_item("f1", false, Screen::Home);
    // (ohne die Seite erst, wenn Soloist die Liste genannt hat)
    w.ruhe(r.ohne_seite).await;
    w.sp.takt = r.takt;
    w.p.app.popups.lock().unwrap().clear();
    w
}

/// Dasselbe mit einer eigenen: Die Box kennt alle Namen von Spotify
async fn eigene(nr: u64, r: Regler, anzahl: usize) -> Welt {
    let mut w = Welt::neu(lang::eigene(nr), Lage::Eigen).await;
    einstellen(&mut w, r);
    let pfad = format!("/playlists/{}/items", w.id);
    for n in w.sp.dort().len() + 1..=anzahl {
        crate::spotify_api::am_handy("POST", &pfad, Some(json!({ "uris": [format!("spotify:track:Artist2Album1Lied{n}")] })));
    }
    w.zeit_vergeht();
    let eintrag = w.eintrag.clone();
    w.p.app.play_item(&eintrag, false, Screen::Home);
    w.ruhe(false).await;
    assert_eq!(w.sp.lieder.len(), anzahl);
    w.sp.takt = r.takt;
    w.p.app.popups.lock().unwrap().clear();
    w
}

impl Welt {
    fn zeit_vergeht(&mut self) {
        let cache = self.p.app.config.cache_dir.clone();
        if let Some(k) = crate::titel::playlist_gemerkt(&cache, &self.id) {
            crate::titel::playlist_merken(&cache, &self.id, &Playlist { geprueft: 1, ..k });
        }
    }

    /// Die Box ist aus und wieder an; Soloist auch
    async fn aus_und_an(&mut self, r: Regler) {
        self.p.app.stop_playing();
        self.ruhe(false).await;
        self.sp = Spieler { fremd: self.sp.fremd.clone(), ..Spieler::neu(&self.id, 1) };
        einstellen(self, r);
        self.probe = Probe::neu();
        (self.p.app.current, self.p.app.now, self.p.app.titel) = (None, NowPlaying::default(), crate::titel::Titel::default());
        self.p.app.state = crate::state::State::load(&self.p.app.config.state_file());
        self.p.app.popups.lock().unwrap().clear();
    }

    async fn drueckt(&mut self, c: Command) {
        (self.sp.uhr, self.sp.da_nach) = (0, 0);
        self.p.app.on_command(c).await;
        self.treiben().await;
    }

    /// Das laufende Lied ist zu Ende, das nächste beginnt von selbst
    async fn naechstes(&mut self) {
        assert!(self.sp.weiter());
        self.sp.titel();
        self.treiben().await;
    }
}

/// Es läuft Lied Nummer `nummer`, und alles Gezeigte stimmt. Ergebnis: was nicht stimmt
fn pruefen(w: &Welt, nummer: usize, was: &str) -> Vec<String> {
    let z = w.zeigt();
    let mut fehler = vec![];
    let mut soll = |gut: bool, text: String| if !gut { fehler.push(format!("{was}: {text}")) };
    soll(w.sp.davor.len() + 1 == nummer, format!("es läuft {} statt {nummer}", w.sp.davor.len() + 1));
    soll(z.track == w.sp.jetzt, format!("oben steht {}, es läuft {}", z.track, w.sp.jetzt));
    soll(z.tracks.get(z.track_index) == Some(&w.sp.jetzt), format!("markiert ist {:?}", z.tracks.get(z.track_index)));
    let (jetzt, ganz) = (format!("{}", w.sp.davor.len() + 1), format!("{} / {}", w.sp.davor.len() + 1, w.sp.lieder.len()));
    soll(z.counter == ganz || w.ohne_gesamt && z.counter == jetzt, format!("Zahl {:?} statt {nummer}", z.counter));
    let falsch: Vec<_> = z.tracks.iter().enumerate().filter(|(n, t)| !t.ends_with(OHNE_NAMEN) && w.sp.lieder.get(*n) != Some(t)).collect();
    soll(falsch.is_empty(), format!("{} falsche Namen, {:?}", falsch.len(), falsch.first()));
    let hinweise = w.p.app.popups.lock().unwrap().clone();
    soll(hinweise.is_empty(), format!("Hinweis {hinweise:?}"));
    soll(w.sp.spielt && w.sp.laut == 100 && w.p.app.now.status == Status::Playing, format!("spielt {}, laut {}, {:?}", w.sp.spielt, w.sp.laut, w.p.app.now.status));
    fehler
}

fn melden(fehler: &[String]) {
    assert!(fehler.is_empty(), "{} Fehler:\n{}", fehler.len(), fehler[..fehler.len().min(25)].join("\n"));
}

/// Nacheinander diese Nummern antippen. Im normalen Takt dauert es höchstens 0,15 s je Lied und 5 s
async fn reihe(w: &mut Welt, r: Regler, ziele: &[usize], was: &str) -> Vec<String> {
    let mut fehler = vec![];
    for &ziel in ziele {
        // (was die Box noch nicht zeigt, tippt niemand an)
        if ziel > w.zeigt().tracks.len() {
            continue;
        }
        let von = w.sp.davor.len() + 1;
        let was = format!("{r:?}, {was}, {von} -> {ziel}");
        w.tipp(ziel - 1).await;
        fehler.extend(pruefen(w, ziel, &was));
        if r.takt != Takt::Voraus && w.sp.da_nach > von.abs_diff(ziel) + 5_000 / 150 {
            fehler.push(format!("{was}: {} ms", w.sp.da_nach * 150));
        }
    }
    fehler
}

#[tokio::test(start_paused = true)]
async fn spruenge_in_143() {
    let mut fehler = vec![];
    for (nr, r) in alle().into_iter().enumerate() {
        let mut w = fremde(nr as u64, r, lieder(143)).await;
        fehler.extend(reihe(&mut w, r, &[78, 5, 30, 15, 22, 21, 143, 101, 120, 1, 50, 52, 51, 10, 12, 11, 20], "fremde 143").await);
    }
    melden(&fehler);
}

#[tokio::test(start_paused = true)]
async fn spruenge_in_45_fremde_und_eigene() {
    let mut fehler = vec![];
    for (nr, r) in alle().into_iter().enumerate() {
        let ziele = [38, 5, 38, 45, 1, 22, 21];
        let mut w = fremde(nr as u64, r, lieder(45)).await;
        fehler.extend(reihe(&mut w, r, &ziele, "fremde 45").await);
        let mut w = eigene(100 + nr as u64, r, 45).await;
        fehler.extend(reihe(&mut w, r, &ziele, "eigene 45").await);
    }
    melden(&fehler);
}

/// Jedes Ziel für sich, gleich nach dem Start
#[tokio::test(start_paused = true)]
async fn erstes_ziel_nach_dem_start() {
    let mut fehler = vec![];
    for r in [NORMAL, Regler { vorige: Vorige::Gehoert, ..NORMAL }, Regler { vorige: Vorige::Reste, ..NORMAL }] {
        for ziel in [10, 11, 12, 20, 21, 22, 50, 51, 52] {
            let mut w = fremde(ziel as u64, r, lieder(143)).await;
            fehler.extend(reihe(&mut w, r, &[ziel], "frisch").await);
            // „Weiter“ und „Zurück“ zählen richtig, auch an der Kante
            for (c, soll) in [(Command::Next, ziel + 1), (Command::Prev, ziel), (Command::Prev, ziel - 1), (Command::Next, ziel)] {
                let was = format!("{r:?}, frisch auf {ziel}, dann {c:?}");
                w.drueckt(c).await;
                fehler.extend(pruefen(&w, soll, &was));
            }
        }
    }
    melden(&fehler);
}

/// Nach dem Sprung bleibt es dabei: drei Minuten und zwei Liedwechsel lang, ohne dass die Box noch etwas verlangt
#[tokio::test(start_paused = true)]
async fn danach_laeuft_es_ungestoert() {
    let mut fehler = vec![];
    for (nr, r) in alle().into_iter().enumerate() {
        let mut w = fremde(nr as u64, r, lieder(143)).await;
        w.tipp(77).await;
        w.sp.verlangt.clear();
        for lied in [78, 79, 80] {
            if lied > 78 {
                w.naechstes().await;
            }
            for _ in 0..6 {
                for _ in 0..10 {
                    for v in w.probe.warten(1_000) {
                        w.auftrag(v);
                    }
                }
                w.treiben().await;
            }
            fehler.extend(pruefen(&w, lied, &format!("{r:?}, danach")));
        }
        if !w.sp.verlangt.is_empty() {
            fehler.push(format!("{r:?}: danach verlangt {:?}", w.sp.verlangt));
        }
    }
    melden(&fehler);
}

/// Durchgehört: Die Nummer zählt mit, und das Ende ist nur beim letzten Lied
#[tokio::test(start_paused = true)]
async fn durchgehoert_und_das_ende() {
    let mut fehler = vec![];
    for r in alle() {
        // (alle Längen bei Grenze 20, sonst eine kurze und eine über der Kante)
        let normal = r.grenze == 20 && r.vorige == Vorige::Playlist && !r.namenlos;
        for &anzahl in if normal { &[10, 11, 20, 21, 22, 50, 51][..] } else { &[11, 22] } {
            let mut w = fremde(anzahl as u64, r, lieder(anzahl)).await;
            for n in 1..=anzahl {
                if n > 1 {
                    w.naechstes().await;
                }
                let was = format!("{r:?}, {anzahl} Lieder, gehört bis {n}");
                fehler.extend(pruefen(&w, n, &was));
                if w.p.app.letzter_titel() != (n == anzahl) {
                    fehler.push(format!("{was}: letzter Titel {}", w.p.app.letzter_titel()));
                }
            }
        }
    }
    melden(&fehler);
}

/// Hört das Kind bei Lied `n` auf, steht dieses Lied auf der Karte; ganz zu Ende gehört beginnt die Playlist wieder vorn
#[tokio::test(start_paused = true)]
async fn ausgehoert_nur_nach_dem_letzten() {
    let mut fehler = vec![];
    for r in alle() {
        for (anzahl, n) in [(143, 21), (143, 143), (45, 21), (45, 45), (21, 21), (22, 21)] {
            let was = format!("{r:?}, Lied {n} von {anzahl}");
            let mut w = fremde(anzahl as u64 * 1000 + n as u64, r, lieder(anzahl)).await;
            if n > w.zeigt().tracks.len() {
                continue;
            }
            if n > 1 {
                w.tipp(n - 1).await;
            }
            w.p.app.now.position_ms = DAUER_MS - 200;
            w.p.app.now_at = std::time::Instant::now();
            w.p.app.save_progress(true);
            let da = w.p.app.state.resume.get("f1").map(|r| (r.track as usize + 1, r.lied.clone()));
            let soll = (n < anzahl).then(|| (n, format!("Lied {n}")));
            if da != soll {
                fehler.push(format!("{was}: gemerkt {da:?}"));
            }
        }
    }
    melden(&fehler);
}

/// „Weiterhören“ nach einem Neustart: dasselbe Lied an derselben Stelle, auch wenn sich die Playlist inzwischen geändert hat
#[tokio::test(start_paused = true)]
async fn weiterhoeren_nach_neustart() {
    type Aendern = fn(&mut Vec<String>);
    let aendern: [(&str, Aendern, i32); 4] = [
        ("unverändert", |_| {}, 0),
        ("vorn drei dazu", |l| (0..3).for_each(|n| l.insert(0, format!("Neu {n}"))), 3),
        ("vorn zwei weg", |l| drop(l.drain(..2)), -2),
        ("ganz vorn eins nach hinten", |l| l.rotate_left(1), -1),
    ];
    let mut fehler = vec![];
    for (nr, r) in alle().into_iter().enumerate() {
        for (anzahl, n) in [(143, 38), (143, 78), (143, 120), (45, 38), (45, 5)] {
            // (120 zeigt die Box ohne die Seite noch nicht)
            if r.ohne_seite && n == 120 {
                continue;
            }
            for (m, (wie, f, um)) in aendern.into_iter().enumerate() {
                // (geändert genügt eine Grenze)
                if m > 0 && r != NORMAL && r.vorige != Vorige::Gehoert {
                    continue;
                }
                let was = format!("{r:?}, Weiterhören bei {n} von {anzahl}, {wie}");
                let mut w = fremde((nr * 1000 + n * 10 + m) as u64, r, lieder(anzahl)).await;
                w.tipp(n - 1).await;
                w.p.app.on_command(Command::SeekTo(0.5)).await;
                w.treiben().await;
                w.drueckt(Command::TogglePlay).await;
                w.aus_und_an(r).await;
                f(&mut w.sp.fremd);
                if !r.ohne_seite {
                    seite::fremd_mit(&w.sp.fremd);
                }
                w.sp.takt = r.takt;
                w.p.app.play_item("f1", true, Screen::Home);
                w.hintergrund().await;
                w.treiben().await;
                w.ruhe(false).await;
                fehler.extend(pruefen(&w, (n as i32 + um) as usize, &was));
                if w.sp.pos.abs_diff(DAUER_MS / 2) > 2_000 {
                    fehler.push(format!("{was}: bei {} ms", w.sp.pos));
                }
            }
        }
    }
    melden(&fehler);
}

/// Ein Stand der 0.0.24 kennt nur die Nummer: Er wird gelesen, und es geht dort weiter. Und das gemerkte Lied gibt es nicht mehr:
/// Dann spielt, was an seinem Platz steht, statt gar nichts
#[tokio::test(start_paused = true)]
async fn weiterhoeren_alter_stand_und_lied_weg() {
    let mut fehler = vec![];
    for (nr, lied) in ["", r#""lied":"Gibt es nicht mehr","#].into_iter().enumerate() {
        let mut w = fremde(nr as u64, NORMAL, lieder(45)).await;
        w.aus_und_an(NORMAL).await;
        let r = serde_json::from_str(&format!(r#"{{"track":11,{lied}"episode":null,"position_ms":42000,"updated":5}}"#)).unwrap();
        w.p.app.state.resume.insert("f1".into(), r);
        w.sp.takt = Takt::Langsam;
        w.p.app.play_item("f1", true, Screen::Home);
        w.hintergrund().await;
        w.treiben().await;
        fehler.extend(pruefen(&w, 12, &format!("Stand {lied:?}")));
    }
    melden(&fehler);
}

/// Die 0.0.24 hat verrutschte Namen auf die Karte geschrieben. Nach dem Update gilt davon keiner mehr, mit und ohne Antwort der
/// Seite; die Anzahl bleibt
#[tokio::test(start_paused = true)]
async fn verrutschte_karte_der_0_0_24() {
    let mut fehler = vec![];
    // (Lied 78 lief, und die Box hielt es für Lied 21. Und dasselbe weiter hinten: Dort nennt Soloist beim Start noch nichts dagegen)
    let faelle = [(true, 21, 57), (false, 21, 57), (true, 101, 20), (false, 101, 20)];
    for (nr, (seite_da, ab, um)) in faelle.into_iter().enumerate() {
        let mut w = fremde(nr as u64, NORMAL, lieder(143)).await;
        w.aus_und_an(NORMAL).await;
        let datei = w.p.app.config.cache_dir.join("titel").join(format!("anzahl-{}.json", w.id));
        let namen: Vec<String> = (1..=143).map(|n| if n < ab { format!("Lied {n}") } else if n + um <= 143 { format!("Lied {}", n + um) } else { String::new() }).collect();
        let alt = json!({ "anzahl": 143, "namen": namen, "kennungen": [], "seite_nennt": false, "geprueft": crate::state::now_secs() });
        std::fs::write(&datei, alt.to_string()).unwrap();
        if seite_da { seite::fremd_mit(&w.sp.fremd) } else { seite::seiten(vec![]) }
        w.p.app.play_item("f1", false, Screen::Home);
        let was = format!("Seite da {seite_da}, ab {ab} um {um} verrutscht");
        let z = w.zeigt();
        if z.tracks.iter().enumerate().any(|(n, t)| !t.ends_with(OHNE_NAMEN) && *t != format!("Lied {}", n + 1)) {
            fehler.push(format!("{was}: gleich beim Öffnen falsche Namen"));
        }
        w.ruhe(false).await;
        w.sp.takt = Takt::Langsam;
        fehler.extend(pruefen(&w, 1, &was));
        fehler.extend(reihe(&mut w, NORMAL, &[30, 78], &was).await);
        // Was jetzt auf der Karte steht, stimmt, und die alte Version kann es lesen
        w.ruhe(false).await;
        let neu: Value = serde_json::from_slice(&std::fs::read(&datei).unwrap()).unwrap();
        for (n, name) in neu["namen"].as_array().unwrap().iter().enumerate() {
            if name != "" && *name != format!("Lied {}", n + 1) {
                fehler.push(format!("{was}: auf der Karte Platz {} {name}", n + 1));
                break;
            }
        }
        let gleich_viele = |k: &str| neu[k].as_array().is_some_and(|a| a.is_empty() || a.len() == neu["namen"].as_array().unwrap().len());
        assert!(neu["anzahl"] == 143 && neu["geprueft"].is_u64() && gleich_viele("kennungen"), "{was}");
    }
    melden(&fehler);
}

/// Hörspiel, jedes Kapitel heißt wie ein anderes: Hier hilft kein Name, nur das Zählen
#[tokio::test(start_paused = true)]
async fn gleiche_namen_beiderseits_der_kante() {
    let mut fehler = vec![];
    let liste: Vec<String> = (0..60).map(|n| format!("Kapitel {}", n % 20 + 1)).collect();
    for (nr, r) in alle().into_iter().enumerate().filter(|(_, r)| !r.namenlos) {
        let mut w = fremde(nr as u64, r, liste.clone()).await;
        fehler.extend(reihe(&mut w, r, &[21, 41, 22, 1, 60, 20, 40], "gleiche Namen").await);
        w.naechstes().await;
        fehler.extend(pruefen(&w, 41, &format!("{r:?}, gleiche Namen, gehört")));
    }
    melden(&fehler);
}

/// „Weiter“ beim letzten Lied führt nirgends hin. „Zurück“ gleich danach zählt trotzdem rückwärts, auch wenn kein Name hilft
#[tokio::test(start_paused = true)]
async fn weiter_am_ende_und_gleich_zurueck() {
    let mut fehler = vec![];
    for (nr, liste) in [lieder(45), (0..60).map(|n| format!("Kapitel {}", n % 20 + 1)).collect(), vec!["Kapitel".to_string(); 30]].into_iter().enumerate() {
        let n = liste.len();
        let mut w = fremde(nr as u64, NORMAL, liste).await;
        w.tipp(n - 1).await;
        w.p.app.on_command(Command::Next).await;
        w.drueckt(Command::Prev).await;
        fehler.extend(pruefen(&w, n - 1, &format!("{n} Lieder, am Ende weiter und gleich zurück")));
    }
    melden(&fehler);
}

/// Tippen, blättern, von selbst weiter, aufhören und weiterhören, alles in einer Sitzung: So hört ein Kind. (Eine Probe mit nur
/// einem Schritt nach dem Start fand die falschen Nummern der Hör-Reihenfolge nicht)
#[tokio::test(start_paused = true)]
async fn bunt_gemischt() {
    let namen: [fn(usize) -> String; 2] = [|n| format!("Lied {n}"), |n| if n % 3 == 0 { "Zwischenspiel".into() } else { format!("Kapitel {}", n % 17) }];
    let mut fehler = vec![];
    for (nr, r) in alle().into_iter().enumerate() {
        for (m, (anzahl, name)) in [(143, namen[0]), (45, namen[0]), (22, namen[0]), (60, namen[1])].into_iter().enumerate() {
            // (fehlen Namen, und die übrigen kommen mehrfach vor, ist nichts mehr zu erkennen)
            if r.namenlos && m == 3 {
                continue;
            }
            let (mut wurf, mut bei) = (Wuerfel((nr * 10 + m) as u64 + 77), 1);
            let mut w = fremde((nr * 10 + m) as u64, r, (1..=anzahl).map(name).collect()).await;
            for schritt in 0..40 {
                let was = match wurf.wurf(10) {
                    0 if bei < anzahl => {
                        bei += 1;
                        w.drueckt(Command::Next).await;
                        "Weiter"
                    }
                    1 if bei > 1 => {
                        (w.sp.pos, bei) = (0, bei - 1);
                        w.drueckt(Command::Prev).await;
                        "Zurück"
                    }
                    2 if bei < anzahl => {
                        bei += 1;
                        w.naechstes().await;
                        "von selbst"
                    }
                    3 => {
                        w.p.app.stop_playing();
                        w.treiben().await;
                        w.p.app.play_item("f1", true, Screen::Home);
                        w.treiben().await;
                        "Weiterhören"
                    }
                    _ => {
                        let kante = r.grenze.min(50) - 1 + wurf.wurf(4);
                        bei = if wurf.prozent(40) { kante } else { wurf.wurf(anzahl) + 1 }.min(anzahl).min(w.zeigt().tracks.len());
                        w.tipp(bei - 1).await;
                        "Tipp"
                    }
                };
                let neu = pruefen(&w, bei, &format!("{r:?}, {anzahl} Lieder, Schritt {schritt}, {was} auf {bei}"));
                w.p.app.popups.lock().unwrap().clear();
                if !neu.is_empty() {
                    // (Folgefehler zählen nicht)
                    fehler.extend(neu);
                    break;
                }
            }
        }
    }
    melden(&fehler);
}

/// Meldungen Dritter zu Soloist (github.com/spotify/soloist, 40 und 46): Ein Lied scheitert nach 0,6 s, und er geht von selbst
/// weiter, auch mehrere Lieder. Auf dem Weg kommt trotzdem das angetippte Lied, und die Nummer stimmt
#[ignore = "rot: Der Sprung bricht mit Hinweis ab, kommt mit den Randfällen in 0.0.26"]
#[tokio::test(start_paused = true)]
async fn er_geht_von_selbst_mehrere_weiter() {
    let mut fehler = vec![];
    for (nr, (takt, springt)) in [(Takt::Langsam, 7), (Takt::Langsam, 3), (Takt::Voraus, 7), (Takt::Langsamer(5), 4)].into_iter().enumerate() {
        for (anzahl, ziele) in [(143, [30, 78, 60, 65, 21]), (45, [38, 5, 21, 22, 10])] {
            let r = Regler { takt, ..NORMAL };
            let mut w = fremde((nr * 1000 + anzahl) as u64, r, lieder(anzahl)).await;
            w.sp.springt = Some(springt);
            for ziel in ziele {
                let (von, was) = (w.sp.davor.len() + 1, format!("{takt:?}, springt nach {springt}, {anzahl} Lieder"));
                w.sp.verlangt.clear();
                w.tipp(ziel - 1).await;
                // (genau am Ziel geht er vielleicht noch weiter: Das tut er von selbst, und die Nummer zählt mit)
                let bei = w.sp.davor.len() + 1;
                // (und kommt sie nicht hin, hält sie an und sagt es)
                let hinweise = std::mem::take(&mut *w.p.app.popups.lock().unwrap());
                let was = format!("{was}, {von} -> {ziel}, jetzt {bei}");
                println!("SPRINGT {was}");
                if hinweise.is_empty() {
                    fehler.extend(pruefen(&w, bei, &was));
                    if bei.abs_diff(ziel) > 3 {
                        fehler.push(format!("{was}: zu weit weg"));
                    }
                } else if hinweise != [super::super::super::NICHT_GESCHAFFT] || w.sp.spielt {
                    fehler.push(format!("{was}: {hinweise:?}"));
                }
            }
        }
    }
    melden(&fehler);
}

/// Das angetippte Lied selbst lässt sich nicht abspielen, oder eins beim normalen Hören: Es läuft das nächste mit seiner Nummer, die
/// Box springt nicht zurück und sagt nicht „steht nicht mehr in der Playlist“
#[tokio::test(start_paused = true)]
async fn unspielbares_lied_am_ziel_und_beim_hoeren() {
    let mut fehler = vec![];
    for r in [NORMAL, Regler { vorige: Vorige::Gehoert, ..NORMAL }, Regler { grenze: 10, ..NORMAL }, Regler { takt: Takt::Voraus, ..NORMAL }] {
        for (weg, soll) in [(1, 79), (3, 81)] {
            let was = format!("{r:?}, {weg} unspielbar");
            let mut w = fremde(weg as u64, r, lieder(143)).await;
            w.sp.unspielbar = (78..78 + weg).map(|n| format!("Lied {n}")).collect();
            w.tipp(77).await;
            fehler.extend(pruefen(&w, soll, &format!("{was}, angetippt")));
            // von selbst und mit „Weiter“ hinein, und mit „Weiterhören“ dahinter
            w.tipp(75).await;
            w.naechstes().await;
            fehler.extend(pruefen(&w, 77, &format!("{was}, gehört")));
            w.naechstes().await;
            fehler.extend(pruefen(&w, soll, &format!("{was}, hineingelaufen")));
            w.tipp(76).await;
            w.sp.verlangt.clear();
            w.drueckt(Command::Next).await;
            fehler.extend(pruefen(&w, soll, &format!("{was}, weiter")));
            if w.sp.verlangt != ["skip_next"] {
                fehler.push(format!("{was}: verlangt {:?}", w.sp.verlangt));
            }
        }
    }
    melden(&fehler);
}

/// Ein Tipp auf das laufende Lied fängt nichts an, seine 30 Sekunden liefen aber weiter: „Weiterhören“ danach hielt gleich wieder an
#[tokio::test(start_paused = true)]
async fn frist_eines_frueheren_tipps_gilt_nicht_fuers_weiterhoeren() {
    let mut fehler = vec![];
    let mut w = fremde(1, NORMAL, lieder(45)).await;
    w.tipp(19).await;
    w.tipp(19).await;
    w.sp.pos = 42_000;
    w.p.app.now.position_ms = 42_000;
    for _ in 0..40 {
        for v in w.probe.warten(1_000) {
            w.auftrag(v);
        }
    }
    w.treiben().await;
    w.p.app.stop_playing();
    w.treiben().await;
    w.p.app.play_item("f1", true, Screen::Home);
    w.treiben().await;
    fehler.extend(pruefen(&w, 20, "Weiterhören nach zwei Tipps"));
    melden(&fehler);
}

/// Denselben Namen gibt es mehrfach, und die Box kennt noch nicht alle: Dann zählen auch beim bekannten Namen die eigenen Schritte
#[tokio::test(start_paused = true)]
async fn gleicher_name_ausserhalb_des_bekannten() {
    let mut fehler = vec![];
    let liste: Vec<String> = (1..=143).map(|n| if [5, 30, 60, 100, 130].contains(&n) { "Kapitel 1".into() } else { format!("Lied {n}") }).collect();
    for (nr, vorige) in [Vorige::Playlist, Vorige::Gehoert, Vorige::Reste].into_iter().enumerate() {
        for ohne_seite in [false, true] {
            let r = Regler { vorige, ohne_seite, meldet: true, ..NORMAL };
            let mut w = fremde(nr as u64 * 10 + u64::from(ohne_seite), r, liste.clone()).await;
            fehler.extend(reihe(&mut w, r, &[60, 5, 100, 30, 130, 60], "Kapitel 1 mehrfach").await);
        }
    }
    melden(&fehler);
}

/// Nach dem „Weiterhören“ kennt die Box nur die Lieder darum herum. Springt das Kind von dort zurück, stehen die nächsten Lieder trotzdem
/// gleich mit Namen da (Selbsttest `titel_lang`, 31.12.2026)
#[tokio::test(start_paused = true)]
async fn nach_dem_weiterhoeren_zurueck_kennt_sie_die_naechsten() {
    let mut fehler = vec![];
    for (nr, vorige) in [Vorige::Playlist, Vorige::Gehoert, Vorige::Reste].into_iter().enumerate() {
        for ohne_seite in [true, false] {
            for meldet in [true, false] {
                let r = Regler { vorige, ohne_seite, meldet, ..NORMAL };
                let mut w = fremde((nr * 10) as u64 + u64::from(ohne_seite) * 2 + u64::from(meldet), r, lieder(143)).await;
                w.tipp(77).await;
                w.p.app.on_command(Command::SeekTo(0.5)).await;
                w.treiben().await;
                w.p.app.stop_playing();
                w.treiben().await;
                w.p.app.play_item("f1", true, Screen::Home);
                w.hintergrund().await;
                w.treiben().await;
                fehler.extend(pruefen(&w, 78, &format!("{r:?}, Weiterhören")));
                for ziel in [22, 5, 60] {
                    w.tipp(ziel - 1).await;
                    let was = format!("{r:?}, danach {ziel}");
                    fehler.extend(pruefen(&w, ziel, &was));
                    let ohne: Vec<_> = w.zeigt().tracks.iter().enumerate().skip(ziel - 1).take(11).filter(|(_, t)| t.ends_with(OHNE_NAMEN)).map(|(n, _)| n + 1).collect();
                    if !ohne.is_empty() {
                        let kennt: Vec<_> = w.p.app.now.tracks.iter().enumerate().filter(|(_, t)| !t.is_empty()).map(|(n, _)| n + 1).collect();
                        fehler.push(format!("{was}: ohne Namen {ohne:?}; Soloist kennt {:?} bis {:?}, {} Namen", kennt.first(), kennt.last(), kennt.len()));
                    }
                }
            }
        }
    }
    melden(&fehler);
}

/// Eine gezeigte Zeile antippen: Es kommt dieses Lied, oder die Box hält an und sagt es
async fn zeile_antippen(w: &mut Welt, n: usize, was: &str) -> Vec<String> {
    let soll = w.zeigt().tracks[n].clone();
    w.tipp(n).await;
    let hinweise = std::mem::take(&mut *w.p.app.popups.lock().unwrap());
    let ehrlich = !w.sp.spielt && !hinweise.is_empty();
    // (ohne Namen zählt die Nummer, und die muss dann stimmen)
    let gut = if soll.ends_with(OHNE_NAMEN) { w.sp.davor.len() == n } else { w.sp.jetzt == soll };
    if gut && w.sp.laut == 100 || ehrlich { vec![] } else { vec![format!("{was}: Zeile {} „{soll}“ angetippt, es läuft {} (Nummer {}, laut {})", n + 1, w.sp.jetzt, w.sp.davor.len() + 1, w.sp.laut)] }
}

/// Jemand startet eine lange Playlist am Handy, mitten bei Lied 50. Selbst gegangen ist die Box dort nichts: Sie zeigt keine
/// erfundene Nummer, und was gezeigt wird, kommt auch beim Antippen
#[tokio::test(start_paused = true)]
async fn am_handy_mitten_gestartet() {
    let mut fehler = vec![];
    for (nr, r) in alle().into_iter().enumerate().filter(|(_, r)| !r.namenlos) {
        for bei in [50, 5] {
            for hin in [1, -1] {
                let was = format!("{r:?}, am Handy bei {bei}");
                let mut w = fremde((nr * 100 + bei * 2) as u64 + u64::from(hin > 0), r, lieder(45)).await;
                w.tipp(6).await;
                // (Soloist nennt auch die eigene; ohne das, und gleich nach dem eigenen Start, hielte die Box das andere noch für ihres)
                let eigen = w.p.app.titel.uri.clone();
                w.sp.antworten.push_back(json!({ "type": "context_changed", "context": { "uri": eigen } }).to_string());
                w.treiben().await;
                crate::player::VORGESTELLT.set(crate::player::VORGESTELLT.get() + 60_000);
                w.p.app.selbst = None;
                w.sp.fremd = (1..=143).map(|n| format!("Handy {n}")).collect();
                seite::seiten(vec![]);
                w.sp.lieder = w.sp.fremd.clone();
                w.sp.davor = w.sp.lieder[..bei - 1].to_vec();
                w.sp.jetzt = w.sp.lieder[bei - 1].clone();
                w.sp.danach = w.sp.lieder[bei..].iter().cloned().collect();
                w.sp.antworten.push_back(json!({ "type": "context_changed", "context": { "uri": "spotify:playlist:VomHandy" } }).to_string());
                w.sp.titel();
                w.treiben().await;
                let z = w.zeigt();
                if z.track != w.sp.jetzt {
                    fehler.push(format!("{was}: oben steht {}", z.track));
                }
                // (keine Zahl ist ehrlich, eine falsche nicht)
                let zahl = z.counter.split(' ').next().unwrap_or("").to_string();
                if !zahl.is_empty() && zahl != bei.to_string() {
                    fehler.push(format!("{was}: Zahl {:?}", z.counter));
                }
                if !z.tracks.is_empty() {
                    if z.tracks.get(z.track_index) != Some(&w.sp.jetzt) {
                        fehler.push(format!("{was}: markiert ist {:?}", z.tracks.get(z.track_index)));
                    }
                    for weit in [3, 30] {
                        let n = w.zeigt().track_index.checked_add_signed(hin * weit).filter(|n| *n < w.zeigt().tracks.len());
                        if let Some(n) = n {
                            fehler.extend(zeile_antippen(&mut w, n, &was).await);
                        }
                    }
                }
            }
        }
    }
    melden(&fehler);
}

/// Soloist stürzt beim Hören ab und ist wieder da: Es geht mit demselben Lied weiter, auch wenn die Playlist inzwischen anders ist, und
/// der nächste Tipp trifft
#[tokio::test(start_paused = true)]
async fn soloist_startet_beim_hoeren_neu() {
    let mut fehler = vec![];
    for (nr, r) in alle().into_iter().enumerate() {
        for dazu in [0, 3] {
            let was = format!("{r:?}, Neustart, vorn {dazu} dazu");
            let mut w = fremde((nr * 10 + dazu) as u64, r, lieder(143)).await;
            w.tipp(49).await;
            w.p.app.on_command(Command::SeekTo(0.5)).await;
            w.treiben().await;
            (0..dazu).for_each(|n| w.sp.fremd.insert(0, format!("Neu {n}")));
            if !r.ohne_seite {
                seite::fremd_mit(&w.sp.fremd);
            }
            w.sp = Spieler { fremd: w.sp.fremd.clone(), ..Spieler::neu(&w.id, 1) };
            einstellen(&mut w, r);
            w.sp.takt = r.takt;
            for v in w.probe.neu_gestartet() {
                w.sp.befehl(&v);
            }
            w.treiben().await;
            if w.sp.jetzt != "Lied 50" || !w.sp.spielt || w.sp.laut != 100 || w.zeigt().track != "Lied 50" {
                fehler.push(format!("{was}: es läuft {} ({}, laut {}), gezeigt {}", w.sp.jetzt, w.sp.spielt, w.sp.laut, w.zeigt().track));
            }
            for n in [20, 60] {
                fehler.extend(zeile_antippen(&mut w, n, &was).await);
            }
        }
    }
    melden(&fehler);
}

/// Frisch eingeschaltet, und jemand startet am Handy bei Lied 50, ohne dass Soloist vorige nennt: Das sieht aus wie Lied 1. Die Box
/// zeigt keine Nummer, auch nicht ein Lied später, und ein Tipp auf 78 spielt 78
#[tokio::test(start_paused = true)]
async fn am_handy_mitten_gestartet_ohne_vorige() {
    let mut fehler = vec![];
    for (nr, r) in alle().into_iter().enumerate().filter(|(_, r)| !r.namenlos) {
        let was = format!("{r:?}, ohne vorige");
        let r = Regler { vorige: Vorige::Gehoert, ..r };
        let mut w = fremde(900 + nr as u64, r, lieder(143)).await;
        // (die Namen kennt die Box von der Karte, gespielt hat sie noch nichts)
        let (adresse, liste) = (w.p.app.titel.uri.clone(), w.sp.fremd.clone());
        w.p.app.stop_playing();
        w.treiben().await;
        w.sp = Spieler { fremd: liste.clone(), ..Spieler::neu(&w.id, 1) };
        einstellen(&mut w, r);
        w.probe = Probe::neu();
        (w.p.app.current, w.p.app.now, w.p.app.titel, w.p.app.selbst) = (None, NowPlaying::default(), crate::titel::Titel::default(), None);
        w.sp.lieder = liste.clone();
        w.sp.davor = liste[..49].to_vec();
        w.sp.jetzt = liste[49].clone();
        w.sp.danach = liste[50..].iter().cloned().collect();
        w.sp.spielt = true;
        w.sp.antworten.push_back(json!({ "type": "context_changed", "context": { "uri": adresse } }).to_string());
        w.sp.titel();
        w.sp.antworten.push_back(json!({ "type": "playback_changed", "status": "playing" }).to_string());
        w.treiben().await;
        for spaeter in 0..3 {
            if spaeter > 0 {
                w.sp.weiter();
                w.sp.titel();
                w.treiben().await;
            }
            let z = w.zeigt();
            let zahl = z.counter.split(' ').next().unwrap_or("").to_string();
            if z.track != w.sp.jetzt || !zahl.is_empty() && zahl != (50 + spaeter).to_string() {
                fehler.push(format!("{was}, {spaeter} später: oben {}, Zahl {:?}", z.track, z.counter));
            }
        }
        if w.zeigt().tracks.len() > 77 {
            fehler.extend(zeile_antippen(&mut w, 77, &was).await);
        }
    }
    melden(&fehler);
}
