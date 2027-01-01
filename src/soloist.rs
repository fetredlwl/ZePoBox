//! Spotify über Spotify Soloist, den offiziellen Connect-Player ohne Oberfläche.
//!
//! Die Box lädt Soloist selbst von Spotify (weitergeben dürfen wir es nicht), startet es mit dem
//! Schlüssel der Eltern und steuert es über seine WebSocket-Schnittstelle. Ein Build läuft 90 Tage;
//! danach beendet sich Soloist mit Code 10. Vorher holt die Box einen neuen (`erneuern`).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::process::{Child, Command};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_tungstenite::tungstenite::Message;

mod erneuern;
mod internet;
pub use erneuern::{anmeldung_vergessen, set_spielt};

use crate::titel::Platz;
use crate::diagnose::{self, ereignis::{AnmeldungWie, Ereignis as D, Haengt, Rueckweg, SoloistStatus, SprungEnde, SprungWeg, SprungWeite, StummWo}};
use crate::player::{EngineEvent, EngineKind, Events, NowPlaying, SpotifyCmd, SpotifyState, Status, now_ms};

/// Exit-Code von Soloist, wenn der Build abgelaufen ist
pub(crate) const EXIT_EXPIRED: i32 = 10;
/// Auch der frisch geladene Build ist abgelaufen: erst nach so langer Zeit wieder laden
const FRISCH_ABGELAUFEN: Duration = Duration::from_secs(3600);
/// Ohne Antwort von Soloist auf „play“: nach so langer Zeit einmal wiederholen, dann neu starten
const ANTWORT_MAX_MS: u64 = 10_000;
/// Nach einem Neustart wegen „keine Antwort“ den Wunsch nur so lange noch nachholen
const NACHHOLEN_MAX: Duration = Duration::from_secs(60);
/// Von selbst weiterspielen nach einem Neustart höchstens einmal in dieser Zeit (sonst hinge es im Kreis)
const WEITER_ABSTAND: Duration = Duration::from_secs(300);
/// Wächter: so lange darf Soloist schweigen, bis die Box nachfragt (beim Spielen, sonst), und so lange auf Antwort warten
const STILL_SPIELT: Duration = Duration::from_secs(10);
const STILL_SONST: Duration = Duration::from_secs(60);
const STUMM_MAX: Duration = Duration::from_secs(20);
/// Die Warteschlange füllt sich erst nach dem Start: so lange nach „play“ fragt die Box noch einmal nach allen Titeln
const LISTE_FRAGEN_MS: [u64; 4] = [2_000, 5_000, 12_000, 30_000];
/// Rückgabe von `run_once`: die Box hat Soloist selbst beendet, gleich wieder starten
const EXIT_GEWOLLT: i32 = -1;
/// Lief Soloist so lange, zählt der nächste Absturz wieder als der erste
const LIEF_GUT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone)]
pub struct Settings {
    pub device_name: String,
    pub binary: PathBuf,
    pub key_file: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub auto_update: bool,
}

#[derive(Clone)]
pub struct SpotifyHandle {
    tx: UnboundedSender<SpotifyCmd>,
}

impl SpotifyHandle {
    pub fn send(&self, cmd: SpotifyCmd) {
        let _ = self.tx.send(cmd);
    }

    /// Für den Ersatz-Abspieler am PC (sim.rs)
    pub fn from_sender(tx: UnboundedSender<SpotifyCmd>) -> SpotifyHandle {
        SpotifyHandle { tx }
    }
}

pub fn spawn(settings: Settings, events: Events, http: reqwest::Client) -> SpotifyHandle {
    let (tx, rx) = unbounded_channel();
    let erneuern = std::sync::Arc::new(erneuern::Erneuern::neu(http, settings.binary.clone(), settings.data_dir.clone()));
    tokio::spawn(supervise(settings, events, erneuern, rx));
    SpotifyHandle { tx }
}

fn state(events: &Events, s: SpotifyState) {
    let _ = events.send(EngineEvent::Spotify(s));
}

fn error(events: &Events, text: impl Into<String>) {
    let _ = events.send(EngineEvent::Error(EngineKind::Spotify, text.into()));
}

/// Hält Soloist am Laufen: laden, starten, verbinden, bei Absturz neu
async fn supervise(settings: Settings, events: Events, erneuern: std::sync::Arc<erneuern::Erneuern>, mut rx: UnboundedReceiver<SpotifyCmd>) {
    let mut backoff = Duration::from_secs(2);
    // Code 10 kam: Es braucht einen neuen Build. Und: Der jetzige ist gerade erst geladen
    let (mut abgelaufen, mut frisch, mut abgelaufen_vermerkt) = (false, false, false);
    let mut ohne_schluessel = false;
    // Nach einem Neustart: den Abspiel-Wunsch nachholen
    let mut nachholen: Option<(SpotifyCmd, std::time::Instant)> = None;
    let mut zuletzt_nachgeholt: Option<std::time::Instant> = None;
    let mut rettung = Rettung::default();
    erneuern.tausch_beenden().await;
    if settings.auto_update {
        erneuern.beim_start().await;
    }
    loop {
        // Schlüssel
        let key = match std::fs::read_to_string(&settings.key_file) {
            Ok(k) if !k.trim().is_empty() => k.trim().to_string(),
            _ => {
                state(&events, SpotifyState::NoKey);
                if !std::mem::replace(&mut ohne_schluessel, true) {
                    diagnose::ereignis(D::SoloistKeinSchluessel);
                }
                if wait_or_drain(&mut rx, &events, Duration::from_secs(10), "Spotify ist noch nicht eingerichtet", &mut nachholen).await {
                    return;
                }
                continue;
            }
        };
        ohne_schluessel = false;

        // Programm
        state(&events, SpotifyState::Starting);
        if settings.auto_update && (abgelaufen || !settings.binary.exists()) {
            // (klappt es nicht, versucht es die Box erst noch einmal mit dem alten: Vielleicht ging nur die Uhr falsch)
            abgelaufen = false;
            match erneuern.beschaffen().await {
                Ok(von_spotify) => {
                    log::info!("Soloist liegt in {}", settings.binary.display());
                    (frisch, backoff) = (von_spotify, Duration::from_secs(2));
                }
                Err(e) => {
                    state(&events, SpotifyState::Broken(format!("Soloist nicht geladen: {e:#}")));
                    if wait_or_drain(&mut rx, &events, backoff, "Spotify startet noch", &mut nachholen).await {
                        return;
                    }
                    backoff = (backoff * 2).min(Duration::from_secs(300));
                    continue;
                }
            }
        }
        if !settings.binary.exists() {
            state(&events, SpotifyState::Broken(format!("{} fehlt", settings.binary.display())));
            if wait_or_drain(&mut rx, &events, Duration::from_secs(30), "Spotify ist nicht da", &mut nachholen).await {
                return;
            }
            continue;
        }

        // Erst mit Internet: Ohne bliebe Soloist abgemeldet
        rettung.blind = false;
        if !erneuern.internet.da().await {
            state(&events, SpotifyState::OhneInternet);
            rettung.ohne_internet();
            let (mut wie, max) = (None, erneuern.internet.spaetestens(rettung.blind_ging));
            let warten = async { wie = Some(erneuern.internet.bis_da(Some(max)).await) };
            if warten_auf(&mut rx, &events, warten, "Spotify wartet auf das Internet", &mut nachholen).await {
                return;
            }
            // (None: Die Eltern wollen einen Neustart oder haben einen neuen Schlüssel eingetragen)
            let Some(da) = wie else { continue };
            if !da {
                log::warn!("Das Netz steht, Spotify scheint nicht erreichbar: Soloist startet trotzdem");
                rettung.blind = true;
                erneuern.vor_start_ohne_internet().await;
            }
            state(&events, SpotifyState::Starting);
        }

        // Starten und verbinden
        let wunsch = nachholen.take().filter(|(_, at)| at.elapsed() < NACHHOLEN_MAX).map(|(c, _)| c);
        if wunsch.is_some() {
            zuletzt_nachgeholt = Some(std::time::Instant::now());
        }
        let start = std::time::Instant::now();
        let ergebnis = run_once(&settings, &erneuern, &key, &events, &mut rx, wunsch, &mut nachholen, &mut rettung).await;
        if nachholen.is_some() && zuletzt_nachgeholt.is_some_and(|t| t.elapsed() < WEITER_ABSTAND) {
            // Es hing gleich wieder: nicht im Kreis neu starten, sondern sagen, dass es nicht geht
            nachholen = None;
            let _ = events.send(EngineEvent::Now(EngineKind::Spotify, NowPlaying::default()));
            error(&events, "Spotify hängt trotz Neustart");
        }
        if start.elapsed() >= LIEF_GUT {
            (backoff, frisch) = (Duration::from_secs(2), false);
        }
        match ergebnis {
            Ok(Some(EXIT_EXPIRED)) if erneuern.abgelaufen_auf_probe().await => {
                if wait_or_drain(&mut rx, &events, backoff, "Spotify startet neu", &mut nachholen).await {
                    return;
                }
                continue;
            }
            Ok(Some(EXIT_EXPIRED)) => {
                if !std::mem::replace(&mut abgelaufen_vermerkt, true) {
                    diagnose::ereignis(D::SoloistAbgelaufen);
                }
                log::warn!("Soloist-Build abgelaufen");
                abgelaufen = true;
                if frisch || !settings.auto_update {
                    state(&events, SpotifyState::Broken("Soloist ist abgelaufen".into()));
                    if wait_or_drain(&mut rx, &events, FRISCH_ABGELAUFEN, "Spotify geht gerade nicht", &mut nachholen).await {
                        return;
                    }
                }
                continue;
            }
            Ok(Some(EXIT_GEWOLLT)) => {
                if rx.is_closed() || wait_or_drain(&mut rx, &events, Duration::from_secs(1), "Spotify startet neu", &mut nachholen).await {
                    return;
                }
                continue;
            }
            Ok(code) => log::warn!("Soloist beendet (Code {code:?})"),
            Err(e) => {
                log::warn!("Soloist: {e:#}");
                state(&events, SpotifyState::Broken(format!("{e:#}")));
            }
        }
        if rx.is_closed() {
            return;
        }
        let warten = if nachholen.is_some() { Duration::from_secs(1) } else { backoff };
        if wait_or_drain(&mut rx, &events, warten, "Spotify startet neu", &mut nachholen).await {
            return;
        }
        backoff = (backoff * 2).min(Duration::from_secs(120));
    }
}

/// Wartet; Befehle in der Zeit werden mit einer Meldung beantwortet. true = Box beendet sich.
/// Ein neuer Start oder Pause (z. B., weil jetzt Radio läuft) verwirft einen nachzuholenden Wunsch, ein Tipp ändert ihn.
async fn wait_or_drain(rx: &mut UnboundedReceiver<SpotifyCmd>, events: &Events, wait: Duration, why: &str, nachholen: &mut Option<(SpotifyCmd, std::time::Instant)>) -> bool {
    warten_auf(rx, events, tokio::time::sleep(wait), why, nachholen).await
}

async fn warten_auf(rx: &mut UnboundedReceiver<SpotifyCmd>, events: &Events, worauf: impl Future<Output = ()>, why: &str, nachholen: &mut Option<(SpotifyCmd, std::time::Instant)>) -> bool {
    tokio::pin!(worauf);
    loop {
        tokio::select! {
            _ = &mut worauf => return false,
            cmd = rx.recv() => {
                match cmd {
                    None => return true,
                    Some(SpotifyCmd::Play { .. } | SpotifyCmd::Weiter { .. }) => {
                        *nachholen = None;
                        error(events, why);
                    }
                    Some(SpotifyCmd::Restart(_)) => {
                        *nachholen = None;
                        return false;
                    }
                    Some(c) if wunsch_aendern(&c, nachholen) => noch_einmal_tippen(events),
                    Some(_) => {}
                }
            }
        }
    }
}

/// Die Box war angemeldet und ist es nicht mehr, obwohl das Internet da ist: wenige Neustarts mit wachsendem Abstand, nie im Kreis
#[derive(Default)]
struct Rettung {
    /// So viele Neustarts deswegen
    stufe: usize,
    /// Keiner half: Schluss bis zum nächsten Einschalten
    am_ende: bool,
    /// Das Internet fehlte; wie es danach mit der Anmeldung ging, steht noch aus
    ohne_internet: bool,
    /// Gestartet, obwohl das Internet zu fehlen schien
    blind: bool,
    /// Das ging gut: Die Prüfung irrt sich wohl
    blind_ging: bool,
    /// Beim letzten Neustart lag die gesicherte Anmeldung wieder da
    gesichert: bool,
    angemeldet_seit: Option<Instant>,
    /// War angemeldet, und dass es nicht mehr so ist, steht noch nicht in der Diagnose
    war_angemeldet: bool,
}

impl Rettung {
    fn ohne_internet(&mut self) {
        if !std::mem::replace(&mut self.ohne_internet, true) {
            diagnose::ereignis(D::SoloistOhneInternet);
        }
    }

    fn angemeldet(&mut self) {
        if self.angemeldet_seit.is_some() {
            return;
        }
        self.angemeldet_seit = Some(Instant::now());
        self.blind_ging |= self.blind;
        self.war_angemeldet = true;
        if std::mem::take(&mut self.ohne_internet) || self.stufe > 0 {
            let wie = match (self.gesichert, self.stufe) {
                (true, _) => AnmeldungWie::Gesichert,
                (_, 0) => AnmeldungWie::VonSelbst,
                _ => AnmeldungWie::Neustart,
            };
            diagnose::ereignis(D::SoloistWiederDa { wie, blind: self.blind });
        }
    }

    /// (nur wer lange angemeldet war, bekommt neue Versuche: sonst ginge es mit jeder kurzen Anmeldung von vorn los)
    fn abgemeldet(&mut self) {
        if self.angemeldet_seit.take().is_some_and(|t| t.elapsed() >= LIEF_GUT) {
            (self.stufe, self.am_ende, self.gesichert) = (0, false, false);
        }
    }
}

/// Abgemeldet: Was es inzwischen Neues gibt
enum Schritt {
    /// Ist das Internet da?
    Internet(bool),
    /// Lange genug abgemeldet, und das Internet ist da
    Faellig,
}

type Naechster = std::pin::Pin<Box<dyn Future<Output = Schritt> + Send>>;

/// Abgemeldet: worauf die Box jetzt wartet. `internet`: soweit bekannt. `warten`: So lange bekommt Soloist noch selbst Zeit
fn naechster_schritt(erneuern: &std::sync::Arc<erneuern::Erneuern>, internet: Option<bool>, warten: Option<Duration>) -> Naechster {
    let e = erneuern.clone();
    Box::pin(async move {
        match (internet, warten) {
            (None, _) => Schritt::Internet(e.internet.da().await),
            (Some(false), _) => {
                e.internet.bis_da(None).await;
                Schritt::Internet(true)
            }
            (Some(true), Some(warten)) => {
                tokio::time::sleep(warten).await;
                if e.internet.da().await { Schritt::Faellig } else { Schritt::Internet(false) }
            }
            (Some(true), None) => std::future::pending().await,
        }
    })
}

/// Soloist ist beendet: Code, Signal und Laufzeit für die Diagnose
fn beendet(status: std::process::ExitStatus, start: std::time::Instant) -> Option<i32> {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal = None;
    diagnose::ereignis(D::SoloistEnde { code: status.code(), signal, laufzeit_s: start.elapsed().as_secs() });
    status.code()
}

/// Von selbst schiefgegangen? (0: gewollt, 10: abgelaufen; beim Ausschalten kommen Signale von außen)
fn abgestuerzt(status: &std::process::ExitStatus) -> bool {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(status) {
        // (SIGILL, SIGABRT, SIGBUS, SIGFPE, SIGSEGV)
        return [4, 6, 7, 8, 11].contains(&signal);
    }
    !matches!(status.code(), Some(0 | EXIT_EXPIRED))
}

/// Startet Soloist einmal und steuert es, bis es endet. Ergebnis: sein Exit-Code
#[allow(clippy::too_many_arguments)]
async fn run_once(
    settings: &Settings,
    erneuern: &std::sync::Arc<erneuern::Erneuern>,
    key: &str,
    events: &Events,
    rx: &mut UnboundedReceiver<SpotifyCmd>,
    wunsch: Option<SpotifyCmd>,
    nachholen: &mut Option<(SpotifyCmd, std::time::Instant)>,
    rettung: &mut Rettung,
) -> anyhow::Result<Option<i32>> {
    std::fs::create_dir_all(&settings.data_dir)?;
    std::fs::create_dir_all(&settings.cache_dir)?;
    let port_file = settings.data_dir.join("ws.port");
    let addr_file = settings.data_dir.join("ws.addr");
    let _ = std::fs::remove_file(&port_file);
    let _ = std::fs::remove_file(&addr_file);

    let mut child = Command::new(&settings.binary)
        .arg("--device-name")
        .arg(&settings.device_name)
        .arg("--api-key")
        .arg(key)
        .arg("--data-dir")
        .arg(&settings.data_dir)
        .arg("--cache-dir")
        .arg(&settings.cache_dir)
        .arg("--initial-volume")
        .arg("100")
        .arg("--ws")
        .arg("127.0.0.1:0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let start = std::time::Instant::now();
    diagnose::ereignis(D::SoloistStart);
    crate::startzeiten::marke(crate::startzeiten::Marke::SoloistStart);
    forward_output(&mut child);

    // Auf die Adresse der Schnittstelle warten
    let mut url = None;
    for _ in 0..100 {
        if let Some(status) = child.try_wait()? {
            if abgestuerzt(&status) {
                erneuern.fehlschlag(Rueckweg::Absturz).await;
            }
            return Ok(beendet(status, start));
        }
        if let (Ok(addr), Ok(port)) = (std::fs::read_to_string(&addr_file), std::fs::read_to_string(&port_file)) {
            let (addr, port) = (addr.trim(), port.trim());
            if !port.is_empty() {
                let host = if addr.is_empty() || addr == "0.0.0.0" { "127.0.0.1" } else { addr };
                url = Some(format!("ws://{host}:{port}"));
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let Some(url) = url else {
        diagnose::ereignis(D::SoloistKeineWsAdresse);
        let _ = child.kill().await;
        erneuern.fehlschlag(Rueckweg::KeineAdresse).await;
        anyhow::bail!("Soloist meldet keine WebSocket-Adresse");
    };
    diagnose::ereignis(D::SoloistWsAdresse { ms: start.elapsed().as_millis() as u64 });
    log::info!("Soloist läuft, verbinde mit {url}");

    let mut session = Session::new(events.clone());
    // (ein nachgeholter Wunsch ist kein zweiter Tipp)
    let nachgeholt = wunsch.is_some();
    session.nachholen = wunsch;
    // (was kam, während die Verbindung weg war)
    let mut wartend: VecDeque<SpotifyCmd> = VecDeque::new();
    // So lange lief ein Lied voran, und wo es zuletzt stand
    let (mut gelaufen, mut stand) = (0, 0);
    let mut nachsehen = tokio::time::interval(Duration::from_secs(1));
    let mut fertig = false;
    rettung.abgemeldet();
    // (die ersten beiden Neustarts helfen am ehesten: So lange heißt es „startet noch“)
    let hilft = |r: &Rettung| !r.am_ende && erneuern.darf_neu_anmelden();
    session.hilft = hilft(rettung) && rettung.stufe < 2;
    let mut schritt: Option<Naechster> = None;
    loop {
        let (ws, _) = match tokio_tungstenite::connect_async(url.as_str()).await {
            Ok(ok) => ok,
            Err(e) => {
                log::warn!("Soloist-Verbindung: {e}");
                while let Ok(c) = rx.try_recv() {
                    wartend.push_back(c);
                }
                session.noch_getrennt(&wartend);
                if !fertig && erneuern.nachsehen(false, false, start.elapsed()).await.is_err() {
                    let _ = child.kill().await;
                    session.wunsch_retten(nachholen);
                    neuestes(&mut wartend, nachholen, events);
                    return Ok(None);
                }
                tokio::select! {
                    status = child.wait() => {
                        let status = status?;
                        if !session.logged_in && abgestuerzt(&status) {
                            erneuern.fehlschlag(Rueckweg::Absturz).await;
                        }
                        let code = beendet(status, start);
                        session.nach_absturz(code, nachholen);
                        neuestes(&mut wartend, nachholen, events);
                        return Ok(code);
                    }
                    _ = tokio::time::sleep(Duration::from_secs(1)) => continue,
                }
            }
        };
        diagnose::ereignis(D::SoloistWsVerbunden);
        crate::startzeiten::marke(crate::startzeiten::Marke::SoloistDa);
        let (mut sink, mut stream) = ws.split();
        while let Ok(c) = rx.try_recv() {
            wartend.push_back(c);
        }
        if wartend.iter().any(|c| matches!(c, SpotifyCmd::Play { .. } | SpotifyCmd::Weiter { .. } | SpotifyCmd::Resume)) {
            crate::system::TON.warten().await;
        }
        let mut offen = senden(&mut sink, session.verbunden(&mut wartend)).await;
        while offen.is_empty() {
            if session.logged_in {
                rettung.angemeldet();
                schritt = None;
            } else if schritt.is_none() {
                rettung.abgemeldet();
                let darf = hilft(rettung);
                if session.hilft && !darf {
                    session.hilft = false;
                    session.abgemeldet_zeigen();
                }
                // (hilft sich die Box nicht selbst, etwa nach dem Trennen: gleich in die Diagnose. Auf Probe entscheidet `erneuern`)
                let ohne_hilfe = rettung.war_angemeldet && session.abgemeldet_gemeldet && !erneuern.auf_probe();
                let warten = (darf || ohne_hilfe).then(|| *erneuern.internet.warten.get(rettung.stufe).filter(|_| darf).unwrap_or(&erneuern.internet.warten[0]));
                schritt = Some(naechster_schritt(erneuern, session.internet, warten));
            }
            tokio::select! {
                neues = async { schritt.as_mut().unwrap().await }, if schritt.is_some() => {
                    schritt = None;
                    match neues {
                        Schritt::Internet(da) => {
                            if !da {
                                rettung.ohne_internet();
                            }
                            session.internet = Some(da);
                            session.abgemeldet_zeigen();
                        }
                        // (spielt noch etwas, fehlt die Anmeldung wohl nicht wirklich)
                        Schritt::Faellig if session.now.status == Status::Playing => {}
                        Schritt::Faellig if rettung.stufe >= erneuern.internet.warten.len() || !hilft(rettung) => {
                            log::warn!("Spotify bleibt abgemeldet, nach {} Neustarts", rettung.stufe);
                            rettung.am_ende |= hilft(rettung);
                            (rettung.ohne_internet, rettung.war_angemeldet) = (false, false);
                            diagnose::ereignis(D::SoloistWiederDa { wie: AnmeldungWie::Nicht, blind: rettung.blind });
                            #[cfg(test)]
                            erneuern.internet.probe.aufgegeben.fetch_add(1, Ordering::SeqCst);
                        }
                        Schritt::Faellig => {
                            rettung.stufe += 1;
                            log::warn!("Spotify ist abgemeldet, obwohl das Internet da ist: Neustart {}", rettung.stufe);
                            diagnose::ereignis(D::SoloistNeustart { grund: crate::diagnose::ereignis::Neustart::Abgemeldet });
                            let _ = child.kill().await;
                            // (half die gesicherte nicht, kommt die jetzige zurück: Vielleicht war nur Spotify gestört)
                            if rettung.stufe == 2 || rettung.gesichert {
                                rettung.gesichert = erneuern.anmeldung_wechseln().await && !rettung.gesichert;
                            }
                            state(events, SpotifyState::Starting);
                            session.wunsch_retten(nachholen);
                            neuestes(&mut wartend, nachholen, events);
                            return Ok(Some(EXIT_GEWOLLT));
                        }
                    }
                }
                status = child.wait() => {
                    state(events, SpotifyState::Starting);
                    let status = status?;
                    if !session.logged_in && abgestuerzt(&status) {
                        erneuern.fehlschlag(Rueckweg::Absturz).await;
                    }
                    let code = beendet(status, start);
                    session.nach_absturz(code, nachholen);
                    neuestes(&mut wartend, nachholen, events);
                    return Ok(code);
                }
                msg = stream.next() => match msg {
                    Some(Ok(Message::Text(text))) => {
                        offen = senden(&mut sink, session.on_message(text.as_str())).await;
                    }
                    Some(Ok(Message::Close(_))) => { diagnose::ereignis(D::SoloistWsGetrennt { wie: crate::diagnose::ereignis::WsEnde::Close }); break; }
                    None => { diagnose::ereignis(D::SoloistWsGetrennt { wie: crate::diagnose::ereignis::WsEnde::Ende }); break; }
                    // (Pong auf die Nachfrage des Wächters)
                    Some(Ok(_)) => session.lebt(),
                    Some(Err(e)) => {
                        log::warn!("Soloist-Verbindung: {e}");
                        diagnose::ereignis(D::SoloistWsGetrennt { wie: crate::diagnose::ereignis::WsEnde::Fehler });
                        break;
                    }
                },
                cmd = naechster(&mut wartend, rx) => match cmd {
                    None => { let _ = child.kill().await; return Ok(Some(0)); }
                    Some(SpotifyCmd::Restart(grund)) => {
                        log::info!("Soloist startet neu ({grund:?})");
                        diagnose::ereignis(D::SoloistNeustart { grund });
                        let _ = child.kill().await;
                        state(events, SpotifyState::Starting);
                        return Ok(Some(EXIT_GEWOLLT));
                    }
                    Some(cmd) => {
                        if matches!(cmd, SpotifyCmd::Play { .. } | SpotifyCmd::Weiter { .. } | SpotifyCmd::Resume) {
                            crate::system::TON.warten().await;
                        }
                        offen = senden(&mut sink, session.befehl(cmd)).await;
                    }
                },
                _ = nachsehen.tick(), if !fertig => {
                    let jetzt = session.stelle();
                    let voran = jetzt.saturating_sub(stand);
                    if session.now.status == Status::Playing && !session.stumm() && session.position_anchor.2 > 0.0 && (1..=3_000).contains(&voran) {
                        gelaufen += voran;
                        erneuern.ton().await;
                    }
                    stand = jetzt;
                    match erneuern.nachsehen(session.logged_in, gelaufen >= erneuern::PROBE_TON_MS, start.elapsed()).await {
                        Ok(f) => fertig = f,
                        // (kein schneller neuer Versuch: die üblichen Wartezeiten)
                        Err(()) => {
                            let _ = child.kill().await;
                            state(events, SpotifyState::Starting);
                            session.wunsch_retten(nachholen);
                            neuestes(&mut wartend, nachholen, events);
                            return Ok(None);
                        }
                    }
                }
                _ = tokio::time::sleep(Duration::from_secs(1)), if session.needs_tick() => {
                    offen = senden(&mut sink, session.on_tick()).await;
                    if offen.is_empty() && std::mem::take(&mut session.ping) && let Err(e) = sink.send(Message::Ping(Default::default())).await {
                        senden_scheitert(&e);
                        break;
                    }
                    // Mitten im Lied stehen geblieben: ohne Internet hilft kein Neustart, dann nur abwarten
                    if let Some(stufe) = session.steht_faellig.take() {
                        if !spotify_erreichbar().await {
                            session.steht = None;
                        } else if stufe == 0 {
                            log::warn!("Spotify: ein Titel steht mitten im Lied, lade ihn neu");
                            offen.extend(senden(&mut sink, session.neu_laden()).await);
                        } else {
                            session.tot = Some(Haengt::Steht);
                        }
                    }
                    if let Some(wie) = session.tot.take() {
                        log::warn!("Soloist hängt ({wie:?}), starte neu");
                        diagnose::ereignis(D::SoloistHaengt { wie });
                        diagnose::ereignis(D::SoloistNeustart { grund: crate::diagnose::ereignis::Neustart::Haengt });
                        *nachholen = session.weiter().map(|c| (c, std::time::Instant::now()));
                        let _ = child.kill().await;
                        state(events, SpotifyState::Starting);
                        return Ok(Some(EXIT_GEWOLLT));
                    }
                    if let Some(cmd) = session.neustart.take() {
                        // Soloist antwortet nicht mehr: neu starten und den Wunsch danach nachholen
                        log::warn!("Soloist antwortet nicht, starte neu");
                        diagnose::ereignis(D::SoloistNeustart { grund: crate::diagnose::ereignis::Neustart::KeineAntwort });
                        // (ein gesperrtes Lied beantwortet Soloist; gar keine Antwort liegt nicht am Lied)
                        if session.logged_in && !nachgeholt {
                            erneuern.fehlschlag(Rueckweg::OhneAntwort).await;
                        }
                        *nachholen = Some((cmd, std::time::Instant::now()));
                        let _ = child.kill().await;
                        state(events, SpotifyState::Starting);
                        return Ok(Some(EXIT_GEWOLLT));
                    }
                }
            }
        }
        session.getrennt(offen);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Schickt alles der Reihe nach. Ergebnis: was nicht mehr hinausging, weil die Verbindung weg ist
async fn senden(sink: &mut (impl futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin), out: Vec<Value>) -> Vec<Value> {
    for (n, v) in out.iter().enumerate() {
        if let Err(e) = sink.send(Message::text(v.to_string())).await {
            senden_scheitert(&e);
            return out[n..].to_vec();
        }
    }
    vec![]
}

fn senden_scheitert(e: &tokio_tungstenite::tungstenite::Error) {
    log::warn!("Soloist-Verbindung beim Senden: {e}");
    diagnose::ereignis(D::SoloistWsGetrennt { wie: crate::diagnose::ereignis::WsEnde::Fehler });
}

/// Der nächste Befehl: erst, was ohne Verbindung liegen blieb
async fn naechster(wartend: &mut VecDeque<SpotifyCmd>, rx: &mut UnboundedReceiver<SpotifyCmd>) -> Option<SpotifyCmd> {
    match wartend.pop_front() {
        Some(c) => Some(c),
        None => rx.recv().await,
    }
}

/// Soloist ist aus, und inzwischen kam noch etwas: Es gilt das Neueste, und nur ein Start wird nachgeholt („leiser“ ändert daran
/// nichts)
fn neuestes(wartend: &mut VecDeque<SpotifyCmd>, nachholen: &mut Option<(SpotifyCmd, std::time::Instant)>, events: &Events) {
    let mut sagen = false;
    for c in wartend.drain(..) {
        if matches!(c, SpotifyCmd::Play { .. } | SpotifyCmd::Weiter { .. }) {
            (*nachholen, sagen) = (Some((c, std::time::Instant::now())), false);
        } else {
            sagen = wunsch_aendern(&c, nachholen) || sagen && !ueberholt(&c);
        }
    }
    if sagen {
        noch_einmal_tippen(events);
    }
}

fn wunsch_aendern(c: &SpotifyCmd, nachholen: &mut Option<(SpotifyCmd, std::time::Instant)>) -> bool {
    let (mut wunsch, seit) = nachholen.take().map_or((None, std::time::Instant::now()), |(w, seit)| (Some(w), seit));
    let sagen = wunsch_anpassen(c, &mut wunsch);
    *nachholen = wunsch.map(|w| (w, seit));
    sagen
}

/// Soloist startet gerade neu, danach soll `wunsch` spielen, und jetzt kommt `c`. Ein anderes Lied derselben Playlist tritt an
/// seine Stelle. Eine bloße Nummer oder „Zufall“ zählt in einer Reihenfolge, die es danach nicht mehr gibt: Dann gilt der
/// Wunsch nicht mehr. true = Das Kind muss noch einmal tippen
fn wunsch_anpassen(c: &SpotifyCmd, wunsch: &mut Option<SpotifyCmd>) -> bool {
    let liste = match wunsch {
        Some(SpotifyCmd::Play { uri, track, position_ms, shuffle: false } | SpotifyCmd::Weiter { uri, track, position_ms, .. }) if ist_liste(uri) => Some((uri.clone(), *track, *position_ms)),
        _ => None,
    };
    match (c, liste) {
        (SpotifyCmd::Pause | SpotifyCmd::Restart(_), _) => *wunsch = None,
        (SpotifyCmd::Lied(n, lied) | SpotifyCmd::AlbumLied(n, lied), Some((uri, ..))) => *wunsch = Some(SpotifyCmd::Weiter { uri, track: *n, position_ms: 0, lied: lied.clone() }),
        (SpotifyCmd::Track(_) | SpotifyCmd::AlbumTitel(_) | SpotifyCmd::Lied(..) | SpotifyCmd::AlbumLied(..), _) => {
            *wunsch = None;
            return true;
        }
        (SpotifyCmd::Next, Some((uri, track, _))) => *wunsch = Some(SpotifyCmd::Play { uri, track: track + 1, position_ms: 0, shuffle: false }),
        // (mitten im Lied führt es an dessen Anfang)
        (SpotifyCmd::Prev, Some((_, _, ms))) if ms > 3_000 => {
            if let Some(SpotifyCmd::Play { position_ms, .. } | SpotifyCmd::Weiter { position_ms, .. }) = wunsch {
                *position_ms = 0;
            }
        }
        (SpotifyCmd::Prev, Some((uri, track, _))) => *wunsch = Some(SpotifyCmd::Play { uri, track: track.saturating_sub(1), position_ms: 0, shuffle: false }),
        (SpotifyCmd::Shuffle(an), _) => {
            if let Some(SpotifyCmd::Play { track: 0, position_ms: 0, shuffle, .. }) = wunsch {
                *shuffle = *an;
            }
        }
        _ => {}
    }
    false
}

/// Der Tipp ging beim Neustart von Soloist verloren: es sagen. Der nächste beginnt die Liste neu (`App::titel_waehlen`)
fn noch_einmal_tippen(events: &Events) {
    log::warn!("Spotify: während des Neustarts angetippt, das lässt sich nicht nachholen");
    let _ = events.send(EngineEvent::Now(EngineKind::Spotify, NowPlaying { nicht_geschafft: true, ..NowPlaying::default() }));
}

/// Danach gilt nicht mehr, was vorher spielen sollte
fn ueberholt(c: &SpotifyCmd) -> bool {
    matches!(c, SpotifyCmd::Play { .. } | SpotifyCmd::Weiter { .. } | SpotifyCmd::Pause | SpotifyCmd::Restart(_))
}

/// Ist Spotify im Internet erreichbar? (sonst liegt es nicht an Soloist)
async fn spotify_erreichbar() -> bool {
    crate::app::netz::erreichbar(vec!["api.spotify.com:443".into()], Duration::from_secs(4)).await
}

fn forward_output(child: &mut Child) {
    use tokio::io::{AsyncBufReadExt, BufReader};
    if let Some(out) = child.stdout.take() {
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                log::debug!("soloist: {line}");
                diagnose::meldung(crate::diagnose::ereignis::Herkunft::Soloist, &line);
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                log::info!("soloist: {line}");
                diagnose::meldung(crate::diagnose::ereignis::Herkunft::Soloist, &line);
            }
        });
    }
}

/// Weiterhören ab Titel N: Soloist kann nur „ab dem ersten Titel“. Also leise starten, N-mal
/// weiterspringen, an die Stelle springen und die Lautstärke zurückstellen.
#[derive(Debug)]
struct PendingResume {
    /// So viele Titel fehlen noch
    skips_left: u32,
    position_ms: u64,
    restore_volume: u8,
    started_ms: u64,
    /// Nummer des Titels, zu dem es geht
    ziel: u32,
    /// Kein Titelwechsel gekommen: nach der Warteschlange gefragt, und wie oft schon
    gefragt: bool,
    fragen: u8,
    /// Das Lied, das dort stehen soll (None: nur die Nummer zählt)
    lied: Option<Platz>,
    /// Neuer Versuch nach einem Sprung, der nicht ankam: Kamen dessen Schritte doch noch, stimmt die Zahl nicht. Am Ende nachsehen
    nachsehen: bool,
    /// Das gesuchte Lied läuft schon vor der Stelle `ziel`: Die Warteschlange zeigt, ob es dort noch einmal kommt
    ist_es: bool,
    /// So viele kommende Lieder nannte Soloist dabei schon
    gesehen: usize,
    /// Der Name steht mehrfach in der Liste, oder das ist unklar: Es geht bis `ziel`, gleich welcher Name unterwegs läuft
    nummer_zaehlt: bool,
}

/// Spielt Soloist so lange, ohne den Titelwechsel zu melden, fragt die Box beim Weiterhören nach, wo er ist
const WEITER_FRAGEN_MS: u64 = 3_000;
const WEITER_FRAGEN: u8 = 3;

/// Titel aus der Liste angetippt, das Album ist schon geladen: von hier aus in einem Zug dorthin springen, stumm bis
/// zum Ziel. Ob es angekommen ist, sagt die Warteschlange.
#[derive(Debug)]
struct Sprung {
    ziel: u32,
    /// Das Lied, das dort stehen soll (None: Name unbekannt)
    lied: Option<Platz>,
    restore_volume: u8,
    seit: u64,
    /// Nach der Warteschlange ist gefragt
    gefragt: bool,
    /// Seit dem letzten Titelwechsel so oft gefragt
    fragen: u64,
    /// So oft schon nachgebessert
    versuche: u8,
    /// Soloist hat die Playlist dafür gerade neu geladen: Steht das Lied nicht darin, gibt es dort keins mehr
    neu_geladen: bool,
    /// „Weiterhören“: An diese Stelle im Lied, und fehlt es, spielt das Lied, das jetzt an seinem Platz steht
    weiter: Option<u64>,
    /// So lang war die neu geladene Liste bei der letzten Antwort (wächst sie nicht mehr, ist sie ganz)
    laenge: usize,
    /// „Weiter“ verschob das Ziel hinter das letzte Lied, das die Box kennt
    ueber_den_rand: bool,
}

impl Sprung {
    fn neu(ziel: u32, lied: Option<Platz>, restore_volume: u8, neu_geladen: bool) -> Sprung {
        Sprung { ziel, lied, restore_volume, seit: now_ms(), gefragt: false, fragen: 0, versuche: 0, neu_geladen, weiter: None, laenge: 0, ueber_den_rand: false }
    }
}

/// Was Soloist um das laufende Lied herum nennt, beides in der Reihenfolge der Liste. Es ist nur ein Ausschnitt: Wie viele vorige
/// darin stehen, ist nie die Nummer des Lieds (Rückmeldung 31.12.2026: Ab Lied 21 blieb die Box bei „Lied 21“)
struct Fenster {
    davor: Vec<Platz>,
    danach: Vec<Platz>,
}

impl Fenster {
    fn lesen(v: &Value) -> Fenster {
        let platz = |e: &Value| {
            let item = &e["item"];
            Platz { name: item["decorations"]["identity"]["name"].as_str().or(item["name"].as_str()).unwrap_or("").to_string(), kennung: crate::titel::kennung(item) }
        };
        let liste = |k: &str| -> Vec<Platz> { v[k].as_array().into_iter().flatten().filter(|e| e["source"].as_str() == Some("context")).map(platz).collect() };
        // („previous“ beginnt mit dem zuletzt gespielten Titel)
        let mut davor = liste("previous");
        davor.reverse();
        Fenster { davor, danach: liste("upcoming") }
    }

    /// Steht das laufende Lied an Stelle `p`: So viele Namen passen zur bekannten Liste, und so viele nicht
    fn vergleich(&self, liste: &[Platz], p: usize) -> (usize, usize) {
        let mut mal = (0, 0);
        let hier = [Platz::default()];
        for (n, neu) in self.davor.iter().chain(&hier).chain(&self.danach).enumerate() {
            match liste.get(p - self.davor.len() + n) {
                Some(da) if da.name.is_empty() || neu.name.is_empty() => {}
                Some(da) if da.gleich(neu) => mal.0 += 1,
                Some(_) => mal.1 += 1,
                None => break,
            }
        }
        mal
    }

    /// Wo dieser Ausschnitt ohne Widerspruch in die bekannte Liste passt, am nächsten bei `bei`
    fn suchen(&self, liste: &[Platz], bei: Option<usize>) -> Option<usize> {
        let genannt = self.davor.iter().chain(&self.danach).filter(|p| !p.name.is_empty()).count();
        let passt = (self.davor.len()..=liste.len()).filter_map(|p| match self.vergleich(liste, p) {
            (gleich, 0) if gleich >= genannt.clamp(1, 3) => Some((gleich, p)),
            _ => None,
        });
        let passt: Vec<_> = passt.collect();
        let beste = passt.iter().map(|x| x.0).max()?;
        let mut beste = passt.into_iter().filter(|x| x.0 == beste).map(|x| x.1);
        match bei {
            Some(bei) => beste.min_by_key(|p| p.abs_diff(bei)),
            None => beste.next().filter(|_| beste.next().is_none()),
        }
    }

    /// Die Liste hat sich geändert: Vor der Änderung steht alles noch, wo es war. Von dort aus gezählt
    fn von_vorn(&self, liste: &[Platz]) -> Option<usize> {
        let passt = |ab: usize| self.davor.iter().zip(&liste[ab..]).take_while(|(d, a)| !d.name.is_empty() && d.gleich(a)).count();
        (0..liste.len()).map(|ab| (passt(ab), ab)).filter(|x| x.0 >= 3).min_by_key(|x| (std::cmp::Reverse(x.0), x.1)).map(|x| x.1 + self.davor.len())
    }
}

/// Gerade gestartet: Mischt Soloist wirklich so, wie die Box es will? „set_shuffle“ kommt vor „play“; hat er noch nichts
/// geladen (nach dem Einschalten), geht es vielleicht verloren (eine Playlist begann mit Titel 21 von 22, 27.12.2026)
#[derive(Debug)]
struct Anfang {
    seit: u64,
    befehl: SpotifyCmd,
    /// Seit wann die Frage offen ist
    gefragt: Option<u64>,
    /// Schon einmal neu gestartet
    zweiter: bool,
    /// Solange niemand weiß, ob das richtige Lied kommt, ist es still. Diese Lautstärke gilt danach
    stumm: Option<u8>,
}

/// Länger wartet die Box nicht auf diese Auskunft (ohne Frage: Es kam noch gar nichts von Soloist)
const ANFANG_ANTWORT_MS: u64 = 2_000;
const ANFANG_MAX_MS: u64 = 15_000;

/// Ging es so lange nicht voran, kommt kein Titelwechsel mehr nach
const SCHRITTE_STILL_MS: u64 = 2_000;
/// So lange nach dem Sprung fragt die Box nach, ob er angekommen ist; ohne Antwort startet sie das Album neu
const SPRUNG_FRAGEN_MS: u64 = 3_000;
/// Geht so lange nichts voran, sind die abgeschickten Schritte wohl verloren. Vorher schickt die Box keine neuen: Stockt Soloist
/// nur, zählten sie doppelt (Lied 115 statt 78, im Test bei 4 s Stillstand). So lange zählt auch ein Titelwechsel zu ihnen
const SPRUNG_MAX_MS: u64 = 16_000;
/// So lange nach der Ankunft kann noch ein alter Schritt kommen
const WACHE_MS: u64 = 5_000;
/// So kurz vor Schluss ist ein Titelwechsel das gewöhnliche Ende des Lieds
const LIED_ENDE_MS: u64 = 3_000;
/// Beantwortet er so lange auch keine Frage, hängt er: Dann beginnt die Playlist neu, und am Ziel sieht die Box nach
const SPRUNG_SCHWEIGT_MS: u64 = 6_000;
/// So lange darf ein Tipp höchstens dauern, mit allem Nachbessern. Der weiteste Sprung (142 Lieder zu 0,15 s, gemessen auf einem
/// Zero 2 W) braucht 21 s, dazu eine Nachfrage und ein kurzer Stillstand. Länger wartet kein Kind; der nächste Tipp geht von dort
/// weiter, wo Soloist inzwischen ist
pub(crate) const TIPP_MAX_MS: u64 = 30_000;
/// So viele Schritte schickt die Box höchstens voraus. Tippt das Kind inzwischen etwas anderes an, laufen nur diese noch aus
const SCHRITTE_ZUGLEICH: usize = 10;
/// So oft bessert die Box nach, danach beginnt die Playlist neu
const SPRUNG_VERSUCHE: u8 = 2;

/// So lange darf ein Titel bei 0:00 stehen, und so oft lädt die Box ihn dann neu (Werte des Forks)
const HAENGT_MS: u64 = 8_000;
const HAENGT_ANFANG_MS: u64 = 1_500;
const HAENGT_VERSUCHE: u8 = 3;

/// So lange nach „play“ muss etwas zu hören sein, sonst vermerkt die Diagnose, was Soloist gemeldet hat
/// (kurz bevor nach 15 s das Weiterhören aufgibt und `START_OHNE_TON` entsteht)
const START_HAENGT_MS: u64 = 14_000;

/// Schalter der Eltern: „Hängenden Titel neu laden“
static NEU_LADEN: AtomicBool = AtomicBool::new(true);

pub fn set_stall_retry(on: bool) {
    NEU_LADEN.store(on, Ordering::Relaxed);
}

/// Ein Titel, der angeblich spielt, aber (noch) am Anfang steht
#[derive(Debug)]
struct Haenger {
    titel: String,
    seit: u64,
    /// Soloist ist nach dem Stand gefragt; erst seine Antwort entscheidet
    gefragt: bool,
    versuche: u8,
}

/// Nur für die Diagnose: ein „play“, nach dem noch nichts zu hören war
#[derive(Debug)]
struct Startet {
    seit: u64,
    status: SoloistStatus,
    titel_gewechselt: bool,
}

/// Nur für die Diagnose: ein Sprung, den jemand ausgelöst hat, bis zum Ton
#[derive(Debug)]
struct Messung {
    seit: u64,
    weg: SprungWeg,
    weite: SprungWeite,
    neustart: bool,
}

/// Nur fürs Protokoll und die Diagnose: ein Sprung, der gerade zu Ende ging. Nur Zahlen, nie Titel
#[derive(Debug)]
struct Bericht {
    ziel: u32,
    gezaehlt: Option<u32>,
    ende: SprungEnde,
    seit: u64,
}

/// So lange wartet der Bericht auf die nächste Warteschlange
const BERICHT_MS: u64 = 5_000;

/// Dauert es länger, war etwas anderes los (kein Netz): zählt nicht
const MESSUNG_MAX_MS: u64 = 120_000;

/// So lange kann eine selbst gestellte Lautstärke noch als Meldung zurückkommen
const EIGENE_MS: u64 = 5_000;
/// So lange nach „lauter“ fragt die Box nach, ob es angekommen ist. So lange darf Soloist auch „spielt, Lautstärke 0“ melden
/// (es kann eine alte Meldung sein), bevor sie ihn wieder laut stellt, und so oft versucht sie es
const NULL_MS: u64 = 2_000;
const NULL_WIEDER_MS: u64 = 10_000;
/// So oft stellt sie ihn beim selben stummen Vorspulen noch einmal stumm
const WIEDER_STILL: u8 = 3;

/// So lange nach einem Start durch die Box gehört, was Soloist als laufend nennt, zu diesem Start; so lange kann nach dem
/// Umstellen auch noch der alte Stand von „Zufall“ kommen
const EIGEN_MS: u64 = 5_000;
const ZUFALL_MS: u64 = 3_000;

/// So lange kann ein zurückgenommenes „play“ noch ankommen
const SPAETER_START_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Pause {
    Nein,
    /// Die Box hat „pause“ geschickt
    Gesendet,
    /// Soloist steht seitdem
    Steht,
}

/// Was Soloist als laufend nennt. Wie genau es in der Meldung steht, ist nicht belegt; deshalb an den üblichen Stellen
/// suchen, und was nicht wie eine Adresse aussieht, zählt nicht (dann bleibt alles, wie es ohne diese Angabe war)
fn kontext_aus(v: &Value) -> Option<&str> {
    let k = &v["context"];
    [k, &k["uri"], &k["entity"]["uri"], &k["item"]["uri"], &v["context_uri"], &v["uri"]].into_iter().filter_map(Value::as_str).find(|u| u.starts_with("spotify:"))
}

/// Art und Kennung einer Adresse („spotify:user:…:playlist:…“ ist dasselbe wie „spotify:playlist:…“). None: nichts, was
/// jemand am Handy startet (z. B. was Spotify am Ende einer Playlist von selbst weiterspielt)
fn art_und_kennung(uri: &str) -> Option<(&str, &str)> {
    let teile: Vec<&str> = uri.split(':').collect();
    match teile[..] {
        ["spotify", art @ ("album" | "playlist" | "artist" | "show" | "episode" | "track"), id] => Some((art, id)),
        ["spotify", "user", _, "playlist", id] => Some(("playlist", id)),
        ["spotify", "user", id, "collection", ..] => Some(("collection", id)),
        ["spotify", "collection", ..] => Some(("collection", "")),
        _ => None,
    }
}

pub fn gleiche_adresse(a: &str, b: &str) -> bool {
    a == b || art_und_kennung(a).is_some() && art_und_kennung(a) == art_und_kennung(b)
}

/// Läuft darin eines nach dem anderen (nicht nur eine Folge)?
pub fn ist_liste(uri: &str) -> bool {
    !matches!(art_und_kennung(uri), Some(("episode" | "show" | "track", _)))
}

/// Der Zustand einer Verbindung zu Soloist. Reine Logik ohne Netz, damit sie sich testen lässt.
struct Session {
    events: Events,
    logged_in: bool,
    /// Soloist sagt selbst, dass er abgemeldet ist
    abgemeldet_gemeldet: bool,
    /// Abgemeldet: Ist das Internet da? (None: noch nicht nachgesehen)
    internet: Option<bool>,
    /// Abgemeldet: Die Box war es schon einmal und startet Soloist dafür noch neu
    hilft: bool,
    /// Lautstärke, die bei Spotify gelten soll (die Box regelt am Ausgang; ändern kann sie nur jemand in der Spotify-App)
    volume: u8,
    /// Was die Box selbst gestellt hat (Vorspulen, Ansagen): Kommt es als Meldung zurück, ist es kein Wunsch. Sonst blieb
    /// Spotify nach zwei Ansagen kurz nacheinander leise, und die Box half dann mit ihrer Lautstärke wenig
    gestellt: Vec<(u64, u8)>,
    /// Diese Verbindung kennt schon die Lautstärke bei Spotify
    laut_bekannt: bool,
    /// Was Soloist zuletzt als Lautstärke gemeldet hat
    gemeldet: Option<u8>,
    /// Er spielt und meldet 0, obwohl die Box ihn nicht stumm gestellt hat: Dann (ms) stellt sie ihn wieder laut
    null_faellig: Option<u64>,
    /// Dieses Mal steht es schon in der Diagnose
    null_gemeldet: bool,
    /// Wieder laut gestellt: Dann (ms) nachfragen, ob es angekommen ist
    laut_fragen: Option<u64>,
    /// Leiser wegen einer Ansage: Lautstärke davor
    duck_from: Option<u8>,
    /// Zufällige Reihenfolge (Eintrag mit „Zufall“)
    shuffle: bool,
    /// Nach dem Vorspulen „Zufall“ wieder einschalten
    danach_mischen: bool,
    /// Bei Zufall noch einmal getippt, während die Box zum vorigen Titel springt: Dorthin geht es gleich danach.
    /// Das Lied zählt, nicht nur die Zeile: Bis dahin kann die Liste neu gemischt sein
    tipp: Option<(u32, Platz)>,
    now: NowPlaying,
    position_anchor: (u64, u64, f64),
    resume: Option<PendingResume>,
    sprung: Option<Sprung>,
    /// Dann hat das Kind ein Lied angetippt (None: Weiterhören und anderes)
    tipp_seit: Option<u64>,
    /// Für die Diagnose: das zuletzt angetippte Lied, bis es geprüft ist, und ob die Anzeige gerade abweicht
    pruefung: Option<crate::liedpruefung::Tipp>,
    anzeige: crate::liedpruefung::Anzeige,
    falsch_gemeldet: Vec<std::time::Instant>,
    #[cfg(test)]
    geurteilt: Vec<crate::liedpruefung::Urteil>,
    anders_gemeldet: Vec<std::time::Instant>,
    /// Der Start, der gerade beginnt, ist ein neuer Versuch nach einem Sprung
    nachsehen: bool,
    /// Dieses Lied hat das Kind angetippt (für den Start oder Sprung, der gerade beginnt)
    gesucht: Option<Platz>,
    /// Kennung des laufenden Lieds (leer: Soloist nennt keine)
    kennung: String,
    /// Das Bild, das beim Vorspulen stehen bleibt
    bild: String,
    /// Abgeschickte Schritte (1 vor, -1 zurück), deren Titelwechsel noch nicht gemeldet ist, und wann sich daran zuletzt etwas tat
    schritte: std::collections::VecDeque<i8>,
    schritte_seit: u64,
    /// So viele Titel ging es zuletzt ohne Sprung vorwärts, einer nach dem anderen. Nur so weit gilt, was Soloist als vorige nennt:
    /// Davor steht vielleicht die Reihenfolge des Hörens oder der Rest einer anderen Liste
    vorwaerts: usize,
    /// Gerade am Handy gestartet, und noch steht der Titel von davor da; und das stand in der Liste davor
    handy_titel_fehlt: bool,
    handy_davor: Vec<Platz>,
    /// Soloist nennt als vorige noch Lieder von vor dem Start am Handy: Ihre Anzahl sagt nichts über die Nummer
    vorige_von_davor: bool,
    /// Am Handy gestartet, und Soloist nannte dazu keine vorigen: Es kann Lied 1 sein oder mitten in der Liste
    handy_ohne_vorige: bool,
    /// Dieses Lied lief vor dem jetzigen, egal in welche Richtung
    vorher: Platz,
    /// Von diesem Lied kam die Box eben genau eins vorwärts
    zuvor: Option<Platz>,
    /// Dieses Lied kommt als Nächstes, wie Soloist zuletzt sagte
    naechstes: Option<Platz>,
    /// Hinter dem laufenden Lied nannte Soloist keins mehr
    am_letzten: bool,
    /// Neu gestartet: Nach so vielen Titelwechseln läuft das erste Lied. Mehr als einer, wenn vom vorigen Start oder Sprung noch
    /// welche unterwegs sind
    erstes: u8,
    /// Dabei lief schon eins von diesen: Was Soloist jetzt nennt, gehört noch zur Liste davor
    noch_alt: bool,
    /// Zuletzt hat die Box selbst angehalten oder weitergespielt
    taste_seit: u64,
    /// Angetippt, als eben „Pause“ hinausging: Soloist meldet sie vielleicht erst noch, muss danach aber wieder spielen
    wecken: bool,
    /// „Zufall“ kam mitten im Sprung: So wird er gestellt, sobald das Lied da ist
    umstellen: Option<bool>,
    /// Zuletzt kam ein Neubeginn, als noch Schritte von vorher ausstanden: Kommen sie nach der Ankunft, geht das angetippte Lied verloren
    ueberlagert: Option<u64>,
    /// Eben angekommen, trotz solcher Schritte: Bleibt dieses Lied auch? (bis wann, Nummer, Lied, schon einmal zurückgeholt)
    wache: Option<(u64, u32, Option<Platz>, bool)>,
    /// Die Liste in ihrer eigenen Reihenfolge, solange „Zufall“ an ist (leer: unbekannt)
    geordnet: Vec<Platz>,
    /// So viele vorige und kommende nannte Soloist zuletzt
    genannt: (usize, usize),
    /// Dieser Sprung ist zu Ende; die nächste Warteschlange sagt noch, was Soloist dort nennt
    bericht: Option<Bericht>,
    /// Die nächste Warteschlange ist erfragt (ganz, nicht auf 10 gekürzt)
    queue_requested: bool,
    /// Wieder nach der ganzen Titelliste fragen: (abgespielt seit, wie oft schon)
    liste_fragen: Option<(u64, usize)>,
    ganz: Ganz,
    /// Was läuft (Album / Playlist), für „Titel n“: zuletzt von der Box gestartet, oder am Handy
    context_uri: Option<String>,
    /// Was Soloist zuletzt als laufend genannt hat
    kontext: Option<String>,
    /// So nennt Soloist, was die Box selbst gestartet hat (bei einer Folge vielleicht die Sendung)
    kontext_eigen: Option<String>,
    /// Zuletzt hat die Box selbst etwas gestartet, und zuletzt „Zufall“ gestellt (ms)
    eigen_seit: u64,
    /// Diesen Start hat Soloist noch nicht unter seiner Adresse genannt: Das kann im langsamen Netz lange dauern
    eigen_offen: bool,
    /// So oft hat die Box ihn beim selben Vorspulen schon wieder stumm gestellt
    wieder_still: u8,
    zufall_seit: u64,
    /// Die Box hat angehalten, und Soloist steht seitdem: Spielt er wieder, war es jemand am Handy
    pause: Pause,
    /// „play“ gesendet, Antwort steht aus: (seit, Befehl, Versuch)
    warte: Option<(u64, SpotifyCmd, u8)>,
    /// Soloist antwortet nicht: neu starten, danach diesen Befehl nachholen
    neustart: Option<SpotifyCmd>,
    startet: Option<Startet>,
    anfang: Option<Anfang>,
    /// So mischt Soloist, seit er spielt (None: Das hat er noch nicht gesagt)
    mischt: Option<bool>,
    /// Nur für die Diagnose: Zu diesem Titel spult die Box gerade vor
    messung: Option<Messung>,
    #[cfg(test)]
    gemessen: Vec<D>,
    #[cfg(test)]
    berichtet: Vec<D>,
    /// Mit „Pause“ zurückgenommener Start (und ob danach wieder gemischt wird): „Weiter“ beginnt ihn von vorn
    zurueckgenommen: Option<(SpotifyCmd, bool)>,
    /// Auf dieses „play“ (ms) hatte Soloist noch nicht geantwortet: Kommt es doch noch an, hält ihn die Box wieder an
    spaeter_start: Option<u64>,
    /// Was beim Abriss der Verbindung nicht mehr hinausging, und seit wann es wartet
    nochmal: Vec<Value>,
    abriss: Option<u64>,
    /// Nach dem Anmelden nachholen (aus einem Neustart wegen „keine Antwort“)
    nachholen: Option<SpotifyCmd>,
    haenger: Option<Haenger>,
    /// Wächter: letzte Nachricht von Soloist, und seit wann eine Nachfrage offen ist
    letzte: Instant,
    gefragt: Option<Instant>,
    /// Soloist hat schon einmal auf eine Nachfrage geantwortet (erst dann heißt Schweigen „hängt“)
    antwortet: bool,
    ping: bool,
    tot: Option<Haengt>,
    /// Mitten im Lied stehen geblieben: (Stelle, wie oft hintereinander gesehen)
    steht: Option<(u64, u8)>,
    steht_versuche: u8,
    steht_faellig: Option<u8>,
}

fn cmd(name: &str) -> Value {
    json!({ "type": "command", "command": name })
}

fn cmd_with(name: &str, key: &str, value: Value) -> Value {
    let mut v = cmd(name);
    v[key] = value;
    v
}

/// Die Titelliste aus einer neuen Warteschlange übernehmen? Ergebnis: die neue Liste, oder None (die alte bleibt).
///
/// Im selben Album (die Liste beginnt bei jedem neuen Abspielen leer) steht die Reihenfolge nach dem ersten Mal fest.
/// Nach Sprüngen meldet Soloist „zuletzt gespielt“ in der Reihenfolge des Hörens, und der Name des neuen Titels kommt
/// manchmal erst nach der Warteschlange: Daraus würde eine verdrehte Liste oder ein Titel doppelt (Selbsttest auf
/// der Box, Runde 1 am 23.12.2026: `titel_reihenfolge`). Passt alles, kommt nur dazu, was noch fehlte; sonst zählt nur eine
/// längere Liste.
fn liste_uebernehmen(alt: &[Platz], neu: Vec<Platz>) -> Option<Vec<Platz>> {
    if !alt.iter().zip(&neu).all(|(a, n)| a.name.is_empty() || n.name.is_empty() || a.gleich(n)) {
        return (neu.len() > alt.len()).then_some(neu);
    }
    let leer = Platz::default();
    let liste: Vec<Platz> = (0..alt.len().max(neu.len())).map(|n| [alt.get(n), neu.get(n)].into_iter().flatten().find(|p| !p.name.is_empty()).unwrap_or(&leer).clone()).collect();
    (liste != alt).then_some(liste)
}

/// So viele kommende Titel nennt Spotify einem Player vermutlich höchstens (so steht es in librespot; vorherige nennt
/// Soloist mehr als die dort genannten 10)
const VORAUS_HOECHSTENS: usize = 80;
/// Ungefragt gemeldete Listen kürzt Soloist auf so viele
const UNGEFRAGT_HOECHSTENS: usize = 10;

/// Ist die Titelliste von Soloist das ganze Album? Anfangs kennt er nur die nächsten paar Titel. Sicher ist es erst, wenn
/// alle Nachfragen beantwortet sind, die Liste zwischen den letzten beiden Antworten nicht mehr gewachsen ist und sie an
/// keiner Obergrenze endet. Blieb sie von Anfang an sehr kurz, kann sie auch stecken geblieben sein: Dann bestätigt sie
/// nur Spotify.
#[derive(Default)]
struct Ganz {
    /// Eine Nachfrage aus `LISTE_FRAGEN_MS` ist noch offen
    offen: bool,
    antworten: usize,
    /// So viele Titel nannte die letzte erfragte Antwort
    zuletzt: usize,
    /// So lang war die Liste beim ersten Mal, und so viele waren es höchstens
    erste: usize,
    hoechste: usize,
    /// Die bestätigte Zahl. Sprünge und „Zufall“ ändern daran nichts
    bestaetigt: Option<usize>,
    /// In diesem Abspielen wurde gesprungen oder „Zufall“ umgeschaltet: „zuletzt gespielt“ ist dann nicht mehr der Anfang
    /// des Albums. Wird die Liste danach länger, kann ein Titel doppelt darin stehen
    gesprungen: bool,
    danach_gewachsen: bool,
}

impl Ganz {
    /// Eine erfragte Antwort mit so vielen vorherigen und kommenden Titeln ist da; `liste` zeigt die Box
    fn antwort(&mut self, davor: usize, voraus: usize, liste: &[String]) -> bool {
        if std::mem::take(&mut self.offen) {
            self.antworten += 1;
        }
        let anzahl = davor + 1 + voraus;
        let gleich = std::mem::replace(&mut self.zuletzt, anzahl) == anzahl && anzahl == liste.len();
        self.hoechste = self.hoechste.max(anzahl);
        let doppelt = self.danach_gewachsen && !eindeutig(liste);
        if let Some(n) = self.bestaetigt {
            if liste.len() > n && !doppelt {
                self.bestaetigt = Some(liste.len());
            }
            return self.bestaetigt == Some(liste.len());
        }
        let steckt = anzahl == self.erste && (anzahl <= UNGEFRAGT_HOECHSTENS || [davor, voraus].contains(&UNGEFRAGT_HOECHSTENS));
        let abgeschnitten = voraus >= VORAUS_HOECHSTENS;
        let sicher = gleich && anzahl == self.hoechste && self.antworten >= LISTE_FRAGEN_MS.len();
        if sicher && !steckt && !abgeschnitten && !doppelt {
            self.bestaetigt = Some(anzahl);
        }
        self.bestaetigt.is_some()
    }
}

/// Hat sich die Playlist beim Hören geändert? `alt`: bisher bekannt, `davor`, `hier` und `danach`: was Soloist jetzt nennt (unsichere
/// Plätze sind leer). Ergebnis: die neue Liste, und um so viele Plätze ist sie ab hier verrutscht. None: nichts geändert
fn geaendert(alt: &[Platz], davor: &[Platz], hier: &Platz, danach: &[Platz], gesprungen: bool) -> Option<(Vec<Platz>, Option<isize>)> {
    let anders = |a: &Platz, b: &Platz| !a.name.is_empty() && !b.name.is_empty() && !a.gleich(b);
    if alt.len() <= davor.len() {
        return None;
    }
    let ab_hier: Vec<Platz> = std::iter::once(hier).chain(danach).cloned().collect();
    let versatz = crate::titel::einpflegen(&mut alt.to_vec(), &[vec![Platz::default(); davor.len()], ab_hier.clone()].concat());
    if versatz == Some(0) && !davor.iter().zip(alt).any(|(d, a)| anders(d, a)) {
        return None;
    }
    // (dieselben Lieder, nur anders gereiht: Nach einem Sprung ist das vielleicht bloß die Reihenfolge des Hörens)
    let neues = ab_hier.iter().any(|d| !d.name.is_empty() && !alt.iter().any(|a| a.gleich(d)));
    if gesprungen && versatz.is_none() && !neues && !alt.iter().any(|a| a.name.is_empty()) {
        return None;
    }
    let mut liste = alt.to_vec();
    crate::titel::einpflegen(&mut liste, &[davor.to_vec(), ab_hier].concat());
    Some((liste, versatz))
}

/// Jeder Titel hat einen Namen und kommt nur einmal vor
fn eindeutig(liste: &[String]) -> bool {
    let namen: std::collections::HashSet<_> = liste.iter().filter(|t| !t.is_empty()).collect();
    namen.len() == liste.len()
}

/// Was ein Start verlangt: Liste, Titel, Stelle, Zufall
fn start_von(c: &SpotifyCmd) -> Option<(&String, u32, u64, bool)> {
    match c {
        SpotifyCmd::Play { uri, track, position_ms, shuffle } => Some((uri, *track, *position_ms, *shuffle)),
        SpotifyCmd::Weiter { uri, track, position_ms, .. } => Some((uri, *track, *position_ms, false)),
        _ => None,
    }
}

/// „Weiterhören“ mit dem gemerkten Lied. An eine Stelle im Lied geht es nur dabei, ein Tipp beginnt vorn
fn mit_lied(start: SpotifyCmd, lied: Option<&Platz>) -> SpotifyCmd {
    match (start, lied) {
        (SpotifyCmd::Play { uri, track, position_ms, shuffle: false }, Some(lied)) => SpotifyCmd::Weiter { uri, track, position_ms, lied: lied.clone() },
        (start, _) => start,
    }
}

/// Der eigene Regler von Soloist, wie zuletzt gemeldet (255: noch nie; nur fürs Protokoll)
pub static REGLER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(255);

impl Session {
    fn new(events: Events) -> Session {
        Session {
            events,
            logged_in: false,
            abgemeldet_gemeldet: false,
            internet: None,
            hilft: false,
            volume: 100,
            gestellt: Vec::new(),
            laut_bekannt: false,
            gemeldet: None,
            null_faellig: None,
            null_gemeldet: false,
            laut_fragen: None,
            duck_from: None,
            shuffle: false,
            danach_mischen: false,
            tipp: None,
            anfang: None,
            mischt: None,
            now: NowPlaying::default(),
            position_anchor: (0, 0, 0.0),
            resume: None,
            sprung: None,
            gesucht: None,
            nachsehen: false,
            tipp_seit: None,
            pruefung: None,
            anzeige: Default::default(),
            falsch_gemeldet: Vec::new(),
            #[cfg(test)]
            geurteilt: Vec::new(),
            anders_gemeldet: Vec::new(),
            bild: String::new(),
            kennung: String::new(),
            schritte: Default::default(),
            vorwaerts: 0,
            handy_titel_fehlt: false,
            handy_davor: vec![],
            vorige_von_davor: false,
            handy_ohne_vorige: false,
            vorher: Platz::default(),
            zuvor: None,
            naechstes: None,
            am_letzten: false,
            schritte_seit: 0,
            erstes: 0,
            noch_alt: false,
            taste_seit: 0,
            wecken: false,
            umstellen: None,
            ueberlagert: None,
            wache: None,
            geordnet: Vec::new(),
            genannt: (0, 0),
            bericht: None,
            queue_requested: false,
            liste_fragen: None,
            ganz: Ganz::default(),
            context_uri: None,
            kontext: None,
            kontext_eigen: None,
            eigen_seit: 0,
            eigen_offen: false,
            wieder_still: 0,
            zufall_seit: 0,
            pause: Pause::Nein,
            warte: None,
            neustart: None,
            startet: None,
            messung: None,
            #[cfg(test)]
            gemessen: Vec::new(),
            #[cfg(test)]
            berichtet: Vec::new(),
            zurueckgenommen: None,
            spaeter_start: None,
            nochmal: vec![],
            abriss: None,
            nachholen: None,
            haenger: None,
            letzte: Instant::now(),
            gefragt: None,
            antwortet: false,
            ping: false,
            tot: None,
            steht: None,
            steht_versuche: 0,
            steht_faellig: None,
        }
    }

    /// Soloist hat sich gemeldet
    fn lebt(&mut self) {
        self.letzte = Instant::now();
        if self.gefragt.take().is_some() {
            self.antwortet = true;
        }
    }

    /// Die Box hat Spotify gerade selbst stumm gestellt (Vorspulen zum gewünschten Titel)
    fn stumm(&self) -> bool {
        self.resume.is_some() || self.sprung.is_some() || self.anfang.as_ref().is_some_and(|a| a.stumm.is_some())
    }

    /// Lautstärke bei Spotify stellen
    fn laut(&mut self, v: u8) -> Value {
        self.gestellt.retain(|(t, _)| now_ms().saturating_sub(*t) < EIGENE_MS);
        self.gestellt.push((now_ms(), v));
        self.laut_fragen = (v > 0).then(|| now_ms() + NULL_MS);
        if v > 0 {
            self.wieder_still = 0;
        }
        cmd_with("set_volume", "volume", json!(v))
    }

    /// Steht Soloist auf 0, obwohl er zu hören sein soll? Dann stellt ihn die Box selbst wieder laut. Ein „lauter“ kann
    /// verloren gehen, und bei 0 bliebe alles still, bis jemand in der Spotify-App den Regler bewegt (28.12.2026)
    fn null_tick(&mut self) -> Vec<Value> {
        let jetzt = now_ms();
        if self.stumm() || self.gemeldet != Some(0) || self.now.status != Status::Playing {
            self.null_faellig = None;
            self.null_gemeldet &= self.gemeldet == Some(0);
            return match self.laut_fragen.take_if(|t| jetzt >= *t) {
                Some(_) if !self.stumm() => vec![cmd("get_state")],
                _ => vec![],
            };
        }
        if jetzt < *self.null_faellig.get_or_insert(jetzt + NULL_MS) {
            return vec![];
        }
        self.null_faellig = Some(jetzt + NULL_WIEDER_MS);
        log::warn!("Spotify spielt mit Lautstärke 0: wieder laut gestellt");
        if !std::mem::replace(&mut self.null_gemeldet, true) {
            diagnose::ereignis(D::AbspielerStumm { wo: StummWo::Soloist });
        }
        self.laut_wieder()
    }

    /// Die Verbindung zu Soloist war weg, er selbst lief weiter: Das letzte „lauter“ kann verloren sein, samt der Meldung, dass er
    /// auf 0 steht. Also nachfragen (läuft gerade ein stummer Weg, fragt die Box nach dessen Ende ohnehin)
    /// `offen`: was dabei nicht mehr hinausging
    fn getrennt(&mut self, offen: Vec<Value>) {
        self.laut_fragen = Some(now_ms());
        self.nochmal.extend(offen);
        if self.warte.is_some() || !self.nochmal.is_empty() {
            self.abriss.get_or_insert(now_ms());
        }
    }

    /// Kam inzwischen Pause oder ein anderer Start, gilt das Neuere: Der alte Wunsch ist vorbei
    fn wunsch_ueberholt(&mut self, neu: &VecDeque<SpotifyCmd>) {
        if neu.iter().any(ueberholt) {
            self.abriss = None;
            self.nochmal.clear();
        }
    }

    /// Der Wunsch von vor dem Abriss ist zu alt: nicht mehr von selbst losspielen, sondern es sagen
    fn wunsch_verfallen(&mut self) {
        if self.abriss.is_none_or(|t| now_ms().saturating_sub(t) < TIPP_MAX_MS) {
            return;
        }
        self.abriss = None;
        let start = self.warte.is_some() || self.nochmal.iter().any(|v| v["command"] == "play");
        // (eine Pause gilt weiter)
        self.nochmal.retain(|v| v["command"] == "pause");
        if start {
            self.nochmal = self.nicht_geschafft();
        }
    }

    /// Es gibt noch keine neue Verbindung
    fn noch_getrennt(&mut self, neu: &VecDeque<SpotifyCmd>) {
        self.wunsch_ueberholt(neu);
        self.wunsch_verfallen();
    }

    /// Wieder verbunden: Was beim Abriss verloren ging, noch einmal. Ein Start beginnt ganz neu, denn auch schon Verschicktes kann
    /// verloren sein. `neu`: was inzwischen kam. Verschickt wird davon nur, was ab der letzten Pause oder dem letzten Start gilt
    fn verbunden(&mut self, neu: &mut VecDeque<SpotifyCmd>) -> Vec<Value> {
        self.noch_getrennt(neu);
        let mut out = self.wunsch_nachholen();
        // (nochmal getippt, während die Verbindung weg war: Über die neue beginnen Frist und Zähler von vorn)
        if neu.iter().any(|c| matches!(c, SpotifyCmd::Play { .. } | SpotifyCmd::Weiter { .. }))
            && let Some((seit, _, versuch)) = &mut self.warte
        {
            (*seit, *versuch) = (now_ms(), 0);
        }
        // (vor einem Neustart ist alles andere gleich)
        if neu.iter().any(|c| matches!(c, SpotifyCmd::Restart(_))) {
            return out;
        }
        for c in neu.drain(..) {
            if ueberholt(&c) {
                out.clear();
            }
            out.extend(self.befehl(c));
        }
        out
    }

    fn wunsch_nachholen(&mut self) -> Vec<Value> {
        let nochmal = std::mem::take(&mut self.nochmal);
        if self.abriss.is_some() && let Some((_, befehl, _)) = self.warte.clone() {
            log::info!("Spotify: Wunsch nach dem Abriss nachgeholt");
            let (tipp, seit) = (self.tipp.take(), self.tipp_seit);
            // (über die neue Verbindung beginnen Frist und Zähler von vorn, sonst startete Soloist gleich neu)
            self.warte = None;
            let out = self.on_command(befehl);
            (self.tipp, self.tipp_seit) = (tipp, seit);
            return out;
        }
        self.abriss = None;
        nochmal
    }

    /// Die Lautstärke stellen, die gelten soll (nicht, solange die Box mit Absicht stumm vorspult oder leiser ist)
    fn laut_wieder(&mut self) -> Vec<Value> {
        if self.stumm() || self.duck_from.is_some() {
            return vec![];
        }
        let v = self.eigentliche_lautstaerke();
        vec![self.laut(v)]
    }

    /// Spotify meldet seine Lautstärke
    fn laut_gemeldet(&mut self, v: u8) {
        REGLER.store(v, std::sync::atomic::Ordering::Relaxed);
        self.gemeldet = Some(v);
        let eigene = self.gestellt.iter().any(|(t, g)| now_ms().saturating_sub(*t) < EIGENE_MS && g.abs_diff(v) <= 1);
        // (0 stammt von der Box selbst und kam nur spät: Danach gilt, was vorher eingestellt war)
        if v > 0 && !self.stumm() && self.duck_from.is_none() && !eigene {
            self.volume = v;
        }
    }

    /// Die Lautstärke, die nach dem Vorspulen oder einer Ansage wieder gelten soll
    fn eigentliche_lautstaerke(&self) -> u8 {
        let v = self.resume.as_ref().map(|r| r.restore_volume).or(self.sprung.as_ref().map(|s| s.restore_volume)).or(self.anfang.as_ref().and_then(|a| a.stumm)).or(self.duck_from).unwrap_or(self.volume);
        if v == 0 { 100 } else { v }
    }

    /// Beim Sprung die nächsten Schritte abschicken, ohne auf jeden Titelwechsel zu warten
    fn nachlegen(&mut self) -> Vec<Value> {
        let (Some(ziel), Some(bei)) = (self.sprung.as_ref().map(|s| i64::from(s.ziel)), self.now.track_index) else { return vec![] };
        // (die Liste beginnt gerade neu: Bis ihr erstes Lied da ist, sind es noch Titelwechsel von davor)
        if self.liste_beginnt() {
            return vec![];
        }
        let mut dort = i64::from(bei) + self.schritte.iter().map(|s| i64::from(*s)).sum::<i64>();
        let mut out = Vec::new();
        // („Weiter“ hinter das letzte bekannte Lied: Ob dort noch eins kommt, sagt erst die Warteschlange an dieser Stelle. Ein Schritt
        // zu viel ginge verloren, und alles danach zählte falsch)
        let rand = self.sprung.as_ref().is_some_and(|s| s.ueber_den_rand).then_some(self.now.tracks.len() as i64 - 1);
        while dort != ziel && self.schritte.len() < SCHRITTE_ZUGLEICH {
            if rand.is_some_and(|r| dort < ziel && dort >= r) && !(self.schritte.is_empty() && self.naechstes.is_some()) {
                break;
            }
            // (mitten im Titel führte „zurück“ zuerst nur an seinen Anfang)
            if dort > ziel && self.schritte.is_empty() && self.stelle() > 0 {
                out.push(cmd_with("seek", "position_ms", json!(0)));
            }
            out.push(self.schritt(dort < ziel));
            dort += (ziel - dort).signum();
        }
        out
    }

    /// Einen Sprung beginnen oder nachbessern. Angehalten geht es dabei weiter
    fn springen(&mut self) -> Vec<Value> {
        let mut out = self.nachlegen();
        if self.now.status == Status::Paused {
            out.push(cmd("play"));
        }
        out
    }

    fn schritt(&mut self, vor: bool) -> Value {
        self.schritte.push_back(if vor { 1 } else { -1 });
        self.schritte_seit = now_ms();
        cmd(if vor { "skip_next" } else { "skip_prev" })
    }

    /// Angekommen. Standen eben noch Schritte von vorher aus, sieht die Box noch eine Weile nach, ob das Lied bleibt
    fn wache_stellen(&mut self, ziel: u32, lied: Option<Platz>) {
        let schon = self.wache.take().is_some_and(|w| w.3);
        let noch = self.ueberlagert.is_some_and(|t| now_ms().saturating_sub(t) < SPRUNG_MAX_MS);
        self.wache = noch.then(|| (now_ms() + WACHE_MS, ziel, lied, schon));
    }

    /// Nach einem Titelwechsel: Ging Soloist gleich nach der Ankunft von selbst weiter, war es ein alter Schritt. Einmal zurück, still
    /// und erst nach einer Nachfrage; geht er wieder weg, hält die Box an und sagt es
    fn wache_pruefen(&mut self, zu_ende: bool) -> Vec<Value> {
        if self.sprung.is_some() || self.resume.is_some() {
            return vec![];
        }
        let Some((bis, ziel, lied, schon)) = self.wache.clone() else { return vec![] };
        // (war das Lied zu Ende, geht es ganz normal weiter)
        if now_ms() >= bis || zu_ende {
            self.wache = None;
            return vec![];
        }
        if lied.as_ref().is_some_and(|l| l.gleich(&self.laeuft())) || lied.is_none() && self.now.track_index == Some(ziel) {
            return vec![];
        }
        if schon {
            self.wache = None;
            return self.nicht_geschafft();
        }
        log::info!("Spotify: Das angetippte Lied blieb nicht, noch einmal dorthin");
        let laut = self.eigentliche_lautstaerke();
        self.wache = Some((bis, ziel, lied.clone(), true));
        self.sprung = Some(Sprung::neu(ziel, lied, laut, false));
        self.tipp_seit.get_or_insert(now_ms());
        self.schritte_seit = now_ms();
        vec![self.laut(0)]
    }

    /// „Weiter“ oder „Zurück“ noch auf dem Weg zu einem Titel: Gemeint ist der daneben, nicht mehr der angetippte
    fn ziel_mitruecken(&mut self, um: i32) {
        let Some(ziel) = self.sprung.as_ref().map(|s| s.ziel.saturating_add_signed(um)) else { return };
        // (nach dem letzten Lied kommt keins mehr)
        let viele = self.ganz.bestaetigt.or((self.now.tracks_ganz || self.shuffle).then_some(self.now.tracks.len()));
        if um > 0 && viele.is_some_and(|v| ziel as usize >= v) {
            return;
        }
        let lied = Some(self.now.platz(ziel as usize)).filter(|l| !l.name.is_empty());
        if let Some(s) = &mut self.sprung {
            (s.ziel, s.lied, s.weiter) = (ziel, lied, None);
            s.ueber_den_rand = um > 0 && ziel as usize >= self.now.tracks.len();
            (s.seit, s.gefragt, s.fragen) = (now_ms(), false, 0);
        }
    }

    /// Dasselbe, wenn die Liste für den Tipp gerade neu beginnt: Das Ziel verschiebt sich, statt dass ein Schritt mehr unterwegs ist
    fn start_mitruecken(&mut self, um: i32) -> bool {
        let Some(r) = self.resume.as_mut().filter(|r| r.ziel > 0) else { return false };
        (r.ziel, r.lied, r.position_ms, r.nachsehen) = (r.ziel.saturating_add_signed(um), None, 0, false);
        true
    }

    /// Es stehen Schritte aus, und es ging gerade noch voran: Die Warteschlange kann den gemeldeten Titeln voraus sein und gehört
    /// dann zu einem anderen Lied
    fn schritte_laufen(&self) -> bool {
        !self.schritte.is_empty() && now_ms().saturating_sub(self.schritte_seit) < SCHRITTE_STILL_MS
    }

    /// Schritte, auf deren Titelwechsel so lange nichts folgte, kommen nicht mehr
    fn schritte_pruefen(&mut self) {
        if now_ms().saturating_sub(self.schritte_seit) >= SPRUNG_MAX_MS {
            self.schritte.clear();
            self.erstes = self.erstes.min(1);
        }
    }

    fn laeuft(&self) -> Platz {
        Platz { name: self.now.title.clone(), kennung: self.kennung.clone() }
    }

    /// Soloist meldet einen Titelwechsel: Die Nummer zählt mit. Kennt die Liste das Lied, und es steht dort nicht, zählt das Lied.
    /// Nicht mitten im Sprung: Da zählen nur die eigenen Schritte, und erst am Ende sieht die Box nach, welches Lied läuft
    fn weiterzaehlen(&mut self) {
        self.schritte_pruefen();
        (self.now.noch, self.am_letzten) = (None, false);
        // (von selbst: Nur wenn es das angekündigte ist, ging es wirklich eins vorwärts. Am Handy kann es überallhin gehen, und
        // geht Soloist mehr Lieder als verlangt, kommen am Ende noch Schritte zurück)
        let geplant = self.schritte.pop_front();
        let sicher = self.naechstes.take().is_some_and(|n| n.gleich(&self.laeuft())) || geplant.is_some();
        let schritt = geplant.unwrap_or(1);
        self.schritte_seit = now_ms();
        if self.erstes > 0 {
            // (das erste Lied einer neu gestarteten Liste; mitgekommen ist dafür kein Schritt)
            self.erstes -= 1;
            self.noch_alt = self.erstes > 0;
            (self.now.track_index, self.vorwaerts) = (Some(0), 0);
            self.schritte.clear();
            return;
        }
        self.vorwaerts = if schritt > 0 && sicher { self.vorwaerts + 1 } else { 0 };
        let hier = self.laeuft();
        let stellen = |s: &Session| -> Vec<u32> { (0..s.now.tracks.len()).filter(|n| !hier.name.is_empty() && s.now.platz(*n).gleich(&hier)).map(|n| n as u32).collect() };
        self.now.track_index = match self.now.track_index {
            Some(n) => {
                let n = n.saturating_add_signed(schritt.into());
                let da = self.now.platz(n as usize);
                if self.sprung.is_some() || hier.name.is_empty() || da.name.is_empty() || da.gleich(&hier) {
                    Some(n)
                } else {
                    let dort = stellen(self).into_iter().min_by_key(|d| d.abs_diff(n));
                    if dort.is_some() {
                        self.vorwaerts = 0;
                    }
                    dort.or(Some(n))
                }
            }
            None => match stellen(self)[..] {
                [n] => Some(n),
                _ => None,
            },
        };
    }

    /// Stehen diese Lieder in der Liste hinter dem laufenden (so weit sie jemand kennt)?
    fn vergleich_hier(&self, danach: &[Platz]) -> (usize, usize) {
        let Some(n) = self.now.track_index.map(|n| n as usize) else { return (1, 0) };
        Fenster { davor: vec![], danach: danach.to_vec() }.vergleich(&self.now.plaetze(), n)
    }

    /// Bei welcher Nummer das Lied steht, um das herum Soloist gerade nennt. None: nicht sicher, oder es ist nicht das laufende Lied
    fn anlegen(&self, f: &Fenster) -> Option<usize> {
        let (hier, liste) = (self.laeuft(), self.now.plaetze());
        // (vor dem ersten Titelwechsel ist noch nichts gezählt)
        let (d, bei) = (f.davor.len(), self.now.track_index.map(|n| n as usize).filter(|_| self.erstes == 0));
        // (so wenige kürzt Soloist nie: Hat die Box nicht selbst gezählt, ist das wohl der Anfang)
        // (am Handy gestartet: Nicht, solange der neue Titel fehlt, und nicht, wenn die vorigen noch die der Liste davor sind)
        let vom_anfang = bei.is_none() && self.genannt.0 < UNGEFRAGT_HOECHSTENS && !self.handy_titel_fehlt && !self.vorige_von_davor && !(self.now.fremd.is_some() && self.handy_ohne_vorige);
        if self.shuffle {
            // (gemischt zählt nur, was Soloist nennt; dasselbe Lied kann schon einmal dran gewesen sein)
            let von_davor = !hier.name.is_empty() && (f.davor.last().is_some_and(|p| p.gleich(&hier)) || f.danach.iter().any(|p| p.gleich(&hier)));
            return (!von_davor).then(|| bei.map_or(self.genannt.0, |n| n.max(d)));
        }
        let ohne_widerspruch = |p: usize| f.vergleich(&liste, p).1 == 0;
        let da = |p: usize| liste.get(p).filter(|a| !a.name.is_empty());
        let gesucht = || f.suchen(&liste, bei);
        let p = if vom_anfang && gesucht().is_none() {
            self.genannt.0
        } else if let Some(n) = bei.filter(|n| *n >= d && ohne_widerspruch(*n) && da(*n).is_none_or(|a| hier.name.is_empty() || a.gleich(&hier))) {
            // (dort kennt die Box noch nichts: Passt es anderswo, ist es von vorher)
            if f.vergleich(&liste, n).0 == 0 && gesucht().is_some_and(|g| g != n) {
                return None;
            }
            n
        } else if let Some(n) = gesucht() {
            n
        } else if let Some(n) = bei {
            f.von_vorn(&liste).unwrap_or(n).max(d)
        } else {
            // (das Ende ist zu sehen, und wie viele es sind, steht fest)
            let alle = self.ganz.bestaetigt.filter(|_| f.danach.len() < VORAUS_HOECHSTENS && f.danach.len() != UNGEFRAGT_HOECHSTENS)?;
            alle.checked_sub(1 + f.danach.len()).filter(|n| *n >= d)?
        };
        // Der Titelwechsel kommt erst noch, oder der Ausschnitt ist von davor: Dann ist er nicht vom laufenden Lied
        let anderswo = !hier.name.is_empty() && f.davor.iter().chain(&f.danach).any(|p| p.gleich(&hier));
        let gehoert_dazu = match da(p) {
            _ if hier.name.is_empty() => true,
            Some(a) if a.gleich(&hier) => true,
            Some(_) => !anderswo && (bei == Some(p) || !ohne_widerspruch(p)),
            None => !anderswo,
        };
        gehoert_dazu.then_some(p)
    }

    /// Das laufende Lied steht an Stelle `p`: die Namen drumherum in die Liste. Ergebnis: Es hat sich etwas geändert
    fn eintragen(&mut self, f: Fenster, p: usize) -> bool {
        let alt = self.now.plaetze();
        let (d, hier) = (f.davor.len(), self.laeuft());
        let anfang = |n: usize| alt.get(n).cloned().unwrap_or_default();
        if self.shuffle {
            let neu: Vec<Platz> = (0..p - d).map(anfang).chain(f.davor).chain([hier]).chain(f.danach).collect();
            let anders = neu != alt;
            self.ganz.danach_gewachsen |= self.ganz.gesprungen && neu.len() > self.ganz.hoechste;
            (self.now.tracks, self.now.kennungen) = Platz::trennen(neu);
            return anders;
        }
        let davor: Vec<Platz> = vec![Platz::default(); p - d].into_iter().chain(f.davor).collect();
        if !alt.is_empty() && let Some((neu, versatz)) = geaendert(&alt, &davor, &hier, &f.danach, self.ganz.gesprungen) {
            log::info!("Spotify: Die Playlist hat sich beim Hören geändert");
            self.pruefung = None;
            (self.now.tracks, self.now.kennungen) = Platz::trennen(neu);
            // (war es die ganze Liste, ist es auch die verrutschte)
            let ganz = versatz.is_some() && self.ganz.bestaetigt.is_some();
            (self.ganz.bestaetigt, self.ganz.hoechste) = (ganz.then_some(self.now.tracks.len()), 0);
            return true;
        }
        // („zuletzt gespielt“ steht nach Sprüngen in der Reihenfolge des Hörens: Was schon einen Namen hat, behält ihn)
        let davor = davor.into_iter().enumerate().map(|(n, neu)| if anfang(n).name.is_empty() { neu } else { anfang(n) });
        let neu: Vec<Platz> = davor.chain([hier]).chain(f.danach).collect();
        let anzahl = neu.len();
        let Some(liste) = liste_uebernehmen(&alt, neu) else { return false };
        if alt.is_empty() {
            self.ganz.erste = anzahl;
        }
        self.ganz.danach_gewachsen |= self.ganz.gesprungen && liste.len() > self.ganz.hoechste;
        (self.now.tracks, self.now.kennungen) = Platz::trennen(liste);
        true
    }

    /// „Zufall“ ist umgestellt: Gemischt nennt Soloist die Reihenfolge, danach gilt wieder die der Liste
    fn umgestellt(&mut self, an: bool) {
        if an && !self.shuffle {
            // (die gemischte Reihenfolge beginnt mit dem laufenden Lied)
            self.geordnet = self.now.plaetze();
            (self.now.tracks, self.now.kennungen) = Platz::trennen(vec![self.laeuft()]);
            self.now.track_index = Some(0);
        }
        if !an && self.shuffle {
            let hier = self.laeuft();
            let mut liste = std::mem::take(&mut self.geordnet);
            // (gemischt hat Soloist mehr Lieder genannt als vorher in der Reihenfolge: So viele sind es, die Namen kommen noch)
            let mindestens = self.now.tracks.len().max(self.ganz.bestaetigt.unwrap_or(0));
            if mindestens > liste.len() {
                liste.resize(mindestens, Platz::default());
                self.liste_fragen = Some((now_ms(), 0));
            }
            let mut dort = (0..liste.len()).filter(|n| !hier.name.is_empty() && liste[*n].gleich(&hier));
            let nummer = dort.next().filter(|_| dort.next().is_none()).map(|n| n as u32);
            (self.now.tracks, self.now.kennungen) = Platz::trennen(liste);
            self.now.track_index = nummer;
        }
        self.schritte.clear();
        self.pruefung = None;
        (self.vorwaerts, self.am_letzten) = (0, false);
        self.shuffle = an;
        self.ganz.gesprungen = true;
        self.now.tracks_ganz = false;
    }

    /// Der Sprung klappt nicht: das Album neu starten und Titel für Titel vorspulen
    fn sprung_aufgeben(&mut self) -> Vec<Value> {
        let Some(s) = &self.sprung else { return vec![] };
        let (track, laut) = (s.ziel, s.restore_volume);
        // („Zufall“, und das Lied steht nicht an: Es ist dann nicht irgendein anderes, sondern beginnt neu an seinem Platz im Album)
        // (inzwischen noch einmal getippt, und der Tipp wartet auf diesen Sprung: Dann gleich zu diesem Lied)
        let lied = match self.tipp.take_if(|_| self.shuffle && self.logged_in) {
            Some((_, lied)) => Some(lied).filter(|l| !l.name.is_empty()),
            None => s.lied.clone(),
        };
        if let Some(lied) = lied.filter(|_| self.shuffle && self.logged_in) {
            let Some(platz) = self.geordnet.iter().position(|p| p.gleich(&lied)) else { return self.nicht_geschafft() };
            log::warn!("Spotify: das gewählte Lied steht nicht an, starte die Liste dafür neu");
            (self.sprung, self.nachsehen) = (None, true);
            return self.on_command(SpotifyCmd::AlbumLied(platz as u32, lied));
        }
        // (die Zeile hatte keinen Namen, und die gemischte Reihenfolge gibt es nach einem Neustart nicht mehr)
        if self.shuffle && self.logged_in {
            return self.nicht_geschafft();
        }
        let Some(uri) = self.context_uri.clone().filter(|_| self.logged_in) else {
            // (ohne Anmeldung startet nichts: weiter, wo es gerade ist, aber nicht länger stumm)
            log::warn!("Spotify: Sprung zum Titel kam nicht an");
            self.berichten(track, SprungEnde::KamNichtAn);
            self.sprung = None;
            self.emit();
            return vec![self.laut(laut)];
        };
        log::warn!("Spotify: Sprung zum Titel kam nicht an, starte das Album neu");
        if let Some(m) = &mut self.messung {
            m.neustart = true;
        }
        (self.gesucht, self.nachsehen) = (self.sprung.take().and_then(|s| s.lied), true);
        self.on_command(SpotifyCmd::Play { uri, track, position_ms: 0, shuffle: false })
    }

    /// Auch ein zweiter Versuch sucht das Lied
    fn lied_merken(&mut self, lied: &Platz) {
        if let Some((_, befehl, _)) = &mut self.warte {
            *befehl = mit_lied(befehl.clone(), Some(lied));
        }
        if let Some(a) = &mut self.anfang {
            a.befehl = mit_lied(a.befehl.clone(), Some(lied));
        }
    }

    fn liste_beginnt(&self) -> bool {
        self.erstes > 0 && now_ms().saturating_sub(self.schritte_seit) < SCHRITTE_STILL_MS
    }

    /// Ein Lied ist gewählt und noch nicht da, oder es stehen noch Schritte aus
    fn sprung_offen(&self) -> bool {
        self.sprung.is_some() || self.resume.is_some() || self.warte.is_some() || self.tipp.is_some() || self.erstes > 1 || !self.schritte.is_empty()
    }

    /// Bei Zufall einen Titel gewählt, den Soloist noch nicht eingereiht hatte: Er läuft jetzt, ab hier wieder gemischt
    fn mischen_nachholen(&mut self) -> Vec<Value> {
        self.schritte_pruefen();
        if self.umstellen.is_some() && !self.sprung_offen() {
            return self.umstellen.take().map(|an| self.mischen_stellen(an)).unwrap_or_default();
        }
        if !self.danach_mischen || self.resume.is_some() || self.sprung.is_some() || self.warte.is_some() || self.now.status != Status::Playing {
            return vec![];
        }
        self.mischen_stellen(true)
    }

    /// „Zufall“ sofort an oder aus
    fn mischen_stellen(&mut self, an: bool) -> Vec<Value> {
        self.zufall_seit = now_ms();
        self.umgestellt(an);
        self.danach_mischen = false;
        self.emit();
        // (danach stehen die Titel in anderer Reihenfolge an)
        self.queue_requested = true;
        vec![cmd_with("set_shuffle", "enabled", json!(an)), cmd_with("get_queue", "limit", json!(0))]
    }

    /// Sobald nach dem Start etwas von Soloist kommt: Mischt er so, wie es sein soll?
    fn mischen_fragen(&mut self) -> Option<Value> {
        let a = self.anfang.as_mut().filter(|a| a.gefragt.is_none())?;
        a.gefragt = Some(now_ms());
        Some(cmd("get_state"))
    }

    /// Soloist sagt, ob er mischt. Anders als gewollt: Jetzt ist die Liste geladen, und das Umstellen wirkt. Also noch
    /// einmal von vorn. Ergebnis: Befehle, und ob die Liste neu beginnt
    fn mischt_gemeldet(&mut self, optionen: &Value) -> (Vec<Value>, bool) {
        let Some(mischt) = optionen["shuffle"].as_bool() else { return (vec![], false) };
        // (vor der eigenen Frage kann es noch eine Meldung von vorher sein)
        let Some((a, zweiter)) = self.anfang.as_ref().filter(|a| a.gefragt.is_some()).map(|a| (a.befehl.clone(), a.zweiter)) else { return (vec![], false) };
        self.mischt = Some(mischt);
        if mischt == self.shuffle {
            return (self.anfang_ende(), false);
        }
        log::warn!("Spotify: Zufall steht bei Soloist auf {mischt} statt {}{}", self.shuffle, if zweiter { ", auch nach dem zweiten Start" } else { ", starte die Liste noch einmal" });
        let danach_mischen = self.danach_mischen;
        if zweiter {
            let mut out = self.anfang_ende();
            out.extend(self.mischen_stellen(self.shuffle));
            self.danach_mischen = danach_mischen;
            return (out, false);
        }
        // (ein Tipp, der darauf wartet, gilt weiter)
        let tipp = self.tipp.take();
        let out = self.on_command(a);
        (self.tipp, self.danach_mischen) = (tipp, danach_mischen);
        if let Some(a) = &mut self.anfang {
            a.zweiter = true;
        }
        (out, true)
    }

    /// Geklärt, zu lange gewartet oder etwas anderes gedrückt: wieder zu hören (beim Vorspulen erst am Ziel)
    fn anfang_ende(&mut self) -> Vec<Value> {
        self.now.mischt_vielleicht = false;
        let laut = self.anfang.take().and_then(|a| a.stumm).filter(|_| !self.stumm());
        laut.map(|v| self.laut(v)).into_iter().collect()
    }

    /// Soloist nennt, was läuft. Ist es etwas anderes, als die Box gestartet hat, kam es vom Handy: Ab jetzt zählt das, auch
    /// für Sprünge und beim Neuladen
    fn kontext_gemeldet(&mut self, uri: &str) -> Vec<Value> {
        // (nur ein Wechsel sagt etwas: Gleich nach einem Start kann noch das Vorige kommen)
        if self.kontext.replace(uri.to_string()).as_deref() == Some(uri) {
            return vec![];
        }
        let gleich = |x: &Option<String>| x.as_deref().is_some_and(|x| gleiche_adresse(x, uri));
        if gleich(&self.context_uri) {
            // (was davor kam, war noch das Vorige; ab jetzt startet es nur noch das Handy)
            (self.eigen_offen, self.kontext_eigen) = (false, None);
            return vec![];
        }
        if gleich(&self.kontext_eigen) {
            return vec![];
        }
        if art_und_kennung(uri).is_none() {
            log::info!("Spotify spielt von selbst etwas anderes");
            return vec![];
        }
        // (die erste Adresse nach einem eigenen Start gehört dazu, auch wenn sie spät kommt und anders lautet: Lieber einmal
        // das Handy nicht erkennen als dem Kind „Vom Handy gestartet“ zeigen und seine Stelle vergessen)
        let erste = self.eigen_offen && self.kontext_eigen.is_none();
        if erste || self.warte.is_some() || self.startet.is_some() || now_ms().saturating_sub(self.eigen_seit) < EIGEN_MS {
            self.kontext_eigen = Some(uri.to_string());
            return vec![];
        }
        self.vom_handy(Some(uri.to_string()))
    }

    /// Jemand hat am Handy etwas gestartet (`uri`, wenn Soloist es nennt)
    fn vom_handy(&mut self, uri: Option<String>) -> Vec<Value> {
        log::info!("Spotify: am Handy gestartet");
        self.pruefung = None;
        let mut out = Vec::new();
        let anderes = uri.is_some() && uri != self.context_uri;
        if self.stumm() {
            let laut = self.eigentliche_lautstaerke();
            (self.resume, self.sprung, self.anfang) = (None, None, None);
            out.push(self.laut(laut));
        }
        (self.umstellen, self.wache) = (None, None);
        (self.anfang, self.tipp, self.danach_mischen, self.pause, self.kontext_eigen) = (None, None, false, Pause::Nein, None);
        self.eigen_offen = false;
        (self.zurueckgenommen, self.messung) = (None, None);
        self.now.mischt_vielleicht = false;
        self.now.fremd = Some(uri.clone().or(self.context_uri.clone()).unwrap_or_default());
        if anderes || self.context_uri.is_none() {
            self.context_uri = uri;
            self.shuffle = self.mischt.unwrap_or(false);
            self.now.zufall = Some(self.shuffle);
            // (ohne Adresse fiel es am laufenden Titel auf, dann ist er schon der neue)
            (self.handy_titel_fehlt, self.handy_davor, self.handy_ohne_vorige) = (anderes, self.now.plaetze(), false);
            (self.now.tracks_ganz, self.now.track_index, self.ganz) = (false, None, Ganz::default());
            self.now.tracks.clear();
            self.geordnet.clear();
            self.schritte.clear();
            self.erstes = 0;
            self.liste_fragen = self.context_uri.as_deref().is_some_and(ist_liste).then(|| (now_ms(), 0));
            // (die Reihenfolge und ob gemischt wird; beides weiß Soloist selbst, Spotify wird dafür nicht gefragt)
            self.queue_requested = true;
            out.extend([cmd("get_state"), cmd_with("get_queue", "limit", json!(0))]);
        }
        self.emit();
        out
    }

    /// Nach jedem gemeldeten Stand: Spielt Soloist, ohne dass die Box ihn gestartet oder nachdem sie ihn angehalten hat?
    fn handy_pruefen(&mut self) -> Vec<Value> {
        if self.now.status != Status::Playing {
            if self.pause == Pause::Gesendet && self.now.status != Status::Loading {
                self.pause = Pause::Steht;
            }
            return vec![];
        }
        // („Pause“ und gleich wieder angetippt: „spielt“ kann die späte Antwort darauf sein)
        let eben = now_ms().saturating_sub(self.taste_seit) < SCHRITTE_STILL_MS;
        // (einmal: Danach ist es wirklich jemand am Handy)
        if self.spaeter_start.take().is_some_and(|t| now_ms().saturating_sub(t) < SPAETER_START_MS) {
            log::info!("Spotify: ein zurückgenommener Start kam doch noch an, wieder angehalten");
            (self.now.status, self.pause) = (Status::Paused, Pause::Gesendet);
            return vec![cmd("pause")];
        }
        if self.now.fremd.is_none() && (self.context_uri.is_none() || self.pause == Pause::Steht && !eben) && self.warte.is_none() {
            // (nur ein Name, der wie eine Playlist aussieht: Von selbst Gespieltes hat keinen)
            let uri = self.kontext.clone().filter(|k| art_und_kennung(k).is_some() && self.kontext_eigen.as_ref() != Some(k));
            return self.vom_handy(uri);
        }
        vec![]
    }

    /// Soloist sagt, ob er mischt. Anders als die Box es zuletzt gestellt hat: Das war jemand am Handy
    fn zufall_gemeldet(&mut self, optionen: &Value) -> Vec<Value> {
        let Some(mischt) = optionen["shuffle"].as_bool() else { return vec![] };
        self.mischt = Some(mischt);
        let eben = now_ms().saturating_sub(self.zufall_seit) < ZUFALL_MS;
        if mischt == self.shuffle || eben || self.stumm() || self.anfang.is_some() || self.warte.is_some() || self.danach_mischen || !self.context_uri.as_deref().is_some_and(ist_liste) {
            return vec![];
        }
        log::info!("Spotify: „Zufall“ am Handy {}", if mischt { "eingeschaltet" } else { "ausgeschaltet" });
        self.umgestellt(mischt);
        self.now.zufall = Some(mischt);
        self.emit();
        self.queue_requested = true;
        vec![cmd_with("get_queue", "limit", json!(0))]
    }

    /// Der letzte Sprung ist zu Ende: Weiter zu dem Titel, den das Kind inzwischen angetippt hat
    fn tipp_nachholen(&mut self) -> Vec<Value> {
        if self.tipp.is_none() || self.stumm() || self.warte.is_some() || self.now.status == Status::Idle {
            return vec![];
        }
        let Some((n, lied)) = self.tipp.take() else { return vec![] };
        // (die Liste kann sich verschoben haben; Titel, deren Namen noch fehlen, findet nur die Nummer)
        // (angetippt, bevor „Zufall“ gedrückt wurde: Die Nummer zählt in der Reihenfolge, die Soloist noch hat)
        let umstellen = self.umstellen.take();
        let out = self.on_command(if lied.name.is_empty() { SpotifyCmd::Track(n) } else { SpotifyCmd::Lied(n, lied) });
        self.umstellen = umstellen;
        out
    }

    /// Was das Display während eines stummen Sprungs zeigt: gleich den gewählten Titel. Die Titel dazwischen rauschten
    /// sonst alle durch die Anzeige (Rückmeldung 24.12.2026: Titel 50 einer Playlist)
    fn unterwegs(&self, ziel: u32) -> NowPlaying {
        let gesucht = self.sprung.as_ref().and_then(|s| s.lied.clone()).or_else(|| self.resume.as_ref().and_then(|r| r.lied.clone())).map(|l| l.name);
        let title = gesucht.or_else(|| self.now.tracks.get(ziel as usize).cloned()).unwrap_or_default();
        NowPlaying { status: Status::Loading, title, subtitle: String::new(), cover: self.bild.clone(), track_index: Some(ziel), position_ms: 0, duration_ms: 0, ..self.now.clone() }
    }

    /// Nachfragen, ob der Sprung angekommen ist
    fn sprung_tick(&mut self) -> Vec<Value> {
        let Some(s) = self.sprung.as_mut() else { return vec![] };
        let her = now_ms().saturating_sub(s.seit);
        // (keine Antwort auf die Fragen: Da geht nichts mehr. Stehen noch Schritte aus, kann er auch nur stocken; begänne die Playlist
        // jetzt neu, zählten sie dort mit)
        let schweigt = if self.schritte.is_empty() { SPRUNG_SCHWEIGT_MS } else { SPRUNG_MAX_MS };
        if s.gefragt && her >= SPRUNG_FRAGEN_MS * (s.fragen - 1) + schweigt {
            return self.sprung_aufgeben();
        }
        if s.gefragt || her < SPRUNG_FRAGEN_MS * (s.fragen + 1) {
            return vec![];
        }
        (s.gefragt, s.fragen) = (true, s.fragen + 1);
        self.queue_requested = true;
        vec![cmd_with("get_queue", "limit", json!(0))]
    }

    /// Kurz nach dem Start kennt Soloist oft nur die nächsten paar Titel: noch ein paar Mal nachfragen
    fn liste_tick(&mut self) -> Vec<Value> {
        let Some((seit, mal)) = self.liste_fragen else { return vec![] };
        let Some(&nach) = LISTE_FRAGEN_MS.get(mal) else {
            self.liste_fragen = None;
            return vec![];
        };
        // (beim stummen Vorspulen nicht dazwischenfragen)
        if now_ms().saturating_sub(seit) < nach || self.stumm() || self.warte.is_some() {
            return vec![];
        }
        self.liste_fragen = Some((seit, mal + 1));
        self.ganz.offen = true;
        self.queue_requested = true;
        vec![cmd_with("get_queue", "limit", json!(0))]
    }

    /// Läuft jetzt das Ziel des Sprungs? Es zählt das Lied; ist es namenlos, die Nummer. Solange noch Schritte ausstehen, ist es
    /// vielleicht nur ein gleiches auf dem Weg
    fn am_ziel(&self) -> bool {
        let Some(s) = &self.sprung else { return false };
        match &s.lied {
            Some(l) if !self.now.title.is_empty() => l.gleich(&self.laeuft()),
            _ => self.now.track_index == Some(s.ziel),
        }
    }

    /// Gibt es das Ziel des Sprungs sicher nur einmal? Fehlen noch Namen, weiß die Box es nicht
    fn ziel_eindeutig(&self) -> bool {
        let Some(l) = self.sprung.as_ref().and_then(|s| s.lied.as_ref()) else { return false };
        let mal = |n: &usize| self.now.platz(*n).gleich(l);
        !self.now.tracks.iter().any(String::is_empty) && (0..self.now.tracks.len()).filter(mal).count() == 1
    }

    fn angekommen(&mut self) -> Vec<Value> {
        let Some(s) = self.sprung.take() else { return vec![] };
        if !self.schritte.is_empty() {
            self.ueberlagert = Some(now_ms());
        }
        self.wache_stellen(s.ziel, s.lied.clone());
        self.schritte.clear();
        self.tipp_seit = None;
        self.berichten(s.ziel, if s.lied.is_some() && !self.now.title.is_empty() { SprungEnde::Lied } else { SprungEnde::Nummer });
        // (danach kommt vielleicht nichts mehr, und die Box zeigte weiter „lädt“)
        let mut out: Vec<Value> = s.weiter.map(|ms| cmd_with("seek", "position_ms", json!(ms))).into_iter().collect();
        if let Some(ms) = s.weiter {
            self.now.position_ms = ms;
        }
        self.emit();
        out.push(self.laut(s.restore_volume));
        out
    }

    /// Die Warteschlange während eines Sprungs: Ist er angekommen, und wenn nicht, wohin geht es von hier? `p`: Nummer des
    /// laufenden Lieds, wenn sie sicher ist. `antwort`: Die Box hat danach gefragt
    fn sprung_pruefen(&mut self, f: &Fenster, p: Option<usize>, antwort: bool) -> Vec<Value> {
        let laufen = self.schritte_laufen();
        let Some(s) = self.sprung.as_mut() else { return vec![] };
        let gefragt = antwort && std::mem::take(&mut s.gefragt) && !laufen;
        let (ziel, lied, versuche, neu_geladen) = (s.ziel, s.lied.clone(), s.versuche, s.neu_geladen);
        let am_ende = !laufen && f.danach.is_empty() && self.schritte.front() == Some(&1);
        if am_ende || now_ms().saturating_sub(self.schritte_seit) >= SPRUNG_MAX_MS && gefragt {
            self.schritte.clear();
        }
        if self.am_ziel() && (gefragt && self.ziel_eindeutig() || self.schritte.is_empty()) {
            return self.angekommen();
        }
        // (nur auf die eigene Frage: Alle Schritte sind durch, Soloist hat bloß nicht jeden gemeldet. Geht es hin und zurück, sagt
        // die Nummer das nicht)
        let dort: i64 = i64::from(self.now.track_index.unwrap_or(0)) + self.schritte.iter().map(|s| i64::from(*s)).sum::<i64>();
        let eine_richtung = self.schritte.iter().all(|s| Some(s) == self.schritte.front());
        if gefragt && !self.schritte.is_empty() && eine_richtung && p.is_some_and(|p| p as i64 == dort) {
            self.schritte.clear();
            self.now.track_index = u32::try_from(dort).ok();
            if dort != i64::from(ziel) {
                return self.nachlegen();
            }
        }
        if !self.schritte.is_empty() || p.is_none() && !gefragt {
            // (die alten Schritte sind noch nicht durch: nur weiter fragen)
            return vec![];
        }
        // („Weiter“ mitten im Sprung wollte hinter das letzte Lied: Dort ist Schluss)
        if let (None, Some(n), true) = (&lied, p, f.danach.is_empty())
            && ziel as usize > n
            && let Some(s) = &mut self.sprung
        {
            s.ziel = n as u32;
            return self.angekommen();
        }
        let bei = p.map(|p| p as i64);
        let um = match &lied {
            None => bei.map(|n| i64::from(ziel) - n),
            Some(l) => {
                let vor = f.danach.iter().position(|x| x.gleich(l)).map(|n| n as i64 + 1);
                let zurueck = f.davor.iter().rev().position(|x| x.gleich(l)).map(|n| -(n as i64) - 1);
                let liste = bei.and_then(|n| (0..self.now.tracks.len()).filter(|i| self.now.platz(*i).gleich(l)).map(|i| i as i64 - n).min_by_key(|um| (n + um - i64::from(ziel)).abs()));
                let naeher = |um: &i64| bei.map_or(um.abs(), |n| (n + um - i64::from(ziel)).abs());
                [vor, zurueck, liste].into_iter().flatten().filter(|um| *um != 0).min_by_key(naeher)
            }
        };
        if let Some(um) = um.filter(|um| *um != 0 && versuche < SPRUNG_VERSUCHE) {
            log::info!("Spotify: Sprung zum Titel, {}. Nachbessern", versuche + 1);
            if let Some(s) = &mut self.sprung {
                (s.versuche, s.seit, s.fragen) = (versuche + 1, now_ms(), 0);
                s.ziel = bei.map_or(ziel, |n| (n + um).max(0) as u32);
            }
            // (weiß die Box die Nummer nicht, zählt nur, wie weit das Lied von hier weg ist)
            self.now.track_index = bei.unwrap_or(i64::from(ziel) - um).try_into().ok();
            return self.springen();
        }
        if !neu_geladen {
            return self.sprung_aufgeben();
        }
        if lied.is_none() || um.is_some() {
            // (auch frisch geladen nicht hinzubekommen)
            return self.nicht_geschafft();
        }
        // Frisch geladen, und es steht nirgends. Fehlen darf es aber nur, wenn die Box die ganze Liste kennt
        let laenge = self.now.tracks.len();
        let ganz = !self.now.tracks.iter().any(String::is_empty) && f.danach.len() < VORAUS_HOECHSTENS;
        let Some(s) = self.sprung.as_mut() else { return vec![] };
        if ganz && (f.danach.is_empty() || gefragt && s.laenge == laenge) {
            return self.lied_fehlt();
        }
        if gefragt {
            s.laenge = laenge;
        }
        match s.fragen > LISTE_FRAGEN_MS.len() as u64 {
            true if s.weiter.is_some() => self.lied_fehlt(),
            true => self.nicht_geschafft(),
            false => vec![],
        }
    }

    /// Ein Sprung ist zu Ende, so oder so: für Protokoll und Diagnose
    fn berichten(&mut self, ziel: u32, ende: SprungEnde) {
        self.bericht_schreiben();
        self.bericht = Some(Bericht { ziel, gezaehlt: self.now.track_index, ende, seit: now_ms() });
        // (nur nach der Ankunft kommt noch eine Warteschlange von dort)
        if !matches!(ende, SprungEnde::Lied | SprungEnde::Nummer) {
            self.bericht_schreiben();
        }
    }

    fn bericht_schreiben(&mut self) {
        let Some(b) = self.bericht.take() else { return };
        let (davor, danach) = self.genannt;
        let gezaehlt = b.gezaehlt.map_or("unbekannt".into(), |n| (n + 1).to_string());
        log::info!("Spotify: Sprung zu Nummer {}: {}; gezählt {gezaehlt}, Soloist nennt {davor} vorige und {danach} kommende", b.ziel + 1, b.ende.text());
        let e = D::SoloistSprungEnde { ziel: b.ziel + 1, gezaehlt: b.gezaehlt.map(|n| n + 1), davor: davor as u32, danach: danach as u32, ende: b.ende };
        #[cfg(test)]
        self.berichtet.push(e.clone());
        diagnose::ereignis(e);
    }

    /// Das angetippte Lied kommt nicht: anhalten und es sagen, statt ein anderes zu spielen oder weiter stumm zu laden
    fn nicht_geschafft(&mut self) -> Vec<Value> {
        log::warn!("Spotify: das gewählte Lied kommt nicht, angehalten");
        self.pruefung = None;
        let laut = self.eigentliche_lautstaerke();
        let ziel = self.sprung.as_ref().map(|s| s.ziel).or(self.resume.as_ref().map(|r| r.ziel)).unwrap_or(0);
        self.berichten(ziel, SprungEnde::ZuLange);
        (self.sprung, self.resume, self.anfang, self.warte, self.tipp_seit) = (None, None, None, None, None);
        (self.danach_mischen, self.now.mischt_vielleicht) = (false, false);
        // (kommt doch noch etwas an, hält die Box es wieder an)
        self.spaeter_start = Some(now_ms());
        (self.now.status, self.pause, self.now.nicht_geschafft) = (Status::Paused, Pause::Gesendet, true);
        self.emit();
        vec![cmd("pause"), self.laut(laut)]
    }

    /// Das angetippte Lied steht nicht mehr in der Playlist: kein anderes spielen, sondern anhalten und es sagen
    fn lied_fehlt(&mut self) -> Vec<Value> {
        let Some(s) = self.sprung.take() else { return vec![] };
        self.pruefung = None;
        if s.weiter.is_some() {
            log::info!("Spotify: Das gemerkte Lied steht nicht mehr in der Playlist, weiter mit dem an seinem Platz");
            self.berichten(s.ziel, SprungEnde::Fehlt);
            self.tipp_seit = None;
            self.emit();
            return vec![self.laut(s.restore_volume)];
        }
        log::warn!("Spotify: das gewählte Lied steht nicht mehr in der Playlist");
        self.berichten(s.ziel, SprungEnde::Fehlt);
        (self.now.status, self.pause, self.now.nicht_da) = (Status::Paused, Pause::Gesendet, true);
        self.emit();
        vec![cmd("pause"), self.laut(s.restore_volume)]
    }

    fn spielt(&self) -> bool {
        matches!(self.now.status, Status::Playing | Status::Loading)
    }

    /// Wächter: Schweigt Soloist, fragt die Box nach; kommt auch dann nichts, hängt er
    fn waechter(&mut self) -> Vec<Value> {
        if !self.logged_in {
            return vec![];
        }
        if let Some(seit) = self.gefragt {
            if seit.elapsed() >= STUMM_MAX {
                self.gefragt = None;
                self.letzte = Instant::now();
                if self.antwortet {
                    self.tot = Some(Haengt::Stumm);
                }
            }
            return vec![];
        }
        if self.letzte.elapsed() < if self.spielt() { STILL_SPIELT } else { STILL_SONST } {
            return vec![];
        }
        self.gefragt = Some(Instant::now());
        self.ping = true;
        vec![cmd("get_state")]
    }

    /// Antwort auf die Nachfrage des Wächters: „spielt“, kommt aber nicht voran?
    /// (Am Anfang eines Titels kümmert sich `haenger` darum.)
    fn steht_pruefen(&mut self) {
        let stelle = self.position_anchor.0;
        let still = self.position_anchor.2 <= 0.0 && self.spielt() && !self.stumm() && self.warte.is_none();
        if !still || (self.now.status == Status::Playing && stelle <= HAENGT_ANFANG_MS) {
            // (nur wenn es wirklich läuft, zählen die Versuche von vorn)
            if self.position_anchor.2 > 0.0 {
                self.steht_versuche = 0;
            }
            self.steht = None;
            return;
        }
        let gesehen = match self.steht {
            Some((s, n)) if s == stelle => n + 1,
            _ => 1,
        };
        self.steht = Some((stelle, gesehen));
        if gesehen >= 3 && self.steht_versuche < 2 && NEU_LADEN.load(Ordering::Relaxed) {
            self.steht = None;
            self.steht_faellig = Some(self.steht_versuche);
            self.steht_versuche += 1;
        }
    }

    /// Ein Start, von dem noch nichts zu hören war: noch ohne Antwort, oder die Box spult noch vor
    fn offener_start(&self) -> Option<SpotifyCmd> {
        if let Some((_, befehl, _)) = &self.warte {
            return Some(befehl.clone());
        }
        let r = self.resume.as_ref()?;
        let start = SpotifyCmd::Play { uri: self.context_uri.clone()?, track: r.ziel, position_ms: r.position_ms, shuffle: self.shuffle };
        Some(mit_lied(start, r.lied.as_ref()))
    }

    /// Womit es nach einem Neustart weitergeht: dasselbe Album, derselbe Titel, dieselbe Stelle
    fn weiter(&self) -> Option<SpotifyCmd> {
        // (angehalten, auch wenn Soloist es noch nicht bestätigt hat)
        if self.pause != Pause::Nein {
            return None;
        }
        if let Some((_, befehl, _)) = &self.warte {
            return Some(befehl.clone());
        }
        let uri = self.context_uri.clone().filter(|_| self.spielt())?;
        if let Some(s) = &self.sprung {
            let start = SpotifyCmd::Play { uri, track: s.ziel, position_ms: s.weiter.unwrap_or(0), shuffle: false };
            return Some(mit_lied(start, s.lied.as_ref()));
        }
        let (track, position_ms) = match &self.resume {
            Some(r) => (r.ziel, r.position_ms),
            // (bei Zufall stimmt die Nummer nach dem Neustart nicht mehr)
            None if self.shuffle => (0, 0),
            None => (self.now.track_index.unwrap_or(0), self.stelle()),
        };
        // (die Playlist kann inzwischen anders sein: Es zählt das Lied, nicht die Nummer)
        let hier = Some(self.laeuft()).filter(|l| self.resume.is_none() && !l.name.is_empty());
        Some(mit_lied(SpotifyCmd::Play { uri, track, position_ms, shuffle: self.shuffle }, self.resume.as_ref().and_then(|r| r.lied.as_ref()).or(hier.as_ref())))
    }

    fn neu_laden(&mut self) -> Vec<Value> {
        self.weiter().map(|c| self.on_command(c)).unwrap_or_default()
    }

    /// Soloist ist von selbst ausgegangen, während er spielte: nach dem Neustart weiterspielen
    /// Die Box beendet Soloist, weil er sich auf Probe nicht anmeldet: Ein offener Wunsch geht mit zum nächsten. Auch der
    /// noch nicht verschickte, der auf die Anmeldung wartete
    fn wunsch_retten(&mut self, nachholen: &mut Option<(SpotifyCmd, Instant)>) {
        if let Some(c) = self.weiter().or_else(|| self.nachholen.take()) {
            *nachholen = Some((c, Instant::now()));
        }
    }

    fn nach_absturz(&self, code: Option<i32>, nachholen: &mut Option<(SpotifyCmd, Instant)>) {
        if code != Some(0) {
            *nachholen = self.weiter().map(|c| (c, Instant::now()));
        }
    }

    /// Wo der Titel nach der letzten Meldung jetzt steht
    fn stelle(&self) -> u64 {
        let (pos, stamp, speed) = self.position_anchor;
        pos + (now_ms().saturating_sub(stamp) as f64 * speed.max(0.0)) as u64
    }

    /// Steht der Titel am Anfang, obwohl er spielt? Nach jeder Meldung von Soloist.
    fn haenger_pruefen(&mut self) {
        let am_anfang = self.now.status == Status::Playing && !self.stumm() && self.stelle() <= HAENGT_ANFANG_MS;
        if !am_anfang {
            // (während des Neuladens zählen die Versuche weiter; erst wenn er wirklich läuft, ist es gut)
            if self.now.status == Status::Playing && !self.stumm() {
                self.haenger = None;
            }
            return;
        }
        if self.haenger.as_ref().is_none_or(|h| !self.now.title.is_empty() && h.titel != self.now.title) {
            self.haenger = Some(Haenger { titel: self.now.title.clone(), seit: now_ms(), gefragt: false, versuche: 0 });
        }
    }

    /// Nachfragen, wenn ein Titel zu lange am Anfang steht
    fn haenger_tick(&mut self) -> Vec<Value> {
        let stumm = self.stumm();
        match &mut self.haenger {
            Some(h) if !h.gefragt && self.now.status == Status::Playing && !stumm && now_ms().saturating_sub(h.seit) >= HAENGT_MS => {
                h.gefragt = true;
                vec![cmd("get_state")]
            }
            _ => vec![],
        }
    }

    /// Soloists Antwort auf die Nachfrage: steht er noch, denselben Titel neu laden (stumm, bis er da ist)
    fn haenger_antwort(&mut self) -> Vec<Value> {
        let Some(h) = self.haenger.as_mut().filter(|h| h.gefragt) else { return vec![] };
        if h.versuche >= HAENGT_VERSUCHE || !NEU_LADEN.load(Ordering::Relaxed) {
            if h.versuche < u8::MAX {
                log::warn!("Spotify: ein Titel steht bei 0:00 (nach {} Versuchen)", h.versuche);
                h.versuche = u8::MAX;
            }
            return vec![];
        }
        h.versuche += 1;
        h.gefragt = false;
        h.seit = now_ms();
        log::warn!("Spotify: ein Titel steht bei 0:00, lade ihn neu (Versuch {})", h.versuche);
        let Some(uri) = self.context_uri.clone() else { return vec![] };
        // (ohne sichere Nummer begänne ein anderes Lied)
        let Some(track) = self.now.track_index else { return vec![cmd_with("seek", "position_ms", json!(0))] };
        self.on_command(SpotifyCmd::Play { uri, track, position_ms: 0, shuffle: self.shuffle })
    }

    /// Soloist hat einen Status gemeldet; ist jetzt etwas zu hören, ist der Start geschafft
    fn start_status(&mut self, status: Option<&str>) {
        if self.now.status == Status::Playing && !self.stumm() {
            self.startet = None;
        } else if let Some(s) = &mut self.startet {
            s.status = match status {
                Some("playing") => SoloistStatus::Spielt,
                Some("paused") => SoloistStatus::Angehalten,
                Some("buffering") => SoloistStatus::Puffert,
                _ => SoloistStatus::Aus,
            };
        }
    }

    /// Der Start dauert zu lange: einmal vermerken, woran er hängt
    fn start_haengt(&mut self) -> Option<D> {
        if self.now.status == Status::Playing && !self.stumm() {
            self.startet = None;
        }
        let s = self.startet.take_if(|s| now_ms().saturating_sub(s.seit) >= START_HAENGT_MS)?;
        Some(D::SoloistStartHaengt {
            status: s.status,
            titel_gewechselt: s.titel_gewechselt,
            vorspulen: self.resume.is_some(),
            titel_offen: self.resume.as_ref().map_or(0, |r| r.skips_left),
        })
    }

    /// Ein Tipp auf ein bestimmtes Lied wird gemerkt; jeder andere Befehl macht die offene Prüfung hinfällig
    fn pruefung_merken(&mut self, command: &SpotifyCmd) {
        let soll = match command {
            SpotifyCmd::Lied(n, lied) => Some((*n, lied.clone())),
            SpotifyCmd::Track(n) => Some((*n, self.now.platz(*n as usize))),
            SpotifyCmd::AlbumLied(n, lied) => Some((*n, lied.clone())),
            // (die Nummer gilt in der neu geladenen Liste, die es hier noch nicht gibt: zählt als nicht prüfbar)
            SpotifyCmd::AlbumTitel(n) => Some((*n, Default::default())),
            // (Lautstärke und Ähnliches ändern nichts daran, welches Lied laufen soll)
            SpotifyCmd::Play { .. } | SpotifyCmd::Weiter { .. } | SpotifyCmd::Pause | SpotifyCmd::Next | SpotifyCmd::Prev | SpotifyCmd::Shuffle(_) => {
                self.pruefung = None;
                return;
            }
            _ => return,
        };
        let bei = self.now.track_index.unwrap_or(0);
        self.pruefung = soll.map(|(n, soll)| crate::liedpruefung::Tipp::neu(soll, bei.abs_diff(n), now_ms()));
    }

    /// Jede Sekunde: Läuft das angetippte Lied, und zeigt die Box, was läuft?
    fn diagnose_pruefen(&mut self, jetzt: u64) {
        use crate::liedpruefung::Urteil;
        let spielt = self.now.status == Status::Playing && self.sprung.is_none() && self.resume.is_none() && self.anfang.is_none() && self.warte.is_none();
        let hier = self.laeuft();
        let (pos, stamp, speed) = self.position_anchor;
        let stelle = if speed > 0.0 { pos + (jetzt.saturating_sub(stamp) as f64 * speed) as u64 } else { self.now.position_ms };
        let rest = if self.now.duration_ms == 0 { u64::MAX } else { self.now.duration_ms.saturating_sub(stelle) };
        if let Some(t) = &mut self.pruefung {
            let (getippt, weite) = (t.getippt, t.weite);
            match t.sehen(jetzt, spielt.then_some((&hier, rest))) {
                Some(urteil) => {
                    self.pruefung = None;
                    #[cfg(test)]
                    self.geurteilt.push(urteil);
                    match urteil {
                        Urteil::Richtig => diagnose::lied_geprueft(Some(true)),
                        Urteil::NichtPruefbar => diagnose::lied_geprueft(None),
                        Urteil::Falsch => {
                            log::warn!("Spotify: Es läuft ein anderes Lied als angetippt");
                            if crate::liedpruefung::noch_melden(&mut self.falsch_gemeldet, std::time::Instant::now()) {
                                self.melden(D::LiedFalsch { weite: crate::diagnose::ereignis::SprungWeite::aus(weite) });
                            }
                        }
                    }
                }
                // (spielte nie ungestört: Das steht schon als aufgegebener Sprung da)
                None if jetzt.saturating_sub(getippt) > TIPP_MAX_MS + 2 * crate::liedpruefung::RUHE_MS => self.pruefung = None,
                None => {}
            }
        }
        // (a) eine andere Liste als nach dem eigenen Start genannt, ohne dass die Box das Handy erkannt hat
        let andere_liste = self.now.fremd.is_none()
            && self.kontext.as_ref().zip(self.kontext_eigen.as_ref()).is_some_and(|(k, e)| art_und_kennung(k).is_some() && k != e);
        // (b) die markierte Zeile heißt anders als das laufende Lied
        let andere_zeile = !self.shuffle
            && self.now.track_index.is_some_and(|n| {
                let zeile = self.now.platz(n as usize);
                !zeile.name.is_empty() && !hier.name.is_empty() && !zeile.gleich(&hier)
            });
        let ruhig = spielt && jetzt.saturating_sub(self.eigen_seit) >= 2 * crate::liedpruefung::RUHE_MS;
        if self.anzeige.sehen(jetzt, ruhig && (andere_liste || andere_zeile)) && crate::liedpruefung::noch_melden(&mut self.anders_gemeldet, std::time::Instant::now()) {
            log::warn!("Spotify: Die Box zeigt etwas anderes, als läuft");
            self.melden(D::AnzeigeAnders { liste: andere_liste });
        }
    }

    fn melden(&mut self, e: D) {
        #[cfg(test)]
        self.berichtet.push(e.clone());
        diagnose::ereignis(e);
    }

    fn needs_tick(&self) -> bool {
        self.logged_in || self.stumm() || self.warte.is_some() || self.haenger.as_ref().is_some_and(|h| !h.gefragt)
    }

    /// Soloist hat geantwortet: nicht mehr warten
    fn antwort(&mut self) {
        if self.warte.take().is_some() {
            self.abriss = None;
            diagnose::signal(crate::diagnose::regeln::Signal::SpotifyAntwort);
        }
    }

    /// Ein Befehl von außen (die eigenen Neustarts und Nachbesserungen gehen gleich an `on_command`)
    fn befehl(&mut self, command: SpotifyCmd) -> Vec<Value> {
        match &command {
            SpotifyCmd::Track(_) | SpotifyCmd::Lied(..) | SpotifyCmd::AlbumTitel(_) | SpotifyCmd::AlbumLied(..) => self.tipp_seit = Some(now_ms()),
            // (beim Weiterhören gilt die Frist eines früheren Tipps nicht)
            SpotifyCmd::Play { uri, position_ms, .. } | SpotifyCmd::Weiter { uri, position_ms, .. } => self.tipp_seit = self.ist_tipp(uri, *position_ms).then(now_ms),
            _ => {}
        }
        self.pruefung_merken(&command);
        self.messen(&command);
        self.on_command(command)
    }

    /// Läuft die Liste schon und es geht nicht an eine Stelle im Lied, war es ein Tipp nach dem Umsortieren
    fn ist_tipp(&self, uri: &str, position_ms: u64) -> bool {
        position_ms == 0 && self.spielt() && self.context_uri.as_deref().is_some_and(|x| gleiche_adresse(x, uri))
    }

    fn messen(&mut self, command: &SpotifyCmd) {
        let sprung = match command {
            SpotifyCmd::Play { uri, track, position_ms, .. } | SpotifyCmd::Weiter { uri, track, position_ms, .. } => {
                let tipp = self.ist_tipp(uri, *position_ms);
                Some((if tipp { SprungWeg::Tipp } else { SprungWeg::Weiterhoeren }, *track))
            }
            SpotifyCmd::Track(n) | SpotifyCmd::Lied(n, _) => Some((SprungWeg::Tipp, self.now.track_index.unwrap_or(0).abs_diff(*n))),
            SpotifyCmd::AlbumTitel(n) | SpotifyCmd::AlbumLied(n, _) => Some((SprungWeg::Tipp, *n)),
            SpotifyCmd::Pause | SpotifyCmd::Next | SpotifyCmd::Prev | SpotifyCmd::Shuffle(_) => None,
            SpotifyCmd::Resume | SpotifyCmd::Seek(_) | SpotifyCmd::LautNeu | SpotifyCmd::Duck(_) | SpotifyCmd::Restart(_) => return,
        };
        self.messung = sprung.filter(|_| self.logged_in).and_then(|(weg, n)| Some(Messung { seit: now_ms(), weg, weite: SprungWeite::aus(n)?, neustart: false }));
    }

    /// Es ist etwas zu hören: Der Sprung ist zu Ende
    fn ton_ist_da(&mut self) {
        if self.warte.is_some() || self.tipp.is_some() {
            return;
        }
        let Some(m) = self.messung.take() else { return };
        let ms = now_ms().saturating_sub(m.seit);
        if ms <= MESSUNG_MAX_MS {
            let e = D::SoloistSprung { weg: m.weg, weite: m.weite, ms, neustart: m.neustart };
            #[cfg(test)]
            self.gemessen.push(e.clone());
            diagnose::ereignis(e);
        }
    }

    /// Abgemeldet: warum, soweit die Box es weiß
    fn abgemeldet(&self) -> SpotifyState {
        match self.internet {
            Some(false) => SpotifyState::OhneInternet,
            _ if self.hilft => SpotifyState::Starting,
            _ => SpotifyState::NotPaired,
        }
    }

    /// (ehe Soloist etwas dazu gesagt hat, startet er noch; nur „kein Internet“ stimmt schon vorher)
    fn abgemeldet_zeigen(&self) {
        if !self.logged_in && (self.abgemeldet_gemeldet || self.internet == Some(false)) {
            let _ = self.events.send(EngineEvent::Spotify(self.abgemeldet()));
        }
    }

    fn on_command(&mut self, command: SpotifyCmd) -> Vec<Value> {
        if !self.logged_in {
            if let SpotifyCmd::Play { .. } | SpotifyCmd::Weiter { .. } = command {
                let s = self.abgemeldet();
                error(&self.events, match s {
                    SpotifyState::OhneInternet => "Spotify wartet auf das Internet",
                    SpotifyState::Starting => "Spotify meldet sich noch an",
                    _ => "Spotify ist mit keinem Konto verbunden",
                });
                let _ = self.events.send(EngineEvent::Spotify(s));
            }
            // (gleich angemeldet, dann käme der alte Wunsch)
            if let SpotifyCmd::Play { .. } | SpotifyCmd::Weiter { .. } = command {
                self.nachholen = None;
            } else if self.nachholen.is_some() && wunsch_anpassen(&command, &mut self.nachholen) {
                noch_einmal_tippen(&self.events);
            }
            return vec![];
        }
        if matches!(command, SpotifyCmd::Play { .. } | SpotifyCmd::Pause | SpotifyCmd::Next | SpotifyCmd::Prev | SpotifyCmd::Track(_) | SpotifyCmd::Lied(..) | SpotifyCmd::AlbumTitel(_) | SpotifyCmd::AlbumLied(..) | SpotifyCmd::Shuffle(_)) {
            // („Zufall“ wartet auf ihn)
            self.tipp = self.tipp.take().filter(|_| matches!(command, SpotifyCmd::Shuffle(_)));
            // (jeder Wunsch beendet sie. Nur wenn die Box die Liste selbst neu beginnt, bleibt gemerkt, dass sie schon einmal zurückging)
            self.wache = self.wache.take().filter(|w| w.3 && self.nachsehen && matches!(command, SpotifyCmd::Play { .. }));
        }
        if matches!(command, SpotifyCmd::Pause | SpotifyCmd::Resume | SpotifyCmd::Track(_) | SpotifyCmd::Lied(..)) && self.pause != Pause::Nein {
            self.taste_seit = now_ms();
        }
        self.wecken = match command {
            SpotifyCmd::Track(_) | SpotifyCmd::Lied(..) => self.wecken || self.pause != Pause::Nein,
            _ => false,
        };
        match command {
            SpotifyCmd::Pause => self.pause = if self.spielt() { Pause::Gesendet } else { Pause::Steht },
            SpotifyCmd::Play { .. } | SpotifyCmd::Resume | SpotifyCmd::Track(_) | SpotifyCmd::Lied(..) | SpotifyCmd::AlbumTitel(_) | SpotifyCmd::AlbumLied(..) | SpotifyCmd::Next | SpotifyCmd::Prev => self.pause = Pause::Nein,
            _ => {}
        }
        let zurueck = match command {
            SpotifyCmd::Play { .. } | SpotifyCmd::Resume | SpotifyCmd::Track(_) | SpotifyCmd::Lied(..) | SpotifyCmd::AlbumTitel(_) | SpotifyCmd::AlbumLied(..) | SpotifyCmd::Next | SpotifyCmd::Prev => {
                self.spaeter_start = None;
                self.zurueckgenommen.take()
            }
            _ => None,
        };
        // (ein neuer Start und ein Tipp auf einen Titel klären es selbst)
        if self.anfang.is_some() && matches!(command, SpotifyCmd::Next | SpotifyCmd::Prev | SpotifyCmd::Shuffle(_)) {
            let mut out = self.anfang_ende();
            out.extend(self.on_command(command));
            return out;
        }
        match command {
            SpotifyCmd::Play { uri, track, position_ms, shuffle } => {
                (self.eigen_seit, self.zufall_seit) = (now_ms(), now_ms());
                // (dieselbe Liste noch einmal: Was Soloist dazu schon genannt hat, gilt weiter)
                let gleich = |x: &Option<String>| x.as_deref().is_some_and(|x| gleiche_adresse(x, &uri));
                if !gleich(&self.context_uri) {
                    (self.kontext_eigen, self.eigen_offen) = (None, !gleich(&self.kontext));
                }
                // (Titelwechsel, die von vorher noch ausstehen, kommen vor dem ersten der neuen Liste. Dass Soloist geantwortet hat, heißt
                // nicht, dass sie durch sind: Es kann einer von ihnen gewesen sein)
                if !self.schritte.is_empty() || self.erstes > 0 {
                    self.ueberlagert = Some(now_ms());
                }
                let offen = self.warte.is_some() || now_ms().saturating_sub(self.schritte_seit) < SPRUNG_MAX_MS;
                // (derselbe Wunsch noch einmal, ehe Soloist geantwortet hat: Die Frist läuft weiter. Wer weitertippt, schöbe
                // sonst Wiederholung und Neustart immer wieder hinaus)
                let bisher = self.warte.as_ref().filter(|(_, b, _)| start_von(b) == Some((&uri, track, position_ms, shuffle)));
                let (seit, versuch) = bisher.map_or((now_ms(), 0), |(seit, _, versuch)| (*seit, *versuch));
                self.warte = Some((seit, SpotifyCmd::Play { uri: uri.clone(), track, position_ms, shuffle }, versuch));
                self.startet = Some(Startet { seit: now_ms(), status: SoloistStatus::Keiner, titel_gewechselt: false });
                self.shuffle = shuffle;
                self.danach_mischen = false;
                let mut out = vec![
                    cmd_with("set_shuffle", "enabled", json!(shuffle)),
                    cmd_with("set_repeat_track", "enabled", json!(false)),
                    cmd_with("set_repeat_context", "enabled", json!(false)),
                ];
                let is_list = uri.starts_with("spotify:album:") || uri.starts_with("spotify:playlist:");
                let restore = self.eigentliche_lautstaerke();
                self.sprung = None;
                // (mischte er zuletzt schon so, muss es dafür nicht still sein)
                let still = is_list && self.mischt != Some(shuffle);
                let befehl = SpotifyCmd::Play { uri: uri.clone(), track, position_ms, shuffle };
                self.anfang = is_list.then(|| Anfang { seit: now_ms(), befehl, gefragt: None, zweiter: false, stumm: still.then_some(restore) });
                let gesucht = self.gesucht.take();
                if is_list && (track > 0 || gesucht.is_some()) || position_ms > 0 {
                    self.duck_from = None;
                    self.resume = Some(PendingResume {
                        skips_left: if is_list { track } else { 0 },
                        position_ms,
                        restore_volume: restore,
                        started_ms: now_ms(),
                        ziel: if is_list { track } else { 0 },
                        gefragt: false,
                        fragen: 0,
                        lied: gesucht,
                        nachsehen: std::mem::take(&mut self.nachsehen),
                        ist_es: false,
                        gesehen: 0,
                        nummer_zaehlt: false,
                    });
                    out.push(self.laut(0));
                } else {
                    self.resume = None;
                    // (jedes Mal: Die Box weiß nicht sicher, wo Soloist steht. Mitten im stummen Vorspulen etwas anderes angetippt,
                    // oder die 0 galt als Wunsch aus der Spotify-App: Danach blieb alles still, 28.12.2026)
                    if still {
                        self.duck_from = None;
                        out.push(self.laut(0));
                    } else {
                        out.extend(self.laut_wieder());
                    }
                }
                self.context_uri = Some(uri.clone());
                self.liste_fragen = is_list.then(|| (now_ms(), 0));
                self.noch_alt = false;
                self.ganz = Ganz::default();
                self.bild.clear();
                self.schritte_pruefen();
                self.erstes = if offen { self.erstes } else { 0 }.saturating_add(self.schritte.len() as u8 + 1);
                self.schritte.clear();
                (self.schritte_seit, self.vorwaerts, self.am_letzten) = (now_ms(), 0, false);
                self.geordnet.clear();
                self.now = NowPlaying { status: Status::Loading, track_index: Some(0), mischt_vielleicht: is_list, ..NowPlaying::default() };
                self.emit();
                out.push(cmd_with("play", "uri", json!(uri)));
                out
            }
            SpotifyCmd::Pause => {
                self.startet = None;
                // (ab hier bestimmt wieder die Box)
                self.now.fremd = None;
                let mut out = vec![cmd("pause")];
                if let Some(start) = self.offener_start() {
                    // Der Start ist zurückgenommen: nicht noch einmal schicken, nicht weiter vorspulen, deswegen nichts neu starten
                    let laut = self.stumm().then(|| self.eigentliche_lautstaerke());
                    self.spaeter_start = self.warte.take().map(|_| now_ms());
                    self.zurueckgenommen = Some((start, self.danach_mischen));
                    (self.resume, self.anfang, self.danach_mischen) = (None, None, false);
                    (self.now.status, self.now.mischt_vielleicht) = (Status::Paused, false);
                    out.extend(laut.map(|v| self.laut(v)));
                    self.emit();
                } else {
                    out.extend(self.anfang_ende());
                }
                out
            }
            SpotifyCmd::Resume => {
                if let Some((start, mischen)) = zurueck {
                    let out = self.on_command(start);
                    self.danach_mischen = mischen;
                    return out;
                }
                let mut out = if self.gemeldet == Some(0) { self.laut_wieder() } else { vec![] };
                out.push(cmd("play"));
                out
            }
            SpotifyCmd::LautNeu => self.laut_wieder(),
            // (nach dem letzten kommt kein Titelwechsel: Der Schritt bliebe stehen, und das nächste „Zurück“ zählte falsch herum)
            SpotifyCmd::Next if self.am_letzten && self.sprung.is_none() && self.schritte.is_empty() => vec![cmd("skip_next")],
            SpotifyCmd::Next => {
                if self.sprung.is_some() {
                    self.ziel_mitruecken(1);
                    return self.nachlegen();
                }
                if self.start_mitruecken(1) {
                    return vec![];
                }
                vec![self.schritt(true)]
            }
            SpotifyCmd::Prev => {
                self.ganz.gesprungen = true;
                if self.sprung.is_some() {
                    self.ziel_mitruecken(-1);
                    return self.nachlegen();
                }
                if self.start_mitruecken(-1) {
                    return vec![];
                }
                // (das erste seit „Zufall“: Soloist ginge zu einem von davor zurück, und die Box zählte das nicht mit)
                if self.shuffle && self.now.track_index == Some(0) {
                    return vec![cmd_with("seek", "position_ms", json!(0))];
                }
                // (mitten im Lied führt es nur an dessen Anfang, beim ersten ebenso)
                if self.stelle() > 3_000 || self.now.track_index == Some(0) { vec![cmd("skip_prev")] } else { vec![self.schritt(false)] }
            }
            SpotifyCmd::Seek(ms) => {
                if let Some((SpotifyCmd::Play { position_ms, .. } | SpotifyCmd::Weiter { position_ms, .. }, _)) = &mut self.zurueckgenommen {
                    *position_ms = ms;
                    self.emit();
                    return vec![];
                }
                self.now.position_ms = ms;
                self.position_anchor = (ms, now_ms(), self.position_anchor.2);
                self.emit();
                vec![cmd_with("seek", "position_ms", json!(ms))]
            }
            SpotifyCmd::Weiter { uri, track, position_ms, lied } => {
                self.gesucht = Some(lied.clone());
                let out = self.on_command(SpotifyCmd::Play { uri, track, position_ms, shuffle: false });
                self.lied_merken(&lied);
                out
            }
            SpotifyCmd::AlbumLied(n, lied) => {
                self.gesucht = Some(lied.clone());
                let out = self.on_command(SpotifyCmd::AlbumTitel(n));
                self.gesucht = None;
                self.lied_merken(&lied);
                out
            }
            SpotifyCmd::AlbumTitel(n) => {
                let Some(uri) = self.context_uri.clone() else { return vec![] };
                // („Zufall“ wartet noch auf den Sprung davor: Soloist spielt noch der Reihe nach, der Tipp braucht keinen neuen Start)
                if self.umstellen == Some(true) && !self.shuffle && self.resume.is_none() && self.warte.is_none() {
                    return self.on_command(SpotifyCmd::Track(n));
                }
                let mischen = self.umstellen.take().unwrap_or(self.shuffle || self.danach_mischen);
                let out = self.on_command(SpotifyCmd::Play { uri, track: n, position_ms: 0, shuffle: false });
                self.danach_mischen = mischen;
                out
            }
            SpotifyCmd::Lied(n, lied) => {
                // (die Box kann inzwischen eine andere Reihenfolge kennen als Soloist: Es zählt, wo das Lied bei ihm steht)
                let da = &self.now.tracks;
                let hier = da.get(n as usize).is_none_or(|t| t.is_empty() || self.now.platz(n as usize).gleich(&lied));
                let dort = (0..da.len()).filter(|i| self.now.platz(*i).gleich(&lied)).map(|i| i as u32).min_by_key(|i| i.abs_diff(n));
                self.gesucht = Some(lied);
                let out = match (hier, dort, self.context_uri.clone()) {
                    (false, Some(dort), _) => self.on_command(SpotifyCmd::Track(dort)),
                    // (Soloist kennt es nicht: Er soll die Playlist neu laden)
                    (false, None, Some(uri)) if !self.shuffle => {
                        let lied = self.gesucht.clone();
                        let out = self.on_command(SpotifyCmd::Play { uri, track: n, position_ms: 0, shuffle: false });
                        if let Some(lied) = lied {
                            self.lied_merken(&lied);
                        }
                        out
                    }
                    _ => self.on_command(SpotifyCmd::Track(n)),
                };
                self.gesucht = None;
                out
            }
            SpotifyCmd::Track(n) => {
                let Some(uri) = self.context_uri.clone() else { return vec![] };
                // (der Start war zurückgenommen: Soloist hat die Liste vielleicht gar nicht. Oder „Zufall“ ist schon wieder aus und wartet
                // nur auf den Sprung davor: Soloist mischt noch, die Zeile zählt aber der Reihe nach)
                if zurueck.is_some() && !self.shuffle || self.shuffle && self.umstellen == Some(false) {
                    // (nicht `umgestellt`: Es vergäße die Schritte, die noch unterwegs sind, und ihre Titelwechsel gälten als neue Liste)
                    self.umstellen = None;
                    return self.on_command(SpotifyCmd::Play { uri, track: n, position_ms: 0, shuffle: false });
                }
                // Das Album läuft schon: von hier aus springen. Die Nummer zählt in der gezeigten Reihenfolge, das
                // stimmt auch bei Zufall. Noch unterwegs zum vorigen Tipp: Von dort, wo dessen Schritte enden, geht es weiter
                self.schritte_pruefen();
                let frei = self.resume.is_none() && self.anfang.as_ref().is_none_or(|a| a.stumm.is_none()) && !(self.shuffle && self.sprung.is_some());
                if let Some(bei) = self.now.track_index.filter(|_| frei && self.warte.is_none() && self.now.status != Status::Idle) {
                    let wecken = std::mem::take(&mut self.wecken);
                    if bei == n && self.sprung.is_none() && self.schritte.is_empty() {
                        let mut out = vec![cmd_with("seek", "position_ms", json!(0))];
                        if self.now.status == Status::Paused || wecken {
                            out.push(cmd("play"));
                        }
                        return out;
                    }
                    let restore_volume = self.eigentliche_lautstaerke();
                    let still = self.stumm();
                    self.duck_from = None;
                    self.ganz.gesprungen = true;
                    let lied = self.gesucht.take().or_else(|| Some(self.now.platz(n as usize)).filter(|p| !p.name.is_empty()));
                    if !still {
                        self.bild.clone_from(&self.now.cover);
                    }
                    self.sprung = Some(Sprung::neu(n, lied, restore_volume, false));
                    self.tipp_seit.get_or_insert(now_ms());
                    self.emit();
                    let mut out = Vec::new();
                    if !still {
                        out.push(self.laut(0));
                    }
                    out.extend(self.springen());
                    if wecken && self.now.status != Status::Paused {
                        out.push(cmd("play"));
                    }
                    return out;
                }
                // (Zufall: ein neues Abspielen finge in Album-Reihenfolge an)
                if self.shuffle {
                    let lied = self.gesucht.take().filter(|l| !l.name.is_empty()).unwrap_or_else(|| self.now.platz(n as usize));
                    self.tipp = ((n as usize) < self.now.tracks.len()).then_some((n, lied));
                    return vec![];
                }
                // Sonst wie Weiterhören: vom Anfang des Albums n Titel weiter, leise bis dahin
                self.on_command(SpotifyCmd::Play { uri, track: n, position_ms: 0, shuffle: false })
            }
            // (mitten im Sprung zählten die Schritte, die noch unterwegs sind, in der falschen Reihenfolge: erst ankommen)
            SpotifyCmd::Shuffle(on) if self.sprung_offen() => {
                (self.umstellen, self.danach_mischen) = ((on != self.shuffle).then_some(on), false);
                vec![]
            }
            SpotifyCmd::Shuffle(on) => self.mischen_stellen(on),
            SpotifyCmd::Duck(true) => {
                // (beim Weiterhören ist es ohnehin noch still)
                if self.stumm() || self.duck_from.is_some() || self.volume < 30 {
                    return vec![];
                }
                self.duck_from = Some(self.volume);
                vec![self.laut((u32::from(self.volume) * 35 / 100) as u8)]
            }
            SpotifyCmd::Duck(false) => self.duck_from.take().map(|v| self.laut(v)).into_iter().collect(),
            SpotifyCmd::Restart(_) => vec![],
        }
    }

    /// Weiterhören, das hängt (kein Titelwechsel kam): Lautstärke zurück, so wie es ist weiterspielen
    fn on_tick(&mut self) -> Vec<Value> {
        if let Some(e) = self.start_haengt() {
            diagnose::ereignis(e);
        }
        if (self.sprung.is_some() || self.resume.is_some()) && self.tipp_seit.is_some_and(|t| now_ms().saturating_sub(t) >= TIPP_MAX_MS) {
            return self.nicht_geschafft();
        }
        let mut out = match &self.resume {
            // (nach einem Tipp nicht irgendein Lied von unterwegs)
            Some(r) if now_ms().saturating_sub(r.started_ms) > 15_000 && (r.lied.is_some() && r.position_ms == 0 || r.nachsehen) => {
                diagnose::ereignis(D::SoloistWeiterhoerenHing);
                return self.nicht_geschafft();
            }
            Some(r) if now_ms().saturating_sub(r.started_ms) > 15_000 => {
                log::warn!("Weiterhören bei Spotify hing, spiele ab der aktuellen Stelle");
                diagnose::ereignis(D::SoloistWeiterhoerenHing);
                let restore = r.restore_volume;
                self.resume = None;
                // (es ist wieder zu hören: Sonst stände weiter „lädt“ und das gewählte Lied da)
                self.emit();
                vec![self.laut(restore)]
            }
            _ => vec![],
        };
        let her = |t: u64| now_ms().saturating_sub(t);
        if self.anfang.as_ref().is_some_and(|a| her(a.seit) >= ANFANG_MAX_MS || a.gefragt.is_some_and(|t| her(t) >= ANFANG_ANTWORT_MS)) {
            log::warn!("Spotify: Soloist sagt nicht, ob er mischt");
            out.extend(self.anfang_ende());
            self.emit();
        }
        if self.bericht.as_ref().is_some_and(|b| her(b.seit) >= BERICHT_MS) {
            self.bericht_schreiben();
        }
        out.extend(self.weiter_tick());
        out.extend(self.sprung_tick());
        out.extend(self.mischen_nachholen());
        out.extend(self.null_tick());
        out.extend(self.liste_tick());
        // Selbstheilung: „play“ ohne Antwort → einmal wiederholen, dann Soloist neu starten
        if let Some((seit, befehl, versuch)) = self.warte.take() {
            if now_ms().saturating_sub(seit) < ANTWORT_MAX_MS {
                self.warte = Some((seit, befehl, versuch));
            } else if versuch == 0 {
                log::warn!("Spotify antwortet nicht auf „play“, versuche es noch einmal");
                diagnose::ereignis(D::SoloistKeineAntwort { versuch: 1 });
                if let SpotifyCmd::Play { uri, .. } | SpotifyCmd::Weiter { uri, .. } = &befehl {
                    out.push(cmd_with("play", "uri", json!(uri)));
                }
                self.warte = Some((now_ms(), befehl, 1));
            } else {
                diagnose::ereignis(D::SoloistKeineAntwort { versuch: 2 });
                self.neustart = Some(befehl);
            }
        }
        out.extend(self.haenger_tick());
        out.extend(self.waechter());
        self.diagnose_pruefen(now_ms());
        out
    }

    fn on_message(&mut self, text: &str) -> Vec<Value> {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            log::debug!("Soloist: unlesbare Nachricht");
            return vec![];
        };
        // (Messlauf im Selbsttest: hört nur mit)
        #[cfg(feature = "poweruser")]
        crate::poweruser::messung::mitlesen(&v, self.queue_requested);
        let kind = v["type"].as_str().unwrap_or("");
        let nachgefragt = self.gefragt.is_some();
        self.lebt();
        let mut out = Vec::new();
        match kind {
            "auth_state" => {
                let vorher = self.logged_in;
                self.logged_in = v["logged_in"].as_bool().unwrap_or(false);
                if vorher != self.logged_in || !self.logged_in {
                    diagnose::ereignis(D::SoloistAnmeldung { angemeldet: self.logged_in });
                }
                self.abgemeldet_gemeldet = !self.logged_in;
                self.abgemeldet_zeigen();
                if self.logged_in {
                    self.internet = None;
                    let _ = self.events.send(EngineEvent::Spotify(SpotifyState::Ready));
                    crate::startzeiten::marke(crate::startzeiten::Marke::Spotify);
                    out.push(cmd("get_state"));
                    if let Some(wunsch) = self.nachholen.take() {
                        log::info!("Spotify: Wunsch nach dem Neustart nachgeholt");
                        out.extend(self.on_command(wunsch));
                    }
                }
            }
            "playback_state" => {
                self.antwort();
                // Die Verbindung riss mitten im stummen Vorspulen ab: Niemand stellte den Ton sonst wieder an
                if !std::mem::replace(&mut self.laut_bekannt, true) && v["volume"].as_u64() == Some(0) && !self.stumm() {
                    out.push(self.laut(100));
                }
                if let Some(item) = v.get("item").filter(|i| !i.is_null()) {
                    self.set_item(item);
                }
                if let Some(vol) = v["volume"].as_u64() {
                    self.laut_gemeldet(vol.min(100) as u8);
                }
                if let Some(p) = v.get("position") {
                    self.set_position(p);
                }
                self.now.status = status_of(v["status"].as_str());
                self.start_status(v["status"].as_str());
                let (befehle, von_vorn) = self.mischt_gemeldet(&v["options"]);
                out.extend(befehle);
                if von_vorn {
                    return out;
                }
                if let Some(uri) = kontext_aus(&json!({ "context": v["context"], "context_uri": v["context_uri"] })) {
                    out.extend(self.kontext_gemeldet(uri));
                }
                out.extend(self.handy_pruefen());
                // (beim Start klärt es `mischt_gemeldet`)
                if self.anfang.is_none() {
                    out.extend(self.zufall_gemeldet(&v["options"]));
                }
                if self.now.status == Status::Playing {
                    out.extend(self.mischen_fragen());
                }
                self.emit();
                self.haenger_pruefen();
                out.extend(self.haenger_antwort());
                if nachgefragt {
                    self.steht_pruefen();
                }
            }
            "track_changed" => {
                self.antwort();
                if let Some(s) = &mut self.startet {
                    s.titel_gewechselt = true;
                }
                let zu_ende = self.now.duration_ms > 0 && self.stelle() + LIED_ENDE_MS >= self.now.duration_ms;
                let mut vorher = Platz::default();
                if let Some(item) = v.get("item").filter(|i| !i.is_null()) {
                    vorher = self.laeuft();
                    self.set_item(item);
                }
                self.weiterzaehlen();
                self.vorher.clone_from(&vorher);
                self.zuvor = Some(vorher).filter(|p| self.vorwaerts > 0 && !p.name.is_empty());
                // (es geht voran: Die nächste Nachfrage zählt erst ab dem letzten Titel)
                if let Some(s) = self.sprung.as_mut().filter(|_| !self.schritte.is_empty()) {
                    (s.seit, s.gefragt, s.fragen) = (now_ms(), false, 0);
                }
                self.now.position_ms = 0;
                self.position_anchor = (0, now_ms(), self.position_anchor.2);
                out.extend(self.advance_resume());
                if self.schritte.is_empty() && self.am_ziel() && !self.liste_beginnt() {
                    out.extend(self.angekommen());
                } else {
                    out.extend(self.nachlegen());
                }
                out.extend(self.wache_pruefen(zu_ende));
                out.extend(self.mischen_fragen());
                out.push(cmd_with("get_queue", "limit", json!(0)));
                self.queue_requested = true;
                // (aufgegeben, und die abgeschickten Schritte laufen noch aus: Sie rauschten sonst durch die Anzeige)
                if self.schritte.is_empty() || self.pause == Pause::Nein {
                    self.emit();
                }
                self.haenger_pruefen();
            }
            "playback_changed" => {
                self.antwort();
                self.now.status = status_of(v["status"].as_str());
                self.start_status(v["status"].as_str());
                out.extend(self.handy_pruefen());
                self.emit();
                self.haenger_pruefen();
            }
            "position_sync" => {
                if let Some(p) = v.get("position") {
                    self.set_position(p);
                    self.emit();
                    self.haenger_pruefen();
                }
            }
            "volume_changed" => {
                if let Some(vol) = v["volume"].as_u64() {
                    self.laut_gemeldet(vol.min(100) as u8);
                    // (kurz nach dem ersten „spielt“ übernimmt Soloist die 100 % seines neuen Streams, github.com/spotify/soloist,
                    // Fehler 23: Das Vorspulen wäre zu hören. Nur ein paar Mal, damit sich die beiden nicht im Kreis drehen;
                    // „lauter“ am Ziel kommt immer danach)
                    if vol > 0 && self.stumm() && self.wieder_still < WIEDER_STILL {
                        self.wieder_still += 1;
                        out.push(self.laut(0));
                    }
                }
            }
            "device_changed" => {
                if v["is_active"].as_bool() == Some(false) && self.now.status == Status::Playing {
                    // Jemand hat Spotify auf ein anderes Gerät geholt
                    diagnose::ereignis(D::SoloistAnderesGeraet);
                    self.now.status = Status::Paused;
                    self.emit();
                }
            }
            "queue_changed" => {
                let mut requested = std::mem::take(&mut self.queue_requested);
                // (gerade etwas Neues gestartet, und noch kein Titel davon da: Das ist die Liste von vorher)
                // (auch nach einer Antwort auf eine Frage von davor: Nennt sie kein Lied, heißt sie nicht, dass die neue Liste läuft.
                // Hat die Box beim Weiterhören selbst nachgefragt, zählt die Antwort)
                let gefragt = self.resume.as_ref().is_some_and(|r| r.gefragt);
                if self.now.title.is_empty() && (self.warte.is_some() || self.liste_beginnt() && !gefragt) {
                    return out;
                }
                self.schritte_pruefen();
                // (auf die eigene Frage steht nichts davor: Das erste Lied läuft schon, die Schritte von vorher kamen nie an)
                // (erst wenn sich nichts mehr bewegt: Die Titelwechsel dazu können später kommen als die Warteschlange)
                if self.erstes > 1 && requested && now_ms().saturating_sub(self.schritte_seit) >= SCHRITTE_STILL_MS && v["previous"].as_array().is_some_and(Vec::is_empty) {
                    self.erstes = 0;
                }
                // (ebenso das letzte Lied von vorher: Gemischt trüge die Box dessen Reihenfolge in die neue Liste ein)
                let von_vorher = self.erstes > 1 || self.liste_beginnt() && self.noch_alt;
                if von_vorher && self.resume.as_ref().is_none_or(|r| !r.gefragt) {
                    return out;
                }
                let mut f = Fenster::lesen(&v);
                // (vielleicht ungefragt gekürzt, und die erfragte ist noch unterwegs)
                if f.danach.len() == UNGEFRAGT_HOECHSTENS && f.davor.len() <= UNGEFRAGT_HOECHSTENS {
                    self.queue_requested = std::mem::take(&mut requested);
                }
                self.genannt = (f.davor.len(), f.danach.len());
                self.handy_ohne_vorige |= self.now.fremd.is_some() && f.davor.is_empty();
                self.vorige_von_davor = self.now.fremd.is_some() && f.davor.iter().any(|p| !p.name.is_empty() && self.handy_davor.iter().any(|a| a.gleich(p)));
                self.am_letzten = self.schritte.is_empty() && f.danach.is_empty();
                if requested && self.schritte.is_empty() {
                    let ohne_namen = f.davor.iter().chain(&f.danach).filter(|p| p.name.is_empty()).count();
                    log::info!("Spotify: Warteschlange mit {} vorigen und {} kommenden, {ohne_namen} ohne Namen", f.davor.len(), f.danach.len());
                }
                // (sie kommt auch vor dem Titelwechsel, manchmal zwei Lieder zu früh: Dann steht das laufende Lied dort schon unter den
                // letzten vorigen. Es kann aber auch schon einmal gelaufen sein. Dann kommt als letztes das Lied von eben, oder der Rest
                // passt zur Stelle. Kennt die Box die Namen dort nicht, zählt sie erst, wenn sich nichts mehr bewegt)
                let hier = self.laeuft();
                let dort = |p: &Platz| p.gleich(&hier);
                let zuletzt = |wer: &Platz| !wer.name.is_empty() && f.davor.last().is_some_and(|p| p.gleich(wer));
                let (gleich, anders) = self.vergleich_hier(&f.danach);
                let bewegt = now_ms().saturating_sub(self.schritte_seit) < SCHRITTE_STILL_MS;
                let voraus = !hier.name.is_empty()
                    && (zuletzt(&hier) || !zuletzt(&self.vorher))
                    && (!requested && zuletzt(&hier) || f.davor.iter().any(dort) && anders > 0 || f.davor.iter().rev().take(3).any(dort) && bewegt && gleich == 0);
                f.davor.drain(..f.davor.len().saturating_sub(self.vorwaerts));
                let p = self.anlegen(&f).filter(|_| !voraus);
                let ende = f.danach.len() < VORAUS_HOECHSTENS && f.danach.len() != UNGEFRAGT_HOECHSTENS;
                let hier = self.laeuft();
                let noch = (p.is_none() && !self.shuffle && self.now.track_index.is_none() && ende && !f.davor.iter().chain(&f.danach).any(|p| p.gleich(&hier))).then_some(f.danach.len() as u32);
                if p.is_some() {
                    self.naechstes = f.danach.first().cloned();
                }
                if p.is_some() && self.schritte.is_empty() {
                    self.bericht_schreiben();
                }
                let mut changed = std::mem::replace(&mut self.now.noch, noch) != noch;
                // (solange Schritte ausstehen, kann es ein Zwischenstand sein: erst am Ziel, oder wenn nichts mehr vorangeht)
                // (gehört sie sicher zu diesem Lied, lernt die Box die Namen auch unterwegs: Nach einem weiten Sprung nennt Soloist die
                // dazwischen nicht mehr)
                let im_takt = !self.shuffle
                    && !hier.name.is_empty()
                    && p.is_some_and(|p| self.now.track_index == Some(p as u32))
                    && self.zuvor.as_ref().is_some_and(|z| f.davor.last().is_some_and(|d| d.gleich(z)))
                    && !f.davor.iter().chain(&f.danach).any(|d| d.gleich(&hier));
                let unterwegs = !im_takt && (self.schritte_laufen() || !self.schritte.is_empty() && self.sprung.as_ref().is_some_and(|s| !(requested && s.gefragt)));
                if let Some(p) = p.filter(|_| !unterwegs) {
                    changed |= self.now.track_index.replace(p as u32) != Some(p as u32);
                    let voraus = f.danach.len();
                    let f = Fenster { davor: f.davor.clone(), danach: f.danach.clone() };
                    changed |= self.eintragen(f, p);
                    if requested {
                        let ganz = self.ganz.antwort(p, voraus, &self.now.tracks);
                        changed |= std::mem::replace(&mut self.now.tracks_ganz, ganz) != ganz;
                    }
                }
                out.extend(self.sprung_pruefen(&f, p, requested));
                // (ebenso, wenn die Liste dafür neu begonnen hat)
                if let (Some(n), true, true) = (p, f.danach.is_empty() && self.erstes == 0, !self.schritte_laufen())
                    && let Some(r) = self.resume.as_mut().filter(|r| r.lied.is_none() && !r.nachsehen && r.ziel as usize > n)
                {
                    r.ziel = n as u32;
                    self.schritte.clear();
                    out.extend(self.advance_resume());
                }
                out.extend(self.ist_es(&f, p, requested));
                if requested {
                    out.extend(self.weiter_pruefen(p));
                }
                if changed {
                    self.emit();
                }
            }
            // (umgeschaltet, auch am Handy)
            "options_changed" if !self.now.title.is_empty() => out.extend(self.zufall_gemeldet(&v["options"])),
            "context_changed" => {
                if let Some(uri) = kontext_aus(&v) {
                    out.extend(self.kontext_gemeldet(uri));
                }
            }
            "error" => {
                let message = v["message"].as_str().unwrap_or("Fehler").to_string();
                log::warn!("Soloist meldet: {message}");
                diagnose::meldung(crate::diagnose::ereignis::Herkunft::SoloistWs, &message);
                // (Soloist hat geantwortet, wenn auch mit einem Fehler: nicht nachfassen)
                self.warte = None;
                if message.contains("authentic") {
                    (self.logged_in, self.abgemeldet_gemeldet) = (false, true);
                    self.abgemeldet_zeigen();
                }
                error(&self.events, message);
            }
            _ => {}
        }
        out.extend(self.mischen_nachholen());
        out.extend(self.tipp_nachholen());
        out
    }

    /// Es läuft ein Lied mit dem gesuchten Namen, aber die Nummer liegt weiter hinten. Da ist die Box nur, wenn es der einzige ist und
    /// die Warteschlange bis dorthin oder bis zum Ende der Liste reicht. Sonst zählt die Nummer
    fn ist_es(&mut self, f: &Fenster, p: Option<usize>, antwort: bool) -> Vec<Value> {
        let Some(bei) = self.now.track_index.filter(|n| p.is_none_or(|p| p as u32 == *n)) else { return vec![] };
        let Some(r) = self.resume.as_ref().filter(|r| r.ist_es) else { return vec![] };
        let (Some(lied), Some(weit)) = (&r.lied, r.ziel.checked_sub(bei + 1)) else { return vec![] };
        let (weit, viele) = (weit as usize, f.danach.len());
        // (mehr als so viele nennt Soloist nie)
        let offen = viele <= weit && viele < VORAUS_HOECHSTENS;
        let mehr = !antwort || viele > r.gesehen;
        // (gleich nach dem Start kennt Soloist erst wenige Lieder, dann mehr: nachfragen, bis es keine weiteren werden)
        if offen && (r.fragen == 0 || r.fragen < WEITER_FRAGEN && mehr) {
            let r = self.resume.as_mut().expect("da");
            r.gesehen = r.gesehen.max(viele);
            return vec![];
        }
        let bekannt = viele > weit || offen && !mehr;
        let noch_einmal = !bekannt || f.danach.iter().any(|d| d.gleich(lied));
        let r = self.resume.as_mut().expect("da");
        r.ist_es = false;
        if noch_einmal {
            (r.nummer_zaehlt, r.started_ms, r.gefragt) = (true, now_ms(), false);
            return vec![self.schritt(true)];
        }
        r.ziel = bei;
        self.advance_resume()
    }

    fn advance_resume(&mut self) -> Vec<Value> {
        let bei = self.now.track_index.unwrap_or(0);
        let laeuft = self.laeuft();
        let Some(r) = self.resume.as_mut() else { return vec![] };
        r.gefragt = false;
        r.skips_left = r.ziel.saturating_sub(bei);
        if self.erstes > 0 {
            // (gleich beginnt die Liste noch einmal: Was jetzt läuft, ist noch vom vorigen Start)
            return vec![];
        }
        // (das gesuchte Lied, früher als gedacht: Die Playlist ist kürzer geworden. Oder es steht zweimal darin; das zeigt die Warteschlange)
        r.ist_es = r.skips_left > 0 && !r.nummer_zaehlt && r.lied.as_ref().is_some_and(|l| !laeuft.name.is_empty() && l.gleich(&laeuft));
        if r.ist_es {
            return vec![];
        }
        if r.skips_left > 0 {
            r.started_ms = now_ms();
            return vec![self.schritt(true)];
        }
        let mut r = self.resume.take().expect("da");
        if !self.schritte.is_empty() {
            self.ueberlagert = Some(now_ms());
        }
        self.schritte.clear();
        // (angetippt war ein bestimmtes Lied, und die Playlist hat sich geändert: Die Warteschlange sagt gleich, wo es steht)
        let falsch = r.lied.as_ref().is_some_and(|l| !laeuft.name.is_empty() && !l.gleich(&laeuft));
        let unklar = r.nachsehen && r.lied.is_none();
        if (falsch || unklar || bei > r.ziel) && !self.shuffle {
            self.sprung = Some(Sprung { weiter: (r.position_ms > 0).then_some(r.position_ms), ..Sprung::neu(r.ziel, r.lied.take(), r.restore_volume, true) });
            self.tipp_seit.get_or_insert(now_ms());
            return vec![];
        }
        self.tipp_seit = None;
        self.wache_stellen(r.ziel, r.lied.clone());
        if r.ziel > 0 {
            self.berichten(r.ziel, if r.lied.is_some() { SprungEnde::Lied } else { SprungEnde::Nummer });
        }
        let mut out = Vec::new();
        if r.position_ms > 0 {
            out.push(cmd_with("seek", "position_ms", json!(r.position_ms)));
            self.now.position_ms = r.position_ms;
        }
        // (ist noch offen, ob Soloist mischt, bleibt es bis dahin still)
        if !self.stumm() {
            out.push(self.laut(r.restore_volume));
        }
        out
    }

    /// Dasselbe Album gleich noch einmal angetippt: Soloist hat den Titel noch geladen und meldet dann manchmal keinen
    /// Titelwechsel. Statt 15 s stumm darauf zu warten, nachfragen, bei welchem Titel er ist (Diagnose vom 24.12.2026)
    fn weiter_tick(&mut self) -> Vec<Value> {
        let spielt = self.now.status == Status::Playing;
        let Some(r) = self.resume.as_mut() else { return vec![] };
        if !spielt || r.gefragt || r.fragen >= WEITER_FRAGEN || now_ms().saturating_sub(r.started_ms) < WEITER_FRAGEN_MS {
            return vec![];
        }
        (r.gefragt, r.fragen) = (true, r.fragen + 1);
        self.queue_requested = true;
        vec![cmd_with("get_queue", "limit", json!(0))]
    }

    /// Die Antwort darauf: von diesem Titel aus weiter vorspulen, oder es ist schon der richtige
    fn weiter_pruefen(&mut self, p: Option<usize>) -> Vec<Value> {
        if p.is_none() || self.resume.as_ref().is_none_or(|r| !r.gefragt) {
            return vec![];
        }
        if self.erstes > 0 || !self.schritte.is_empty() {
            self.ueberlagert = Some(now_ms());
        }
        self.erstes = 0;
        self.schritte.clear();
        self.advance_resume()
    }

    fn set_item(&mut self, item: &Value) {
        self.handy_titel_fehlt = false;
        let d = &item["decorations"];
        self.now.title = d["identity"]["name"].as_str().unwrap_or("").to_string();
        self.kennung = crate::titel::kennung(item);
        let creators: Vec<&str> = d["creators"]
            .as_array()
            .map(|a| a.iter().filter_map(|c| c["decorations"]["identity"]["name"].as_str()).collect())
            .unwrap_or_default();
        self.now.subtitle = if creators.is_empty() {
            d["parent"]["entity"]["decorations"]["identity"]["name"].as_str().unwrap_or("").to_string()
        } else {
            creators.join(", ")
        };
        self.now.duration_ms = d["playback"]["duration_ms"].as_u64().unwrap_or(0);
        self.now.cover = best_cover(&d["visual_identity"]["cover"])
            .or_else(|| best_cover(&d["parent"]["entity"]["decorations"]["visual_identity"]["cover"]))
            .unwrap_or_default();
    }

    fn set_position(&mut self, p: &Value) {
        let pos = p["position_ms"].as_u64().unwrap_or(0);
        let stamp = p["timestamp_ms"].as_u64().unwrap_or(0);
        let speed = p["speed"].as_f64().unwrap_or(0.0);
        // Nur ein Zeitstempel nahe der eigenen Uhr taugt zum Weiterzählen
        let stamp = if now_ms().abs_diff(stamp) < 60_000 { stamp } else { now_ms() };
        // (er kommt voran: Dann spielt er, auch wenn das „spielt“ nach dem „lädt“ ausblieb)
        if self.now.status == Status::Loading && speed > 0.0 && pos > self.position_anchor.0 && self.warte.is_none() && !self.now.title.is_empty() {
            self.now.status = Status::Playing;
        }
        self.position_anchor = (pos, stamp, speed);
        self.now.position_ms = pos;
    }

    fn emit(&mut self) {
        self.senden();
        (self.now.zufall, self.now.nicht_da, self.now.nicht_geschafft) = (None, false, false);
    }

    fn senden(&mut self) {
        if let Some((SpotifyCmd::Play { track, position_ms, .. } | SpotifyCmd::Weiter { track, position_ms, .. }, _)) = &self.zurueckgenommen {
            // (angehalten beim gewählten Titel, nicht bei dem, wo das Vorspulen gerade war: Die Stelle merkt sich die Box)
            let now = NowPlaying { status: Status::Paused, position_ms: *position_ms, ..self.unterwegs(*track) };
            let _ = self.events.send(EngineEvent::Now(EngineKind::Spotify, now));
            return;
        }
        if let Some(r) = &self.resume {
            // Während des leisen Vorspulens nichts zeigen, außer „lädt“ und dem Titel, zu dem es geht
            let loading = if r.ziel > 0 { self.unterwegs(r.ziel) } else { NowPlaying { status: Status::Loading, ..self.now.clone() } };
            let _ = self.events.send(EngineEvent::Now(EngineKind::Spotify, loading));
            return;
        }
        if let Some(s) = &self.sprung {
            let loading = self.unterwegs(s.ziel);
            let _ = self.events.send(EngineEvent::Now(EngineKind::Spotify, loading));
            return;
        }
        if self.stumm() {
            // (vielleicht ist es das falsche Lied)
            let _ = self.events.send(EngineEvent::Now(EngineKind::Spotify, NowPlaying { status: Status::Loading, title: String::new(), ..self.now.clone() }));
            return;
        }
        if self.now.status == Status::Playing {
            self.ton_ist_da();
        }
        let (pos, stamp, speed) = self.position_anchor;
        let mut now = self.now.clone();
        if speed > 0.0 {
            now.position_ms = pos + ((now_ms().saturating_sub(stamp)) as f64 * speed) as u64;
        }
        let _ = self.events.send(EngineEvent::Now(EngineKind::Spotify, now));
    }
}

fn status_of(s: Option<&str>) -> Status {
    match s {
        Some("playing") => Status::Playing,
        Some("paused") => Status::Paused,
        Some("buffering") => Status::Loading,
        _ => Status::Idle,
    }
}

/// Das Cover in „large“, sonst das größte, das es gibt
fn best_cover(covers: &Value) -> Option<String> {
    let list = covers.as_array()?;
    let rank = |c: &Value| match c["size"].as_str() {
        Some("large") => 4,
        Some("default") => 3,
        Some("xlarge") => 2,
        Some("small") => 1,
        _ => 0,
    };
    list.iter().max_by_key(|c| rank(c)).and_then(|c| c["url"].as_str()).map(str::to_string)
}

#[cfg(test)]
pub(crate) mod probe;
#[cfg(test)]
mod ton;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wunsch_ueberlebt_den_wechsel_zurueck() {
        let play = SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false };
        let (tx, _rx) = unbounded_channel();
        let mut s = Session::new(tx);
        let mut nachholen = None;
        s.wunsch_retten(&mut nachholen);
        assert!(nachholen.is_none());
        s.nachholen = Some(play.clone());
        s.wunsch_retten(&mut nachholen);
        assert!(matches!(nachholen.take(), Some((SpotifyCmd::Play { .. }, _))), "wartete auf die Anmeldung");
        let (mut s, _rx) = session();
        s.on_command(play);
        s.wunsch_retten(&mut nachholen);
        assert!(matches!(nachholen, Some((SpotifyCmd::Play { .. }, _))), "noch ohne Antwort");
    }

    fn session() -> (Session, UnboundedReceiver<EngineEvent>) {
        let (tx, rx) = unbounded_channel();
        let mut s = Session::new(tx);
        s.on_message(r#"{"type":"auth_state","logged_in":true,"is_active":false,"device_name":"Test"}"#);
        // (hat schon einmal gespielt, und zwar der Reihe nach)
        s.mischt = Some(false);
        (s, rx)
    }

    fn names(out: &[Value]) -> Vec<String> {
        out.iter().map(|v| v["command"].as_str().unwrap_or("").to_string()).collect()
    }

    #[test]
    fn a_track_standing_at_the_start_is_loaded_again() {
        let (mut s, _rx) = session();
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
        let state = |pos: u64, speed: f64| {
            json!({ "type": "playback_state", "status": "playing", "item": { "decorations": { "identity": { "name": "Folge 1" } } },
                    "position": { "position_ms": pos, "timestamp_ms": now_ms(), "speed": speed } })
            .to_string()
        };
        assert_eq!(names(&s.on_message(&state(0, 0.0))), ["get_state"], "mischt er?");
        assert!(s.on_tick().is_empty(), "nicht sofort");
        for versuch in 1..=3 {
            s.haenger.as_mut().unwrap().seit = now_ms() - HAENGT_MS;
            assert_eq!(names(&s.on_tick()), ["get_state"], "erst nachfragen");
            assert!(s.on_tick().is_empty(), "nur einmal");
            assert!(names(&s.on_message(&state(0, 0.0))).contains(&"play".to_string()), "Versuch {versuch}");
            s.on_message(&state(0, 0.0));
        }
        s.haenger.as_mut().unwrap().seit = now_ms() - HAENGT_MS;
        s.on_tick();
        assert!(s.on_message(&state(0, 0.0)).is_empty(), "nach drei Versuchen ist Schluss");
        // Er läuft doch: nichts tun
        s.on_message(&state(9_000, 1.0));
        assert!(s.haenger.is_none());
        s.on_message(&state(0, 1.0));
        s.haenger.as_mut().unwrap().seit = now_ms() - HAENGT_MS;
        assert_eq!(names(&s.on_tick()), ["get_state"]);
        assert!(s.on_message(&state(8_000, 1.0)).is_empty());
        assert!(s.haenger.is_none());
    }

    #[test]
    fn resume_skips_then_seeks_and_restores_volume() {
        let (mut s, _rx) = session();
        let out = s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 2, position_ms: 42_000, shuffle: false });
        assert_eq!(names(&out), ["set_shuffle", "set_repeat_track", "set_repeat_context", "set_volume", "play"]);
        assert_eq!(out[3]["volume"], 0);
        let track = r#"{"type":"track_changed","item":{"uri":"spotify:track:t","entity_type":"track","decorations":{"identity":{"name":"Titel"}}}}"#;
        assert_eq!(names(&s.on_message(track)), ["skip_next", "get_state", "get_queue"]);
        assert_eq!(names(&s.on_message(track)), ["skip_next", "get_queue"]);
        let out = s.on_message(track);
        assert_eq!(names(&out), ["seek", "set_volume", "get_queue"]);
        assert_eq!(out[0]["position_ms"], 42_000);
        assert_eq!(out[1]["volume"], 100);
        assert!(s.resume.is_none());
    }

    /// Ein Start, der hängt, steht mit dem in der Diagnose, was Soloist gemeldet hat (Bericht vom 24.12.2026: 15 s Stille
    /// beim Weiterhören, Ursache unklar)
    #[test]
    fn start_der_haengt_wird_vermerkt() {
        let play = |position_ms| SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms, shuffle: false };
        let spielt = r#"{"type":"playback_changed","status":"playing"}"#;
        let spaeter = |s: &mut Session| s.startet.as_mut().unwrap().seit -= START_HAENGT_MS;

        // Weiterhören: „spielt“, aber der Titelwechsel bleibt aus
        let (mut s, _rx) = session();
        s.on_command(play(42_000));
        s.on_message(spielt);
        assert_eq!(s.start_haengt(), None, "nicht sofort");
        spaeter(&mut s);
        assert_eq!(s.start_haengt(), Some(D::SoloistStartHaengt { status: SoloistStatus::Spielt, titel_gewechselt: false, vorspulen: true, titel_offen: 0 }));
        assert_eq!(s.start_haengt(), None, "nur einmal");

        // Von vorn: Soloist antwortet, spielt aber nicht
        let (mut s, _rx) = session();
        s.on_command(play(0));
        s.on_message(r#"{"type":"playback_state","status":"paused"}"#);
        spaeter(&mut s);
        assert_eq!(s.start_haengt(), Some(D::SoloistStartHaengt { status: SoloistStatus::Angehalten, titel_gewechselt: false, vorspulen: false, titel_offen: 0 }));

        // Geklappt oder selbst angehalten: nichts vermerken
        let (mut s, _rx) = session();
        s.on_command(play(0));
        s.on_message(spielt);
        assert!(s.startet.is_none());
        s.on_command(play(0));
        s.on_command(SpotifyCmd::Pause);
        assert!(s.startet.is_none());
    }

    /// Ein Album, das bei Titel `bei` (0 = der erste) läuft
    fn album(bei: usize) -> (Session, UnboundedReceiver<EngineEvent>) {
        let (mut s, rx) = session();
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
        s.on_message(r#"{"type":"playback_state","status":"playing","volume":80,"position":{"position_ms":50000,"timestamp_ms":0,"speed":1.0}}"#);
        // (bis dorthin gehört)
        (s.erstes, s.now.track_index, s.vorwaerts) = (0, Some(bei as u32), bei);
        s.on_message(&schlange(bei, 6));
        assert_eq!(s.now.track_index, Some(bei as u32));
        (s, rx)
    }

    /// Warteschlange eines Albums mit `alle` Titeln, so wie Soloist sie schickt: zuletzt gespielt zuerst
    fn schlange(bei: usize, alle: usize) -> String {
        let e = |n: usize| json!({ "uid": n.to_string(), "source": "context", "item": { "decorations": { "identity": { "name": format!("Titel {n}") } } } });
        json!({ "type": "queue_changed", "previous": (0..bei).rev().map(e).collect::<Vec<_>>(), "upcoming": (bei + 1..alle).map(e).collect::<Vec<_>>() }).to_string()
    }

    fn wechsel(n: usize) -> String {
        json!({ "type": "track_changed", "item": { "decorations": { "identity": { "name": format!("Titel {n}") } } } }).to_string()
    }

    /// Zwei Ansagen kurz nacheinander: Die Meldung der leisen Lautstärke kommt erst danach und galt als neuer Wunsch.
    /// Spotify blieb leise, „lauter“ half wenig (Rückmeldung 24.12.2026)
    #[test]
    fn nach_ansagen_wieder_volle_lautstaerke() {
        let (mut s, _rx) = album(0);
        let laut = |out: Vec<Value>| out.iter().filter_map(|v| v["volume"].as_u64()).next_back();
        assert_eq!(laut(s.on_command(SpotifyCmd::Duck(true))), Some(28));
        assert_eq!(laut(s.on_command(SpotifyCmd::Duck(false))), Some(80));
        s.on_message(r#"{"type":"volume_changed","volume":28}"#);
        assert_eq!(laut(s.on_command(SpotifyCmd::Duck(true))), Some(28), "nicht noch leiser");
        assert_eq!(laut(s.on_command(SpotifyCmd::Duck(false))), Some(80));
        // jemand stellt in der Spotify-App um: das gilt
        s.on_message(r#"{"type":"volume_changed","volume":50}"#);
        s.on_command(SpotifyCmd::Duck(true));
        assert_eq!(laut(s.on_command(SpotifyCmd::Duck(false))), Some(50));
    }

    #[test]
    fn stumm_nach_abriss_wird_wieder_laut() {
        let (mut s, _rx) = session();
        let stumm = r#"{"type":"playback_state","status":"playing","volume":0,"position":{"position_ms":0,"timestamp_ms":0,"speed":1.0}}"#;
        assert!(s.on_message(stumm).iter().any(|v| v["volume"] == 100));
        assert!(!s.on_message(stumm).iter().any(|v| v["volume"] == 100), "später ist es ein Wunsch");
    }

    #[test]
    fn titel_im_laufenden_album_ohne_neustart() {
        let (mut s, mut rx) = album(0);
        let out = s.on_command(SpotifyCmd::Track(2));
        assert_eq!(names(&out), ["set_volume", "skip_next", "skip_next"], "kein neues „play“, kein Warten dazwischen");
        assert_eq!(out[0]["volume"], 0);
        let mut last = None;
        while let Ok(ev) = rx.try_recv() {
            if let EngineEvent::Now(_, now) = ev {
                last = Some(now);
            }
        }
        assert_eq!(last.map(|n| (n.status, n.track_index)), Some((Status::Loading, Some(2))), "gleich markiert");
        s.on_message(r#"{"type":"volume_changed","volume":0}"#);
        assert_eq!(names(&s.on_message(&wechsel(1))), ["get_queue"]);
        assert!(s.on_message(&schlange(1, 6)).is_empty(), "noch unterwegs");
        let out = s.on_message(&wechsel(2));
        assert_eq!((names(&out), &out[0]["volume"]), (vec!["set_volume".to_string(), "get_queue".into()], &json!(80)), "gleich zu hören");
        assert!(!s.stumm());

        // Zurück: erst an den Anfang des Titels, sonst bliebe das erste „zurück“ im selben
        let (mut s, _rx) = album(4);
        assert_eq!(names(&s.on_command(SpotifyCmd::Track(2))), ["set_volume", "seek", "skip_prev", "skip_prev"]);
        // Derselbe Titel: von vorn; angehalten: weiterspielen
        let (mut s, _rx) = album(3);
        assert_eq!(names(&s.on_command(SpotifyCmd::Track(3))), ["seek"]);
        s.on_message(r#"{"type":"playback_changed","status":"paused"}"#);
        assert_eq!(names(&s.on_command(SpotifyCmd::Track(4))), ["set_volume", "skip_next", "play"]);
    }

    /// Angetippt war Titel 3: Läuft danach Titel 3, zählt es nur; läuft ein anderer, steht es im Bericht
    #[test]
    fn falsches_lied_steht_im_bericht() {
        for (lief, falsch) in [(3, 0), (4, 1)] {
            let (mut s, _rx) = album(0);
            s.on_message(&schlange(0, 81));
            s.befehl(SpotifyCmd::Track(3));
            (1..=3).for_each(|n| drop(s.on_message(&wechsel(n))));
            s.on_message(&schlange(3, 81));
            (s.sprung, s.resume, s.anfang, s.warte, s.now.status) = (None, None, None, None, Status::Playing);
            if lief != 3 {
                s.on_message(&wechsel(lief));
            }
            s.diagnose_pruefen(now_ms() + 20_000);
            s.diagnose_pruefen(now_ms() + 26_000);
            assert_eq!(s.berichtet.iter().filter(|e| matches!(e, D::LiedFalsch { .. })).count(), falsch, "{lief}");
        }
    }

    /// Nach einem Tipp startet jemand am Handy etwas anderes: Das ist kein falsches Lied und keine falsche Anzeige
    #[test]
    fn handy_nach_dem_tipp_bleibt_still() {
        let (mut s, _rx) = album(0);
        s.on_message(&schlange(0, 81));
        s.befehl(SpotifyCmd::Track(3));
        s.vom_handy(Some("spotify:playlist:vomhandy".into()));
        s.on_message(&wechsel(40));
        (s.sprung, s.resume, s.anfang, s.warte, s.now.status) = (None, None, None, None, Status::Playing);
        s.diagnose_pruefen(now_ms() + 20_000);
        s.diagnose_pruefen(now_ms() + 26_000);
        assert!(s.geurteilt.is_empty() && !s.berichtet.iter().any(|e| matches!(e, D::LiedFalsch { .. } | D::AnzeigeAnders { .. })), "{:?}", s.berichtet);
    }

    /// Der Reihe nach weiter, nachdem das angetippte Lied lief: zählt einmal als richtig, sonst nichts
    #[test]
    fn titelwechsel_nach_dem_richtigen_lied_bleibt_still() {
        let (mut s, _rx) = album(0);
        s.on_message(&schlange(0, 81));
        s.befehl(SpotifyCmd::Track(3));
        (1..=3).for_each(|n| drop(s.on_message(&wechsel(n))));
        s.on_message(&schlange(3, 81));
        (s.sprung, s.resume, s.anfang, s.warte, s.now.status) = (None, None, None, None, Status::Playing);
        s.diagnose_pruefen(now_ms() + 20_000);
        s.diagnose_pruefen(now_ms() + 26_000);
        for n in 4..=8 {
            s.on_message(&wechsel(n));
            s.on_message(&schlange(n, 81));
            s.now.status = Status::Playing;
            s.diagnose_pruefen(now_ms() + 20_000 + n as u64 * 10_000);
            s.diagnose_pruefen(now_ms() + 26_000 + n as u64 * 10_000);
        }
        assert_eq!(s.geurteilt, [crate::liedpruefung::Urteil::Richtig]);
        assert!(!s.berichtet.iter().any(|e| matches!(e, D::LiedFalsch { .. } | D::AnzeigeAnders { .. })), "{:?}", s.berichtet);
    }

    /// Was die Diagnose nach Ankunft und Ruhe urteilt
    fn urteile(s: &mut Session) -> Vec<crate::liedpruefung::Urteil> {
        s.now.status = Status::Playing;
        s.diagnose_pruefen(now_ms() + 20_000);
        s.diagnose_pruefen(now_ms() + 26_000);
        s.geurteilt.clone()
    }

    fn titel(n: usize) -> Platz {
        Platz { name: format!("Titel {n}"), kennung: String::new() }
    }

    fn falsch_gemeldet(s: &Session) -> bool {
        s.berichtet.iter().any(|e| matches!(e, D::LiedFalsch { .. }))
    }

    /// „Weiter“ nach einem Tipp und danach ein neuerer Tipp: Geprüft wird nur der neuere, und „Weiter“ verschiebt ihn nicht
    #[test]
    fn weiter_vor_neuerem_tipp_ist_kein_falsches_lied() {
        let (mut s, _rx) = album(0);
        s.on_message(&schlange(0, 81));
        s.befehl(SpotifyCmd::Lied(6, titel(6)));
        s.befehl(SpotifyCmd::Next);
        s.befehl(SpotifyCmd::Lied(3, titel(3)));
        assert!(s.sprung.as_ref().is_some_and(|x| x.ziel == 3));
        for n in [1, 2, 3, 4, 5, 6, 7, 6, 5, 4, 3] {
            s.on_message(&wechsel(n));
        }
        s.on_message(&schlange(3, 81));
        assert!(s.sprung.is_none() && s.resume.is_none(), "angekommen");
        assert_eq!(urteile(&mut s), [crate::liedpruefung::Urteil::Richtig]);
        assert!(!falsch_gemeldet(&s), "{:?}", s.berichtet);
    }

    /// „Zufall“ wartet auf die Ankunft: Der Druck verwirft die Prüfung, danach urteilt nichts mehr
    #[test]
    fn zufall_wartet_auf_die_ankunft_ist_kein_falsches_lied() {
        let (mut s, _rx) = album(0);
        s.on_message(&schlange(0, 81));
        s.befehl(SpotifyCmd::Lied(3, titel(3)));
        let out = names(&s.befehl(SpotifyCmd::Shuffle(true)));
        assert!(!out.contains(&"set_shuffle".to_string()) && s.umstellen == Some(true), "erst ankommen: {out:?}");
        let out: Vec<Value> = (1..=3).flat_map(|n| s.on_message(&wechsel(n))).collect();
        let out = [out, s.on_message(&schlange(3, 81)), s.on_tick()].concat();
        assert!(names(&out).contains(&"set_shuffle".to_string()) && s.umstellen.is_none(), "{:?}", names(&out));
        s.on_message(&wechsel(40));
        assert!(urteile(&mut s).is_empty() && !falsch_gemeldet(&s), "{:?}", s.berichtet);
    }

    /// Die Wache holt das angetippte Lied einmal still zurück: Läuft es am Ende, war es richtig
    #[test]
    fn wache_holt_zurueck_ist_kein_falsches_lied() {
        let (mut s, _rx) = bewacht();
        // (der Start der Liste ist längst durch)
        (s.anfang, s.warte, s.resume) = (None, None, None);
        s.pruefung_merken(&SpotifyCmd::Lied(3, titel(3)));
        s.on_message(&wechsel(4));
        assert!(s.sprung.is_some(), "die Wache ist unterwegs");
        assert!(urteile(&mut s).is_empty(), "unterwegs wird nicht geurteilt");
        s.schritte.clear();
        s.on_message(&wechsel(3));
        assert!(s.sprung.is_none(), "wieder da");
        assert_eq!(urteile(&mut s), [crate::liedpruefung::Urteil::Richtig]);
        assert!(!falsch_gemeldet(&s), "{:?}", s.berichtet);
    }

    /// Ein Tipp in der Playlist-Liste (`AlbumLied`) ersetzt die Prüfung des Tipps davor
    #[test]
    fn tipp_in_der_playlist_ersetzt_die_alte_pruefung() {
        let (mut s, _rx) = album(0);
        s.on_message(&schlange(0, 81));
        s.befehl(SpotifyCmd::Track(3));
        s.befehl(SpotifyCmd::AlbumLied(5, titel(5)));
        s.on_message(&wechsel(5));
        (s.sprung, s.resume, s.anfang, s.warte) = (None, None, None, None);
        assert_eq!(urteile(&mut s), [crate::liedpruefung::Urteil::Richtig]);
        assert!(!falsch_gemeldet(&s), "{:?}", s.berichtet);
    }

    /// Soloist nennt nur 20 vorige: Im Bericht stehen seine Zahlen neben der gezählten Nummer. Nie ein Titel
    #[test]
    fn sprung_im_bericht() {
        let (mut s, _rx) = album(0);
        s.on_message(&schlange(0, 81));
        s.on_command(SpotifyCmd::Track(77));
        (1..=77).for_each(|n| drop(s.on_message(&wechsel(n))));
        let mut fenster: Value = serde_json::from_str(&schlange(77, 143)).unwrap();
        fenster["previous"].as_array_mut().unwrap().truncate(20);
        s.on_message(&fenster.to_string());
        assert_eq!(s.now.track_index, Some(77));
        let [e] = &s.berichtet[..] else { panic!("{:?}", s.berichtet) };
        assert_eq!(*e, D::SoloistSprungEnde { ziel: 78, gezaehlt: Some(78), davor: 20, danach: 65, ende: SprungEnde::Lied });
        let text = serde_json::to_string(e).unwrap();
        assert!(!text.contains("Titel"), "{text}");
        assert_eq!(serde_json::from_str::<D>(&text).unwrap(), *e);
        // Es kommt nichts mehr: nach 30 Sekunden aufgegeben, auch das steht da
        s.on_command(SpotifyCmd::Track(2));
        s.tipp_seit = Some(now_ms() - TIPP_MAX_MS);
        s.on_tick();
        assert!(matches!(s.berichtet[1], D::SoloistSprungEnde { ziel: 3, ende: SprungEnde::ZuLange, .. }), "{:?}", s.berichtet);
    }

    /// Nach „lädt“ bleibt das „spielt“ aus, die Stelle läuft aber weiter: Dann verbindet die Box nicht mehr
    #[test]
    fn verbindet_nicht_mehr_sobald_es_spielt() {
        let (mut s, _rx) = album(0);
        s.on_message(&wechsel(1));
        s.on_message(r#"{"type":"playback_changed","status":"buffering"}"#);
        assert_eq!(s.now.status, Status::Loading);
        let stelle = |ms: u64, tempo: f64| json!({ "type": "position_sync", "position": { "position_ms": ms, "timestamp_ms": 0, "speed": tempo } }).to_string();
        s.on_message(&stelle(0, 0.0));
        assert_eq!(s.now.status, Status::Loading, "steht noch");
        s.on_message(&stelle(1_500, 1.0));
        assert_eq!(s.now.status, Status::Playing);
    }

    #[test]
    fn sprung_bleibt_haengen() {
        let (mut s, _rx) = album(0);
        s.on_command(SpotifyCmd::Track(3));
        s.on_message(r#"{"type":"volume_changed","volume":0}"#);
        assert!(s.on_tick().is_empty());
        // Nur zwei von drei Sprüngen kamen an. Der dritte kann noch kommen: Eine Weile fragt die Box nur
        let fragt = |s: &mut Session, mal: u64| {
            s.sprung.as_mut().unwrap().seit = now_ms() - SPRUNG_FRAGEN_MS * mal;
            s.schritte_seit = now_ms() - SPRUNG_FRAGEN_MS * mal;
            assert_eq!(names(&s.on_tick()), ["get_queue"]);
            assert!(s.on_tick().is_empty(), "eine Frage, bis die Antwort da ist");
            s.on_message(&schlange(2, 6))
        };
        for mal in 1..6 {
            assert!(fragt(&mut s, mal).is_empty(), "{mal}");
        }
        // Dann nachbessern, höchstens dreimal
        for versuch in 1..=SPRUNG_VERSUCHE {
            s.sprung.as_mut().unwrap().fragen = 5;
            assert_eq!(names(&fragt(&mut s, 6)), ["skip_next"], "{versuch}");
        }
        // Immer noch nicht da: das Album neu, und am Ende die richtige Lautstärke
        s.sprung.as_mut().unwrap().fragen = 5;
        let out = fragt(&mut s, 6);
        assert_eq!(names(&out).last().unwrap(), "play");
        assert!(s.sprung.is_none());
        assert_eq!(s.resume.as_ref().map(|r| (r.skips_left, r.restore_volume)), Some((3, 80)));

        // Gar keine Antwort: nicht ewig stumm warten
        let (mut s, _rx) = album(0);
        s.on_command(SpotifyCmd::Track(1));
        s.sprung.as_mut().unwrap().seit -= SPRUNG_FRAGEN_MS;
        assert_eq!(names(&s.on_tick()), ["get_queue"]);
        s.sprung.as_mut().unwrap().seit -= SPRUNG_MAX_MS;
        assert!(names(&s.on_tick()).contains(&"play".to_string()));
    }

    #[test]
    fn anderes_album_waehrend_des_vorspulens_ist_nicht_stumm() {
        let (mut s, _rx) = album(0);
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 4, position_ms: 0, shuffle: false });
        s.on_message(r#"{"type":"volume_changed","volume":0}"#);
        let anderes = SpotifyCmd::Play { uri: "spotify:album:anderes".into(), track: 0, position_ms: 0, shuffle: false };
        let out = s.on_command(anderes.clone());
        let laut = out.iter().find(|v| v["command"] == "set_volume").expect("Lautstärke zurück");
        assert_eq!(laut["volume"], 80);
        let (mut s, _rx) = album(0);
        s.on_command(SpotifyCmd::Track(4));
        s.on_message(r#"{"type":"volume_changed","volume":0}"#);
        assert!(s.on_command(anderes).iter().any(|v| v["command"] == "set_volume" && v["volume"] == 80));
        assert!(!s.stumm());
    }

    #[test]
    fn titelliste_bleibt_in_der_reihenfolge_des_albums() {
        let (mut s, _rx) = album(0);
        (s.now.title, s.now.track_index, s.vorwaerts) = ("Titel 3".into(), Some(3), 3);
        s.on_message(&schlange(3, 6));
        assert_eq!(s.now.tracks, (0..6).map(|n| format!("Titel {n}")).collect::<Vec<_>>());
    }

    /// Runde 1 auf der Box: Nach Sprüngen stand das Album nicht mehr in seiner Reihenfolge da
    #[test]
    fn weiterhoeren_ohne_titelwechsel_haengt_nicht() {
        let spielt = r#"{"type":"playback_changed","status":"playing"}"#;
        let weiter = |track| SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track, position_ms: 42_000, shuffle: false };
        let warten = |s: &mut Session| s.resume.as_mut().unwrap().started_ms -= WEITER_FRAGEN_MS;
        // Derselbe Titel ist noch geladen: „spielt“, aber kein track_changed
        let (mut s, _rx) = album(0);
        s.on_command(weiter(0));
        s.on_message(spielt);
        assert!(!names(&s.on_tick()).contains(&"get_queue".into()), "nicht sofort");
        warten(&mut s);
        assert_eq!(names(&s.on_tick()), ["get_queue"]);
        assert_eq!(names(&s.on_message(&schlange(0, 6))), ["seek", "set_volume"]);
        assert!(s.resume.is_none());

        // Weiterhören bei Titel 2: der erste Wechsel blieb aus, die übrigen kommen
        let (mut s, _rx) = album(0);
        s.on_command(weiter(2));
        s.on_message(spielt);
        warten(&mut s);
        s.on_tick();
        assert_eq!(names(&s.on_message(&schlange(0, 6))), ["skip_next"]);
        let wechsel = r#"{"type":"track_changed"}"#;
        assert_eq!(names(&s.on_message(wechsel)), ["skip_next", "get_state", "get_queue"]);
        // (die Warteschlange, die jeder Wechsel mitbringt, zählt nicht als Antwort)
        assert!(s.on_message(&schlange(1, 6)).is_empty());
        assert_eq!(names(&s.on_message(wechsel)), ["seek", "set_volume", "get_queue"]);

        // Noch nicht am Spielen: nicht dazwischenfunken
        let (mut s, _rx) = album(0);
        s.on_command(weiter(0));
        warten(&mut s);
        assert!(!names(&s.on_tick()).contains(&"get_queue".into()));
    }

    /// Gegenprobe 31.12.2026: Kommt das gemerkte Lied nicht, spielt es, wo es gerade ist. Dann steht auch das da, nicht weiter „lädt“
    #[test]
    fn weiterhoeren_das_nicht_ankommt_zeigt_was_laeuft() {
        let (mut s, mut rx) = album(0);
        s.on_command(SpotifyCmd::Weiter { uri: "spotify:album:beispiel".into(), track: 5, position_ms: 42_000, lied: Platz { name: "Titel 5".into(), kennung: String::new() } });
        s.on_message(r#"{"type":"track_changed","item":{"decorations":{"identity":{"name":"Titel 0"}}}}"#);
        s.on_message(r#"{"type":"playback_changed","status":"playing"}"#);
        while rx.try_recv().is_ok() {}
        s.resume.as_mut().unwrap().started_ms -= 15_001;
        assert!(names(&s.on_tick()).contains(&"set_volume".into()));
        let mut zuletzt = None;
        while let Ok(e) = rx.try_recv() {
            if let EngineEvent::Now(_, n) = e {
                zuletzt = Some((n.status, n.title));
            }
        }
        assert_eq!(zuletzt, Some((Status::Playing, "Titel 0".into())));
    }

    #[test]
    fn titelliste_waechst_nach_dem_start() {
        let (mut s, _rx) = album(0);
        s.now.title = "Titel 0".into();
        s.warte = None;
        s.now.tracks.clear();
        s.on_message(&schlange(0, 4));
        assert_eq!(s.now.tracks.len(), 4);
        assert!(!names(&s.on_tick()).contains(&"get_queue".into()), "nicht sofort");
        s.liste_fragen.as_mut().unwrap().0 -= LISTE_FRAGEN_MS[0];
        assert_eq!(names(&s.on_tick()), ["get_queue"]);
        s.on_message(&schlange(0, 24));
        assert_eq!(s.now.tracks.len(), 24);
        // und hört wieder auf
        s.liste_fragen.as_mut().unwrap().0 -= 60_000;
        let gefragt = (0..10).filter(|_| names(&s.on_tick()).contains(&"get_queue".into())).count();
        assert_eq!(gefragt, 3);
        assert!(s.liste_fragen.is_none());
    }

    /// Alle Nachfragen nach der Titelliste stellen und beantworten; Ergebnis: die Gesamtzahl nach jeder Antwort
    fn nachfragen(s: &mut Session, antworten: [usize; 4]) -> Vec<Option<usize>> {
        s.now.title = "Titel 0".into();
        s.warte = None;
        s.now.tracks.clear();
        s.on_message(&schlange(0, 4));
        let zahl = |s: &Session| s.now.tracks_ganz.then_some(s.now.tracks.len());
        assert_eq!(zahl(s), None, "die ersten vier sind nicht das Album");
        s.liste_fragen.as_mut().unwrap().0 -= 60_000;
        antworten
            .map(|n| {
                assert!(names(&s.on_tick()).contains(&"get_queue".into()));
                s.on_message(&schlange(0, n));
                zahl(s)
            })
            .to_vec()
    }

    /// Rückmeldung 25.12.2026: Die Liste war vollständig zu sehen, die Zahl fehlte
    #[test]
    fn gesamtzahl_aus_der_vollstaendigen_liste() {
        let (mut s, _rx) = album(0);
        assert_eq!(nachfragen(&mut s, [4, 4, 24, 24]), [None, None, None, Some(24)], "nie 4");
        // sie wächst doch noch: die Zahl wächst mit
        s.queue_requested = true;
        s.on_message(&schlange(0, 25));
        assert!(s.now.tracks_ganz && s.now.tracks.len() == 25);
        // von Anfang an vier und nie mehr: vielleicht stecken geblieben, lieber keine Zahl
        let (mut s, _rx) = album(0);
        assert_eq!(nachfragen(&mut s, [4; 4]), [None; 4]);
        // bis zuletzt gewachsen: noch keine Zahl; der nächste Titel bringt die Bestätigung
        let (mut s, _rx) = album(0);
        assert_eq!(nachfragen(&mut s, [4, 4, 4, 24]), [None; 4]);
        s.now.title = "Titel 1".into();
        s.queue_requested = true;
        s.on_message(&schlange(1, 24));
        assert!(s.now.tracks_ganz && s.now.tracks.len() == 24);
        // etwas anderes angetippt: wieder unbekannt
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:anderes".into(), track: 0, position_ms: 0, shuffle: false });
        assert!(!s.now.tracks_ganz);
        // eine ungefragt geschickte Liste (auf 10 gekürzt) zählt nie als Antwort
        let (mut s, _rx) = album(0);
        nachfragen(&mut s, [4, 4, 4, 5]);
        s.on_message(&schlange(0, 5));
        assert!(!s.now.tracks_ganz);
    }

    /// Alle Nachfragen beantworten, immer mit derselben Warteschlange
    fn immer(s: &mut Session, antwort: &str) -> Option<usize> {
        s.liste_fragen.as_mut().unwrap().0 -= 60_000;
        for _ in LISTE_FRAGEN_MS {
            assert!(names(&s.on_tick()).contains(&"get_queue".into()));
            s.on_message(antwort);
        }
        gezeigt(s)
    }

    fn gezeigt(s: &Session) -> Option<usize> {
        s.now.tracks_ganz.then_some(s.now.tracks.len())
    }

    /// Gerade angetippt, noch keine Warteschlange da
    fn playlist(shuffle: bool) -> (Session, UnboundedReceiver<EngineEvent>) {
        let (mut s, rx) = album(0);
        s.on_command(SpotifyCmd::Play { uri: "spotify:playlist:beispiel".into(), track: 0, position_ms: 0, shuffle });
        s.on_message(r#"{"type":"playback_state","status":"playing","volume":80,"position":{"position_ms":0,"timestamp_ms":0,"speed":1.0}}"#);
        s.on_message(&json!({ "type": "playback_state", "status": "playing", "options": { "shuffle": shuffle } }).to_string());
        s.warte = None;
        s.now.title = "Titel 0".into();
        (s, rx)
    }

    /// Warteschlange mit eigenen Namen: `davor` zuletzt gespielt zuerst
    fn reihe(davor: &[&str], danach: &[String]) -> String {
        let e = |n: &str| json!({ "source": "context", "item": { "decorations": { "identity": { "name": n } } } });
        json!({ "type": "queue_changed", "previous": davor.iter().map(|n| e(n)).collect::<Vec<_>>(), "upcoming": danach.iter().map(|n| e(n)).collect::<Vec<_>>() }).to_string()
    }

    /// Rückmeldung 26.12.2026: Playlist mit 81 Liedern, alle in der Liste, die Zahl fehlte
    #[test]
    fn gesamtzahl_wenn_soloist_gleich_alle_kennt() {
        for alle in [40, 50, 51, 80] {
            let (mut s, _rx) = playlist(false);
            s.on_message(&schlange(0, alle));
            assert_eq!(gezeigt(&s), None);
            assert_eq!(immer(&mut s, &schlange(0, alle)), Some(alle));
        }
        // 80 kommende können abgeschnitten sein: Die Zahl kommt mit dem nächsten Titel, gewachsen oder nicht
        for zuerst in [4, 81] {
            let (mut s, _rx) = playlist(false);
            s.on_message(&schlange(0, zuerst));
            assert_eq!(immer(&mut s, &schlange(0, 81)), None);
            s.now.title = "Titel 1".into();
            s.queue_requested = true;
            s.on_message(&schlange(1, 81));
            assert_eq!(gezeigt(&s), Some(81));
        }
        // … sie war abgeschnitten (90 Titel, immer 80 voraus): nie 81, erst die 90
        let (mut s, _rx) = playlist(false);
        s.on_message(&schlange(0, 81));
        assert_eq!(immer(&mut s, &schlange(0, 81)), None);
        for bei in 1..12 {
            s.now.title = format!("Titel {bei}");
            for _ in 0..2 {
                s.queue_requested = true;
                s.on_message(&schlange(bei, (bei + 81).min(90)));
                assert_eq!(gezeigt(&s), (bei >= 10).then_some(90), "bei Titel {bei}");
            }
        }
        // stecken geblieben oder ungefragt gekürzt (höchstens 10 je Seite): keine Zahl
        for kurz in [4, 10, 11] {
            let (mut s, _rx) = playlist(false);
            s.on_message(&schlange(0, kurz));
            assert_eq!(immer(&mut s, &schlange(0, kurz)), None);
        }
    }

    #[test]
    fn gesamtzahl_auch_mit_zufall() {
        // von Anfang an
        let (mut s, _rx) = playlist(true);
        let namen: Vec<String> = (1..60).rev().map(|n| format!("Titel {n}")).collect();
        s.on_message(&reihe(&[], &namen));
        assert_eq!(immer(&mut s, &reihe(&[], &namen)), Some(60));
        // zwischendurch ein- und ausgeschaltet: Die Playlist ist dieselbe
        let (mut s, _rx) = playlist(false);
        s.on_message(&schlange(0, 4));
        assert_eq!(immer(&mut s, &schlange(0, 60)), Some(60));
        s.on_command(SpotifyCmd::Shuffle(true));
        assert_eq!(gezeigt(&s), None, "bis zur Antwort");
        s.on_message(&reihe(&[], &namen));
        assert_eq!(gezeigt(&s), Some(60));
        s.on_command(SpotifyCmd::Shuffle(false));
        s.on_message(&schlange(0, 7));
        assert_eq!(gezeigt(&s), Some(60), "die Reihenfolge von vorher gilt wieder, nie eine kleinere");
        s.queue_requested = true;
        s.on_message(&schlange(0, 60));
        assert_eq!(gezeigt(&s), Some(60));
        // ausgeschaltet, bevor die Zahl feststand, und danach kommen weniger als schon bekannt: keine
        let (mut s, _rx) = playlist(true);
        s.on_message(&reihe(&[], &namen));
        s.queue_requested = true;
        s.on_message(&reihe(&[], &namen));
        s.on_command(SpotifyCmd::Shuffle(false));
        assert_eq!(immer(&mut s, &schlange(0, 30)), None);
        // eingeschaltet, bevor die Zahl feststand; Gehörtes steht jetzt doppelt darin: lieber keine
        let (mut s, _rx) = playlist(false);
        s.on_message(&schlange(0, 4));
        s.on_command(SpotifyCmd::Shuffle(true));
        assert_eq!(immer(&mut s, &reihe(&["Titel 5", "Titel 6"], &namen)), None);
    }

    /// In eigenen Playlists steht ein Lied auch einmal doppelt
    #[test]
    fn gesamtzahl_nach_sprung_mit_doppeltem_titel() {
        let mut namen: Vec<String> = (1..60).map(|n| format!("Titel {n}")).collect();
        namen[30] = "Titel 3".into();
        namen[40].clear();
        for sprung in [SpotifyCmd::Prev, SpotifyCmd::Track(5)] {
            // vor dem Sprung bestätigt, und noch nicht
            for vorher in [true, false] {
                let (mut s, _rx) = playlist(false);
                s.queue_requested = true;
                s.on_message(&reihe(&[], &namen));
                if vorher {
                    assert_eq!(immer(&mut s, &reihe(&[], &namen)), Some(60));
                }
                s.on_command(sprung.clone());
                (s.sprung, _) = (None, s.schritte.clear());
                if vorher {
                    s.queue_requested = true;
                    s.on_message(&reihe(&[], &namen));
                    assert_eq!(gezeigt(&s), Some(60));
                } else {
                    assert_eq!(immer(&mut s, &reihe(&[], &namen)), Some(60));
                }
            }
        }
    }

    /// Weiterhören bei Titel 10 von 24: die richtige Nummer und die richtige Zahl
    #[test]
    fn gesamtzahl_beim_weiterhoeren() {
        let (mut s, _rx) = session();
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 9, position_ms: 0, shuffle: false });
        s.on_message(r#"{"type":"playback_state","status":"playing","volume":80,"position":{"position_ms":0,"timestamp_ms":0,"speed":1.0}}"#);
        for n in 0..=9 {
            s.on_message(r#"{"type":"track_changed"}"#);
            s.on_message(&schlange(n, (n + 4).min(24)));
        }
        assert!(!s.stumm());
        s.now.title = "Titel 9".into();
        s.liste_fragen.as_mut().unwrap().0 -= 60_000;
        for (alle, ganz) in [(13, false), (24, false), (24, false), (24, true)] {
            assert!(names(&s.on_tick()).contains(&"get_queue".into()));
            s.on_message(&schlange(9, alle));
            assert_eq!(s.now.tracks_ganz, ganz);
        }
        assert_eq!((s.now.track_index, s.now.tracks.len()), (Some(9), 24));
    }

    #[test]
    fn gesamtzahl_bei_zufall_und_nach_spruengen_lieber_keine() {
        let (mut s, _rx) = album(0);
        nachfragen(&mut s, [24; 4]);
        assert!(s.now.tracks_ganz);
        // Sprung: Die Zahl bleibt
        s.on_command(SpotifyCmd::Track(5));
        s.now.title = "Titel 5".into();
        s.queue_requested = true;
        s.on_message(&schlange(5, 24));
        assert!(s.now.tracks_ganz && s.now.tracks.len() == 24);
        // … eine Warteschlange, in der das laufende Lied erst noch kommt, ist von vorher: Sie ändert nichts
        let e = |n: usize| json!({ "source": "context", "item": { "decorations": { "identity": { "name": format!("Titel {n}") } } } });
        s.queue_requested = true;
        s.on_message(&json!({ "type": "queue_changed", "previous": [e(1)], "upcoming": (1..24).map(e).collect::<Vec<_>>() }).to_string());
        assert_eq!((s.now.tracks.len(), s.now.tracks_ganz), (24, true));
        // Zufall: keine; nach dem Ausschalten gilt wieder, was vorher feststand
        let (mut s, _rx) = album(0);
        nachfragen(&mut s, [24; 4]);
        for an in [true, false] {
            s.on_command(SpotifyCmd::Shuffle(an));
            for _ in 0..3 {
                s.queue_requested = true;
                s.on_message(&schlange(0, 7));
                assert_eq!(s.now.tracks_ganz.then_some(s.now.tracks.len()), (!an).then_some(24));
            }
        }
    }

    #[test]
    fn titelliste_bleibt_nach_spruengen_wie_das_album() {
        let (mut s, _rx) = album(0);
        let album: Vec<String> = (0..6).map(|n| format!("Titel {n}")).collect();
        // (der Name des ersten Titels kam erst nach der ersten Warteschlange: die Lücke füllt sich)
        assert_eq!(s.now.tracks[0], "");
        s.now.title = "Titel 0".into();
        s.on_message(&schlange(0, 6));
        assert_eq!(s.now.tracks, album);
        let e = |n: usize| json!({ "source": "context", "item": { "decorations": { "identity": { "name": format!("Titel {n}") } } } });
        // „zuletzt gespielt“ in der Reihenfolge des Hörens: nach 0 → 5 → 1
        s.ganz.gesprungen = true;
        (s.now.title, s.now.track_index) = ("Titel 1".into(), Some(1));
        s.on_message(&json!({ "type": "queue_changed", "previous": [e(0)], "upcoming": [e(5), e(2), e(3), e(4)] }).to_string());
        assert_eq!(s.now.tracks, album, "verdreht");
        // der Name des neuen Titels kommt erst nach der Warteschlange: kein Titel doppelt
        s.now.title = "Titel 5".into();
        s.on_message(&schlange(1, 6).replace("Titel 1", "x"));
        assert_eq!(s.now.tracks, album, "doppelt");
        assert_eq!(s.now.track_index, Some(1));
        // eine kürzere (abgeschnittene) Liste ersetzt die ganze nicht
        s.on_message(&schlange(1, 4));
        assert_eq!(s.now.tracks, album, "gekürzt");
        // ein neues Album beginnt mit seiner eigenen Liste
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:anderes".into(), track: 0, position_ms: 0, shuffle: false });
        s.now.title = "Titel 0".into();
        s.on_message(&schlange(0, 3));
        assert_eq!(s.now.tracks.len(), 3);
    }

    #[test]
    fn titelliste_fuellt_leere_namen() {
        let l = |namen: &[&str]| namen.iter().map(|n| Platz { name: n.to_string(), kennung: String::new() }).collect::<Vec<_>>();
        assert_eq!(liste_uebernehmen(&l(&["", "b"]), l(&["a", "b"])), Some(l(&["a", "b"])));
        assert_eq!(liste_uebernehmen(&l(&["a", "b"]), l(&["b", "a"])), None);
        assert_eq!(liste_uebernehmen(&l(&["a"]), l(&["a", "b"])), Some(l(&["a", "b"])));
        assert_eq!(liste_uebernehmen(&l(&["a"]), l(&["a"])), None);
        assert_eq!(liste_uebernehmen(&l(&["a", "", "c", "d"]), l(&["", "b", "c"])), Some(l(&["a", "b", "c", "d"])), "ein kurzer Ausschnitt füllt nur seine Lücken");
    }

    #[test]
    fn plain_play_needs_no_resume() {
        let (mut s, _rx) = session();
        let out = s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
        assert_eq!(names(&out).last().unwrap(), "play");
        assert!(s.resume.is_none());
    }

    #[test]
    fn titel_antippen_bei_zufall_bleibt_gemischt() {
        let (mut s, _rx) = session();
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: true });
        s.now.track_index = Some(1);
        let out = s.on_command(SpotifyCmd::Track(3));
        assert!(out.is_empty(), "lädt noch");
        let (mut s, _rx) = album(1);
        s.on_command(SpotifyCmd::Shuffle(true));
        // (gemischt zählt ab dem Lied, das gerade lief: seitdem eins weiter)
        (s.now.track_index, s.vorwaerts) = (Some(1), 1);
        let out = s.on_command(SpotifyCmd::Track(3));
        assert_eq!(names(&out), ["set_volume", "skip_next", "skip_next"], "stumm, und kein neues Abspielen in Album-Reihenfolge");
        // Kommt der Sprung nicht an: anhalten und es sagen, nicht irgendein anderes Lied und nicht das Album von vorn
        s.sprung.as_mut().unwrap().seit -= SPRUNG_MAX_MS + SPRUNG_FRAGEN_MS;
        s.on_tick();
        assert_eq!(names(&s.on_tick()), ["pause", "set_volume"]);
        assert!(s.shuffle && !s.stumm());
    }

    /// Ablauf-Test 26.12.2026: zwei schnelle Tipps bei Zufall. Der zweite kam an, während die Box noch zum ersten sprang,
    /// und ging verloren
    #[test]
    fn zweiter_schneller_tipp_bei_zufall_gilt() {
        let unterwegs = || {
            let (mut s, _rx) = album(1);
            s.on_command(SpotifyCmd::Shuffle(true));
            (s.now.track_index, s.vorwaerts) = (Some(1), 1);
            s.on_message(&schlange(1, 6));
            s.on_command(SpotifyCmd::Track(3));
            assert!(s.on_command(SpotifyCmd::Track(4)).is_empty(), "erst ankommen");
            s.on_command(SpotifyCmd::Track(5));
            s
        };
        let mut s = unterwegs();
        assert!(s.stumm());
        // (gezählt wird jeder gemeldete Wechsel, nicht, wie viele vorige Soloist nennt)
        let mut out = names(&s.on_message(&wechsel(2)));
        out.extend(names(&s.on_message(&wechsel(3))));
        out.extend(names(&s.on_tick()));
        out.extend(names(&s.on_message(&schlange(3, 6))));
        assert_eq!(out.iter().filter(|n| *n == "skip_next").count(), 2, "der letzte Tipp zählt: {out:?}");
        s.on_message(&wechsel(4));
        let mut out = s.on_message(&wechsel(5));
        out.extend(s.on_tick());
        out.extend(s.on_message(&schlange(5, 6)));
        assert!(!s.stumm() && !names(&out).contains(&"skip_next".into()), "einmal genügt");
        // „Zufall“ aus nimmt den Tipp nicht weg (schnelle Tipps, 31.12.2026): erst dorthin, dann umstellen
        let mut s = unterwegs();
        assert!(s.on_command(SpotifyCmd::Shuffle(false)).is_empty(), "erst ankommen");
        let mut out = vec![];
        for n in 2..=5 {
            out.extend(names(&s.on_message(&wechsel(n))));
            out.extend(names(&s.on_message(&schlange(n, 6))));
            assert_eq!(out.contains(&"set_shuffle".into()), n == 5, "{n}: {out:?}");
        }
        assert!(!s.shuffle && !s.stumm() && s.now.title == "Titel 5");
        // inzwischen etwas anderes gedrückt: Der alte Tipp ist vorbei
        for anderes in [SpotifyCmd::Pause, SpotifyCmd::Next] {
            let (mut s, was) = (unterwegs(), format!("{anderes:?}"));
            s.on_command(anderes);
            (2..=3).for_each(|n| drop(s.on_message(&wechsel(n))));
            s.on_tick();
            s.on_message(&schlange(3, 6));
            // („Weiter“ auf dem Weg meint das Lied nach dem angetippten)
            if was == "Next" {
                assert!(s.stumm());
                s.on_message(&wechsel(4));
                assert!(!names(&s.on_message(&schlange(4, 6))).iter().any(|n| n.starts_with("skip")), "nicht zurück zum angetippten");
                assert_eq!(s.now.track_index, Some(4));
            }
            assert!(!s.stumm(), "{was}: Ziel {:?}, bei {:?}, Schritte {:?}", s.sprung.as_ref().map(|s| (s.ziel, s.lied.clone())), s.now.track_index, s.schritte);
        }
    }

    /// Ablauf-Test 26.12.2026: Die Box startet die Playlist neu, und erst danach kommt die Antwort zur alten Liste
    #[test]
    fn verspaetete_alte_liste_zaehlt_nicht() {
        let (mut s, _rx) = album(2);
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
        s.on_message(&schlange(3, 9));
        assert!(s.now.tracks.is_empty() && s.now.track_index == Some(0));
        s.on_message(r#"{"type":"track_changed","item":{"decorations":{"identity":{"name":"Titel 0"}}}}"#);
        s.on_message(&schlange(0, 5));
        assert_eq!((s.now.tracks.len(), s.now.track_index), (5, Some(0)));
    }

    /// „Zufall“ gestartet und gleich ein Lied angetippt, aber Soloist mischt nicht: Die Liste beginnt noch einmal, der Tipp gilt weiter
    #[test]
    fn der_tipp_wartet_auch_wenn_die_liste_noch_einmal_beginnt() {
        let (mut s, _rx) = session();
        s.mischt = None;
        s.on_command(SpotifyCmd::Play { uri: "spotify:playlist:beispiel".into(), track: 0, position_ms: 0, shuffle: true });
        s.on_message(&wechsel(0));
        s.on_message(&schlange(0, 6));
        s.on_command(SpotifyCmd::Track(3));
        assert!(s.tipp.is_some(), "er wartet, bis klar ist, ob Soloist mischt");
        let out = s.on_message(&json!({ "type": "playback_state", "status": "playing", "options": { "shuffle": false } }).to_string());
        assert!(names(&out).contains(&"play".into()), "{out:?}");
        assert!(s.tipp.is_some(), "der Tipp ist verloren");
    }

    /// Soloist mischt noch vom letzten Mal, obwohl „Zufall“ aus ist: noch einmal beginnen, jetzt mit geladener Liste.
    /// Bis das geklärt ist, ist nichts zu hören
    #[test]
    fn mischt_soloist_noch_beginnt_die_liste_neu() {
        let titel = r#"{"type":"track_changed","item":{"decorations":{"identity":{"name":"Titel 5"}}}}"#;
        let stand = |mischt: bool| json!({ "type": "playback_state", "status": "playing", "options": { "shuffle": mischt } }).to_string();
        let laut = |out: &[Value]| out.iter().filter_map(|v| v["volume"].as_u64()).next_back();
        let frisch = |track, shuffle| {
            let (mut s, rx) = session();
            s.mischt = None;
            let out = s.on_command(SpotifyCmd::Play { uri: "spotify:playlist:beispiel".into(), track, position_ms: 0, shuffle });
            assert_eq!(laut(&out), Some(0));
            (s, rx)
        };
        for (track, soll) in [(0, false), (3, false), (0, true)] {
            let (mut s, mut rx) = frisch(track, soll);
            assert!(names(&s.on_message(titel)).contains(&"get_state".into()));
            let out = s.on_message(&stand(!soll));
            assert!(names(&out).contains(&"play".into()) && out.iter().any(|v| v["command"] == "set_shuffle" && v["enabled"] == json!(soll)), "{out:?}");
            assert_eq!(laut(&out), Some(0), "noch still");
            assert_eq!(s.resume.as_ref().map_or(0, |r| r.ziel), track);
            // (beim Weiterhören war vom ersten Versuch schon ein Schritt unterwegs)
            for _ in 0..track + u32::from(track > 0) {
                s.on_message(titel);
            }
            s.on_message(titel);
            assert!(s.stumm());
            while let Ok(EngineEvent::Now(_, n)) = rx.try_recv() {
                assert_eq!((n.status, n.title.as_str()), (Status::Loading, ""), "das falsche Lied zeigt sie auch nicht");
            }
            let out = s.on_message(&stand(soll));
            assert_eq!((laut(&out), s.stumm(), s.now.mischt_vielleicht), (Some(100), false, false));
            // beim nächsten Mal ist es bekannt: gleich zu hören
            let out = s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: soll });
            assert_eq!(laut(&out), Some(100));
        }
        // es hilft auch beim zweiten Mal nicht: im Lauf umstellen, und wieder zu hören
        let (mut s, _rx) = frisch(0, false);
        s.on_message(titel);
        s.on_message(&stand(true));
        s.on_message(titel);
        let out = s.on_message(&stand(true));
        assert_eq!((names(&out).contains(&"play".into()), laut(&out), s.stumm()), (false, Some(100), false));
        assert!(out.iter().any(|v| v["command"] == "set_shuffle" && v["enabled"] == json!(false)));
        // keine Antwort, oder das Kind drückt etwas: nicht stumm bleiben
        let (mut s, _rx) = frisch(0, false);
        s.on_message(titel);
        s.anfang.as_mut().unwrap().gefragt = Some(now_ms() - ANFANG_ANTWORT_MS);
        assert_eq!((laut(&s.on_tick()), s.stumm()), (Some(100), false));
        for c in [SpotifyCmd::Pause, SpotifyCmd::Next, SpotifyCmd::Shuffle(true)] {
            let (mut s, _rx) = frisch(0, false);
            assert_eq!((laut(&s.on_command(c)), s.stumm()), (Some(100), false));
        }
        // später am Handy umgestellt: das gilt
        let (mut s, _rx) = frisch(0, false);
        s.on_message(titel);
        s.on_message(&stand(false));
        assert!(!names(&s.on_message(&stand(true))).contains(&"play".into()));
    }

    /// Ein Titel, den Soloist bei Zufall noch nicht eingereiht hat: genau der läuft, danach geht es gemischt weiter
    #[test]
    fn titel_aus_dem_rest_bei_zufall() {
        let (mut s, _rx) = album(1);
        s.on_command(SpotifyCmd::Shuffle(true));
        let out = s.on_command(SpotifyCmd::AlbumTitel(4));
        assert_eq!((names(&out).last().map(String::as_str), &out[0]["enabled"]), (Some("play"), &json!(false)));
        assert_eq!(s.resume.as_ref().map(|r| r.ziel), Some(4));
        let wechsel = r#"{"type":"track_changed","item":{"decorations":{"identity":{"name":"X"}}}}"#;
        s.on_message(r#"{"type":"playback_changed","status":"playing"}"#);
        for _ in 0..4 {
            let out = s.on_message(wechsel);
            assert!(!names(&out).contains(&"set_shuffle".to_string()), "erst am Ziel");
        }
        let out = s.on_message(wechsel);
        assert!(out.iter().any(|v| v["command"] == "set_shuffle" && v["enabled"] == json!(true)), "{out:?}");
        assert!(s.shuffle && !s.danach_mischen);
    }

    /// Rückmeldung 24.12.2026: Bei Titel 50 einer Playlist rauschten oben alle Titel davor durch
    #[test]
    fn beim_vorspulen_rauscht_nichts_durch() {
        let titel = |rx: &mut UnboundedReceiver<EngineEvent>| {
            let mut alle = Vec::new();
            while let Ok(ev) = rx.try_recv() {
                if let EngineEvent::Now(_, n) = ev {
                    alle.push((n.title, n.track_index));
                }
            }
            alle
        };
        let wechsel = |n: u32| format!(r#"{{"type":"track_changed","item":{{"decorations":{{"identity":{{"name":"Titel {n}"}}}}}}}}"#);
        // im laufenden Album
        let (mut s, mut rx) = album(0);
        titel(&mut rx);
        s.now.tracks = (0..6).map(|n| format!("Titel {n}")).collect();
        s.on_command(SpotifyCmd::Track(4));
        s.on_message(&wechsel(1));
        s.on_message(&wechsel(2));
        let gezeigt = titel(&mut rx);
        assert!(!gezeigt.is_empty() && gezeigt.iter().all(|t| *t == ("Titel 4".to_string(), Some(4))), "{gezeigt:?}");
        // beim Weiterhören: die Namen sind noch unbekannt
        let (mut s, mut rx) = session();
        titel(&mut rx);
        s.on_command(SpotifyCmd::Play { uri: "spotify:playlist:beispiel".into(), track: 50, position_ms: 0, shuffle: false });
        for n in 0..5 {
            s.on_message(&wechsel(n));
        }
        let gezeigt = titel(&mut rx);
        assert!(gezeigt.iter().all(|t| *t == (String::new(), Some(50))), "{gezeigt:?}");
    }

    #[test]
    fn reads_item_and_track_index() {
        let (mut s, mut rx) = session();
        s.on_message(
            r#"{"type":"playback_state","status":"playing","volume":80,
               "item":{"uri":"spotify:track:t","entity_type":"track","decorations":{
                 "identity":{"name":"Erfundener Titel"},
                 "creators":[{"uri":"spotify:artist:a","entity_type":"artist","decorations":{"identity":{"name":"Erfundene Band"}}}],
                 "playback":{"duration_ms":180000},
                 "visual_identity":{"cover":[{"url":"https://example.org/s.jpg","size":"small"},{"url":"https://example.org/l.jpg","size":"large"}]}}},
               "position":{"position_ms":1000,"timestamp_ms":0,"speed":1.0}}"#,
        );
        s.on_message(r#"{"type":"queue_changed","previous":[{"uid":"1","source":"context","item":{}},{"uid":"2","source":"context","item":{}}],"upcoming":[]}"#);
        let mut last = None;
        while let Ok(ev) = rx.try_recv() {
            if let EngineEvent::Now(_, now) = ev {
                last = Some(now);
            }
        }
        let now = last.unwrap();
        assert_eq!(now.title, "Erfundener Titel");
        assert_eq!(now.subtitle, "Erfundene Band");
        assert_eq!(now.cover, "https://example.org/l.jpg");
        assert_eq!(now.duration_ms, 180_000);
        assert_eq!(now.track_index, Some(2));
        assert_eq!(now.status, Status::Playing);
        assert_eq!(s.volume, 80);
    }

    #[test]
    fn ohne_antwort_erst_wiederholen_dann_neu_starten() {
        let (mut s, _rx) = session();
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
        assert!(s.needs_tick());
        assert!(s.on_tick().is_empty(), "noch keine 10 s");
        // 10 s ohne Antwort
        s.warte.as_mut().unwrap().0 -= ANTWORT_MAX_MS;
        let out = s.on_tick();
        assert_eq!(names(&out), ["play"]);
        assert_eq!(out[0]["uri"], "spotify:album:beispiel");
        assert!(s.neustart.is_none());
        s.warte.as_mut().unwrap().0 -= ANTWORT_MAX_MS;
        s.on_tick();
        assert!(matches!(s.neustart, Some(SpotifyCmd::Play { .. })));
        assert!(s.warte.is_none());
    }

    /// Weitertippen auf dasselbe schiebt Wiederholung und Neustart nicht hinaus; ein anderer Wunsch beginnt von vorn
    #[test]
    fn derselbe_wunsch_behaelt_seine_frist() {
        let play = |uri: &str| SpotifyCmd::Play { uri: uri.into(), track: 0, position_ms: 0, shuffle: false };
        let (mut s, _rx) = session();
        s.on_command(play("spotify:album:beispiel"));
        s.warte.as_mut().unwrap().0 -= ANTWORT_MAX_MS - 4_000;
        assert_eq!(names(&s.on_command(play("spotify:album:beispiel"))).iter().filter(|n| *n == "play").count(), 1, "der Tipp selbst geht hinaus");
        s.warte.as_mut().unwrap().0 -= 4_000;
        assert_eq!(names(&s.on_tick()), ["play"], "10 s nach dem ersten");
        s.on_command(play("spotify:album:beispiel"));
        s.warte.as_mut().unwrap().0 -= ANTWORT_MAX_MS;
        s.on_tick();
        assert!(s.neustart.is_some(), "der Zähler blieb");

        s.neustart = None;
        s.on_command(play("spotify:album:beispiel"));
        s.warte.as_mut().unwrap().0 -= ANTWORT_MAX_MS - 1_000;
        s.on_command(play("spotify:album:anderes"));
        s.warte.as_mut().unwrap().0 -= 2_000;
        assert!(s.on_tick().is_empty(), "ein anderer Wunsch beginnt neu");
    }

    /// Antwortet Soloist erst nach 8 s, kommt von der Box selbst kein zweites „play“
    #[test]
    fn langsame_antwort_keine_wiederholung() {
        let (mut s, _rx) = session();
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
        s.warte.as_mut().unwrap().0 -= 8_000;
        assert!(!names(&s.on_tick()).contains(&"play".to_string()));
        s.on_message(r#"{"type":"playback_changed","status":"playing"}"#);
        assert!(s.warte.is_none());
    }

    /// Nachholen nach einem Abriss: neue Frist, sonst startete Soloist gleich neu
    #[test]
    fn nachgeholt_beginnt_die_frist_neu() {
        let (mut s, _rx) = session();
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
        let w = s.warte.as_mut().unwrap();
        (w.0, w.2) = (w.0 - 20_000, 1);
        s.getrennt(vec![]);
        assert!(names(&s.verbunden(&mut VecDeque::new())).contains(&"play".to_string()));
        assert!(!names(&s.on_tick()).contains(&"play".to_string()));
        assert!(s.neustart.is_none() && s.warte.as_ref().is_some_and(|w| w.2 == 0));
    }

    /// Nochmal getippt, während die Verbindung weg war: Über die neue beginnt die Frist des Tipps von vorn
    #[test]
    fn nochmal_getippt_beim_abriss_beginnt_die_frist_neu() {
        let play = || SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false };
        let (mut s, _rx) = session();
        s.on_command(play());
        let w = s.warte.as_mut().unwrap();
        (w.0, w.2) = (w.0 - 20_000, 1);
        s.getrennt(vec![]);
        let out = names(&s.verbunden(&mut VecDeque::from([play()])));
        assert_eq!(out.iter().filter(|n| *n == "play").count(), 1, "{out:?}");
        assert!(!names(&s.on_tick()).contains(&"play".to_string()));
        assert!(s.neustart.is_none() && s.warte.as_ref().is_some_and(|w| w.2 == 0));
    }

    /// Als wäre so viel Zeit vergangen
    fn vor(d: Duration) -> Instant {
        Instant::now().checked_sub(d).unwrap()
    }

    #[test]
    fn schweigt_soloist_startet_er_neu_und_spielt_weiter() {
        let (mut s, _rx) = session();
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
        let state = json!({ "type": "playback_state", "status": "playing", "item": { "decorations": { "identity": { "name": "Folge 1" } } },
            "position": { "position_ms": 61_000, "timestamp_ms": now_ms(), "speed": 1.0 } }).to_string();
        s.on_message(&state);
        assert!(s.on_tick().is_empty(), "eben erst gemeldet");
        // Hat er noch nie auf eine Nachfrage geantwortet, gilt Schweigen nicht als hängen
        s.letzte = vor(STILL_SPIELT);
        assert_eq!(names(&s.on_tick()), ["get_state"]);
        assert!(std::mem::take(&mut s.ping));
        s.gefragt = Some(vor(STUMM_MAX));
        s.on_tick();
        assert!(s.tot.is_none() && s.gefragt.is_none());
        // Er antwortet (ein Pong genügt) und schweigt danach
        s.letzte = vor(STILL_SPIELT);
        s.on_tick();
        s.lebt();
        assert!(s.antwortet);
        s.letzte = vor(STILL_SPIELT);
        s.on_tick();
        assert!(s.tot.is_none());
        s.gefragt = Some(vor(STUMM_MAX));
        s.on_tick();
        assert_eq!(s.tot, Some(Haengt::Stumm));
        s.now.track_index = Some(2);
        let Some(SpotifyCmd::Weiter { uri, track, position_ms, lied }) = s.weiter() else { panic!() };
        assert_eq!((uri.as_str(), track, lied.name.as_str()), ("spotify:album:beispiel", 2, "Folge 1"));
        assert!((61_000..63_000).contains(&position_ms));
        // Pausiert: neu starten ja, aber nichts von selbst abspielen
        s.on_message(r#"{"type":"playback_changed","status":"paused"}"#);
        assert!(s.weiter().is_none());
        s.letzte = vor(STILL_SPIELT);
        assert!(s.on_tick().is_empty(), "ohne Ton reicht es, seltener zu fragen");
    }

    #[test]
    fn steht_mitten_im_lied() {
        let (mut s, _rx) = session();
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
        let antwort = |s: &mut Session, pos: u64, speed: f64| {
            s.letzte = vor(STILL_SPIELT);
            s.on_tick();
            let state = json!({ "type": "playback_state", "status": "playing", "item": { "decorations": { "identity": { "name": "Folge 1" } } },
                "position": { "position_ms": pos, "timestamp_ms": now_ms(), "speed": speed } });
            s.on_message(&state.to_string());
            s.steht_faellig.take()
        };
        assert_eq!(antwort(&mut s, 50_000, 0.0), None);
        assert_eq!(antwort(&mut s, 50_000, 0.0), None);
        assert_eq!(antwort(&mut s, 50_000, 0.0), Some(0), "erst neu laden");
        let out = s.neu_laden();
        assert_eq!(names(&out).last().unwrap(), "play");
        s.warte = None;
        s.resume = None;
        for _ in 0..2 {
            assert_eq!(antwort(&mut s, 50_000, 0.0), None);
        }
        assert_eq!(antwort(&mut s, 50_000, 0.0), Some(1), "dann neu starten");
        for _ in 0..4 {
            assert_eq!(antwort(&mut s, 50_000, 0.0), None, "dann ist Schluss");
        }
        assert_eq!(antwort(&mut s, 58_000, 1.0), None);
        assert_eq!(s.steht_versuche, 0);
        // Er läuft und meldet immer denselben alten Stand: kein Hänger
        for _ in 0..5 {
            assert_eq!(antwort(&mut s, 58_000, 1.0), None);
        }
    }

    #[test]
    fn antwort_beendet_das_warten() {
        let (mut s, _rx) = session();
        s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
        s.on_message(r#"{"type":"playback_changed","status":"playing"}"#);
        assert!(s.warte.is_none());
    }

    #[test]
    fn wunsch_nach_neustart_wird_nachgeholt() {
        let (tx, _rx) = unbounded_channel();
        let mut s = Session::new(tx);
        s.nachholen = Some(SpotifyCmd::Play { uri: "spotify:playlist:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
        let out = s.on_message(r#"{"type":"auth_state","logged_in":true}"#);
        assert_eq!(names(&out).first().unwrap(), "get_state");
        assert_eq!(names(&out).last().unwrap(), "play");
        assert!(s.nachholen.is_none());
    }

    #[test]
    fn not_logged_in_reports_not_paired() {
        let (tx, mut rx) = unbounded_channel();
        let mut s = Session::new(tx);
        s.on_message(r#"{"type":"auth_state","logged_in":false}"#);
        assert!(s.on_command(SpotifyCmd::Play { uri: "spotify:album:x".into(), track: 0, position_ms: 0, shuffle: false }).is_empty());
        let mut saw = false;
        while let Ok(e) = rx.try_recv() {
            saw |= matches!(e, EngineEvent::Spotify(SpotifyState::NotPaired));
        }
        assert!(saw);
    }

    /// Soloist, wie ihn `run_once` sieht: Die erste Verbindung reißt ab, und im selben Moment kommt „Play“. `danach` kommt, solange sie
    /// weg ist. Ergebnis: was auf der zweiten ankommt („play“ mit Adresse)
    #[cfg(unix)]
    async fn abriss_beim_senden(danach: Vec<SpotifyCmd>) -> Vec<String> {
        use std::os::unix::fs::PermissionsExt;
        diagnose::NICHT_MITSCHREIBEN.set(true);
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        let ordner = std::env::temp_dir().join(format!("zepobox-abriss-{}-{port}", std::process::id()));
        std::fs::create_dir_all(&ordner).unwrap();
        let binary = ordner.join("soloist");
        std::fs::write(&binary, format!("#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = --data-dir ] && d=\"$2\"; shift; done\necho 127.0.0.1 > \"$d/ws.addr\"; echo {port} > \"$d/ws.port\"\nexec sleep 60\n")).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let settings = Settings { device_name: "Test".into(), binary, key_file: ordner.join("key"), data_dir: ordner.join("d"), cache_dir: ordner.join("c"), auto_update: false };
        let (events, _ereignisse) = unbounded_channel();
        let (tx, mut rx) = unbounded_channel();
        let erneuern = std::sync::Arc::new(erneuern::Erneuern::neu(crate::episodes::http_client(), settings.binary.clone(), settings.data_dir.clone()));
        let box_ = async { run_once(&settings, &erneuern, "erfunden", &events, &mut rx, None, &mut None, &mut Rettung::default()).await.map(|_| ()) };
        let play = |uri: &str| SpotifyCmd::Play { uri: uri.into(), track: 0, position_ms: 0, shuffle: false };
        let anmeldung = || Message::text(r#"{"type":"auth_state","logged_in":true,"is_active":false,"device_name":"Test"}"#);
        let soloist = async {
            let mut ws = tokio_tungstenite::accept_async(server.accept().await.unwrap().0).await.unwrap();
            ws.send(anmeldung()).await.unwrap();
            ws.next().await.unwrap().unwrap();
            let leitung = ws.into_inner();
            leitung.set_zero_linger().unwrap();
            drop(leitung);
            tx.send(play("spotify:album:gewuenscht")).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            danach.into_iter().for_each(|c| tx.send(c).unwrap());
            let mut ws = tokio_tungstenite::accept_async(server.accept().await.unwrap().0).await.unwrap();
            ws.send(anmeldung()).await.unwrap();
            let mut da = vec![];
            while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_millis(600), ws.next()).await {
                if let Ok(v) = serde_json::from_str::<Value>(m.to_text().unwrap_or("")) {
                    da.push(format!("{} {}", v["command"].as_str().unwrap_or(""), v["uri"].as_str().unwrap_or("")));
                }
            }
            da
        };
        let da = tokio::select! {
            r = box_ => panic!("Soloist aufgegeben: {r:?}"),
            da = tokio::time::timeout(Duration::from_secs(20), soloist) => da.expect("keine zweite Verbindung").into_iter().filter(|c| c.starts_with("play ") || c.starts_with("pause")).collect(),
        };
        let _ = std::fs::remove_dir_all(&ordner);
        da
    }

    /// Gemessen 31.12.2026: Reißt die Verbindung beim Senden ab, blieb die Box stumm bei „lädt“. Der Wunsch kommt genau einmal
    #[cfg(unix)]
    #[tokio::test]
    async fn abriss_beim_senden_holt_den_wunsch_einmal_nach() {
        // (mal bemerkt sie es beim Senden, mal beim Lesen)
        for _ in 0..8 {
            assert_eq!(abriss_beim_senden(vec![]).await, ["play spotify:album:gewuenscht"]);
        }
    }

    /// Pause oder etwas anderes, während die Verbindung weg war: Das Neuere gilt, nichts spielt von selbst los
    #[cfg(unix)]
    #[tokio::test]
    async fn abriss_beim_senden_das_neuere_gilt() {
        for _ in 0..4 {
            let da = abriss_beim_senden(vec![SpotifyCmd::Pause]).await;
            assert!(!da.iter().any(|c| c.starts_with("play")), "{da:?}");
            let anderes = SpotifyCmd::Play { uri: "spotify:album:anderes".into(), track: 0, position_ms: 0, shuffle: false };
            assert_eq!(abriss_beim_senden(vec![anderes]).await, ["play spotify:album:anderes"]);
        }
    }

    /// „Leiser“, während Soloist aus ist, nimmt den gemerkten Tipp nicht weg
    #[test]
    fn leiser_waehrend_des_absturzes_behaelt_den_wunsch() {
        let uri = || "spotify:playlist:beispiel".to_string();
        let start = |shuffle| SpotifyCmd::Play { uri: uri(), track: if shuffle { 0 } else { 2 }, position_ms: 0, shuffle };
        let lied = || Platz { name: "Titel 5".into(), ..Platz::default() };
        let play = |track, shuffle| format!("{:?}", SpotifyCmd::Play { uri: uri(), track, position_ms: 0, shuffle });
        let neu = || format!("{:?}", SpotifyCmd::Weiter { uri: uri(), track: 5, position_ms: 0, lied: lied() });
        let ein = |c: SpotifyCmd, gemischt: bool, soll: Option<String>, sagt: bool| {
            let was = format!("{c:?}, Zufall {gemischt}");
            let (tx, mut rx) = unbounded_channel();
            let hinweis = |rx: &mut UnboundedReceiver<EngineEvent>| std::iter::from_fn(|| rx.try_recv().ok()).any(|e| matches!(e, EngineEvent::Now(_, n) if n.nicht_geschafft));
            let gibt = |n: &Option<(SpotifyCmd, Instant)>| n.as_ref().map(|(c, _)| format!("{c:?}"));
            // Soloist ging eben aus
            let mut nachholen = Some((start(gemischt), Instant::now()));
            neuestes(&mut VecDeque::from([c.clone()]), &mut nachholen, &tx);
            assert_eq!((gibt(&nachholen), hinweis(&mut rx)), (soll.clone(), sagt), "{was}");
            nachholen = None;
            neuestes(&mut VecDeque::from([start(gemischt), c.clone()]), &mut nachholen, &tx);
            assert_eq!((gibt(&nachholen), hinweis(&mut rx)), (soll.clone(), sagt), "danach {was}");
            // schon wieder verbunden, aber noch nicht angemeldet
            let mut s = Session::new(tx);
            s.nachholen = Some(start(gemischt));
            s.befehl(c);
            assert_eq!((s.nachholen.as_ref().map(|c| format!("{c:?}")), hinweis(&mut rx)), (soll, sagt), "vor dem Anmelden {was}");
        };
        for c in [SpotifyCmd::Duck(true), SpotifyCmd::LautNeu, SpotifyCmd::Seek(0)] {
            ein(c, false, Some(play(2, false)), false);
        }
        ein(SpotifyCmd::Pause, false, None, false);
        // ein anderes Lied angetippt: Dieses spielt danach, nie das alte
        ein(SpotifyCmd::Lied(5, lied()), false, Some(neu()), false);
        ein(SpotifyCmd::AlbumLied(5, lied()), false, Some(neu()), false);
        for (c, gemischt) in [(SpotifyCmd::Track(5), false), (SpotifyCmd::AlbumTitel(5), false), (SpotifyCmd::Track(5), true), (SpotifyCmd::Lied(5, lied()), true), (SpotifyCmd::AlbumLied(5, lied()), true)] {
            ein(c, gemischt, None, true);
        }
        ein(SpotifyCmd::Next, false, Some(play(3, false)), false);
        ein(SpotifyCmd::Prev, false, Some(play(1, false)), false);
        ein(SpotifyCmd::Shuffle(false), true, Some(play(0, false)), false);
    }

    /// Dasselbe, wenn Soloist schon wieder verbunden, aber noch nicht angemeldet ist: Danach spielt das angetippte Lied
    #[test]
    fn tipp_vor_dem_anmelden_spielt_statt_des_alten() {
        let (tx, mut rx) = unbounded_channel();
        let mut s = Session::new(tx);
        s.nachholen = Some(SpotifyCmd::Play { uri: "spotify:playlist:beispiel".into(), track: 2, position_ms: 0, shuffle: false });
        s.befehl(SpotifyCmd::Lied(5, Platz { name: "Titel 5".into(), ..Platz::default() }));
        s.on_message(r#"{"type":"auth_state","logged_in":true}"#);
        let r = s.resume.as_ref().expect("startet");
        assert_eq!((r.ziel, r.lied.as_ref().map(|l| l.name.as_str())), (5, Some("Titel 5")));
        // nach „Pause“ beginnt nichts von selbst
        s.logged_in = false;
        s.nachholen = Some(SpotifyCmd::Play { uri: "spotify:playlist:beispiel".into(), track: 2, position_ms: 0, shuffle: false });
        s.befehl(SpotifyCmd::Pause);
        s.befehl(SpotifyCmd::Track(5));
        assert!(!names(&s.on_message(r#"{"type":"auth_state","logged_in":true}"#)).contains(&"play".into()));
        while rx.try_recv().is_ok() {}
    }

    /// Dasselbe in der Sekunde, bevor Soloist wieder startet
    #[tokio::test]
    async fn tipp_waehrend_soloist_neu_startet() {
        let lied = Platz { name: "Titel 5".into(), ..Platz::default() };
        for (c, bleibt, sagt) in [(SpotifyCmd::Lied(5, lied), true, false), (SpotifyCmd::Track(5), false, true), (SpotifyCmd::Duck(true), true, false), (SpotifyCmd::Pause, false, false)] {
            let was = format!("{c:?}");
            let (tx, mut events) = unbounded_channel();
            let (befehle, mut rx) = unbounded_channel();
            befehle.send(c).unwrap();
            let mut nachholen = Some((SpotifyCmd::Play { uri: "spotify:playlist:beispiel".into(), track: 2, position_ms: 0, shuffle: false }, Instant::now()));
            assert!(!wait_or_drain(&mut rx, &tx, Duration::from_millis(50), "", &mut nachholen).await);
            assert_eq!(nachholen.is_some(), bleibt, "{was}");
            assert_eq!(events.try_recv().is_ok(), sagt, "{was}");
        }
        // Nach „Pause“ kommt nichts wieder, egal was danach noch gedrückt wird
        for danach in [SpotifyCmd::Duck(true), SpotifyCmd::Seek(0), SpotifyCmd::Next, SpotifyCmd::Prev, SpotifyCmd::Shuffle(true), SpotifyCmd::Track(5)] {
            let was = format!("Pause, {danach:?}");
            let wunsch = || Some((SpotifyCmd::Play { uri: "spotify:playlist:beispiel".into(), track: 2, position_ms: 0, shuffle: false }, Instant::now()));
            let (tx, _events) = unbounded_channel();
            let (befehle, mut rx) = unbounded_channel();
            [SpotifyCmd::Pause, danach.clone()].into_iter().for_each(|c| befehle.send(c).unwrap());
            let mut nachholen = wunsch();
            assert!(!wait_or_drain(&mut rx, &tx, Duration::from_millis(50), "", &mut nachholen).await);
            assert!(nachholen.is_none(), "{was}");
            nachholen = wunsch();
            neuestes(&mut VecDeque::from([SpotifyCmd::Pause, danach]), &mut nachholen, &tx);
            assert!(nachholen.is_none(), "{was}");
        }
    }

    /// „Zufall“ an, eine Zeile ohne Namen angetippt, und die Schritte kommen nicht an: nicht still das nächstbeste Lied
    #[test]
    fn tipp_bei_zufall_ohne_namen_haelt_an_wenn_er_nicht_ankommt() {
        let (mut s, mut rx) = album(1);
        s.on_command(SpotifyCmd::Shuffle(true));
        (s.now.track_index, s.vorwaerts) = (Some(1), 1);
        s.on_message(&schlange(1, 6));
        s.now.tracks[3] = String::new();
        s.befehl(SpotifyCmd::Track(3));
        assert!(s.sprung.as_ref().is_some_and(|x| x.lied.is_none()) && s.stumm());
        while rx.try_recv().is_ok() {}
        s.schritte.clear();
        let out = names(&s.sprung_aufgeben());
        assert!(out.contains(&"pause".into()) && !out.contains(&"play".into()), "{out:?}");
        let mut hinweis = false;
        while let Ok(e) = rx.try_recv() {
            hinweis |= matches!(e, EngineEvent::Now(_, n) if n.nicht_geschafft && n.status == Status::Paused);
        }
        assert!(hinweis && !s.stumm());
        // dieselbe Zeile noch einmal: Jetzt kommen die Schritte an, und sie spielt
        s.on_message(r#"{"type":"playback_changed","status":"paused"}"#);
        let out = names(&s.befehl(SpotifyCmd::Track(3)));
        assert!(out.contains(&"play".into()) && out.iter().filter(|c| *c == "skip_next").count() == 2, "{out:?}");
        s.on_message(&wechsel(2));
        s.on_message(&wechsel(3));
        s.on_message(r#"{"type":"playback_changed","status":"playing"}"#);
        s.on_message(&schlange(3, 6));
        assert_eq!((s.now.track_index, s.now.title.as_str(), s.now.status, s.stumm(), s.sprung.is_none()), (Some(3), "Titel 3", Status::Playing, false, true));
    }

    /// Angehalten und „Zurück“ beim ersten Lied mit „Zufall“: an den Anfang, und die Box hält sich nicht für spielend
    #[test]
    fn zurueck_beim_ersten_mit_zufall_in_der_pause() {
        let (mut s, _rx) = album(1);
        s.on_command(SpotifyCmd::Shuffle(true));
        s.on_command(SpotifyCmd::Pause);
        s.on_message(r#"{"type":"playback_changed","status":"paused"}"#);
        assert_eq!(names(&s.on_command(SpotifyCmd::Prev)), ["seek"]);
        s.on_tick();
        assert_eq!(s.now.status, Status::Paused, "erst wenn Soloist es sagt, spielt er");
        assert_eq!(names(&s.on_command(SpotifyCmd::Resume)), ["play"]);
    }

    /// Der Sprung scheitert, und „Zufall“ wartet noch: Er wird trotzdem gestellt, denn der Knopf zeigt ihn schon. Es bleibt angehalten
    #[test]
    fn gescheiterter_sprung_stellt_zufall_und_bleibt_angehalten() {
        let (mut s, _rx) = album(1);
        s.befehl(SpotifyCmd::Track(4));
        assert!(s.befehl(SpotifyCmd::Shuffle(true)).is_empty(), "erst ankommen");
        let mut out = names(&s.nicht_geschafft());
        s.schritte.clear();
        out.extend(names(&s.on_message(r#"{"type":"playback_changed","status":"paused"}"#)));
        out.extend(names(&s.on_tick()));
        assert!(out.contains(&"pause".into()) && out.contains(&"set_shuffle".into()) && !out.contains(&"play".into()), "{out:?}");
        assert!(s.shuffle && s.umstellen.is_none() && s.now.status == Status::Paused);
    }

    /// Eben angekommen bei „Titel 3“, und von vorher können noch Schritte kommen
    fn bewacht() -> (Session, UnboundedReceiver<EngineEvent>) {
        let (mut s, rx) = album(3);
        s.on_message(&wechsel(3));
        s.on_message(&schlange(3, 10));
        (s.now.track_index, s.erstes) = (Some(3), 0);
        s.schritte.clear();
        s.ueberlagert = Some(now_ms());
        let lied = s.laeuft();
        s.wache_stellen(3, Some(lied));
        (s, rx)
    }

    /// Ein alter Schritt kam erst nach der Ankunft: einmal still zurück, beim zweiten Mal anhalten und es sagen
    #[test]
    fn angetipptes_lied_bleibt_nach_der_ankunft() {
        let (mut s, mut rx) = bewacht();
        s.on_message(&wechsel(4));
        assert!(s.sprung.as_ref().is_some_and(|x| x.ziel == 3) && s.stumm(), "zurück zum angetippten");
        s.schritte.clear();
        s.sprung.as_mut().unwrap().ziel = 3;
        let out = s.on_message(&wechsel(3));
        assert!(s.sprung.is_none() && names(&out).contains(&"set_volume".into()), "wieder da: {out:?}");
        while rx.try_recv().is_ok() {}
        let out = names(&s.on_message(&wechsel(4)));
        assert!(out.contains(&"pause".into()) && !out.contains(&"play".into()), "{out:?}");
        let mut hinweis = false;
        while let Ok(e) = rx.try_recv() {
            hinweis |= matches!(e, EngineEvent::Now(_, n) if n.nicht_geschafft && n.status == Status::Paused);
        }
        assert!(hinweis);
    }

    /// Sie arbeitet nie gegen das Kind: Jede Taste beendet sie, und ein Lied, das zu Ende ist, holt sie nicht zurück
    #[test]
    fn wache_endet_mit_jeder_taste_und_mit_dem_lied() {
        let lied = || Platz { name: "Titel 6".into(), kennung: String::new() };
        let play = SpotifyCmd::Play { uri: "spotify:album:anderes".into(), track: 0, position_ms: 0, shuffle: false };
        for taste in [SpotifyCmd::Next, SpotifyCmd::Prev, SpotifyCmd::Pause, SpotifyCmd::Shuffle(true), SpotifyCmd::Track(6), SpotifyCmd::Lied(6, lied()), play] {
            let (mut s, _rx) = bewacht();
            assert!(s.wache.is_some());
            s.on_command(taste.clone());
            assert!(s.wache.is_none(), "{taste:?}");
        }
        let (mut s, _rx) = bewacht();
        s.vom_handy(Some("spotify:playlist:handy".into()));
        assert!(s.wache.is_none(), "am Handy");
        let (mut s, _rx) = bewacht();
        s.now.duration_ms = 60_000;
        s.position_anchor = (59_000, now_ms(), 1.0);
        s.on_message(&wechsel(4));
        assert!(s.sprung.is_none() && s.wache.is_none() && !s.stumm(), "zu Ende gehört");
    }

    /// Kommt die Verbindung lange nicht wieder, spielt nichts mehr von selbst los: Die Box sagt es
    #[test]
    fn wunsch_nach_dem_abriss_verfaellt() {
        for (her, spielt) in [(TIPP_MAX_MS - 1_000, true), (TIPP_MAX_MS, false)] {
            let (mut s, mut rx) = session();
            let out = s.befehl(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0, shuffle: false });
            s.getrennt(out);
            s.abriss = s.abriss.map(|t| t - her);
            while rx.try_recv().is_ok() {}
            let out = names(&s.verbunden(&mut VecDeque::new()));
            assert_eq!(out.iter().filter(|n| *n == "play").count(), usize::from(spielt), "{her}: {out:?}");
            let mut hinweis = false;
            while let Ok(e) = rx.try_recv() {
                hinweis |= matches!(e, EngineEvent::Now(_, n) if n.nicht_geschafft && n.status == Status::Paused);
            }
            assert_eq!(hinweis, !spielt, "{her}");
            assert!(!names(&s.verbunden(&mut VecDeque::new())).contains(&"play".into()) || spielt);
        }
        // Eine Pause, die nicht mehr hinausging, gilt auch nach langer Zeit
        let (mut s, _rx) = album(1);
        let out = s.befehl(SpotifyCmd::Pause);
        s.getrennt(out);
        s.abriss = s.abriss.map(|t| t - 2 * TIPP_MAX_MS);
        assert!(names(&s.verbunden(&mut VecDeque::new())).contains(&"pause".into()));
    }
}
