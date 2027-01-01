//! Diagnose: Die Box schreibt mit, wo es hakt – ohne Namen, ohne Hörinhalte, ohne Uhrzeit.
//! Konzept und Regeln: docs/diagnose-konzept.md
//!
//! - **Flugschreiber:** Ereignisse aus festen Listen (`ereignis.rs`), Zeit = ms seit Programmstart
//! - **Zustand:** alle 10 s gemessen (Netz, Speicher, Strom, Ton), in Stufen
//! - **Leistung:** Höchst- und Tiefstwerte je Viertelstunde, nur mitgelesen (`leistung.rs`)
//! - **Befunde:** Regeln erkennen Fehlerbilder und vermuten die Ursache (`regeln.rs`)
//! - **Ablage:** eine Datei je Tag, 7 Tage (`datei.rs`); Eltern-App zeigt und lädt sie herunter
//! - **Senden:** verschlüsselt an die feste Empfangsstelle, wenn die Eltern es erlauben (`senden.rs`)
//!
//! Alle Aufrufe gehen über freie Funktionen (`ereignis`, `signal`, …). Vor `init` (Tests, Screenshots) tun sie
//! nichts.

pub mod anzeige;
pub mod auswerten;
pub mod datei;
pub mod ereignis;
pub mod geraet;
pub mod leistung;
pub mod muster;
pub mod regeln;
pub mod senden;
pub mod startseite;
pub mod zustand;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::player::{EngineKind, SpotifyState};
use crate::remote::Shared;
use datei::Ablage;
use ereignis::{
    AbsageGrund, AbsageWo, KindWeg,
    Ausgang, Befund, BefundZeile, DateiArt, Dienst, DienstFehlerArt, Ereignis, Geraet, Grund, Herkunft, Inhalt, Kopf, Muster, Quelle, SpotifyZ, Stillstand, UiArbeit, UiFaden, UiStelle, Vorher, Zaehler, Zeile, Zustand,
};
use regeln::{Beobachter, Ergebnis, Signal};

static D: OnceLock<Diagnose> = OnceLock::new();

/// So oft wird geschrieben (Befunde sofort)
const SCHREIBEN: Duration = Duration::from_secs(60);
/// Zustand höchstens so oft als eigene Zeile (außer bei wichtigen Änderungen)
const ZUSTAND_ZEILE: Duration = Duration::from_secs(300);
/// Stand des Geräts höchstens so oft als eigene Zeile
const GERAET_ZEILE: Duration = Duration::from_secs(600);
/// Gleiche Meldung von Soloist/mpv innerhalb dieser Zeit: nur zählen
const MELDUNG_WIEDERHOLT_MS: u64 = 60_000;
/// Wenig freier Arbeitsspeicher
const SPEICHER_KNAPP_MB: u32 = 50;

pub struct Diagnose {
    start: Instant,
    lauf: u32,
    ablage: Ablage,
    inner: Mutex<Inner>,
}

struct Inner {
    kopf: Kopf,
    beob: Beobachter,
    zustand: Zustand,
    zustand_geschrieben: Option<(Zustand, Instant)>,
    geraet: Option<(Geraet, Instant)>,
    puffer: Vec<Zeile>,
    sofort: bool,
    zaehler: Zaehler,
    letzter_befund: HashMap<Befund, u64>,
    meldungen: HashMap<(Herkunft, Muster, Option<String>), u64>,
    soloist_seit: Option<u64>,
    /// Letzte Messwerte für Flanken (Unterspannung, Drosselung, Speicher, OOM)
    vorher: Option<zustand::Messung>,
    leistung: leistung::Sammler,
}

/// Beim Programmstart: Ablage öffnen, Lauf zählen, Absturz-Haken setzen
pub fn init(config: &Config) {
    let ablage = Ablage::new(config.data_dir.join("diagnose"));
    let mut stand = ablage.stand();
    let vorher = if stand.lauf == 0 {
        Vorher::Erst
    } else if ablage.marke().exists() {
        Vorher::Unsauber
    } else {
        Vorher::Sauber
    };
    let stillstand = ablage.stillstand_holen(stand.lauf);
    stand.lauf += 1;
    ablage.stand_speichern(&stand);
    // (die Kennung des Hochfahrens bleibt in der Marke auf der Box; gesendet wird nur gleich oder nicht)
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    let hochgefahren = if vorher == Vorher::Unsauber { neu_hochgefahren(&std::fs::read_to_string(ablage.marke()).unwrap_or_default(), &boot) } else { None };
    let _ = std::fs::write(ablage.marke(), boot.trim());
    let (display, mupihat) = zustand::hardware();
    let kopf = Kopf {
        v: ereignis::FORMAT,
        version: ereignis::kopf_version(&crate::web::installed_version()),
        board: zustand::board(),
        display,
        mupihat,
        soloist_alter_tage: zustand::alter_tage(&config.spotify.soloist_path),
        poweruser: crate::entwickler::testet(config),
    };
    let d = Diagnose {
        start: Instant::now(),
        lauf: stand.lauf,
        ablage,
        inner: Mutex::new(Inner {
            kopf: kopf.clone(),
            beob: Beobachter::default(),
            zustand: Zustand::default(),
            zustand_geschrieben: None,
            geraet: None,
            puffer: vec![Zeile { lauf: stand.lauf, t: 0, inhalt: Inhalt::Kopf(kopf) }],
            sofort: false,
            zaehler: Zaehler::default(),
            letzter_befund: HashMap::new(),
            meldungen: HashMap::new(),
            soloist_seit: None,
            vorher: None,
            leistung: leistung::Sammler::default(),
        }),
    };
    if D.set(d).is_err() {
        return;
    }
    waechter();
    // (vor dem ersten Schreiben: es merkt den Bericht des letzten Tages vor)
    senden::erlaubnis_lesen(config);
    if let Some(was) = stillstand {
        ereignis(Ereignis::ImStillstandAus { was });
    }
    ereignis(Ereignis::AppStart { vorher, hochgefahren });
    // (der Tag von heute: beim ersten Schreiben)
    schreiben();
    let alt = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(loc) = info.location() {
            panik(loc.file(), loc.line());
        }
        alt(info);
    }));
}

/// Hat das System seit der Marke neu gestartet? (None: unbekannt, z. B. Marke aus einer älteren Version)
fn neu_hochgefahren(marke: &str, jetzt: &str) -> Option<bool> {
    let (marke, jetzt) = (marke.trim(), jetzt.trim());
    (!marke.is_empty() && !jetzt.is_empty()).then(|| marke != jetzt)
}

/// Letzter Herzschlag der Oberfläche (ms seit Start; 0 = noch keiner)
static HERZ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// So lange ohne Herzschlag gilt die Oberfläche als hängend
const UI_HAENGT_MS: u64 = 3_000;
/// Ab dann steht es sofort auf der Karte, nicht erst, wenn sie wieder lebt (vorher zieht oft jemand den Stecker)
const UI_STEHT_MS: u64 = 10_000;
/// Letztes Lebenszeichen des Kerns (ms seit Start; 0 = noch keines)
static KERN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const KERN_STEHT_MS: u64 = 15_000;
/// Die Box schaltet aus: Ab jetzt darf alles stehen bleiben
static ENDET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Aus der Schleife des Kerns, mindestens jede Sekunde: Er lebt
pub fn kern_lebt() {
    crate::gesund::kern_lebt();
    if let Some(d) = D.get() {
        KERN.store(d.t().max(1), std::sync::atomic::Ordering::Relaxed);
    }
}

/// Meldet einmal, wenn ein Lebenszeichen zu lange ausbleibt, und einmal, wenn es wieder da ist
#[derive(Default)]
struct Wache {
    steht_seit: Option<u64>,
}

#[derive(Debug, PartialEq)]
enum Neues {
    Steht,
    Lebt { ms: u64 },
}

impl Wache {
    /// `letzt`: letztes Lebenszeichen (0 = noch keines). `puenktlich`: Der Wächter selbst kam rechtzeitig dran. Sonst
    /// stand das ganze System, und die anderen Fäden hatten noch keine Gelegenheit, sich zu melden
    fn blick(&mut self, jetzt: u64, letzt: u64, grenze: u64, puenktlich: bool) -> Option<Neues> {
        match self.steht_seit {
            None if letzt > 0 && puenktlich && jetzt.saturating_sub(letzt) >= grenze => {
                self.steht_seit = Some(letzt);
                Some(Neues::Steht)
            }
            Some(seit) if letzt > seit => {
                self.steht_seit = None;
                Some(Neues::Lebt { ms: letzt - seit })
            }
            _ => None,
        }
    }
}

/// Steht gerade etwas (oder lebt es wieder)? Dann sofort auf die Karte, sonst wird nichts geschrieben
fn stillstand_pruefen(d: &Diagnose, (display, herz): (&mut Wache, u64), (kern, kern_letzt): (&mut Wache, u64), jetzt: u64, puenktlich: bool, spur: &Spur) {
    let kern_neu = kern.blick(jetzt, kern_letzt, KERN_STEHT_MS, puenktlich);
    let display_neu = display.blick(jetzt, herz, UI_STEHT_MS, puenktlich);
    match kern_neu {
        Some(Neues::Steht) => ereignis(Ereignis::KernSteht),
        Some(Neues::Lebt { ms }) => ereignis(Ereignis::KernHaengt { ms }),
        None => {}
    }
    if display_neu == Some(Neues::Steht) {
        ereignis(Ereignis::UiSteht { stelle: spur.stelle, faden: spur.faden() });
    }
    if kern_neu.is_some() || display_neu.is_some() {
        d.ablage.stillstand_merken(d.lauf, was_steht(display, kern));
        schreiben();
    }
}

fn was_steht(display: &Wache, kern: &Wache) -> Option<Stillstand> {
    match (display.steht_seit.is_some(), kern.steht_seit.is_some()) {
        (true, true) => Some(Stillstand::Beide),
        (true, false) => Some(Stillstand::Display),
        (false, true) => Some(Stillstand::Kern),
        (false, false) => None,
    }
}

/// Längste Arbeit der Oberfläche seit dem letzten Herzschlag, und die aus dem letzten Hänger
static ARBEIT: Mutex<Option<(UiArbeit, u64)>> = Mutex::new(None);
static BEIM_HAENGEN: Mutex<Option<(UiArbeit, u64)>> = Mutex::new(None);
/// Kürzere Arbeiten erklären keinen Hänger
const ARBEIT_MIN_MS: u64 = 100;

/// Die Oberfläche hat eine Meldung angezeigt: wie lange dauerte das?
pub fn ui_arbeit(art: UiArbeit, dauer: Duration) {
    let ms = dauer.as_millis() as u64;
    if ms >= ARBEIT_MIN_MS {
        let mut a = ARBEIT.lock().unwrap_or_else(|e| e.into_inner());
        if a.is_none_or(|(_, bisher)| ms > bisher) {
            *a = Some((art, ms));
        }
    }
}

/// Wo die Oberfläche gerade ist (`UiStelle` als Zahl, für den Wächter)
static STELLE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(UiStelle::Sonstiges as u8);

pub fn ui_stelle(s: UiStelle) {
    STELLE.store(s as u8, std::sync::atomic::Ordering::Relaxed);
}

fn stelle_jetzt() -> UiStelle {
    stelle_aus(STELLE.load(std::sync::atomic::Ordering::Relaxed))
}

fn stelle_aus(n: u8) -> UiStelle {
    [UiStelle::Meldung, UiStelle::Zeichnen, UiStelle::Ausgabe].into_iter().find(|s| *s as u8 == n).unwrap_or(UiStelle::Sonstiges)
}

/// Aus dem Slint-Timer: Die Oberfläche lebt
pub fn herzschlag() {
    crate::gesund::oberflaeche_lebt();
    ui_stelle(UiStelle::Sonstiges);
    if let Some(d) = D.get() {
        let arbeit = ARBEIT.lock().unwrap_or_else(|e| e.into_inner()).take();
        let t = d.t().max(1);
        let letzt = HERZ.load(std::sync::atomic::Ordering::Relaxed);
        if letzt > 0 && t.saturating_sub(letzt) > UI_HAENGT_MS {
            *BEIM_HAENGEN.lock().unwrap_or_else(|e| e.into_inner()) = arbeit;
        }
        // (erst danach: Der Wächter liest die Arbeit, sobald er den neuen Herzschlag sieht)
        HERZ.store(t, std::sync::atomic::Ordering::Release);
    }
}

/// Aus `/proc/…/stat` eines Fadens: was er gerade tut und wie oft er Seiten von der Karte nachladen musste
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn faden_stand(stat: &str) -> Option<(UiFaden, u64)> {
    // (davor steht der Name in Klammern, er darf Leerzeichen enthalten)
    let mut felder = stat.rsplit_once(')')?.1.split_whitespace();
    let tut = match felder.next()? {
        "R" => UiFaden::Rechnet,
        "D" => UiFaden::System,
        _ => UiFaden::Wartet,
    };
    Some((tut, felder.nth(8)?.parse().ok()?))
}

/// Der Faden der Oberfläche ist der erste des Programms: Seine Nummer ist die des Programms
#[cfg(target_os = "linux")]
fn ui_faden() -> Option<(UiFaden, u64)> {
    let pid = std::process::id();
    faden_stand(&std::fs::read_to_string(format!("/proc/self/task/{pid}/stat")).ok()?)
}

#[cfg(not(target_os = "linux"))]
fn ui_faden() -> Option<(UiFaden, u64)> {
    None
}

/// Was der Wächter sammelt, während die Oberfläche keinen Herzschlag schickt
#[derive(Default)]
struct Spur {
    stelle: Option<UiStelle>,
    /// Wie oft rechnete, wartete, hing der Faden im System?
    gesehen: [u32; 3],
    nachgeladen_vorher: Option<u64>,
    nachgeladen: Option<u64>,
    system_ms: u64,
}

impl Spur {
    /// Neuer Herzschlag: von vorn (der Zähler läuft von hier an)
    fn neu(faden: Option<(UiFaden, u64)>) -> Spur {
        Spur { nachgeladen_vorher: faden.map(|f| f.1), ..Spur::default() }
    }

    /// Ein Blick, solange sie hängt
    fn blick(&mut self, stelle: UiStelle, faden: Option<(UiFaden, u64)>) {
        self.stelle.get_or_insert(stelle);
        if let Some((tut, n)) = faden {
            self.gesehen[tut as usize] += 1;
            self.nachgeladen = self.nachgeladen_vorher.map(|v| n.saturating_sub(v));
        }
    }

    fn faden(&self) -> Option<UiFaden> {
        [UiFaden::Rechnet, UiFaden::Wartet, UiFaden::System].into_iter().filter(|f| self.gesehen[*f as usize] > 0).max_by_key(|f| self.gesehen[*f as usize])
    }

    fn ereignis(&self, ms: u64, arbeit: Option<(UiArbeit, u64)>) -> Ereignis {
        Ereignis::UiHaengt {
            ms,
            bei: arbeit.map(|a| a.0),
            bei_ms: arbeit.map(|a| a.1),
            stelle: self.stelle,
            faden: self.faden(),
            nachgeladen: self.nachgeladen,
            system_ms: (self.system_ms >= SYSTEM_STAND_MS).then_some(self.system_ms),
        }
    }
}

/// So oft sieht der Wächter nach
const WACHE: Duration = Duration::from_millis(500);
/// Erst ab dieser Verspätung des Wächters stand das System (kürzere sind normal)
const SYSTEM_STAND_MS: u64 = 1_000;

/// Eigener Faden (nicht tokio, nicht Slint): misst, wie lange die Oberfläche hing, und meldet es danach.
/// Dauert es länger, meldet er es sofort und schreibt selbst: Steht der Kern, täte es sonst vielleicht niemand
fn waechter() {
    let _ = std::thread::Builder::new().name("diagnose-ui".into()).spawn(|| {
        let mut haengt_seit: Option<u64> = None;
        let (mut spur, mut spur_ab) = (Spur::default(), 0);
        let (mut display, mut kern) = (Wache::default(), Wache::default());
        loop {
            let vor = Instant::now();
            std::thread::sleep(WACHE);
            let spaet = vor.elapsed().saturating_sub(WACHE).as_millis() as u64;
            let Some(d) = D.get() else { continue };
            // (erst die Lebenszeichen lesen, dann die Uhr)
            let kern_letzt = KERN.load(std::sync::atomic::Ordering::Relaxed);
            let letzt = HERZ.load(std::sync::atomic::Ordering::Acquire);
            let jetzt = d.t();
            let puenktlich = spaet < SYSTEM_STAND_MS && !ENDET.load(std::sync::atomic::Ordering::Relaxed);
            stillstand_pruefen(d, (&mut display, letzt), (&mut kern, kern_letzt), jetzt, puenktlich, &spur);
            if letzt == 0 {
                continue;
            }
            spur.system_ms = spur.system_ms.max(spaet);
            if haengt_seit.is_none() && letzt != spur_ab {
                (spur, spur_ab) = (Spur::neu(ui_faden()), letzt);
            }
            match haengt_seit {
                None if jetzt.saturating_sub(letzt) > UI_HAENGT_MS => {
                    haengt_seit = Some(letzt);
                    spur.blick(stelle_jetzt(), ui_faden());
                }
                Some(seit) if letzt == seit => spur.blick(stelle_jetzt(), ui_faden()),
                Some(seit) if letzt > seit => {
                    haengt_seit = None;
                    let arbeit = BEIM_HAENGEN.lock().unwrap_or_else(|e| e.into_inner()).take();
                    ereignis(spur.ereignis(letzt - seit, arbeit));
                }
                _ => {}
            }
        }
    });
}

/// Das Ergebnis eines Updates, falls seit `gesehen` ein neues dasteht; `lesen` ist [`geraet::update_ergebnis`].
/// Jeden Takt, schon den ersten: Beginnt gleich das nächste Update, ersetzt es das Programm und überschreibt beim eigenen
/// Ende die Datei. Geschrieben wird nur, wenn es etwas Neues gibt.
fn update_abholen(ablage: &datei::Ablage, gesehen: &mut u64, lesen: impl Fn(u64) -> Option<(u64, ereignis::UpdateErgebnis)>) -> Option<Ereignis> {
    let (zeit, ergebnis) = lesen(*gesehen)?;
    *gesehen = zeit;
    let mut stand = ablage.stand();
    stand.update = zeit;
    ablage.stand_speichern(&stand);
    Some(Ereignis::UpdateErgebnis { ergebnis })
}

#[cfg(test)]
mod update_tests {
    use super::ereignis::UpdateErgebnis;
    use super::*;

    /// Wie `geraet::update_ergebnis`: nur, was nach `seit` geschrieben wurde
    fn datei_von(zeit: u64) -> impl Fn(u64) -> Option<(u64, UpdateErgebnis)> {
        move |seit| (zeit > seit).then_some((zeit, UpdateErgebnis::Zurueck))
    }

    #[test]
    fn schon_beim_start_und_nach_einem_neustart_nicht_noch_einmal() {
        let dir = std::env::temp_dir().join(format!("zepobox-update-abholen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ablage = datei::Ablage::new(dir.clone());
        // Das nächste Update ersetzt das Programm womöglich gleich wieder: Schon der erste Takt holt das Ergebnis
        let mut gesehen = ablage.stand().update;
        assert!(update_abholen(&ablage, &mut gesehen, datei_von(100)).is_some(), "erster Takt");
        assert!((2..200).all(|_| update_abholen(&ablage, &mut gesehen, datei_von(100)).is_none()), "nur einmal");
        // Neustart des Programms: Gemerkt ist es auf der Karte
        let mut gesehen = ablage.stand().update;
        assert!((1..200).all(|_| update_abholen(&ablage, &mut gesehen, datei_von(100)).is_none()), "nicht doppelt");
        // Der zweite Rückweg überschreibt die Datei: wieder genau eines
        assert!(update_abholen(&ablage, &mut gesehen, datei_von(200)).is_some(), "das zweite");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Im Hintergrund: Regeln (jede Sekunde), Messen (alle 10 s), Schreiben (jede Minute), Senden
pub async fn laufen(config: Config, shared: Shared) {
    let Some(d) = D.get() else { return };
    tokio::spawn(senden::schleife(config.clone(), d.ablage.dir.clone()));
    let mut takt = tokio::time::interval(Duration::from_secs(1));
    let mut n: u64 = 0;
    let mut letztes_schreiben = Instant::now();
    let mut internet: Option<bool> = None;
    let mut update_gesehen = d.ablage.stand().update;
    loop {
        takt.tick().await;
        n += 1;
        d.mit(|i, t| {
            let z = i.zustand.clone();
            let r = i.beob.tick(t, &z);
            d.ergebnis(i, t, r);
        });
        if n % 10 == 1 {
            if n % 60 == 1 || internet == Some(false) {
                internet = Some(zustand::internet().await);
            }
            let m = zustand::messen().await;
            let snap = shared.read().map(|s| (s.ip.clone(), s.headphones.clone())).unwrap_or_default();
            d.mit(|i, t| d.messung(i, t, m, !snap.0.is_empty(), !snap.1.is_empty(), internet));
        }
        if n % 10 == 5 {
            // (je Programm alle 5 Minuten, zum ersten Mal nach einer halben Minute)
            let programme = if n % 300 == 35 { tokio::task::spawn_blocking(leistung::programme).await.ok() } else { None };
            if let Some(p) = leistung::messen() {
                d.mit(|i, t| {
                    if let Some(x) = programme {
                        i.leistung.programme(x);
                    }
                    let spielt = i.beob.wiedergabe().is_some();
                    if let Some(l) = i.leistung.dazu(&p, spielt) {
                        i.puffer.push(d.zeile(t, Inhalt::Leistung(l)));
                    }
                });
            }
        }
        if n == 30 {
            crate::system_update::melden();
        }
        if n % 60 == 30
            && let Some(g) = geraet::messen()
        {
            d.mit(|i, t| d.geraet(i, t, g));
        }
        if let Some(e) = update_abholen(&d.ablage, &mut update_gesehen, geraet::update_ergebnis) {
            ereignis(e);
        }
        let sofort = d.mit(|i, _| i.sofort).unwrap_or(false);
        if sofort || letztes_schreiben.elapsed() >= SCHREIBEN {
            letztes_schreiben = Instant::now();
            schreiben();
        }
    }
}

impl Diagnose {
    fn t(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn mit<R>(&self, f: impl FnOnce(&mut Inner, u64) -> R) -> Option<R> {
        let t = self.t();
        // (nach einer Panik mitten im Aufzeichnen weiter benutzen)
        let mut i = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Some(f(&mut i, t))
    }

    fn zeile(&self, t: u64, inhalt: Inhalt) -> Zeile {
        Zeile { lauf: self.lauf, t, inhalt }
    }

    /// Ereignis aufnehmen und an die Regeln geben
    fn aufnehmen(&self, i: &mut Inner, t: u64, e: Ereignis) {
        match &e {
            Ereignis::SoloistStart => i.soloist_seit = Some(t),
            Ereignis::SoloistEnde { .. } => i.soloist_seit = None,
            _ => {}
        }
        let z = i.zustand.clone();
        let r = i.beob.ereignis(t, &e, &z);
        i.puffer.push(self.zeile(t, Inhalt::Ereignis(e)));
        self.ergebnis(i, t, r);
    }

    fn ergebnis(&self, i: &mut Inner, t: u64, r: Ergebnis) {
        for e in r.ereignisse {
            self.aufnehmen(i, t, e);
        }
        for b in r.befunde {
            if i.letzter_befund.get(&b.b).is_some_and(|t0| t.saturating_sub(*t0) < regeln::WIEDERHOLT_MS) {
                i.zaehler.wiederholt += 1;
                continue;
            }
            i.letzter_befund.insert(b.b, t);
            log::warn!("Diagnose: {:?} (vermutlich {:?})", b.b, b.ursache);
            let zeile = BefundZeile { b: b.b, ursache: b.ursache, sicher: b.sicher, quelle: b.quelle, vorher_ab_t: b.vorher_ab_t, zustand: i.zustand.clone() };
            i.puffer.push(self.zeile(t, Inhalt::Befund(zeile)));
            i.sofort = true;
        }
    }

    /// Stand des Geräts: beim ersten Mal gleich, danach nur bei Änderung und nicht zu oft
    fn geraet(&self, i: &mut Inner, t: u64, g: Geraet) {
        if i.geraet.as_ref().is_some_and(|(alt, at)| *alt == g || at.elapsed() < GERAET_ZEILE) {
            return;
        }
        i.puffer.push(self.zeile(t, Inhalt::Geraet(g.clone())));
        let r = i.beob.geraet(t, &g);
        i.geraet = Some((g, Instant::now()));
        self.ergebnis(i, t, r);
    }

    /// Neue Messung: Zustand bilden, Flanken als Ereignisse
    fn messung(&self, i: &mut Inner, t: u64, m: zustand::Messung, wlan: bool, bluetooth: bool, internet: Option<bool>) {
        let alt = i.zustand.clone();
        let mut z = alt.clone();
        z.netz.wlan = wlan;
        z.netz.signal = if wlan { m.signal } else { None };
        z.netz.internet = internet;
        z.system.temp_c = m.temp_c;
        z.system.ram_frei_mb = m.ram_frei_mb;
        z.system.last10 = m.last10;
        z.system.unterspannung = m.strom.map(|s| s.0);
        z.system.unterspannung_seit_start = m.strom.map(|s| s.1);
        z.system.gedrosselt = m.strom.map(|s| s.2);
        z.ton.ausgang = if bluetooth { Ausgang::Bluetooth } else { Ausgang::Lautsprecher };
        z.ton.laeuft = if bluetooth { None } else { m.ton_laeuft };
        z.spotify.zustand = i.beob.spotify();
        z.spotify.laeuft_seit_s = i.soloist_seit.map(|s0| {
            let s = t.saturating_sub(s0) / 1000;
            [3600, 600, 60, 0].into_iter().find(|g| s >= *g).unwrap_or(0)
        });
        z.wiedergabe = i.beob.wiedergabe();

        let erst = i.vorher.is_none();
        let v = i.vorher.take().unwrap_or_default();
        let mut neu = Vec::new();
        if !erst && alt.netz.wlan != wlan {
            neu.push(if wlan { Ereignis::WlanDa { signal: z.netz.signal } } else { Ereignis::WlanWeg });
        }
        if alt.netz.internet.is_some() && alt.netz.internet != internet {
            neu.push(if internet == Some(true) { Ereignis::InternetDa } else { Ereignis::InternetWeg });
        }
        if m.strom.is_some_and(|s| s.0) && !v.strom.is_some_and(|s| s.0) {
            neu.push(Ereignis::Unterspannung);
        }
        if m.strom.is_some_and(|s| s.2) && !v.strom.is_some_and(|s| s.2) {
            neu.push(Ereignis::Drosselung);
        }
        if let Some(frei) = m.ram_frei_mb
            && frei <= SPEICHER_KNAPP_MB
            && !v.ram_frei_mb.is_some_and(|f| f <= SPEICHER_KNAPP_MB)
        {
            neu.push(Ereignis::SpeicherKnapp { frei_mb: frei });
        }
        if let (Some(jetzt), Some(vor)) = (m.oom_kills, v.oom_kills)
            && jetzt > vor
        {
            neu.push(Ereignis::OomKill { anzahl: jetzt - vor });
        }
        if !erst && alt.ton.ausgang != z.ton.ausgang {
            neu.push(Ereignis::Ausgang { ausgang: z.ton.ausgang });
        }
        i.vorher = Some(m);
        i.zustand = z.clone();
        i.beob.gemessen = true;
        for e in neu {
            self.aufnehmen(i, t, e);
        }
        // Zustand als Zeile: bei wichtigen Änderungen sofort, sonst höchstens alle 5 Minuten
        let wichtig = i.zustand_geschrieben.as_ref().is_none_or(|(w, _)| {
            w.netz.wlan != z.netz.wlan || w.netz.internet != z.netz.internet || w.system.unterspannung != z.system.unterspannung || w.ton.ausgang != z.ton.ausgang || w.spotify.zustand != z.spotify.zustand
        });
        let faellig = i.zustand_geschrieben.as_ref().is_none_or(|(w, at)| *w != z && at.elapsed() >= ZUSTAND_ZEILE);
        if wichtig || faellig {
            i.puffer.push(self.zeile(t, Inhalt::Zustand(z.clone())));
            i.zustand_geschrieben = Some((z, Instant::now()));
        }
    }
}

/// Nur einer schreibt. Eine eigene Sperre: Die Karte braucht manchmal Sekunden, und so lange soll niemand stillstehen,
/// der gerade ein Ereignis meldet (`Inner` ist nur für Augenblicke gesperrt)
static SCHREIBT: Mutex<()> = Mutex::new(());

/// Puffer in die Datei von heute schreiben (beim Tageswechsel vorher weiterschalten) und warten, bis er auf der Karte ist
pub fn schreiben() {
    let _nur_einer = SCHREIBT.lock().unwrap_or_else(|e| e.into_inner());
    puffer_schreiben();
}

/// (nur mit der Sperre `SCHREIBT`)
fn puffer_schreiben() {
    let Some(d) = D.get() else { return };
    let heute = chrono::Local::now().format("%Y-%m-%d").to_string();
    let neuer_tag = d.ablage.neuer_tag(&heute);
    let (zeilen, zaehler) = {
        let mut i = d.inner.lock().unwrap_or_else(|e| e.into_inner());
        let t = d.t();
        let mut zaehler = None;
        if neuer_tag {
            // Der alte Tag ist zu: Zähler dazu, dann (falls erlaubt) zum Senden
            zaehler = Some(d.zeile(t, Inhalt::Zaehler(std::mem::take(&mut i.zaehler))));
            let kopf = i.kopf.clone();
            i.puffer.insert(0, d.zeile(t, Inhalt::Kopf(kopf)));
            // (jeder Tag soll für sich lesbar sein)
            if let Some((g, _)) = i.geraet.clone() {
                i.puffer.insert(1, d.zeile(t, Inhalt::Geraet(g)));
            }
        }
        i.sofort = false;
        (std::mem::take(&mut i.puffer), zaehler)
    };
    if let Some(z) = zaehler {
        let _ = d.ablage.anhaengen_an(1, &[z]);
        senden::einreihen(&d.ablage, 1);
    }
    if zeilen.is_empty() {
        return;
    }
    match d.ablage.anhaengen(&zeilen) {
        Ok(0) => {}
        Ok(v) => {
            d.mit(|i, _| i.zaehler.verworfen += v);
        }
        Err(e) => log::debug!("Diagnose schreiben: {e}"),
    }
}

/// Was noch nicht auf der Karte steht, als Zeilen (zum Ansehen)
fn puffer_text(d: &Diagnose) -> String {
    d.mit(|i, _| i.puffer.iter().filter_map(|z| serde_json::to_string(z).ok()).map(|z| z + "\n").collect()).unwrap_or_default()
}

// (Tests, die Tausende Abläufe von Soloist durchspielen: Alle Tests teilen sich eine Tagesdatei, und war sie voll, fehlte
// `lockvoegel_kommen_nie_in_die_datei` manchmal ein Eintrag)
#[cfg(test)]
thread_local!(pub static NICHT_MITSCHREIBEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Ein Ereignis aufzeichnen
pub fn ereignis(e: Ereignis) {
    #[cfg(test)]
    if NICHT_MITSCHREIBEN.get() {
        return;
    }
    if let Some(d) = D.get() {
        d.mit(|i, t| d.aufnehmen(i, t, e));
    }
}

/// Am Display ging etwas nicht: wo und warum
pub fn absage(wo: AbsageWo, grund: AbsageGrund) {
    #[cfg(test)]
    ABSAGEN.with(|a| a.borrow_mut().push((wo, grund)));
    ereignis(Ereignis::Absage { wo, grund });
}

#[cfg(test)]
thread_local!(pub static ABSAGEN: std::cell::RefCell<Vec<(AbsageWo, AbsageGrund)>> = const { std::cell::RefCell::new(Vec::new()) });

/// Wie zuletzt am Display getippt wurde (`Ereignis::VomKind`)
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tipps {
    pub seite_ms: Option<u64>,
    pub tipp_ms: Option<u64>,
    pub zahl: u32,
    pub war_dunkel: bool,
}

/// Ein Eintrag kam als „vom Kind“ auf die Startseite
pub fn vom_kind(weg: KindWeg, quelle: Quelle, rubrik: &str, tipps: Option<Tipps>) {
    let rubrik = crate::media::CATEGORIES.iter().position(|c| *c == rubrik).map_or(0, |i| i as u8 + 1);
    let e = Ereignis::VomKind {
        weg,
        quelle,
        rubrik,
        seite_ms: tipps.and_then(|t| t.seite_ms),
        tipp_ms: tipps.and_then(|t| t.tipp_ms),
        tipps: tipps.map(|t| t.zahl),
        war_dunkel: tipps.map(|t| t.war_dunkel),
    };
    #[cfg(test)]
    VOM_KIND.with(|v| v.borrow_mut().push(e.clone()));
    ereignis(e);
}

#[cfg(test)]
thread_local!(pub static VOM_KIND: std::cell::RefCell<Vec<Ereignis>> = const { std::cell::RefCell::new(Vec::new()) });

/// Neue Einträge „vom Kind“ aus einem Backup (höchstens 20: Mehr sagt nichts Neues)
pub fn vom_kind_backup(vorher: &crate::media::MediaList, neu: &crate::media::MediaList) {
    let da = |i: &crate::media::MediaItem| vorher.items.iter().any(|v| v.kid.is_some() && v.source == i.source);
    for i in neu.items.iter().filter(|i| i.kid.is_some() && !da(i)).take(20) {
        vom_kind(KindWeg::Backup, quelle_von(&i.source), &i.category, None);
    }
}

/// Etwas nur zählen (steht einmal am Tag in der Datei)
pub fn zaehle(f: impl FnOnce(&mut Zaehler)) {
    if let Some(d) = D.get() {
        d.mit(|i, _| f(&mut i.zaehler));
    }
}

/// Angefordert, aber vor dem ersten Ton wieder angehalten: Dass nichts läuft, ist dann richtig
pub fn start_abgebrochen() {
    signal(Signal::StartAbgebrochen);
}

/// Ein angetipptes Lied wurde geprüft (`Some(true)`: das richtige kam) oder war nicht zu prüfen (`None`). Ein falsches
/// Lied ist ein eigener Befund und zählt hier nicht.
pub fn lied_geprueft(richtig: Option<bool>) {
    if let Some(d) = D.get() {
        d.mit(|i, _| lied_zaehlen(&mut i.zaehler, richtig));
    }
}

fn lied_zaehlen(z: &mut Zaehler, richtig: Option<bool>) {
    match richtig {
        Some(true) => z.lied_richtig += 1,
        Some(false) => {}
        None => z.lied_nicht_pruefbar += 1,
    }
}

#[cfg(test)]
mod lied_tests {
    use super::*;

    #[test]
    fn richtig_und_nicht_pruefbar_zaehlen_je_fuer_sich() {
        let mut z = Zaehler::default();
        assert!(!serde_json::to_string(&z).unwrap().contains("lied"), "ohne Tipp steht nichts da");
        for r in [Some(true), Some(true), None, Some(false)] {
            lied_zaehlen(&mut z, r);
        }
        assert_eq!((z.lied_richtig, z.lied_nicht_pruefbar), (2, 1));
    }
}

/// Eine Beobachtung für die Regeln (kommt nicht in die Datei)
pub fn signal(s: Signal) {
    if let Some(d) = D.get() {
        d.mit(|i, t| {
            let z = i.zustand.clone();
            let r = i.beob.signal(t, s, &z);
            d.ergebnis(i, t, r);
        });
    }
}

/// Antwort eines Dienstes im Internet: Ein Fehler wird vermerkt (nur welcher Dienst und welche Art), das Ergebnis geht
/// unverändert weiter
pub fn dienst<T>(d: Dienst, r: anyhow::Result<T>) -> anyhow::Result<T> {
    if let Err(e) = &r {
        match e.chain().find_map(|c| c.downcast_ref::<reqwest::Error>()) {
            Some(e) => dienst_netz(d, e),
            None => dienst_fehler(d, DienstFehlerArt::Antwort, None),
        }
    }
    r
}

pub fn dienst_netz(d: Dienst, e: &reqwest::Error) {
    let (was, status) = if let Some(s) = e.status() {
        (DienstFehlerArt::Status, Some(s.as_u16()))
    } else if e.is_timeout() {
        (DienstFehlerArt::Zeit, None)
    } else if e.is_decode() {
        (DienstFehlerArt::Antwort, None)
    } else {
        (DienstFehlerArt::KeinNetz, None)
    };
    dienst_fehler(d, was, status);
}

pub fn dienst_fehler(dienst: Dienst, was: DienstFehlerArt, status: Option<u16>) {
    ereignis(Ereignis::DienstFehler { dienst, was, status });
}

/// Programmfehler in der Eltern-App; derselbe höchstens einmal in der Stunde, zusammen höchstens 20 je Programmstart
/// (sonst füllte eine kaputte Seite die Datei)
pub fn seite_fehler(stelle: ereignis::Stelle, zeile: Option<u32>) {
    static GESEHEN: Mutex<Vec<(ereignis::Stelle, Option<u32>, Instant)>> = Mutex::new(Vec::new());
    {
        let mut g = GESEHEN.lock().unwrap_or_else(|e| e.into_inner());
        if g.len() >= 20 || g.iter().any(|(s, z, at)| *s == stelle && *z == zeile && at.elapsed() < Duration::from_secs(3600)) {
            return;
        }
        g.push((stelle, zeile, Instant::now()));
    }
    ereignis(Ereignis::SeiteFehler { stelle, zeile });
}

/// Wer oder was hat bedient (vermeidet falsche „unerwartet gestoppt“)
pub fn bedient(g: Grund) {
    signal(Signal::Bedient(g));
}

pub fn wiedergabe_status(laeuft: bool, quelle: Option<Quelle>) {
    signal(Signal::Status { laeuft, quelle });
}

pub fn spotify_zustand(s: &SpotifyState) {
    let z = match s {
        SpotifyState::Off => SpotifyZ::Aus,
        SpotifyState::NoKey => SpotifyZ::KeinSchluessel,
        SpotifyState::Starting | SpotifyState::OhneInternet => SpotifyZ::Startet,
        SpotifyState::NotPaired => SpotifyZ::NichtGekoppelt,
        SpotifyState::Ready => SpotifyZ::Bereit,
        SpotifyState::Broken(_) => SpotifyZ::Defekt,
    };
    signal(Signal::SpotifyZustand(z));
}

/// Meldung von Soloist oder mpv (freier Text): als Muster oder Abdruck, nie im Wortlaut
pub fn meldung(von: Herkunft, text: &str) {
    #[cfg(test)]
    if NICHT_MITSCHREIBEN.get() {
        return;
    }
    if von == Herkunft::Soloist && !muster::wichtig(text) {
        return;
    }
    let m = muster::erkennen(text);
    let abdruck = (m == Muster::Unbekannt).then(|| muster::abdruck(text)).filter(|a| !a.is_empty());
    let Some(d) = D.get() else { return };
    d.mit(|i, t| {
        let key = (von, m, abdruck.clone());
        if i.meldungen.get(&key).is_some_and(|t0| t.saturating_sub(*t0) < MELDUNG_WIEDERHOLT_MS) {
            i.zaehler.meldungen_wiederholt += 1;
            return;
        }
        i.meldungen.insert(key, t);
        d.aufnehmen(i, t, Ereignis::Meldung { von, muster: m, abdruck });
    });
}

/// Ein Abspieler meldet einen Fehler (Text nur zum Einordnen)
pub fn wiedergabe_fehler(kind: EngineKind, quelle: Option<Quelle>, text: &str) {
    let von = if kind == EngineKind::Spotify { Herkunft::SoloistWs } else { Herkunft::Mpv };
    let m = muster::erkennen(text);
    if m == Muster::Unbekannt {
        meldung(von, text);
    }
    if let Some(quelle) = quelle {
        ereignis(Ereignis::WiedergabeFehler { quelle, muster: m });
    }
}

/// Eine Datei der Box ließ sich nicht schreiben
pub fn sd_fehler(path: &Path) {
    ereignis(Ereignis::SdFehler { datei: datei_art(path) });
}

/// Ab dieser Dauer gilt ein Schreiben als langsam
const LANGSAM: Duration = Duration::from_millis(500);
const LANGSAM_JE_STUNDE: usize = 3;

/// Nach jedem Schreiben: Langsames steht im Protokoll, wenige davon auch in der Diagnose
pub fn geschrieben(path: &Path, dauer: Duration) {
    if dauer < LANGSAM {
        return;
    }
    let datei = datei_art(path);
    log::warn!("Die Karte brauchte {} ms ({datei:?})", dauer.as_millis());
    static GEMELDET: Mutex<Vec<Instant>> = Mutex::new(Vec::new());
    if noch_melden(&mut GEMELDET.lock().unwrap_or_else(|e| e.into_inner()), Instant::now()) {
        ereignis(Ereignis::LangsamGeschrieben { datei, ms: dauer.as_millis() as u64 });
    }
}

fn noch_melden(gemeldet: &mut Vec<Instant>, jetzt: Instant) -> bool {
    gemeldet.retain(|t| jetzt.saturating_duration_since(*t) < Duration::from_secs(3600));
    let ja = gemeldet.len() < LANGSAM_JE_STUNDE;
    if ja {
        gemeldet.push(jetzt);
    }
    ja
}

fn datei_art(path: &Path) -> DateiArt {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    match name.as_str() {
        "state.json" => DateiArt::Zustand,
        "settings.json" | "name.txt" | "setup.json" => DateiArt::Einstellungen,
        "media.json" => DateiArt::Medienliste,
        "history.json" => DateiArt::Verlauf,
        "playtime.json" | "playtime-state.json" => DateiArt::Spielzeit,
        "auth.json" => DateiArt::Anmeldung,
        _ => DateiArt::Sonstige,
    }
}

/// Sauber beenden (Ausschalten, Neustart, neuer Name, Update): kein „unsauber“ beim nächsten Start
pub fn beenden(grund: Grund) {
    let Some(d) = D.get() else { return };
    ENDET.store(true, std::sync::atomic::Ordering::Relaxed);
    ereignis(Ereignis::AppEnde { grund });
    {
        let mut i = d.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(l) = i.leistung.abschliessen() {
            let t = d.t();
            i.puffer.push(d.zeile(t, Inhalt::Leistung(l)));
        }
        let z = std::mem::take(&mut i.zaehler);
        if z != Zaehler::default() {
            let t = d.t();
            i.puffer.push(d.zeile(t, Inhalt::Zaehler(z)));
        }
    }
    schreiben();
    let _ = std::fs::remove_file(d.ablage.marke());
}

/// Panik (aus dem Haken): sofort und ohne auf andere zu warten auf die Karte
fn panik(file: &str, line: u32) {
    let Some(d) = D.get() else { return };
    let e = Ereignis::Panik { datei: ereignis::panik_datei(file), zeile: line };
    match d.inner.try_lock() {
        Ok(mut i) => {
            let t = d.t();
            d.aufnehmen(&mut i, t, e);
            i.sofort = true;
            drop(i);
            // (schreibt gerade jemand, vielleicht dieser Thread selbst: nicht warten, der Puffer geht dann direkt hinaus)
            match SCHREIBT.try_lock() {
                Ok(_nur_einer) => puffer_schreiben(),
                Err(_) => {
                    let zeilen = d.mit(|i, _| std::mem::take(&mut i.puffer)).unwrap_or_default();
                    let _ = d.ablage.anhaengen(&zeilen);
                }
            }
        }
        Err(_) => {
            let _ = d.ablage.anhaengen(&[d.zeile(d.t(), Inhalt::Ereignis(e))]);
        }
    }
}

/// Für die Eltern-App
pub fn uebersicht(config: &Config) -> serde_json::Value {
    let Some(d) = D.get() else { return anzeige::uebersicht(None, &[], config, None) };
    let zustand = d.mit(|i, _| i.zustand.clone()).unwrap_or_default();
    // (nur lesen: Die Seite soll nicht auf die Karte warten)
    let mut tage: Vec<String> = (0..datei::TAGE).map(|n| d.ablage.lesen(n)).collect();
    tage[0].push_str(&puffer_text(d));
    anzeige::uebersicht(Some(&zustand), &tage, config, senden::zuletzt(&d.ablage.dir))
}

/// Alle Tage als eine Datei (Herunterladen in der Eltern-App)
pub fn datei_text() -> String {
    let Some(d) = D.get() else { return String::new() };
    d.ablage.alles() + &puffer_text(d)
}

/// Mindestabstand zwischen zwei Meldungen „Problem jetzt senden“ (gegen doppeltes Tippen)
const MELDEN_ABSTAND: Duration = Duration::from_secs(120);
static ZULETZT_GEMELDET: Mutex<Option<Instant>> = Mutex::new(None);

/// Eltern melden ein akutes Problem: vermerken und die Diagnose von gestern und heute einmal sofort senden
/// (auch wenn das automatische Senden aus ist; die Eltern lösen es ausdrücklich aus)
pub async fn problem_melden(bereich: ereignis::Bereich) -> Result<(), &'static str> {
    let Some(d) = D.get() else { return Err("Die Diagnose läuft nicht.") };
    {
        let mut zuletzt = ZULETZT_GEMELDET.lock().unwrap_or_else(|e| e.into_inner());
        if zuletzt.is_some_and(|z| z.elapsed() < MELDEN_ABSTAND) {
            return Err("Gerade eben gesendet. Bitte zwei Minuten warten.");
        }
        *zuletzt = Some(Instant::now());
    }
    ereignis(Ereignis::ProblemGemeldet { bereich });
    let text = tokio::task::spawn_blocking(|| {
        schreiben();
        D.get().map(|d| d.ablage.lesen(1) + &d.ablage.lesen(0)).unwrap_or_default()
    })
    .await
    .unwrap_or_default();
    let r = senden::sofort(&d.ablage.dir, text).await;
    if r.is_err() {
        // (nichts gesendet: gleich nochmal versuchen dürfen)
        *ZULETZT_GEMELDET.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    r
}

/// Eltern haben „Fehlerberichte senden“ geändert (aus: vorgemerkte Berichte sofort löschen)
pub fn senden_einstellen(an: bool) {
    match (an, D.get()) {
        (true, _) => senden::einschalten(),
        (false, Some(d)) => senden::ausschalten(&d.ablage.dir),
        (false, None) => {}
    }
}

/// Die Art eines Eintrags der Medienliste (nur die Art, nicht der Inhalt)
pub fn quelle_von(source: &crate::media::Source) -> Quelle {
    match source {
        crate::media::Source::Spotify { uri } => {
            if uri.starts_with("spotify:album:") {
                Quelle::SpotifyAlbum
            } else if uri.starts_with("spotify:playlist:") {
                Quelle::SpotifyPlaylist
            } else if uri.starts_with("spotify:track:") {
                Quelle::SpotifyTitel
            } else {
                Quelle::SpotifySonstiges
            }
        }
        crate::media::Source::Podcast { .. } => Quelle::Podcast,
        crate::media::Source::Ard { .. } => Quelle::Ard,
        crate::media::Source::Radio { .. } => Quelle::Radio,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neu_hochgefahren_nur_bei_anderer_kennung() {
        assert_eq!(neu_hochgefahren("aaaa-1", "aaaa-1\n"), Some(false));
        assert_eq!(neu_hochgefahren("aaaa-1", "bbbb-2\n"), Some(true));
        assert_eq!(neu_hochgefahren("", "bbbb-2"), None, "Marke aus einer älteren Version");
        assert_eq!(neu_hochgefahren("aaaa-1", ""), None);
    }

    #[test]
    fn haenger_sagt_wo_und_warum() {
        // Zustand und nachgeladene Seiten stehen hinter dem Namen, auch wenn er Klammern und Leerzeichen hat
        let stat = |tut: &str, seiten: u32| format!("812 (zepo) box) {tut} 1 812 812 0 -1 4194560 5210 0 {seiten} 0 950 210 0 0 20 0");
        assert_eq!(faden_stand(&stat("D", 37)), Some((UiFaden::System, 37)));
        assert_eq!(faden_stand(&stat("R", 0)), Some((UiFaden::Rechnet, 0)));
        assert_eq!(faden_stand(&stat("S", 1)), Some((UiFaden::Wartet, 1)));
        assert_eq!(faden_stand("812 (zepobox) R 1"), None);

        let mut spur = Spur::neu(Some((UiFaden::Wartet, 30)));
        spur.blick(UiStelle::Ausgabe, Some((UiFaden::System, 34)));
        spur.blick(UiStelle::Sonstiges, Some((UiFaden::Rechnet, 36)));
        spur.blick(UiStelle::Sonstiges, Some((UiFaden::System, 37)));
        spur.system_ms = 300;
        let e = spur.ereignis(9_100, None);
        // (die erste Stelle zählt; 300 ms Verspätung sind normal)
        assert_eq!(serde_json::to_string(&e).unwrap(), r#"{"e":"UI_HAENGT","ms":9100,"stelle":"ausgabe","faden":"system","nachgeladen":7}"#);
        spur.system_ms = 8_000;
        assert!(serde_json::to_string(&spur.ereignis(9_100, Some((UiArbeit::Cover, 400)))).unwrap().contains(r#""system_ms":8000"#));
        // Am PC gibt es die Werte nicht
        let mut leer = Spur::neu(None);
        leer.blick(UiStelle::Zeichnen, None);
        assert_eq!(serde_json::to_string(&leer.ereignis(4_000, None)).unwrap(), r#"{"e":"UI_HAENGT","ms":4000,"stelle":"zeichnen"}"#);
        #[cfg(target_os = "linux")]
        assert!(ui_faden().is_some());
    }

    #[test]
    fn wache_meldet_sofort_und_nur_einmal() {
        let mut w = Wache::default();
        assert_eq!(w.blick(60_000, 0, 10_000, true), None, "noch nie gemeldet: startet noch");
        assert_eq!(w.blick(69_500, 60_000, 10_000, true), None);
        assert_eq!(w.blick(75_000, 60_000, 10_000, false), None, "das ganze System stand: erst den anderen Zeit geben");
        assert_eq!(w.blick(75_500, 60_000, 10_000, true), Some(Neues::Steht), "sofort, nicht erst danach");
        assert_eq!(was_steht(&w, &Wache::default()), Some(Stillstand::Display));
        assert_eq!(was_steht(&Wache::default(), &w), Some(Stillstand::Kern));
        assert_eq!(w.blick(90_000, 60_000, 10_000, true), None, "nur einmal");
        assert_eq!(w.blick(91_000, 90_700, 10_000, true), Some(Neues::Lebt { ms: 30_700 }));
        assert_eq!(was_steht(&w, &w), None);
        assert_eq!(w.blick(200_000, 199_600, 10_000, true), None, "im Normalbetrieb nichts");
    }

    #[test]
    fn stelle_der_oberflaeche() {
        for s in [UiStelle::Meldung, UiStelle::Zeichnen, UiStelle::Ausgabe, UiStelle::Sonstiges] {
            // (ohne `STELLE`: Die Display-Tests laufen gleichzeitig und schreiben dort hinein)
            assert_eq!(stelle_aus(s as u8), s);
        }
    }

    /// Lockvögel: erfundene Namen, Titel, WLAN, Adressen und Kennungen gehen durch alle Text-Eingänge der Diagnose.
    /// Nichts davon darf in der Diagnose-Datei (= das, was gesendet würde) wieder auftauchen.
    #[test]
    fn vom_kind_aus_backup() {
        use crate::media::{Kid, MediaItem, MediaList};
        let eintrag = |n: usize, kid: bool| MediaItem {
            id: format!("i{n}"),
            artist: String::new(),
            title: format!("Erfunden {n}"),
            category: "music".into(),
            cover: String::new(),
            source: crate::media::Source::Radio { stream: format!("https://radio.example/{n}") },
            sync: String::new(),
            kid: kid.then(Kid::default),
            options: Default::default(),
        };
        let liste = |items| MediaList { items, ..Default::default() };
        let vorher = liste(vec![eintrag(0, true)]);
        vom_kind_backup(&vorher, &liste(vec![eintrag(0, true), eintrag(1, false), eintrag(2, true)]));
        let holen = || VOM_KIND.with(|v| std::mem::take(&mut *v.borrow_mut()));
        let e = holen();
        assert!(matches!(e[..], [Ereignis::VomKind { weg: KindWeg::Backup, quelle: Quelle::Radio, rubrik: 2, tipps: None, .. }]), "{e:?}");
        vom_kind_backup(&vorher, &liste((1..60).map(|n| eintrag(n, true)).collect()));
        assert_eq!(holen().len(), 20);
    }

    #[test]
    fn lockvoegel_kommen_nie_in_die_datei() {
        let dir = std::env::temp_dir().join(format!("zepobox-diag-lockvogel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = Config { data_dir: dir.clone(), simulate: false, ..Config::default() };
        // Die Box war über Nacht aus: Beim Einschalten ist noch die Datei eines früheren Tages die von „heute“
        // (hier, weil `init` je Programm nur einmal geht)
        let ablage = Ablage::new(dir.join("diagnose"));
        ablage.stand_speichern(&datei::Stand { lauf: 1, datum: "2020-01-01".into(), update: 0 });
        std::fs::write(ablage.tag(0), "{\"lauf\":1,\"t\":5,\"art\":\"ereignis\",\"e\":\"SOLOIST_START\"}\n").unwrap();
        // (und sie ging aus, während das Display stand)
        ablage.stillstand_merken(1, Some(Stillstand::Display));
        init(&config);
        assert!(ablage.lesen(0).contains(r#""e":"IM_STILLSTAND_AUS","was":"display""#), "{}", ablage.lesen(0));
        let vorgemerkt: Vec<String> = std::fs::read_dir(dir.join("diagnose/ausgang")).into_iter().flatten().flatten().filter_map(|d| std::fs::read_to_string(d.path()).ok()).collect();
        assert_eq!(vorgemerkt.len(), 1, "der Bericht des letzten Tages wird beim Einschalten vorgemerkt");
        assert!(vorgemerkt[0].contains("SOLOIST_START"));

        let lockvoegel = [
            "Wolkenschloss",                                     // Name der Box
            "Ottilie",                                           // Name eines Kindes
            "Gartenhaus-Funk",                                   // WLAN-Name
            "Zauberwald",                                        // Hörspiel-Titel
            "kinderwelt",                                        // Teil einer Podcast-Adresse
            "podcast.beispiel.org",                              // Server
            "4aawyAB9vmqN3uQ7FjRGTy",                            // Spotify-Kennung
            "192.168.178.57",                                    // IP-Adresse
            "ottilie@beispiel.de",                               // E-Mail
            "/home/ottilie",                                     // Pfad mit Name
        ];
        meldung(Herkunft::Soloist, "ERROR playback failed for Zauberwald by Ottilie on Wolkenschloss");
        meldung(Herkunft::Soloist, "WARN could not connect to spotify:album:4aawyAB9vmqN3uQ7FjRGTy from 192.168.178.57");
        meldung(Herkunft::SoloistWs, "Error: user ottilie@beispiel.de not allowed on Gartenhaus-Funk");
        meldung(Herkunft::Mpv, "Failed to open https://podcast.beispiel.org/kinderwelt/feed.xml (Zauberwald)");
        wiedergabe_fehler(EngineKind::Mpv, Some(Quelle::Podcast), "spielt nicht: https://podcast.beispiel.org/kinderwelt/folge-1.mp3");
        wiedergabe_fehler(EngineKind::Spotify, Some(Quelle::SpotifyAlbum), "Ottilie hat Wolkenschloss gesperrt");
        sd_fehler(Path::new("/home/ottilie/Wolkenschloss/state.json"));
        sd_fehler(Path::new("/home/ottilie/Zauberwald.json"));
        spotify_zustand(&SpotifyState::Broken("Soloist nicht geladen: Wolkenschloss".into()));
        ereignis(Ereignis::WiedergabeAngefordert { quelle: Quelle::Podcast });
        wiedergabe_status(true, Some(Quelle::Podcast));
        wiedergabe_status(false, Some(Quelle::Podcast));
        // Stillstand: sofort auf der Karte, nicht erst mit dem nächsten Schreiben; vorher wird nichts geschrieben
        let d = D.get().unwrap();
        let (mut display, mut kern, spur) = (Wache::default(), Wache::default(), Spur::default());
        let mut blick = |jetzt, herz, kern_letzt| stillstand_pruefen(d, (&mut display, herz), (&mut kern, kern_letzt), jetzt, true, &spur);
        schreiben();
        ereignis(Ereignis::SoloistStart);
        let vorher = d.ablage.lesen(0);
        blick(9_000, 1, 8_000);
        assert_eq!(d.ablage.lesen(0), vorher, "im Normalbetrieb kein Schreibzugriff");
        blick(10_001, 1, 9_500);
        assert!(d.ablage.lesen(0).contains("UI_STEHT") && !d.ablage.lesen(0).contains("KERN_STEHT"));
        blick(24_500, 1, 9_500);
        assert!(d.ablage.lesen(0).contains("KERN_STEHT") && d.ablage.lesen(0).contains("KERN_HAENGT"), "Ereignis und Befund");
        assert_eq!(d.ablage.stillstand_holen(d.lauf), Some(Stillstand::Beide), "das sieht der nächste Start");
        blick(30_000, 29_800, 29_900);
        assert!(d.ablage.lesen(0).contains(r#""e":"KERN_HAENGT","ms":20400"#));
        assert_eq!(d.ablage.stillstand_holen(d.lauf), None, "lebt wieder");
        beenden(Grund::System);

        let text = datei_text();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.contains("\"MELDUNG\""), "die Meldungen müssen ankommen (sonst prüft der Test nichts)");
        assert!(text.contains("SD_FEHLER"));
        let klein = text.to_lowercase();
        for l in lockvoegel {
            assert!(!klein.contains(&l.to_lowercase()), "Lockvogel {l:?} steht in der Diagnose-Datei:\n{text}");
        }
        // Jede Zeile hält die strenge Prüfung der Auswertung aus
        for zeile in text.lines().filter(|z| !z.is_empty()) {
            assert!(auswerten::pruefen(zeile).is_some(), "Zeile nicht im Format: {zeile}");
        }
    }
}

#[cfg(test)]
mod langsam_tests {
    use super::*;

    #[test]
    fn hoechstens_drei_je_stunde() {
        let (mut g, t) = (Vec::new(), Instant::now());
        assert_eq!((0..5).filter(|_| noch_melden(&mut g, t)).count(), 3);
        assert!(noch_melden(&mut g, t + Duration::from_secs(3600)));
    }
}
