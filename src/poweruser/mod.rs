//! Poweruser-Modus: Die Box testet sich selbst (nur im Testpaket, nur mit Freigabe des Entwicklers).
//! Konzept: docs/poweruser-konzept.md
//!
//! - `finger.rs`      tippt am Display wie ein Kind: echte Berührungen an echten Stellen, kein Abkürzen
//! - `eltern.rs`      bedient gleichzeitig die Eltern-App über dieselben Adressen wie ein Handy
//! - `pruefungen.rs`  die Tests
//! - hier             wann getestet wird, Wiederholen, Ergebnis in die Diagnose
//!
//! Die Box hat dabei erfundene Daten (packaging/poweruser.sh hat die der Familie weggeschlossen). Nie angefasst
//! werden WLAN, Bluetooth-Kopplung, Passwort, Spotify-Anmeldung, Home Assistant, Lampe und das Ausschalten.

pub mod eltern;
pub mod finger;
pub mod hoeren;
pub mod messung;
pub mod pruefungen;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

use crate::AppWindow;
use crate::auth::Auth;
use crate::config::{Config, ParentSettings};
use crate::diagnose::{self, ereignis::Ereignis, ereignis::Test, ereignis::TestErgebnis};
use crate::remote::Shared;
use crate::state::write_atomic;
use finger::Finger;
use pruefungen::{ALLE, Aus, Pruefer};

/// Lauter wird es im Test nie, und nie lauter als die Höchstlautstärke der Familie (Rückmeldung 24.12.2026: Der Test
/// war der Familie zu laut)
const LAUT_MAX: u8 = 20;
const LAUT_START: u8 = 12;
/// Zwischen zwei Runden
const ABSTAND: Duration = Duration::from_secs(4 * 3600);
/// Nach dem Einschalten: erst soll alles hochgefahren sein
const ANLAUF: Duration = Duration::from_secs(10 * 60);
/// Fasst ein Mensch die Box an, wartet der Test so lange
const MENSCH: Duration = Duration::from_secs(10 * 60);
/// Kein Test dauert länger
const HOECHSTENS: Duration = Duration::from_secs(8 * 60);
/// … außer denen, die oft auf Stille oder einen Titelsprung warten
const HOECHSTENS_LANG: Duration = Duration::from_secs(20 * 60);

static STEUER: OnceLock<Arc<Steuer>> = OnceLock::new();

pub fn steuer() -> Option<Arc<Steuer>> {
    STEUER.get().cloned()
}

/// Das System beendet das Programm (neues Testpaket, Ausschalten): Der laufende Test ist nicht schuld
#[cfg(unix)]
pub fn beenden() {
    if let Some(s) = steuer() {
        let mut stand = s.stand_laden();
        stand.laeuft = None;
        s.stand_speichern(&stand);
    }
}

/// Was über einen Neustart hinweg bleibt
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Stand {
    runde: u32,
    /// Dieser Test lief, als das Programm endete
    laeuft: Option<Test>,
    /// Nach dem Neustart muss dieser Eintrag ab hier (ms) weiterspielen
    neustart: Option<(String, u64)>,
}

/// Auftrag von außen (tools/poweruser.ps1)
#[derive(Debug, Clone, PartialEq)]
pub enum Auftrag {
    Runde,
    Test(Test),
}

/// Letztes Ergebnis je Test (nur feste Wörter und Zahlen)
#[derive(Debug, Clone, Serialize)]
pub struct Zeile {
    pub test: Test,
    pub ergebnis: TestErgebnis,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zeile: Option<u32>,
    pub ms: u64,
}

pub struct Steuer {
    config: Config,
    shared: Shared,
    pub finger: Finger,
    auftrag: Mutex<Option<Auftrag>>,
    wecker: Notify,
    stopp: AtomicBool,
    runde: AtomicU32,
    laeuft: Mutex<Option<Test>>,
    ergebnisse: Mutex<Vec<Zeile>>,
    /// Von Stunde bis Stunde wird von selbst getestet. Ab Werk rund um die Uhr (Entscheidung 23.12.2026); per Befehl
    /// `stunden` enger, bis zum nächsten Neustart
    von: AtomicU32,
    bis: AtomicU32,
    /// Größe des Programms in der Mitte der Runde (KB)
    speicher_mitte: Mutex<Option<u64>>,
}

/// Bibliothek und Spotify-Listen liegen im Testordner, auch wenn config.toml sie woanders hat: Nur der Datenordner ist
/// weggeschlossen, anderswo träfe der Test die echten Dateien der Familie
pub fn nur_testordner(config: &mut Config) {
    config.media_file = None;
    config.spotify.search_file = config.data_dir.join("spotify-suche.json");
    config.spotify.konto_file = config.data_dir.join("spotify-konto.json");
    config.spotify.sync_file = config.data_dir.join("spotify-sync.json");
}

/// Testdaten einrichten: eine fertig eingerichtete Box mit leerer Bibliothek. Nur im Ordner, den poweruser.sh dafür
/// angelegt hat (`entwickler::testet` hat das geprüft), und nur einmal.
pub fn vorbereiten(config: &Config) -> anyhow::Result<()> {
    let fertig = config.data_dir.join("poweruser-bereit");
    if fertig.exists() {
        return Ok(());
    }
    let vorher = config.data_dir.join("settings-vorher.json");
    let alt: ParentSettings = std::fs::read_to_string(&vorher).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let ab_werk = ParentSettings::from_config(&Config::default());
    // (nur was die Bauart der Box betrifft: Lampe und Taster. Falsch gesetzt, änderten sie die Boot-Einstellungen)
    let mut s = ParentSettings {
        led: alt.led,
        button_hold: alt.button_hold,
        diagnose_senden: true,
        diagnose_gefragt: true,
        volume_max: LAUT_MAX.min(alt.volume_max),
        volume_start: LAUT_START.min(alt.volume_max),
        volume_fixed_start: true,
        idle_off_minutes: 0,
        display_off_minutes: 3,
        bt_auto: false,
        ..ab_werk
    };
    // (die Lupe ist ab Werk aus; getestet werden soll sie trotzdem)
    s.search.display = true;
    crate::setup::Setup { done: true, step: crate::setup::Step::Done }.save(config);
    write_atomic(&config.name_file(), b"ZePoBox Test")?;
    write_atomic(&config.parent_settings_file(), &serde_json::to_vec_pretty(&s.clamped())?)?;
    write_atomic(&config.media_file(), br#"{"items":[]}"#)?;
    let _ = std::fs::remove_file(vorher);
    write_atomic(&fertig, b"")?;
    Ok(())
}

pub async fn laufen(config: Config, fenster: slint::Weak<AppWindow>, auth: Auth, shared: Shared) {
    let s = Arc::new(Steuer {
        finger: Finger::new(fenster),
        shared,
        auftrag: Mutex::new(None),
        wecker: Notify::new(),
        stopp: AtomicBool::new(false),
        runde: AtomicU32::new(0),
        laeuft: Mutex::new(None),
        ergebnisse: Mutex::new(Vec::new()),
        von: AtomicU32::new(0),
        bis: AtomicU32::new(24),
        speicher_mitte: Mutex::new(None),
        config,
    });
    let _ = STEUER.set(s.clone());
    log::info!("Poweruser-Modus: Die Box testet sich selbst");
    let mut stand = s.stand_laden();
    s.runde.store(stand.runde, Ordering::Relaxed);
    if let Some(test) = stand.laeuft.take() {
        s.melden(test, TestErgebnis::Abgebrochen, None, 0);
    }
    let neustart = stand.neustart.take();
    s.stand_speichern(&stand);
    let anlauf = if s.config.simulate { Duration::from_secs(3) } else { ANLAUF };
    // (kam der Neustart aus einer Runde, hat die nächste Zeit)
    let mut naechste = Instant::now() + if neustart.is_some() { ABSTAND } else { anlauf };
    // (nur nach dem eigenen Neustart am Ende einer Runde. Hat ein Mensch die Box eingeschaltet, will er hören: Dann
    // prüft der Test nichts, Rückmeldung 24.12.2026)
    if neustart.is_some() {
        // (der gewollte Neustart am Ende einer Runde: gleich nachsehen)
        tokio::time::sleep(Duration::from_secs(if s.config.simulate { 3 } else { 60 })).await;
        let mut saat = [0u8; 4];
        let _ = getrandom::fill(&mut saat);
        let p = s.pruefer(&auth, u32::from_le_bytes(saat));
        p.eltern.anmelden().await;
        if !s.finger.mensch_vor(MENSCH) && crate::entwickler::testet(&s.config) && s.durchfuehren(&p, Test::Neustart, neustart).await != TestErgebnis::Abgebrochen {
            p.aufraeumen().await;
        }
        p.eltern.abmelden().await;
        *s.laeuft.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    let mut fehlschlaege = 0u32;
    loop {
        let warten = naechste.saturating_duration_since(Instant::now()).min(Duration::from_secs(60));
        let _ = tokio::time::timeout(warten.max(Duration::from_secs(1)), s.wecker.notified()).await;
        let auftrag = s.auftrag.lock().unwrap_or_else(|e| e.into_inner()).take();
        if auftrag.is_none() && (Instant::now() < naechste || !s.tageszeit() || nur_auf_befehl(&s.config.data_dir) || !darf_anfangen(&s.finger, &s.snap())) {
            continue;
        }
        // (die Freigabe kann inzwischen abgelaufen sein; der Zeitgeber bringt die Box dann zurück)
        if !crate::entwickler::testet(&s.config) {
            continue;
        }
        s.stopp.store(false, Ordering::Relaxed);
        let mut saat = [0u8; 4];
        let _ = getrandom::fill(&mut saat);
        let p = s.pruefer(&auth, u32::from_le_bytes(saat));
        if !p.eltern.anmelden().await {
            log::warn!("Poweruser: Die Eltern-App antwortet nicht");
            fehlschlaege += 1;
            if fehlschlaege == 1 {
                s.melden(Test::SeitenLesen, TestErgebnis::Fehler, Some(line!()), 0);
            }
            naechste = Instant::now() + Duration::from_secs(300);
            continue;
        }
        fehlschlaege = 0;
        match auftrag {
            Some(Auftrag::Test(t)) => {
                p.inhalte_holen().await;
                if s.durchfuehren(&p, t, None).await != TestErgebnis::Abgebrochen {
                    p.aufraeumen().await;
                }
            }
            _ => {
                s.runde(&p).await;
                naechste = Instant::now() + ABSTAND;
            }
        }
        p.eltern.abmelden().await;
        *s.laeuft.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Ab hier sind alle Seiten einmal offen gewesen und alle Abspieler gelaufen: Was danach noch wächst, wächst weiter
const MITTE: Test = Test::Stopp;
/// So viel darf das Programm in der halben Runde dazunehmen (Bilder im Speicher)
const WACHSTUM_KB: u64 = 40 * 1024;

fn programm_kb() -> Option<u64> {
    std::fs::read_to_string("/proc/self/status").ok()?.lines().find_map(|l| l.strip_prefix("VmRSS:")?.split_whitespace().next()?.parse().ok())
}

/// Fehlt ein Wert (Runde nicht ganz gelaufen, kein Linux), ist nichts geprüft: dann auch kein „ok“
fn speicher_urteil(mitte: Option<u64>, ende: Option<u64>) -> TestErgebnis {
    match (mitte, ende) {
        (Some(m), Some(e)) if e > m + WACHSTUM_KB => TestErgebnis::Fehler,
        (Some(_), Some(_)) => TestErgebnis::Ok,
        _ => TestErgebnis::Uebersprungen,
    }
}

/// Darf der Test jetzt anfangen? Nicht, wenn ein Mensch die Box gerade bedient hat, und nicht, solange etwas spielt:
/// Außerhalb des Tests hat das ein Mensch gestartet (Rückmeldung 24.12.2026: Der Test platzte in ein Hörspiel)
fn darf_anfangen(finger: &Finger, jetzt: &crate::remote::Snapshot) -> bool {
    !finger.mensch_vor(MENSCH) && !matches!(jetzt.state.as_str(), "playing" | "loading" | "paused")
}

impl Steuer {
    fn snap(&self) -> crate::remote::Snapshot {
        self.shared.read().map(|s| s.clone()).unwrap_or_default()
    }

    fn pruefer(&self, auth: &Auth, saat: u32) -> Pruefer {
        Pruefer::new(self.config.clone(), self.shared.clone(), self.finger.clone(), eltern::Eltern::new(self.config.web.port, auth.clone()), saat)
    }

    fn stand_datei(&self) -> PathBuf {
        self.config.data_dir.join("poweruser-stand.json")
    }

    fn stand_laden(&self) -> Stand {
        std::fs::read_to_string(self.stand_datei()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn stand_speichern(&self, s: &Stand) {
        let _ = write_atomic(&self.stand_datei(), &serde_json::to_vec(s).unwrap_or_default());
    }

    fn tageszeit(&self) -> bool {
        use chrono::Timelike;
        let h = chrono::Local::now().hour();
        self.config.simulate || (self.von.load(Ordering::Relaxed)..self.bis.load(Ordering::Relaxed)).contains(&h)
    }

    fn melden(&self, test: Test, ergebnis: TestErgebnis, zeile: Option<u32>, ms: u64) {
        log::info!("Poweruser: {test:?} {ergebnis:?}{}", zeile.map(|z| format!(" (Zeile {z})")).unwrap_or_default());
        diagnose::ereignis(Ereignis::Test { test, ergebnis, zeile, ms });
        let mut e = self.ergebnisse.lock().unwrap_or_else(|e| e.into_inner());
        e.retain(|z| z.test != test);
        e.push(Zeile { test, ergebnis, zeile, ms });
    }

    /// Ein Test, bei einem Fehler ein zweites Mal: So ist „immer kaputt“ von „manchmal“ zu unterscheiden
    async fn durchfuehren(&self, p: &Pruefer, test: Test, neustart: Option<(String, u64)>) -> TestErgebnis {
        *self.laeuft.lock().unwrap_or_else(|e| e.into_inner()) = Some(test);
        let mut stand = self.stand_laden();
        stand.laeuft = Some(test);
        self.stand_speichern(&stand);
        diagnose::ereignis(Ereignis::TestStart { test });
        let t0 = Instant::now();
        let mut erste: Option<u32> = None;
        let mut ergebnis = TestErgebnis::Fehler;
        for versuch in 1..=2 {
            p.grundstellung().await;
            let lauf = async {
                match &neustart {
                    n if test == Test::NachHochfahren => p.nach_hochfahren(n.is_some()).await,
                    Some((id, stelle)) => p.nach_neustart(id, *stelle).await,
                    None => p.pruefen(test).await,
                }
            };
            let hoechstens = match test {
                Test::Aufwachen | Test::Vorspulen | Test::TitelListe | Test::TitelLang => HOECHSTENS_LANG,
                _ => HOECHSTENS,
            };
            let Some(r) = bis_mensch_kommt(&self.finger, tokio::time::timeout(hoechstens, lauf)).await else {
                // Ein Mensch hat die Box angefasst: Er hat Vorrang. Der Test hört sofort auf und räumt nichts mehr weg
                // (sonst hielte er an, was das Kind gerade gewählt hat)
                log::info!("Poweruser: {test:?} abgebrochen, ein Mensch bedient die Box");
                // (nur Zahlen und der eigene Eintrag: An dem, was der Mensch wählt, ändert es nichts)
                if test == Test::TitelLang {
                    p.lang_unterbrochen().await;
                }
                self.stopp.store(true, Ordering::Relaxed);
                ergebnis = TestErgebnis::Abgebrochen;
                break;
            };
            if r.is_err() && test == Test::TitelLang {
                p.lang_unterbrochen().await;
            }
            let r = r.unwrap_or(Err(Aus::Fehler(0)));
            match r {
                Ok(()) => {
                    ergebnis = if versuch == 1 { TestErgebnis::Ok } else { TestErgebnis::Wackelig };
                    break;
                }
                Err(Aus::GehtNicht) => {
                    // (nach einem Fehler nicht mehr prüfbar, z. B. Internet weg: Der Fehler zählt trotzdem als wackelig)
                    ergebnis = if versuch == 1 { TestErgebnis::Uebersprungen } else { TestErgebnis::Wackelig };
                    break;
                }
                Err(Aus::Fehler(zeile)) => {
                    erste.get_or_insert(zeile);
                    // (prüft nach einem Fehler schon selbst weiter und dauert lange: kein zweiter Versuch)
                    if test == Test::TitelLang {
                        break;
                    }
                }
            }
        }
        if ergebnis == TestErgebnis::Abgebrochen {
            // Was der Test spielt, hört auf, außer der Mensch hat gerade selbst etwas gewählt
            let seit = self.finger.uhr();
            tokio::time::sleep(Duration::from_secs(2)).await;
            if !self.finger.waehlt_seit(seit.saturating_sub(10_000)) {
                p.eltern.steuern("stop", None, None).await;
            }
        }
        self.melden(test, ergebnis, erste, t0.elapsed().as_millis() as u64);
        stand.laeuft = None;
        self.stand_speichern(&stand);
        ergebnis
    }

    async fn runde(&self, p: &Pruefer) {
        let mut stand = self.stand_laden();
        stand.runde += 1;
        self.stand_speichern(&stand);
        self.runde.store(stand.runde, Ordering::Relaxed);
        p.inhalte_holen().await;
        let mut zahl = [0u32; 4];
        // (am PC lässt sich die Runde aufteilen: tests/e2e/runde.sh)
        let nur = std::env::var("ZEPOBOX_NUR").ok().filter(|_| self.config.simulate);
        for test in ALLE {
            let name = serde_json::to_value(test).unwrap_or_default();
            if nur.as_ref().is_some_and(|n| !n.split(',').any(|n| name == n)) {
                continue;
            }
            if test == MITTE {
                *self.speicher_mitte.lock().unwrap_or_else(|e| e.into_inner()) = programm_kb();
            }
            if self.stopp.load(Ordering::Relaxed) {
                break;
            }
            // Ein Mensch an der Box hat Vorrang: Die Runde endet, die nächste kommt später
            if self.finger.mensch_vor(MENSCH) {
                log::info!("Poweruser: Runde endet, ein Mensch bedient die Box");
                self.stopp.store(true, Ordering::Relaxed);
                break;
            }
            let r = if test == Test::Speicher { self.speicher() } else { self.durchfuehren(p, test, None).await };
            match r {
                TestErgebnis::Ok => zahl[0] += 1,
                TestErgebnis::Fehler | TestErgebnis::Abgebrochen => zahl[1] += 1,
                TestErgebnis::Wackelig => zahl[2] += 1,
                TestErgebnis::Uebersprungen => zahl[3] += 1,
            }
        }
        // (nicht, wenn ein Mensch übernommen hat: Dann bliebe nichts, was er gewählt hat)
        if !self.finger.mensch_vor(MENSCH) {
            p.grundstellung().await;
        }
        let [ok, fehler, wackelig, uebersprungen] = zahl;
        log::info!("Poweruser: Runde {} fertig: {ok} ok, {fehler} Fehler, {wackelig} wackelig, {uebersprungen} übersprungen", stand.runde);
        diagnose::ereignis(Ereignis::TestRunde { runde: stand.runde, ok, fehler, wackelig, uebersprungen, saat: p.saat });
        diagnose::schreiben();
        // Zum Schluss mitten im Hören neu starten: Die Box muss an derselben Stelle weiterwissen
        if !self.stopp.load(Ordering::Relaxed)
            && !self.config.simulate
            && let Some(merken) = p.vor_neustart().await
        {
            let mut stand = self.stand_laden();
            stand.neustart = Some(merken);
            self.stand_speichern(&stand);
            // (jedes zweite Mal fährt die ganze Box neu hoch: Kommt auch dann gleich Ton?)
            let ganz = stand.runde.is_multiple_of(2) && !self.finger.mensch_vor(MENSCH);
            p.eltern.steuern(if ganz { "reboot" } else { "restart_app" }, None, None).await;
            tokio::time::sleep(Duration::from_secs(60)).await;
        } else {
            p.aufraeumen().await;
        }
    }

    /// Wächst das Programm in der zweiten Hälfte der Runde? (Am Ende jeder Runde startet es neu: Ein Vergleich mit der
    /// Runde davor käme nie zustande)
    fn speicher(&self) -> TestErgebnis {
        let mitte = self.speicher_mitte.lock().unwrap_or_else(|e| e.into_inner()).take();
        let r = speicher_urteil(mitte, programm_kb());
        self.melden(Test::Speicher, r, (r == TestErgebnis::Fehler).then_some(line!()), 0);
        r
    }

    // ---------- Von außen (src/web/poweruser.rs) ----------

    pub fn beauftragen(&self, a: Auftrag) {
        // (gleich merken, nicht erst beim Ausführen: Läuft gerade eine Runde, endet sie nach ihrem Test ohne Neustart)
        wunsch_merken(&self.config.data_dir, &a);
        if matches!(a, Auftrag::Test(_)) {
            self.anhalten();
        }
        *self.auftrag.lock().unwrap_or_else(|e| e.into_inner()) = Some(a);
        self.wecker.notify_one();
    }

    pub fn anhalten(&self) {
        self.stopp.store(true, Ordering::Relaxed);
    }

    pub fn stunden(&self, von: u32, bis: u32) {
        wunsch_merken(&self.config.data_dir, &Auftrag::Runde);
        self.von.store(von.min(24), Ordering::Relaxed);
        self.bis.store(bis.min(24), Ordering::Relaxed);
    }

    pub fn uebersicht(&self) -> serde_json::Value {
        serde_json::json!({
            "runde": self.runde.load(Ordering::Relaxed),
            "laeuft": *self.laeuft.lock().unwrap_or_else(|e| e.into_inner()),
            "mensch": self.finger.mensch_vor(MENSCH),
            "nur_auf_befehl": nur_auf_befehl(&self.config.data_dir),
            "von": self.von.load(Ordering::Relaxed),
            "bis": self.bis.load(Ordering::Relaxed),
            "ergebnisse": *self.ergebnisse.lock().unwrap_or_else(|e| e.into_inner()),
        })
    }
}

/// Liegt diese Datei im Testordner, beginnt keine Runde von selbst
const NUR_BEFEHL: &str = "poweruser-nur-befehl";

/// Ein einzelner Test auf Befehl heißt: danach keine Runde von selbst, auch nicht nach einem Neustart. Eine ganze Runde
/// auf Befehl (oder `stunden`) stellt das wieder um.
fn wunsch_merken(datenordner: &std::path::Path, a: &Auftrag) {
    let datei = datenordner.join(NUR_BEFEHL);
    let r = match a {
        Auftrag::Test(_) => write_atomic(&datei, b""),
        Auftrag::Runde => std::fs::remove_file(&datei).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
    };
    if let Err(e) = r {
        log::warn!("Poweruser: Wunsch nicht gemerkt: {e}");
    }
}

/// Wartet der Test nur noch auf Befehle?
fn nur_auf_befehl(datenordner: &std::path::Path) -> bool {
    datenordner.join(NUR_BEFEHL).exists()
}

/// Läuft `lauf` zu Ende, ohne dass ein Mensch die Box anfasst? None: Ein Mensch kam, `lauf` ist abgebrochen
async fn bis_mensch_kommt<T>(finger: &Finger, lauf: impl std::future::Future<Output = T>) -> Option<T> {
    let seit = finger.uhr();
    let mensch = async {
        while !finger.mensch_seit(seit) {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    tokio::select! {
        r = lauf => Some(r),
        () = mensch => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wer nur einen Test will, bekommt nach dem Einschalten keine Runde hinterher, auch nicht nach einem Neustart
    #[test]
    fn ein_einzelner_test_bleibt_allein() {
        let dir = std::env::temp_dir().join(format!("zepobox-nur-befehl-{}", crate::auth::random_token()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!nur_auf_befehl(&dir), "ab Werk testet die Box von selbst");
        wunsch_merken(&dir, &Auftrag::Test(Test::SeitenLesen));
        assert!(nur_auf_befehl(&dir));
        // eine ganze Runde auf Befehl: wieder wie ab Werk
        wunsch_merken(&dir, &Auftrag::Runde);
        assert!(!nur_auf_befehl(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn speicher_vergleicht_mitte_und_ende_der_runde() {
        let mitte = Some(90_000);
        assert_eq!(speicher_urteil(mitte, Some(95_000)), TestErgebnis::Ok);
        assert_eq!(speicher_urteil(mitte, Some(90_000 + WACHSTUM_KB + 1)), TestErgebnis::Fehler);
        assert_eq!(speicher_urteil(None, Some(95_000)), TestErgebnis::Uebersprungen);
        assert_eq!(speicher_urteil(mitte, None), TestErgebnis::Uebersprungen);
        let stelle = |t: Test| pruefungen::ALLE.iter().position(|x| *x == t);
        assert!(stelle(MITTE) < stelle(Test::Speicher) && stelle(Test::SpotifySpielt) < stelle(MITTE));
    }

    #[test]
    fn testdaten_ohne_die_der_familie() {
        let dir = std::env::temp_dir().join(format!("zepobox-poweruser-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // (die Bibliothek der Familie liegt hier außerhalb des Datenordners: Sie bleibt, wie sie ist)
        let familie = std::env::temp_dir().join(format!("zepobox-familie-{}.json", std::process::id()));
        std::fs::write(&familie, "familie").unwrap();
        let mut config = Config { data_dir: dir.clone(), media_file: Some(familie.clone()), ..Config::default() };
        nur_testordner(&mut config);
        assert!([&config.media_file(), &config.spotify.search_file, &config.spotify.konto_file, &config.spotify.sync_file].iter().all(|p| p.starts_with(&dir)));
        let mut alt = ParentSettings { button_hold: 4, volume_max: 90, theme: "erfunden".into(), idle_off_minutes: 30, ..ParentSettings::default() };
        alt.led.pin = 25;
        std::fs::write(dir.join("settings-vorher.json"), serde_json::to_vec(&alt).unwrap()).unwrap();
        vorbereiten(&config).unwrap();
        let neu: ParentSettings = serde_json::from_str(&std::fs::read_to_string(config.parent_settings_file()).unwrap()).unwrap();
        // Lampe und Taster wie davor, sonst nichts; leise, geht nicht von selbst aus
        assert_eq!((neu.led.pin, neu.button_hold), (25, 4));
        assert_ne!(neu.theme, "erfunden");
        assert!(neu.volume_max <= LAUT_MAX && neu.idle_off_minutes == 0 && neu.diagnose_senden);
        assert!(!dir.join("settings-vorher.json").exists());
        assert!(crate::setup::Setup::load(&config).done);
        // nur einmal: Was die Tests ändern, bleibt nach einem Neustart
        std::fs::write(config.media_file(), "x").unwrap();
        vorbereiten(&config).unwrap();
        assert_eq!(std::fs::read_to_string(config.media_file()).unwrap(), "x");
        // ohne die Marke von poweruser.sh ist es keine Test-Box (die Daten könnten echt sein)
        assert!(!crate::entwickler::testet(&config));
        assert_eq!(std::fs::read_to_string(&familie).unwrap(), "familie");
        let _ = std::fs::remove_file(familie);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Der Test weicht dem Menschen (Rückmeldung 24.12.2026: Er stellte laut, während die Familie hörte): Er fängt
    /// nicht an, solange etwas spielt oder eben jemand getippt hat, und hört sofort auf, wenn jemand die Box anfasst
    #[tokio::test]
    async fn test_weicht_dem_menschen() {
        let finger = Finger::new(slint::Weak::default());
        let mut jetzt = crate::remote::Snapshot::default();
        for state in ["playing", "loading", "paused"] {
            jetzt.state = state.into();
            assert!(!darf_anfangen(&finger, &jetzt), "{state}: Das hat ein Mensch gestartet");
        }
        for state in ["", "idle"] {
            jetzt.state = state.into();
            assert_eq!(darf_anfangen(&finger, &jetzt), !finger.mensch_vor(MENSCH));
        }
        // Mitten im Test tippt jemand: Der Test bricht ab
        let lauf = bis_mensch_kommt(&finger, async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            "fertig"
        });
        let mensch = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            finger::mensch_tippt();
        };
        let (r, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(lauf, mensch) }).await.expect("bricht gleich ab");
        assert_eq!(r, None);
        assert!(!darf_anfangen(&finger, &crate::remote::Snapshot::default()), "danach wartet der Test");
        // Ohne Menschen läuft ein Test zu Ende
        assert_eq!(bis_mensch_kommt(&finger, async { 7 }).await, Some(7));
    }

    /// Nie lauter als die Familie selbst eingestellt hat
    #[test]
    fn test_nie_lauter_als_die_familie() {
        let dir = std::env::temp_dir().join(format!("zepobox-poweruser-laut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut config = Config { data_dir: dir.clone(), ..Config::default() };
        nur_testordner(&mut config);
        let alt = ParentSettings { volume_max: 15, volume_start: 10, ..ParentSettings::default() };
        std::fs::write(dir.join("settings-vorher.json"), serde_json::to_vec(&alt).unwrap()).unwrap();
        vorbereiten(&config).unwrap();
        let neu: ParentSettings = serde_json::from_str(&std::fs::read_to_string(config.parent_settings_file()).unwrap()).unwrap();
        assert_eq!((neu.volume_max, neu.volume_start), (15, 12));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
