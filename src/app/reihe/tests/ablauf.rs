//! Viele Abfolgen hintereinander: tippen, blättern, sortieren, Zufall, Lieder dazu und weg, am Handy geändert, Pause bei
//! Spotify … Nach jedem Schritt muss stimmen, was das Kind sieht und hört.
//!
//! Die Abfolgen sind zufällig, hängen aber nur an ihrer Nummer: `ABLAUF=17 cargo test abfolgen -- --nocapture` spielt
//! genau eine noch einmal und zeigt jeden Schritt.
//!
//! Die Box ist die echte (`App` und die Verbindung zu Soloist), nachgebaut ist nur das andere Ende: Spotify und Soloist.
//!
//! Regeln:
//! a) Markiert ist das laufende Lied.
//! b) Die Nummer ist nie größer als die Gesamtzahl.
//! c) Die Gesamtzahl ist die Länge der Titelliste, oder größer, wenn die Liste gekürzt ist. Nie kleiner.
//! d) Während eine Playlist läuft, wird die Gesamtzahl nicht kleiner.
//! e) Ein Tipp spielt genau das angetippte Lied, „Weiter“ und „Zurück“ das danach und davor.
//! f) Eine Gesamtzahl steht nur da, wenn sie zu dem passt, was läuft.
//! g) „Weiterhören“ bringt dasselbe Lied.
//! h) „Zufall“ aus: wieder dieselben Lieder in ihrer Reihenfolge.
//! i) Was die Box selbst ändert, steht beim nächsten Abspielen da.
//! j) Sortieren verliert kein Lied, und Spotify hat danach dieselbe Reihenfolge.
//! m) Die Musik läuft ungestört weiter und bleibt nie stumm, solange niemand etwas anderes gewählt hat.

use std::collections::{BTreeMap, VecDeque};

use serde_json::{Value, json};

use super::*;
use crate::soloist::probe::Probe;

mod doppelt;
mod lang;
mod nummer;
mod regler;

/// So enden Lieder, deren Namen noch niemand genannt hat (`ohne_namen`)
const OHNE_NAMEN: &str = "(Name kommt noch)";
/// So viele im normalen Testlauf (mehr würden zeitabhängige Tests daneben stören). Vor einer Version viele:
/// `ABLAEUFE=300 cargo test abfolgen_`
const ABFOLGEN: u64 = 60;
const SCHRITTE: usize = 25;
const DAUER_MS: u64 = 180_000;

/// Bekannt, wird nach dev-0.0.20 behoben. Jeder Eintrag gilt nur unter seiner Bedingung in [`Welt::bekannt`]; wer etwas
/// davon behebt, streicht dort die Zeile
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Bekannt {
    /// Am Handy geändert, die Box kann es noch nicht wissen
    AmHandyGeaendert,
    /// „Weiterhören“ merkt sich nur die Nummer, und die Playlist hat sich seitdem geändert
    WeiterhoerenNachAenderung,
    /// Am Handy geändert, während sie läuft, danach an der Box sortiert
    SortiertNachAenderungAmHandy,
    /// Zufall und Springen: Ein Lied steht doppelt in der Liste
    ZufallUndSpringen,
    /// Zwei Lieder heißen gleich
    GleicherName,
    /// Der Name des laufenden Lieds kam nach der Warteschlange, und von Spotify gibt es keine Liste: Eine Zeile ist leer
    /// oder heißt wie das Lied davor
    NameZuSpaet,
    /// Mehrere Antworten auf „was kommt als Nächstes“ sind gleichzeitig unterwegs, die Box merkt sich aber nur, dass eine
    /// kommt: Eine alte oder gekürzte gilt als die ganze, oder die ganze als gekürzt. Bis zum nächsten Lied passen Liste
    /// und Nummer nicht zusammen
    AntwortenVerwechselt,
    /// Sortiert und dann „Zufall“ an und wieder aus: Gezeigt wird die neue Reihenfolge, Soloist spielt bis zum nächsten
    /// Start in der alten weiter
    SortiertDannZufall,
}

/// Womit eine Abfolge beginnt
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lage {
    /// Playlist des Kindes mit 3 bis 14 Liedern
    Eigen,
    /// Fremde Playlist mit 143 Titeln, „Zufall“ im Eintrag an oder aus. Die öffentliche Seite nennt nur 100 und
    /// die Anzahl, Soloist nennt höchstens 80 kommende (Rückmeldung 26.12.2026: „81“)
    FremdLang { zufall: bool },
}

const FREMD_TITEL: usize = 143;
/// So viele vorige Lieder nennt Soloist wohl höchstens; die Box darf sich auf keine Zahl verlassen
const DAVOR: usize = 20;
/// Ein Lied, das sich nicht abspielen lässt, scheitert nach rund 0,6 s
const SCHEITERT_NACH: usize = 4;

/// Immer dieselbe Folge zu derselben Nummer (splitmix64)
struct Wuerfel(u64);

impl Wuerfel {
    fn wurf(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }

    fn prozent(&mut self, p: usize) -> bool {
        self.wurf(100) < p
    }
}

type Nennt = fn(&str) -> (String, String);

/// Wie schnell Soloist einem weiten Sprung folgt
#[derive(Debug, Clone, Copy, PartialEq)]
enum Takt {
    /// Alles sofort
    Sofort,
    /// Ein Titel nach dem anderen (ein Dritter maß auf einem Zero 2 W rund 0,15 s je Titel)
    Langsam,
    /// Dasselbe, so viel Mal langsamer (wie schnell unsere Box ist, weiß niemand)
    Langsamer(usize),
    /// Mittendrin geht so viele Sekunden nichts; Fragen nach der Warteschlange beantwortet er weiter (true) oder erst danach
    Stockt(usize, bool),
    /// Fünfmal langsamer, und mittendrin 15 s nichts (antwortet er dabei auf Fragen?)
    LangsamUndStockt(bool),
    /// Die Warteschlange ist schon am Ziel, die Titelwechsel kommen nach und nach
    Voraus,
}

/// Soloist, so weit die Box ihn sieht. Er spielt die Playlist so, wie sie beim Start war
/// Was Soloist als vorige Lieder nennt. Belegt ist nur „zuletzt gespielt“, die Box muss alles aushalten
#[derive(Debug, Clone, Copy, PartialEq)]
enum Vorige {
    /// Die Lieder, die in der Playlist davor stehen
    Playlist,
    /// In der Reihenfolge des Hörens, auch nach „Zurück“ kommt eins dazu; mit jedem Start leer
    Gehoert,
    /// Dasselbe, aber nach dem Start stehen dort noch Lieder von vorher
    Reste,
}

struct Spieler {
    vorige: Vorige,
    /// Was nacheinander lief (nicht bei `Vorige::Playlist`)
    gehoert: Vec<String>,
    /// Jeder siebte Eintrag der Warteschlange kommt ohne Namen
    namenlos: bool,
    /// Nach jedem Titel kommt ungefragt eine (gekürzte) Warteschlange
    meldet: bool,
    /// Lieder, die er nicht abspielen kann: Er meldet sie, scheitert nach 0,6 s und geht von selbst weiter
    unspielbar: Vec<String>,
    /// Nach jedem so vielten Schritt geht er von selbst noch 1 bis 3 Lieder weiter (Meldungen Dritter: ein `skip_next` springt mehrere)
    springt: Option<usize>,
    /// So geht er gleich von selbst weiter: in so vielen Schritten zu 0,15 s, und so viele Lieder
    von_selbst: VecDeque<(usize, usize)>,
    id: String,
    /// Titel einer fremden Playlist (sonst leer): Die verrät Spotify der Box nicht
    fremd: Vec<String>,
    wuerfel: Wuerfel,
    lieder: Vec<String>,
    davor: Vec<String>,
    jetzt: String,
    danach: VecDeque<String>,
    zufall: bool,
    spielt: bool,
    pos: u64,
    laut: u64,
    /// So viele kommende nennt er gerade (wächst mit jeder Nachfrage)
    kennt: usize,
    /// So viele vorige nennt er höchstens, auch auf Nachfrage (Rückmeldung 31.12.2026: Es blieb bei „Lied 21“)
    grenze: usize,
    antworten: VecDeque<String>,
    /// Was die Box verlangt hat, außer Nachfragen
    verlangt: Vec<String>,
    takt: Takt,
    /// So nennt Soloist ein Lied (Name wie in `lieder`): anderer Name und Kennung
    nennt: Option<Nennt>,
    /// Noch nicht ausgeführt (`Takt::Langsam`)
    auftraege: VecDeque<Value>,
    /// So viele Titel ist er schon weitergegangen, und so viele Schritte (0,15 s) wartet er noch
    gegangen: usize,
    wartet: usize,
    /// Schritte zu 0,15 s seit dem Tipp, und nach so vielen war die Box am Ziel
    uhr: usize,
    da_nach: usize,
    /// Titelwechsel, die noch nicht gemeldet sind (`Takt::Voraus`)
    spaeter: VecDeque<String>,
    /// Was wirklich zu hören war, der Reihe nach, und wie viele Schritte zu 0,15 s lang
    gehoert_laut: Vec<(String, usize)>,
}

/// Mit NACHRICHTEN=1: was Soloist meldet, und was die Box darauf schickt
fn mitschreiben(m: &str, out: &[Value]) {
    if std::env::var("NACHRICHTEN").is_ok() {
        let v: Value = serde_json::from_str(m).unwrap();
        let namen = |k: &str| v[k].as_array().map(|a| a.iter().take(3).map(|e| e["item"]["decorations"]["identity"]["name"].as_str().unwrap()).collect::<Vec<_>>().join(","));
        println!(
            "      <- {} {} {} {} | {:?}",
            v["type"],
            v["item"]["decorations"]["identity"]["name"],
            namen("previous").map_or(String::new(), |p| format!("davor {p}")),
            namen("upcoming").map_or(String::new(), |p| format!("danach {p}")),
            out.iter().map(|c| c["command"].as_str().unwrap()).collect::<Vec<_>>()
        );
    }
}

impl Spieler {
    fn neu(id: &str, n: u64) -> Spieler {
        Spieler {
            vorige: Vorige::Playlist,
            gehoert: vec![],
            namenlos: false,
            meldet: false,
            unspielbar: vec![],
            springt: None,
            von_selbst: VecDeque::new(),
            id: id.into(),
            fremd: vec![],
            wuerfel: Wuerfel(n ^ 0xABCD),
            lieder: vec![],
            davor: vec![],
            jetzt: String::new(),
            danach: VecDeque::new(),
            // (vom letzten Mal, das weiß die Box nicht)
            zufall: n.is_multiple_of(2),
            spielt: false,
            pos: 0,
            laut: 100,
            kennt: 0,
            grenze: DAVOR,
            antworten: VecDeque::new(),
            verlangt: vec![],
            takt: Takt::Sofort,
            nennt: None,
            auftraege: VecDeque::new(),
            gegangen: 0,
            wartet: 0,
            uhr: 0,
            da_nach: 0,
            spaeter: VecDeque::new(),
            gehoert_laut: vec![],
        }
    }

    /// 0,15 s sind vergangen: Ist gerade etwas zu hören?
    fn hoeren(&mut self) {
        if self.spielt && self.laut > 0 {
            match self.gehoert_laut.last_mut() {
                Some((l, n)) if *l == self.jetzt => *n += 1,
                _ => self.gehoert_laut.push((self.jetzt.clone(), 1)),
            }
        }
    }

    /// Wie die Playlist bei Spotify jetzt wirklich aussieht
    fn dort(&self) -> Vec<String> {
        if self.fremd.is_empty() { am_handy_lesen(&self.id) } else { self.fremd.clone() }
    }

    fn mischen(&mut self, mut l: Vec<String>) -> VecDeque<String> {
        for n in (1..l.len()).rev() {
            l.swap(n, self.wuerfel.wurf(n + 1));
        }
        l.into()
    }

    fn status(&mut self) {
        let s = if self.spielt { "playing" } else { "paused" };
        self.antworten.push_back(json!({ "type": "playback_changed", "status": s }).to_string());
    }

    fn stelle(&mut self) {
        let speed = if self.spielt { 1.0 } else { 0.0 };
        self.antworten.push_back(json!({ "type": "position_sync", "position": { "position_ms": self.pos, "timestamp_ms": 0, "speed": speed } }).to_string());
    }

    fn item(&self, lied: &str) -> Value {
        match self.nennt {
            None => json!({ "decorations": { "identity": { "name": lied } } }),
            Some(f) => {
                let (name, kennung) = f(lied);
                json!({ "uri": format!("spotify:track:{kennung}"), "decorations": { "identity": { "name": name } } })
            }
        }
    }

    fn titel(&mut self) {
        if self.unspielbar.contains(&self.jetzt) {
            self.von_selbst.push_back((SCHEITERT_NACH, 1));
        }
        // (manchmal kommt die Warteschlange ungefragt und noch vor dem neuen Namen)
        if self.wuerfel.prozent(15) {
            self.warteschlange(10);
        }
        let mut item = self.item(&self.jetzt);
        item["decorations"]["playback"] = json!({ "duration_ms": DAUER_MS });
        let meldung = json!({ "type": "track_changed", "item": item }).to_string();
        if self.takt == Takt::Voraus { self.spaeter.push_back(meldung) } else { self.antworten.push_back(meldung) }
        if self.meldet {
            self.warteschlange(10);
        }
        self.pos = 0;
    }

    fn warteschlange(&mut self, hoechstens: usize) {
        let platz = |n: &String| self.lieder.iter().position(|l| l == n).unwrap_or(0);
        let e = |n: &String| match self.namenlos && platz(n) % 7 == 3 {
            true => json!({ "source": "context", "item": {} }),
            false => json!({ "source": "context", "item": self.item(n) }),
        };
        let vorige = if self.vorige == Vorige::Playlist { &self.davor } else { &self.gehoert };
        let davor: Vec<Value> = vorige.iter().rev().take(hoechstens.min(self.grenze)).map(e).collect();
        let danach: Vec<Value> = self.danach.iter().take(hoechstens.min(self.kennt).min(80)).map(e).collect();
        self.antworten.push_back(json!({ "type": "queue_changed", "previous": davor, "upcoming": danach }).to_string());
    }

    /// 0,15 s vergehen: Ist ein Lied gescheitert, läuft das nächste
    fn scheitern(&mut self) {
        let jetzt = self.jetzt.clone();
        for _ in 0..self.von_selbst.len() {
            let Some((in_schritten, lieder)) = self.von_selbst.pop_front() else { return };
            if in_schritten > 0 {
                self.von_selbst.push_back((in_schritten - 1, lieder));
            } else if (self.springt.is_some() || self.unspielbar.contains(&jetzt)) && self.weiter() {
                self.titel();
                if lieder > 1 {
                    self.von_selbst.push_back((SCHEITERT_NACH, lieder - 1));
                }
            }
        }
    }

    fn weiter(&mut self) -> bool {
        let Some(n) = self.danach.pop_front() else { return false };
        self.gehoert.push(self.jetzt.clone());
        self.davor.push(std::mem::replace(&mut self.jetzt, n));
        true
    }

    fn befehl(&mut self, v: &Value) {
        let name = v["command"].as_str().unwrap_or_default().to_string();
        if !name.starts_with("get_") {
            self.verlangt.push(name.clone());
        }
        match name.as_str() {
            "set_shuffle" => {
                let an = v["enabled"].as_bool().unwrap();
                // (ohne geladene Liste geht das verloren: Rückmeldung 27.12.2026)
                if an == self.zufall || self.lieder.is_empty() {
                    return;
                }
                self.zufall = an;
                if an {
                    // (das laufende Lied zuerst, alle anderen dahinter)
                    let rest = self.lieder.iter().filter(|l| **l != self.jetzt).cloned().collect();
                    self.danach = self.mischen(rest);
                    if self.wuerfel.prozent(70) {
                        self.davor.clear();
                    }
                } else {
                    let n = self.lieder.iter().position(|l| *l == self.jetzt).unwrap();
                    self.davor = self.lieder[..n].to_vec();
                    self.danach = self.lieder[n + 1..].iter().cloned().collect();
                }
            }
            "play" if v["uri"].is_string() => {
                self.lieder = self.dort();
                let alle = self.lieder.clone();
                self.danach = if self.zufall { self.mischen(alle) } else { alle.into() };
                self.davor.clear();
                match self.vorige {
                    Vorige::Reste if self.gehoert.is_empty() => self.gehoert = (1..=30).map(|n| format!("Altes {n}")).collect(),
                    Vorige::Reste => self.gehoert.push(self.jetzt.clone()),
                    _ => self.gehoert.clear(),
                }
                self.jetzt = self.danach.pop_front().unwrap_or_default();
                self.kennt = if self.wuerfel.prozent(80) { 3 } else { 1000 };
                self.spielt = true;
                self.titel();
                self.status();
            }
            "play" => {
                self.spielt = true;
                self.status();
            }
            "pause" => {
                self.spielt = false;
                self.status();
            }
            "skip_next" => {
                if self.weiter() {
                    self.titel();
                }
            }
            "skip_prev" => {
                if self.pos <= 3_000
                    && let Some(l) = self.davor.pop()
                {
                    self.gehoert.push(self.jetzt.clone());
                    self.danach.push_front(std::mem::replace(&mut self.jetzt, l));
                    self.titel();
                } else {
                    self.pos = 0;
                    self.stelle();
                }
            }
            "seek" => {
                self.pos = v["position_ms"].as_u64().unwrap();
                self.stelle();
            }
            "set_volume" => {
                self.laut = v["volume"].as_u64().unwrap();
                self.antworten.push_back(json!({ "type": "volume_changed", "volume": self.laut }).to_string());
            }
            "get_state" => {
                let s = if self.spielt { "playing" } else { "paused" };
                self.antworten.push_back(json!({ "type": "playback_state", "status": s, "options": { "shuffle": self.zufall } }).to_string());
            }
            "get_queue" => {
                self.warteschlange(1000);
                self.kennt = self.kennt.saturating_mul(4);
            }
            _ => {}
        }
    }
}

fn am_handy_lesen(id: &str) -> Vec<String> {
    let mut alle = Vec::new();
    loop {
        let v = crate::spotify_api::am_handy("GET", &format!("/playlists/{id}/items?limit=50&offset={}", alle.len()), None);
        let seite: Vec<String> = v["items"].as_array().unwrap().iter().map(|e| e["item"]["name"].as_str().unwrap().to_string()).collect();
        alle.extend(seite);
        if !v["next"].is_string() {
            return alle;
        }
    }
}

pub(super) fn nummern_dort(id: &str) -> Vec<String> {
    let v = crate::spotify_api::am_handy("GET", &format!("/playlists/{id}/items?limit=50"), None);
    v["items"].as_array().unwrap().iter().map(|e| e["item"]["id"].as_str().unwrap().to_string()).collect()
}

fn sortiert(l: &[String]) -> Vec<String> {
    let mut l = l.to_vec();
    l.sort();
    l
}

struct Welt {
    p: Play,
    rx: Rx,
    probe: Probe,
    sp: Spieler,
    id: String,
    eintrag: String,
    w: Wuerfel,
    nr: u64,
    lage: Lage,
    /// Namen dürfen doppelt sein (eigene Abfolgen dafür)
    doppelt: bool,
    /// Am Handy geändert, seit die Box die Playlist zuletzt frisch gelesen hat
    handy: bool,
    /// … und danach an der Box sortiert
    handy_sortiert: bool,
    /// In diesem Abspielen war „Zufall“ an oder wurde umgeschaltet
    zufall: bool,
    /// Wie Soloist die Playlist beim letzten Antippen der Kachel geladen hat
    geladen: Vec<String>,
    /// Seitdem hat die Box selbst ein Lied herausgenommen oder hinzugefügt
    box_geaendert: bool,
    /// Beim letzten Tipp kannte die Box die ganze Liste sicher
    sicher: bool,
    /// Vor diesem Schritt passten Liste und Nummer von Soloist nicht zusammen
    verwechselt: bool,
    /// „Weiterhören“ ist hinter dem letzten Lied gelandet
    dahinter: bool,
    /// Niemand nennt der Box, wie viele Lieder es sind
    ohne_gesamt: bool,
    /// Höchste Gesamtzahl in diesem Abspielen
    gesamt: usize,
    /// Beim Anhalten: Lied und Playlist
    gemerkt: Option<(String, Vec<String>)>,
    protokoll: Vec<String>,
    bekannte: BTreeMap<(Bekannt, char), usize>,
    neue: Vec<String>,
    gezaehlt: BTreeMap<&'static str, usize>,
}

impl Welt {
    async fn neu(nr: u64, lage: Lage) -> Welt {
        let mut w = Wuerfel(nr.wrapping_mul(7919));
        let name = format!("Ablauf{nr}{}", match lage { Lage::Eigen => "", Lage::FremdLang { zufall: true } => "FZ", Lage::FremdLang { .. } => "F" });
        let mut p = play(&name, SearchConfig { display: true, pool: true, wishes: true, playlists: true, playlist_create: true, tracks: true, playlist_sort: true, ..SearchConfig::default() });
        crate::spotify_api::pause_vorbei();
        crate::titel::tests::seiten(vec![]);
        p.app.config.speech.hint = false;
        let (tx, rx) = unbounded_channel();
        p.app.spotify = SpotifyHandle::from_sender(tx);
        p.app.suche.create(&name, "music").await.unwrap();
        let id = p.app.suche.info().await.targets[0].id.clone();
        p.app.suche.pool_add(crate::suche::Ding::new(crate::suche::Art::Album, "Artist2Album1", "Folge 1", "", "")).unwrap();
        p.app.suche.search("band", 0).await.unwrap();
        p.app.suche.offered_alle("Artist2Album1", 40);
        for lied in 1..=3 + w.wurf(12) {
            hinzu(&p, &id, lied).await;
        }
        p.app.reload().await;
        let eintrag = p.app.media.items.iter().find(|i| matches!(&i.source, Source::Spotify { uri } if uri.ends_with(&id))).unwrap().id.clone();
        let mut eintrag = eintrag;
        let (mut id, mut fremd) = (id, vec![]);
        if let Lage::FremdLang { zufall } = lage {
            id = format!("FremdLang{nr}");
            fremd = (1..=FREMD_TITEL).map(|n| format!("Lied {n}")).collect();
            eintrag = "f1".into();
            let liste = format!(r#"{{"items":[{{"id":"f1","artist":"","title":"Von jemand anderem","category":"music","cover":"","source":{{"kind":"spotify","uri":"spotify:playlist:{id}"}},"options":{{"shuffle":{zufall}}}}}]}}"#);
            std::fs::write(p.app.config.media_file(), liste).unwrap();
            p.app.reload().await;
            assert_eq!(p.app.media.item("f1").unwrap().options.shuffle, zufall);
        }
        // (sonst gilt am PC auch eine Liste als ganz, die niemand bestätigt hat)
        p.app.config.simulate = false;
        let sp = Spieler { fremd, ..Spieler::neu(&id, nr) };
        Welt {
            lage,
            p,
            rx,
            probe: Probe::neu(),
            sp,
            id,
            eintrag,
            w,
            nr,
            doppelt: lage == Lage::Eigen && nr % 10 == 9,
            handy: false,
            handy_sortiert: false,
            zufall: false,
            geladen: vec![],
            box_geaendert: false,
            sicher: false,
            verwechselt: false,
            dahinter: false,
            ohne_gesamt: false,
            gesamt: 0,
            gemerkt: None,
            protokoll: vec![],
            bekannte: BTreeMap::new(),
            neue: vec![],
            gezaehlt: BTreeMap::new(),
        }
    }

    fn notiz(&mut self, text: String) {
        if std::env::var("ABLAUF").is_ok() {
            println!("{text}");
        }
        self.protokoll.push(text);
    }

    /// Zum Vergleich zweier Stände (`VERGLEICH=1`): Kennzahl der Schritte bis hier
    fn vergleich(&self, was: &str) {
        if std::env::var("VERGLEICH").is_ok() {
            use std::hash::{Hash, Hasher};
            let mut h = std::hash::DefaultHasher::new();
            let mut schritte = self.protokoll.iter().filter(|z| !z.contains(" ! (") && !z.contains(") bekannt, "));
            schritte.clone().for_each(|z| z.split(" bei ").next().hash(&mut h));
            println!("VGL|{:?}|{}|{:x}|{was}|{}", self.lage, self.nr, h.finish(), schritte.next_back().unwrap_or(&String::new()));
        }
    }

    /// Alles zustellen, was zwischen Box und Soloist unterwegs ist (höchstens `nachrichten`)
    fn zustellen(&mut self, mut nachrichten: usize) {
        loop {
            while let Ok(c) = self.rx.try_recv() {
                if std::env::var("NACHRICHTEN").is_ok() {
                    println!("      Box: {c:?}");
                }
                for v in self.probe.befehl(c) {
                    self.sp.befehl(&v);
                }
            }
            if let Some(e) = self.probe.ereignis() {
                self.p.app.on_event(e);
                self.immer();
                continue;
            }
            if nachrichten == 0 {
                return;
            }
            let Some(m) = self.sp.antworten.pop_front() else { return };
            nachrichten -= 1;
            let out = self.probe.meldung(&m);
            mitschreiben(&m, &out);
            for v in out {
                self.sp.befehl(&v);
            }
        }
    }

    /// Hintergrund der Box: Antworten von Spotify
    async fn hintergrund(&mut self) {
        let mut ruhig = 0;
        while ruhig < 40 {
            tokio::task::yield_now().await;
            ruhig += 1;
            while let Ok(m) = self.p.inbox.internal.try_recv() {
                self.p.app.on_internal(m);
                ruhig = 0;
            }
            while let Ok(r) = self.p.inbox.remote.try_recv() {
                self.p.app.on_remote(r).await;
                ruhig = 0;
            }
            self.immer();
        }
    }

    /// Bis nichts mehr unterwegs ist. `lange`: auch alle Nachfragen nach der ganzen Liste
    async fn ruhe(&mut self, lange: bool) {
        for _ in 0..80 {
            self.zustellen(usize::MAX);
            self.hintergrund().await;
            self.zustellen(usize::MAX);
            let offen = self.probe.unterwegs() || !self.p.app.umzug.offen.is_empty();
            if !offen && !(lange && self.probe.fragt_noch()) {
                return;
            }
            let out = self.probe.warten(1_600);
            if std::env::var("NACHRICHTEN").is_ok() {
                println!("      1,6 s später: {:?}", out.iter().map(|c| c["command"].as_str().unwrap()).collect::<Vec<_>>());
            }
            for v in out {
                self.sp.befehl(&v);
            }
        }
        self.fund('m', "kommt nicht zur Ruhe".into());
    }

    /// Was zuletzt am Display ankam
    fn zeigt(&self) -> crate::ui::NowData {
        let g = self.p.app.ui.gesendet.lock().unwrap();
        g.iter().rev().find_map(|m| if let UiMsg::Now(n) = m { Some(n.clone()) } else { None }).unwrap_or_default()
    }

    fn gesamtzahl(&self) -> Option<(usize, usize)> {
        let (n, von) = self.zeigt().counter.split_once(" / ").map(|(a, b)| (a.to_string(), b.to_string()))?;
        Some((n.parse().unwrap(), von.parse().unwrap()))
    }

    /// Regel „t“ (angetippt, und dann spielt etwas anderes oder nichts) hat nur eine Ausnahme: Das Lied steht mehrmals in der Liste
    fn bekannt(&self, regel: char, lied: &str) -> Option<Bekannt> {
        let liste = self.zeigt().tracks;
        let bestaetigt = self.p.app.now.tracks_ganz && (regel != 'e' || self.sicher);
        let mehrfach = |l: &[String]| l.iter().filter(|t| **t == lied || **t == self.sp.jetzt).count() > 1 + usize::from(lied != self.sp.jetzt);
        // (hat Soloist die ganze Liste genannt, weiß es die Box und muss richtig liegen; sind es gleich viele Lieder, kann
        // auch Soloist die alte haben)
        let gleich_viele = self.p.app.titel.playlist.as_ref().is_some_and(|k| k.lieder.len() == self.sp.lieder.len());
        let berichtigt = regel == 'd' && self.gesamtzahl().is_some_and(|(_, von)| von == self.sp.lieder.len());
        let neu_geladen = self.sp.lieder != self.geladen;
        if self.handy && (!bestaetigt || gleich_viele || berichtigt || neu_geladen || self.zufall) && "adefgij".contains(regel) {
            return Some(Bekannt::AmHandyGeaendert);
        }
        if self.handy_sortiert && "aefgij".contains(regel) {
            return Some(Bekannt::SortiertNachAenderungAmHandy);
        }
        if self.doppelt && (mehrfach(&self.sp.lieder) || mehrfach(&liste)) && "aefghmt".contains(regel) {
            return Some(Bekannt::GleicherName);
        }
        if self.zufall && (liste.len() > self.sp.lieder.len() && "af".contains(regel) || regel == 'd' && self.gesamt > self.sp.lieder.len()) {
            return Some(Bekannt::ZufallUndSpringen);
        }
        let alle = &self.p.app.titel.alle;
        let nur_sortiert = regel == 'e' && *alle != self.sp.lieder && sortiert(alle) == sortiert(&self.sp.lieder);
        // (dasselbe, wenn die Box davor noch ein Lied dazugelegt oder herausgenommen hat)
        if self.zufall && (nur_sortiert || regel == 'h' && self.box_geaendert) {
            return Some(Bekannt::SortiertDannZufall);
        }
        let namenlos = |l: &[String]| l.iter().any(|t| t.is_empty()) || !self.doppelt && sortiert(l).windows(2).any(|p| p[0] == p[1]);
        // (nur die Anzeige: Spielt nach einem Tipp ein anderes Lied, ist es ein Fehler)
        if !self.zufall_an_gewesen() && namenlos(&self.p.app.now.tracks) && "ahi".contains(regel) {
            return Some(Bekannt::NameZuSpaet);
        }
        // (Soloist nennt der Box die richtige Nummer, aber an dieser Stelle steht bei ihr ein anderes Lied)
        let n = &self.p.app.now;
        let verwechselt = n.track_index.and_then(|i| n.tracks.get(i as usize)).is_some_and(|t| *t != self.sp.jetzt);
        if (verwechselt || self.verwechselt) && regel == 'a' {
            return Some(Bekannt::AntwortenVerwechselt);
        }
        if self.dahinter && "aei".contains(regel) {
            return Some(Bekannt::WeiterhoerenNachAenderung);
        }
        None
    }

    fn zufall_an_gewesen(&self) -> bool {
        self.p.app.shuffle
    }

    fn fund(&mut self, regel: char, was: String) {
        self.fund_zu(regel, was, "");
    }

    fn fund_zu(&mut self, regel: char, was: String, lied: &str) {
        self.vergleich(&format!("{regel} {}: {was}", self.bekannt(regel, lied).map_or("neu".into(), |b| format!("{b:?}"))));
        if let Some(b) = self.bekannt(regel, lied) {
            *self.bekannte.entry((b, regel)).or_default() += 1;
            return self.notiz(format!("    ({regel}) bekannt, {b:?}: {was}"));
        }
        let z = self.zeigt();
        let text = format!("({regel}) {was} | Display {:?} markiert {} in {:?} | Soloist spielt {:?} aus {:?}", z.counter, z.track_index.wrapping_add(1), z.tracks, self.sp.jetzt, self.sp.lieder);
        self.notiz(format!("  ! {text}"));
        self.neue.push(text);
    }

    /// Gilt in jedem Augenblick
    fn immer(&mut self) {
        // (nur, wenn seitdem etwas ans Display ging; dort bleibt nur die letzte Meldung liegen)
        let neu = {
            let mut g = self.p.app.ui.gesendet.lock().unwrap();
            let letzte = g.iter().rposition(|m| matches!(m, UiMsg::Now(_)));
            let neu = g.len() > 1;
            if let Some(n) = letzte {
                let m = g.swap_remove(n);
                g.clear();
                g.push(m);
            }
            neu
        };
        if !neu {
            return;
        }
        let z = self.zeigt();
        let Some((n, von)) = self.gesamtzahl() else { return };
        if n > von {
            self.fund('b', format!("{n} / {von}"));
        }
        if von < z.tracks.len() || von > z.tracks.len() && von != self.sp.lieder.len() {
            self.fund('c', format!("Zahl {von}, Liste {}", z.tracks.len()));
        }
        // (die Box hat ein Lied herausgenommen und die Playlist neu gestartet: Dann sind es weniger)
        let gezogen = self.p.app.titel.sortiert.is_some() && von == self.p.app.titel.alle.len();
        let weniger = self.box_geaendert && (gezogen || [self.sp.lieder.len(), self.sp.dort().len()].contains(&von));
        if von < self.gesamt && !weniger {
            self.fund('d', format!("erst {}, dann {von}", self.gesamt));
        }
        self.gesamt = von;
    }

    /// Gilt, sobald nichts mehr unterwegs ist
    fn stimmt_alles(&mut self) {
        self.immer();
        if self.p.app.current.is_none() {
            return;
        }
        let z = self.zeigt();
        let laeuft = self.sp.jetzt.clone();
        if z.track != laeuft {
            self.fund('a', format!("oben steht {:?}", z.track));
        }
        // (steht das Lied nicht in der Liste, etwa ab dem hundertsten nach „Zufall aus“, darf die Nummer fehlen, aber nie falsch sein)
        let ohne = z.track_index == usize::MAX && !z.tracks.contains(&laeuft);
        if !z.tracks.is_empty() && !ohne && z.tracks.get(z.track_index) != Some(&laeuft) {
            self.fund('a', "falsches Lied markiert".into());
        }
        // (nach dem Sortieren zeigt die Box schon, was jetzt darin steht; Soloist spielt noch das laufende Lied der alten)
        // (ändert die Box danach noch etwas, zählt das ab dem nächsten Lied oder Ziehen)
        let t = &self.p.app.titel;
        let schon = t.sortiert.is_some().then(|| if self.box_geaendert { t.alle.len() } else { self.sp.dort().len() });
        if self.gesamtzahl().is_some_and(|(_, von)| von != self.sp.lieder.len() && Some(von) != schon) {
            self.fund('f', format!("es sind {}", self.sp.lieder.len()));
        }
        if self.gesamtzahl().is_some() {
            *self.gezaehlt.entry("mit Gesamtzahl").or_default() += 1;
        }
        if self.sp.spielt && self.sp.laut == 0 {
            self.fund('m', "stumm".into());
        }
    }

    /// Nr. 15: Ein Befund, der anschlägt, obwohl das Richtige läuft und gezeigt wird, wäre nutzlos
    fn diagnose_still(&mut self, getippt: Option<&str>) {
        if !self.laeuft() || !self.sp.spielt {
            return;
        }
        let (lied, anzeige, richtig) = self.probe.diagnose();
        *self.gezaehlt.entry("Diagnose: richtiges Lied").or_default() += richtig;
        if lied && getippt.is_none_or(|t| t == self.sp.jetzt) {
            self.fund('D', format!("Fehlalarm „falsches Lied“ (angetippt {getippt:?}, läuft {:?})", self.sp.jetzt));
        }
        let z = self.zeigt();
        let stimmt = z.track == self.sp.jetzt && (z.tracks.is_empty() || z.tracks.get(z.track_index) == Some(&self.sp.jetzt));
        if anzeige && stimmt {
            self.fund('D', format!("Fehlalarm „Anzeige anders“ bei {:?}", self.sp.jetzt));
        }
    }

    fn erwarte(&mut self, regel: char, lied: &str, was: &str) {
        // (von der Box herausgenommen: Dann kommt das nächste, das noch darin steht)
        let weg = self.box_geaendert && !self.sp.dort().iter().any(|l| l == lied);
        if self.sp.jetzt != lied && !weg {
            self.fund_zu(regel, format!("{was}: erwartet {lied:?}"), lied);
        }
    }

    fn laeuft(&self) -> bool {
        self.p.app.current.is_some()
    }

    fn neues_abspielen(&mut self) {
        self.gesamt = 0;
        self.zufall = self.p.app.shuffle;
        // (liest die Box beim Antippen frisch, weiß sie danach alles; sonst gilt das Gemerkte bis zu zehn Minuten)
        self.handy_sortiert = false;
        (self.box_geaendert, self.dahinter) = (false, false);
    }

    async fn anhalten(&mut self) {
        if !self.laeuft() {
            return;
        }
        self.gemerkt = (!self.p.app.shuffle).then(|| (self.sp.jetzt.clone(), self.sp.lieder.clone()));
        self.p.app.stop_playing();
        self.ruhe(false).await;
    }

    async fn antippen(&mut self, weiterhoeren: bool) {
        if !self.sp.fremd.is_empty() {
            crate::titel::tests::fremd(FREMD_TITEL, Some(&FREMD_TITEL.to_string()));
        }
        let stelle = self.p.app.state.resume.get(&self.eintrag).cloned();
        let dort = self.sp.dort();
        if dort.is_empty() {
            return;
        }
        self.p.app.play_item(&self.eintrag, weiterhoeren, Screen::Home);
        self.neues_abspielen();
        self.dahinter = weiterhoeren && stelle.as_ref().is_some_and(|r| r.track as usize >= dort.len());
        self.ruhe(false).await;
        self.geladen.clone_from(&self.sp.lieder);
        // (jetzt hat die Box nachgesehen, wenn sie wollte)
        let karte = crate::titel::playlist_gemerkt(&self.p.app.config.cache_dir, &self.id).map(|k| k.namen());
        if karte.as_ref() == Some(&dort) {
            self.handy = false;
        }
        if self.p.app.shuffle {
            return;
        }
        let z = self.zeigt().tracks;
        // (kommt von Spotify nichts, stehen die ersten Titel da, ohne Gesamtzahl; von einer langen fremden nennt niemand alle)
        let ganz = self.sp.fremd.is_empty() && self.gesamtzahl().is_some();
        if !self.handy && z != dort && (ganz || z.iter().enumerate().any(|(n, t)| !t.ends_with(OHNE_NAMEN) && dort.get(n) != Some(t))) {
            self.fund('i', format!("dort stehen {dort:?}"));
        }
        match (weiterhoeren.then_some(stelle).flatten(), self.gemerkt.clone()) {
            (Some(_), Some((lied, damals))) => {
                if self.sp.jetzt != lied {
                    if damals != dort {
                        *self.bekannte.entry((Bekannt::WeiterhoerenNachAenderung, 'g')).or_default() += 1;
                        self.notiz(format!("    (g) bekannt: statt {lied:?} kommt {:?}", self.sp.jetzt));
                    } else {
                        self.erwarte('g', &lied, "Weiterhören");
                    }
                }
            }
            (None, _) => self.erwarte('g', &dort[0], "von vorn"),
            _ => {}
        }
    }

    /// Etwas geschieht nebenbei: Die Musik darf davon nichts merken
    fn ungestoert(&mut self, vorher: &(String, bool), was: &str) {
        let verlangt = std::mem::take(&mut self.sp.verlangt);
        if !verlangt.is_empty() || *vorher != (self.sp.jetzt.clone(), self.sp.spielt) {
            self.fund('m', format!("{was} stört die Musik: {verlangt:?}"));
        }
    }

    async fn schritt(&mut self) {
        let lange = self.w.prozent(35);
        let z = self.zeigt();
        let vorher = (self.sp.jetzt.clone(), self.sp.spielt);
        self.sp.verlangt.clear();
        let n = &self.p.app.now;
        self.verwechselt = self.laeuft() && n.track_index.and_then(|i| n.tracks.get(i as usize)).is_some_and(|t| *t != self.sp.jetzt);
        self.sicher = self.p.app.now.tracks_ganz;
        if !self.laeuft() {
            // Nichts läuft: etwas ändern oder antippen
            match self.w.wurf(8) {
                0 | 1 => self.box_hinzu().await,
                2 => self.box_weg().await,
                3 => self.handy().await,
                4 => self.zeit(),
                _ => {
                    let weiter = self.w.prozent(50);
                    self.notiz(format!("{} (Playlist: {:?})", if weiter { "Weiterhören" } else { "Kachel" }, self.sp.dort()));
                    self.antippen(weiter).await;
                }
            }
            self.ruhe(lange).await;
            return self.stimmt_alles();
        }
        match self.w.wurf(20) {
            0..=3 if !z.tracks.is_empty() => {
                let mut n = self.w.wurf(z.tracks.len());
                let mut liste = z.tracks.clone();
                self.notiz(format!("Tipp auf {} {:?}", n + 1, liste[n]));
                self.p.app.popups.lock().unwrap().clear();
                self.p.app.on_command(Command::Track(n)).await;
                // Ungeduldig: gleich noch ein anderes, während die Box noch unterwegs ist
                let (mut schnell, erster) = (0, n);
                while self.w.prozent(25) {
                    let k = self.w.wurf(6);
                    self.zustellen(k);
                    liste = self.zeigt().tracks;
                    if liste.is_empty() {
                        break;
                    }
                    n = self.w.wurf(liste.len());
                    self.sicher &= self.p.app.now.tracks_ganz;
                    let j = &self.p.app.now;
                    self.verwechselt |= j.status != Status::Loading && j.track_index.and_then(|i| j.tracks.get(i as usize)).is_some_and(|t| *t != self.sp.jetzt);
                    // (drei und mehr Tipps bei „Zufall“, oder der erste sprang weit: Mehrere Antworten sind zugleich unterwegs)
                    schnell += 1;
                    self.verwechselt |= self.p.app.shuffle && (schnell > 1 || z.track_index.abs_diff(erster) > 20);
                    self.notiz(format!("  gleich danach Tipp auf {} {:?}", n + 1, liste[n]));
                    self.p.app.on_command(Command::Track(n)).await;
                }
                self.ruhe(lange).await;
                let lied = liste.get(n).filter(|l| !l.ends_with(OHNE_NAMEN)).cloned();
                // (nicht mehr in der Playlist: Dann hält die Box an und sagt es, statt ein anderes zu spielen)
                let gesagt = !self.p.app.popups.lock().unwrap().is_empty();
                if !self.sp.spielt && gesagt && lied.as_ref().is_some_and(|l| !self.sp.lieder.contains(l) || !self.sp.dort().contains(l)) {
                    return self.stimmt_alles();
                }
                if let Some(lied) = lied {
                    self.erwarte('t', &lied, "angetippt");
                }
                if !self.sp.spielt {
                    self.fund('t', "angetippt, aber es spielt nicht".into());
                }
                let getippt = liste.get(n).filter(|l| !l.ends_with(OHNE_NAMEN)).cloned();
                self.diagnose_still(getippt.as_deref());
            }
            4 | 5 => {
                self.notiz("Weiter".into());
                self.p.app.on_command(Command::Next).await;
                self.ruhe(lange).await;
                self.danach(&z, 1, "Weiter");
            }
            6 => {
                self.notiz(format!("Zurück bei {} ms", self.p.app.position_now()));
                let mitten = self.p.app.position_now() > 3_000;
                self.p.app.on_command(Command::Prev).await;
                self.ruhe(lange).await;
                // (die Stelle läuft mit der echten Uhr: Mitten im Lied ist hier nur ein langsamer Rechner)
                if !mitten {
                    self.danach(&z, -1, "Zurück");
                }
            }
            7 | 8 => self.lied_zu_ende(&z, lange).await,
            9 | 10 => {
                self.notiz(format!("Zufall {}", if self.p.app.shuffle { "aus" } else { "an" }));
                self.zufall = true;
                self.p.app.on_command(Command::Shuffle).await;
                self.ruhe(lange).await;
                self.erwarte('m', &vorher.0, "Zufall umgeschaltet");
                if !self.p.app.shuffle {
                    let jetzt = self.zeigt().tracks;
                    // (hat das Kind sortiert und noch keinen neuen Titel begonnen, gilt schon seine Reihenfolge)
                    let vollstaendig = self.gesamtzahl().is_some() && self.sp.fremd.is_empty();
                    if vollstaendig && sortiert(&jetzt) != sortiert(&self.sp.lieder) && !self.handy {
                        self.fund('h', "Zufall aus, andere Liste".into());
                    }
                }
            }
            11 | 12 => self.sortieren(&vorher).await,
            13 => {
                self.box_hinzu().await;
                self.ungestoert(&vorher, "Hinzufügen");
            }
            14 => {
                self.box_weg().await;
                self.ungestoert(&vorher, "Herausnehmen");
            }
            15 => {
                self.handy().await;
                self.ungestoert(&vorher, "Handy");
            }
            16 => {
                self.zeit();
                self.ungestoert(&vorher, "Zeit");
            }
            17 => {
                self.notiz("Pause und weiter".into());
                self.p.app.on_command(Command::TogglePlay).await;
                self.ruhe(false).await;
                self.p.app.on_command(Command::TogglePlay).await;
                self.ruhe(lange).await;
                self.erwarte('m', &vorher.0, "Pause und weiter");
            }
            _ => {
                self.notiz("Anhalten".into());
                self.anhalten().await;
            }
        }
        self.ruhe(lange).await;
        self.diagnose_still(None);
        self.stimmt_alles();
    }

    /// Nach „Weiter“, „Zurück“ oder dem Ende eines Lieds läuft das nächste der gezeigten Liste
    fn danach(&mut self, z: &crate::ui::NowData, um: i32, was: &str) {
        // (bei Zufall steht nur fest, was Soloist schon genannt hat)
        if z.shuffle == Some(true) || z.tracks.is_empty() {
            return;
        }
        // (ohne sichere Nummer ist keines markiert)
        let Ok(n) = usize::try_from(z.track_index as i32 + um).map(|n| if z.track_index == usize::MAX { usize::MAX } else { n }) else { return };
        if let Some(lied) = z.tracks.get(n).filter(|l| !l.ends_with(OHNE_NAMEN)) {
            self.erwarte('e', lied, was);
        }
    }

    async fn lied_zu_ende(&mut self, z: &crate::ui::NowData, lange: bool) {
        self.notiz("Das Lied ist zu Ende".into());
        self.sp.pos = DAUER_MS - 500;
        self.sp.stelle();
        self.zustellen(usize::MAX);
        let letztes = self.sp.danach.is_empty();
        if self.sp.weiter() {
            self.sp.titel();
            self.sp.stelle();
        } else {
            self.sp.spielt = false;
            self.sp.status();
        }
        self.ruhe(lange).await;
        self.danach(z, 1, "Lied zu Ende");
        if letztes && !self.sp.spielt && z.shuffle != Some(true) {
            *self.gezaehlt.entry("zu Ende gehört").or_default() += 1;
            // Beim nächsten Mal von vorn
            self.anhalten().await;
            if self.p.app.state.resume.contains_key(&self.eintrag) {
                *self.gezaehlt.entry("zu Ende, merkt sich trotzdem die Stelle").or_default() += 1;
                if !self.handy && z.tracks.len() == self.sp.lieder.len() {
                    self.fund('g', "zu Ende gehört, aber Weiterhören bleibt am Ende".into());
                }
            }
        }
    }

    async fn sortieren(&mut self, vorher: &(String, bool)) {
        let vorher_dort = self.sp.dort();
        let vorher_karte = crate::titel::playlist_gemerkt(&self.p.app.config.cache_dir, &self.id).map(|k| k.namen());
        let n = self.zeigt().tracks.len();
        if n < 2 {
            return;
        }
        let mal = 1 + self.w.wurf(3);
        let mut bewegt = false;
        for _ in 0..mal {
            let (von, nach) = (self.w.wurf(n), self.w.wurf(n));
            let davor = self.zeigt().tracks;
            self.p.app.on_command(Command::TrackMove(von, nach)).await;
            let mut soll = davor.clone();
            if von < soll.len() && nach < soll.len() {
                let l = soll.remove(von);
                soll.insert(nach, l);
            }
            let ist = self.zeigt().tracks;
            bewegt |= ist != davor;
            self.notiz(format!("Lied {} an Stelle {}{}", von + 1, nach + 1, if ist == davor { " (geht nicht)" } else { "" }));
            // (hat die Box inzwischen ein Lied dazugelegt oder herausgenommen, stimmt die Liste ab dem Ziehen wieder)
            let nur = |l: &[String], in_: &[String]| l.iter().filter(|t| in_.contains(t)).cloned().collect::<Vec<_>>();
            let berichtigt = self.box_geaendert && vorher_karte.as_ref().is_some_and(|k| sortiert(&ist) == sortiert(k)) && nur(&ist, &soll) == nur(&soll, &ist);
            if ist != davor && ist != soll && !berichtigt {
                self.fund('j', format!("nach dem Ziehen steht {ist:?} statt {soll:?}"));
            }
        }
        self.handy_sortiert |= bewegt && self.handy;
        self.ruhe(false).await;
        if self.p.app.popups.lock().unwrap().last().is_some_and(|t| t == MISSLUNGEN) {
            // (für den vorgelesenen Hinweis hält sie kurz an)
            self.notiz("    Hinweis: Das hat leider nicht geklappt".into());
            if self.box_geaendert || self.handy {
                *self.gezaehlt.entry("Sortieren nach einer Änderung abgelehnt").or_default() += 1;
            } else if crate::spotify_api::gesperrt_bis().is_none() {
                self.fund('j', "Sortieren abgelehnt".into());
            }
            for _ in 0..5 {
                self.p.app.spoken();
            }
            self.ruhe(false).await;
            self.sp.verlangt.clear();
        }
        if self.box_geaendert && self.p.app.popups.lock().unwrap().last().is_some_and(|t| t == LAEDT) {
            // (das Lied ist nicht mehr in der Playlist; für den vorgelesenen Hinweis hält sie kurz an)
            self.notiz("    Hinweis: Einen Moment noch".into());
            for _ in 0..5 {
                self.p.app.spoken();
            }
            self.ruhe(false).await;
            self.sp.verlangt.clear();
        }
        self.p.app.on_command(Command::PopupOk).await;
        self.p.app.popups.lock().unwrap().clear();
        self.ungestoert(vorher, "Sortieren");
        let dort = self.sp.dort();
        if sortiert(&dort) != sortiert(&vorher_dort) {
            self.fund('j', format!("bei Spotify fehlt etwas: {vorher_dort:?} -> {dort:?}"));
        }
        if bewegt {
            *self.gezaehlt.entry("sortiert").or_default() += 1;
            let karte = crate::titel::playlist_gemerkt(&self.p.app.config.cache_dir, &self.id).map(|k| k.namen());
            // (keine ist gut: Dann liest die Box sie beim nächsten Mal neu)
            let falsch = karte.as_ref().is_some_and(|k| *k != dort);
            if falsch {
                self.fund('j', format!("gemerkt {karte:?}, bei Spotify {dort:?}"));
            }
        }
    }

    async fn box_hinzu(&mut self) {
        if !self.sp.fremd.is_empty() {
            return;
        }
        let nummern = nummern_dort(&self.id);
        let Some(n) = (1..=40).find(|n| !nummern.contains(&format!("Artist2Album1Lied{n}"))) else { return };
        let r = self.p.app.suche.put_track(&format!("track:Artist2Album1Lied{n}"), &self.id).await;
        self.notiz(format!("Am Display Lied {n} dazu: {}", r.is_ok()));
        self.box_geaendert |= r.is_ok();
        *self.gezaehlt.entry("Box ändert").or_default() += 1;
    }

    async fn box_weg(&mut self) {
        if !self.sp.fremd.is_empty() {
            return;
        }
        let nummern = nummern_dort(&self.id);
        if nummern.len() < 3 {
            return;
        }
        let weg = nummern[self.w.wurf(nummern.len())].clone();
        let r = self.p.app.suche.take_out(&self.id, &weg).await;
        self.notiz(format!("Am Display {} heraus: {}", weg.rsplit("Album1").next().unwrap(), r.is_ok()));
        self.box_geaendert |= r.is_ok();
        *self.gezaehlt.entry("Box ändert").or_default() += 1;
    }

    async fn handy(&mut self) {
        if !self.sp.fremd.is_empty() {
            return;
        }
        let nummern = nummern_dort(&self.id);
        let pfad = format!("/playlists/{}/items", self.id);
        let was = self.w.wurf(3);
        match was {
            0 => {
                // (ein anderes Album: Der Name kann schon vorkommen)
                let n = 1 + self.w.wurf(if self.doppelt { nummern.len() } else { 40 });
                let schon = self.sp.dort().contains(&format!("Lied {n}"));
                if schon && !self.doppelt {
                    return;
                }
                let album = if schon { "Artist2Album2" } else { "Artist2Album1" };
                crate::spotify_api::am_handy("POST", &pfad, Some(json!({ "uris": [format!("spotify:track:{album}Lied{n}")] })));
            }
            1 if nummern.len() > 2 => {
                let weg = &nummern[self.w.wurf(nummern.len())];
                crate::spotify_api::am_handy("DELETE", &pfad, Some(json!({ "items": [{ "uri": format!("spotify:track:{weg}") }] })));
            }
            _ => {
                let (von, vor) = (self.w.wurf(nummern.len()), self.w.wurf(nummern.len() + 1));
                crate::spotify_api::am_handy("PUT", &pfad, Some(json!({ "range_start": von, "insert_before": vor })));
            }
        }
        if nummern_dort(&self.id) == nummern {
            return;
        }
        self.handy = true;
        *self.gezaehlt.entry("Handy ändert").or_default() += 1;
        self.notiz(format!("Am Handy {}: {:?}", ["dazu", "heraus", "verschoben"][was], self.sp.dort()));
    }

    /// Mehr als zehn Minuten vergehen, und manchmal bremst Spotify die Box oder hört damit auf
    fn zeit(&mut self) {
        let cache = self.p.app.config.cache_dir.clone();
        if let Some(k) = crate::titel::playlist_gemerkt(&cache, &self.id) {
            crate::titel::playlist_merken(&cache, &self.id, &Playlist { geprueft: 1, ..k });
        }
        crate::spotify_api::pause_vorbei();
        let pause = self.w.prozent(40);
        if pause {
            crate::spotify_api::ablehnen(3600, true, crate::diagnose::ereignis::SpotifyWas::Playlists);
        }
        self.notiz(format!("Zeit vergeht{}", if pause { ", Spotify bremst die Box" } else { "" }));
        // (und das Lied ist ein Stück weiter)
        if self.laeuft() && self.sp.spielt {
            self.sp.pos = 60_000;
            self.sp.stelle();
        }
    }
}

#[test]
fn abfolgen_der_titelliste() {
    abfolgen(Lage::Eigen, ABFOLGEN);
}

#[test]
fn abfolgen_lange_fremde_playlist_mit_zufall() {
    abfolgen(Lage::FremdLang { zufall: true }, ABFOLGEN / 4);
}

#[test]
fn abfolgen_lange_fremde_playlist() {
    abfolgen(Lage::FremdLang { zufall: false }, ABFOLGEN / 4);
}

fn abfolgen(lage: Lage, bis: u64) {
    let einzeln: Option<u64> = std::env::var("ABLAUF").ok().and_then(|n| n.parse().ok());
    let bis = std::env::var("ABLAEUFE").ok().and_then(|n| n.parse().ok()).unwrap_or(bis);
    // (dazu die, in denen es am 31.12.2026 Fehler gab: zwei und drei schnelle Tipps, Zufall an und aus, sortiert und dann am Ende)
    let gefunden = [17, 20, 148, 185, 192, 267, 272, 275, 289, 325, 346, 352, 415, 437, 522, 702, 867].into_iter().filter(|n| matches!(lage, Lage::Eigen) && *n >= bis);
    let nummern: Vec<u64> = einzeln.map_or((0..bis).chain(gefunden).collect(), |n| vec![n]);
    // (mehrere nebeneinander; jede hat ihren eigenen Faden und damit ihre eigene Spotify-Pause)
    let faeden = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let naechste = std::sync::atomic::AtomicUsize::new(0);
    let ergebnis = std::sync::Mutex::new((BTreeMap::new(), BTreeMap::new(), BTreeMap::new()));
    std::thread::scope(|s| {
        for _ in 0..faeden {
            s.spawn(|| {
                while let Some(&nr) = nummern.get(naechste.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let start = std::time::Instant::now();
                    let w = spielen(nr, lage);
                    // (eine einzelne Abfolge braucht Sekunden; viel länger heißt, dass sich etwas im Kreis dreht)
                    if std::env::var("DAUERN").is_ok() {
                        println!("fertig {lage:?} {nr}: {} ms", start.elapsed().as_millis());
                    }
                    let mut e = ergebnis.lock().unwrap();
                    for (b, n) in &w.bekannte {
                        *e.0.entry(*b).or_insert(0) += n;
                    }
                    for (b, n) in &w.gezaehlt {
                        *e.1.entry(*b).or_insert(0) += n;
                    }
                    if let Some(f) = w.neue.first() {
                        let zuletzt = w.protokoll[w.protokoll.len().saturating_sub(12)..].join("\n    ");
                        e.2.insert(nr, format!("ABLAUF={nr}: {f}\n    {zuletzt}"));
                    }
                }
            });
        }
    });
    let (bekannte, gezaehlt, neue) = ergebnis.into_inner().unwrap();
    println!("{lage:?}\nbekannt: {bekannte:?}\ngezählt: {gezaehlt:?}");
    assert!(neue.is_empty(), "{} Abfolgen mit Fehlern:\n{}", neue.len(), neue.into_values().collect::<Vec<_>>().join("\n"));
}

fn spielen(nr: u64, lage: Lage) -> Welt {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap();
    rt.block_on(async {
        let mut w = Welt::neu(nr, lage).await;
        for _ in 0..SCHRITTE {
            w.schritt().await;
            w.vergleich("ok");
            if !w.neue.is_empty() && std::env::var("VERGLEICH").is_err() {
                break;
            }
        }
        w
    })
}

/// Rückmeldung 27.12.2026: an der Box sortiert, neu gestartet, die Playlist angetippt. Sie begann mit Titel 21 von 22 und
/// spielte weiter durcheinander, obwohl „Zufall“ aus war
#[tokio::test(start_paused = true)]
async fn sortiert_neu_gestartet_und_der_reihe_nach() {
    for nr in [9_000, 9_002, 9_004, 9_006] {
        let mut w = Welt::neu(nr, Lage::Eigen).await;
        w.antippen(false).await;
        w.ruhe(true).await;
        let letztes = w.zeigt().tracks.len() - 1;
        w.p.app.on_command(Command::TrackMove(letztes, 0)).await;
        w.ruhe(false).await;
        w.anhalten().await;
        // Neustart: Soloist mischt noch vom letzten Mal und hat nichts geladen
        w.sp = Spieler { zufall: true, ..Spieler::neu(&w.id, nr) };
        w.probe = Probe::neu();
        (w.p.app.current, w.p.app.now) = (None, NowPlaying::default());
        w.antippen(false).await;
        let soll = w.sp.dort();
        assert_ne!(soll, sortiert(&soll), "sortiert");
        for lied in &soll {
            assert_eq!((&w.sp.jetzt, w.sp.laut), (lied, 100), "{nr}");
            assert_eq!(&w.zeigt().track, lied);
            w.p.app.on_command(Command::Next).await;
            w.ruhe(false).await;
        }
        assert!(w.neue.is_empty(), "{:?}", w.neue);
    }
}
