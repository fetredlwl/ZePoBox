//! Was kommt auf die Startseite und was verschwindet von ihr – unabhängig davon, auf welchem Weg.
//!
//! Die Box merkt sich, was in Bibliothek und Abos steht (`startseite-stand.json`, nur Prüfsummen, bleibt auf der Box),
//! und vergleicht beim Start, nach jedem Schreiben und nach jedem Neuladen. Wer schreibt, hält so lange ein `Schreibt`
//! mit seinem Auslöser; ändert sich etwas ohne, ist der Auslöser „unbekannt“. In die Diagnose kommen nur Zahlen und
//! feste Wörter. Geht hier etwas schief, steht es im Protokoll, sonst passiert nichts.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use super::ereignis::{Alter, Ausloeser, Ereignis, Quelle};
use crate::media::{CATEGORIES, Kid, MediaList};
use crate::spotify_sync::SyncSettings;

/// Mehr Änderungen auf einmal stehen als ein Ereignis mit Anzahl in der Diagnose
const EINZELN: usize = 8;
/// So viele Ereignisse am Tag, und noch einmal so viele für Ungeklärtes
const AM_TAG: u32 = 40;
/// So viele entfernte Einträge merkt sich die Box
const ENTFERNT: usize = 500;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Kurz {
    q: Quelle,
    r: u8,
    k: bool,
    /// So oft steht derselbe Eintrag da
    n: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Stand {
    version: String,
    /// Beginn der Aufzeichnung
    seit: u64,
    da: BTreeMap<String, Kurz>,
    entfernt: VecDeque<String>,
    /// Ältere Entfernte sind schon vergessen
    gekuerzt: bool,
}

#[derive(Debug, Clone)]
pub struct Orte {
    media: PathBuf,
    abos: PathBuf,
    stand: PathBuf,
}

impl Orte {
    pub fn neu(media: &Path, abos: &Path) -> Orte {
        Orte { media: media.into(), abos: abos.into(), stand: abos.with_file_name("startseite-stand.json") }
    }
}

impl From<&crate::config::Config> for Orte {
    fn from(c: &crate::config::Config) -> Orte {
        Orte::neu(&c.media_file(), &c.spotify.sync_file)
    }
}

/// Was nur dieser Programmstart weiß
#[derive(Default)]
struct Lauf {
    schreibt: u32,
    kopie: bool,
    nach_update: bool,
    /// Ließ sich der Stand nicht speichern, gilt dieser (sonst käme jede Änderung immer wieder)
    stand: Option<Stand>,
    tag: Option<(Instant, u32, u32)>,
    /// Bibliothek und Abos beim letzten Vergleich: Zeit und Größe der Dateien
    dateien: Option<Dateien>,
}

type Dateien = [Option<(SystemTime, u64)>; 2];

/// Je Box eine eigene Sperre: Nur wer dieselben Dateien vergleicht, wartet aufeinander
type Laeufe = Mutex<HashMap<PathBuf, Arc<Mutex<Lauf>>>>;

fn laeufe() -> MutexGuard<'static, HashMap<PathBuf, Arc<Mutex<Lauf>>>> {
    static L: OnceLock<Laeufe> = OnceLock::new();
    L.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

fn mit_lauf<T>(orte: &Orte, f: impl FnOnce(&mut Lauf) -> T) -> T {
    let lauf = laeufe().entry(orte.stand.clone()).or_default().clone();
    let mut l = lauf.lock().unwrap_or_else(PoisonError::into_inner);
    f(&mut l)
}

/// Solange es lebt, gehören Änderungen zu diesem Auslöser. Danach vergleicht die Box
pub struct Schreibt {
    orte: Orte,
    wer: Ausloeser,
}

impl Schreibt {
    pub fn neu(orte: impl Into<Orte>, wer: Ausloeser) -> Schreibt {
        let orte = orte.into();
        // (was vorher schon anders war, gehört nicht zu diesem Auslöser)
        pruefen(orte.clone());
        mit_lauf(&orte, |l| l.schreibt += 1);
        Schreibt { orte, wer }
    }
}

impl Drop for Schreibt {
    fn drop(&mut self) {
        mit_lauf(&self.orte, |lauf| {
            lauf.schreibt = lauf.schreibt.saturating_sub(1);
            vergleichen(&self.orte, lauf, self.wer);
        });
    }
}

/// Beim Start ist eine Sicherungskopie eingesprungen (`schaden::pruefen`, noch vor `beim_start`)
pub fn kopie_eingesprungen(orte: impl Into<Orte>) {
    mit_lauf(&orte.into(), |l| l.kopie = true);
}

pub fn beim_start(orte: impl Into<Orte>, version: &str) {
    let orte = orte.into();
    mit_lauf(&orte, |lauf| start(&orte, lauf, version));
}

fn start(orte: &Orte, lauf: &mut Lauf, version: &str) {
    let wer = if std::mem::take(&mut lauf.kopie) { Ausloeser::Kopie } else { Ausloeser::Unbekannt };
    let alt = lesen(&orte.stand);
    lauf.nach_update = alt.as_ref().is_some_and(|s| s.version != version);
    vergleichen(orte, lauf, wer);
    if let Some(mut s) = lauf.stand.clone().or_else(|| lesen(&orte.stand)).filter(|s| s.version != version) {
        s.version = version.into();
        speichern(&orte.stand, lauf, s);
    }
}

/// Nach dem Neuladen: Schreibt gerade niemand, muss alles sein wie zuletzt
pub fn pruefen(orte: impl Into<Orte>) {
    let orte = orte.into();
    mit_lauf(&orte, |lauf| {
        if lauf.schreibt == 0 {
            vergleichen(&orte, lauf, Ausloeser::Unbekannt);
        }
    });
}

fn lesen(datei: &Path) -> Option<Stand> {
    serde_json::from_slice(&std::fs::read(datei).ok()?).ok()
}

fn speichern(datei: &Path, lauf: &mut Lauf, s: Stand) {
    // (ohne auf die Karte zu warten: Geht die Datei verloren, beginnt nur die Aufzeichnung neu)
    let r = serde_json::to_vec(&s).map_err(std::io::Error::other).and_then(|b| std::fs::write(datei, b));
    lauf.stand = match r {
        Ok(()) => None,
        Err(e) => {
            log::warn!("Stand der Startseite nicht gemerkt: {e}");
            Some(s)
        }
    };
}

/// Was jetzt dasteht, und wann das Kind es geholt hat (None: nicht lesbar, dann gibt es nichts zu vergleichen)
fn jetzt(orte: &Orte) -> Option<(BTreeMap<String, Kurz>, HashMap<String, u64>)> {
    let media = MediaList::load(&orte.media).ok()?;
    let sync = SyncSettings::lesen(&orte.abos).ok()?;
    let (mut da, mut am) = (BTreeMap::<String, Kurz>::new(), HashMap::new());
    let mut dazu = |schluessel: &str, q: Quelle, rubrik: &str, kid: Option<&Kid>| {
        let s = format!("{:016x}", crate::episodes::fnv1a(schluessel));
        let r = CATEGORIES.iter().position(|c| *c == rubrik).map_or(0, |i| i as u8 + 1);
        if let Some(k) = kid {
            am.insert(s.clone(), k.at);
        }
        da.entry(s).and_modify(|x| x.n += 1).or_insert(Kurz { q, r, k: kid.is_some(), n: 1 });
    };
    for i in &media.items {
        dazu(&serde_json::to_string(&i.source).unwrap_or_default(), super::quelle_von(&i.source), &i.category, i.kid.as_ref());
    }
    for a in &sync.abos {
        dazu(&format!("abo:{}", a.id), Quelle::SpotifySonstiges, &a.category, a.kid.as_ref());
    }
    Some((da, am))
}

fn alter(at: u64, jetzt: u64) -> Alter {
    match jetzt.checked_sub(at).map(|s| s / 86_400) {
        _ if at == 0 => Alter::Unklar,
        None => Alter::Unklar,
        Some(0) => Alter::Heute,
        Some(1..=7) => Alter::Woche,
        Some(_) => Alter::Aelter,
    }
}

fn vergleichen(orte: &Orte, lauf: &mut Lauf, wer: Ausloeser) {
    // (unverändert seit dem letzten Mal: nichts zu lesen. So kostet ein Schreiben einen Vergleich, nicht drei)
    let dateien = [&orte.media, &orte.abos].map(|d| std::fs::metadata(d).ok().and_then(|m| Some((m.modified().ok()?, m.len()))));
    if lauf.dateien == Some(dateien) {
        return;
    }
    let Some((da, am)) = jetzt(orte) else { return };
    lauf.dateien = Some(dateien);
    let uhr = chrono::Utc::now().timestamp().max(0) as u64;
    let Some(mut s) = lauf.stand.clone().or_else(|| lesen(&orte.stand)) else {
        let kind = da.values().filter(|k| k.k).count() as u32;
        melden(lauf, wer, false, Ereignis::StartseiteViele { ausloeser: Ausloeser::ErsteAufnahme, dazu: da.len() as u32, entfernt: 0, vom_kind: kind, wieder_da: 0, nach_update: lauf.nach_update });
        return speichern(&orte.stand, lauf, Stand { seit: uhr, da, ..Stand::default() });
    };
    if da == s.da {
        return;
    }
    let zahl = |m: &BTreeMap<String, Kurz>, k: &String| m.get(k).map_or(0, |x| x.n);
    let neu: Vec<(&String, &Kurz)> = da.iter().filter(|(k, x)| x.n > zahl(&s.da, k)).collect();
    let weg: Vec<(&String, &Kurz)> = s.da.iter().filter(|(k, x)| x.n > zahl(&da, k)).collect();
    // (nein heißt: seit die Box mitschreibt nicht)
    let frueher = |k: &String| {
        let vor_beginn = am.get(k).is_some_and(|at| *at < s.seit);
        if s.entfernt.contains(k) { Some(true) } else if s.gekuerzt || vor_beginn { None } else { Some(false) }
    };
    let nach_update = lauf.nach_update;
    let mut out = Vec::new();
    if neu.len() + weg.len() > EINZELN {
        let wieder = neu.iter().filter(|(k, _)| frueher(k) == Some(true)).count() as u32;
        let vom_kind = neu.iter().filter(|(_, x)| x.k).count() as u32;
        out.push((wieder > 0, Ereignis::StartseiteViele { ausloeser: wer, dazu: neu.len() as u32, entfernt: weg.len() as u32, vom_kind, wieder_da: wieder, nach_update }));
    } else {
        for (ist_neu, (k, x)) in neu.iter().map(|x| (true, x)).chain(weg.iter().map(|x| (false, x))) {
            let schon_einmal = if ist_neu { frueher(k) } else { None };
            let alter = am.get(*k).map(|at| alter(*at, uhr));
            out.push((schon_einmal == Some(true), Ereignis::Startseite { ausloeser: wer, dazu: ist_neu, quelle: x.q, rubrik: x.r, vom_kind: x.k, alter, schon_einmal, nach_update }));
        }
    }
    let entfernt: Vec<String> = weg.iter().filter(|(k, _)| !da.contains_key(*k)).map(|(k, _)| (*k).clone()).collect();
    for (wieder, e) in out {
        melden(lauf, wer, wieder, e);
    }
    s.entfernt.retain(|k| !da.contains_key(k));
    s.entfernt.extend(entfernt);
    while s.entfernt.len() > ENTFERNT {
        s.entfernt.pop_front();
        s.gekuerzt = true;
    }
    s.da = da;
    speichern(&orte.stand, lauf, s);
}

fn melden(lauf: &mut Lauf, wer: Ausloeser, wieder: bool, e: Ereignis) {
    let tag = lauf.tag.get_or_insert((Instant::now(), 0, 0));
    if tag.0.elapsed() >= Duration::from_secs(86_400) {
        *tag = (Instant::now(), 0, 0);
    }
    // (viel Gewöhnliches darf das Ungeklärte nicht verdrängen)
    let n = if wer.ungeklaert(wieder) { &mut tag.2 } else { &mut tag.1 };
    *n += 1;
    if *n > AM_TAG {
        return;
    }
    #[cfg(test)]
    tests::GEMELDET.with(|g| g.borrow_mut().push(e.clone()));
    super::ereignis(e);
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::config::Config;

    thread_local!(pub static GEMELDET: std::cell::RefCell<Vec<Ereignis>> = const { std::cell::RefCell::new(Vec::new()) });

    pub fn gemeldet() -> Vec<Ereignis> {
        GEMELDET.with(|g| std::mem::take(&mut *g.borrow_mut()))
    }

    /// Wer zuletzt etwas geändert hat (vergisst alles davor)
    pub fn zuletzt() -> Option<Ausloeser> {
        gemeldet().pop().map(|e| match e {
            Ereignis::Startseite { ausloeser, .. } | Ereignis::StartseiteViele { ausloeser, .. } => ausloeser,
            e => panic!("{e:?}"),
        })
    }

    fn box_(name: &str) -> Config {
        let dir = std::env::temp_dir().join(format!("zepobox-startseite-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = Config { data_dir: dir.clone(), media_file: None, ..Config::default() };
        c.spotify.sync_file = dir.join("spotify-sync.json");
        c
    }

    fn setze(c: &Config, welche: &[u32], kid_at: u64) {
        let items: Vec<String> = welche
            .iter()
            .map(|n| format!(r#"{{"id":"i{n}","artist":"","title":"Erfunden {n}","category":"other","cover":"","source":{{"kind":"radio","stream":"https://radio.example/{n}"}},"kid":{{"at":{kid_at}}}}}"#))
            .collect();
        std::fs::write(c.media_file(), format!(r#"{{"items":[{}]}}"#, items.join(","))).unwrap();
    }

    /// Ein neuer Programmstart weiß nur, was in der Datei steht
    fn neustart(c: &Config, version: &str) {
        laeufe().remove(&Orte::from(c).stand);
        beim_start(c, version);
    }

    fn kurz(e: &[Ereignis]) -> Vec<(Ausloeser, bool, Option<bool>, bool)> {
        e.iter().map(|e| if let Ereignis::Startseite { ausloeser, dazu, schon_einmal, nach_update, .. } = e { (*ausloeser, *dazu, *schon_einmal, *nach_update) } else { panic!("{e:?}") }).collect()
    }

    #[test]
    fn jede_aenderung_hat_einen_ausloeser() {
        let c = box_("wege");
        let heute = chrono::Utc::now().timestamp() as u64;
        setze(&c, &[1], heute);
        neustart(&c, "a");
        assert!(matches!(gemeldet()[..], [Ereignis::StartseiteViele { ausloeser: Ausloeser::ErsteAufnahme, dazu: 1, vom_kind: 1, .. }]));
        // (erst jetzt geholt: Was älter ist als die Aufzeichnung, war vielleicht schon einmal da)
        let heute = chrono::Utc::now().timestamp() as u64;
        // nichts geändert: kein Ereignis, und die Datei bleibt unberührt
        let datei = Orte::from(&c).stand;
        let zeit = || std::fs::metadata(&datei).unwrap().modified().unwrap();
        let vorher = zeit();
        neustart(&c, "a");
        pruefen(&c);
        assert!(gemeldet().is_empty() && zeit() == vorher);
        // … und nach einem Update auch nicht
        neustart(&c, "b");
        assert!(gemeldet().is_empty());
        for wer in [Ausloeser::Display, Ausloeser::ElternApp, Ausloeser::Wunsch, Ausloeser::Abgleich, Ausloeser::Backup, Ausloeser::MupiboxImport, Ausloeser::Zuruecksetzen] {
            {
                let _s = Schreibt::neu(&c, wer);
                setze(&c, &[1, 2], heute);
                // (das Neuladen kommt der Reihe nach dazwischen)
                pruefen(&c);
            }
            assert_eq!(kurz(&gemeldet())[0].0, wer);
            let _s = Schreibt::neu(&c, wer);
            setze(&c, &[1], heute);
            drop(_s);
            assert_eq!(kurz(&gemeldet()), [(wer, false, None, true)]);
        }
        // zwischen zwei Starts von außen geändert, und derselbe Eintrag war schon einmal da
        setze(&c, &[1, 2, 3], heute);
        neustart(&c, "b");
        let mut k = kurz(&gemeldet());
        k.sort_by_key(|x| x.2);
        assert_eq!(k, [(Ausloeser::Unbekannt, true, Some(false), false), (Ausloeser::Unbekannt, true, Some(true), false)]);
        // von außen geändert, bevor jemand anders schreibt: gehört nicht zu dem
        setze(&c, &[1, 2, 3, 4], heute);
        drop(Schreibt::neu(&c, Ausloeser::ElternApp));
        let e = gemeldet();
        assert!(matches!(e[..], [Ereignis::Startseite { ausloeser: Ausloeser::Unbekannt, dazu: true, quelle: Quelle::Radio, rubrik: 3, vom_kind: true, alter: Some(Alter::Heute), .. }]), "{e:?}");
        // nur Nummern und feste Wörter, auch in der Datei steht nichts Lesbares
        let text = serde_json::to_string(&e).unwrap() + &std::fs::read_to_string(&datei).unwrap();
        assert!(!text.contains("Erfunden") && !text.contains("radio.example"), "{text}");
    }

    #[test]
    fn kopie_abos_und_grosse_importe() {
        let c = box_("kopie");
        setze(&c, &[1], 5);
        neustart(&c, "a");
        gemeldet();
        laeufe().remove(&Orte::from(&c).stand);
        kopie_eingesprungen(&c);
        setze(&c, &[2], 5);
        beim_start(&c, "a");
        let e = gemeldet();
        assert_eq!(e.len(), 2);
        assert!(e.iter().all(|e| matches!(e, Ereignis::Startseite { ausloeser: Ausloeser::Kopie, alter, .. } if *alter != Some(Alter::Heute))), "{e:?}");
        // ein Künstler-Abo
        std::fs::write(&c.spotify.sync_file, r#"{"abos":[{"id":"Erfunden1","name":"Bande","category":"music"}]}"#).unwrap();
        pruefen(&c);
        assert!(matches!(gemeldet()[..], [Ereignis::Startseite { ausloeser: Ausloeser::Unbekannt, dazu: true, rubrik: 2, vom_kind: false, alter: None, .. }]));
        // viel auf einmal: eine Zeile
        let s = Schreibt::neu(&c, Ausloeser::Backup);
        setze(&c, &(10..200).collect::<Vec<_>>(), 5);
        drop(s);
        assert!(matches!(gemeldet()[..], [Ereignis::StartseiteViele { ausloeser: Ausloeser::Backup, dazu: 190, entfernt: 1, .. }]));
        // unlesbar: kein Fehlalarm, und danach geht es weiter
        std::fs::write(c.media_file(), "{").unwrap();
        pruefen(&c);
        assert!(gemeldet().is_empty());
        // Obergrenze: Ungeklärtes hat seine eigene
        for n in 0..60 {
            let s = Schreibt::neu(&c, Ausloeser::Display);
            setze(&c, &(10..200 + n % 2).collect::<Vec<_>>(), 5);
            drop(s);
        }
        assert!(gemeldet().len() < 41);
        setze(&c, &(10..199).collect::<Vec<_>>(), 5);
        pruefen(&c);
        assert_eq!(kurz(&gemeldet())[0].0, Ausloeser::Unbekannt);
    }

    /// Abgebrochen geschrieben (Strom weg): eine neue erste Aufnahme, kein Fehlalarm
    #[test]
    fn kaputter_stand_beginnt_neu() {
        let c = box_("kaputt");
        setze(&c, &[1, 2], 5);
        neustart(&c, "a");
        gemeldet();
        std::fs::write(Orte::from(&c).stand, r#"{"version":"a","da":{"#).unwrap();
        neustart(&c, "a");
        assert_eq!(zuletzt(), Some(Ausloeser::ErsteAufnahme));
        neustart(&c, "a");
        assert_eq!(zuletzt(), None);
    }

    /// Zum Messen: cargo test --release vergleich_dauert -- --ignored --nocapture
    #[test]
    #[ignore = "misst nur"]
    fn vergleich_dauert() {
        let c = box_("dauer");
        setze(&c, &(0..300).collect::<Vec<_>>(), 5);
        neustart(&c, "a");
        for n in 0..5 {
            setze(&c, &(0..301 + n).collect::<Vec<_>>(), 5);
            let t = Instant::now();
            pruefen(&c);
            let voll = t.elapsed();
            let t = Instant::now();
            pruefen(&c);
            println!("300 Einträge: geändert {voll:?}, unverändert {:?}", t.elapsed());
        }
    }

    /// Lässt sich der Stand nicht speichern, läuft alles weiter und dieselbe Änderung kommt nicht immer wieder
    #[test]
    fn schreibfehler_stoert_nicht() {
        let c = box_("schreibfehler");
        setze(&c, &[1], 5);
        std::fs::create_dir_all(Orte::from(&c).stand).unwrap();
        neustart(&c, "a");
        gemeldet();
        setze(&c, &[1, 2], 5);
        pruefen(&c);
        pruefen(&c);
        assert_eq!(gemeldet().len(), 1);
    }
}
