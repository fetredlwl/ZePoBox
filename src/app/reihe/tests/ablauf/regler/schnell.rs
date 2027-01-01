//! Nur schnelle Tipps: 2 bis 5 kurz nacheinander, dazwischen Weiter, Zurück, Zufall und die Kachel noch einmal. Danach muss
//! das zuletzt angetippte Lied laufen und alles Gezeigte stimmen. Rotes wird von selbst gekürzt.
//! `SCHNELL=1000 cargo test schnelle_tipps`, `SCHNELL_AB=1000` beginnt weiter hinten, `SCHNELL_NR=17` spielt nur eine.
//! `SCHNELL_GRUPPE=a` (nur Tipps), `b` (mit Weiter, Zurück, Pause), `c` (mit Zufall), `d` (ein Tipp in Ruhe, lange Listen),
//! ohne: alles gemischt. Für eine Version müssen FALSCHES LIED und BLEIBT STEHEN null sein

use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tut {
    /// Auf diese Zeile (Rest beim Teilen durch die Zahl der Zeilen)
    Tipp(usize),
    Weiter,
    Zurueck,
    Zufall,
    Kachel,
    Pause,
    /// Radio antippen (Podcast und Hörbuch ohne Spotify gehen denselben Weg)
    Radio,
    /// Eine andere Spotify-Playlist antippen
    Andere,
    /// Den Player beenden
    Stopp,
    /// Die Box aus- und wieder einschalten. Soloist mischt noch vom letzten Mal
    AusAn,
}

/// Erst warten (Schritte zu 0,15 s; `RUHE`: bis nichts mehr geschieht), dann das tun
#[derive(Debug, Clone, Copy, PartialEq)]
struct Zug(usize, Tut);

const RUHE: usize = usize::MAX;

/// Die beiden Tests hier nacheinander: Dieselbe Startzahl hat denselben Ordner
static NACHEINANDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Debug, Clone)]
struct Plan {
    nr: u64,
    lange_fremde: Option<usize>,
    r: Regler,
    zuege: Vec<Zug>,
}

/// Eine Gruppe allein. In b und c kommt die Taste, während der Sprung noch läuft
fn plan_gruppe(nr: u64, gruppe: char) -> Plan {
    let mut p = plan(nr);
    let mut w = Wuerfel(nr.wrapping_mul(15_485_863) ^ u64::from(u32::from(gruppe)));
    w.wurf(9);
    p.zuege.clear();
    if gruppe == 'd' {
        p.lange_fremde = Some([45, 81, 200][(nr % 3) as usize]);
        p.zuege = (0..6).map(|_| Zug(RUHE, Tut::Tipp(w.wurf(5000)))).collect();
        return p;
    }
    let abstand = |w: &mut Wuerfel| if w.prozent(35) { 0 } else { w.wurf(21) };
    for _ in 0..6 {
        p.zuege.push(Zug(RUHE, Tut::Tipp(w.wurf(5000))));
        for _ in 0..1 + w.wurf(4) {
            let taste = match gruppe {
                'b' => Some([Tut::Weiter, Tut::Zurueck, Tut::Pause][w.wurf(3)]),
                'c' => Some(Tut::Zufall),
                _ => None,
            };
            if let Some(taste) = taste.filter(|_| w.prozent(60)) {
                p.zuege.push(Zug(w.wurf(7), taste));
            }
            p.zuege.push(Zug(abstand(&mut w), Tut::Tipp(w.wurf(5000))));
        }
        if gruppe == 'c' && w.prozent(30) {
            p.zuege.push(Zug(w.wurf(7), Tut::Zufall));
        }
    }
    p
}

fn plan(nr: u64) -> Plan {
    let mut w = Wuerfel(nr.wrapping_mul(104_729) ^ 0x5C_11E1);
    w.wurf(9);
    let vorige = if nr % 2 == 0 { Vorige::Playlist } else { Vorige::Gehoert };
    let takt = [Takt::Langsam, Takt::Langsam, Takt::Sofort, Takt::Voraus][w.wurf(4)];
    let r = Regler { vorige, takt, meldet: w.prozent(30), ..NORMAL };
    let lange_fremde = if w.prozent(5) { Some(143) } else if w.prozent(25) { Some(45) } else { None };
    let mut zuege = vec![];
    for _ in 0..6 {
        let tipps = 2 + w.wurf(4);
        for n in 0..tipps {
            // (oft ganz ohne Pause)
            let abstand = |w: &mut Wuerfel| if w.prozent(35) { 0 } else { w.wurf(21) };
            if n > 0 && w.prozent(30) {
                let was = [Tut::Weiter, Tut::Weiter, Tut::Zurueck, Tut::Zurueck, Tut::Zufall, Tut::Kachel][w.wurf(6)];
                zuege.push(Zug(abstand(&mut w), was));
            }
            zuege.push(Zug(if n == 0 { RUHE } else { abstand(&mut w) }, Tut::Tipp(w.wurf(5000))));
        }
    }
    Plan { nr, lange_fremde, r, zuege }
}

impl Welt {
    /// So viele Schritte zu 0,15 s vergehen
    async fn schritte(&mut self, n: usize) {
        let stellen = |w: &mut Welt| {
            while let Ok(c) = w.rx.try_recv() {
                if std::env::var("NACHRICHTEN").is_ok() {
                    println!("      Box: {c:?}");
                }
                for v in w.probe.befehl(c) {
                    w.auftrag(v);
                }
            }
            while let Some(e) = w.probe.ereignis() {
                w.p.app.on_event(e);
            }
        };
        stellen(self);
        for _ in 0..n {
            while let Some(m) = self.sp.antworten.pop_front() {
                let out = self.probe.meldung(&m);
                mitschreiben(&m, &out);
                out.into_iter().for_each(|v| self.auftrag(v));
                stellen(self);
            }
            self.sp.hoeren();
            self.hintergrund().await;
            for v in self.probe.warten(150) {
                self.auftrag(v);
            }
            if let Some(m) = self.sp.spaeter.pop_front() {
                self.sp.antworten.push_back(m);
            }
            while let Some(v) = self.sp.auftraege.pop_front() {
                self.sp.befehl(&v);
                if v["command"].as_str().is_some_and(|c| c.starts_with("skip")) {
                    break;
                }
            }
            stellen(self);
        }
    }
}

async fn start(p: &Plan) -> Welt {
    if let Some(n) = p.lange_fremde {
        return fremde(p.nr, p.r, lieder(n)).await;
    }
    let mut w = Welt::neu(lang::eigene(p.nr), Lage::Eigen).await;
    einstellen(&mut w, p.r);
    (w.doppelt, w.sp.takt) = (false, Takt::Sofort);
    let eintrag = w.eintrag.clone();
    w.p.app.play_item(&eintrag, false, Screen::Home);
    w.ruhe(false).await;
    w.sp.takt = p.r.takt;
    w.p.app.popups.lock().unwrap().clear();
    w
}

/// Was nach dem letzten Tipp nicht stimmt, das Schlimmste zuerst
fn falsch(w: &Welt, soll: &Option<String>, spielt: bool) -> Vec<String> {
    let z = w.zeigt();
    let (jetzt, viele) = (&w.sp.jetzt, w.sp.lieder.len());
    let mut f = vec![];
    if let Some(s) = soll && s != jetzt {
        f.push(format!("FALSCHES LIED: es läuft {jetzt}, angetippt war {s}"));
    }
    if spielt && (!w.sp.spielt || w.sp.laut != 100) {
        f.push(format!("BLEIBT STEHEN: spielt {}, laut {}, {:?}", w.sp.spielt, w.sp.laut, w.p.app.now.status));
    }
    let hinweise = w.p.app.popups.lock().unwrap().clone();
    if !hinweise.is_empty() {
        f.push(format!("ANZEIGE Hinweis: {hinweise:?}"));
    }
    if w.sp.spielt && w.p.app.now.status != Status::Playing {
        f.push(format!("ANZEIGE Zustand: {:?}, aber es spielt", w.p.app.now.status));
    }
    if z.track != *jetzt {
        f.push(format!("ANZEIGE Name: oben steht {}, es läuft {jetzt}", z.track));
    }
    if z.track_index == usize::MAX {
        f.push("ANZEIGE ohne Nummer".into());
    } else if z.tracks.get(z.track_index).is_none_or(|t| t != jetzt && !t.ends_with(OHNE_NAMEN)) {
        f.push(format!("ANZEIGE Nummer: markiert ist {:?}, es läuft {jetzt}", z.tracks.get(z.track_index)));
    }
    if z.counter.split_once(" / ").is_some_and(|(_, von)| von != viele.to_string()) || z.tracks.len() > viele {
        f.push(format!("ANZEIGE Länge: Zahl {:?}, {} Zeilen, es sind {viele}", z.counter, z.tracks.len()));
    }
    if !w.p.app.shuffle {
        let n = z.tracks.iter().enumerate().filter(|(n, t)| !t.ends_with(OHNE_NAMEN) && w.sp.lieder.get(*n) != Some(t)).count();
        if n > 0 {
            f.push(format!("ANZEIGE Namen: {n} falsch"));
        }
        if w.sp.fremd.is_empty() && z.tracks.len() < viele {
            f.push(format!("ANZEIGE Länge: {} Zeilen, es sind {viele}", z.tracks.len()));
        }
    }
    f
}

/// Der erste Fehler beim Hören und der erste, bei dem nur die Anzeige falsch ist: nach wie vielen Zügen, und was
async fn spiele(p: &Plan, laut: bool) -> Vec<(usize, Vec<String>)> {
    let mut funde: Vec<(usize, Vec<String>)> = vec![];
    let mut w = start(p).await;
    let mut soll: Option<String> = None;
    // (nach „Pause“ darf es still sein, bis wieder etwas angetippt wird)
    let mut spielt = true;
    let vorher = falsch(&w, &None, true);
    if !vorher.is_empty() {
        return vec![(0, vorher)];
    }
    if laut {
        println!("{} Lieder, {:?}", w.sp.lieder.len(), p.r);
    }
    for (i, Zug(pause, tut)) in p.zuege.iter().enumerate() {
        if *pause != RUHE {
            w.schritte(*pause).await;
        }
        let liste = w.zeigt().tracks;
        let mut was = format!("{tut:?}");
        spielt = match tut {
            Tut::Pause | Tut::Radio | Tut::Stopp | Tut::AusAn => false,
            Tut::Tipp(_) | Tut::Kachel | Tut::Andere => true,
            _ => spielt,
        };
        match tut {
            Tut::Tipp(_) if liste.is_empty() => was = "Tipp ins Leere".into(),
            Tut::Tipp(n) => {
                let n = n % liste.len();
                soll = if !liste[n].ends_with(OHNE_NAMEN) { Some(liste[n].clone()) } else if w.p.app.shuffle { None } else { w.sp.lieder.get(n).cloned() };
                was = format!("Tipp auf Zeile {} {:?}", n + 1, liste[n]);
                w.p.app.on_command(Command::Track(n)).await;
            }
            Tut::Weiter => {
                soll = None;
                w.p.app.on_command(Command::Next).await;
            }
            Tut::Zurueck => {
                soll = None;
                w.sp.pos = 0;
                w.p.app.on_command(Command::Prev).await;
            }
            Tut::Pause => w.p.app.on_command(Command::TogglePlay).await,
            // (das Lied bleibt)
            Tut::Zufall => w.p.app.on_command(Command::Shuffle).await,
            Tut::Kachel => {
                soll = None;
                if p.lange_fremde.is_none() {
                    w.sp.fremd.clear();
                }
                let eintrag = w.eintrag.clone();
                w.p.app.play_item(&eintrag, false, Screen::Home);
            }
            Tut::Radio | Tut::Andere => {
                soll = None;
                let radio = *tut == Tut::Radio;
                let mut neu = w.p.app.media.items[0].clone();
                neu.id = if radio { "radio" } else { "andere" }.into();
                neu.source = if radio { Source::Radio { stream: "http://127.0.0.1/r".into() } } else { Source::Spotify { uri: "spotify:playlist:Andere".into() } };
                w.p.app.media.items.push(neu.clone());
                if !radio {
                    w.sp.fremd = (1..=20).map(|n| format!("Anderes {n}")).collect();
                    seite::fremd_mit(&w.sp.fremd);
                }
                w.p.app.play_item(&neu.id, false, Screen::Home);
            }
            Tut::Stopp => {
                soll = None;
                w.p.app.stop_playing();
            }
            Tut::AusAn => {
                soll = None;
                let bisher = std::mem::take(&mut w.sp.gehoert_laut);
                let war = w.sp.zufall;
                w.aus_und_an(p.r).await;
                (w.sp.zufall, w.sp.takt, w.sp.gehoert_laut) = (war, p.r.takt, bisher);
            }
        }
        if laut {
            // (bis zu diesem Zug, samt den Hinweisen, die seit der letzten Ruhe kamen)
            let hinweise = w.p.app.popups.lock().unwrap().len();
            println!("     zu hören: {:?}, Hinweise {hinweise}", std::mem::take(&mut w.sp.gehoert_laut).iter().map(|(l, n)| format!("{l} {:.1} s", *n as f64 * 0.15)).collect::<Vec<_>>());
            println!("  nach {} {was}", if *pause == RUHE { "Ruhe".into() } else { format!("{:.2} s", *pause as f64 * 0.15) });
        }
        if p.zuege.get(i + 1).is_none_or(|z| z.0 == RUHE) {
            // (alte Befehle, die erst nach der Ankunft wirken, schoben schon zum falschen Lied: noch 21 s zusehen)
            w.treiben().await;
            w.schritte(140).await;
            w.treiben().await;
            let f = falsch(&w, &soll, spielt);
            if laut {
                let z = w.zeigt();
                println!("     zu hören: {:?}, Hinweise {}", std::mem::take(&mut w.sp.gehoert_laut).iter().map(|(l, n)| format!("{l} {:.1} s", *n as f64 * 0.15)).collect::<Vec<_>>(), w.p.app.popups.lock().unwrap().len());
                println!("  -> läuft {:?}, oben {:?}, Zahl {:?}, {} Zeilen, Zufall {}: {f:?}", w.sp.jetzt, z.track, z.counter, z.tracks.len(), w.p.app.shuffle);
            }
            if !f.is_empty() && !funde.iter().any(|(_, g)| nur_anzeige(g) == nur_anzeige(&f)) {
                let schluss = !nur_anzeige(&f);
                funde.push((i + 1, f));
                if schluss {
                    return funde;
                }
            }
            w.p.app.popups.lock().unwrap().clear();
        }
    }
    funde
}

fn nur_anzeige(f: &[String]) -> bool {
    f[0].starts_with("ANZEIGE")
}

/// In einem eigenen Faden: Dort gehört alles Erfundene nur dieser Abfolge
fn allein(p: &Plan, laut: bool) -> Vec<(usize, Vec<String>)> {
    let p2 = p.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap();
        rt.block_on(spiele(&p2, laut))
    })
    .join()
    .unwrap_or_else(|_| vec![(p.zuege.len(), vec!["ABSTURZ".into()])])
}

fn art(f: &[String]) -> String {
    f[0].split(':').next().unwrap().to_string()
}

/// Züge weglassen und Pausen kürzen, solange derselbe Fehler bleibt
fn kuerzen(mut p: Plan, bis: usize, was: &str) -> (Plan, Vec<String>) {
    p.zuege.truncate(bis);
    let mut f = vec![format!("{was}: nur mit den Zügen danach")];
    let mut wieder = true;
    while std::mem::take(&mut wieder) {
        let mut i = 0;
        while i < p.zuege.len() {
            let mut q = p.clone();
            let weg = q.zuege.remove(i);
            if weg.0 == RUHE && let Some(n) = q.zuege.get_mut(i) {
                n.0 = RUHE;
            }
            match allein(&q, false).into_iter().find(|(_, n)| art(n) == was) {
                Some((b, neu)) => {
                    q.zuege.truncate(b);
                    (p, f, wieder) = (q, neu, true);
                }
                _ => i += 1,
            }
        }
        for i in 0..p.zuege.len() {
            for kurz in [0, 1, 5] {
                if p.zuege.get(i).is_some_and(|z| z.0 != RUHE && z.0 > kurz) {
                    let mut q = p.clone();
                    q.zuege[i].0 = kurz;
                    if let Some((b, neu)) = allein(&q, false).into_iter().find(|(_, n)| art(n) == was) {
                        q.zuege.truncate(b);
                        (p, f, wieder) = (q, neu, true);
                    }
                }
            }
        }
    }
    (p, f)
}

/// Welche Startzahlen rot sind, nach Art
fn suchen(gruppe: Option<char>, ab: u64, viele: u64, kurz: bool) -> BTreeMap<String, Vec<(usize, u64)>> {
    let naechste = std::sync::atomic::AtomicU64::new(ab);
    let rot = std::sync::Mutex::new(BTreeMap::<String, Vec<(usize, u64)>>::new());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                loop {
                    let nr = naechste.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if nr >= ab + viele {
                        return;
                    }
                    let p = gruppe.map_or_else(|| plan(nr), |g| plan_gruppe(nr, g));
                    for (bis, f) in allein(&p, false) {
                        let was = art(&f);
                        // (von jeder Art die ersten, sonst dauert es zu lange)
                        let schon = rot.lock().unwrap().get(&was).map_or(0, Vec::len);
                        let (k, g) = if kurz && schon < 10 { kuerzen(p.clone(), bis, &was) } else { (p.clone(), f.clone()) };
                        println!("ROT {nr} | {was} | {} Züge | {:?} {:?} meldet {} fremd {:?} | {:?} | {g:?} | Gruppe {}", k.zuege.len(), k.r.vorige, k.r.takt, k.r.meldet, k.lange_fremde, k.zuege, gruppe.unwrap_or('-'));
                        rot.lock().unwrap().entry(was).or_default().push((k.zuege.len(), nr));
                    }
                }
            });
        }
    });
    let mut rot = rot.into_inner().unwrap();
    rot.values_mut().for_each(|v| v.sort());
    let zahl = |k: &str| {
        let mut n: Vec<u64> = rot.iter().filter(|(a, _)| a.starts_with(k)).flat_map(|(_, v)| v.iter().map(|x| x.1)).collect();
        n.sort();
        n.dedup();
        n.len()
    };
    println!("SCHNELL Gruppe {} | {viele} ab {ab} | falsches Lied {} | bleibt stehen {} | nur Anzeige {} | Absturz {}", gruppe.unwrap_or('-'), zahl("FALSCHES LIED"), zahl("BLEIBT STEHEN"), zahl("ANZEIGE"), zahl("ABSTURZ"));
    rot
}

#[test]
fn schnelle_tipps() {
    let _einer = NACHEINANDER.lock().unwrap_or_else(|e| e.into_inner());
    let zahl = |k: &str| std::env::var(k).ok().and_then(|n| n.parse::<u64>().ok());
    let gruppen: Vec<Option<char>> = match std::env::var("SCHNELL_GRUPPE") {
        Ok(g) => g.chars().map(Some).collect(),
        Err(_) => vec![None],
    };
    if let Some(nr) = zahl("SCHNELL_NR") {
        let mut p = gruppen[0].map_or_else(|| plan(nr), |g| plan_gruppe(nr, g));
        // (nur diese Züge, so wie die Zeile „ROT“ sie nennt: „R Tipp 3544, 0 Zufall“)
        if let Ok(z) = std::env::var("SCHNELL_ZUEGE") {
            let tut = |z: &[&str]| match z[1] {
                "Tipp" => Tipp(z[2].parse().unwrap()),
                "Weiter" => Weiter,
                "Zurueck" => Zurueck,
                "Zufall" => Zufall,
                "Pause" => Pause,
                "Radio" => Radio,
                "Andere" => Andere,
                "Stopp" => Stopp,
                "AusAn" => AusAn,
                _ => Kachel,
            };
            p.zuege = z.split(", ").map(|z| z.split(' ').collect::<Vec<_>>()).map(|z| Zug(z[0].parse().unwrap_or(RUHE), tut(&z))).collect();
        }
        let f = allein(&p, true);
        return assert!(f.is_empty(), "{f:?}");
    }
    let (ab, viele) = (zahl("SCHNELL_AB").unwrap_or(0), zahl("SCHNELL").unwrap_or(40));
    let rot: Vec<_> = gruppen.into_iter().map(|g| (g, suchen(g, ab, viele, zahl("SCHNELL").is_some()))).filter(|(_, r)| !r.is_empty()).collect();
    assert!(rot.is_empty(), "{rot:?}");
}

/// Startzahl, lange fremde, vorige, Takt, `meldet`, Züge
type Fest = (u64, Option<usize>, Vorige, Takt, bool, &'static [(usize, Tut)]);
use Tut::*;
/// Die gekürzten Abfolgen, die am 31.12.2026 rot waren
#[rustfmt::skip]
const GEFUNDEN: &[Fest] = &[
    // BLEIBT STEHEN: Zufall und gleich ein Tipp, als die Liste eben erst neu begonnen hatte
    (9056, None, Vorige::Playlist, Takt::Langsam, true, &[(RUHE, Zufall), (18, Tipp(4835)), (0, Zufall), (RUHE, Tipp(2128)), (2, Zufall), (0, Tipp(1048))]),
    // BLEIBT STEHEN: nach dem Hinweis dieselbe Zeile noch einmal
    (5106, None, Vorige::Playlist, Takt::Langsam, false, &[(RUHE, Zufall), (5, Tipp(2972)), (0, Zufall), (2, Tipp(1683)), (0, Zufall), (4, Tipp(1111)), (0, Tipp(1980)), (200, Tipp(0)), (200, Tipp(0))]),
    // ANZEIGE Länge
    (1, None, Vorige::Gehoert, Takt::Langsam, false, &[(RUHE, Tipp(4938)), (0, Zufall), (0, Tipp(4348))]),
    // FALSCHES LIED
    (5, None, Vorige::Gehoert, Takt::Voraus, true, &[(RUHE, Tipp(3173)), (0, Zurueck), (0, Tipp(4980))]),
    // ANZEIGE Länge
    (2, None, Vorige::Playlist, Takt::Langsam, false, &[(RUHE, Tipp(3425)), (0, Zufall), (0, Tipp(4363))]),
    // FALSCHES LIED
    (9, Some(143), Vorige::Gehoert, Takt::Langsam, false, &[(RUHE, Tipp(1455)), (0, Zurueck), (0, Tipp(1473))]),
    // ANZEIGE Länge
    (8, None, Vorige::Playlist, Takt::Voraus, false, &[(RUHE, Tipp(3871)), (0, Tipp(3828)), (0, Zufall)]),
    // FALSCHES LIED
    (1, None, Vorige::Gehoert, Takt::Langsam, false, &[(RUHE, Tipp(4938)), (0, Zufall)]),
    // ANZEIGE Länge
    (16, Some(45), Vorige::Playlist, Takt::Langsam, false, &[(RUHE, Tipp(3315)), (0, Zufall), (0, Tipp(157))]),
    // FALSCHES LIED
    (29, None, Vorige::Gehoert, Takt::Langsam, false, &[(RUHE, Tipp(3974)), (8, Tipp(3368)), (0, Weiter), (0, Tipp(1228))]),
    // FALSCHES LIED
    (22, None, Vorige::Playlist, Takt::Voraus, true, &[(RUHE, Tipp(4406)), (0, Zufall)]),
    // ANZEIGE Länge
    (28, None, Vorige::Playlist, Takt::Sofort, false, &[(RUHE, Tipp(4015)), (0, Zufall), (0, Tipp(3385))]),
    // FALSCHES LIED
    (37, Some(45), Vorige::Gehoert, Takt::Langsam, true, &[(RUHE, Tipp(1964)), (0, Zufall)]),
    // FALSCHES LIED
    (41, Some(45), Vorige::Gehoert, Takt::Langsam, false, &[(RUHE, Tipp(1113)), (0, Zufall)]),
    // ANZEIGE Länge
    (43, Some(45), Vorige::Gehoert, Takt::Sofort, false, &[(RUHE, Tipp(2637)), (0, Zufall), (1, Tipp(3104))]),
    // FALSCHES LIED
    (45, Some(45), Vorige::Gehoert, Takt::Langsam, false, &[(RUHE, Tipp(84)), (0, Zufall)]),
    // ANZEIGE Länge
    (49, None, Vorige::Gehoert, Takt::Sofort, true, &[(RUHE, Tipp(911)), (RUHE, Tipp(4452)), (0, Zufall)]),
    // FALSCHES LIED
    (47, None, Vorige::Gehoert, Takt::Langsam, false, &[(RUHE, Tipp(2959)), (RUHE, Tipp(1180)), (0, Zufall), (0, Tipp(210))]),
    // ANZEIGE Länge
    (52, None, Vorige::Playlist, Takt::Langsam, false, &[(RUHE, Tipp(636)), (RUHE, Tipp(845)), (0, Zufall), (0, Tipp(1579))]),
    // FALSCHES LIED
    (49, None, Vorige::Gehoert, Takt::Sofort, true, &[(RUHE, Tipp(911)), (RUHE, Tipp(4452)), (0, Zufall), (RUHE, Tipp(1770))]),
    // FALSCHES LIED
    (54, Some(45), Vorige::Playlist, Takt::Langsam, true, &[(RUHE, Tipp(3369)), (0, Zufall)]),
    // ANZEIGE Länge
    (57, None, Vorige::Gehoert, Takt::Voraus, true, &[(RUHE, Zufall), (RUHE, Zufall), (RUHE, Tipp(322)), (RUHE, Tipp(2793)), (0, Zufall)]),
    // ANZEIGE Länge
    (68, None, Vorige::Playlist, Takt::Langsam, false, &[(RUHE, Tipp(873)), (0, Zufall), (0, Tipp(3645))]),
    // BLEIBT STEHEN
    (59, None, Vorige::Gehoert, Takt::Voraus, false, &[(RUHE, Zufall), (RUHE, Zufall), (RUHE, Zufall), (0, Tipp(1064)), (0, Tipp(4680)), (5, Tipp(3597))]),
    // ANZEIGE Länge
    (56, Some(45), Vorige::Playlist, Takt::Sofort, true, &[(RUHE, Tipp(2490)), (1, Tipp(2862)), (0, Zufall), (0, Tipp(1594))]),
    // ANZEIGE Länge
    (46, Some(45), Vorige::Playlist, Takt::Voraus, true, &[(RUHE, Tipp(4521)), (0, Zurueck)]),
    // BLEIBT STEHEN
    (104, None, Vorige::Playlist, Takt::Voraus, true, &[(RUHE, Tipp(1865)), (2, Tipp(237)), (0, Tipp(1605)), (0, Zufall), (0, Tipp(1401)), (RUHE, Tipp(18))]),
    // BLEIBT STEHEN
    (196, None, Vorige::Playlist, Takt::Sofort, false, &[(RUHE, Tipp(787)), (0, Weiter)]),
    // ANZEIGE Hinweis
    (177, None, Vorige::Gehoert, Takt::Voraus, false, &[(RUHE, Tipp(1062)), (0, Tipp(4375)), (4, Zufall), (RUHE, Tipp(2448)), (0, Tipp(1787))]),
    // ANZEIGE Hinweis
    (200, Some(45), Vorige::Playlist, Takt::Sofort, false, &[(RUHE, Tipp(4355)), (RUHE, Tipp(3242)), (1, Tipp(2587)), (0, Zufall), (0, Tipp(4090)), (RUHE, Tipp(3415)), (0, Tipp(422))]),
    // BLEIBT STEHEN
    (219, Some(143), Vorige::Gehoert, Takt::Langsam, true, &[(RUHE, Tipp(3705)), (0, Zufall), (0, Tipp(965)), (RUHE, Tipp(3982))]),
    // ANZEIGE Hinweis
    (203, None, Vorige::Gehoert, Takt::Langsam, false, &[(RUHE, Tipp(3894)), (RUHE, Tipp(3088)), (3, Zufall), (3, Tipp(3069)), (10, Tipp(1415)), (0, Tipp(1557))]),
    // BLEIBT STEHEN
    (233, None, Vorige::Gehoert, Takt::Sofort, false, &[(RUHE, Tipp(3139)), (0, Tipp(3576)), (RUHE, Tipp(2819)), (0, Tipp(4464)), (RUHE, Tipp(2877)), (RUHE, Tipp(4995)), (0, Zufall), (1, Tipp(1111))]),
    // ANZEIGE Hinweis
    (260, None, Vorige::Playlist, Takt::Sofort, false, &[(RUHE, Tipp(1090)), (0, Zufall), (1, Tipp(2829)), (RUHE, Tipp(4571)), (0, Tipp(3643))]),
    // ANZEIGE Hinweis
    (269, None, Vorige::Gehoert, Takt::Langsam, true, &[(RUHE, Tipp(2431)), (0, Zufall), (5, Tipp(1638)), (0, Tipp(4881))]),
    // ANZEIGE Hinweis
    (265, None, Vorige::Gehoert, Takt::Voraus, false, &[(RUHE, Tipp(2959)), (0, Zufall), (0, Tipp(2303)), (0, Tipp(210)), (RUHE, Tipp(4341)), (0, Tipp(305))]),
    // BLEIBT STEHEN
    (289, None, Vorige::Gehoert, Takt::Langsam, false, &[(RUHE, Tipp(2343)), (0, Weiter)]),
    // ANZEIGE Hinweis
    (266, None, Vorige::Playlist, Takt::Voraus, true, &[(RUHE, Tipp(4916)), (0, Zufall), (RUHE, Tipp(4237)), (0, Tipp(4058))]),
    // ANZEIGE Hinweis
    (318, None, Vorige::Playlist, Takt::Sofort, true, &[(RUHE, Tipp(3734)), (0, Zufall), (1, Tipp(1991)), (0, Tipp(890))]),
    // ANZEIGE Hinweis
    (429, Some(45), Vorige::Gehoert, Takt::Langsam, false, &[(RUHE, Tipp(1111)), (0, Zufall), (0, Tipp(1043)), (6, Tipp(2916)), (2, Weiter), (1, Tipp(3691)), (RUHE, Tipp(2858)), (0, Tipp(2936))]),
    // BLEIBT STEHEN
    (545, None, Vorige::Gehoert, Takt::Sofort, false, &[(RUHE, Tipp(4363)), (RUHE, Tipp(4566)), (0, Tipp(3643)), (0, Zufall), (RUHE, Tipp(3273))]),
    // BLEIBT STEHEN
    (650, None, Vorige::Playlist, Takt::Voraus, false, &[(RUHE, Tipp(1810)), (2, Zufall), (20, Tipp(785))]),
    // BLEIBT STEHEN
    (636, Some(45), Vorige::Playlist, Takt::Voraus, true, &[(RUHE, Tipp(4946)), (4, Tipp(2611)), (0, Zufall), (0, Tipp(2652)), (17, Tipp(3789)), (12, Tipp(2885)), (RUHE, Tipp(1675))]),
    // FALSCHES LIED (angetippt, als die gemischte Reihenfolge noch nicht da war)
    (198, Some(143), Vorige::Playlist, Takt::Langsam, true, &[(RUHE, Zufall), (0, Zufall), (0, Zufall), (0, Zufall), (0, Tipp(864)), (RUHE, Tipp(4939)), (4, Zufall), (18, Tipp(2605)), (10, Tipp(1478))]),
    // BLEIBT STEHEN
    (98, Some(45), Vorige::Playlist, Takt::Langsam, true, &[(RUHE, Tipp(24)), (0, Pause), (1, Tipp(4289)), (3, Pause), (8, Tipp(3827))]),
    // ANZEIGE Zustand
    (40, None, Vorige::Playlist, Takt::Langsam, true, &[(RUHE, Pause), (0, Tipp(1244)), (0, Pause), (5, Tipp(3908))]),
];

#[test]
fn schnelle_tipps_gefunden() {
    let _einer = NACHEINANDER.lock().unwrap_or_else(|e| e.into_inner());
    let mut rot = vec![];
    for (nr, lange_fremde, vorige, takt, meldet, zuege) in GEFUNDEN {
        let p = Plan { nr: *nr, lange_fremde: *lange_fremde, r: Regler { vorige: *vorige, takt: *takt, meldet: *meldet, ..NORMAL }, zuege: zuege.iter().map(|z| Zug(z.0, z.1)).collect() };
        rot.extend(allein(&p, false).into_iter().map(|(_, f)| format!("{nr} {zuege:?}: {f:?}")));
    }
    // (in der 0.0.24 spielten diese ungekürzt richtig, auf be6b8ca nicht)
    for nr in [22, 60, 63, 104, 118, 120, 140, 196] {
        rot.extend(allein(&plan(nr), false).into_iter().map(|(_, f)| format!("ganz {nr}: {f:?}")));
    }
    // (Zufall aus und gleich ein Tipp: Was noch von der gemischten Liste kam, zählte zur neuen)
    for nr in [5039, 5055, 5105, 5106, 5124, 9056, 11131] {
        rot.extend(allein(&plan_gruppe(nr, 'c'), false).into_iter().map(|(_, f)| format!("c {nr}: {f:?}")));
    }
    // (11131: Der Sprung misslingt, und die Liste beginnt dafür neu. Auch wer währenddessen weitertippt, bekommt das letzte Lied)
    let weiter: [&[(usize, usize)]; 12] = [&[(1, 3)], &[(2, 8)], &[(3, 3)], &[(4, 8)], &[(6, 3)], &[(8, 8)], &[(10, 3)], &[(12, 8)], &[(14, 3)], &[(18, 8)], &[(3, 3), (3, 7), (1, 9)], &[(9, 3), (0, 8)]];
    for w in weiter {
        let mut p = plan_gruppe(11131, 'c');
        p.zuege.truncate(6);
        p.zuege.extend(w.iter().map(|(nach, n)| Zug(*nach, Tipp(*n))));
        rot.extend(allein(&p, false).into_iter().map(|(_, f)| format!("c 11131, dann {w:?}: {f:?}")));
    }
    println!("GEFUNDEN: {} Fehler in {} Abfolgen", rot.len(), GEFUNDEN.len() + 15 + weiter.len());
    assert!(rot.is_empty(), "{} rot:\n{}", rot.len(), rot.join("\n"));
}
