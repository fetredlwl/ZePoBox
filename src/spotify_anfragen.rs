//! Wie viele Anfragen die Box an Spotify stellt, und was einer Pause vorausging.
//!
//! Spotify sagt nur „zu viele Anfragen“, nicht welche. Das Protokoll reicht oft nur bis zum letzten Einschalten zurück,
//! die Ursache einer Pause war danach nicht mehr zu finden (Rückmeldung 25.12.2026). Darum zählt die Box je Stunde mit
//! und merkt sich das auf der Karte: nur Art, Anlass und Anzahl, nie Namen, Nummern oder Suchwörter.
//!
//! Dazu die letzten 500 Anfragen einzeln und die letzten zehn Pausen mit ihrem Auslöser. Künstler heißen dort 1, 2, 3 …;
//! nach dem Einschalten bekommt jeder eine neue Zahl, damit seine Spotify-Nummer nirgends stehen muss.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::diagnose::ereignis::{SpotifyAnfragen, SpotifyDavor, SpotifyGrund, SpotifyVon, SpotifyWas};
use crate::state::now_secs;

const STUNDE: u64 = 3600;
const TAG: u64 = 86_400;
const MAX_STUNDEN: usize = 60;
/// Auf die Karte: nach so vielen Anfragen oder nach dieser Zeit
const SCHREIBEN_ANZAHL: u32 = 50;
const SCHREIBEN_ZEIT: Duration = Duration::from_secs(300);
/// So viele Anfragen stehen einzeln da
const EINZELN: usize = 500;
const MAX_PAUSEN: usize = 10;
const MAX_STARTS: usize = 20;
/// Abgewiesene Kinder: Tippen sie weiter, schreibt die Box nicht jedes Mal
const SAMMELN: Duration = Duration::from_secs(5);

tokio::task_local! {
    static VON: SpotifyVon;
}

/// Alle Anfragen in `arbeit` zählen zu diesem Anlass
pub async fn fuer<T>(von: SpotifyVon, arbeit: impl Future<Output = T>) -> T {
    VON.scope(von, arbeit).await
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Stunde {
    /// Beginn (Sekunden seit 1970)
    ab: u64,
    zahl: Vec<SpotifyAnfragen>,
}

/// Eine Anfrage (auf der Karte als kurze Reihe, sonst wären 500 davon unnötig groß)
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "Reihe", into = "Reihe")]
struct Anfrage {
    um: u64,
    was: SpotifyWas,
    von: SpotifyVon,
    /// Antwort von Spotify; 0: keine
    status: u16,
    /// Seite der Liste; 0: keine Liste
    seite: u32,
    /// Künstler 1, 2, 3 …; 0: keiner
    kuenstler: u32,
}

type Reihe = (u64, SpotifyWas, SpotifyVon, u16, u32, u32);

impl From<Reihe> for Anfrage {
    fn from((um, was, von, status, seite, kuenstler): Reihe) -> Self {
        Anfrage { um, was, von, status, seite, kuenstler }
    }
}

impl From<Anfrage> for Reihe {
    fn from(a: Anfrage) -> Self {
        (a.um, a.was, a.von, a.status, a.seite, a.kuenstler)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Pause {
    /// 0: unbekannt, die Pause begann vor dem Update auf diese Version
    seit: u64,
    bis: u64,
    /// Anfragen der 24 Stunden davor
    davor: Vec<SpotifyAnfragen>,
    /// So lange, sagte Spotify (None: Es nannte keine Zeit)
    #[serde(default)]
    sekunden: Option<u64>,
    /// None: aus einer älteren Version
    #[serde(default)]
    genau: Option<SpotifyDavor>,
    /// So oft hieß es am Display deswegen „Spotify macht gerade Pause“
    #[serde(default)]
    abgewiesen: u32,
    /// Das Ende steht in der Diagnose
    #[serde(default)]
    gemeldet: bool,
}

impl Pause {
    fn laeuft(&self, jetzt: u64) -> bool {
        self.seit <= jetzt && self.bis > jetzt
    }
}

/// Die Box wurde eingeschaltet
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Start {
    um: u64,
    /// Freigegebene Künstler, und wie viele davon noch nicht ganz gelesen sind
    kuenstler: usize,
    offen: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Buch {
    stunden: Vec<Stunde>,
    /// (nur aus älteren Versionen: da stand nur die jüngste)
    #[serde(skip_serializing)]
    pause: Option<Pause>,
    /// Die letzten Pausen, die jüngste am Ende
    pausen: Vec<Pause>,
    einzeln: VecDeque<Anfrage>,
    starts: Vec<Start>,
}

fn dazu(liste: &mut Vec<SpotifyAnfragen>, was: SpotifyWas, von: SpotifyVon, n: u32) {
    match liste.iter_mut().find(|a| (a.was, a.von) == (was, von)) {
        Some(a) => a.n = a.n.saturating_add(n),
        None => liste.push(SpotifyAnfragen { was, von, n }),
    }
}

impl Buch {
    fn zaehlen(&mut self, jetzt: u64, was: SpotifyWas, von: SpotifyVon) {
        let ab = jetzt - jetzt % STUNDE;
        // (Stunden „in der Zukunft“ bleiben: Direkt nach dem Einschalten geht die Uhr manchmal noch nach)
        self.stunden.retain(|s| s.ab + TAG + STUNDE > jetzt);
        match self.stunden.iter_mut().find(|s| s.ab == ab) {
            Some(s) => dazu(&mut s.zahl, was, von, 1),
            None => self.stunden.push(Stunde { ab, zahl: vec![SpotifyAnfragen { was, von, n: 1 }] }),
        }
        if self.stunden.len() > MAX_STUNDEN {
            self.stunden.remove(0);
        }
    }

    /// Die letzten 24 Stunden, das meiste zuerst
    fn tag(&self, jetzt: u64) -> Vec<SpotifyAnfragen> {
        let mut out = Vec::new();
        for a in self.stunden.iter().filter(|s| s.ab <= jetzt && s.ab + TAG > jetzt).flat_map(|s| &s.zahl) {
            dazu(&mut out, a.was, a.von, a.n);
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.n));
        out
    }

    fn einzeln(&mut self, a: Anfrage) {
        self.einzeln.push_back(a);
        while self.einzeln.len() > EINZELN {
            self.einzeln.pop_front();
        }
    }

    /// Die Anfragen der letzten `sekunden`
    fn letzte(&self, jetzt: u64, sekunden: u64) -> impl Iterator<Item = &Anfrage> {
        self.einzeln.iter().filter(move |a| a.um <= jetzt && a.um + sekunden > jetzt)
    }

    /// Spotify bremst. Falsch: Es ist noch dieselbe Pause (eine zweite Anfrage war schon unterwegs)
    fn pause(&mut self, jetzt: u64, bis: u64, sekunden: Option<u64>, grund: SpotifyGrund, ausloeser: Option<Anfrage>) -> bool {
        if let Some(p) = self.pausen.last_mut().filter(|p| p.laeuft(jetzt)) {
            p.bis = p.bis.max(bis);
            return false;
        }
        let davor = self.tag(jetzt);
        let zahl = |s| self.letzte(jetzt, s).count() as u32;
        let kuenstler = self.letzte(jetzt, STUNDE).map(|a| a.kuenstler).filter(|k| *k > 0).collect::<HashSet<_>>().len() as u32;
        let genau = ausloeser.map(|a| SpotifyDavor {
            grund,
            was: a.was,
            von: a.von,
            seite: a.seite,
            in_30_s: zahl(30),
            in_5_min: zahl(300),
            in_60_min: zahl(STUNDE),
            in_24_h: davor.iter().map(|a| a.n).sum(),
            kuenstler_60_min: kuenstler,
        });
        self.pause_dazu(Pause { seit: jetzt, bis, davor, sekunden, genau, abgewiesen: 0, gemeldet: false });
        true
    }

    fn pause_dazu(&mut self, p: Pause) {
        self.pausen.push(p);
        if self.pausen.len() > MAX_PAUSEN {
            self.pausen.remove(0);
        }
    }

    /// Nach dem Einschalten: `sperre` ist das Ende der jüngsten Pause (0: noch nie eine)
    fn uebernehmen(&mut self, sperre: u64) {
        if let Some(mut p) = self.pause.take().filter(|_| self.pausen.is_empty()) {
            p.gemeldet = true;
            self.pausen.push(p);
        }
        // (eine Pause, von der nur das Ende bekannt ist; beide Zeiten entstehen kurz nacheinander)
        if sperre > 0 && !self.pausen.iter().any(|p| p.bis + 5 >= sperre) {
            self.pause_dazu(Pause { seit: 0, bis: sperre, davor: Vec::new(), sekunden: None, genau: None, abgewiesen: 0, gemeldet: true });
        }
    }

    fn abgewiesen(&mut self, jetzt: u64) -> bool {
        let Some(p) = self.pausen.last_mut().filter(|p| p.laeuft(jetzt)) else { return false };
        p.abgewiesen += 1;
        true
    }

    /// Ist seit der letzten Anfrage eine Pause zu Ende gegangen? Wie oft die Box deswegen ein Kind abwies
    fn zu_ende(&mut self, jetzt: u64) -> Option<u32> {
        let p = self.pausen.last_mut().filter(|p| !p.gemeldet && p.bis <= jetzt)?;
        p.gemeldet = true;
        Some(p.abgewiesen)
    }

    /// Die einzelnen Anfragen zum Lesen: Gleiches hintereinander in einer Zeile, das Neueste zuerst
    fn verlauf(&self) -> Vec<Value> {
        let mut gruppen: Vec<(Anfrage, Anfrage, u32)> = Vec::new();
        for a in &self.einzeln {
            match gruppen.last_mut() {
                Some((_, z, n)) if (z.was, z.von, z.status, z.kuenstler) == (a.was, a.von, a.status, a.kuenstler) && a.um >= z.um && a.um - z.um < 120 => (*z, *n) = (*a, *n + 1),
                _ => gruppen.push((*a, *a, 1)),
            }
        }
        let zeile = |(a, z, n): &(Anfrage, Anfrage, u32)| {
            json!({ "von_um": a.um, "bis_um": z.um, "n": n, "was": a.was, "von": a.von, "status": a.status, "seite": a.seite, "bis_seite": z.seite, "kuenstler": a.kuenstler })
        };
        gruppen.iter().rev().take(60).map(zeile).collect()
    }
}

#[derive(Default)]
struct Stand {
    buch: Buch,
    datei: Option<PathBuf>,
    offen: u32,
    geschrieben: Option<Instant>,
    /// Zahl der Künstler seit dem Einschalten (nur im Speicher, nie auf der Karte)
    nummern: HashMap<String, u32>,
    /// Anfragen seit dem Einschalten
    gezaehlt: u64,
    /// Gleich schreibt die Box ohnehin
    geplant: bool,
}

impl Stand {
    /// Dieselbe Zahl für denselben Künstler, bis die Box ausgeht
    fn nummer(&mut self, id: &str) -> u32 {
        // (weiterzählen, sonst wäre „Künstler 1“ von gestern ein anderer als der von heute)
        let naechste = self.buch.einzeln.iter().map(|a| a.kuenstler).max().unwrap_or(0).max(self.nummern.len() as u32) + 1;
        *self.nummern.entry(id.into()).or_insert(naechste)
    }

    /// Eine Anfrage geht los. Ergebnis: ihre laufende Nummer, für die Antwort
    fn anfrage(&mut self, jetzt: u64, was: SpotifyWas, von: SpotifyVon, url: &str) -> u64 {
        let kuenstler = kuenstler_aus(url).map_or(0, |id| self.nummer(id));
        self.buch.zaehlen(jetzt, was, von);
        self.buch.einzeln(Anfrage { um: jetzt, was, von, status: 0, seite: seite_aus(url), kuenstler });
        self.gezaehlt += 1;
        self.gezaehlt
    }

    fn finden(&mut self, nr: u64) -> Option<&mut Anfrage> {
        let zurueck = usize::try_from(self.gezaehlt.checked_sub(nr)?).ok()?;
        let platz = self.buch.einzeln.len().checked_sub(zurueck + 1)?;
        self.buch.einzeln.get_mut(platz)
    }

    /// Was zu schreiben ist (geschrieben wird ohne die Sperre: Niemand wartet auf die Karte)
    fn auftrag(&mut self) -> Option<(PathBuf, Vec<u8>)> {
        (self.offen, self.geschrieben) = (0, Some(Instant::now()));
        Some((self.datei.clone()?, serde_json::to_vec(&self.buch).ok()?))
    }
}

/// Schreibt immer nur einer, und zwar den neuesten Stand
static KARTE: Mutex<()> = Mutex::new(());

fn schreiben() {
    let _einer = KARTE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((datei, text)) = mit(Stand::auftrag)
        && let Err(e) = crate::state::write_atomic(&datei, &text)
    {
        log::warn!("Spotify-Anfragen nicht gemerkt: {e}");
    }
}

#[cfg(not(test))]
static STAND: Mutex<Option<Stand>> = Mutex::new(None);

#[cfg(not(test))]
fn mit<T>(f: impl FnOnce(&mut Stand) -> T) -> T {
    f(STAND.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

// (in den Tests hat jeder seinen eigenen Stand, sie laufen gleichzeitig)
#[cfg(test)]
thread_local! {
    static STAND: std::cell::RefCell<Stand> = std::cell::RefCell::default();
}

#[cfg(test)]
fn mit<T>(f: impl FnOnce(&mut Stand) -> T) -> T {
    STAND.with(|s| f(&mut s.borrow_mut()))
}

/// `sperre`: Ende der jüngsten Pause laut `spotify-sperre.json` (0: noch nie eine)
pub fn init(datei: &Path, sperre: u64) {
    let mut buch: Buch = std::fs::read(datei).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    buch.uebernehmen(sperre);
    mit(|s| *s = Stand { buch, datei: Some(datei.to_path_buf()), ..Stand::default() });
}

/// `art`: wie im Protokoll, z. B. „artists/albums“
fn was(art: &str) -> SpotifyWas {
    match art {
        "artists/albums" => SpotifyWas::KuenstlerAlben,
        "search" => SpotifyWas::Suche,
        "me" => SpotifyWas::Konto,
        a if a.contains("playlists") => SpotifyWas::Playlists,
        a if a.starts_with("albums") => SpotifyWas::Album,
        _ => SpotifyWas::Sonstiges,
    }
}

/// Die Nummer des Künstlers in „…/artists/NUMMER/albums“
fn kuenstler_aus(url: &str) -> Option<&str> {
    url.split_once("/artists/")?.1.split(['/', '?']).next().filter(|id| !id.is_empty())
}

/// Seite der Liste, ab 1 (0: keine Liste)
fn seite_aus(url: &str) -> u32 {
    let wert = |name: &str| url.split_once('?')?.1.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('=')?.parse::<u32>().ok());
    match (wert("offset"), wert("limit")) {
        (offset, Some(n)) if n > 0 => offset.unwrap_or(0) / n + 1,
        _ => 0,
    }
}

/// Eine Anfrage geht los. Ergebnis: ihre laufende Nummer, für [`antwort`] und [`gebremst`]
pub fn zaehlen(art: &str, url: &str) -> u64 {
    let von = VON.try_with(|v| *v).unwrap_or(SpotifyVon::Wunsch);
    let jetzt = now_secs();
    let (nr, ende, faellig) = mit(|s| {
        let ende = s.buch.zu_ende(jetzt);
        let nr = s.anfrage(jetzt, was(art), von, url);
        s.offen += 1;
        (nr, ende, s.offen >= SCHREIBEN_ANZAHL || s.geschrieben.is_none_or(|g| g.elapsed() >= SCHREIBEN_ZEIT))
    });
    if faellig {
        schreiben();
    }
    if let Some(abgewiesen) = ende {
        crate::diagnose::ereignis(crate::diagnose::ereignis::Ereignis::SpotifyPauseEnde { abgewiesen });
    }
    nr
}

/// Was Spotify auf die Anfrage geantwortet hat
pub fn antwort(nr: u64, status: u16) {
    mit(|s| {
        if let Some(a) = s.finden(nr) {
            a.status = status;
        }
    });
}

/// Warum Spotify bremst: aus der Antwort nur eines von dreien, nie ihr Text
pub fn grund(antwort: &[u8]) -> SpotifyGrund {
    let v: Value = serde_json::from_slice(antwort).unwrap_or_default();
    match v["error"]["reason"].as_str() {
        Some("QUOTA_EXCEEDED") => SpotifyGrund::Kontingent,
        Some(r) if !r.trim().is_empty() => SpotifyGrund::Anderer,
        _ => SpotifyGrund::Keiner,
    }
}

/// Auf die Anfrage `nr` hin nimmt Spotify `sekunden` lang keine an: festhalten, was vorausging (auch in der Diagnose).
/// `laut`: so lange, sagte Spotify selbst
pub fn gebremst(nr: u64, sekunden: u64, laut: Option<u64>, grund: SpotifyGrund) {
    let jetzt = now_secs();
    let neu = mit(|s| {
        let ausloeser = s.finden(nr).copied();
        let neu = s.buch.pause(jetzt, jetzt + sekunden, laut, grund, ausloeser);
        if neu { s.buch.pausen.last().map(|p| (p.davor.clone(), p.genau.clone())) } else { None }
    });
    schreiben();
    if let Some((davor, genau)) = neu {
        crate::diagnose::ereignis(crate::diagnose::ereignis::Ereignis::SpotifyBremst { minuten: sekunden.div_ceil(60), davor, genau });
    }
}

/// Am Display hieß es: „Spotify macht gerade Pause“
pub fn abgewiesen() {
    let planen = mit(|s| s.buch.abgewiesen(now_secs()) && !std::mem::replace(&mut s.geplant, true));
    // (das Display wartet nicht auf die Karte)
    if planen {
        tokio::spawn(async {
            tokio::time::sleep(SAMMELN).await;
            mit(|s| s.geplant = false);
            let _ = tokio::task::spawn_blocking(schreiben).await;
        });
    }
}

/// Die Box ist seit `seit` an. `offen`: freigegebene Künstler, die sie noch nicht ganz gelesen hat
pub fn eingeschaltet(seit: Duration, kuenstler: usize, offen: usize) {
    mit(|s| {
        s.buch.starts.push(Start { um: now_secs().saturating_sub(seit.as_secs()), kuenstler, offen });
        if s.buch.starts.len() > MAX_STARTS {
            s.buch.starts.remove(0);
        }
    });
    schreiben();
}

/// Für die Eltern-App: die letzten 24 Stunden, die Pausen (jüngste zuerst) und was zuletzt gefragt wurde
pub fn uebersicht() -> Value {
    mit(|s| {
        json!({
            "tag": s.buch.tag(now_secs()),
            "pausen": s.buch.pausen.iter().rev().collect::<Vec<_>>(),
            "start": s.buch.starts.last(),
            "verlauf": s.buch.verlauf(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use SpotifyVon::{Abgleich, Vorrat, Wunsch};
    use SpotifyWas::{KuenstlerAlben, Suche};

    #[test]
    fn pause_merkt_sich_was_vorausging() {
        let start = 1_000 * TAG;
        let mut b = Buch::default();
        b.zaehlen(start, Suche, Wunsch); // vor mehr als einem Tag
        for n in 0..30 {
            b.zaehlen(start + TAG + n * 60, KuenstlerAlben, Vorrat);
        }
        b.zaehlen(start + TAG + STUNDE, KuenstlerAlben, Abgleich);
        b.zaehlen(start + TAG + STUNDE, Suche, Wunsch);
        b.zaehlen(start + TAG + STUNDE, Suche, Wunsch);
        let jetzt = start + TAG + 2 * STUNDE;
        let soll = vec![
            SpotifyAnfragen { was: KuenstlerAlben, von: Vorrat, n: 30 },
            SpotifyAnfragen { was: Suche, von: Wunsch, n: 2 },
            SpotifyAnfragen { was: KuenstlerAlben, von: Abgleich, n: 1 },
        ];
        assert_eq!(b.tag(jetzt), soll);
        let keiner = SpotifyGrund::Keiner;
        assert!(b.pause(jetzt, jetzt + 600, Some(600), keiner, None));
        // eine zweite Absage gehört zur selben Pause und verkürzt sie nicht
        assert!(!b.pause(jetzt + 1, jetzt + 60, None, keiner, None) && !b.pause(jetzt + 2, jetzt + 900, None, keiner, None));
        // übersteht das Ausschalten
        let mut b: Buch = serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        let p = b.pausen.last().unwrap();
        assert_eq!((p.seit, p.bis, p.sekunden, &p.davor), (jetzt, jetzt + 900, Some(600), &soll));
        // Tage später eine neue: Die alten Anfragen zählen nicht mehr
        assert!(b.pause(jetzt + 5 * TAG, jetzt + 5 * TAG + 60, None, keiner, None));
        assert_eq!(b.pausen.last().unwrap().davor, []);
        // die Uhr geht nach dem Einschalten nach: nichts geht verloren
        b.zaehlen(start, Suche, Wunsch);
        assert_eq!(b.tag(jetzt).iter().map(|a| a.n).sum::<u32>(), 33);
        assert_eq!(serde_json::from_str::<Buch>("{}").unwrap(), Buch::default());
    }

    const ADRESSE: &str = "https://api.spotify.com/v1/artists/ErfundeneNummer7/albums?market=DE&limit=10&offset=";

    /// 40 Seiten eines Künstlers, dann die Absage
    #[test]
    fn pause_nennt_ausloeser_und_was_davor_lief() {
        let start = 1_000 * TAG;
        let mut s = Stand::default();
        s.anfrage(start, Suche, Wunsch, "https://api.spotify.com/v1/search?q=Geheimes+Wort&type=album&limit=10&offset=10");
        s.anfrage(start + 3000, KuenstlerAlben, Abgleich, "https://api.spotify.com/v1/artists/Andere/albums?limit=10&offset=0");
        let mut nr = 0;
        for n in 0..40 {
            nr = s.anfrage(start + 6000 + n, KuenstlerAlben, Vorrat, &format!("{ADRESSE}{}", n * 10));
            s.finden(nr).unwrap().status = if n == 39 { 429 } else { 200 };
        }
        let jetzt = start + 6040;
        let ausloeser = s.finden(nr).copied();
        assert!(s.buch.pause(jetzt, jetzt + 600, Some(600), SpotifyGrund::Kontingent, ausloeser));
        let genau = SpotifyDavor { grund: SpotifyGrund::Kontingent, was: KuenstlerAlben, von: Vorrat, seite: 40, in_30_s: 29, in_5_min: 40, in_60_min: 41, in_24_h: 42, kuenstler_60_min: 2 };
        assert_eq!(s.buch.pausen[0].genau, Some(genau));
        // Kinder, die in der Pause nicht weiterkamen; danach zählt es nicht mehr dazu
        assert!(s.buch.abgewiesen(jetzt + 5) && s.buch.abgewiesen(jetzt + 9));
        assert_eq!(s.buch.zu_ende(jetzt + 10), None);
        assert!(!s.buch.abgewiesen(jetzt + 600));
        assert_eq!((s.buch.zu_ende(jetzt + 600), s.buch.zu_ende(jetzt + 601)), (Some(2), None), "das Ende einmal");
        // zum Lesen: der ganze Künstler in einer Zeile, die Absage für sich
        let v = s.buch.verlauf();
        assert_eq!((v.len(), &v[0]["status"], &v[1]["n"], &v[1]["seite"], &v[1]["bis_seite"], &v[1]["kuenstler"]), (4, &json!(429), &json!(39), &json!(1), &json!(39), &json!(2)));
        // weder Nummer noch Suchwort
        for text in [serde_json::to_string(&s.buch).unwrap(), Value::from(v).to_string()] {
            assert!(!text.contains("Erfundene") && !text.contains("Geheimes") && !text.contains("Andere"), "{text}");
        }
        assert_eq!((seite_aus("https://x/v1/me"), kuenstler_aus("https://x/v1/me")), (0, None));
        // höchstens 500, die Antwort trifft trotzdem die richtige
        for n in 0..600 {
            nr = s.anfrage(jetzt + 700 + n, Suche, Wunsch, "");
        }
        s.finden(nr - 1).unwrap().status = 200;
        assert_eq!((s.buch.einzeln.len(), s.buch.einzeln[498].status, s.buch.einzeln[499].status), (500, 200, 0));
        assert!(s.finden(nr - 500).is_none() && s.finden(nr + 1).is_none());
    }

    #[test]
    fn grund_der_pause_ohne_den_text() {
        for (antwort, soll) in [
            (r#"{"error":{"status":429,"message":"Too many requests","reason":"QUOTA_EXCEEDED"}}"#, SpotifyGrund::Kontingent),
            (r#"{"error":{"status":429,"reason":"Etwas Neues"}}"#, SpotifyGrund::Anderer),
            (r#"{"error":{"status":429,"message":"API rate limit exceeded"}}"#, SpotifyGrund::Keiner),
            ("Too many requests", SpotifyGrund::Keiner),
            ("", SpotifyGrund::Keiner),
        ] {
            assert_eq!(grund(antwort.as_bytes()), soll, "{antwort}");
        }
    }

    #[test]
    fn pausen_ueberstehen_das_ausschalten() {
        let dir = std::env::temp_dir().join(format!("zepobox-anfragen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let datei = dir.join("spotify-anfragen.json");
        let jetzt = now_secs();
        // aus der Version davor: nur die jüngste Pause; dazu eine spätere, von der nur das Ende bekannt ist
        std::fs::write(&datei, format!(r#"{{"stunden":[],"pause":{{"seit":{},"bis":{},"davor":[]}}}}"#, jetzt - 9000, jetzt - 8000)).unwrap();
        init(&datei, jetzt - 100);
        eingeschaltet(Duration::from_secs(45), 5, 2);
        let nr = zaehlen("artists/albums", &format!("{ADRESSE}30"));
        antwort(nr, 429);
        gebremst(nr, 600, None, SpotifyGrund::Keiner);
        // (aus und wieder an, die Sperre endet eine Sekunde früher als gemerkt)
        for _ in 0..2 {
            init(&datei, now_secs() + 599);
        }
        let u = uebersicht();
        let p = u["pausen"].as_array().unwrap();
        assert_eq!(p.len(), 3, "{u}");
        assert_eq!((&p[0]["genau"]["grund"], &p[0]["genau"]["seite"], &p[0]["sekunden"], &p[1]["seit"], &p[1]["bis"], &p[2]["seit"]), (&json!("keiner"), &json!(4), &Value::Null, &json!(0), &json!(jetzt - 100), &json!(jetzt - 9000)));
        assert_eq!((&u["start"]["kuenstler"], &u["start"]["offen"], &u["verlauf"][0]["status"]), (&json!(5), &json!(2), &json!(429)));
        // derselbe Künstler nach dem Einschalten: eine neue Zahl, keine alte doppelt
        zaehlen("artists/albums", &format!("{ADRESSE}0"));
        assert_eq!(uebersicht()["verlauf"][0]["kuenstler"], json!(2));
        assert!(!std::fs::read_to_string(&datei).unwrap().contains("Erfundene"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn anlass_und_art_der_anfragen() {
        assert_eq!(fuer(Vorrat, async { VON.try_with(|v| *v).ok() }).await, Some(Vorrat));
        assert!(VON.try_with(|v| *v).is_err(), "sonst hat es sich jemand gewünscht");
        for (art, soll) in [
            ("artists/albums", KuenstlerAlben),
            ("search", Suche),
            ("me", SpotifyWas::Konto),
            ("me/playlists", SpotifyWas::Playlists),
            ("playlists/items", SpotifyWas::Playlists),
            ("albums", SpotifyWas::Album),
            ("shows/episodes", SpotifyWas::Sonstiges),
        ] {
            assert_eq!(was(art), soll, "{art}");
        }
    }
}
