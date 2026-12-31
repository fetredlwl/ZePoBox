//! Wie viele Anfragen die Box an Spotify stellt, und was einer Pause vorausging.
//!
//! Spotify sagt nur „zu viele Anfragen“, nicht welche. Das Protokoll reicht oft nur bis zum letzten Einschalten zurück,
//! die Ursache einer Pause war danach nicht mehr zu finden (Rückmeldung 25.12.2026). Darum zählt die Box je Stunde mit
//! und merkt sich das auf der Karte: nur Art, Anlass und Anzahl, nie Namen, Nummern oder Suchwörter.
//!
//! Dazu die letzten 500 Anfragen einzeln und die letzten zehn Pausen mit ihrem Auslöser. Künstler heißen dort 1, 2, 3 …;
//! nach dem Einschalten bekommt jeder eine neue Zahl, damit seine Spotify-Nummer nirgends stehen muss.
//! Was niemand angetippt hat (Abgleich, Vorrat), hat ein festes Budget: Sonst liest der Hintergrund so lange, bis Spotify
//! auch die Suche des Kindes sperrt. Was ein Mensch antippt, zählt nicht dagegen und wird davon nie aufgehalten.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::diagnose::ereignis::{Ereignis, SpotifyAnfragen, SpotifyBereich, SpotifyDavor, SpotifyGrund, SpotifyVon, SpotifyWas};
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

/// Budget des Hintergrunds in 24 Stunden und je Stunde. Geschätzt: Spotify nennt keine Zahlen, und mehrere Boxen mit
/// demselben Entwicklerkonto teilen sich eins
const BUDGET_TAG: u32 = 60;
const BUDGET_STUNDE: u32 = 10;
/// In der ersten Stunde nach einer Pause: Gleich wieder voll loszulegen brachte wohl die nächste
const BUDGET_DANACH: u32 = 5;
/// So lange ruht der Vorrat der Suche nach einer Pause ganz (wie im Fork); Playlists und Abos dürfen gleich wieder
const VORRAT_RUHT: u64 = 6 * STUNDE;
/// Davon höchstens für den Vorrat der Suche: Der Rest bleibt für Playlists und Abos
const BUDGET_VORRAT: u32 = 40;
/// So lange gilt das halbe Budget, nachdem Spotify ein Kontingent für aufgebraucht erklärt hat
const HALB: u64 = 7 * TAG;
/// Davor geht die Uhr sicher falsch (24.09.2026): Der Hintergrund wartet, bis sie stimmt
const UHR_AB: u64 = 1_790_208_000;

/// So viele Anfragen darf ein Abgleich, auf den ein Mensch wartet, sofort stellen; der Rest geht vom Budget ab
pub const GLEICH: u32 = 5;

/// So viele Seiten holt die Box in 60 Minuten, weil ein Kind weiterblättert. Wischt es bei 400 Alben bis ans Ende, wären
/// es sonst 39 kurz hintereinander; den Rest liest der Hintergrund
pub const BLAETTERN: usize = 20;

/// Alben von Künstlern: So viele Anfragen in 24 Stunden, Hintergrund und Antippen zusammen. Bei genau 100 sperrte Spotify
/// den Bereich am 26.12.2026 für zwölf Stunden; ob das die Grenze ist, sagt es nicht. Danach zeigt die Box, was sie kennt
const ALBEN_TAG: u32 = 60;
/// Etwas mehr, wenn sie von dem Künstler noch gar nichts kennt
const ALBEN_TAG_ERSTE: u32 = 80;

tokio::task_local! {
    static ERSTE: ();
    static VON: SpotifyVon;
    static BLAETTERT: ();
    static NOCH: std::cell::Cell<u32>;
}

/// Wer fragt gerade?
pub fn von() -> SpotifyVon {
    match NOCH.try_with(std::cell::Cell::get) {
        Ok(0) => SpotifyVon::Abgleich,
        _ => VON.try_with(|v| *v).unwrap_or(SpotifyVon::Wunsch),
    }
}

/// Gilt eine Grenze: der Hintergrund, ein verlangter Abgleich mit seinen ersten Anfragen oder Weiterblättern
pub fn mit_budget() -> bool {
    von() != SpotifyVon::Wunsch || NOCH.try_with(|_| ()).is_ok() || blaettert()
}

/// Blättert das Kind gerade weiter?
pub fn blaettert() -> bool {
    BLAETTERT.try_with(|_| ()).is_ok()
}

/// Das Kind ist am Ende einer Reihe: Die Anfragen in `arbeit` gehen nur hinaus, solange [`BLAETTERN`] reicht
pub async fn blaettern<T>(arbeit: impl Future<Output = T>) -> T {
    BLAETTERT.scope((), arbeit).await
}

/// Ohne diese Anfrage hätte die Box zu dem Künstler gar nichts zu zeigen
pub async fn erste<T>(arbeit: impl Future<Output = T>) -> T {
    ERSTE.scope((), arbeit).await
}

/// Darf ein Kind noch weiterblättern? (Sind die Alben für heute verbraucht, ruht auch das Blättern in Treffern)
pub fn blaettern_frei() -> bool {
    let jetzt = now_secs();
    mit(|s| s.buch.blaettern_frei(jetzt) && s.buch.alben(jetzt) < ALBEN_TAG)
}

/// Jemand hat den Abgleich verlangt: die ersten Anfragen sofort, was mehr ist, im Budget des Hintergrunds
pub async fn gewuenschter_abgleich<T>(arbeit: impl Future<Output = T>) -> T {
    NOCH.scope(std::cell::Cell::new(GLEICH), fuer(SpotifyVon::Wunsch, arbeit)).await
}

/// Hat das gerade niemand angetippt?
pub fn im_hintergrund() -> bool {
    von() != SpotifyVon::Wunsch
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
    /// Es ruht nur dieser Bereich (None: alles)
    #[serde(default)]
    nur: Option<SpotifyBereich>,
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
    /// Angefangene Listen (Kacheln, Abos), die der Hintergrund noch zu Ende liest
    #[serde(default)]
    listen: usize,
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
    /// Bis dahin gilt das halbe Budget
    halb_bis: u64,
    /// Wann ein Kind weitergeblättert hat
    geblaettert: Vec<u64>,
    /// Für welchen Tag (Tage seit 1970) der vorige schon in der Diagnose steht
    tag_gemeldet: u64,
}

fn dazu(liste: &mut Vec<SpotifyAnfragen>, was: SpotifyWas, von: SpotifyVon, n: u32) {
    match liste.iter_mut().find(|a| (a.was, a.von) == (was, von)) {
        Some(a) => a.n = a.n.saturating_add(n),
        None => liste.push(SpotifyAnfragen { was, von, n }),
    }
}

impl Buch {
    /// (nach beiden Seiten: Die Uhr geht nach dem Einschalten manchmal nach, oder sie ging vor)
    fn blaettern_frei(&self, jetzt: u64) -> bool {
        self.geblaettert.iter().filter(|t| t.abs_diff(jetzt) < STUNDE).count() < BLAETTERN
    }

    fn geblaettert(&mut self, jetzt: u64) {
        self.geblaettert.retain(|t| t.abs_diff(jetzt) < STUNDE);
        self.geblaettert.push(jetzt);
    }

    fn zaehlen(&mut self, jetzt: u64, was: SpotifyWas, von: SpotifyVon) {
        let ab = jetzt - jetzt % STUNDE;
        // (Stunden „in der Zukunft“ bleiben: Direkt nach dem Einschalten geht die Uhr manchmal noch nach)
        // (… aber nicht die von Tagen voraus: Da ging sie vor. Steht die Uhr noch ganz falsch, wird nichts weggeworfen)
        if jetzt >= UHR_AB {
            self.stunden.retain(|s| s.ab + TAG + STUNDE > jetzt && s.ab <= jetzt + TAG + STUNDE);
        }
        match self.stunden.iter_mut().find(|s| s.ab == ab) {
            Some(s) => dazu(&mut s.zahl, was, von, 1),
            None => self.stunden.push(Stunde { ab, zahl: vec![SpotifyAnfragen { was, von, n: 1 }] }),
        }
        if self.stunden.len() > MAX_STUNDEN {
            self.stunden.remove(0);
        }
    }

    /// Beim ersten Mal an einem neuen Tag: die Anfragen vom vorigen, das meiste zuerst
    fn gestern(&mut self, jetzt: u64) -> Option<Vec<SpotifyAnfragen>> {
        let heute = jetzt / TAG;
        if jetzt < UHR_AB || self.tag_gemeldet == heute {
            return None;
        }
        self.tag_gemeldet = heute;
        let mut out = Vec::new();
        for a in self.stunden.iter().filter(|s| s.ab / TAG + 1 == heute).flat_map(|s| &s.zahl) {
            dazu(&mut out, a.was, a.von, a.n);
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.n));
        (!out.is_empty()).then_some(out)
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

    /// Anfragen des Hintergrunds in der letzten `spanne`, eher zu viele: Es zählt jede Stunde, die hineinragt, und auch
    /// was scheinbar noch bevorsteht (die Uhr geht nach dem Einschalten manchmal nach)
    fn hintergrund(&self, jetzt: u64, spanne: u64, nur: Option<SpotifyVon>) -> u32 {
        let zaehlt = |a: &&SpotifyAnfragen| a.von != SpotifyVon::Wunsch && nur.is_none_or(|v| a.von == v);
        self.stunden.iter().filter(|s| s.ab + STUNDE + spanne > jetzt && s.ab <= jetzt + TAG + STUNDE).flat_map(|s| &s.zahl).filter(zaehlt).map(|a| a.n).sum()
    }

    /// Alben von Künstlern in den letzten 24 Stunden, eher zu viele (wie [`Buch::hintergrund`])
    fn alben(&self, jetzt: u64) -> u32 {
        self.stunden.iter().filter(|s| s.ab + STUNDE + TAG > jetzt && s.ab <= jetzt + TAG + STUNDE).flat_map(|s| &s.zahl).filter(|a| a.was == SpotifyWas::KuenstlerAlben).map(|a| a.n).sum()
    }

    /// Spotify bremst. Falsch: Es ist noch dieselbe Pause (eine zweite Anfrage war schon unterwegs)
    fn pause(&mut self, jetzt: u64, bis: u64, sekunden: Option<u64>, grund: SpotifyGrund, ausloeser: Option<Anfrage>, nur: Option<SpotifyBereich>) -> bool {
        if let Some(p) = self.pausen.iter_mut().rev().find(|p| p.laeuft(jetzt) && p.nur == nur) {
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
        self.pause_dazu(Pause { seit: jetzt, bis, davor, sekunden, genau, nur, abgewiesen: 0, gemeldet: false });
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
        // (0.0.19 schrieb den Grund schon auf, kannte das halbe Budget danach aber noch nicht)
        if self.halb_bis == 0 && let Some(p) = self.pausen.iter().rev().find(|p| p.genau.as_ref().is_some_and(|g| g.grund == SpotifyGrund::Kontingent)) {
            self.halb_bis = p.seit + HALB;
        }
        // (eine Pause, von der nur das Ende bekannt ist; beide Zeiten entstehen kurz nacheinander)
        if sperre > 0 && !self.pausen.iter().any(|p| p.bis + 5 >= sperre) {
            self.pause_dazu(Pause { seit: 0, bis: sperre, davor: Vec::new(), sekunden: None, genau: None, nur: None, abgewiesen: 0, gemeldet: true });
        }
    }

    fn abgewiesen(&mut self, jetzt: u64) -> bool {
        let Some(p) = self.pausen.iter_mut().rev().find(|p| p.laeuft(jetzt)) else { return false };
        p.abgewiesen += 1;
        true
    }

    /// Ging vor `ab` bis `bis` Sekunden eine Pause zu Ende?
    fn pause_vor(&self, jetzt: u64, ab: u64, bis: u64) -> bool {
        self.pausen.iter().any(|p| p.bis + ab <= jetzt && jetzt < p.bis + bis)
    }

    /// Ist seit der letzten Anfrage eine Pause zu Ende gegangen? Wie oft die Box deswegen ein Kind abwies
    fn zu_ende(&mut self, jetzt: u64) -> Option<u32> {
        let p = self.pausen.iter_mut().find(|p| !p.gemeldet && p.bis <= jetzt)?;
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
    /// Anfragen des Hintergrunds seit dem Start: Springt die Uhr vor, gibt es trotzdem kein neues Budget
    laufend: Vec<(Instant, SpotifyVon)>,
    /// Der Abgleich wartet auf sein Budget
    abgleich_wartet: bool,
    /// Schon gemeldet: Dieser Bereich ruht, und jener geht trotzdem
    gemeldet: Vec<(SpotifyBereich, SpotifyBereich)>,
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

    /// 2, solange nach einem aufgebrauchten Kontingent nur das halbe Budget gilt.
    /// (Liegt das Ende weiter weg als eine Woche, ging die Uhr damals vor)
    fn teiler(&self, jetzt: u64, dann: u64) -> u32 {
        if (dann..=jetzt + HALB).contains(&self.buch.halb_bis) { 2 } else { 1 }
    }

    /// Darf `von` in `in_sekunden` fragen?
    fn frei(&self, jetzt: u64, von: SpotifyVon, in_sekunden: u64) -> bool {
        if von == SpotifyVon::Wunsch {
            return true;
        }
        if jetzt < UHR_AB {
            return false;
        }
        let dann = jetzt + in_sekunden;
        let teiler = self.teiler(jetzt, dann);
        let gezaehlt = |spanne: u64, nur: Option<SpotifyVon>| {
            let laufend = self.laufend.iter().filter(|(t, v)| nur.is_none_or(|n| n == *v) && t.elapsed().as_secs() + in_sekunden < spanne).count() as u32;
            self.buch.hintergrund(dann, spanne, nur).max(laufend)
        };
        let ruht = if von == SpotifyVon::Vorrat { VORRAT_RUHT } else { 0 };
        if ruht > 0 && self.buch.pause_vor(dann, 0, ruht) {
            return false;
        }
        let je_stunde = if self.buch.pause_vor(dann, ruht, ruht + STUNDE) { BUDGET_DANACH } else { BUDGET_STUNDE };
        self.buch.alben(dann) < ALBEN_TAG
            && gezaehlt(TAG, None) < BUDGET_TAG / teiler
            && gezaehlt(STUNDE, None) < je_stunde.min(BUDGET_STUNDE / teiler)
            && (von != SpotifyVon::Vorrat || gezaehlt(TAG, Some(SpotifyVon::Vorrat)) < BUDGET_VORRAT / teiler)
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
fn mit<T>(f: impl FnOnce(&mut Stand) -> T) -> T {
    static STAND: Mutex<Option<Stand>> = Mutex::new(None);
    f(STAND.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

/// (jeder Test zählt für sich)
#[cfg(test)]
fn mit<T>(f: impl FnOnce(&mut Stand) -> T) -> T {
    thread_local!(static STAND: std::cell::RefCell<Stand> = std::cell::RefCell::default());
    STAND.with(|s| f(&mut s.borrow_mut()))
}

/// `sperre`: Ende der jüngsten Pause laut `spotify-sperre.json` (0: noch nie eine)
pub fn init(datei: &Path, sperre: u64) {
    let mut buch: Buch = std::fs::read(datei).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    buch.uebernehmen(sperre);
    mit(|s| *s = Stand { buch, datei: Some(datei.to_path_buf()), ..Stand::default() });
}

/// `art`: wie im Protokoll, z. B. „artists/albums“
pub fn was(art: &str) -> SpotifyWas {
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

/// Darf, wer gerade fragt, noch? (Ein Mensch immer)
pub fn frei() -> bool {
    let von = von();
    mit(|s| s.frei(now_secs(), von, 0))
}

/// Wartet der Abgleich auf sein Budget? (`Some`: neu setzen)
pub fn abgleich_wartet(neu: Option<bool>) -> bool {
    mit(|s| {
        s.abgleich_wartet = neu.unwrap_or(s.abgleich_wartet);
        s.abgleich_wartet
    })
}

/// In wie vielen Sekunden der Hintergrund wieder fragen darf (0: gleich)
pub fn frei_in(von: SpotifyVon) -> u64 {
    let jetzt = now_secs();
    mit(|s| if s.frei(jetzt, von, 0) { 0 } else { (1..=26 * 6).map(|n| n * 600).find(|t| s.frei(jetzt, von, *t)).unwrap_or(STUNDE) })
}

/// Eine Anfrage geht los. Ergebnis: ihre laufende Nummer, für [`antwort`] und [`gebremst`]. None: Das Budget des
/// Hintergrunds oder das Weiterblättern ist aufgebraucht, sie darf nicht hinaus
pub fn nehmen(was: SpotifyWas, url: &str) -> Option<u64> {
    let von = von();
    let jetzt = now_secs();
    let (nr, ende, faellig) = mit(|s| {
        let alben = was == SpotifyWas::KuenstlerAlben;
        let erste = ERSTE.try_with(|_| ()).is_ok();
        if !s.frei(jetzt, von, 0) || blaettert() && !s.buch.blaettern_frei(jetzt) || alben && s.buch.alben(jetzt) >= if erste { ALBEN_TAG_ERSTE } else { ALBEN_TAG } {
            return None;
        }
        if blaettert() {
            s.buch.geblaettert(jetzt);
        }
        let ende = s.buch.zu_ende(jetzt);
        let nr = s.anfrage(jetzt, was, von, url);
        s.offen += 1;
        if von == SpotifyVon::Wunsch {
            return Some((nr, ende, alben || s.offen >= SCHREIBEN_ANZAHL || s.geschrieben.is_none_or(|g| g.elapsed() >= SCHREIBEN_ZEIT)));
        }
        s.laufend.retain(|(t, _)| t.elapsed().as_secs() < TAG);
        s.laufend.push((Instant::now(), von));
        // (gleich auf die Karte, höchstens 60-mal am Tag, ebenso die Alben von Künstlern: Aus- und Einschalten bringt kein neues Budget)
        Some((nr, ende, true))
    })?;
    let _ = NOCH.try_with(|n| n.set(n.get().saturating_sub(1)));
    if faellig {
        schreiben();
    }
    if let Some(abgewiesen) = ende {
        crate::diagnose::ereignis(Ereignis::SpotifyPauseEnde { abgewiesen });
    }
    Some(nr)
}

/// Spotify hat geantwortet. Ruht gerade ein anderer Bereich, sind die Kontingente getrennt: einmal je Pause melden
pub fn geklappt(geht: SpotifyBereich) {
    for (ruht, _) in crate::spotify_api::pausen() {
        if ruht != geht && mit(|s| !s.gemeldet.contains(&(ruht, geht)) && { s.gemeldet.push((ruht, geht)); true }) {
            crate::diagnose::ereignis(Ereignis::SpotifyTrotzPause { ruht, geht });
        }
    }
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
/// `laut`: so lange, sagte Spotify selbst. `nur`: Es ruht nur dieser Bereich
pub fn gebremst(nr: u64, sekunden: u64, laut: Option<u64>, grund: SpotifyGrund, nur: Option<SpotifyBereich>) {
    let jetzt = now_secs();
    let neu = mit(|s| {
        if grund == SpotifyGrund::Kontingent {
            s.buch.halb_bis = jetzt + HALB;
        }
        let ausloeser = s.finden(nr).copied();
        let neu = s.buch.pause(jetzt, jetzt + sekunden, laut, grund, ausloeser, nur);
        if neu && let Some(b) = nur {
            s.gemeldet.retain(|(ruht, _)| *ruht != b);
        }
        if neu { s.buch.pausen.last().map(|p| (p.davor.clone(), p.genau.clone())) } else { None }
    });
    schreiben();
    if let Some((davor, genau)) = neu {
        crate::diagnose::ereignis(crate::diagnose::ereignis::Ereignis::SpotifyBremst { minuten: sekunden.div_ceil(60), davor, genau });
    }
}

/// Als hätte die Box noch nie gefragt
#[cfg(test)]
pub fn vergessen() {
    mit(|s| *s = Stand::default());
}

/// Weiterblättern aufgebraucht oder wieder frei
#[cfg(test)]
pub fn geblaettert_bis(voll: bool) {
    mit(|s| s.buch.geblaettert = if voll { vec![now_secs(); BLAETTERN] } else { Vec::new() });
}

#[cfg(test)]
pub fn zuletzt_abgewiesen() -> u32 {
    mit(|s| s.buch.pausen.last().map_or(0, |p| p.abgewiesen))
}

/// Jede Sekunde: an einem neuen Tag die Zahlen vom vorigen in die Diagnose
pub fn tageswechsel() {
    if let Some(zahl) = mit(|s| s.buch.gestern(now_secs())) {
        crate::diagnose::ereignis(Ereignis::SpotifyTag { zahl });
        // (sonst stünde derselbe Tag nach dem Ausschalten noch einmal darin)
        std::thread::spawn(schreiben);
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
        s.buch.starts.push(Start { um: now_secs().saturating_sub(seit.as_secs()), kuenstler, offen, listen: crate::kuenstler::offen() });
        if s.buch.starts.len() > MAX_STARTS {
            s.buch.starts.remove(0);
        }
    });
    schreiben();
}

/// Für die Eltern-App: die letzten 24 Stunden, die Pausen (jüngste zuerst) und was zuletzt gefragt wurde.
/// `freigegeben`: Künstler für die Suche jetzt, und wie viele davon noch nicht ganz gelesen sind
pub fn uebersicht(freigegeben: (usize, usize)) -> Value {
    mit(|s| {
        let jetzt = now_secs();
        let teiler = s.teiler(jetzt, jetzt);
        json!({
            "tag": s.buch.tag(jetzt),
            // (so oft fragt die Box von selbst höchstens am Tag; halbiert: bis wann, sonst 0)
            "grenze": BUDGET_TAG / teiler,
            "grenze_bis": if teiler > 1 { s.buch.halb_bis } else { 0 },
            "freigegeben": { "kuenstler": freigegeben.0, "offen": freigegeben.1 },
            "pausen": s.buch.pausen.iter().rev().collect::<Vec<_>>(),
            "start": s.buch.starts.last(),
            "listen": crate::kuenstler::offen(),
            "verlauf": s.buch.verlauf(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use SpotifyVon::{Abgleich, Vorrat, Wunsch};
    use SpotifyWas::{KuenstlerAlben, Suche};

    /// Weiterblättern: 20 Seiten in 60 Minuten, auch über das Ausschalten hinaus; eine falsche Uhr sperrt nicht ewig
    #[test]
    fn weiterblaettern_je_stunde() {
        let mut b = Buch::default();
        for n in 0..BLAETTERN as u64 {
            assert!(b.blaettern_frei(UHR_AB + n));
            b.geblaettert(UHR_AB + n);
        }
        let b: Buch = serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        assert!(!b.blaettern_frei(UHR_AB + STUNDE - 1) && b.blaettern_frei(UHR_AB + STUNDE));
        assert!(b.blaettern_frei(UHR_AB - TAG));
    }

    /// Sperre vom 26.12.2026 nach genau 100 Anfragen: Alben von Künstlern bleiben weit darunter, egal wer fragt
    #[tokio::test]
    async fn alben_von_kuenstlern_am_tag() {
        let dir = std::env::temp_dir().join(format!("zepobox-alben-tag-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let datei = dir.join("anfragen.json");
        let _ = std::fs::remove_file(&datei);
        init(&datei, 0);
        let nimmt = |was| nehmen(was, "").is_some();
        // der Hintergrund, dann ein Kind, das jeden Künstler antippt
        while fuer(Vorrat, async { nimmt(KuenstlerAlben) }).await {}
        assert_eq!(mit(|s| s.buch.alben(now_secs())), BUDGET_STUNDE);
        while nimmt(KuenstlerAlben) {}
        assert_eq!(mit(|s| s.buch.alben(now_secs())), ALBEN_TAG);
        assert!(!blaettern_frei() && !blaettern(async { nimmt(KuenstlerAlben) }).await);
        assert!(frei_in(Abgleich) > 0 && !fuer(Abgleich, async { nimmt(KuenstlerAlben) }).await);
        // Suchen geht weiter, und ein ganz neuer Künstler auch noch eine Weile
        assert!(nimmt(Suche));
        while erste(async { nimmt(KuenstlerAlben) }).await {}
        assert_eq!(mit(|s| s.buch.alben(now_secs())), ALBEN_TAG_ERSTE);
        // Stecker ziehen hilft nicht
        init(&datei, 0);
        assert!(!erste(async { nimmt(KuenstlerAlben) }).await && nimmt(Suche));
        // am nächsten Tag geht es wieder
        assert_eq!(mit(|s| s.buch.alben(now_secs() + TAG + STUNDE)), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Die Sperre kam noch unter 0.0.19: Das halbe Budget gilt trotzdem
    #[test]
    fn halbes_budget_auch_nach_einer_sperre_vor_dem_update() {
        let genau = SpotifyDavor { grund: SpotifyGrund::Kontingent, was: KuenstlerAlben, von: Vorrat, seite: 22, in_30_s: 1, in_5_min: 3, in_60_min: 46, in_24_h: 134, kuenstler_60_min: 4 };
        let pause = |grund| Pause { seit: UHR_AB + TAG, bis: UHR_AB + TAG + 42_000, davor: Vec::new(), sekunden: Some(42_000), genau: Some(SpotifyDavor { grund, ..genau.clone() }), nur: None, abgewiesen: 0, gemeldet: false };
        let alt = |grund| {
            let mut v = serde_json::to_value(Buch { pausen: vec![pause(grund)], ..Buch::default() }).unwrap();
            v.as_object_mut().unwrap().remove("halb_bis");
            let mut b: Buch = serde_json::from_value(v).unwrap();
            b.uebernehmen(UHR_AB + TAG + 42_000);
            b.halb_bis
        };
        assert_eq!(alt(SpotifyGrund::Kontingent), UHR_AB + TAG + HALB);
        assert_eq!(alt(SpotifyGrund::Keiner), 0);
    }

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
        assert!(b.pause(jetzt, jetzt + 600, Some(600), keiner, None, None));
        // eine zweite Absage gehört zur selben Pause und verkürzt sie nicht
        assert!(!b.pause(jetzt + 1, jetzt + 60, None, keiner, None, None) && !b.pause(jetzt + 2, jetzt + 900, None, keiner, None, None));
        // übersteht das Ausschalten
        let mut b: Buch = serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        let p = b.pausen.last().unwrap();
        assert_eq!((p.seit, p.bis, p.sekunden, &p.davor), (jetzt, jetzt + 900, Some(600), &soll));
        // Tage später eine neue: Die alten Anfragen zählen nicht mehr
        assert!(b.pause(jetzt + 5 * TAG, jetzt + 5 * TAG + 60, None, keiner, None, None));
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
        assert!(s.buch.pause(jetzt, jetzt + 600, Some(600), SpotifyGrund::Kontingent, ausloeser, None));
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
        let nr = nehmen(KuenstlerAlben, &format!("{ADRESSE}30")).unwrap();
        antwort(nr, 429);
        gebremst(nr, 600, None, SpotifyGrund::Keiner, None);
        // (aus und wieder an, die Sperre endet eine Sekunde früher als gemerkt)
        for _ in 0..2 {
            init(&datei, now_secs() + 599);
        }
        let u = uebersicht((7, 1));
        assert_eq!((&u["freigegeben"]["kuenstler"], &u["freigegeben"]["offen"]), (&json!(7), &json!(1)), "von jetzt, nicht vom Einschalten");
        let p = u["pausen"].as_array().unwrap();
        assert_eq!(p.len(), 3, "{u}");
        assert_eq!((&p[0]["genau"]["grund"], &p[0]["genau"]["seite"], &p[0]["sekunden"], &p[1]["seit"], &p[1]["bis"], &p[2]["seit"]), (&json!("keiner"), &json!(4), &Value::Null, &json!(0), &json!(jetzt - 100), &json!(jetzt - 9000)));
        assert_eq!((&u["start"]["kuenstler"], &u["start"]["offen"], &u["verlauf"][0]["status"]), (&json!(5), &json!(2), &json!(429)));
        // derselbe Künstler nach dem Einschalten: eine neue Zahl, keine alte doppelt
        nehmen(KuenstlerAlben, &format!("{ADRESSE}0")).unwrap();
        assert_eq!(uebersicht((0, 0))["verlauf"][0]["kuenstler"], json!(2));
        assert!(!std::fs::read_to_string(&datei).unwrap().contains("Erfundene"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// So viele Anfragen kommen durch, bis das Budget sagt: später
    fn bis_schluss(s: &mut Stand, jetzt: u64, von: SpotifyVon) -> u32 {
        let mut n = 0;
        while n < 500 && s.frei(jetzt, von, 0) {
            s.buch.zaehlen(jetzt, KuenstlerAlben, von);
            n += 1;
        }
        n
    }

    #[test]
    fn hintergrund_hat_ein_budget() {
        let start = 1_798_000_000 / TAG * TAG;
        let mut s = Stand::default();
        assert_eq!(bis_schluss(&mut s, start, Vorrat), BUDGET_STUNDE);
        assert!(!s.frei(start, Abgleich, 0) && s.frei(start, Wunsch, 0), "wer tippt, wartet nie");
        assert!(!s.frei(start + STUNDE - 1, Vorrat, 0) && s.frei(start, Vorrat, 2 * STUNDE));
        // Ein ganzer Tag: Der Vorrat lässt etwas für den Abgleich übrig, zusammen nie mehr als das Budget
        let (mut vorrat, mut abgleich) = (BUDGET_STUNDE, 0);
        for h in 1..24 {
            vorrat += bis_schluss(&mut s, start + h * STUNDE, Vorrat);
            abgleich += if vorrat == BUDGET_VORRAT { bis_schluss(&mut s, start + h * STUNDE, Abgleich) } else { 0 };
        }
        assert_eq!((vorrat, vorrat + abgleich), (BUDGET_VORRAT, BUDGET_TAG));
        // Viele Suchen des Kindes ändern daran nichts
        let mut k = Stand::default();
        (0..300).for_each(|_| k.buch.zaehlen(start, Suche, Wunsch));
        assert_eq!(bis_schluss(&mut k, start, Vorrat), BUDGET_STUNDE);

        // Aus und wieder an: dasselbe Budget, auch wenn die Uhr zuerst nachgeht. Steht sie ganz falsch, wartet er
        let mut neu = Stand { buch: serde_json::from_slice(&serde_json::to_vec(&s.buch).unwrap()).unwrap(), ..Stand::default() };
        let jetzt = start + 23 * STUNDE;
        for uhr in [jetzt, jetzt - 5 * STUNDE, 0, 1_000 * TAG] {
            assert!(!neu.frei(uhr, Vorrat, 0) && !neu.frei(uhr, Abgleich, 0) && neu.frei(uhr, Wunsch, 0), "{uhr}");
        }
        neu.buch.zaehlen(0, Suche, Wunsch);
        assert!(!neu.frei(jetzt, Abgleich, 0), "eine falsche Uhr wirft nichts weg");
        assert!(neu.frei(jetzt + 2 * TAG, Vorrat, 0));
        // Die Uhr ging Tage vor und stimmt wieder: Das hält den Hintergrund nicht ewig auf
        let mut vor = Stand::default();
        bis_schluss(&mut vor, start + 400 * TAG, Vorrat);
        assert!(vor.frei(start, Vorrat, 0));
        // Sie springt im Betrieb vor: kein neues Budget
        let mut l = Stand { laufend: vec![(Instant::now(), Abgleich); BUDGET_TAG as usize], ..Stand::default() };
        assert!(!l.frei(start + 30 * TAG, Vorrat, 0));
        l.laufend.clear();
        assert!(l.frei(start + 30 * TAG, Vorrat, 0));
    }

    /// Die Eltern-App nennt die Grenze, die gerade gilt
    #[test]
    fn genannte_grenze_ist_die_geltende() {
        let grenze = |halb_bis: u64| {
            mit(|s| s.buch.halb_bis = halb_bis);
            let u = uebersicht((0, 0));
            (u["grenze"].as_u64().unwrap() as u32, u["grenze_bis"].as_u64().unwrap())
        };
        let jetzt = now_secs();
        assert_eq!(grenze(0), (BUDGET_TAG, 0));
        assert_eq!(grenze(jetzt + TAG), (BUDGET_TAG / 2, jetzt + TAG));
        assert_eq!(grenze(jetzt - 1), (BUDGET_TAG, 0));
        assert_eq!(grenze(jetzt + 30 * TAG), (BUDGET_TAG, 0), "die Uhr ging damals vor");
    }

    #[test]
    fn nach_einer_pause_langsam_anfangen() {
        let start = 1_798_000_000 / TAG * TAG;
        let mut s = Stand::default();
        s.buch.uebernehmen(start);
        // (auch nach dem Ausschalten, und auch wenn nur das Ende bekannt ist)
        let mut s = Stand { buch: serde_json::from_slice(&serde_json::to_vec(&s.buch).unwrap()).unwrap(), ..Stand::default() };
        assert_eq!((bis_schluss(&mut s, start, Vorrat), bis_schluss(&mut s, start, Abgleich)), (0, BUDGET_DANACH));
        assert_eq!(bis_schluss(&mut s, start + STUNDE - 1, Abgleich), 0);
        assert!(s.frei(start, Wunsch, 0));
        assert_eq!(bis_schluss(&mut s, start + 2 * STUNDE, Abgleich), BUDGET_STUNDE);
        // der Vorrat der Suche ruht sechs Stunden und fängt dann ebenso langsam an
        assert_eq!(bis_schluss(&mut s, start + VORRAT_RUHT - 1, Vorrat), 0);
        assert_eq!(bis_schluss(&mut s, start + VORRAT_RUHT, Vorrat), BUDGET_DANACH);
        assert_eq!(bis_schluss(&mut s, start + VORRAT_RUHT + 2 * STUNDE, Vorrat), BUDGET_STUNDE);
    }

    #[test]
    fn nach_aufgebrauchtem_kontingent_eine_woche_halb() {
        let start = 1_798_000_000 / TAG * TAG;
        let mut s = Stand { buch: Buch { halb_bis: start + HALB, ..Buch::default() }, ..Stand::default() };
        assert_eq!(bis_schluss(&mut s, start, Vorrat), BUDGET_STUNDE / 2);
        assert_eq!(bis_schluss(&mut s, start + HALB + 1, Vorrat), BUDGET_STUNDE);
        // (die Uhr ging damals vor)
        s.buch = Buch { halb_bis: start + 100 * TAG, ..Buch::default() };
        assert_eq!(bis_schluss(&mut s, start, Vorrat), BUDGET_STUNDE);
        gebremst(0, 60, None, SpotifyGrund::Keiner, None);
        assert_eq!(mit(|s| s.buch.halb_bis), 0, "nur zu schnell gefragt: volles Budget");
        gebremst(0, 60, None, SpotifyGrund::Kontingent, Some(SpotifyBereich::Suche));
        assert!(mit(|s| s.buch.halb_bis) > now_secs());
        assert_eq!(serde_json::from_str::<Buch>(r#"{"stunden":[],"pause":null}"#).unwrap().halb_bis, 0, "Datei älterer Versionen");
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

    #[test]
    fn die_zahlen_vom_vorigen_tag_einmal() {
        let tag = (UHR_AB / TAG + 1) * TAG;
        let mut b = Buch::default();
        b.zaehlen(tag + 10, SpotifyWas::Suche, SpotifyVon::Wunsch);
        b.zaehlen(tag + 2 * STUNDE, SpotifyWas::Suche, SpotifyVon::Wunsch);
        assert_eq!(b.gestern(tag + 3 * STUNDE), None, "der Tag läuft noch");
        b.zaehlen(tag + TAG + 5, SpotifyWas::KuenstlerAlben, SpotifyVon::Vorrat);
        assert_eq!(b.gestern(tag + TAG + 10), Some(vec![SpotifyAnfragen { was: SpotifyWas::Suche, von: SpotifyVon::Wunsch, n: 2 }]));
        assert_eq!(b.gestern(tag + TAG + 20), None, "nur einmal");
        assert_eq!(b.gestern(tag + 5 * TAG), None, "ein Tag ohne Anfragen");
        assert_eq!(Buch::default().gestern(1000), None, "die Uhr geht falsch");
    }

    #[test]
    fn der_gemeldete_tag_uebersteht_den_neustart() {
        let tag = (UHR_AB / TAG + 1) * TAG;
        let mut b = Buch::default();
        b.zaehlen(tag + 10, SpotifyWas::Suche, SpotifyVon::Wunsch);
        // eine Datei von vorher kennt das Feld nicht: Die Zahlen bleiben, und der vorige Tag wird noch gemeldet
        let mut alt = serde_json::to_value(&b).unwrap();
        assert!(alt.as_object_mut().unwrap().remove("tag_gemeldet").is_some());
        let mut b: Buch = serde_json::from_value(alt).unwrap();
        assert!(b.gestern(tag + TAG + 10).is_some());
        let mut b: Buch = serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        assert_eq!(b.gestern(tag + TAG + 20), None, "nach dem Neustart noch einmal gemeldet");
    }
}
