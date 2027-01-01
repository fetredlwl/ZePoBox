//! Rückmeldung 30.12.2026 (dev-0.0.22, lange fremde Playlist): „(Name kommt noch)“ stand fast überall und blieb, beim ersten
//! Laden waren es nur 81 Lieder, und beim Vorspulen rauschten die Lieder oben durch die Anzeige.
//!
//! Hier ist Soloist so träge wie auf der Box: Ein weiter Sprung dauert Sekunden ([`Takt`]).

use super::*;
use crate::titel::tests as seite;

const VIELE: usize = FREMD_TITEL;

fn lieder(n: std::ops::RangeInclusive<usize>) -> Vec<String> {
    n.map(|n| format!("Lied {n}")).collect()
}

/// Jeder Test hat seinen eigenen Ordner (er heißt nach der Nummer)
pub(super) fn eigene(nr: u64) -> u64 {
    let name = std::thread::current().name().unwrap_or_default().to_string();
    name.bytes().fold(7, |h: u64, b| (h * 31 + u64::from(b)) % 1_000_003) * 1000 + nr
}

/// Eine fremde Playlist mit 143 Liedern läuft; die öffentliche Seite nennt die ersten 100 und die Anzahl
async fn laeuft(nr: u64, takt: Takt) -> Welt {
    let mut w = Welt::neu(eigene(nr), Lage::FremdLang { zufall: false }).await;
    w.sp.zufall = false;
    w.antippen(false).await;
    w.sp.takt = takt;
    // (Soloist kennt erst die nächsten paar: So ist es gleich nach dem Start)
    w.sp.kennt = 3;
    w
}

fn namen(w: &Welt) -> usize {
    w.zeigt().tracks.iter().filter(|t| !t.is_empty() && !t.ends_with(OHNE_NAMEN)).count()
}

impl Welt {
    pub(super) fn auftrag(&mut self, v: Value) {
        match self.sp.takt {
            Takt::Stockt(_, true) | Takt::LangsamUndStockt(true) if v["command"].as_str().is_some_and(|c| c.starts_with("get_")) => self.sp.befehl(&v),
            Takt::Langsam | Takt::Langsamer(_) | Takt::Stockt(..) | Takt::LangsamUndStockt(_) => self.sp.auftraege.push_back(v),
            _ => self.sp.befehl(&v),
        }
    }

    /// Alles zustellen, mit Soloists eigenem Tempo, bis nichts mehr geschieht. Ergebnis: was der Reihe nach oben stand
    pub(super) async fn treiben(&mut self) -> Vec<(String, usize)> {
        let mut gezeigt: Vec<(String, usize)> = vec![];
        let mut ruhig = 0;
        while ruhig < 70 || !self.sp.auftraege.is_empty() || !self.sp.von_selbst.is_empty() || self.probe.unterwegs() && ruhig < 1000 {
            while let Ok(c) = self.rx.try_recv() {
                for v in self.probe.befehl(c) {
                    self.auftrag(v);
                }
                ruhig = 0;
            }
            while let Some(e) = self.probe.ereignis() {
                self.p.app.on_event(e);
                let z = self.zeigt();
                if gezeigt.last() != Some(&(z.track.clone(), z.track_index)) {
                    gezeigt.push((z.track, z.track_index));
                }
                self.p.app.ui.gesendet.lock().unwrap().retain({ let mut da = false; move |m| !matches!(m, UiMsg::Popup(_)) || std::mem::replace(&mut da, true) });
            }
            if let Some(m) = self.sp.antworten.pop_front() {
                let out = self.probe.meldung(&m);
                mitschreiben(&m, &out);
                out.into_iter().for_each(|v| self.auftrag(v));
                ruhig = 0;
                continue;
            }
            // 0,15 s vergehen
            self.sp.hoeren();
            ruhig += 1;
            self.sp.uhr += 1;
            self.sp.scheitern();
            if self.probe.unterwegs() {
                self.sp.da_nach = self.sp.uhr;
            }
            for v in self.probe.warten(150) {
                self.auftrag(v);
            }
            if let Some(m) = self.sp.spaeter.pop_front() {
                self.sp.antworten.push_back(m);
            }
            if self.sp.wartet > 0 {
                self.sp.wartet -= 1;
                continue;
            }
            while let Some(v) = self.sp.auftraege.pop_front() {
                self.sp.befehl(&v);
                if v["command"].as_str().is_some_and(|c| c.starts_with("skip")) {
                    self.sp.gegangen += 1;
                    if self.sp.von_selbst.is_empty() && self.sp.springt.is_some_and(|n| self.sp.gegangen.is_multiple_of(n)) {
                        let lieder = 1 + self.sp.gegangen % 3;
                        self.sp.von_selbst.push_back((SCHEITERT_NACH, lieder));
                    }
                    self.sp.wartet = match self.sp.takt {
                        Takt::Langsamer(n) => n - 1,
                        Takt::LangsamUndStockt(_) => if self.sp.gegangen == 40 { 15_000 / 150 } else { 4 },
                        Takt::Stockt(s, _) if self.sp.gegangen == 40 => s * 1000 / 150,
                        _ => 0,
                    };
                    break;
                }
            }
        }
        self.hintergrund().await;
        gezeigt
    }

    pub(super) async fn tipp(&mut self, n: usize) -> Vec<(String, usize)> {
        self.sp.verlangt.clear();
        (self.sp.uhr, self.sp.da_nach) = (0, 0);
        self.p.app.on_command(Command::Track(n)).await;
        self.treiben().await
    }
}

/// Von Tipp bis Ankunft steht oben nur das gewählte Lied, danach läuft es, und kein Name geht verloren
async fn sprung(nr: u64, takt: Takt, ziel: usize) {
    let mut w = laeuft(nr, takt).await;
    assert_eq!((namen(&w), w.zeigt().tracks.len()), (100, VIELE), "{takt:?}");
    let gezeigt = w.tipp(ziel).await;
    let (name, ohne) = (format!("Lied {}", ziel + 1), super::super::super::super::ohne_namen(ziel));
    let fremd: Vec<_> = gezeigt.iter().filter(|(t, i)| *t != name && *t != ohne || *i != ziel).collect();
    println!("DAUER {takt:?}, {ziel} Lieder: {} s", w.sp.da_nach * 150 / 1000);
    if w.p.app.now.status == Status::Paused {
        // Länger als erlaubt: angehalten, und die Box sagt es. Noch einmal getippt geht es von dort weiter, bis es da ist
        assert!(w.sp.da_nach * 150 <= 30_150 && !w.sp.spielt && w.sp.laut == 100, "{nr} {takt:?}");
        assert!(!matches!(takt, Takt::Langsam | Takt::Voraus | Takt::Stockt(..8, _)), "{nr} {takt:?}: so schnell muss es gehen");
        let mut mal = 0;
        while w.p.app.now.status == Status::Paused && mal < 8 {
            assert_eq!(w.p.app.popups.lock().unwrap().last().map(String::as_str), Some(super::super::super::NICHT_GESCHAFFT));
            w.tipp(ziel).await;
            mal += 1;
        }
        println!("  nach {mal} weiteren Tipps da");
        return assert_eq!((&w.sp.jetzt, &w.zeigt().track, w.zeigt().track_index, w.sp.spielt), (&name, &name, ziel, true), "{nr} {takt:?}");
    }
    assert_eq!(w.sp.jetzt, name, "{nr} {takt:?}: das falsche Lied läuft");
    assert!(fremd.is_empty(), "{nr} {takt:?}: {} fremde Lieder rauschten durch: {:?}", fremd.len(), &fremd[..fremd.len().min(8)]);
    // (schweigt Soloist ganz, darf sie neu beginnen; auch dann kommt das richtige Lied)
    let schweigt = matches!(takt, Takt::Stockt(6.., false));
    assert!(schweigt || !w.sp.verlangt.iter().any(|v| v == "play"), "{nr} {takt:?}: die Playlist begann noch einmal von vorn");
    assert_eq!((w.zeigt().track, w.sp.laut), (name, 100), "{nr} {takt:?}");
    assert!(namen(&w) >= 100, "{nr} {takt:?}: nur noch {} Namen bekannt", namen(&w));
    let falsch: Vec<_> = w.zeigt().tracks.into_iter().enumerate().filter(|(n, t)| !t.ends_with(OHNE_NAMEN) && *t != format!("Lied {}", n + 1)).collect();
    assert!(falsch.is_empty(), "{nr} {takt:?}: falsche Namen {falsch:?}");
}

#[tokio::test(start_paused = true)]
async fn weiter_sprung_mit_bekanntem_namen_langsam() {
    for nr in 0..6 {
        sprung(nr, Takt::Langsam, 77).await;
    }
}

#[tokio::test(start_paused = true)]
async fn weiter_sprung_mit_bekanntem_namen_voraus() {
    for nr in 0..6 {
        sprung(nr, Takt::Voraus, 77).await;
    }
}

#[tokio::test(start_paused = true)]
async fn weiter_sprung_ohne_bekannten_namen_langsam() {
    for nr in 0..6 {
        sprung(nr, Takt::Langsam, 119).await;
    }
}

#[tokio::test(start_paused = true)]
async fn weiter_sprung_ohne_bekannten_namen_voraus() {
    for nr in 0..6 {
        sprung(nr, Takt::Voraus, 119).await;
    }
}

/// Wie lange ein Titel auf unserer Box braucht, ist nicht gemessen: Auch ein viel langsamerer Soloist kommt an
#[tokio::test(start_paused = true)]
async fn weiter_sprung_viel_langsamer() {
    for (nr, n, ziel) in [(0, 5, 77), (1, 5, 119), (0, 10, 77)] {
        sprung(nr, Takt::Langsamer(n), ziel).await;
    }
}

/// Dauert es länger als erlaubt, hält die Box an und sagt es, statt weiter stumm zu laden. Der nächste Tipp kommt an
#[tokio::test(start_paused = true)]
async fn zu_langer_sprung_haelt_an_und_sagt_es() {
    let mut w = laeuft(1, Takt::Langsamer(10)).await;
    w.p.app.popups.lock().unwrap().clear();
    w.tipp(119).await;
    assert!(w.sp.da_nach * 150 <= 30_000 + 150, "{} s", w.sp.da_nach * 150 / 1000);
    assert_eq!((w.sp.spielt, w.sp.laut, w.p.app.now.status), (false, 100, Status::Paused));
    assert_eq!(w.p.app.popups.lock().unwrap().as_slice(), [super::super::super::NICHT_GESCHAFFT]);
    w.sp.takt = Takt::Langsam;
    let gezeigt = w.tipp(20).await;
    assert_eq!((w.sp.jetzt.as_str(), w.zeigt().track.as_str(), w.sp.laut, w.sp.spielt), ("Lied 21", "Lied 21", 100, true), "{gezeigt:?}");
}

/// Der langsamste richtige Sprung: ganz ans Ende, fünfmal langsamer, dazu 15 s Stillstand. Das dauert mehrere Tipps
#[tokio::test(start_paused = true)]
async fn weitester_sprung_langsam_und_stockt() {
    sprung(0, Takt::Langsamer(5), 142).await;
    sprung(1, Takt::LangsamUndStockt(true), 142).await;
}

/// Mittendrin geht eine Weile nichts: Die alten Schritte sind noch nicht durch, also schickt die Box keine neuen
#[tokio::test(start_paused = true)]
async fn weiter_sprung_soloist_stockt() {
    for (nr, ziel) in [(0, 77), (1, 119)] {
        for sekunden in [2, 4, 8, 15] {
            for antwortet in [true, false] {
                sprung(nr, Takt::Stockt(sekunden, antwortet), ziel).await;
            }
        }
    }
}

/// Noch einmal woanders getippt, während die Box noch vorspult
#[tokio::test(start_paused = true)]
async fn zweiter_tipp_waehrend_des_weiten_sprungs() {
    for takt in [Takt::Langsam, Takt::Voraus] {
        for (erst, dann) in [(77, 90), (77, 20), (119, 5)] {
            let mut w = laeuft(1, takt).await;
            w.p.app.on_command(Command::Track(erst)).await;
            // (der erste Tipp ist abgeschickt, ein paar Titel sind vorbei)
            while let Ok(c) = w.rx.try_recv() {
                for v in w.probe.befehl(c) {
                    w.auftrag(v);
                }
            }
            for _ in 0..5 {
                let mal = w.sp.auftraege.pop_front();
                mal.iter().for_each(|v| w.sp.befehl(v));
            }
            let gezeigt = w.tipp(dann).await;
            assert_eq!((w.sp.jetzt.clone(), w.zeigt().track), (format!("Lied {}", dann + 1), format!("Lied {}", dann + 1)), "{takt:?} {erst} {dann}");
            // (hier meldet er die Lieder erst, wenn er längst da ist: Dann ziehen sie noch vorbei)
            if takt == Takt::Voraus {
                continue;
            }
            let fremd: Vec<_> = gezeigt.iter().filter(|(_, i)| *i != dann && *i != erst).collect();
            assert!(fremd.is_empty(), "{takt:?} {erst} {dann}: {fremd:?}");
        }
    }
}

/// Was Soloist gerade nennt, an die Box
fn melden(w: &mut Welt, tracks: Vec<String>, index: usize) {
    let title = tracks[index].clone();
    let now = NowPlaying { status: Status::Playing, title, track_index: Some(index as u32), tracks, position_ms: 60_000, duration_ms: 180_000, ..NowPlaying::default() };
    w.p.app.on_event(EngineEvent::Now(EngineKind::Spotify, now));
}

/// Ein einzelner Widerspruch löschte alle Namen, und danach galt nur, was Soloist nennt
#[tokio::test(start_paused = true)]
async fn ein_widerspruch_loescht_nicht_alle_namen() {
    let mut w = laeuft(1, Takt::Sofort).await;
    // Die Warteschlange einen Titel zu früh oder zu spät: Ein Lied steht doppelt da
    for falsch in [["Lied 1", "Lied 1", "Lied 3", "Lied 4"], ["Lied 2", "Lied 2", "Lied 3", "Lied 4"]] {
        melden(&mut w, falsch.map(String::from).to_vec(), 1);
        assert!(namen(&w) >= 100, "nur noch {}", namen(&w));
        melden(&mut w, lieder(1..=5), 1);
        let da = w.zeigt().tracks;
        assert_eq!((da[..100].to_vec(), da.len()), (lieder(1..=100), VIELE), "danach stimmt es wieder");
    }
}

/// Soloist schreibt einen Namen anders als die öffentliche Seite (Leerzeichen, Zusatz, sehr lang)
#[tokio::test(start_paused = true)]
async fn andere_schreibweise_loescht_nichts() {
    let mut w = laeuft(1, Takt::Sofort).await;
    for anders in ["Lied 2 ", "Lied  2", "Lied 2 (Remastered)", "LIED 2"] {
        melden(&mut w, vec!["Lied 1".into(), anders.into(), "Lied 3".into(), "Lied 4".into()], 0);
        assert!(namen(&w) >= 100, "{anders:?}: nur noch {}", namen(&w));
    }
}

/// Lied 50 gibt es hier nicht: Die Seite nennt es, Soloist überspringt es. Ab dort ist alles um eins verschoben
#[tokio::test(start_paused = true)]
async fn gesperrtes_lied_verschiebt_nur() {
    let mut w = laeuft(1, Takt::Sofort).await;
    let ohne: Vec<String> = lieder(1..=VIELE).into_iter().filter(|t| t != "Lied 50").collect();
    for (index, bekannt) in [(0, 4), (0, 81), (30, 111)] {
        melden(&mut w, ohne[..bekannt].to_vec(), index);
        let da = w.zeigt().tracks;
        assert!(namen(&w) >= 99, "{bekannt}: nur noch {}", namen(&w));
        assert_eq!(da[..bekannt], ohne[..bekannt]);
        if bekannt > 52 {
            assert_eq!(da[..99], ohne[..99], "{bekannt}: der Rest rückt mit");
        }
    }
}

/// Neu gestartet, die Playlist wieder angetippt. `stunden`: So alt ist, was auf der Karte steht
async fn neu_gestartet(w: &mut Welt, stunden: u64) {
    w.p.app.stop_playing();
    w.ruhe(false).await;
    let datei = w.p.app.config.cache_dir.join("titel").join(format!("anzahl-{}.json", w.id));
    if let Ok(alt) = std::fs::read(&datei) {
        let mut v: Value = serde_json::from_slice(&alt).unwrap();
        v["geprueft"] = json!(crate::state::now_secs() - stunden * 3600);
        std::fs::write(&datei, serde_json::to_vec(&v).unwrap()).unwrap();
    }
    w.sp = Spieler { fremd: w.sp.fremd.clone(), zufall: false, ..Spieler::neu(&w.id, 1) };
    w.probe = Probe::neu();
    (w.p.app.current, w.p.app.now, w.p.app.titel) = (None, NowPlaying::default(), crate::titel::Titel::default());
}

/// Rückmeldung: „Beim ersten Laden wieder nur 81 Lieder“. Nach sechs Stunden galt das Gemerkte nicht mehr, und bis die
/// öffentliche Seite antwortete, zeigte die Box nur, was Soloist nennt
#[tokio::test(start_paused = true)]
async fn nach_sieben_stunden_steht_die_ganze_liste_gleich_da() {
    for stunden in [1, 7, 24 * 30] {
        let mut w = laeuft(1, Takt::Sofort).await;
        neu_gestartet(&mut w, stunden).await;
        // (langsam oder weg: Es kommt keine Antwort)
        seite::seiten(vec![]);
        w.p.app.play_item("f1", false, Screen::Home);
        melden(&mut w, lieder(1..=4), 0);
        assert_eq!((w.zeigt().tracks.len(), w.zeigt().counter, namen(&w)), (VIELE, format!("1 / {VIELE}"), 100), "sofort, {stunden} h");
        w.hintergrund().await;
        melden(&mut w, lieder(1..=81), 0);
        assert_eq!((w.zeigt().tracks.len(), w.zeigt().counter, namen(&w)), (VIELE, format!("1 / {VIELE}"), 100), "ohne Antwort, {stunden} h");
    }
}

/// Genau die Rückmeldung: Die öffentliche Seite antwortet nicht gleich, und das Gemerkte ist älter als sechs Stunden. Mit
/// dem alten Code standen hier 81 (Soloist nennt den laufenden und 80 kommende)
#[tokio::test(start_paused = true)]
async fn aelter_als_sechs_stunden_und_die_seite_antwortet_spaet() {
    let mut w = laeuft(1, Takt::Sofort).await;
    neu_gestartet(&mut w, 7).await;
    seite::seiten(vec![]);
    w.p.app.play_item("f1", false, Screen::Home);
    w.hintergrund().await;
    melden(&mut w, lieder(1..=81), 0);
    assert_eq!(w.zeigt().tracks.len(), VIELE, "die Seite antwortet noch nicht");
    seite::fremd(VIELE, Some("143"));
    tokio::time::sleep(Duration::from_secs(15)).await;
    w.hintergrund().await;
    melden(&mut w, lieder(1..=81), 0);
    assert_eq!((w.zeigt().tracks.len(), namen(&w)), (VIELE, 100), "jetzt schon");
}

/// Was Soloist beim Hören nennt, ist beim nächsten Mal noch da, auch nach einem Neustart
#[tokio::test(start_paused = true)]
async fn gelernte_namen_bleiben_auf_der_karte() {
    let mut w = laeuft(1, Takt::Sofort).await;
    melden(&mut w, lieder(1..=VIELE), 62);
    assert_eq!(namen(&w), VIELE);
    neu_gestartet(&mut w, 7).await;
    seite::fremd(VIELE, Some("143"));
    w.p.app.play_item("f1", false, Screen::Home);
    melden(&mut w, lieder(1..=4), 0);
    assert_eq!(namen(&w), VIELE, "gleich");
    w.hintergrund().await;
    melden(&mut w, lieder(1..=4), 0);
    assert_eq!(w.zeigt().tracks, lieder(1..=VIELE), "auch nachdem die Seite wieder nur 100 genannt hat");
}

/// Beim allerersten Mal antwortet nur die kleine Seite: Ihre 100 Namen gelten trotzdem
#[tokio::test(start_paused = true)]
async fn namen_auch_ohne_anzahl() {
    let mut w = Welt::neu(eigene(1), Lage::FremdLang { zufall: false }).await;
    seite::fremd(VIELE, None);
    w.p.app.play_item("f1", false, Screen::Home);
    w.hintergrund().await;
    melden(&mut w, lieder(1..=81), 0);
    assert_eq!(namen(&w), 100);
    assert_eq!(w.zeigt().counter, "1", "keine erfundene Gesamtzahl");
}

/// Die Playlist ist wirklich eine andere geworden: Dann gilt das Neue, und Altes bleibt nicht falsch stehen
#[tokio::test(start_paused = true)]
async fn geaenderte_playlist_zeigt_keine_alten_namen() {
    let mut w = laeuft(1, Takt::Sofort).await;
    let neu: Vec<String> = (1..=81).map(|n| format!("Neues {n}")).collect();
    melden(&mut w, neu.clone(), 0);
    let da = w.zeigt().tracks;
    assert_eq!(da[..81], neu);
    assert!(da[81..].iter().all(|t| t.ends_with(OHNE_NAMEN)), "{:?}", &da[81..84]);
}

type Aenderung = (&'static str, fn(&mut Vec<String>));

const AENDERUNGEN: [Aenderung; 9] = [
    ("vorn dazu", |l| l.insert(0, "Neu".into())),
    ("mitten dazu", |l| l.insert(l.len() / 2, "Neu".into())),
    ("hinten dazu", |l| l.push("Neu".into())),
    ("vorn weg", |l| drop(l.remove(0))),
    ("mitten weg", |l| drop(l.remove(l.len() / 2))),
    ("hinten weg", |l| drop(l.pop())),
    ("umsortiert", |l| l.reverse()),
    ("eins verschoben", |l| {
        let t = l.remove(l.len() - 5);
        l.insert(2, t);
    }),
    ("ausgetauscht", |l| *l = (1..=l.len()).map(|n| format!("Anderes {n}")).collect()),
];

/// Kein Platz trägt einen falschen Namen, und die Zahl stimmt. Ergebnis: so viele Namen sind bekannt
fn stimmt(w: &Welt, was: &str) -> usize {
    let da = w.zeigt().tracks;
    for (n, t) in da.iter().enumerate() {
        assert!(t.ends_with(OHNE_NAMEN) || w.sp.fremd.get(n) == Some(t), "{was}: Platz {n} heißt {t:?}, dort steht {:?}", w.sp.fremd.get(n));
    }
    assert_eq!(da.len(), w.sp.fremd.len(), "{was}");
    namen(w)
}

/// Eine fremde Playlist mit so vielen Liedern läuft
async fn fremde_mit(nr: u64, anzahl: usize) -> Welt {
    let mut w = Welt::neu(eigene(nr), Lage::FremdLang { zufall: false }).await;
    (w.sp.zufall, w.sp.fremd) = (false, lieder(1..=anzahl));
    seite::fremd_mit(&w.sp.fremd);
    w.p.app.play_item("f1", false, Screen::Home);
    w.ruhe(true).await;
    stimmt(&w, "am Anfang");
    w
}

/// Zwischen zwei Starts geändert, einmal nennt die Seite es schon, einmal ist sie weg
#[tokio::test(start_paused = true)]
async fn geaendert_zwischen_zwei_starts() {
    let mut nr = 0;
    for anzahl in [30, VIELE] {
        for (was, aendern) in AENDERUNGEN {
            for stunden in [1, 7] {
                nr += 1;
                let mut w = fremde_mit(nr, anzahl).await;
                neu_gestartet(&mut w, stunden).await;
                aendern(&mut w.sp.fremd);
                seite::fremd_mit(&w.sp.fremd);
                w.p.app.play_item("f1", false, Screen::Home);
                w.ruhe(true).await;
                let bekannt = stimmt(&w, &format!("{was}, {anzahl} Lieder, {stunden} h"));
                assert!(bekannt >= w.sp.fremd.len().min(100), "{was}, {anzahl}: nur {bekannt}");
            }
        }
    }
}

/// Während sie läuft geändert: Beim Antippen zählt das Lied. Es kommt das gewählte, oder die Box sagt, dass es fehlt
#[tokio::test(start_paused = true)]
async fn geaendert_waehrend_sie_laeuft() {
    let mut nr = 0;
    for anzahl in [30, VIELE] {
        for (was, aendern) in AENDERUNGEN {
            // (Soloist spielt weiter die alte Fassung, oder er lädt sie beim Antippen neu)
            for neu_laden in [false, true] {
                nr += 1;
                let was = format!("{was}, {anzahl} Lieder, neu geladen {neu_laden}");
                let mut w = fremde_mit(nr, anzahl).await;
                aendern(&mut w.sp.fremd);
                seite::fremd_mit(&w.sp.fremd);
                if neu_laden {
                    // (die Box kennt noch die alte Reihenfolge, Soloist schon die neue)
                    w.sp.lieder = w.sp.dort();
                    let mut alle: VecDeque<String> = w.sp.lieder.clone().into();
                    w.sp.jetzt = alle.pop_front().unwrap();
                    (w.sp.davor, w.sp.danach, w.sp.kennt) = (vec![], alle, 3);
                }
                let n = anzahl * 2 / 3;
                let soll = w.zeigt().tracks[n].clone();
                w.p.app.popups.lock().unwrap().clear();
                w.p.app.on_command(Command::Track(n)).await;
                w.ruhe(true).await;
                let gesagt = w.p.app.popups.lock().unwrap().iter().any(|p| p.contains("nicht mehr in der Playlist"));
                if w.sp.lieder.contains(&soll) {
                    assert_eq!((w.sp.jetzt.clone(), w.zeigt().track, w.sp.laut, gesagt), (soll.clone(), soll, 100, false), "{was}");
                    assert!(w.sp.spielt, "{was}");
                } else {
                    assert!(gesagt && !w.sp.spielt, "{was}: {soll} gibt es nicht mehr, es läuft {} ({})", w.sp.jetzt, w.sp.spielt);
                    assert_eq!(w.sp.laut, 100, "{was}");
                    stimmt(&w, &was);
                }
            }
        }
    }
}

/// Zwei Lieder heißen gleich: Angetippt ist das an seinem Platz
#[tokio::test(start_paused = true)]
async fn gleiche_namen_doppelt() {
    let mut w = fremde_mit(1, VIELE).await;
    w.sp.fremd[90] = "Lied 11".into();
    neu_gestartet(&mut w, 1).await;
    seite::fremd_mit(&w.sp.fremd);
    w.p.app.play_item("f1", false, Screen::Home);
    w.ruhe(true).await;
    for n in [90, 10, 90] {
        w.p.app.on_command(Command::Track(n)).await;
        w.ruhe(true).await;
        assert_eq!((w.sp.davor.len(), w.zeigt().track_index), (n, n));
        stimmt(&w, "doppelt");
    }
}

/// Eine eigene Playlist mit 120 Liedern, am Handy geändert: zwischen zwei Starts und während sie läuft
#[tokio::test(start_paused = true)]
async fn eigene_ueber_hundert_geaendert() {
    async fn lesen(w: &mut Welt) {
        w.ruhe(true).await;
        for _ in 0..8 {
            crate::spotify_api::pause_vorbei();
            w.p.app.suche.playlist_schritt().await;
        }
        // (die Box sieht alle zwei Sekunden nach, ob der Hintergrund fertig ist)
        tokio::time::sleep(Duration::from_secs(3)).await;
        w.ruhe(true).await;
    }
    let pfad = |w: &Welt| format!("/playlists/{}/items", w.id);
    type Handy = fn(&str);
    let handy: [(&str, Handy); 4] = [
        ("hinten dazu", |p| drop(crate::spotify_api::am_handy("POST", p, Some(json!({ "uris": ["spotify:track:Artist2Album1Lied200"] }))))),
        ("vorn weg", |p| drop(crate::spotify_api::am_handy("DELETE", p, Some(json!({ "items": [{ "uri": "spotify:track:Artist2Album1Lied2" }] }))))),
        ("das gewählte weg", |p| drop(crate::spotify_api::am_handy("DELETE", p, Some(json!({ "items": [{ "uri": "spotify:track:Artist2Album1Lied81" }] }))))),
        ("verschoben", |p| drop(crate::spotify_api::am_handy("PUT", p, Some(json!({ "range_start": 100, "insert_before": 3 }))))),
    ];
    let mut nr = 0;
    for (was, aendern) in handy {
        for laeuft in [false, true] {
            nr += 1;
            let mut w = Welt::neu(eigene(nr), Lage::Eigen).await;
            w.sp.zufall = false;
            let da = w.sp.dort();
            let mehr: Vec<String> = (1..=130).filter(|n| !da.contains(&format!("Lied {n}"))).map(|n| format!("spotify:track:Artist2Album1Lied{n}")).take(120 - da.len()).collect();
            for stueck in mehr.chunks(50) {
                crate::spotify_api::am_handy("POST", &pfad(&w), Some(json!({ "uris": stueck })));
            }
            let eintrag = w.eintrag.clone();
            w.zeit();
            crate::spotify_api::pause_vorbei();
            w.p.app.play_item(&eintrag, false, Screen::Home);
            lesen(&mut w).await;
            assert_eq!((w.sp.dort().len(), w.zeigt().tracks), (120, w.sp.dort()), "{was}: am Anfang");
            if !laeuft {
                w.p.app.stop_playing();
                w.ruhe(false).await;
                w.zeit();
            }
            aendern(&pfad(&w));
            if !laeuft {
                crate::spotify_api::pause_vorbei();
                w.p.app.play_item(&eintrag, false, Screen::Home);
                lesen(&mut w).await;
                assert_eq!(w.zeigt().tracks, w.sp.dort(), "{was}: neu gestartet");
            }
            for name in ["Lied 81", "Lied 40", "Lied 115"] {
                let Some(n) = w.zeigt().tracks.iter().position(|t| t == name) else { continue };
                w.p.app.on_command(Command::Track(n)).await;
                w.ruhe(true).await;
                assert_eq!((w.sp.jetzt.as_str(), w.zeigt().track.as_str(), w.sp.laut), (name, name, 100), "{was}, läuft {laeuft}");
            }
        }
    }
}

/// In der Diagnose steht nur ja, nein und eine Anzahl
#[test]
fn titelliste_in_der_diagnose_ohne_titel() {
    let e = crate::diagnose::ereignis::Ereignis::TitelListe { soloist: Some(true), seite: None, widersprueche: 3 };
    let v = serde_json::to_value(&e).unwrap();
    let text = v.to_string();
    assert!(text.contains("TITEL_LISTE") && text.contains(r#""soloist":true"#) && text.contains(r#""widersprueche":3"#) && !text.contains("seite"), "{text}");
}

/// Die öffentliche Seite nennt die Lieder in einer anderen Sprache als Soloist. Mit der Kennung ist es trotzdem dasselbe Lied:
/// Kein Name geht verloren, und die Box behauptet nicht, das Lied gebe es nicht mehr
#[tokio::test(start_paused = true)]
async fn andere_sprache_gleiche_kennung() {
    let mut w = Welt::neu(eigene(1), Lage::FremdLang { zufall: false }).await;
    w.sp.zufall = false;
    w.sp.nennt = Some(|lied| (lied.to_string(), format!("K{}", lied.rsplit(' ').next().unwrap())));
    let seite: Vec<String> = (1..=VIELE).map(|n| format!("Song {n}|K{n}")).collect();
    seite::fremd_mit(&seite);
    w.p.app.play_item("f1", false, Screen::Home);
    w.ruhe(true).await;
    assert_eq!((namen(&w), w.zeigt().tracks[0].as_str(), w.zeigt().tracks[95].as_str()), (100, "Lied 1", "Song 96"));
    w.p.app.popups.lock().unwrap().clear();
    w.p.app.on_command(Command::Track(95)).await;
    w.ruhe(true).await;
    assert_eq!((w.sp.jetzt.as_str(), w.zeigt().track.as_str(), w.sp.spielt), ("Lied 96", "Lied 96", true));
    assert!(w.p.app.popups.lock().unwrap().is_empty());
    let q = w.p.app.titel.quellen;
    assert_eq!((q.soloist, q.seite, q.widersprueche), (Some(true), Some(true), 0));
    assert_eq!(namen(&w), VIELE, "am Ziel kennt sie alle");
    // … und nach einem Neustart sind die Kennungen noch da
    neu_gestartet(&mut w, 1).await;
    w.sp.nennt = Some(|lied| (lied.to_string(), format!("K{}", lied.rsplit(' ').next().unwrap())));
    seite::seiten(vec![]);
    w.p.app.play_item("f1", false, Screen::Home);
    w.ruhe(false).await;
    assert_eq!(namen(&w), VIELE);
    assert_eq!(w.p.app.titel.quellen.widersprueche, 0);
}

/// Beim Hören ändert sich etwas vor dem laufenden Lied, und Soloist nennt es sofort: Kein alter Name bleibt falsch stehen
#[tokio::test(start_paused = true)]
async fn vor_dem_laufenden_lied_geaendert() {
    let faelle: [Aenderung; 6] = [
        ("vorn weg", |l| drop(l.remove(0))),
        ("mitten weg", |l| drop(l.remove(30))),
        ("vorn dazu", |l| l.insert(0, "Neu".into())),
        ("mitten dazu", |l| l.insert(30, "Neu".into())),
        ("ausgetauscht", |l| l[30] = "Neu".into()),
        ("verschoben", |l| {
            let t = l.remove(10);
            l.insert(40, t);
        }),
    ];
    let mut fehler = vec![];
    let mut nr = 0;
    for anzahl in [81, VIELE] {
        for (was, aendern) in faelle {
            // (hingekommen durch einen Tipp, oder Lied für Lied gehört)
            for getippt in [true, false] {
                nr += 1;
                let mut w = fremde_mit(nr, anzahl).await;
                // (sind es mehr vorige als Soloist nennt, sieht die Box davon nichts; siehe `aenderung_hinter_dem_ausschnitt`)
                w.sp.grenze = usize::MAX;
                if getippt {
                    w.p.app.on_command(Command::Track(60)).await;
                    w.ruhe(true).await;
                } else {
                    for _ in 0..60 {
                        w.sp.weiter();
                        w.sp.titel();
                        w.ruhe(true).await;
                    }
                }
                assert_eq!(w.sp.jetzt, "Lied 61");
                aendern(&mut w.sp.fremd);
                w.sp.lieder = w.sp.dort();
                let bei = w.sp.lieder.iter().position(|l| *l == w.sp.jetzt).unwrap();
                (w.sp.davor, w.sp.danach) = (w.sp.lieder[..bei].to_vec(), w.sp.lieder[bei + 1..].to_vec().into());
                // Das nächste Lied beginnt
                w.sp.weiter();
                w.sp.titel();
                w.ruhe(true).await;
                let da = w.zeigt();
                if was == "verschoben" && getippt || was == "vorn weg" || was == "vorn dazu" {
                    // Nicht zu unterscheiden: Fehlt das erste Lied, sieht es aus wie ein gekürzter Ausschnitt. Nennt Soloist vorn eins mehr, als
                    // die Box selbst gegangen ist, kann es ein Rest von vorher sein. Und nicht zu unterscheiden: Nach einem Sprung nennt Soloist das Gehörte vielleicht in der Reihenfolge des Hörens.
                    // Die Namen bleiben, wie sie waren; angetippt kommt trotzdem das gezeigte Lied
                    let soll = da.tracks[20].clone();
                    w.p.app.on_command(Command::Track(20)).await;
                    w.ruhe(true).await;
                    assert_eq!((&w.sp.jetzt, &w.zeigt().track, w.sp.laut), (&soll, &soll, 100), "{was}, {anzahl}");
                    continue;
                }
                let falsch: Vec<_> = da.tracks.iter().enumerate().filter(|(n, t)| !t.ends_with(OHNE_NAMEN) && w.sp.fremd.get(*n) != Some(t)).collect();
                let ende = (da.tracks.len(), da.track.as_str(), da.track_index);
                if !falsch.is_empty() || ende != (w.sp.fremd.len(), "Lied 62", bei + 1) || namen(&w) < 60 {
                    fehler.push(format!("{was}, {anzahl} Lieder, getippt {getippt}: {} falsch, {:?}, {ende:?}, {} bekannt", falsch.len(), falsch.first(), namen(&w)));
                }
            }
        }
    }
    assert!(fehler.is_empty(), "{}", fehler.join("\n"));
}

/// Soloist nennt nur ein Fenster, und die Änderung liegt davor: Die Box kann sie nicht sehen. Angetippt kommt trotzdem das
/// gezeigte Lied, oder die Box sagt, dass es fehlt
#[tokio::test(start_paused = true)]
async fn aenderung_hinter_dem_ausschnitt() {
    let mut nr = 0;
    for grenze in [10, 20, 50] {
        for (was, aendern) in AENDERUNGEN {
            for ziel in [5, 45, 90].into_iter().filter(|z| grenze == 20 || *z == 45) {
                nr += 1;
                let was = format!("{was}, Grenze {grenze}, Ziel {ziel}");
                let mut w = fremde_mit(nr, VIELE).await;
                w.sp.grenze = grenze;
                w.p.app.on_command(Command::Track(60)).await;
                w.ruhe(true).await;
                aendern(&mut w.sp.fremd);
                let Some(bei) = w.sp.dort().iter().position(|l| *l == w.sp.jetzt) else { continue };
                w.sp.lieder = w.sp.dort();
                (w.sp.davor, w.sp.danach) = (w.sp.lieder[..bei].to_vec(), w.sp.lieder[bei + 1..].to_vec().into());
                w.sp.weiter();
                w.sp.titel();
                w.ruhe(true).await;
                w.p.app.popups.lock().unwrap().clear();
                let soll = w.zeigt().tracks[ziel].clone();
                if soll.ends_with(OHNE_NAMEN) {
                    continue;
                }
                w.p.app.on_command(Command::Track(ziel)).await;
                w.ruhe(true).await;
                if was.starts_with("umsortiert") && !w.sp.spielt {
                    // (alles steht anderswo, weiter weg, als Soloist nennt: Dann sagt die Box, dass es gerade nicht kommt)
                    assert_eq!(w.p.app.popups.lock().unwrap().last().map(String::as_str), Some(super::super::super::NICHT_GESCHAFFT), "{was}");
                } else if w.sp.lieder.contains(&soll) {
                    assert_eq!((&w.sp.jetzt, &w.zeigt().track, w.sp.laut, w.sp.spielt), (&soll, &soll, 100, true), "{was}");
                    assert!(w.p.app.popups.lock().unwrap().is_empty(), "{was}");
                } else {
                    assert!(!w.sp.spielt && !w.p.app.popups.lock().unwrap().is_empty(), "{was}: {soll} gibt es nicht mehr");
                }
            }
        }
    }
}

/// Hinter dem hundertsten Lied kam eins dazu und eins fiel weg: Die Anzahl bleibt gleich, die öffentliche Seite verrät nichts. Beim
/// Antippen kommt trotzdem das gezeigte Lied, oder die Box sagt, dass es fehlt
#[tokio::test(start_paused = true)]
async fn hinten_geaendert_und_gleich_viele() {
    for (nr, n) in [(1, 110), (2, 125), (3, 129), (4, 135), (5, 142)] {
        let mut w = laeuft(nr, Takt::Sofort).await;
        melden(&mut w, lieder(1..=VIELE), 62);
        assert_eq!(namen(&w), VIELE);
        neu_gestartet(&mut w, 1).await;
        w.sp.fremd.remove(129);
        w.sp.fremd.insert(119, "Neu".into());
        seite::fremd_mit(&w.sp.fremd);
        w.p.app.play_item("f1", false, Screen::Home);
        w.ruhe(true).await;
        let soll = w.zeigt().tracks[n].clone();
        w.p.app.popups.lock().unwrap().clear();
        w.p.app.on_command(Command::Track(n)).await;
        w.ruhe(true).await;
        let gesagt = w.p.app.popups.lock().unwrap().iter().any(|p| p.contains("nicht mehr in der Playlist"));
        if w.sp.lieder.contains(&soll) || soll.ends_with(OHNE_NAMEN) {
            assert!(w.sp.spielt && !gesagt && w.sp.laut == 100, "{soll}");
            assert!(w.sp.jetzt == soll || soll.ends_with(OHNE_NAMEN), "getippt {soll}, es läuft {}", w.sp.jetzt);
        } else {
            assert!(gesagt && !w.sp.spielt, "{soll} gibt es nicht mehr, es läuft {}", w.sp.jetzt);
        }
    }
}

/// Strom weg beim Speichern: Eine leere oder halbe Datei auf der Karte stört nicht, die Liste kommt neu
#[tokio::test(start_paused = true)]
async fn kaputte_datei_auf_der_karte() {
    let mut w = laeuft(1, Takt::Sofort).await;
    for kaputt in ["", "{\"anzahl\":143,\"namen\":[\"Lied 1", "[]", "{\"anzahl\":-1,\"geprueft\":0}"] {
        neu_gestartet(&mut w, 1).await;
        let datei = w.p.app.config.cache_dir.join("titel").join(format!("anzahl-{}.json", w.id));
        assert!(datei.exists());
        std::fs::write(&datei, kaputt).unwrap();
        seite::fremd(VIELE, Some("143"));
        w.p.app.play_item("f1", false, Screen::Home);
        w.ruhe(true).await;
        assert!(stimmt(&w, kaputt) >= 100, "{kaputt:?}");
    }
}

/// Zehnmal dieselbe Playlist gestartet: je Start höchstens einmal nachgesehen, und ohne Neues bleibt die Karte in Ruhe
#[tokio::test(start_paused = true)]
async fn zehn_starts_schonen_seite_und_karte() {
    let mut w = laeuft(1, Takt::Sofort).await;
    melden(&mut w, lieder(1..=VIELE), 62);
    let datei = w.p.app.config.cache_dir.join("titel").join(format!("anzahl-{}.json", w.id));
    let mut gefragt = (0, 0);
    for _ in 0..10 {
        neu_gestartet(&mut w, 1).await;
        seite::fremd_mit(&w.sp.fremd);
        w.p.app.play_item("f1", false, Screen::Home);
        w.ruhe(true).await;
        gefragt = (gefragt.0 + seite::gefragt(), gefragt.1 + seite::kopf_gefragt());
        let vorher = std::fs::metadata(&datei).unwrap().modified().unwrap();
        for _ in 0..60 {
            melden(&mut w, lieder(1..=81), 0);
        }
        assert_eq!(std::fs::metadata(&datei).unwrap().modified().unwrap(), vorher, "nichts Neues, nichts geschrieben");
    }
    println!("GEFRAGT {gefragt:?}");
    assert!(gefragt.0 <= 10 && gefragt.1 <= 10, "{gefragt:?}");
}
