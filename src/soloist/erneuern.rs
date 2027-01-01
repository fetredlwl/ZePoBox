//! Soloist laden und erneuern. Der alte Stand bleibt, bis der neue ganz da ist, und Spotify wartet nur dann auf das
//! Laden, wenn es ohne nicht geht (noch keiner da, oder abgelaufen).
//!
//! Neben `soloist` liegen höchstens: `soloist.bereit` (geladen, wird beim nächsten Einschalten geprüft und übernommen),
//! `soloist.teil` und `laden/` (nur während des Ladens) und `soloist.schlecht` (Prüfsummen der Stände, die nicht liefen:
//! Sie werden nie wieder genommen).
//!
//! Nach einem Wechsel ist der neue Stand auf Probe: Der alte liegt als `soloist.vorher` daneben, seine Anmeldedaten sind
//! nach `soloist.anmeldung/` kopiert (nie ins Protokoll oder in einen Bericht), `soloist.probe` zählt die Fehlschläge.
//! Bestanden ist er erst angemeldet und mit einem Lied, das wirklich lief. Zwei Fehlschläge: wieder der alte, einmal.
//! Meldet sich auch der nicht an (`soloist.zurueck`), lag es wohl nicht am neuen.
//!
//! Brachte ein Laden nichts Neues, lädt die Box erst nach 7 Tagen wieder auf Vorrat (`soloist.gebremst`), sonst holte sie
//! denselben Stand nach jedem Einschalten. Ist der laufende abgelaufen, gilt das nicht.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use tokio::process::Command;
use tokio::sync::{Mutex, watch};

use crate::diagnose::{self, ereignis::{Ereignis as D, Laden, Rueckweg}};

/// Nach so vielen Tagen holt die Box einen frischen Build (er läuft 90)
const ERNEUERN_NACH_TAGEN: u64 = 30;
/// So lange nach dem Einschalten lädt sie frühestens
const RUHE: Duration = Duration::from_secs(300);
/// So lange darf der neue Stand für `--version` brauchen
const PRUEFEN_MAX: Duration = Duration::from_secs(10);
/// Das ganze Archiv, und so lange ohne ein weiteres Stück
const LADEN_MAX: Duration = Duration::from_secs(900);
const STILL_MAX: Duration = Duration::from_secs(60);
/// So viel muss auf der Karte frei sein, damit die Box auf Vorrat lädt
const PLATZ_MIN: u64 = 500 * 1024 * 1024;
/// Auf Probe: So lange hat er, um sich anzumelden
const ANMELDEN_MAX: Duration = Duration::from_secs(60);
/// Angemeldet, und ein Lied lief so lange voran: Probe bestanden
pub(super) const PROBE_TON_MS: u64 = 30_000;
/// So viele schlechte Stände merkt sich die Box
const SCHLECHT_MAX: usize = 8;
/// So lange nach einem Laden, das nichts Neues brachte, nicht wieder auf Vorrat
const BREMSE_S: u64 = 7 * 86_400;
/// Größer sind Anmeldedaten nicht (sonst liegt dort anderes, und es wird nichts kopiert)
const ANMELDUNG_MAX: u64 = 20 * 1024 * 1024;
/// Zweite Zeile in `soloist.zurueck`: beim nächsten Einschalten die gesicherten Anmeldedaten zurücklegen
const WIEDERHERSTELLEN: &str = "wiederherstellen";
/// Nach so vielen Fehlschlägen hintereinander kommt der alte zurück
const FEHLSCHLAEGE: u32 = 2;

/// Die beim Wechsel gesicherte Anmeldung löschen (beim Trennen von Spotify in der Eltern-App)
pub fn anmeldung_vergessen(soloist: &Path) {
    for ordner in [soloist.with_extension("anmeldung"), soloist.with_extension("halb")] {
        let _ = std::fs::remove_dir_all(ordner);
    }
    // (so gewollt: Bleibt Spotify abgemeldet, holt die Box es nicht von selbst zurück)
    let _ = std::fs::remove_file(soloist.with_extension("angemeldet"));
}

/// Spielt gerade etwas, egal womit? (Dann beginnt kein Laden auf Vorrat)
static SPIELT: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::channel(false).0);

pub fn set_spielt(spielt: bool) {
    SPIELT.send_if_modified(|s| std::mem::replace(s, spielt) != spielt);
}

pub(super) struct Erneuern {
    http: reqwest::Client,
    /// None: für diesen Prozessor gibt es keinen Build
    url: Option<String>,
    /// Der Stand, der läuft
    aktiv: PathBuf,
    /// Dort legt Soloist seine Anmeldung ab
    daten: PathBuf,
    ruhe: Duration,
    pruefen_max: Duration,
    spielt: watch::Receiver<bool>,
    anmelden_max: Duration,
    pub(super) internet: super::internet::Internet,
    /// Nie zweimal zugleich laden
    laedt: Mutex<()>,
}

impl Erneuern {
    pub(super) fn neu(http: reqwest::Client, aktiv: PathBuf, daten: PathBuf) -> Erneuern {
        let arch = match std::env::consts::ARCH {
            "aarch64" => Some("arm64"),
            "arm" => Some("arm32"),
            "x86_64" => Some("x86_64"),
            _ => None,
        };
        let url = arch.map(|a| format!("https://soloist-builds.spotifycdn.com/soloist_release_{a}.tar.gz"));
        Erneuern {
            http,
            url,
            aktiv,
            daten,
            ruhe: RUHE,
            pruefen_max: PRUEFEN_MAX,
            spielt: SPIELT.subscribe(),
            anmelden_max: ANMELDEN_MAX,
            internet: super::internet::Internet::neu(),
            laedt: Mutex::new(()),
        }
    }

    fn bereit(&self) -> PathBuf {
        self.aktiv.with_extension("bereit")
    }

    fn vorher(&self) -> PathBuf {
        self.aktiv.with_extension("vorher")
    }

    fn probe(&self) -> PathBuf {
        self.aktiv.with_extension("probe")
    }

    fn zurueck(&self) -> PathBuf {
        self.aktiv.with_extension("zurueck")
    }

    fn schlecht(&self) -> PathBuf {
        self.aktiv.with_extension("schlecht")
    }

    fn anmeldung(&self) -> PathBuf {
        self.aktiv.with_extension("anmeldung")
    }

    fn angemeldet_marke(&self) -> PathBuf {
        self.aktiv.with_extension("angemeldet")
    }

    /// Alles, was auf die Karte wartet, auf einem eigenen Faden: Die anderen Aufgaben laufen weiter
    async fn abseits<T: Send + 'static>(self: &Arc<Self>, f: impl FnOnce(&Erneuern) -> T + Send + 'static) -> Option<T> {
        let ich = self.clone();
        tokio::task::spawn_blocking(move || f(&ich)).await.ok()
    }

    /// Eine Marke: erst daneben, auf die Karte, umbenennen, Ordner auf die Karte (`state::write_private`)
    async fn marke(self: &Arc<Self>, datei: PathBuf, inhalt: String) {
        self.abseits(move |_| {
            if let Err(e) = crate::state::write_private(&datei, inhalt.as_bytes()) {
                log::warn!("Soloist: {} nicht geschrieben: {e}", datei.display());
            }
        })
        .await;
    }

    fn gebremst_marke(&self) -> PathBuf {
        self.aktiv.with_extension("gebremst")
    }

    /// (eine Zeit in der Zukunft ist unmöglich, die Uhr ging falsch: dann gilt die Bremse als abgelaufen)
    fn gebremst(&self) -> bool {
        let seit = std::fs::read_to_string(self.gebremst_marke()).ok().and_then(|s| s.trim().parse::<u64>().ok());
        seit.is_some_and(|t| crate::state::now_secs().checked_sub(t).is_some_and(|alter| alter < BREMSE_S))
    }

    async fn bremsen(self: &Arc<Self>) {
        self.marke(self.gebremst_marke(), crate::state::now_secs().to_string()).await;
    }

    pub(super) fn auf_probe(&self) -> bool {
        self.probe().exists()
    }

    /// Ohne Internet liegt es nicht an Soloist
    async fn erreichbar(&self) -> bool {
        self.internet.da().await
    }

    fn schlechte(&self) -> Vec<String> {
        std::fs::read_to_string(self.schlecht()).unwrap_or_default().lines().map(str::to_string).collect()
    }

    fn merke_schlecht(&self, summe: &str, schlecht: bool) {
        let mut alle = self.schlechte();
        alle.retain(|s| s != summe);
        if schlecht {
            alle.push(summe.to_string());
        }
        let ab = alle.len().saturating_sub(SCHLECHT_MAX);
        if let Err(e) = crate::state::write_private(&self.schlecht(), alle[ab..].join("\n").as_bytes()) {
            log::warn!("Schlechter Soloist nicht gemerkt: {e}");
        }
    }

    /// Ein Stand, den die Box nicht (noch einmal) will: der laufende oder ein schlechter
    async fn unerwuenscht(&self, datei: &Path) -> bool {
        let Some(s) = summe(datei).await else { return false };
        self.schlechte().contains(&s) || summe(&self.aktiv).await.is_some_and(|a| a == s)
    }

    /// Einmal beim Einschalten, bevor Soloist läuft: einen geladenen Stand prüfen und übernehmen, sonst bei Bedarf im
    /// Hintergrund einen laden
    pub(super) async fn beim_start(self: &Arc<Self>) {
        // (Rest von einem Laden, bei dem die Box ausging)
        if let Some(dir) = self.aktiv.parent() {
            let _ = tokio::fs::remove_dir_all(dir.join("laden")).await;
        }
        self.abseits(|e| e.anmeldung_zuruecklegen()).await;
        // (Strom weg mitten im Zurückgehen: Es gibt nichts mehr, wohin. Oder mitten im Wechsel: Es läuft noch der alte, denn
        // auf Probe wird nichts geladen)
        if self.auf_probe() && (!self.vorher().exists() || self.bereit().exists()) {
            let _ = std::fs::remove_file(self.probe());
        }
        let bereit = self.bereit();
        if bereit.exists() && !self.auf_probe() {
            if self.unerwuenscht(&bereit).await {
                let _ = std::fs::remove_file(&bereit);
                self.bremsen().await;
            } else {
                let lauf = laeuft(&bereit, self.pruefen_max).await;
                if lauf == Some(true) {
                    if let Some(Err(e)) = self.abseits(|e| e.wechseln()).await {
                        return log::warn!("Soloist nicht erneuert ({e}), nehme den alten");
                    }
                    log::info!("Soloist erneuert, auf Probe");
                } else {
                    log::warn!("Der geladene Soloist läuft nicht, der alte bleibt");
                    // (hängt er nur, kann es an der Box liegen: nicht für immer ablehnen)
                    if let (Some(false), Some(s)) = (lauf, summe(&bereit).await) {
                        self.abseits(move |e| e.merke_schlecht(&s, true)).await;
                    }
                    let _ = std::fs::remove_file(&bereit);
                    self.bremsen().await;
                }
                diagnose::ereignis(D::SoloistGewechselt { gut: lauf == Some(true) });
            }
        }
        if self.faellig() {
            let ich = self.clone();
            tokio::spawn(async move { ich.auf_vorrat().await });
        }
    }

    /// Den geladenen Stand übernehmen; der alte bleibt, bis der neue die Probe bestanden hat
    fn wechseln(&self) -> std::io::Result<()> {
        let vorher = self.vorher();
        let _ = std::fs::remove_file(&vorher);
        let _ = std::fs::remove_file(self.zurueck());
        if let Err(e) = self.anmeldung_sichern() {
            log::warn!("Soloist-Anmeldung nicht gesichert: {e}");
        }
        // (verlinken statt umbenennen: `soloist` fehlt nie, auch nicht bei Stromausfall)
        if self.aktiv.exists() {
            std::fs::hard_link(&self.aktiv, &vorher).or_else(|_| {
                std::fs::copy(&self.aktiv, &vorher)?;
                std::fs::File::open(&vorher)?.sync_all()
            })?;
            // (bringt auch den Ordner mit „vorher“ auf die Karte, ehe umbenannt wird)
            crate::state::write_private(&self.probe(), b"0")?;
        }
        umbenennen(&self.bereit(), &self.aktiv).inspect_err(|_| {
            let _ = std::fs::remove_file(self.probe());
        })
    }

    /// Ganz oder gar nicht: erst daneben kopieren, dann umbenennen
    fn anmeldung_sichern(&self) -> std::io::Result<()> {
        let ziel = self.anmeldung();
        let halb = ziel.with_extension("halb");
        let _ = std::fs::remove_dir_all(&halb);
        let _ = std::fs::remove_dir_all(&ziel);
        if !self.daten.is_dir() {
            return Ok(());
        }
        let mut platz = ANMELDUNG_MAX;
        kopieren(&self.daten, &halb, &mut platz).inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&halb);
        })?;
        umbenennen(&halb, &ziel)
    }

    /// Trotz Internet abgemeldet: Darf die Box Soloist deshalb neu starten? Nur wenn er schon einmal angemeldet war und die Eltern
    /// nicht getrennt haben. Auf Probe und danach entscheiden `nachsehen` und `anmeldung_zuruecklegen`
    pub(super) fn darf_neu_anmelden(&self) -> bool {
        self.angemeldet_marke().exists() && !self.auf_probe() && !self.zurueck().exists()
    }

    /// Gleich startet Soloist, obwohl das Internet zu fehlen scheint. Verwirft er dabei seine Anmeldung, liegt sie noch hier.
    /// (Eine schon gesicherte bleibt: Die jetzige kann bereits verworfen sein)
    pub(super) async fn vor_start_ohne_internet(self: &Arc<Self>) {
        self.abseits(|e| {
            if e.darf_neu_anmelden() && !e.anmeldung().exists() && let Err(f) = e.anmeldung_sichern() {
                log::warn!("Soloist-Anmeldung nicht gesichert: {f}");
            }
        })
        .await;
    }

    /// Die gesicherte Anmeldung und die jetzige tauschen die Plätze, Soloist läuft dabei nicht. Keine geht verloren; die übrige
    /// löscht erst die nächste gelungene Anmeldung (`nachsehen`). false: Es gibt keine gesicherte
    pub(super) async fn anmeldung_wechseln(self: &Arc<Self>) -> bool {
        self.abseits(|e| e.darf_neu_anmelden() && e.anmeldung_tauschen()).await == Some(true)
    }

    fn weg(&self) -> PathBuf {
        self.daten.with_extension("weg")
    }

    fn anmeldung_tauschen(&self) -> bool {
        self.tausch_aufraeumen();
        if !self.anmeldung().is_dir() {
            return false;
        }
        let _ = umbenennen(&self.daten, &self.weg());
        let ging = umbenennen(&self.anmeldung(), &self.daten);
        if let Err(e) = &ging {
            log::warn!("Soloist-Anmeldung nicht zurückgelegt: {e}");
        }
        self.tausch_aufraeumen();
        ging.is_ok()
    }

    /// Nach dem Einschalten, ehe Soloist läuft: Ging mitten im Tausch der Strom weg, liegt die jetzige Anmeldung noch beiseite
    pub(super) async fn tausch_beenden(self: &Arc<Self>) {
        self.abseits(|e| e.tausch_aufraeumen()).await;
    }

    fn tausch_aufraeumen(&self) {
        for ziel in [self.daten.clone(), self.anmeldung()] {
            if self.weg().exists() && !ziel.exists() {
                let _ = umbenennen(&self.weg(), &ziel);
            }
        }
        let _ = std::fs::remove_dir_all(self.weg());
    }

    fn anmeldung_zuruecklegen(&self) {
        let Ok(z) = std::fs::read_to_string(self.zurueck()) else { return };
        let mut zeilen = z.lines();
        let (Some(summe), Some(WIEDERHERSTELLEN)) = (zeilen.next(), zeilen.next()) else { return };
        if self.anmeldung_tauschen() {
            // (hier gehörte die jetzige zum neuen Stand, den es nicht mehr gibt)
            let _ = std::fs::remove_dir_all(self.anmeldung());
        }
        let _ = crate::state::write_private(&self.zurueck(), summe.as_bytes());
    }

    /// Soloist läuft seit `laeuft`, `lied`: eines lief lange genug. Ok(true): nichts mehr zu beobachten.
    /// Err: Der neue hat sich nicht angemeldet, beenden
    pub(super) async fn nachsehen(self: &Arc<Self>, angemeldet: bool, lied: bool, laeuft: Duration) -> Result<bool, ()> {
        if angemeldet && !self.angemeldet_marke().exists() {
            self.marke(self.angemeldet_marke(), String::new()).await;
        }
        // (war die Box nie angemeldet, liegt es nicht am Stand)
        let ohne_anmeldung = !angemeldet && laeuft >= self.anmelden_max && self.angemeldet_marke().exists();
        if !self.auf_probe() {
            let Ok(z) = std::fs::read_to_string(self.zurueck()) else {
                // (gesichert vor einem Start ohne Internet: nicht mehr nötig)
                if angemeldet && self.anmeldung().exists() {
                    self.abseits(|e| std::fs::remove_dir_all(e.anmeldung())).await;
                }
                return Ok(angemeldet);
            };
            if angemeldet {
                self.abseits(|e| e.aufraeumen()).await;
            } else if z.lines().nth(1) == Some(WIEDERHERSTELLEN) {
                // (erst beim nächsten Einschalten: kein zusätzlicher Anmeldeversuch jetzt)
                return Ok(true);
            } else if ohne_anmeldung && self.erreichbar().await {
                let summe = z.lines().next().unwrap_or_default();
                if self.anmeldung().is_dir() {
                    self.marke(self.zurueck(), format!("{summe}\n{WIEDERHERSTELLEN}")).await;
                } else {
                    // Auch der alte meldet sich nicht an: Es lag wohl an Spotify oder am Netz
                    let summe = summe.to_string();
                    self.abseits(move |e| {
                        e.merke_schlecht(&summe, false);
                        e.aufraeumen();
                    })
                    .await;
                }
                return Ok(true);
            }
            return Ok(angemeldet);
        }
        if angemeldet && lied {
            self.abseits(|e| {
                let _ = std::fs::remove_file(e.probe());
                e.aufraeumen();
            })
            .await;
            log::info!("Der neue Soloist hat die Probe bestanden");
            // (sonst hieße „nichts im Bericht“ ebenso: nie gespielt)
            diagnose::ereignis(D::SoloistBestanden);
            return Ok(true);
        }
        if ohne_anmeldung && self.erreichbar().await {
            self.zaehlen(Rueckweg::NichtAngemeldet).await;
            return Err(());
        }
        Ok(false)
    }

    fn aufraeumen(&self) {
        let _ = std::fs::remove_file(self.vorher());
        let _ = std::fs::remove_file(self.zurueck());
        let _ = std::fs::remove_dir_all(self.anmeldung());
    }

    /// Ein Lied läuft: Die Fehlschläge davor waren nicht hintereinander
    pub(super) async fn ton(self: &Arc<Self>) {
        if std::fs::read_to_string(self.probe()).is_ok_and(|n| n != "0") {
            self.marke(self.probe(), "0".into()).await;
        }
    }

    /// Soloist ist auf Probe nicht gestartet oder antwortet nicht
    pub(super) async fn fehlschlag(self: &Arc<Self>, grund: Rueckweg) {
        if self.auf_probe() && self.erreichbar().await {
            self.zaehlen(grund).await;
        }
    }

    /// Der Zähler steht auf der Karte: Ausschalten dazwischen setzt ihn nicht zurück
    async fn zaehlen(self: &Arc<Self>, grund: Rueckweg) {
        let n = std::fs::read_to_string(self.probe()).ok().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0) + 1;
        if n < FEHLSCHLAEGE {
            self.marke(self.probe(), n.to_string()).await;
            return;
        }
        if !self.vorher().exists() {
            let _ = std::fs::remove_file(self.probe());
            return;
        }
        // (erst merken, dann umbenennen: Geht dazwischen der Strom weg, kommt der schlechte trotzdem nicht wieder)
        if let Some(s) = summe(&self.aktiv).await {
            let schlecht = s.clone();
            self.abseits(move |e| e.merke_schlecht(&schlecht, true)).await;
            self.marke(self.zurueck(), s).await;
        }
        self.zum_alten(grund).await;
    }

    /// „vorher“ wieder an seinen Platz
    async fn zum_alten(self: &Arc<Self>, grund: Rueckweg) -> bool {
        let ging = self
            .abseits(|e| {
                let r = umbenennen(&e.vorher(), &e.aktiv);
                let _ = std::fs::remove_file(e.probe());
                r
            })
            .await;
        match ging {
            Some(Ok(())) => {
                log::warn!("Zurück zum alten Soloist ({grund:?})");
                diagnose::ereignis(D::SoloistZurueck { grund });
                true
            }
            e => {
                log::warn!("Kein Weg zurück zum alten Soloist: {e:?}");
                false
            }
        }
    }

    /// Der neue meldet sich auf Probe als abgelaufen. Er ist der jüngere: Eher geht die Uhr falsch (die Box hat keinen
    /// Uhr-Chip). Erst einmal „vorher“, ohne den neuen für schlecht zu halten; ist auch der abgelaufen, wird geladen
    pub(super) async fn abgelaufen_auf_probe(self: &Arc<Self>) -> bool {
        if !self.auf_probe() || !self.vorher().exists() {
            return false;
        }
        // (meldet sich der alte dann nicht an, bekommt er beim nächsten Einschalten seine Anmeldung zurück)
        if let Some(s) = summe(&self.aktiv).await {
            self.marke(self.zurueck(), s).await;
        }
        // (nicht gleich wieder denselben holen)
        let zurueck = self.zum_alten(Rueckweg::Abgelaufen).await;
        if zurueck {
            self.bremsen().await;
        }
        zurueck
    }

    fn faellig(&self) -> bool {
        aelter_als(&self.aktiv, ERNEUERN_NACH_TAGEN) && !self.bereit().exists() && !self.auf_probe() && !self.gebremst()
    }

    /// Im Hintergrund, wenn nichts spielt, einmal je Einschalten
    async fn auf_vorrat(self: &Arc<Self>) {
        tokio::time::sleep(self.ruhe).await;
        if self.spielt.clone().wait_for(|s| !s).await.is_err() {
            return;
        }
        let _allein = self.laedt.lock().await;
        // (inzwischen abgelaufen und schon neu geladen?)
        if !self.faellig() {
            return;
        }
        let frei = crate::offline::frei(self.aktiv.parent().unwrap_or(Path::new("."))).await;
        let geladen = if frei < PLATZ_MIN { Err(anyhow::anyhow!("nur {} MB frei", frei >> 20)) } else { self.laden(&self.bereit()).await };
        diagnose::ereignis(D::SoloistLaden { ergebnis: ergebnis(&geladen) });
        match geladen {
            Ok(()) if self.unerwuenscht(&self.bereit()).await => {
                let _ = std::fs::remove_file(self.bereit());
                self.bremsen().await;
            }
            Ok(()) => {
                log::info!("Neuer Soloist geladen, ab dem nächsten Einschalten");
            }
            Err(e) => log::warn!("Soloist nicht erneuert ({e:#}), der alte bleibt"),
        }
    }

    /// Es geht nicht ohne: Es ist keiner da, oder er ist abgelaufen. Der alte wird erst ersetzt, wenn der neue da ist.
    /// Ohne `--version`: Schlechter als keiner kann er nicht sein. true = frisch von Spotify
    pub(super) async fn beschaffen(self: &Arc<Self>) -> anyhow::Result<bool> {
        let _allein = self.laedt.lock().await;
        // (der alte ist abgelaufen oder fehlt: nichts, wohin es zurückgehen könnte)
        let da = self
            .abseits(|e| {
                let _ = std::fs::remove_file(e.probe());
                e.aufraeumen();
                umbenennen(&e.bereit(), &e.aktiv).is_ok()
            })
            .await;
        if da == Some(true) {
            log::info!("Soloist erneuert");
            return Ok(false);
        }
        let geladen = self.laden(&self.aktiv).await;
        diagnose::ereignis(D::SoloistLaden { ergebnis: ergebnis(&geladen) });
        geladen.map(|()| true)
    }

    /// Lädt den passenden Build von Spotify und legt die Datei `soloist` als `ziel` ab: ganz oder gar nicht
    async fn laden(&self, ziel: &Path) -> anyhow::Result<()> {
        let url = self.url.as_ref().ok_or_else(|| anyhow::anyhow!("kein Soloist-Build für {}", std::env::consts::ARCH))?;
        let dir = self.aktiv.parent().ok_or_else(|| anyhow::anyhow!("kein Ordner für Soloist"))?;
        let work = dir.join("laden");
        let _ = tokio::fs::remove_dir_all(&work).await;
        tokio::fs::create_dir_all(&work).await?;
        // (nicht „.neu“: Diesen Namen benutzen die Marken beim Schreiben)
        let tmp = self.aktiv.with_extension("teil");
        let r = self.auspacken(url, &work, &tmp).await;
        let _ = tokio::fs::remove_dir_all(&work).await;
        if r.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
        }
        r?;
        let (von, nach) = (tmp.clone(), ziel.to_path_buf());
        tokio::task::spawn_blocking(move || umbenennen(&von, &nach)).await??;
        Ok(())
    }

    async fn auspacken(&self, url: &str, work: &Path, tmp: &Path) -> anyhow::Result<()> {
        let res = self.http.get(url).timeout(LADEN_MAX).send().await?.error_for_status()?;
        let archiv = work.join("soloist.tar.gz");
        in_datei(res, &archiv).await?;
        // (nachrangig: Vielleicht hört das Kind inzwischen etwas)
        let status = Command::new("nice").args(["-n", "19", "tar", "-xzf"]).arg(&archiv).arg("-C").arg(work).kill_on_drop(true).status().await?;
        anyhow::ensure!(status.success(), "tar: {status}");
        let da = find_file(work, "soloist").ok_or_else(|| anyhow::anyhow!("im Archiv ist keine Datei soloist"))?;
        tokio::fs::copy(&da, tmp).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(tmp, std::fs::Permissions::from_mode(0o755)).await?;
        }
        // (erst ganz auf der Karte, dann umbenennen: sonst ist die Datei nach einem Stromausfall leer)
        tokio::fs::File::open(tmp).await?.sync_all().await?;
        Ok(())
    }
}

/// Umbenennen, und den Ordner auf die Karte bringen: Sonst ist nach einem Stromausfall offen, was davon gilt. Den Inhalt
/// bringt vorher auf die Karte, wer die Datei schreibt
fn umbenennen(von: &Path, nach: &Path) -> std::io::Result<()> {
    std::fs::rename(von, nach)?;
    ordner_sichern(nach.parent());
    Ok(())
}

fn ordner_sichern(ordner: Option<&Path>) {
    #[cfg(unix)]
    if let Some(Ok(o)) = ordner.map(std::fs::File::open) {
        let _ = o.sync_all();
    }
}

/// Startet das Programm überhaupt? (falscher Prozessor, fehlende Bibliothek, halbe Datei). None: unklar (hängt, abgeschossen)
async fn laeuft(programm: &Path, max: Duration) -> Option<bool> {
    use std::process::Stdio;
    let lauf = Command::new(programm).arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).status();
    match tokio::time::timeout(max, lauf).await {
        Ok(Ok(s)) => s.code().map(|c| c == 0),
        Ok(Err(_)) => Some(false),
        Err(_) => None,
    }
}

/// Prüfsumme, Stück für Stück gelesen
async fn summe(datei: &Path) -> Option<String> {
    let datei = datei.to_path_buf();
    tokio::task::spawn_blocking(move || {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        let mut f = std::fs::File::open(datei).ok()?;
        let (mut h, mut stueck) = (Sha256::new(), vec![0; 64 * 1024]);
        loop {
            match f.read(&mut stueck).ok()? {
                0 => return Some(crate::auth::hex(&h.finalize())),
                n => h.update(&stueck[..n]),
            }
        }
    })
    .await
    .ok()?
}

/// Ordner samt Unterordnern (ohne Verweise), nur für die Box lesbar
fn kopieren(von: &Path, nach: &Path, platz: &mut u64) -> std::io::Result<()> {
    std::fs::create_dir_all(nach)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(nach, std::fs::Permissions::from_mode(0o700))?;
    }
    for e in std::fs::read_dir(von)? {
        let e = e?;
        let (typ, ziel) = (e.file_type()?, nach.join(e.file_name()));
        if typ.is_dir() {
            kopieren(&e.path(), &ziel, platz)?;
        } else if typ.is_file() {
            *platz = platz.checked_sub(e.metadata()?.len()).ok_or_else(|| std::io::Error::other("zu groß"))?;
            std::fs::copy(e.path(), &ziel)?;
            std::fs::File::open(&ziel)?.sync_all()?;
        }
    }
    ordner_sichern(Some(nach));
    Ok(())
}

/// Wie das Laden ausging (für die Diagnose)
fn ergebnis(r: &anyhow::Result<()>) -> Laden {
    match r {
        Ok(()) => Laden::Ok,
        Err(e) if e.downcast_ref::<reqwest::Error>().is_some() => Laden::Netz,
        Err(e) if e.to_string().contains("kein Soloist-Build") => Laden::Architektur,
        Err(e) if e.to_string().contains("tar") || e.to_string().contains("Archiv") => Laden::Archiv,
        Err(_) => Laden::Datei,
    }
}

fn aelter_als(path: &Path, tage: u64) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age > Duration::from_secs(tage * 86_400))
}

/// Antwort Stück für Stück auf die Karte schreiben, statt das ganze Archiv im Speicher zu halten
async fn in_datei(mut res: reqwest::Response, ziel: &Path) -> anyhow::Result<()> {
    use tokio::io::AsyncWriteExt;
    let gross = res.content_length();
    let mut datei = tokio::fs::File::create(ziel).await?;
    let mut da = 0u64;
    while let Some(stueck) = tokio::time::timeout(STILL_MAX, res.chunk()).await.map_err(|_| anyhow::anyhow!("es kommt nichts mehr"))?? {
        da += stueck.len() as u64;
        datei.write_all(&stueck).await?;
    }
    anyhow::ensure!(gross.is_none_or(|n| n == da), "unvollständig ({da} von {} Bytes)", gross.unwrap_or(0));
    datei.flush().await?;
    datei.sync_all().await?;
    Ok(())
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_file(&path, name) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|n| n == name) {
            return Some(path);
        }
    }
    None
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::soloist::{EngineEvent, Settings, SpotifyState, supervise};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::mpsc::unbounded_channel;

    /// Ein Ordner mit erfundenen Ständen von Soloist (kleine Skripte), der am Ende verschwindet
    struct Ordner(PathBuf);

    impl Drop for Ordner {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Ordner {
        fn neu(name: &str) -> Ordner {
            let dir = std::env::temp_dir().join(format!("zepobox-erneuern-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Ordner(dir)
        }

        /// (von einem eigenen Prozess geschrieben: Hält ein anderer Test beim Starten eines Programms zufällig unsere
        /// offene Datei, lässt sie sich sonst nicht ausführen)
        fn skript(&self, name: &str, inhalt: &str) -> PathBuf {
            let p = self.0.join(name);
            let ok = std::process::Command::new("sh").args(["-c", r##"printf '#!/bin/sh\n%s\n' "$2" > "$1" && chmod 755 "$1""##, "sh"]).arg(&p).arg(inhalt).status();
            assert!(ok.unwrap().success());
            p
        }

        fn lesen(&self, name: &str) -> String {
            std::fs::read_to_string(self.0.join(name)).unwrap_or_default()
        }

        fn alt(&self, name: &str, tage: u64) {
            let t = std::time::SystemTime::now() - Duration::from_secs(tage * 86_400);
            std::fs::File::open(self.0.join(name)).unwrap().set_modified(t).unwrap();
        }

        /// Ein Server mit diesem Stand als Archiv; zählt, wie oft er geladen wird
        async fn server(&self, inhalt: &str) -> (String, Arc<AtomicUsize>) {
            let quelle = self.0.join("quelle");
            std::fs::create_dir_all(quelle.join("paket")).unwrap();
            self.skript("quelle/paket/soloist", inhalt);
            let archiv = self.0.join("archiv.tar.gz");
            assert!(std::process::Command::new("tar").arg("-czf").arg(&archiv).arg("-C").arg(&quelle).arg("paket").status().unwrap().success());
            let daten = std::fs::read(&archiv).unwrap();
            std::fs::remove_dir_all(quelle).unwrap();
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/soloist.tar.gz", l.local_addr().unwrap());
            let zahl = Arc::new(AtomicUsize::new(0));
            let z = zahl.clone();
            tokio::spawn(async move {
                while let Ok((mut s, _)) = l.accept().await {
                    z.fetch_add(1, Ordering::SeqCst);
                    let _ = s.read(&mut [0; 2048]).await;
                    let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", daten.len()).as_bytes()).await;
                    let _ = s.write_all(&daten).await;
                    let _ = s.shutdown().await;
                }
            });
            (url, zahl)
        }

        fn erneuern(&self, url: &str) -> (Arc<Erneuern>, watch::Sender<bool>) {
            let (tx, rx) = watch::channel(false);
            let mut e = Erneuern::neu(crate::episodes::http_client(), self.0.join("soloist"), self.0.join("daten"));
            (e.url, e.ruhe, e.pruefen_max, e.spielt) = (Some(url.into()), Duration::ZERO, Duration::from_secs(5), rx);
            (Arc::new(e), tx)
        }
    }

    /// Hier antwortet niemand
    const KEIN_NETZ: &str = "http://127.0.0.1:9/soloist.tar.gz";

    async fn bis(was: &str, fertig: impl Fn() -> bool) {
        for _ in 0..600 {
            if fertig() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("kam nicht: {was}");
    }

    /// Alt: Die Box lädt erst, wenn nichts spielt, und der alte Stand bleibt bis zum nächsten Einschalten
    #[tokio::test]
    async fn laedt_im_hintergrund_wenn_nichts_spielt() {
        let o = Ordner::neu("vorrat");
        o.skript("soloist", "echo alt");
        let (url, zahl) = o.server("echo neu").await;
        let (e, spielt) = o.erneuern(&url);
        e.beim_start().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(zahl.load(Ordering::SeqCst), 0, "noch frisch genug");

        o.alt("soloist", 31);
        spielt.send(true).unwrap();
        e.beim_start().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(zahl.load(Ordering::SeqCst), 0, "nie, solange etwas spielt");
        spielt.send(false).unwrap();
        bis("der neue Stand", || o.0.join("soloist.bereit").exists()).await;
        assert!(o.lesen("soloist").contains("alt"), "gewechselt wird erst beim Einschalten");

        e.beim_start().await;
        assert!(o.lesen("soloist").contains("neu") && !o.0.join("soloist.bereit").exists());
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(zahl.load(Ordering::SeqCst), 1);
        assert!(!o.0.join("laden").exists() && !o.0.join("soloist.teil").exists(), "aufgeräumt");
    }

    /// Ein Stand, der nicht läuft oder hängt, ersetzt den alten nie. Lief er falsch, kommt er nie wieder; ein anderer schon
    #[tokio::test]
    async fn was_nicht_laeuft_wird_verworfen() {
        for (name, kaputt, gemerkt) in [("fehler", "exit 1", true), ("abgelaufen", "exit 10", true), ("haengt", "exec sleep 30", false)] {
            let o = Ordner::neu(name);
            o.skript("soloist", "echo alt");
            o.alt("soloist", 31);
            o.skript("soloist.bereit", kaputt);
            let (url, zahl) = o.server("echo neu").await;
            let (mut e, _spielt) = o.erneuern(&url);
            Arc::get_mut(&mut e).unwrap().pruefen_max = Duration::from_secs(if name == "haengt" { 1 } else { 20 });
            Arc::get_mut(&mut e).unwrap().ruhe = Duration::from_secs(600);
            e.beim_start().await;
            assert!(o.lesen("soloist").contains("alt") && !o.0.join("soloist.bereit").exists(), "{name}");
            assert_eq!(!o.lesen("soloist.schlecht").is_empty(), gemerkt, "{name}");
            // Derselbe noch einmal: ohne Prüfung weg. Ein anderer darf
            if gemerkt {
                o.skript("soloist.bereit", kaputt);
                e.beim_start().await;
                assert!(o.lesen("soloist").contains("alt") && !o.0.join("soloist.bereit").exists() && !e.auf_probe());
            }
            o.skript("soloist.bereit", "exit 0");
            e.beim_start().await;
            assert!(e.auf_probe() && o.lesen("soloist").contains("exit 0"), "{name}");
            assert_eq!(zahl.load(Ordering::SeqCst), 0, "während der Probe wird nichts geladen");
        }
    }

    /// Kommt von Spotify derselbe Stand wie der laufende, bleibt nichts liegen
    #[tokio::test]
    async fn derselbe_stand_wird_nicht_uebernommen() {
        let o = Ordner::neu("derselbe");
        o.skript("soloist", "echo alt");
        o.alt("soloist", 31);
        let (url, zahl) = o.server("echo alt").await;
        let (e, _s) = o.erneuern(&url);
        e.beim_start().await;
        // (die Marke kommt, wenn das Laden fertig ist: nicht auf die Uhr warten, unter Last dauert es länger)
        bis("gebremst", || o.0.join("soloist.gebremst").exists()).await;
        assert!(zahl.load(Ordering::SeqCst) == 1 && !o.0.join("soloist.bereit").exists());
        // Danach sieben Tage Ruhe, sonst holte jedes Einschalten dasselbe
        let jetzt = crate::state::now_secs();
        for (seit, laedt) in [(None, false), (Some(jetzt - BREMSE_S + 60), false), (Some(jetzt - BREMSE_S - 60), true), (Some(jetzt + 3_600), true)] {
            if let Some(seit) = seit {
                std::fs::write(o.0.join("soloist.gebremst"), seit.to_string()).unwrap();
            }
            let vorher = zahl.load(Ordering::SeqCst);
            e.beim_start().await;
            if laedt {
                bis("neue Marke", || o.lesen("soloist.gebremst").trim() != seit.unwrap_or_default().to_string()).await;
            } else {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            assert_eq!(zahl.load(Ordering::SeqCst), vorher + usize::from(laedt), "{seit:?}");
        }
        // Abgelaufen: trotzdem laden
        std::fs::write(o.0.join("soloist.gebremst"), jetzt.to_string()).unwrap();
        let vorher = zahl.load(Ordering::SeqCst);
        assert!(e.beschaffen().await.unwrap());
        assert_eq!(zahl.load(Ordering::SeqCst), vorher + 1);
    }

    #[test]
    fn beim_trennen_ist_die_gesicherte_anmeldung_weg() {
        let o = Ordner::neu("vergessen");
        for ordner in ["soloist.anmeldung/unten", "soloist.halb", "daten"] {
            std::fs::create_dir_all(o.0.join(ordner)).unwrap();
        }
        std::fs::write(o.0.join("soloist.angemeldet"), "").unwrap();
        anmeldung_vergessen(&o.0.join("soloist"));
        assert!(!o.0.join("soloist.anmeldung").exists() && !o.0.join("soloist.halb").exists() && !o.0.join("soloist.angemeldet").exists() && o.0.join("daten").exists());
    }

    /// Der ganze Ablauf: Der neue Stand besteht `--version`, stürzt aber beim Starten ab. Nach zwei Versuchen läuft wieder der alte
    #[tokio::test]
    async fn neuer_startet_nicht_dann_wieder_der_alte() {
        let o = Ordner::neu("zurueck");
        let lief = o.0.join("lief");
        o.skript("soloist", &format!("echo alt >> '{}'\nexec sleep 60", lief.display()));
        o.skript("soloist.bereit", &format!("[ \"$1\" = --version ] && exit 0\necho neu >> '{}'\nexit 1", lief.display()));
        let (e, _s) = o.erneuern(KEIN_NETZ);
        let (events, _meldungen) = unbounded_channel();
        let (_befehle, rx) = unbounded_channel();
        let laeuft = tokio::spawn(supervise(einstellungen(&o), events, e, rx));
        bis("wieder der alte", || o.lesen("lief").ends_with("alt\n")).await;
        assert_eq!(o.lesen("lief"), "neu\nneu\nalt\n");
        for weg in ["soloist.probe", "soloist.vorher", "soloist.bereit"] {
            assert!(!o.0.join(weg).exists(), "{weg}");
        }
        assert!(!o.lesen("soloist.schlecht").is_empty(), "nie wieder");
        laeuft.abort();
    }

    /// Neuer Stand auf Probe, samt erfundener Anmeldung
    async fn auf_probe(name: &str) -> (Ordner, Arc<Erneuern>) {
        let o = Ordner::neu(name);
        o.skript("soloist", "echo alt");
        o.skript("soloist.bereit", "exit 0");
        std::fs::create_dir_all(o.0.join("daten/unten")).unwrap();
        std::fs::write(o.0.join("daten/unten/anmeldung"), "vorher").unwrap();
        let (mut e, _s) = o.erneuern(KEIN_NETZ);
        Arc::get_mut(&mut e).unwrap().ruhe = Duration::from_secs(600);
        e.beim_start().await;
        assert!(e.auf_probe() && o.lesen("soloist.vorher").contains("alt"));
        assert_eq!(o.lesen("soloist.anmeldung/unten/anmeldung"), "vorher");
        (o, e)
    }

    #[tokio::test]
    async fn probe_erst_mit_lied_bestanden() {
        let (o, e) = auf_probe("bestanden").await;
        assert_eq!(e.nachsehen(true, false, Duration::from_secs(3600)).await, Ok(false), "angemeldet und stumm reicht nicht");
        assert!(o.0.join("soloist.vorher").exists());
        assert_eq!(e.nachsehen(true, true, Duration::ZERO).await, Ok(true));
        assert!(!e.auf_probe() && o.lesen("soloist").contains("exit 0"));
        assert!(!o.0.join("soloist.vorher").exists() && !o.0.join("soloist.anmeldung").exists());
    }

    /// Nie angemeldet gewesen oder ohne Internet zählt nicht; ein Lied dazwischen setzt den Zähler zurück
    #[tokio::test]
    async fn was_kein_fehlschlag_ist() {
        let (o, e) = auf_probe("keiner").await;
        assert_eq!(e.nachsehen(false, false, ANMELDEN_MAX).await, Ok(false), "nie angemeldet gewesen");
        assert_eq!(e.nachsehen(true, false, Duration::ZERO).await, Ok(false));
        assert_eq!(e.nachsehen(false, false, Duration::ZERO).await, Ok(false), "noch Zeit");
        e.internet.probe.da.store(false, Ordering::SeqCst);
        assert_eq!(e.nachsehen(false, false, ANMELDEN_MAX).await, Ok(false), "ohne Internet");
        e.fehlschlag(Rueckweg::Absturz).await;
        assert_eq!(o.lesen("soloist.probe"), "0");
        e.internet.probe.da.store(true, Ordering::SeqCst);
        e.fehlschlag(Rueckweg::OhneAntwort).await;
        e.ton().await;
        e.fehlschlag(Rueckweg::OhneAntwort).await;
        assert!(o.lesen("soloist").contains("exit 0"), "nicht hintereinander");
        std::fs::write(o.0.join("soloist.probe"), "kaputt").unwrap();
        e.fehlschlag(Rueckweg::OhneAntwort).await;
        assert_eq!(o.lesen("soloist.probe"), "1");
    }

    /// Zurück genau einmal; meldet sich der alte an, bleibt der neue für immer schlecht
    #[tokio::test]
    async fn zurueck_und_der_alte_meldet_sich_an() {
        let (o, e) = auf_probe("einmal").await;
        assert_eq!(e.nachsehen(true, false, Duration::ZERO).await, Ok(false));
        assert_eq!(e.nachsehen(false, false, ANMELDEN_MAX).await, Err(()));
        // (dazwischen ausgeschaltet: Der Zähler steht auf der Karte)
        let (e, _s) = o.erneuern(KEIN_NETZ);
        assert_eq!(e.nachsehen(false, false, ANMELDEN_MAX).await, Err(()));
        assert!(o.lesen("soloist").contains("alt") && !e.auf_probe());
        assert_eq!(e.nachsehen(true, false, Duration::ZERO).await, Ok(true));
        assert!(!o.0.join("soloist.zurueck").exists() && !o.lesen("soloist.schlecht").is_empty());
        o.skript("soloist.bereit", "exit 0");
        e.beim_start().await;
        assert!(o.lesen("soloist").contains("alt") && !e.auf_probe(), "nie wieder");
    }

    /// Meldet sich auch der alte nicht an: erst beim nächsten Einschalten die alte Anmeldung zurück, und geht es auch dann
    /// nicht, ist der neue nicht schlecht
    #[tokio::test]
    async fn auch_der_alte_meldet_sich_nicht_an() {
        let (o, e) = auf_probe("beide").await;
        assert_eq!(e.nachsehen(true, false, Duration::ZERO).await, Ok(false));
        std::fs::write(o.0.join("daten/unten/anmeldung"), "vom neuen").unwrap();
        for _ in 0..2 {
            assert_eq!(e.nachsehen(false, false, ANMELDEN_MAX).await, Err(()));
        }
        // kein weiterer Neustart, weder jetzt noch nach dem nächsten
        assert_eq!(e.nachsehen(false, false, ANMELDEN_MAX).await, Ok(true));
        assert_eq!(e.nachsehen(false, false, ANMELDEN_MAX).await, Ok(true));
        assert_eq!(o.lesen("daten/unten/anmeldung"), "vom neuen");
        e.beim_start().await;
        assert_eq!(o.lesen("daten/unten/anmeldung"), "vorher");
        assert_eq!(e.nachsehen(false, false, ANMELDEN_MAX).await, Ok(true));
        assert!(o.lesen("soloist.schlecht").is_empty() && !o.0.join("soloist.zurueck").exists());
    }

    /// Strom weg nach jedem Einzelschritt: `soloist` ist immer da, und der alte wird nie für schlecht gehalten
    #[tokio::test]
    async fn strom_weg_mitten_im_wechsel() {
        for schritt in 0..4 {
            let o = Ordner::neu(&format!("strom{schritt}"));
            o.skript("soloist", "echo alt");
            o.skript("soloist.bereit", "exit 0");
            // Wechseln: 0 nichts, 1 verlinkt, 2 Marke, 3 umbenannt
            if schritt >= 1 {
                std::fs::hard_link(o.0.join("soloist"), o.0.join("soloist.vorher")).unwrap();
            }
            if schritt >= 2 {
                std::fs::write(o.0.join("soloist.probe"), "0").unwrap();
            }
            if schritt >= 3 {
                std::fs::rename(o.0.join("soloist.bereit"), o.0.join("soloist")).unwrap();
            }
            let (mut e, _s) = o.erneuern(KEIN_NETZ);
            Arc::get_mut(&mut e).unwrap().ruhe = Duration::from_secs(600);
            e.beim_start().await;
            assert!(o.0.join("soloist").exists(), "{schritt}");
            for _ in 0..2 {
                e.fehlschlag(Rueckweg::Absturz).await;
            }
            assert!(o.lesen("soloist").contains("alt"), "{schritt}: wieder der alte");
        }
        // Zurückgehen: schon umbenannt, die Marke steht noch
        let o = Ordner::neu("strom-zurueck");
        o.skript("soloist", "echo alt");
        std::fs::write(o.0.join("soloist.probe"), "1").unwrap();
        let (e, _s) = o.erneuern(KEIN_NETZ);
        e.fehlschlag(Rueckweg::Absturz).await;
        assert!(o.lesen("soloist").contains("alt") && o.lesen("soloist.schlecht").is_empty() && !e.auf_probe());
    }

    /// Code 10 auf Probe: erst der alte, ohne den neuen für schlecht zu halten; ist auch der abgelaufen, wird geladen
    #[tokio::test]
    async fn auf_probe_abgelaufen_erst_der_alte() {
        for alter_laeuft in [true, false] {
            let o = Ordner::neu(if alter_laeuft { "probe10" } else { "beide10" });
            let lief = o.0.join("lief");
            let alt = format!("echo alt >> '{}'\n{}", lief.display(), if alter_laeuft { "exec sleep 60" } else { "exit 10" });
            o.skript("soloist", &alt);
            o.skript("soloist.bereit", &format!("[ \"$1\" = --version ] && exit 0\necho neu >> '{}'\nexit 10", lief.display()));
            let (url, zahl) = o.server(&format!("echo frisch >> '{}'\nexec sleep 60", lief.display())).await;
            let (e, _s) = o.erneuern(&url);
            let (events, _meldungen) = unbounded_channel();
            let (_befehle, rx) = unbounded_channel();
            let laeuft = tokio::spawn(supervise(einstellungen(&o), events, e, rx));
            let soll = if alter_laeuft { "neu\nalt\n" } else { "neu\nalt\nfrisch\n" };
            bis(soll, || o.lesen("lief") == soll).await;
            tokio::time::sleep(Duration::from_secs(3)).await;
            assert_eq!(o.lesen("lief"), soll, "jeder höchstens einmal");
            assert_eq!(zahl.load(Ordering::SeqCst), usize::from(!alter_laeuft));
            assert!(o.lesen("soloist.schlecht").is_empty() && !o.0.join("soloist.probe").exists() && !o.0.join("soloist.vorher").exists());
            assert!(o.0.join("soloist.gebremst").exists(), "nicht gleich wieder denselben holen");
            laeuft.abort();
        }
    }

    /// Die Marken schreiben daneben (`soloist.neu`): Ein Laden, das gerade läuft, rühren sie nicht an
    #[tokio::test]
    async fn marken_stoeren_das_laden_nicht() {
        let (o, e) = auf_probe("teil").await;
        std::fs::write(o.0.join("soloist.teil"), "halb geladen").unwrap();
        assert_eq!(e.nachsehen(true, false, Duration::ZERO).await, Ok(false));
        e.fehlschlag(Rueckweg::Absturz).await;
        e.ton().await;
        assert_eq!(o.lesen("soloist.probe"), "0");
        assert_eq!(o.lesen("soloist.teil"), "halb geladen");
        assert!(!o.0.join("soloist.neu").exists() && o.0.join("soloist.angemeldet").exists());
    }

    /// Ein erfundener Soloist zum Verbinden, angemeldet. Zählt die „play“
    async fn angemeldeter_soloist() -> (u16, Arc<AtomicUsize>) {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let zahl = Arc::new(AtomicUsize::new(0));
        let z = zahl.clone();
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let Ok(mut ws) = tokio_tungstenite::accept_async(s).await else { continue };
                let _ = ws.send(Message::text(r#"{"type":"auth_state","logged_in":true}"#)).await;
                while let Some(Ok(m)) = ws.next().await {
                    if let Message::Text(t) = m
                        && t.contains(r#""command":"play""#)
                    {
                        z.fetch_add(1, Ordering::SeqCst);
                        let _ = ws.send(Message::text(r#"{"type":"playback_state","status":"playing"}"#)).await;
                    }
                }
            }
        });
        (port, zahl)
    }

    /// Ein Tipp, während die Box vom neuen zum alten Stand zurückgeht: Das Lied spielt danach genau einmal, oder die Box
    /// sagt gleich, dass es nicht ging. Der neue ist dabei entweder noch nicht verbunden oder verbunden und nicht angemeldet
    #[tokio::test]
    async fn tipp_waehrend_des_zurueckgehens() {
        for verbunden in [false, true] {
            let o = Ordner::neu(if verbunden { "tipp-verbunden" } else { "tipp-getrennt" });
            let (port, plays) = angemeldeter_soloist().await;
            // (der neue: ein Anschluss, hinter dem niemand ist, oder einer, der annimmt und nie eine Anmeldung meldet)
            let stumm = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let stumm_port = stumm.local_addr().unwrap().port();
            if verbunden {
                tokio::spawn(async move {
                    while let Ok((s, _)) = stumm.accept().await {
                        tokio::spawn(async move {
                            use futures_util::StreamExt;
                            if let Ok(mut ws) = tokio_tungstenite::accept_async(s).await {
                                while let Some(Ok(_)) = ws.next().await {}
                            }
                        });
                    }
                });
            } else {
                drop(stumm);
            }
            // ($6 ist der Datenordner von Soloist)
            let skript = |port: u16| format!("[ \"$1\" = --version ] && exit 0\necho 127.0.0.1 > \"$6/ws.addr\"\necho {port} > \"$6/ws.port\"\nexec sleep 60");
            o.skript("soloist", &skript(port));
            o.skript("soloist.bereit", &skript(stumm_port));
            std::fs::write(o.0.join("soloist.angemeldet"), "").unwrap();
            let (mut e, _s) = o.erneuern(KEIN_NETZ);
            (Arc::get_mut(&mut e).unwrap().anmelden_max, Arc::get_mut(&mut e).unwrap().ruhe) = (Duration::from_secs(3), Duration::from_secs(600));
            let (events, mut meldungen) = unbounded_channel();
            let (befehle, rx) = unbounded_channel();
            let laeuft = tokio::spawn(supervise(einstellungen(&o), events, e, rx));
            tokio::time::sleep(Duration::from_secs(1)).await;
            befehle.send(crate::player::SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false }).unwrap();
            bis("wieder der alte", || o.0.join("soloist.zurueck").exists() || o.0.join("soloist.schlecht").exists() && !o.0.join("soloist.vorher").exists()).await;
            tokio::time::sleep(Duration::from_secs(12)).await;
            let mut fehler = 0;
            while let Ok(m) = meldungen.try_recv() {
                fehler += usize::from(matches!(m, EngineEvent::Error(..)));
            }
            let gespielt = plays.load(Ordering::SeqCst);
            assert!(gespielt == 1 && fehler == 0 || gespielt == 0 && fehler >= 1, "verbunden {verbunden}: {gespielt} gespielt, {fehler} Meldungen");
            laeuft.abort();
        }
    }

    /// Abgelaufen oder keiner da: der geladene, sonst sofort laden. Klappt das nicht, ist der alte noch da
    #[tokio::test]
    async fn abgelaufen_nie_ohne_datei() {
        let o = Ordner::neu("ablauf");
        o.skript("soloist", "echo alt");
        let (e, _s) = o.erneuern(KEIN_NETZ);
        assert!(e.beschaffen().await.is_err());
        assert!(o.lesen("soloist").contains("alt"), "ohne Netz bleibt der alte");
        o.skript("soloist.bereit", "echo bereit");
        assert!(!e.beschaffen().await.unwrap(), "der geladene, ohne Netz");
        assert!(o.lesen("soloist").contains("bereit"));
        let (url, zahl) = o.server("echo neu").await;
        let (e, _s) = o.erneuern(&url);
        assert!(e.beschaffen().await.unwrap());
        assert!(o.lesen("soloist").contains("neu"));
        std::fs::remove_file(o.0.join("soloist")).unwrap();
        assert!(e.beschaffen().await.unwrap(), "zum ersten Mal");
        assert!(o.lesen("soloist").contains("neu"));
        assert_eq!(zahl.load(Ordering::SeqCst), 2);
    }

    fn einstellungen(o: &Ordner) -> Settings {
        std::fs::write(o.0.join("soloist.key"), "erfunden").unwrap();
        Settings {
            device_name: "Test".into(),
            binary: o.0.join("soloist"),
            key_file: o.0.join("soloist.key"),
            data_dir: o.0.join("daten"),
            cache_dir: o.0.join("cache"),
            auto_update: true,
        }
    }

    /// Der ganze Ablauf mit Code 10: Der neue Stand läuft gleich danach. Ist auch der frische abgelaufen (oder geht die Uhr
    /// falsch), lädt die Box ihn nicht immer wieder
    #[tokio::test]
    async fn abgelaufen_mitten_im_betrieb() {
        for frischer_laeuft in [true, false] {
            let o = Ordner::neu(if frischer_laeuft { "code10" } else { "immer10" });
            o.skript("soloist", "exit 10");
            let lief = o.0.join("lief");
            let neu = if frischer_laeuft { format!("echo x >> '{}'\nexec sleep 60", lief.display()) } else { format!("echo x >> '{}'\nexit 10", lief.display()) };
            let (url, zahl) = o.server(&neu).await;
            let (e, _s) = o.erneuern(&url);
            let (events, mut meldungen) = unbounded_channel();
            let (_befehle, rx) = unbounded_channel();
            let laeuft = tokio::spawn(supervise(einstellungen(&o), events, e, rx));
            bis("der neue Stand läuft", || lief.exists()).await;
            tokio::time::sleep(Duration::from_secs(3)).await;
            assert_eq!(zahl.load(Ordering::SeqCst), 1);
            assert!(o.0.join("soloist").exists());
            let mut geht_nicht = false;
            while let Ok(m) = meldungen.try_recv() {
                geht_nicht |= matches!(m, EngineEvent::Spotify(SpotifyState::Broken(_)));
            }
            assert_eq!(geht_nicht, !frischer_laeuft, "die Eltern-App sagt, wenn es nicht geht");
            laeuft.abort();
        }
    }

    /// Abgelaufen und kein Netz: Der alte bleibt liegen und wird wieder versucht (vielleicht ging nur die Uhr falsch)
    #[tokio::test]
    async fn abgelaufen_ohne_netz() {
        let o = Ordner::neu("offline10");
        let lief = o.0.join("lief");
        o.skript("soloist", &format!("echo x >> '{}'\nexit 10", lief.display()));
        let (e, _s) = o.erneuern(KEIN_NETZ);
        let (events, _meldungen) = unbounded_channel();
        let (_befehle, rx) = unbounded_channel();
        let laeuft = tokio::spawn(supervise(einstellungen(&o), events, e, rx));
        bis("der zweite Versuch", || o.lesen("lief").lines().count() >= 2).await;
        assert!(o.0.join("soloist").exists());
        laeuft.abort();
    }

    /// Das Archiv landet Stück für Stück ganz auf der Karte; reißt die Verbindung ab, ist das ein Fehler
    #[tokio::test]
    async fn archiv_direkt_auf_die_karte() {
        let inhalt: Vec<u8> = (0..300_000u32).map(|i| (i * 7) as u8).collect();
        let ziel = std::env::temp_dir().join(format!("zepobox-soloist-{}", std::process::id()));
        for ganz in [true, false] {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let adresse = format!("http://{}/", l.local_addr().unwrap());
            let daten = inhalt.clone();
            tokio::spawn(async move {
                let (mut s, _) = l.accept().await.unwrap();
                let _ = s.read(&mut [0; 2048]).await;
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", daten.len()).as_bytes()).await;
                let _ = s.write_all(if ganz { &daten } else { &daten[..100_000] }).await;
                let _ = s.shutdown().await;
            });
            let res = crate::episodes::http_client().get(adresse).send().await.unwrap();
            assert_eq!(in_datei(res, &ziel).await.is_ok(), ganz);
            if ganz {
                assert!(std::fs::read(&ziel).unwrap() == inhalt);
            }
        }
        let _ = std::fs::remove_file(ziel);
    }

    /// Ein erfundener Soloist, der nur beim Start ins Internet sieht: Fehlte es da oder seine Anmeldung, meldet er sich abgemeldet und
    /// bleibt es. `verwirft`: Ohne Internet löscht er seine Anmeldung. Zählt die Starts und die „play“
    struct Stur {
        o: Ordner,
        e: Arc<Erneuern>,
        starts: Arc<AtomicUsize>,
        plays: Arc<AtomicUsize>,
        /// Spotify nimmt gerade niemanden an
        gestoert: Arc<std::sync::atomic::AtomicBool>,
        /// Alle verbundenen sagen jetzt: abgemeldet
        raus: Arc<tokio::sync::Notify>,
        meldungen: tokio::sync::mpsc::UnboundedReceiver<EngineEvent>,
        befehle: tokio::sync::mpsc::UnboundedSender<crate::player::SpotifyCmd>,
        laeuft: tokio::task::JoinHandle<()>,
    }

    impl Drop for Stur {
        fn drop(&mut self) {
            self.laeuft.abort();
        }
    }

    impl Stur {
        /// `spaetestens`: danach startet er auch ohne Internet
        async fn neu(name: &str, internet: bool, war_angemeldet: bool, verwirft: bool, spaetestens: Duration) -> Stur {
            Stur::mit(name, internet, war_angemeldet, verwirft, spaetestens, None).await
        }

        /// `kopie`: So eine Anmeldung liegt noch gesichert da (nur „erfunden“ gilt), und Spotify ist zuerst gestört
        async fn mit(name: &str, internet: bool, war_angemeldet: bool, verwirft: bool, spaetestens: Duration, kopie: Option<&str>) -> Stur {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;
            let o = Ordner::neu(name);
            std::fs::create_dir_all(o.0.join("daten")).unwrap();
            let datei = o.0.join("daten/anmeldung");
            if war_angemeldet {
                std::fs::write(&datei, "erfunden").unwrap();
                std::fs::write(o.0.join("soloist.angemeldet"), "").unwrap();
            }
            if let Some(k) = kopie {
                std::fs::create_dir_all(o.0.join("soloist.anmeldung")).unwrap();
                std::fs::write(o.0.join("soloist.anmeldung/anmeldung"), k).unwrap();
            }
            let gestoert = Arc::new(std::sync::atomic::AtomicBool::new(kopie.is_some()));
            let (mut e, _s) = o.erneuern(KEIN_NETZ);
            {
                let e = Arc::get_mut(&mut e).unwrap();
                e.ruhe = Duration::from_secs(600);
                e.internet.spaetestens = spaetestens;
                e.internet.warten = [Duration::from_millis(400); 4];
                e.internet.probe.da.store(internet, Ordering::SeqCst);
            }
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = l.local_addr().unwrap().port();
            o.skript("soloist", &format!("echo 127.0.0.1 > \"$6/ws.addr\"\necho {port} > \"$6/ws.port\"\nexec sleep 60"));
            let (starts, plays, raus) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(tokio::sync::Notify::new()));
            let (z, p, r, probe, stoerung) = (starts.clone(), plays.clone(), raus.clone(), e.internet.probe.clone(), gestoert.clone());
            tokio::spawn(async move {
                while let Ok((s, _)) = l.accept().await {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(s).await else { continue };
                    let da = probe.da.load(Ordering::SeqCst);
                    if !da && verwirft {
                        let _ = std::fs::remove_file(&datei);
                    }
                    let drin = da && !stoerung.load(Ordering::SeqCst) && std::fs::read_to_string(&datei).is_ok_and(|a| a == "erfunden");
                    z.fetch_add(1, Ordering::SeqCst);
                    let _ = ws.send(Message::text(format!(r#"{{"type":"auth_state","logged_in":{drin}}}"#))).await;
                    let (p, r) = (p.clone(), r.clone());
                    tokio::spawn(async move {
                        loop {
                            tokio::select! {
                                _ = r.notified() => { let _ = ws.send(Message::text(r#"{"type":"auth_state","logged_in":false}"#)).await; }
                                m = ws.next() => match m {
                                    Some(Ok(Message::Text(t))) if t.contains(r#""command":"play""#) => { p.fetch_add(1, Ordering::SeqCst); }
                                    Some(Ok(_)) => {}
                                    _ => return,
                                }
                            }
                        }
                    });
                }
            });
            let (events, meldungen) = unbounded_channel();
            let (befehle, rx) = unbounded_channel();
            let laeuft = tokio::spawn(supervise(einstellungen(&o), events, e.clone(), rx));
            Stur { o, e, starts, plays, gestoert, raus, meldungen, befehle, laeuft }
        }

        fn internet(&self, da: bool) {
            self.e.internet.probe.da.store(da, Ordering::SeqCst);
            self.e.internet.probe.meldung.notify_one();
        }

        fn starts(&self) -> usize {
            self.starts.load(Ordering::SeqCst)
        }

        /// Alles, was seit dem letzten Mal gemeldet wurde
        fn zustaende(&mut self) -> Vec<SpotifyState> {
            std::iter::from_fn(|| self.meldungen.try_recv().ok()).filter_map(|m| if let EngineEvent::Spotify(s) = m { Some(s) } else { None }).collect()
        }

        /// Bis er angemeldet ist, höchstens so viele Sekunden; was bis dahin gemeldet wurde
        async fn bis_bereit(&mut self, s: u64) -> Vec<SpotifyState> {
            let mut alle = vec![];
            for _ in 0..s * 10 {
                alle.extend(self.zustaende());
                if alle.last() == Some(&SpotifyState::Ready) {
                    return alle;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            panic!("nach {s} s nicht angemeldet, {} Starts: {alle:?}", self.starts());
        }
    }

    const LANGE: Duration = Duration::from_secs(600);
    const GLEICH: Duration = Duration::from_millis(300);

    /// Ohne Internet eingeschaltet: Soloist startet erst, wenn es da ist, und meldet sich gleich an, auch wenn er ohne Internet seine
    /// Anmeldung verwürfe. Bis dahin heißt es nie „mit keinem Konto verbunden“. Ein Tipp dazwischen geht nicht später von selbst los
    #[tokio::test]
    async fn start_ohne_internet_wartet() {
        for verwirft in [false, true] {
            let mut t = Stur::neu(if verwirft { "wartet-verwirft" } else { "wartet" }, false, true, verwirft, LANGE).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert_eq!(t.starts(), 0, "noch kein Internet");
            t.befehle.send(crate::player::SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false }).unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            t.internet(true);
            let gemeldet = t.bis_bereit(5).await;
            assert!(gemeldet.contains(&SpotifyState::OhneInternet) && !gemeldet.contains(&SpotifyState::NotPaired), "{gemeldet:?}");
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert_eq!((t.starts(), t.plays.load(Ordering::SeqCst)), (1, 0));
            assert!(t.o.0.join("daten/anmeldung").exists());
        }
    }

    /// Ganz ohne Netz startet er nie, auch nicht nach der Zeit, nach der er es sonst trotzdem versuchte
    #[tokio::test]
    async fn ganz_ohne_netz_kein_start() {
        let o = Ordner::neu("auto");
        o.skript("soloist", &format!("echo x >> '{}'\nexec sleep 60", o.0.join("lief").display()));
        let (mut e, _s) = o.erneuern(KEIN_NETZ);
        Arc::get_mut(&mut e).unwrap().internet.spaetestens = GLEICH;
        e.internet.probe.da.store(false, Ordering::SeqCst);
        e.internet.probe.netz.store(false, Ordering::SeqCst);
        let (events, _meldungen) = unbounded_channel();
        let (_befehle, rx) = unbounded_channel();
        let laeuft = tokio::spawn(supervise(einstellungen(&o), events, e.clone(), rx));
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(o.lesen("lief"), "");
        e.internet.probe.netz.store(true, Ordering::SeqCst);
        e.internet.probe.meldung.notify_one();
        bis("mit Netz doch", || o.lesen("lief") == "x\n").await;
        laeuft.abort();
    }

    /// Spotify ist nur gestört, die Anmeldung gilt, und eine alte Kopie liegt noch da: Der Versuch mit der Kopie kostet die gültige
    /// nicht. Nachher ist die Box angemeldet, und es liegt keine Kopie mehr herum
    #[tokio::test]
    async fn gestoert_mit_alter_kopie() {
        for (name, gestoert_bis, starts) in [("gestoert-kurz", 3, 4), ("gestoert-lang", 4, 5)] {
            let mut t = Stur::mit(name, true, true, false, LANGE, Some("alt")).await;
            bis("so viele Starts", || t.starts() == gestoert_bis).await;
            t.gestoert.store(false, Ordering::SeqCst);
            t.bis_bereit(10).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert_eq!((t.starts(), t.o.lesen("daten/anmeldung").as_str()), (starts, "erfunden"), "{name}");
            assert!(!t.o.0.join("soloist.anmeldung").exists() && !t.o.0.join("daten.weg").exists(), "{name}");
        }
    }

    /// Strom weg mitten im Tausch: Die jetzige Anmeldung ist danach noch da, und die gesicherte auch
    #[tokio::test]
    async fn strom_weg_mitten_im_tausch() {
        for schritt in [1, 2] {
            let o = Ordner::neu(&format!("tausch-{schritt}"));
            let (jetzige, kopie) = if schritt == 1 { ("daten.weg", "soloist.anmeldung") } else { ("daten.weg", "daten") };
            for (ordner, inhalt) in [(jetzige, "jetzige"), (kopie, "kopie")] {
                std::fs::create_dir_all(o.0.join(ordner)).unwrap();
                std::fs::write(o.0.join(ordner).join("anmeldung"), inhalt).unwrap();
            }
            let (e, _s) = o.erneuern(KEIN_NETZ);
            e.tausch_beenden().await;
            let (da, daneben) = if schritt == 1 { ("jetzige", "kopie") } else { ("kopie", "jetzige") };
            assert_eq!((o.lesen("daten/anmeldung").as_str(), o.lesen("soloist.anmeldung/anmeldung").as_str()), (da, daneben));
            assert!(!o.0.join("daten.weg").exists());
        }
    }

    /// Mit Internet ist alles wie immer: ein Start, gleich
    #[tokio::test]
    async fn start_mit_internet_wie_immer() {
        let mut t = Stur::neu("mit", true, true, true, LANGE).await;
        let gemeldet = t.bis_bereit(3).await;
        assert!(!gemeldet.contains(&SpotifyState::OhneInternet) && !gemeldet.contains(&SpotifyState::NotPaired), "{gemeldet:?}");
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(t.starts(), 1);
    }

    /// Die Box hat doch ohne Internet gestartet: Kommt es, hilft ein Neustart, und verwarf Soloist seine Anmeldung, die gesicherte
    #[tokio::test]
    async fn doch_ohne_internet_gestartet() {
        for (verwirft, starts) in [(false, 2), (true, 3)] {
            let mut t = Stur::neu(if verwirft { "blind-verwirft" } else { "blind" }, false, true, verwirft, GLEICH).await;
            bis("er startet trotzdem", || t.starts() == 1).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert_eq!(t.starts(), 1, "ohne Internet kein Neustart");
            t.internet(true);
            let gemeldet = t.bis_bereit(15).await;
            assert!(!gemeldet.contains(&SpotifyState::NotPaired), "{gemeldet:?}");
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert_eq!(t.starts(), starts);
            assert!(t.o.0.join("daten/anmeldung").exists() && !t.o.0.join("soloist.anmeldung").exists());
        }
    }

    /// Das Internet geht im Betrieb weg, und Soloist meldet sich ab: Neu gestartet wird erst, wenn es wieder da ist
    #[tokio::test]
    async fn internet_weg_im_betrieb() {
        let mut t = Stur::neu("betrieb", true, true, false, LANGE).await;
        t.bis_bereit(3).await;
        t.internet(false);
        t.raus.notify_waiters();
        tokio::time::sleep(Duration::from_secs(3)).await;
        let gemeldet = t.zustaende();
        assert!(t.starts() == 1 && gemeldet.last() == Some(&SpotifyState::OhneInternet) && !gemeldet.contains(&SpotifyState::NotPaired), "{gemeldet:?}");
        t.internet(true);
        t.bis_bereit(10).await;
        assert_eq!(t.starts(), 2);
    }

    /// Abgemeldet, und die Box hilft sich nicht selbst (getrennt): Das steht einmal in der Diagnose, aber nicht, solange das Internet
    /// fehlt. Solange sie sich noch hilft, steht es nie da
    #[tokio::test]
    async fn abgemeldet_steht_erst_am_ende_in_der_diagnose() {
        for getrennt in [true, false] {
            let mut t = Stur::neu(if getrennt { "diagnose-getrennt" } else { "diagnose-hilft" }, true, true, false, LANGE).await;
            t.bis_bereit(3).await;
            tokio::time::sleep(Duration::from_millis(1500)).await;
            if getrennt {
                anmeldung_vergessen(&t.o.0.join("soloist"));
            }
            let gemeldet = |t: &Stur| t.e.internet.probe.aufgegeben.load(Ordering::SeqCst);
            t.internet(false);
            t.raus.notify_waiters();
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert_eq!((gemeldet(&t), t.starts()), (0, 1), "ohne Internet");
            t.internet(true);
            tokio::time::sleep(Duration::from_secs(5)).await;
            assert_eq!((gemeldet(&t), t.starts()), if getrennt { (1, 1) } else { (0, 2) });
        }
    }

    /// Hilft nichts: vier Neustarts, dann ist Schluss, und die Box sagt, dass sie mit keinem Konto verbunden ist. War sie es nie oder
    /// haben die Eltern getrennt, startet sie gar nicht neu
    #[tokio::test]
    async fn nie_im_kreis() {
        for (name, war, getrennt, starts) in [("kreis", true, false, 5), ("nie", false, false, 1), ("getrennt", true, true, 1)] {
            let mut t = Stur::neu(name, true, war, false, LANGE).await;
            std::fs::remove_file(t.o.0.join("daten/anmeldung")).ok();
            if getrennt {
                anmeldung_vergessen(&t.o.0.join("soloist"));
            }
            tokio::time::sleep(Duration::from_secs(16)).await;
            assert_eq!(t.starts(), starts, "{name}");
            assert_eq!(t.e.internet.probe.aufgegeben.load(Ordering::SeqCst), usize::from(name == "kreis"), "{name}");
            assert_eq!(t.zustaende().last(), Some(&SpotifyState::NotPaired), "{name}");
        }
    }
}
