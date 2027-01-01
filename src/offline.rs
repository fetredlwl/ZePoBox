//! Podcast-Folgen auf der Karte, zum Hören ohne Internet (wie `podcast-offline.ts` im Fork).
//!
//! Je Sendung bleiben die neuesten N Folgen (von denen, die das Display zeigt; `options.offline`), neue kommen von
//! selbst, ältere gehen wieder. Einzelne Folgen lassen sich dazu merken und bleiben, bis man sie löscht. Verlässt die
//! Sendung die Bibliothek, gehen ihre Dateien mit.
//!
//! Eine Datei heißt nach dem Prüfwert ihrer Adresse; der Player nimmt sie, sobald sie da ist. Geladen wird immer nur
//! eine auf einmal, erst in eine `.part`-Datei, und nie so viel, dass weniger als 1 GB frei bliebe.
//!
//! Rechte: Bei der ARD nur Folgen, die sie selbst zum Herunterladen freigibt, und nur so lange sie online sind.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

use crate::episodes::{self, Episode, Show};
use crate::media::{MediaItem, MediaList, Source};
use crate::state::now_secs;

const ENDUNGEN: [&str; 6] = ["mp3", "m4a", "mp4", "aac", "ogg", "opus"];
const RESERVE: u64 = 1024 * 1024 * 1024;
const MAX_DATEI: u64 = 1024 * 1024 * 1024;
const FRIST: Duration = Duration::from_secs(3600);
/// Kommt so lange gar nichts (länger, als ein Router zum Neustart braucht), ist der Server weg: abbrechen, damit die nächste Folge drankommt (langsam darf er sein)
const STILLSTAND: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 120 });
/// So viele Folgen je Sendung höchstens von selbst
pub const MAX_BEHALTEN: usize = 50;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Datei {
    name: String,
    /// Adresse der Folge, wie die Sendung sie zuletzt nannte
    url: String,
    /// Die Sendung (`Source::ident`)
    sendung: String,
    title: String,
    bytes: u64,
    at: u64,
    /// Von Hand gemerkt: bleibt
    fest: bool,
    /// Ende der Zeit online (Sekunden seit 1970), 0 = keins
    until: u64,
}

#[derive(Debug, Clone)]
struct Auftrag {
    url: String,
    /// Von hier wird geladen (bei der ARD eine eigene Adresse)
    quelle: String,
    sendung: String,
    title: String,
    fest: bool,
    until: u64,
}

#[derive(Default)]
struct Stand {
    dateien: BTreeMap<String, Datei>,
    warten: VecDeque<Auftrag>,
    laeuft: Option<Auftrag>,
    fehler: String,
    /// Die Liste war da, aber unlesbar, und der Schutz ließ sich nicht merken: dann wird im Ordner nichts aufgeräumt
    kaputt: bool,
    /// Dateien, die schon dalagen, als die Liste unlesbar war: Sie bleiben, auch nach einem Neustart
    /// (`geschuetzt.json`), denn welche davon gemerkt waren, weiß niemand mehr
    geschuetzt: std::collections::BTreeSet<String>,
    /// index.json war da, ließ sich beim Start aber nicht lesen (SD-Karte): vor dem nächsten Schreiben noch einmal
    /// lesen und einarbeiten, damit eine eigentlich gute Liste nicht überschrieben wird
    nachlesen: bool,
}

/// Datei mit den Namen der geschützten Dateien
const GESCHUETZT: &str = "geschuetzt.json";

pub struct Offline {
    dir: PathBuf,
    media_file: PathBuf,
    cache_dir: PathBuf,
    http: reqwest::Client,
    stand: Mutex<Stand>,
    neu: tokio::sync::Notify,
    abgleich: AtomicBool,
    /// Den gerade laufenden Auftrag abbrechen
    abbruch: AtomicBool,
}

/// Was an der Adresse einer Folge gleich bleibt: Manche Anbieter hängen bei jedem Abruf andere Werte für ihre Zählung
/// an. Nennt der Pfad selbst die Tondatei, zählt der Teil hinter dem Fragezeichen nicht.
fn schluessel(url: &str) -> String {
    let Ok(u) = reqwest::Url::parse(url) else { return url.to_string() };
    let endung = u.path().rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if ENDUNGEN.contains(&endung.as_str()) || ["oga", "wav", "flac"].contains(&endung.as_str()) {
        return format!("{}{}", u.host_str().unwrap_or_default(), u.path());
    }
    url.to_string()
}

fn dateiname(url: &str) -> String {
    let endung = reqwest::Url::parse(url).ok().and_then(|u| u.path().rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())).filter(|e| ENDUNGEN.contains(&e.as_str()));
    let hash = crate::auth::hex(&<sha2::Sha256 as sha2::Digest>::digest(schluessel(url).as_bytes()));
    format!("{}.{}", &hash[..40], endung.as_deref().unwrap_or("mp3"))
}

/// Darf (und kann) diese Folge auf die Karte? Dann: von welcher Adresse
pub fn ladbar(e: &Episode) -> Option<&str> {
    let quelle = if e.id.starts_with("ard:") { e.download.as_str() } else { e.url.as_str() };
    let web = quelle.starts_with("https://") || quelle.starts_with("http://");
    (web && (e.until == 0 || e.until > now_secs())).then_some(quelle)
}

/// Auf den Server warten, aber höchstens `STILLSTAND` ohne ein Lebenszeichen
async fn nicht_stehen<T>(f: impl Future<Output = reqwest::Result<T>>) -> anyhow::Result<T> {
    Ok(tokio::time::timeout(STILLSTAND, f).await.map_err(|_| anyhow::anyhow!("der Server schickt nichts mehr"))??)
}

impl Offline {
    pub fn new(config: &crate::config::Config, http: reqwest::Client) -> Arc<Offline> {
        let dir = config.data_dir.join("podcasts");
        let mut stand = Stand::default();
        // Nur „Datei fehlt“ heißt „nichts gemerkt“. Jeder andere Lesefehler (SD-Karte) und jede unlesbare Liste heißt:
        // Was daliegt, kann gemerkt sein, also nichts aufräumen
        match std::fs::read(dir.join(GESCHUETZT)).map(|t| serde_json::from_slice(&t)) {
            Ok(Ok(namen)) => stand.geschuetzt = namen,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Ok(Err(e)) => {
                log::warn!("Liste der geschützten Folgen unlesbar, es wird nichts aufgeräumt: {e}");
                stand.kaputt = true;
            }
            Err(e) => {
                log::warn!("Liste der geschützten Folgen nicht lesbar, es wird nichts aufgeräumt: {e}");
                stand.kaputt = true;
            }
        }
        let unlesbar = match std::fs::read(dir.join("index.json")).map(|t| serde_json::from_slice::<BTreeMap<String, Datei>>(&t)) {
            Ok(Ok(d)) => {
                stand.dateien = d;
                None
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Ok(Err(e)) => Some((e.to_string(), true)),
            // (nicht lesbar: liegen lassen; vor dem ersten Schreiben wird sie noch einmal gelesen)
            Err(e) => {
                stand.nachlesen = true;
                Some((e.to_string(), false))
            }
        };
        if let Some((e, zur_seite)) = unlesbar {
            log::warn!("Liste der gespeicherten Folgen unlesbar, die Dateien bleiben liegen: {e}");
            // Was jetzt daliegt, bleibt auch nach dem nächsten Speichern und Neustart (die neue Liste kennt es nicht)
            let da = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|f| f.file_name().into_string().ok());
            stand.geschuetzt.extend(da.filter(|n| name_ok(n)));
            let gemerkt = if stand.kaputt {
                // (die alte Schutzliste ist unlesbar: nicht überschreiben)
                Err(std::io::Error::other("Schutzliste unlesbar"))
            } else {
                serde_json::to_vec(&stand.geschuetzt).map_err(std::io::Error::other).and_then(|b| crate::state::write_atomic(&dir.join(GESCHUETZT), &b))
            };
            // (die unlesbare Liste zur Seite legen, zum Nachsehen)
            if zur_seite {
                let _ = std::fs::rename(dir.join("index.json"), dir.join("index-unlesbar.json"));
            }
            if let Err(e) = gemerkt {
                log::warn!("Schutz der Dateien nicht gemerkt, es wird nichts aufgeräumt: {e}");
                stand.kaputt = true;
            }
        }
        // (von Hand gelöscht oder eine andere Karte: nicht mehr als gespeichert zeigen)
        stand.dateien.retain(|_, d| name_ok(&d.name) && dir.join(&d.name).is_file());
        // (wieder in der Liste, z. B. weil sie nach einem einmaligen Lesefehler wieder lesbar ist: nicht mehr geschützt)
        if !stand.kaputt && entschuetzen(&mut stand) {
            schutz_merken(&dir, &stand);
        }
        Arc::new(Offline {
            dir,
            media_file: config.media_file(),
            cache_dir: config.cache_dir.clone(),
            http,
            stand: Mutex::new(stand),
            neu: tokio::sync::Notify::new(),
            abgleich: AtomicBool::new(false),
            abbruch: AtomicBool::new(false),
        })
    }

    fn stand(&self) -> std::sync::MutexGuard<'_, Stand> {
        self.stand.lock().expect("offline")
    }

    /// Die Datei zu dieser Folge, wenn sie auf der Karte liegt
    pub fn datei(&self, url: &str) -> Option<PathBuf> {
        let name = self.stand().dateien.get(&schluessel(url))?.name.clone();
        let path = self.dir.join(name);
        path.is_file().then_some(path)
    }

    pub fn wartet(&self, url: &str) -> bool {
        let key = schluessel(url);
        let s = self.stand();
        s.warten.iter().chain(&s.laeuft).any(|a| schluessel(&a.url) == key)
    }

    /// Zahlen für die Eltern-App, auch nur zu einer Sendung
    pub fn status(&self, sendung: Option<&str>) -> Value {
        let s = self.stand();
        let meine = |x: &str| sendung.is_none_or(|w| w == x);
        let dateien: Vec<&Datei> = s.dateien.values().filter(|d| meine(&d.sendung)).collect();
        // (geschützt: lagen schon da, als die Liste unlesbar war; keiner Sendung mehr zuzuordnen)
        let geschuetzt: Vec<u64> = if sendung.is_none() {
            s.geschuetzt.iter().filter(|n| !s.dateien.values().any(|d| &d.name == *n)).filter_map(|n| std::fs::metadata(self.dir.join(n)).ok()).map(|m| m.len()).collect()
        } else {
            Vec::new()
        };
        json!({
            "files": dateien.len(),
            "bytes": dateien.iter().map(|d| d.bytes).sum::<u64>(),
            "protected": geschuetzt.len(),
            "protected_bytes": geschuetzt.iter().sum::<u64>(),
            "queued": s.warten.iter().chain(&s.laeuft).filter(|a| meine(&a.sendung)).count(),
            "error": s.fehler,
        })
    }

    /// index.json ließ sich beim Start nicht lesen: jetzt noch einmal versuchen und einarbeiten (vor jedem Schreiben
    /// und vor „Ältere Folgen löschen“, damit weder die Liste überschrieben noch gemerkte Folgen gelöscht werden)
    fn nachlesen(&self, s: &mut Stand) {
        if !s.nachlesen {
            return;
        }
        match std::fs::read(self.dir.join("index.json")).map(|t| serde_json::from_slice::<BTreeMap<String, Datei>>(&t)) {
            // wieder lesbar: was darin steht und noch daliegt, gehört wieder dazu (samt „gemerkt“)
            Ok(Ok(alt)) => {
                for (k, d) in alt {
                    if name_ok(&d.name) && self.dir.join(&d.name).is_file() {
                        s.dateien.entry(k).or_insert(d);
                    }
                }
                s.nachlesen = false;
                log::info!("Liste der gespeicherten Folgen wieder lesbar, eingearbeitet");
            }
            Ok(Err(_)) => {
                let _ = std::fs::rename(self.dir.join("index.json"), self.dir.join("index-unlesbar.json"));
                s.nachlesen = false;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => s.nachlesen = false,
            // (weiter nicht lesbar: dann hilft auch Warten nicht; die Dateien bleiben geschützt)
            Err(_) => s.nachlesen = false,
        }
    }

    fn speichern(&self, s: &mut Stand) {
        let _ = std::fs::create_dir_all(&self.dir);
        self.nachlesen(s);
        if !s.kaputt && entschuetzen(s) {
            schutz_merken(&self.dir, s);
        }
        if let Err(e) = crate::state::write_atomic(&self.dir.join("index.json"), &serde_json::to_vec(&s.dateien).unwrap_or_default()) {
            log::warn!("Liste der gespeicherten Folgen nicht geschrieben: {e}");
        }
    }

    /// Diese Folge behalten. `fest`: bis man sie löscht
    pub fn behalten(&self, sendung: &str, e: &Episode, fest: bool) -> Result<(), &'static str> {
        let quelle = ladbar(e).ok_or("Diese Folge gibt die ARD nicht zum Herunterladen frei – sie spielt nur mit Internet.")?;
        let key = schluessel(&e.url);
        let mut s = self.stand();
        if let Some(d) = s.dateien.get_mut(&key) {
            let neu = Datei { fest: d.fest || fest, url: e.url.clone(), until: e.until, ..d.clone() };
            if *d != neu {
                *d = neu;
                self.speichern(&mut s);
            }
            return Ok(());
        }
        let Stand { warten, laeuft, .. } = &mut *s;
        if let Some(a) = warten.iter_mut().chain(laeuft).find(|a| schluessel(&a.url) == key) {
            a.fest |= fest;
            return Ok(());
        }
        s.fehler.clear();
        s.warten.push_back(Auftrag { url: e.url.clone(), quelle: quelle.into(), sendung: sendung.into(), title: e.title.clone(), fest, until: e.until });
        drop(s);
        self.neu.notify_one();
        Ok(())
    }

    /// Löschen, auch wenn sie noch wartet oder gerade geladen wird
    pub fn loeschen(&self, url: &str) {
        let key = schluessel(url);
        let mut s = self.stand();
        s.warten.retain(|a| schluessel(&a.url) != key);
        if s.laeuft.as_ref().is_some_and(|a| schluessel(&a.url) == key) {
            self.abbruch.store(true, Ordering::Relaxed);
        }
        if let Some(d) = s.dateien.remove(&key) {
            let _ = std::fs::remove_file(self.dir.join(&d.name));
            self.speichern(&mut s);
        }
    }

    /// Die geschützten Dateien löschen (die Eltern haben es so entschieden): Sie gehören zu keiner Sendung mehr
    pub fn geschuetzte_loeschen(&self) -> std::io::Result<usize> {
        let mut s = self.stand();
        self.nachlesen(&mut s);
        if !s.kaputt {
            entschuetzen(&mut s);
        }
        let namen = std::mem::take(&mut s.geschuetzt);
        // (was in der Liste steht, gehört zu einer Sendung: bleibt, auch wenn es noch als geschützt galt)
        let in_liste = |n: &String| s.dateien.values().any(|d| &d.name == n);
        let n = namen.iter().filter(|n| name_ok(n) && !in_liste(n) && std::fs::remove_file(self.dir.join(n)).is_ok()).count();
        match std::fs::remove_file(self.dir.join(GESCHUETZT)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                // (die Liste bleibt: dann auch der Schutz der noch übrigen)
                s.geschuetzt = namen.into_iter().filter(|n| self.dir.join(n).exists()).collect();
                Err(e)
            }
            _ => {
                log::info!("{n} geschützte Folgen gelöscht");
                Ok(n)
            }
        }
    }

    /// Gleich abgleichen, nicht erst in der nächsten Stunde
    pub fn abgleichen(&self) {
        self.abgleich.store(true, Ordering::Relaxed);
        self.neu.notify_one();
    }

    pub async fn run(self: Arc<Self>) {
        let mut naechster = tokio::time::Instant::now() + Duration::from_secs(180);
        loop {
            while let Some(a) = self.naechster_auftrag() {
                self.laden(a).await;
            }
            tokio::select! {
                () = self.neu.notified() => {}
                () = tokio::time::sleep_until(naechster) => self.abgleich.store(true, Ordering::Relaxed),
            }
            if self.abgleich.swap(false, Ordering::Relaxed) {
                naechster = tokio::time::Instant::now() + Duration::from_secs(3600);
                self.alle_abgleichen().await;
            }
        }
    }

    fn naechster_auftrag(&self) -> Option<Auftrag> {
        let mut s = self.stand();
        let a = s.warten.pop_front();
        s.laeuft = a.clone();
        self.abbruch.store(false, Ordering::Relaxed);
        a
    }

    async fn laden(&self, a: Auftrag) {
        let name = dateiname(&a.url);
        let teil = self.dir.join(format!("{name}.part"));
        let r = tokio::time::timeout(FRIST, self.holen(&a, &teil)).await.unwrap_or_else(|_| Err(anyhow::anyhow!("dauert zu lange")));
        let mut s = self.stand();
        let a = s.laeuft.take().unwrap_or(a);
        let r = r.and_then(|bytes| Ok(std::fs::rename(&teil, self.dir.join(&name)).map(|()| bytes)?));
        match r {
            // (während des Ladens gelöscht)
            Ok(_) if self.abbruch.load(Ordering::Relaxed) => {
                let _ = std::fs::remove_file(self.dir.join(&name));
            }
            Ok(bytes) => {
                log::info!("Folge auf der Karte ({} MB)", bytes / 1_000_000);
                s.dateien.insert(schluessel(&a.url), Datei { name, url: a.url, sendung: a.sendung, title: a.title, bytes, at: now_secs(), fest: a.fest, until: a.until });
                self.speichern(&mut s);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&teil);
                if !self.abbruch.load(Ordering::Relaxed) {
                    log::warn!("Folge nicht gespeichert: {e:#}");
                    s.fehler = if e.to_string() == KEIN_PLATZ { KEIN_PLATZ.into() } else { "Eine Folge ließ sich nicht laden".into() };
                }
            }
        }
    }

    async fn holen(&self, a: &Auftrag, teil: &std::path::Path) -> anyhow::Result<u64> {
        tokio::fs::create_dir_all(&self.dir).await?;
        let platz = frei(&self.dir).await.saturating_sub(RESERVE);
        anyhow::ensure!(platz > 0, KEIN_PLATZ);
        let mut res = nicht_stehen(self.http.get(&a.quelle).timeout(FRIST).send()).await?.error_for_status()?;
        let art = res.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_ascii_lowercase();
        anyhow::ensure!(!["text/", "application/json", "application/xml", "application/xhtml"].iter().any(|t| art.starts_with(t)), "keine Tondatei");
        let gross = res.content_length().unwrap_or(0);
        anyhow::ensure!(gross <= MAX_DATEI, "Datei zu groß");
        anyhow::ensure!(gross <= platz, KEIN_PLATZ);
        let mut datei = tokio::fs::File::create(teil).await?;
        let mut da = 0u64;
        while let Some(stueck) = nicht_stehen(res.chunk()).await? {
            anyhow::ensure!(!self.abbruch.load(Ordering::Relaxed), "abgebrochen");
            da += stueck.len() as u64;
            anyhow::ensure!(da <= MAX_DATEI, "Datei zu groß");
            anyhow::ensure!(da <= platz, KEIN_PLATZ);
            datei.write_all(&stueck).await?;
        }
        anyhow::ensure!(da > 0, "leere Datei");
        anyhow::ensure!(gross == 0 || da == gross, "unvollständig");
        datei.sync_all().await?;
        Ok(da)
    }

    async fn alle_abgleichen(&self) {
        // Zeit online vorbei: weg, auch wenn sich gerade nichts nachsehen lässt
        let jetzt = now_secs();
        let vorbei: Vec<String> = self.stand().dateien.values().filter(|d| d.until > 0 && d.until <= jetzt).map(|d| d.url.clone()).collect();
        for url in vorbei {
            self.loeschen(&url);
        }
        // (fehlt die Bibliothek oder ist sie unlesbar, wird nichts gelöscht: „leer“ hieße „alles weg“)
        if !self.media_file.exists() {
            return;
        }
        let Ok(media) = MediaList::load(&self.media_file) else { return };
        let da: Vec<String> = media.items.iter().map(|i| i.source.ident()).collect();
        let fremd: Vec<String> = self.stand().dateien.values().filter(|d| !da.contains(&d.sendung)).map(|d| d.url.clone()).collect();
        for url in fremd {
            self.loeschen(&url);
        }
        self.stand().warten.retain(|a| da.contains(&a.sendung));
        for item in media.items.iter().filter(|i| i.source.has_episodes()) {
            let sendung = item.source.ident();
            if item.options.offline > 0 || self.stand().dateien.values().any(|d| d.sendung == sendung) {
                let show = match &item.source {
                    Source::Podcast { feed } => episodes::load_podcast(&self.http, feed, &self.cache_dir).await,
                    Source::Ard { show } => episodes::load_ard(&self.http, show, &self.cache_dir).await,
                    _ => continue,
                };
                // (nur auf eine frische Liste hin wird etwas gelöscht)
                if let Ok(show) = show
                    && !show.gemerkt
                {
                    self.sendung_abgleichen(item, &show);
                }
            }
        }
        self.aufraeumen();
    }

    /// Eine Sendung, wie eingestellt: die neuesten N der gezeigten Folgen holen, die übrigen löschen
    fn sendung_abgleichen(&self, item: &MediaItem, show: &Show) {
        let sendung = item.source.ident();
        let n = usize::from(item.options.offline).min(MAX_BEHALTEN);
        let gewollt: Vec<&Episode> = show.episodes[item.options.pick_range(show.episodes.len())].iter().filter(|e| ladbar(e).is_some()).take(n).collect();
        let keys: Vec<String> = gewollt.iter().map(|e| schluessel(&e.url)).collect();
        self.stand().warten.retain(|a| a.sendung != sendung || a.fest || keys.contains(&schluessel(&a.url)));
        for e in &gewollt {
            let _ = self.behalten(&sendung, e, false);
        }
        let meine: Vec<Datei> = self.stand().dateien.values().filter(|d| d.sendung == sendung).cloned().collect();
        for d in meine {
            let key = schluessel(&d.url);
            let jetzt = show.episodes.iter().find(|e| schluessel(&e.url) == key);
            // (nicht mehr freigegeben: weg, auch wenn sie von Hand gemerkt war)
            if jetzt.is_some_and(|e| ladbar(e).is_none()) || (!d.fest && !keys.contains(&key)) {
                self.loeschen(&d.url);
            } else if let Some(e) = jetzt.filter(|e| e.until != d.until) {
                let _ = self.behalten(&sendung, e, d.fest);
            }
        }
    }

    /// Dateien, die in keiner Liste stehen (Strom weg zwischen Schreiben und Merken)
    fn aufraeumen(&self) {
        let s = self.stand();
        if s.kaputt {
            return;
        }
        for f in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let Ok(name) = f.file_name().into_string() else { continue };
            let bekannt = s.geschuetzt.contains(&name) || s.dateien.values().any(|d| d.name == name);
            if !bekannt && name_ok(name.trim_end_matches(".part")) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

const KEIN_PLATZ: &str = "Zu wenig Platz auf der SD-Karte";

/// Namen, die (wieder) in der Liste stehen, aus dem Schutz nehmen; true: etwas hat sich geändert
fn entschuetzen(s: &mut Stand) -> bool {
    let vorher = s.geschuetzt.len();
    let Stand { geschuetzt, dateien, .. } = s;
    geschuetzt.retain(|n| !dateien.values().any(|d| &d.name == n));
    s.geschuetzt.len() != vorher
}

/// Die Schutzliste schreiben (leer: weg)
fn schutz_merken(dir: &std::path::Path, s: &Stand) {
    let r = if s.geschuetzt.is_empty() {
        std::fs::remove_file(dir.join(GESCHUETZT)).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
    } else {
        serde_json::to_vec(&s.geschuetzt).map_err(std::io::Error::other).and_then(|b| crate::state::write_atomic(&dir.join(GESCHUETZT), &b))
    };
    if let Err(e) = r {
        log::warn!("Liste der geschützten Folgen nicht geschrieben: {e}");
    }
}

/// Nur Namen, wie `dateiname` sie bildet
fn name_ok(name: &str) -> bool {
    name.split_once('.').is_some_and(|(h, e)| h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()) && ENDUNGEN.contains(&e))
}

/// Freier Platz in Bytes (am PC: genug)
pub(crate) async fn frei(dir: &std::path::Path) -> u64 {
    if !cfg!(target_os = "linux") {
        return u64::MAX;
    }
    let out = tokio::process::Command::new("df").args(["-P", "-B1", "--"]).arg(dir).output().await;
    out.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folge(n: u32, host: &str) -> Episode {
        Episode { id: format!("f{n}"), title: format!("Folge {n}"), url: format!("{host}/f{n}.mp3?zaehlung={n}"), ..Episode::default() }
    }

    /// Ein Server, der mitten in der Folge (oder schon vor der Antwort) verstummt, hält die nächsten nicht auf; ein
    /// langsamer, der immer wieder etwas schickt, wird nicht abgebrochen
    #[tokio::test]
    async fn stiller_server_haelt_die_naechsten_nicht_auf() {
        use tokio::io::AsyncReadExt;
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let still = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut anfrage = [0u8; 2048];
                    let n = s.read(&mut anfrage).await.unwrap();
                    let anfrage = String::from_utf8_lossy(&anfrage[..n]).to_string();
                    if !anfrage.contains("/stumm") {
                        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: 6\r\n\r\n1").await.unwrap();
                    }
                    if anfrage.contains("/langsam") {
                        for _ in 0..5 {
                            tokio::time::sleep(Duration::from_millis(600)).await;
                            s.write_all(b"1").await.unwrap();
                        }
                    }
                    tokio::time::sleep(Duration::from_secs(60)).await;
                });
            }
        });
        let host = server().await;
        let (o, config) = neu("still");
        let folge = |url: String| Episode { id: url.clone(), title: "Folge".into(), url, ..Episode::default() };
        let (stumm, halb, langsam, gut) = (format!("{still}/stumm.mp3"), format!("{still}/halb.mp3"), format!("{still}/langsam.mp3"), format!("{host}/gut.mp3"));
        for url in [&stumm, &halb, &langsam, &gut] {
            o.behalten("feed", &folge(url.clone()), true).unwrap();
        }
        tokio::time::timeout(Duration::from_secs(30), alles_laden(&o)).await.expect("die Warteschlange steht");
        assert!(o.datei(&stumm).is_none() && o.datei(&halb).is_none());
        assert!(o.datei(&langsam).is_some(), "langsam ist nicht still");
        assert!(o.datei(&gut).is_some(), "die nächste Folge kam nicht dran");
        assert!(!std::fs::read_dir(&o.dir).unwrap().flatten().any(|d| d.file_name().to_string_lossy().ends_with(".part")));
        let _ = std::fs::remove_dir_all(config.data_dir);
    }

    /// Kleiner Webserver nur auf diesem Rechner: jede Adresse liefert denselben „Ton“, `/text` eine Seite
    async fn server() -> String {
        use axum::routing::get;
        let app = axum::Router::new()
            .route("/text", get(|| async { ([(axum::http::header::CONTENT_TYPE, "text/html")], "Fehlerseite") }))
            .fallback(get(|| async { ([(axum::http::header::CONTENT_TYPE, "audio/mpeg")], vec![7u8; 5000]) }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await });
        format!("http://{addr}")
    }

    fn neu(name: &str) -> (Arc<Offline>, crate::config::Config) {
        let dir = std::env::temp_dir().join(format!("zepobox-offline-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = crate::config::Config { data_dir: dir.clone(), cache_dir: dir.join("cache"), media_file: None, ..Default::default() };
        (Offline::new(&config, reqwest::Client::new()), config)
    }

    async fn alles_laden(o: &Offline) {
        while let Some(a) = o.naechster_auftrag() {
            o.laden(a).await;
        }
    }

    #[test]
    fn same_episode_with_other_counters() {
        assert_eq!(schluessel("https://a.example/x/f1.mp3?t=1"), schluessel("http://a.example/x/f1.mp3?t=2"));
        assert_ne!(schluessel("https://a.example/laden?id=1"), schluessel("https://a.example/laden?id=2"));
        assert!(name_ok(&dateiname("https://a.example/f.M4A")) && dateiname("https://a.example/f.M4A").ends_with(".m4a"));
        assert!(dateiname("https://a.example/x.sh").ends_with(".mp3"));
        assert!(!name_ok("../../etc/passwd") && !name_ok("index.json"));
    }

    #[test]
    fn only_what_may_be_kept() {
        let ard = Episode { id: "ard:1".into(), url: "https://a.example/s.mp3".into(), ..Episode::default() };
        assert!(ladbar(&ard).is_none(), "ohne Freigabe nur hören");
        let frei = Episode { download: "https://a.example/d.mp3".into(), ..ard.clone() };
        assert_eq!(ladbar(&frei), Some("https://a.example/d.mp3"));
        assert!(ladbar(&Episode { until: 5, ..frei }).is_none(), "nicht mehr online");
        assert!(ladbar(&Episode { url: "spotify:episode:x".into(), ..Episode::default() }).is_none());
    }

    #[tokio::test]
    async fn newest_come_and_old_ones_go() {
        let host = server().await;
        let (o, config) = neu("neueste");
        let item = |n: u8| -> MediaItem {
            serde_json::from_value(json!({"id":"p","title":"P","category":"other","source":{"kind":"podcast","feed":"https://a.example/feed"},"options":{"offline":n}})).unwrap()
        };
        let show = |from: u32| Show { title: "P".into(), image: String::new(), episodes: (1..=from).rev().map(|n| folge(n, &host)).collect(), gemerkt: false };
        o.sendung_abgleichen(&item(2), &show(4));
        assert_eq!(o.status(None)["queued"], 2);
        alles_laden(&o).await;
        assert_eq!((o.status(None)["files"].as_u64(), o.status(None)["bytes"].as_u64()), (Some(2), Some(10_000)));
        assert!(o.datei(&folge(4, &host).url).is_some_and(|p| p.is_file()) && o.datei(&folge(2, &host).url).is_none());

        // eine von Hand gemerkte bleibt, auch wenn neue kommen
        o.behalten("podcast:a.example/feed", &folge(1, &host), true).unwrap();
        o.sendung_abgleichen(&item(2), &show(5));
        alles_laden(&o).await;
        let da: Vec<bool> = (1..=5).map(|n| o.datei(&folge(n, &host).url).is_some()).collect();
        assert_eq!(da, [true, false, false, true, true]);

        // nach einem Neustart noch da; unbekannte Dateien verschwinden, fremde Namen nicht
        let neu_da = Offline::new(&config, reqwest::Client::new());
        assert_eq!(neu_da.status(Some("podcast:a.example/feed"))["files"], 3);
        let ordner = config.data_dir.join("podcasts");
        std::fs::write(ordner.join(dateiname("https://weg.example/x.mp3")), "x").unwrap();
        std::fs::write(ordner.join("notiz.txt"), "x").unwrap();
        neu_da.aufraeumen();
        assert!(!ordner.join(dateiname("https://weg.example/x.mp3")).exists() && ordner.join("notiz.txt").exists());

        // ohne Bibliothek (fehlt gerade) wird nichts gelöscht; ohne die Sendung gehen alle
        neu_da.alle_abgleichen().await;
        assert_eq!(neu_da.status(None)["files"], 3);
        std::fs::write(config.media_file(), r#"{"items":[]}"#).unwrap();
        neu_da.alle_abgleichen().await;
        assert_eq!(neu_da.status(None)["files"], 0);
        let _ = std::fs::remove_dir_all(&config.data_dir);
    }

    #[tokio::test]
    async fn bad_answers_leave_nothing_behind() {
        let host = server().await;
        let (o, config) = neu("fehler");
        o.behalten("x", &Episode { url: format!("{host}/text"), ..Episode::default() }, true).unwrap();
        alles_laden(&o).await;
        assert_eq!((o.status(None)["files"].as_u64(), o.status(None)["error"].as_str()), (Some(0), Some("Eine Folge ließ sich nicht laden")));
        assert!(std::fs::read_dir(config.data_dir.join("podcasts")).unwrap().next().is_none());
        // eine unlesbare Liste: nichts wegräumen
        std::fs::write(config.data_dir.join("podcasts").join("index.json"), "{kaputt").unwrap();
        let name = config.data_dir.join("podcasts").join(dateiname("https://a.example/x.mp3"));
        std::fs::write(&name, "x").unwrap();
        Offline::new(&config, reqwest::Client::new()).aufraeumen();
        assert!(name.exists());
        let _ = std::fs::remove_dir_all(&config.data_dir);
    }

    /// Unlesbare Liste, dann ein neuer Download (schreibt eine neue Liste) und ein Neustart: Die alten Dateien bleiben
    #[tokio::test]
    async fn kaputte_liste_ueberlebt_neustart() {
        let host = server().await;
        let (_, config) = neu("neustart");
        let ordner = config.data_dir.join("podcasts");
        std::fs::create_dir_all(&ordner).unwrap();
        std::fs::write(ordner.join("index.json"), "{kaputt").unwrap();
        let alt = ordner.join(dateiname("https://a.example/alt.mp3"));
        std::fs::write(&alt, "x").unwrap();
        let o = Offline::new(&config, reqwest::Client::new());
        o.behalten("x", &folge(1, &host), true).unwrap();
        alles_laden(&o).await;
        o.aufraeumen();
        assert!(alt.exists(), "vor dem Neustart geschützt");
        let o = Offline::new(&config, reqwest::Client::new());
        o.aufraeumen();
        assert!(alt.exists(), "nach dem Neustart geschützt");
        // der neue Download ist weiter da, Liegengebliebenes ohne Schutz wird aufgeräumt
        assert_eq!(o.status(None)["files"].as_u64(), Some(1));
        let rest = ordner.join(dateiname("https://a.example/rest.mp3"));
        std::fs::write(&rest, "x").unwrap();
        o.aufraeumen();
        assert!(!rest.exists() && alt.exists());
        assert!(ordner.join("index-unlesbar.json").exists());
        let _ = std::fs::remove_dir_all(&config.data_dir);
    }

    /// Ein Lesefehler (hier: index.json ist ein Ordner) ist nicht „keine Liste“: nichts wegräumen
    #[test]
    fn lesefehler_der_liste_loescht_nichts() {
        let (_, config) = neu("lesefehler");
        let ordner = config.data_dir.join("podcasts");
        std::fs::create_dir_all(ordner.join("index.json")).unwrap();
        let alt = ordner.join(dateiname("https://a.example/alt.mp3"));
        std::fs::write(&alt, "x").unwrap();
        Offline::new(&config, reqwest::Client::new()).aufraeumen();
        assert!(alt.exists());
        let _ = std::fs::remove_dir_all(&config.data_dir);
    }

    /// Die Eltern sehen geschützte Dateien und können sie löschen
    #[test]
    fn geschuetzte_sehen_und_loeschen() {
        let (_, config) = neu("geschuetzt-weg");
        let ordner = config.data_dir.join("podcasts");
        std::fs::create_dir_all(&ordner).unwrap();
        std::fs::write(ordner.join("index.json"), "{kaputt").unwrap();
        let alt = ordner.join(dateiname("https://a.example/alt.mp3"));
        std::fs::write(&alt, "xyz").unwrap();
        let o = Offline::new(&config, reqwest::Client::new());
        assert_eq!((o.status(None)["protected"].as_u64(), o.status(None)["protected_bytes"].as_u64()), (Some(1), Some(3)));
        assert_eq!(o.geschuetzte_loeschen().unwrap(), 1);
        assert!(!alt.exists() && !ordner.join(GESCHUETZT).exists());
        assert_eq!(Offline::new(&config, reqwest::Client::new()).status(None)["protected"].as_u64(), Some(0));
        let _ = std::fs::remove_dir_all(&config.data_dir);
    }

    /// Einmal nicht lesbar, beim nächsten Start wieder: Die gemerkte Folge gehört wieder zu ihrer Sendung, „Ältere
    /// Folgen löschen“ lässt sie liegen
    #[tokio::test]
    async fn einmaliger_lesefehler_loescht_keine_gemerkte() {
        let host = server().await;
        let (o, config) = neu("einmalig");
        o.behalten("x", &folge(1, &host), true).unwrap();
        alles_laden(&o).await;
        let ordner = config.data_dir.join("podcasts");
        let liste = ordner.join("index.json");
        std::fs::rename(&liste, ordner.join("beiseite")).unwrap();
        std::fs::create_dir_all(&liste).unwrap();
        let _ = Offline::new(&config, reqwest::Client::new());
        std::fs::remove_dir(&liste).unwrap();
        std::fs::rename(ordner.join("beiseite"), &liste).unwrap();
        let o = Offline::new(&config, reqwest::Client::new());
        assert_eq!((o.status(None)["files"].as_u64(), o.status(None)["protected"].as_u64()), (Some(1), Some(0)));
        o.geschuetzte_loeschen().unwrap();
        let datei = ordner.join(dateiname(&folge(1, &host).url));
        assert!(datei.exists());
        let _ = std::fs::remove_dir_all(&config.data_dir);
    }

    /// Lesefehler beim Start, die Liste ist danach wieder lesbar: Der nächste Download überschreibt sie nicht, sondern
    /// arbeitet sie ein (die gemerkte Folge bleibt gemerkt)
    #[tokio::test]
    async fn gute_liste_wird_nicht_ueberschrieben() {
        let host = server().await;
        let (o, config) = neu("nachlesen");
        o.behalten("x", &folge(1, &host), true).unwrap();
        alles_laden(&o).await;
        let ordner = config.data_dir.join("podcasts");
        let liste = ordner.join("index.json");
        std::fs::rename(&liste, ordner.join("beiseite")).unwrap();
        std::fs::create_dir_all(&liste).unwrap();
        let o = Offline::new(&config, reqwest::Client::new());
        assert_eq!(o.status(None)["files"].as_u64(), Some(0));
        // (die Karte liest wieder)
        std::fs::remove_dir(&liste).unwrap();
        std::fs::rename(ordner.join("beiseite"), &liste).unwrap();
        o.behalten("x", &folge(2, &host), false).unwrap();
        alles_laden(&o).await;
        assert_eq!((o.status(None)["files"].as_u64(), o.status(None)["protected"].as_u64()), (Some(2), Some(0)));
        let o = Offline::new(&config, reqwest::Client::new());
        assert_eq!(o.status(None)["files"].as_u64(), Some(2));
        let _ = std::fs::remove_dir_all(&config.data_dir);
    }

    /// Lesefehler beim Start, die Liste ist danach wieder lesbar: „Ältere Folgen löschen“ liest sie vorher nach und
    /// lässt die gemerkte Folge liegen
    #[tokio::test]
    async fn loeschen_liest_die_liste_nach() {
        let host = server().await;
        let (o, config) = neu("nachlesen-loeschen");
        o.behalten("x", &folge(1, &host), true).unwrap();
        alles_laden(&o).await;
        let ordner = config.data_dir.join("podcasts");
        let liste = ordner.join("index.json");
        std::fs::rename(&liste, ordner.join("beiseite")).unwrap();
        std::fs::create_dir_all(&liste).unwrap();
        let o = Offline::new(&config, reqwest::Client::new());
        std::fs::remove_dir(&liste).unwrap();
        std::fs::rename(ordner.join("beiseite"), &liste).unwrap();
        assert_eq!(o.geschuetzte_loeschen().unwrap(), 0);
        assert!(ordner.join(dateiname(&folge(1, &host).url)).exists());
        assert_eq!(o.status(None)["files"].as_u64(), Some(1));
        let _ = std::fs::remove_dir_all(&config.data_dir);
    }

    /// Eine unlesbare Schutzliste schützt weiter alles
    #[test]
    fn kaputte_schutzliste_loescht_nichts() {
        let (_, config) = neu("schutzliste");
        let ordner = config.data_dir.join("podcasts");
        std::fs::create_dir_all(&ordner).unwrap();
        std::fs::write(ordner.join("index.json"), "{}").unwrap();
        std::fs::write(ordner.join(GESCHUETZT), "[kaputt").unwrap();
        let alt = ordner.join(dateiname("https://a.example/alt.mp3"));
        std::fs::write(&alt, "x").unwrap();
        Offline::new(&config, reqwest::Client::new()).aufraeumen();
        assert!(alt.exists());
        // (auch nicht lesbar: ein Ordner an ihrer Stelle)
        std::fs::remove_file(ordner.join(GESCHUETZT)).unwrap();
        std::fs::create_dir_all(ordner.join(GESCHUETZT)).unwrap();
        Offline::new(&config, reqwest::Client::new()).aufraeumen();
        assert!(alt.exists());
        let _ = std::fs::remove_dir_all(&config.data_dir);
    }
}
