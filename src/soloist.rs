//! Spotify über Spotify Soloist, den offiziellen Connect-Player ohne Oberfläche.
//!
//! Die Box lädt Soloist selbst von Spotify (weitergeben dürfen wir es nicht), startet es mit dem
//! Schlüssel der Eltern und steuert es über seine WebSocket-Schnittstelle. Ein Build läuft 90 Tage;
//! danach beendet sich Soloist mit Code 10 und die Box holt einen neuen.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::process::{Child, Command};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_tungstenite::tungstenite::Message;

use crate::titel::Platz;
use crate::diagnose::{self, ereignis::{Ereignis as D, Haengt, SoloistStatus, SprungWeg, SprungWeite, StummWo}};
use crate::player::{EngineEvent, EngineKind, Events, NowPlaying, SpotifyCmd, SpotifyState, Status, now_ms};

/// Exit-Code von Soloist, wenn der Build abgelaufen ist
pub(crate) const EXIT_EXPIRED: i32 = 10;
/// Nach so vielen Tagen holt die Box beim Start einen frischen Build
const REFRESH_AFTER_DAYS: u64 = 30;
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
    tokio::spawn(supervise(settings, events, http, rx));
    SpotifyHandle { tx }
}

fn state(events: &Events, s: SpotifyState) {
    let _ = events.send(EngineEvent::Spotify(s));
}

fn error(events: &Events, text: impl Into<String>) {
    let _ = events.send(EngineEvent::Error(EngineKind::Spotify, text.into()));
}

/// Hält Soloist am Laufen: laden, starten, verbinden, bei Absturz neu
async fn supervise(settings: Settings, events: Events, http: reqwest::Client, mut rx: UnboundedReceiver<SpotifyCmd>) {
    let mut backoff = Duration::from_secs(2);
    let mut refreshed = false;
    let mut ohne_schluessel = false;
    // Nach einem Neustart: den Abspiel-Wunsch nachholen
    let mut nachholen: Option<(SpotifyCmd, std::time::Instant)> = None;
    let mut zuletzt_nachgeholt: Option<std::time::Instant> = None;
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
        let stale = !refreshed && settings.auto_update && older_than_days(&settings.binary, REFRESH_AFTER_DAYS);
        if settings.auto_update && (!settings.binary.exists() || stale) {
            refreshed = true;
            let geladen = download(&http, &settings.binary).await;
            diagnose::ereignis(D::SoloistLaden { ergebnis: laden_ergebnis(&geladen) });
            match geladen {
                Ok(()) => log::info!("Soloist geladen nach {}", settings.binary.display()),
                Err(e) if settings.binary.exists() => log::warn!("Soloist nicht erneuert ({e:#}), nehme den alten"),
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

        // Starten und verbinden
        let wunsch = nachholen.take().filter(|(_, at)| at.elapsed() < NACHHOLEN_MAX).map(|(c, _)| c);
        if wunsch.is_some() {
            zuletzt_nachgeholt = Some(std::time::Instant::now());
        }
        let start = std::time::Instant::now();
        let ergebnis = run_once(&settings, &key, &events, &mut rx, wunsch, &mut nachholen).await;
        if nachholen.is_some() && zuletzt_nachgeholt.is_some_and(|t| t.elapsed() < WEITER_ABSTAND) {
            // Es hing gleich wieder: nicht im Kreis neu starten, sondern sagen, dass es nicht geht
            nachholen = None;
            let _ = events.send(EngineEvent::Now(EngineKind::Spotify, NowPlaying::default()));
            error(&events, "Spotify hängt trotz Neustart");
        }
        if start.elapsed() >= LIEF_GUT {
            backoff = Duration::from_secs(2);
        }
        match ergebnis {
            Ok(Some(EXIT_EXPIRED)) => {
                diagnose::ereignis(D::SoloistAbgelaufen);
                log::warn!("Soloist-Build abgelaufen, hole einen neuen");
                let _ = std::fs::remove_file(&settings.binary);
                backoff = Duration::from_secs(2);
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
/// Jeder Befehl in der Zeit (z. B. Pause, weil jetzt Radio läuft) verwirft einen nachzuholenden Wunsch.
async fn wait_or_drain(rx: &mut UnboundedReceiver<SpotifyCmd>, events: &Events, wait: Duration, why: &str, nachholen: &mut Option<(SpotifyCmd, std::time::Instant)>) -> bool {
    let sleep = tokio::time::sleep(wait);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            _ = &mut sleep => return false,
            cmd = rx.recv() => {
                *nachholen = None;
                match cmd {
                    None => return true,
                    Some(SpotifyCmd::Play { .. }) => error(events, why),
                    Some(SpotifyCmd::Restart(_)) => return false,
                    Some(_) => {}
                }
            }
        }
    }
}

/// Wie das Laden von Soloist ausging (für die Diagnose)
fn laden_ergebnis(r: &anyhow::Result<()>) -> crate::diagnose::ereignis::Laden {
    use crate::diagnose::ereignis::Laden;
    match r {
        Ok(()) => Laden::Ok,
        Err(e) if e.downcast_ref::<reqwest::Error>().is_some() => Laden::Netz,
        Err(e) if e.to_string().contains("kein Soloist-Build") => Laden::Architektur,
        Err(e) if e.to_string().contains("tar") || e.to_string().contains("Archiv") => Laden::Archiv,
        Err(_) => Laden::Datei,
    }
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

fn older_than_days(path: &Path, days: u64) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age > Duration::from_secs(days * 86_400))
}

/// Lädt den passenden Build von Spotify und legt die Datei `soloist` nach `target`
async fn download(http: &reqwest::Client, target: &Path) -> anyhow::Result<()> {
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "arm" => "arm32",
        "x86_64" => "x86_64",
        other => anyhow::bail!("kein Soloist-Build für {other}"),
    };
    let url = format!("https://soloist-builds.spotifycdn.com/soloist_release_{arch}.tar.gz");
    let dir = target.parent().ok_or_else(|| anyhow::anyhow!("kein Ordner für Soloist"))?;
    let work = dir.join("laden");
    let _ = tokio::fs::remove_dir_all(&work).await;
    tokio::fs::create_dir_all(&work).await?;
    let res = http.get(&url).timeout(Duration::from_secs(300)).send().await?.error_for_status()?;
    let archive = work.join("soloist.tar.gz");
    in_datei(res, &archive).await?;
    let status = Command::new("tar").arg("-xzf").arg(&archive).arg("-C").arg(&work).status().await?;
    anyhow::ensure!(status.success(), "tar: {status}");
    let found = find_file(&work, "soloist").ok_or_else(|| anyhow::anyhow!("im Archiv ist keine Datei soloist"))?;
    let tmp = target.with_extension("neu");
    tokio::fs::copy(&found, &tmp).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).await?;
    }
    tokio::fs::rename(&tmp, target).await?;
    let _ = tokio::fs::remove_dir_all(&work).await;
    Ok(())
}

/// Antwort Stück für Stück auf die Karte schreiben, statt das ganze Archiv im Speicher zu halten
async fn in_datei(mut res: reqwest::Response, ziel: &Path) -> anyhow::Result<()> {
    use tokio::io::AsyncWriteExt;
    let gross = res.content_length();
    let mut datei = tokio::fs::File::create(ziel).await?;
    let mut da = 0u64;
    while let Some(stueck) = res.chunk().await? {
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

/// Startet Soloist einmal und steuert es, bis es endet. Ergebnis: sein Exit-Code
async fn run_once(
    settings: &Settings,
    key: &str,
    events: &Events,
    rx: &mut UnboundedReceiver<SpotifyCmd>,
    wunsch: Option<SpotifyCmd>,
    nachholen: &mut Option<(SpotifyCmd, std::time::Instant)>,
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
    forward_output(&mut child);

    // Auf die Adresse der Schnittstelle warten
    let mut url = None;
    for _ in 0..100 {
        if let Some(status) = child.try_wait()? {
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
        anyhow::bail!("Soloist meldet keine WebSocket-Adresse");
    };
    diagnose::ereignis(D::SoloistWsAdresse { ms: start.elapsed().as_millis() as u64 });
    log::info!("Soloist läuft, verbinde mit {url}");

    let mut session = Session::new(events.clone());
    session.nachholen = wunsch;
    loop {
        let (ws, _) = match tokio_tungstenite::connect_async(url.as_str()).await {
            Ok(ok) => ok,
            Err(e) => {
                log::warn!("Soloist-Verbindung: {e}");
                tokio::select! {
                    status = child.wait() => {
                        let code = beendet(status?, start);
                        session.nach_absturz(code, nachholen);
                        return Ok(code);
                    }
                    _ = tokio::time::sleep(Duration::from_secs(1)) => continue,
                }
            }
        };
        diagnose::ereignis(D::SoloistWsVerbunden);
        let (mut sink, mut stream) = ws.split();
        loop {
            tokio::select! {
                status = child.wait() => {
                    state(events, SpotifyState::Starting);
                    let code = beendet(status?, start);
                    session.nach_absturz(code, nachholen);
                    return Ok(code);
                }
                msg = stream.next() => match msg {
                    Some(Ok(Message::Text(text))) => {
                        for out in session.on_message(text.as_str()) {
                            sink.send(Message::text(out.to_string())).await?;
                        }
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
                cmd = rx.recv() => match cmd {
                    None => { let _ = child.kill().await; return Ok(Some(0)); }
                    Some(SpotifyCmd::Restart(grund)) => {
                        log::info!("Soloist startet neu ({grund:?})");
                        diagnose::ereignis(D::SoloistNeustart { grund });
                        let _ = child.kill().await;
                        state(events, SpotifyState::Starting);
                        return Ok(Some(EXIT_GEWOLLT));
                    }
                    Some(cmd) => {
                        if matches!(cmd, SpotifyCmd::Play { .. } | SpotifyCmd::Resume) {
                            crate::system::TON.warten().await;
                        }
                        for out in session.befehl(cmd) {
                            sink.send(Message::text(out.to_string())).await?;
                        }
                    }
                },
                _ = tokio::time::sleep(Duration::from_secs(1)), if session.needs_tick() => {
                    for out in session.on_tick() {
                        sink.send(Message::text(out.to_string())).await?;
                    }
                    if std::mem::take(&mut session.ping) {
                        sink.send(Message::Ping(Default::default())).await?;
                    }
                    // Mitten im Lied stehen geblieben: ohne Internet hilft kein Neustart, dann nur abwarten
                    if let Some(stufe) = session.steht_faellig.take() {
                        if !spotify_erreichbar().await {
                            session.steht = None;
                        } else if stufe == 0 {
                            log::warn!("Spotify: ein Titel steht mitten im Lied, lade ihn neu");
                            for out in session.neu_laden() {
                                sink.send(Message::text(out.to_string())).await?;
                            }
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
                        *nachholen = Some((cmd, std::time::Instant::now()));
                        let _ = child.kill().await;
                        state(events, SpotifyState::Starting);
                        return Ok(Some(EXIT_GEWOLLT));
                    }
                }
            }
        }
        session.getrennt();
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Ist Spotify im Internet erreichbar? (sonst liegt es nicht an Soloist)
async fn spotify_erreichbar() -> bool {
    let verbinden = tokio::net::TcpStream::connect(("api.spotify.com", 443));
    matches!(tokio::time::timeout(Duration::from_secs(4), verbinden).await, Ok(Ok(_)))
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
    /// Nach der Warteschlange ist gefragt; ihre Antwort entscheidet
    gefragt: bool,
    /// Seit dem letzten Titelwechsel so oft gefragt
    fragen: u64,
    /// So viele Schritte sind abgeschickt, und ihr Titelwechsel ist noch nicht gemeldet
    offen: u32,
    /// So nah am Ziel war Soloist laut Warteschlange schon, und seit wann ist er nicht näher gekommen
    naechst: u32,
    naeher_seit: u64,
    /// So oft schon nachgebessert
    versuche: u8,
    /// Soloist hat die Playlist dafür gerade neu geladen: Steht das Lied nicht darin, gibt es dort keins mehr
    neu_geladen: bool,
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

/// So lange nach dem Sprung fragt die Box nach, ob er angekommen ist; ohne Antwort startet sie das Album neu
const SPRUNG_FRAGEN_MS: u64 = 3_000;
/// Geht so lange nichts voran, sind die abgeschickten Schritte wohl verloren. Vorher schickt die Box keine neuen: Stockt Soloist
/// nur, zählten sie doppelt (Lied 115 statt 78, im Test bei 4 s Stillstand)
const SPRUNG_MAX_MS: u64 = 12_000;
/// Beantwortet er so lange auch keine Frage, hängt er: Dann beginnt die Playlist neu, und am Ziel sieht die Box nach
const SPRUNG_SCHWEIGT_MS: u64 = 6_000;
/// So lange darf ein Tipp höchstens dauern, mit allen Nachbesserungen und dem Neubeginn. Knapp über dem langsamsten richtigen
/// Sprung im Test (142 Lieder, fünfmal langsamer als gemessen, dazu 15 s Stillstand: 123 s)
pub(crate) const TIPP_MAX_MS: u64 = 150_000;
/// So oft bessert die Box nach, danach beginnt die Playlist neu
const SPRUNG_VERSUCHE: u8 = 3;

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
    /// Bei Zufall noch einmal getippt, während die Box zum vorigen Titel springt: Dorthin geht es gleich danach
    tipp: Option<(u32, String)>,
    now: NowPlaying,
    position_anchor: (u64, u64, f64),
    resume: Option<PendingResume>,
    sprung: Option<Sprung>,
    /// Dann hat das Kind ein Lied angetippt (None: Weiterhören und anderes)
    tipp_seit: Option<u64>,
    /// Der Start, der gerade beginnt, ist ein neuer Versuch nach einem Sprung
    nachsehen: bool,
    /// Dieses Lied hat das Kind angetippt (für den Start oder Sprung, der gerade beginnt)
    gesucht: Option<Platz>,
    /// Kennung des laufenden Lieds (leer: Soloist nennt keine)
    kennung: String,
    /// Das Bild, das beim Vorspulen stehen bleibt
    bild: String,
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
    /// Mit „Pause“ zurückgenommener Start (und ob danach wieder gemischt wird): „Weiter“ beginnt ihn von vorn
    zurueckgenommen: Option<(SpotifyCmd, bool)>,
    /// Auf dieses „play“ (ms) hatte Soloist noch nicht geantwortet: Kommt es doch noch an, hält ihn die Box wieder an
    spaeter_start: Option<u64>,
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
/// der Box, Runde 1 am 23.12.2026: `titel_reihenfolge`). Übernommen wird deshalb nur eine längere Liste (der Rest
/// kam dazu) oder eine, die nur leere Namen füllt. Bei Zufall zählt, was Spotify als Nächstes spielt.
fn liste_uebernehmen(alt: &[String], neu: Vec<String>, zufall: bool) -> Option<Vec<String>> {
    if zufall || alt.is_empty() || neu.len() > alt.len() {
        return (alt != neu.as_slice()).then_some(neu);
    }
    if neu.len() < alt.len() {
        return None;
    }
    let nur_fuellen = alt.iter().zip(&neu).all(|(a, n)| a == n || a.is_empty());
    (nur_fuellen && alt != neu.as_slice()).then_some(neu)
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
    /// Die Nummer sprang, ohne dass die Box es verlangt hat (am Handy)
    fremder_sprung: bool,
}

impl Ganz {
    /// Der Reihe nach gehört: Dann ist „zuletzt gespielt“ der Anfang der Liste
    fn der_reihe_nach(&self) -> bool {
        !self.gesprungen && !self.fremder_sprung
    }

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

/// Hat sich die Playlist beim Hören geändert? `alt`: bisher bekannt, `davor`, `hier` und `danach`: was Soloist jetzt nennt. Ergebnis:
/// die neue Liste; ein Platz ohne sicheren Namen ist leer. None: nichts geändert, oder es ist nicht zu erkennen (nach Sprüngen
/// steht „zuletzt gespielt“ vielleicht nur in der Reihenfolge des Hörens)
fn geaendert(alt: &[Platz], davor: &[Platz], hier: &Platz, danach: &[Platz], der_reihe_nach: bool) -> Option<(Vec<Platz>, Option<isize>)> {
    let anders = |a: &Platz, b: &Platz| !a.name.is_empty() && !b.name.is_empty() && !a.gleich(b);
    let done = davor.len();
    if alt.len() <= done {
        return None;
    }
    // Ab dem laufenden Lied ist die Reihenfolge sicher: Um so viele Plätze ist sie verrutscht
    let ab_hier: Vec<Platz> = std::iter::once(hier).chain(danach).cloned().collect();
    let kopf = |davor: Vec<Platz>| [davor, ab_hier.clone()].concat();
    let versatz = crate::titel::einpflegen(&mut alt.to_vec(), &kopf(vec![Platz::default(); done]));
    let alle = kopf(davor.to_vec());
    let bekannt = !alt.iter().any(|a| a.name.is_empty());
    let neues = bekannt && alle.iter().any(|d| !d.name.is_empty() && !alt.iter().any(|a| a.gleich(d)));
    // (so weit reichten die alten Plätze, die Soloist jetzt nennt: Steht dort ein Lied öfter als bei ihm, ist es weg)
    let oft = |l: &[Platz], p: &Platz| l.iter().filter(|a| a.gleich(p)).count();
    let reichte = versatz.filter(|d| *d > 0).and_then(|d| alt.get(..alle.len() + d as usize)).unwrap_or_default();
    let fehlt = !alle.iter().any(|p| p.name.is_empty()) && reichte.iter().any(|p| !p.name.is_empty() && oft(reichte, p) > oft(&alle, p));
    let widerspruch = versatz != Some(0) || davor.iter().zip(alt).any(|(d, a)| anders(d, a));
    // (dieselben Lieder, nur anders gereiht: Nach einem Sprung ist das vielleicht bloß die Reihenfolge des Hörens)
    if !widerspruch || !(der_reihe_nach || neues || fehlt) {
        return None;
    }
    let sicher = |n: usize, d: &Platz| {
        let dort = |v: isize| n.checked_add_signed(v).and_then(|n| alt.get(n)).is_some_and(|a| a.gleich(d));
        der_reihe_nach || dort(0) || versatz.is_some_and(dort) || neues && !alt.iter().any(|a| a.gleich(d))
    };
    let vorn = davor.iter().enumerate().map(|(n, d)| if sicher(n, d) { d.clone() } else { Platz::default() }).collect();
    let mut liste = alt.to_vec();
    crate::titel::einpflegen(&mut liste, &kopf(vorn));
    Some((liste, versatz))
}

/// Jeder Titel hat einen Namen und kommt nur einmal vor
fn eindeutig(liste: &[String]) -> bool {
    let namen: std::collections::HashSet<_> = liste.iter().filter(|t| !t.is_empty()).collect();
    namen.len() == liste.len()
}

/// Der eigene Regler von Soloist, wie zuletzt gemeldet (255: noch nie; nur fürs Protokoll)
pub static REGLER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(255);

impl Session {
    fn new(events: Events) -> Session {
        Session {
            events,
            logged_in: false,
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
            bild: String::new(),
            kennung: String::new(),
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
            zurueckgenommen: None,
            spaeter_start: None,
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
    fn getrennt(&mut self) {
        self.laut_fragen = Some(now_ms());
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

    /// Von Titel `von` zu Titel `nach`, ohne auf die Titel dazwischen zu warten
    fn schritte(&self, von: u32, nach: u32) -> Vec<Value> {
        let mut out = Vec::new();
        if nach < von {
            // (mitten im Titel führte „zurück“ zuerst nur an seinen Anfang)
            out.push(cmd_with("seek", "position_ms", json!(0)));
        }
        out.extend((0..von.abs_diff(nach)).map(|_| cmd(if nach > von { "skip_next" } else { "skip_prev" })));
        if self.now.status == Status::Paused {
            out.push(cmd("play"));
        }
        out
    }

    /// Der Sprung klappt nicht: das Album neu starten und Titel für Titel vorspulen
    fn sprung_aufgeben(&mut self) -> Vec<Value> {
        let Some(s) = &self.sprung else { return vec![] };
        let (track, laut) = (s.ziel, s.restore_volume);
        let Some(uri) = self.context_uri.clone().filter(|_| !self.shuffle && self.logged_in) else {
            // (die gemischte Reihenfolge gibt es nach einem Neustart nicht mehr, und ohne Anmeldung startet nichts: weiter, wo es
            // gerade ist, aber nicht länger stumm)
            log::warn!("Spotify: Sprung zum Titel kam nicht an");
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

    /// Bei Zufall einen Titel gewählt, den Soloist noch nicht eingereiht hatte: Er läuft jetzt, ab hier wieder gemischt
    fn mischen_nachholen(&mut self) -> Vec<Value> {
        if !self.danach_mischen || self.resume.is_some() || self.warte.is_some() || self.now.status != Status::Playing {
            return vec![];
        }
        self.on_command(SpotifyCmd::Shuffle(true))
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
            out.extend(self.on_command(SpotifyCmd::Shuffle(self.shuffle)));
            self.danach_mischen = danach_mischen;
            return (out, false);
        }
        let out = self.on_command(a);
        self.danach_mischen = danach_mischen;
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
        let mut out = Vec::new();
        let anderes = uri.is_some() && uri != self.context_uri;
        if self.stumm() {
            let laut = self.eigentliche_lautstaerke();
            (self.resume, self.sprung, self.anfang) = (None, None, None);
            out.push(self.laut(laut));
        }
        (self.anfang, self.tipp, self.danach_mischen, self.pause, self.kontext_eigen) = (None, None, false, Pause::Nein, None);
        self.eigen_offen = false;
        (self.zurueckgenommen, self.messung) = (None, None);
        self.now.mischt_vielleicht = false;
        self.now.fremd = Some(uri.clone().or(self.context_uri.clone()).unwrap_or_default());
        if anderes || self.context_uri.is_none() {
            self.context_uri = uri;
            self.shuffle = self.mischt.unwrap_or(false);
            self.now.zufall = Some(self.shuffle);
            (self.now.tracks_ganz, self.now.track_index, self.ganz) = (false, None, Ganz::default());
            self.now.tracks.clear();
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
        // (einmal: Danach ist es wirklich jemand am Handy)
        if self.spaeter_start.take().is_some_and(|t| now_ms().saturating_sub(t) < SPAETER_START_MS) {
            log::info!("Spotify: ein zurückgenommener Start kam doch noch an, wieder angehalten");
            (self.now.status, self.pause) = (Status::Paused, Pause::Gesendet);
            return vec![cmd("pause")];
        }
        if self.now.fremd.is_none() && (self.context_uri.is_none() || self.pause == Pause::Steht) && self.warte.is_none() {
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
        self.shuffle = mischt;
        self.ganz.gesprungen = true;
        self.now.tracks_ganz = false;
        self.now.tracks.clear();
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
        let Some((n, name)) = self.tipp.take() else { return vec![] };
        // (die Liste kann sich verschoben haben; Titel, deren Namen noch fehlen, findet nur die Nummer)
        let da = &self.now.tracks;
        let hier = name.is_empty() || da.get(n as usize) == Some(&name);
        let n = if hier { n } else { da.iter().position(|t| *t == name).map_or(n, |i| i as u32) };
        self.on_command(SpotifyCmd::Track(n))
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
        // (keine Antwort auf die Fragen: Da geht nichts mehr)
        if s.gefragt && her >= SPRUNG_FRAGEN_MS * (s.fragen - 1) + SPRUNG_SCHWEIGT_MS {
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

    /// Die Warteschlange sagt, bei welchem Titel Soloist ist. `nachzuegler`: Gemeldet ist noch ein Lied von unterwegs. `ende`: Es
    /// kommt keins mehr
    fn sprung_pruefen(&mut self, bei: u32, nachzuegler: bool, ende: bool) -> Vec<Value> {
        let Some(s) = self.sprung.as_mut() else { return vec![] };
        // (die Nummer stimmt auch dann, wenn am Handy umgestellt wurde und ein anderes Lied läuft: Der Name entscheidet)
        let laeuft = Platz { name: self.now.title.clone(), kennung: self.kennung.clone() };
        let falsch = s.lied.as_ref().is_some_and(|l| !laeuft.name.is_empty() && !l.gleich(&laeuft));
        // (auch ohne den Namen des Ziels: Erst wenn die Titelwechsel von unterwegs durch sind, ist er da. Sonst liefen sie
        // sichtbar durch die Anzeige)
        let da = bei == s.ziel && !falsch && !(nachzuegler && s.lied.is_none());
        // (nachgebessert: Liefen die alten Schritte doch noch weiter, wäre das hier nur ein Titel von unterwegs)
        if da && (s.versuche == 0 && !s.neu_geladen) || bei == s.ziel && !falsch && s.gefragt {
            let laut = s.restore_volume;
            self.sprung = None;
            // (danach kommt vielleicht nichts mehr, und die Box zeigte weiter „lädt“)
            self.emit();
            return vec![self.laut(laut)];
        }
        // (Soloist meldet Titel um Titel, kommt dem Ziel aber nicht näher: Das ist kein Vorankommen, sonst lüde die Box ohne Ende.
        // Ist er laut Warteschlange da, fehlen nur noch die Titelwechsel)
        let weit = bei.abs_diff(s.ziel);
        if weit < s.naechst || weit == 0 && s.offen > 0 {
            (s.naechst, s.naeher_seit) = (weit, now_ms());
        }
        let kreist = now_ms().saturating_sub(s.naeher_seit) >= SPRUNG_MAX_MS;
        if !std::mem::take(&mut s.gefragt) && !kreist {
            return vec![];
        }
        let still = kreist || now_ms().saturating_sub(s.seit) >= SPRUNG_MAX_MS;
        // (am Ziel oder am Ende der Liste sind sie durch, auch wenn Soloist nicht jeden Titelwechsel gemeldet hat)
        if s.offen > 0 && bei != s.ziel && !still && !(ende && s.ziel > bei) {
            // (die alten Schritte sind noch nicht durch: nur weiter fragen)
            return vec![];
        }
        let passt = |n: &u32| s.lied.as_ref().is_some_and(|l| self.now.platz(*n as usize).gleich(l));
        let dort = (0..self.now.tracks.len() as u32).filter(|n| *n != bei).filter(passt).min_by_key(|n| n.abs_diff(s.ziel));
        let am_ende = ende && s.ziel > bei;
        let ziel = if falsch && (bei == s.ziel || am_ende) { dort } else { (!am_ende).then_some(s.ziel) };
        if let Some(ziel) = ziel.filter(|_| s.versuche < SPRUNG_VERSUCHE) {
            log::info!("Spotify: Sprung zum Titel, {}. Nachbessern", s.versuche + 1);
            (s.ziel, s.versuche, s.seit, s.fragen, s.offen) = (ziel, s.versuche + 1, now_ms(), 0, s.offen + bei.abs_diff(ziel));
            (s.naechst, s.naeher_seit) = (u32::MAX, now_ms());
            return self.schritte(bei, ziel);
        }
        if !s.neu_geladen {
            return self.sprung_aufgeben();
        }
        if falsch {
            return self.lied_fehlt();
        }
        // (auch frisch geladen nicht hinzubekommen)
        self.nicht_geschafft()
    }

    /// Das angetippte Lied kommt nicht: anhalten und es sagen, statt ein anderes zu spielen oder weiter stumm zu laden
    fn nicht_geschafft(&mut self) -> Vec<Value> {
        log::warn!("Spotify: das gewählte Lied kommt nicht, angehalten");
        let laut = self.eigentliche_lautstaerke();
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
        log::warn!("Spotify: das gewählte Lied steht nicht mehr in der Playlist");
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
        Some(SpotifyCmd::Play { uri: self.context_uri.clone()?, track: r.ziel, position_ms: r.position_ms, shuffle: self.shuffle })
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
            return Some(SpotifyCmd::Play { uri, track: s.ziel, position_ms: 0, shuffle: false });
        }
        let (track, position_ms) = match &self.resume {
            Some(r) => (self.now.track_index.unwrap_or(0) + r.skips_left, r.position_ms),
            // (bei Zufall stimmt die Nummer nach dem Neustart nicht mehr)
            None if self.shuffle => (0, 0),
            None => (self.now.track_index.unwrap_or(0), self.stelle()),
        };
        Some(SpotifyCmd::Play { uri, track, position_ms, shuffle: self.shuffle })
    }

    fn neu_laden(&mut self) -> Vec<Value> {
        self.weiter().map(|c| self.on_command(c)).unwrap_or_default()
    }

    /// Soloist ist von selbst ausgegangen, während er spielte: nach dem Neustart weiterspielen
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
        let track = self.now.track_index.unwrap_or(0);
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

    fn needs_tick(&self) -> bool {
        self.logged_in || self.stumm() || self.warte.is_some() || self.haenger.as_ref().is_some_and(|h| !h.gefragt)
    }

    /// Soloist hat geantwortet: nicht mehr warten
    fn antwort(&mut self) {
        if self.warte.take().is_some() {
            diagnose::signal(crate::diagnose::regeln::Signal::SpotifyAntwort);
        }
    }

    /// Ein Befehl von außen (die eigenen Neustarts und Nachbesserungen gehen gleich an `on_command`)
    fn befehl(&mut self, command: SpotifyCmd) -> Vec<Value> {
        match &command {
            SpotifyCmd::Track(_) | SpotifyCmd::Lied(..) | SpotifyCmd::AlbumTitel(_) => self.tipp_seit = Some(now_ms()),
            SpotifyCmd::Play { uri, position_ms, .. } => self.tipp_seit = self.ist_tipp(uri, *position_ms).then(now_ms),
            _ => {}
        }
        self.messen(&command);
        self.on_command(command)
    }

    /// Läuft die Liste schon und es geht nicht an eine Stelle im Lied, war es ein Tipp nach dem Umsortieren
    fn ist_tipp(&self, uri: &str, position_ms: u64) -> bool {
        position_ms == 0 && self.spielt() && self.context_uri.as_deref().is_some_and(|x| gleiche_adresse(x, uri))
    }

    fn messen(&mut self, command: &SpotifyCmd) {
        let sprung = match command {
            SpotifyCmd::Play { uri, track, position_ms, .. } => {
                let tipp = self.ist_tipp(uri, *position_ms);
                Some((if tipp { SprungWeg::Tipp } else { SprungWeg::Weiterhoeren }, *track))
            }
            SpotifyCmd::Track(n) | SpotifyCmd::Lied(n, _) => Some((SprungWeg::Tipp, self.now.track_index.unwrap_or(0).abs_diff(*n))),
            SpotifyCmd::AlbumTitel(n) => Some((SprungWeg::Tipp, *n)),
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

    fn on_command(&mut self, command: SpotifyCmd) -> Vec<Value> {
        if !self.logged_in {
            if let SpotifyCmd::Play { .. } = command {
                let _ = self.events.send(EngineEvent::Spotify(SpotifyState::NotPaired));
                error(&self.events, "Spotify ist mit keinem Konto verbunden");
            }
            if let SpotifyCmd::Pause = command {
                self.nachholen = None;
            }
            return vec![];
        }
        if matches!(command, SpotifyCmd::Play { .. } | SpotifyCmd::Pause | SpotifyCmd::Next | SpotifyCmd::Prev | SpotifyCmd::Track(_) | SpotifyCmd::Lied(..) | SpotifyCmd::AlbumTitel(_) | SpotifyCmd::Shuffle(_)) {
            self.tipp = None;
        }
        match command {
            SpotifyCmd::Pause => self.pause = if self.spielt() { Pause::Gesendet } else { Pause::Steht },
            SpotifyCmd::Play { .. } | SpotifyCmd::Resume | SpotifyCmd::Track(_) | SpotifyCmd::Lied(..) | SpotifyCmd::AlbumTitel(_) | SpotifyCmd::Next | SpotifyCmd::Prev => self.pause = Pause::Nein,
            _ => {}
        }
        let zurueck = match command {
            SpotifyCmd::Play { .. } | SpotifyCmd::Resume | SpotifyCmd::Track(_) | SpotifyCmd::Lied(..) | SpotifyCmd::AlbumTitel(_) | SpotifyCmd::Next | SpotifyCmd::Prev => {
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
                self.warte = Some((now_ms(), SpotifyCmd::Play { uri: uri.clone(), track, position_ms, shuffle }, 0));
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
                self.ganz = Ganz::default();
                self.bild.clear();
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
            SpotifyCmd::Next => vec![cmd("skip_next")],
            SpotifyCmd::Prev => {
                self.ganz.gesprungen = true;
                vec![cmd("skip_prev")]
            }
            SpotifyCmd::Seek(ms) => {
                if let Some((SpotifyCmd::Play { position_ms, .. }, _)) = &mut self.zurueckgenommen {
                    *position_ms = ms;
                    self.emit();
                    return vec![];
                }
                self.now.position_ms = ms;
                self.position_anchor = (ms, now_ms(), self.position_anchor.2);
                self.emit();
                vec![cmd_with("seek", "position_ms", json!(ms))]
            }
            SpotifyCmd::AlbumTitel(n) => {
                let Some(uri) = self.context_uri.clone() else { return vec![] };
                let mischen = self.shuffle || self.danach_mischen;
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
                let out = match (hier || self.shuffle, dort, self.context_uri.clone()) {
                    (false, Some(dort), _) => self.on_command(SpotifyCmd::Track(dort)),
                    // (Soloist kennt es nicht: Er soll die Playlist neu laden)
                    (false, None, Some(uri)) => self.on_command(SpotifyCmd::Play { uri, track: n, position_ms: 0, shuffle: false }),
                    _ => self.on_command(SpotifyCmd::Track(n)),
                };
                self.gesucht = None;
                out
            }
            SpotifyCmd::Track(n) => {
                let Some(uri) = self.context_uri.clone() else { return vec![] };
                // (der Start war zurückgenommen: Soloist hat die Liste vielleicht gar nicht)
                if zurueck.is_some() && !self.shuffle {
                    return self.on_command(SpotifyCmd::Play { uri, track: n, position_ms: 0, shuffle: false });
                }
                // Das Album läuft schon: von hier aus springen. Die Nummer zählt in der gezeigten Reihenfolge, das
                // stimmt auch bei Zufall
                if let Some(bei) = self.now.track_index.filter(|_| !self.stumm() && self.warte.is_none() && self.now.status != Status::Idle) {
                    let mut out = Vec::new();
                    if bei == n {
                        out.push(cmd_with("seek", "position_ms", json!(0)));
                        if self.now.status == Status::Paused {
                            out.push(cmd("play"));
                        }
                        return out;
                    }
                    let restore_volume = self.eigentliche_lautstaerke();
                    self.duck_from = None;
                    self.ganz.gesprungen = true;
                    let lied = self.gesucht.take().or_else(|| Some(self.now.platz(n as usize)).filter(|p| !p.name.is_empty()));
                    self.bild.clone_from(&self.now.cover);
                    self.sprung = Some(Sprung { ziel: n, lied, restore_volume, seit: now_ms(), gefragt: false, fragen: 0, offen: bei.abs_diff(n), naechst: u32::MAX, naeher_seit: now_ms(), versuche: 0, neu_geladen: false });
                    self.emit();
                    out.push(self.laut(0));
                    out.extend(self.schritte(bei, n));
                    return out;
                }
                // Noch unterwegs zum vorigen Tipp: Die Schritte dorthin sind abgeschickt, von dort aus geht es weiter. (Finge das
                // Album neu an, zählten die restlichen Titelwechsel des alten Sprungs mit, und es käme ein falsches Lied)
                if !self.shuffle && let Some(s) = self.sprung.as_mut().filter(|s| s.versuche == 0) {
                    let von = std::mem::replace(&mut s.ziel, n);
                    (s.lied, s.seit, s.gefragt) = (self.gesucht.take().or_else(|| Some(self.now.platz(n as usize)).filter(|p| !p.name.is_empty())), now_ms(), false);
                    (s.neu_geladen, s.fragen) = (false, 0);
                    s.offen += von.abs_diff(n);
                    (s.naechst, s.naeher_seit) = (u32::MAX, now_ms());
                    self.emit();
                    return if von == n { vec![] } else { self.schritte(von, n) };
                }
                // (Zufall: ein neues Abspielen finge in Album-Reihenfolge an)
                if self.shuffle {
                    self.tipp = self.now.tracks.get(n as usize).map(|t| (n, t.clone()));
                    return vec![];
                }
                // Sonst wie Weiterhören: vom Anfang des Albums n Titel weiter, leise bis dahin
                self.on_command(SpotifyCmd::Play { uri, track: n, position_ms: 0, shuffle: false })
            }
            SpotifyCmd::Shuffle(on) => {
                self.zufall_seit = now_ms();
                self.shuffle = on;
                self.ganz.gesprungen = true;
                self.now.tracks_ganz = false;
                self.danach_mischen = false;
                if !on {
                    // (sonst bliebe die gemischte Reihenfolge stehen)
                    self.now.tracks.clear();
                }
                // (danach stehen die Titel in anderer Reihenfolge an)
                self.queue_requested = true;
                vec![cmd_with("set_shuffle", "enabled", json!(on)), cmd_with("get_queue", "limit", json!(0))]
            }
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
            Some(r) if now_ms().saturating_sub(r.started_ms) > 15_000 && (r.lied.is_some() || r.nachsehen) => {
                diagnose::ereignis(D::SoloistWeiterhoerenHing);
                return self.nicht_geschafft();
            }
            Some(r) if now_ms().saturating_sub(r.started_ms) > 15_000 => {
                log::warn!("Weiterhören bei Spotify hing, spiele ab der aktuellen Stelle");
                diagnose::ereignis(D::SoloistWeiterhoerenHing);
                let restore = r.restore_volume;
                self.resume = None;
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
        out.extend(self.weiter_tick());
        out.extend(self.sprung_tick());
        out.extend(self.null_tick());
        out.extend(self.liste_tick());
        // Selbstheilung: „play“ ohne Antwort → einmal wiederholen, dann Soloist neu starten
        if let Some((seit, befehl, versuch)) = self.warte.take() {
            if now_ms().saturating_sub(seit) < ANTWORT_MAX_MS {
                self.warte = Some((seit, befehl, versuch));
            } else if versuch == 0 {
                log::warn!("Spotify antwortet nicht auf „play“, versuche es noch einmal");
                diagnose::ereignis(D::SoloistKeineAntwort { versuch: 1 });
                if let SpotifyCmd::Play { uri, .. } = &befehl {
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
                let s = if self.logged_in { SpotifyState::Ready } else { SpotifyState::NotPaired };
                let _ = self.events.send(EngineEvent::Spotify(s));
                if self.logged_in {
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
                if let Some(item) = v.get("item").filter(|i| !i.is_null()) {
                    self.set_item(item);
                }
                // (es geht voran: Ein weiter Sprung dauert auf der Box länger als `SPRUNG_MAX_MS`, das zählt erst ab dem letzten Titel.
                // Nur so oft, wie Schritte offen sind: Sonst lüde die Box ohne Ende, wenn Soloist immer neue Titel meldet)
                if let Some(s) = self.sprung.as_mut().filter(|s| s.offen > 0) {
                    (s.seit, s.gefragt, s.fragen, s.offen) = (now_ms(), false, 0, s.offen - 1);
                }
                self.now.position_ms = 0;
                self.position_anchor = (0, now_ms(), self.position_anchor.2);
                out.extend(self.advance_resume());
                out.extend(self.mischen_fragen());
                out.push(cmd_with("get_queue", "limit", json!(0)));
                self.queue_requested = true;
                self.emit();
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
                // Die Nummer des Titels: wie viele Titel aus dem Album schon vorbei sind.
                // Ungefragt geschickte Listen sind auf 10 gekürzt; dann zählt sie nur, wenn sie kürzer ist.
                let mut requested = std::mem::take(&mut self.queue_requested);
                // (gerade etwas Neues gestartet, und noch kein Titel davon da: Das ist die Liste von vorher)
                if self.warte.is_some() && self.now.title.is_empty() {
                    return out;
                }
                let previous = v["previous"].as_array().map(Vec::as_slice).unwrap_or_default();
                let upcoming = v["upcoming"].as_array().map(Vec::as_slice).unwrap_or_default();
                let from_context = |e: &&Value| e["source"].as_str() == Some("context");
                let name = |e: &Value| {
                    let item = &e["item"];
                    item["decorations"]["identity"]["name"].as_str().or(item["name"].as_str()).unwrap_or("").to_string()
                };
                // („previous“ beginnt mit dem zuletzt gespielten Titel)
                let davor: Vec<String> = previous.iter().rev().filter(from_context).map(name).collect();
                let danach: Vec<String> = upcoming.iter().filter(from_context).map(name).collect();
                let kennungen = |l: &mut dyn Iterator<Item = &Value>| -> Vec<String> { l.filter(from_context).map(|e| crate::titel::kennung(&e["item"])).collect() };
                let (mut kennungen, danach_kennungen) = (kennungen(&mut previous.iter().rev()), kennungen(&mut upcoming.iter()));
                let done = davor.len();
                // Ungefragt und gekürzt, während die erfragte noch unterwegs ist: Sie beginnt mitten in der Liste. Ihre Namen und
                // ihre Nummer gälten sonst für die ersten Plätze
                let gekuerzt = done == UNGEFRAGT_HOECHSTENS
                    && previous.len() == done
                    && upcoming.len() <= UNGEFRAGT_HOECHSTENS
                    && !self.shuffle
                    && self.sprung.as_ref().is_none_or(|s| s.ziel as usize != done)
                    && self.now.tracks.first().is_some_and(|t| !t.is_empty() && *t != davor[0]);
                if gekuerzt {
                    self.queue_requested = std::mem::take(&mut requested);
                }
                let trusted = !gekuerzt && (requested || previous.len() < 10 || done > self.now.track_index.unwrap_or(0) as usize);
                // Der Titelwechsel kommt erst noch (dann ist das laufende Lied hier schon eines der vorigen), oder diese Liste ist von
                // davor: Was gerade läuft, gehört nicht auf diesen Platz
                let titel = &self.now.title;
                let nachzuegler = !titel.is_empty() && davor.contains(titel);
                let passt = !nachzuegler && (titel.is_empty() || danach.first() != Some(titel));
                let mut changed = false;
                if trusted && self.sprung.is_none() && self.resume.is_none() {
                    self.ganz.fremder_sprung |= self.now.track_index.is_some_and(|n| done.abs_diff(n as usize) > 1);
                }
                if trusted && self.now.track_index != Some(done as u32) {
                    self.now.track_index = Some(done as u32);
                    changed = true;
                }
                // Die Titelliste: nur aus einer ganzen Liste (erfragt, oder beide Teile kürzer als 10)
                // (beim Vorspulen nicht aus Zwischenständen: erst am Ziel, oder wenn die Box ausdrücklich nachgesehen hat)
                let unterwegs = self.sprung.as_ref().is_some_and(|s| done != s.ziel as usize && !s.gefragt) || self.resume.as_ref().is_some_and(|r| r.nachsehen);
                if !unterwegs && (requested || (previous.len() < 10 && upcoming.len() < 10)) {
                    let hier = if passt || self.shuffle { Platz { name: self.now.title.clone(), kennung: self.kennung.clone() } } else { self.now.platz(done) };
                    // (zehn davor: vielleicht eine gekürzte, die mitten in der Liste beginnt)
                    let vielleicht_gekuerzt = previous.len() == UNGEFRAGT_HOECHSTENS && upcoming.len() <= UNGEFRAGT_HOECHSTENS;
                    let neu = if self.shuffle || self.now.tracks.is_empty() || vielleicht_gekuerzt {
                        None
                    } else {
                        let (davor, danach) = (Platz::liste(&davor, &kennungen), Platz::liste(&danach, &danach_kennungen));
                        geaendert(&self.now.plaetze(), &davor, &hier, &danach, self.ganz.der_reihe_nach())
                    };
                    let anzahl = done + 1 + danach.len();
                    let mut tracks = davor;
                    if !self.shuffle {
                        // („zuletzt gespielt“ steht nach Sprüngen in der Reihenfolge des Hörens: Was schon einen Namen hat, behält ihn)
                        for (n, neu) in tracks.iter_mut().enumerate() {
                            let alt = self.now.platz(n);
                            if !alt.name.is_empty() {
                                (*neu, kennungen[n]) = (alt.name, alt.kennung);
                            }
                        }
                    }
                    tracks.push(hier.name);
                    tracks.extend(danach);
                    kennungen.push(hier.kennung);
                    kennungen.extend(danach_kennungen);
                    if let Some((neu, versatz)) = neu {
                        log::info!("Spotify: Die Playlist hat sich beim Hören geändert");
                        (self.now.tracks, self.now.kennungen) = Platz::trennen(neu);
                        // (war es die ganze Liste, ist es auch die verrutschte)
                        let ganz = versatz.is_some() && self.ganz.bestaetigt.is_some();
                        (self.ganz.bestaetigt, self.ganz.hoechste) = (ganz.then_some(self.now.tracks.len()), 0);
                        changed = true;
                    } else if let Some(tracks) = liste_uebernehmen(&self.now.tracks, tracks, self.shuffle) {
                        if self.now.tracks.is_empty() {
                            self.ganz.erste = anzahl;
                        }
                        self.ganz.danach_gewachsen |= self.ganz.gesprungen && tracks.len() > self.ganz.hoechste;
                        (self.now.tracks, self.now.kennungen) = (tracks, kennungen);
                        changed = true;
                    }
                    if requested {
                        let ganz = self.ganz.antwort(done, anzahl - done - 1, &self.now.tracks);
                        changed |= std::mem::replace(&mut self.now.tracks_ganz, ganz) != ganz;
                    }
                }
                if trusted {
                    out.extend(self.sprung_pruefen(done as u32, nachzuegler, upcoming.is_empty()));
                }
                if requested {
                    out.extend(self.weiter_pruefen(done as u32));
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
                    self.logged_in = false;
                    let _ = self.events.send(EngineEvent::Spotify(SpotifyState::NotPaired));
                }
                error(&self.events, message);
            }
            _ => {}
        }
        out.extend(self.mischen_nachholen());
        out.extend(self.tipp_nachholen());
        out
    }

    fn advance_resume(&mut self) -> Vec<Value> {
        let Some(r) = self.resume.as_mut() else { return vec![] };
        r.gefragt = false;
        if r.skips_left > 0 {
            r.skips_left -= 1;
            r.started_ms = now_ms();
            return vec![cmd("skip_next")];
        }
        let mut r = self.resume.take().expect("da");
        // (angetippt war ein bestimmtes Lied, und die Playlist hat sich geändert: Die Warteschlange sagt gleich, wo es steht)
        let lied = r.lied.take();
        let laeuft = Platz { name: self.now.title.clone(), kennung: self.kennung.clone() };
        let falsch = lied.as_ref().is_some_and(|l| !laeuft.name.is_empty() && !l.gleich(&laeuft));
        if (falsch || r.nachsehen) && !self.shuffle {
            self.sprung = Some(Sprung { ziel: r.ziel, lied, restore_volume: r.restore_volume, seit: now_ms(), gefragt: false, fragen: 0, offen: 0, naechst: u32::MAX, naeher_seit: now_ms(), versuche: 0, neu_geladen: true });
            return vec![];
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
    fn weiter_pruefen(&mut self, bei: u32) -> Vec<Value> {
        let Some(r) = self.resume.as_mut().filter(|r| r.gefragt && bei <= r.ziel) else { return vec![] };
        r.skips_left = r.ziel - bei;
        self.advance_resume()
    }

    fn set_item(&mut self, item: &Value) {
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
        self.position_anchor = (pos, stamp, speed);
        self.now.position_ms = pos;
    }

    fn emit(&mut self) {
        self.senden();
        (self.now.zufall, self.now.nicht_da, self.now.nicht_geschafft) = (None, false, false);
    }

    fn senden(&mut self) {
        if let Some((SpotifyCmd::Play { track, position_ms, .. }, _)) = &self.zurueckgenommen {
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

    /// Das Archiv landet Stück für Stück ganz auf der Karte; reißt die Verbindung ab, ist das ein Fehler
    #[tokio::test]
    async fn archiv_direkt_auf_die_karte() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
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
        s.on_message(&schlange(bei, 6));
        assert_eq!(s.now.track_index, Some(bei as u32));
        (s, rx)
    }

    /// Warteschlange eines Albums mit `alle` Titeln, so wie Soloist sie schickt: zuletzt gespielt zuerst
    fn schlange(bei: usize, alle: usize) -> String {
        let e = |n: usize| json!({ "uid": n.to_string(), "source": "context", "item": { "decorations": { "identity": { "name": format!("Titel {n}") } } } });
        json!({ "type": "queue_changed", "previous": (0..bei).rev().map(e).collect::<Vec<_>>(), "upcoming": (bei + 1..alle).map(e).collect::<Vec<_>>() }).to_string()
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
        assert!(s.on_message(&schlange(1, 6)).is_empty(), "noch unterwegs");
        let out = s.on_message(&schlange(2, 6));
        assert_eq!((names(&out), &out[0]["volume"]), (vec!["set_volume".to_string()], &json!(80)));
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

    #[test]
    fn sprung_bleibt_haengen() {
        let (mut s, _rx) = album(0);
        s.on_command(SpotifyCmd::Track(3));
        s.on_message(r#"{"type":"volume_changed","volume":0}"#);
        assert!(s.on_tick().is_empty());
        // Nur zwei von drei Sprüngen kamen an. Der dritte kann noch kommen: Eine Weile fragt die Box nur
        let fragt = |s: &mut Session, mal: u64| {
            s.sprung.as_mut().unwrap().seit = now_ms() - SPRUNG_FRAGEN_MS * mal;
            assert_eq!(names(&s.on_tick()), ["get_queue"]);
            assert!(s.on_tick().is_empty(), "eine Frage, bis die Antwort da ist");
            s.on_message(&schlange(2, 6))
        };
        for mal in 1..4 {
            assert!(fragt(&mut s, mal).is_empty(), "{mal}");
        }
        // Dann nachbessern, höchstens dreimal
        for versuch in 1..=SPRUNG_VERSUCHE {
            s.sprung.as_mut().unwrap().fragen = 3;
            assert_eq!(names(&fragt(&mut s, 4)), ["skip_next"], "{versuch}");
        }
        // Immer noch nicht da: das Album neu, und am Ende die richtige Lautstärke
        s.sprung.as_mut().unwrap().fragen = 3;
        let out = fragt(&mut s, 4);
        assert_eq!(names(&out).last().unwrap(), "play");
        assert!(s.sprung.is_none());
        assert_eq!(s.resume.as_ref().map(|r| (r.skips_left, r.restore_volume)), Some((3, 80)));

        // Gar keine Antwort: nicht ewig stumm warten
        let (mut s, _rx) = album(0);
        s.on_command(SpotifyCmd::Track(1));
        s.sprung.as_mut().unwrap().seit -= SPRUNG_FRAGEN_MS;
        assert_eq!(names(&s.on_tick()), ["get_queue"]);
        s.sprung.as_mut().unwrap().seit -= SPRUNG_SCHWEIGT_MS - SPRUNG_FRAGEN_MS;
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
        s.now.title = "Titel 3".into();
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
        assert_eq!(gezeigt(&s), None, "nie eine kleinere");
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
                s.sprung = None;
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
        // … ein Titel steht danach doppelt in der Liste: lieber keine
        let e = |n: usize| json!({ "source": "context", "item": { "decorations": { "identity": { "name": format!("Titel {n}") } } } });
        s.queue_requested = true;
        s.on_message(&json!({ "type": "queue_changed", "previous": [e(1)], "upcoming": (1..24).map(e).collect::<Vec<_>>() }).to_string());
        assert_eq!((s.now.tracks.len(), s.now.tracks_ganz), (25, false));
        // Zufall: keine, auch nicht nach dem Ausschalten
        let (mut s, _rx) = album(0);
        nachfragen(&mut s, [24; 4]);
        for an in [true, false] {
            s.on_command(SpotifyCmd::Shuffle(an));
            for _ in 0..3 {
                s.queue_requested = true;
                s.on_message(&schlange(0, 7));
                assert!(!s.now.tracks_ganz);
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
        s.now.title = "Titel 1".into();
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
    fn titelliste_fuellt_leere_namen_und_folgt_bei_zufall() {
        assert_eq!(liste_uebernehmen(&["".into(), "b".into()], vec!["a".into(), "b".into()], false), Some(vec!["a".into(), "b".into()]));
        assert_eq!(liste_uebernehmen(&["a".into(), "b".into()], vec!["b".into(), "a".into()], false), None);
        assert_eq!(liste_uebernehmen(&["a".into(), "b".into()], vec!["b".into(), "a".into()], true), Some(vec!["b".into(), "a".into()]));
        assert_eq!(liste_uebernehmen(&["a".into()], vec!["a".into(), "b".into()], false), Some(vec!["a".into(), "b".into()]));
        assert_eq!(liste_uebernehmen(&["a".into()], vec!["a".into()], false), None);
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
        let out = s.on_command(SpotifyCmd::Track(3));
        assert_eq!(names(&out), ["set_volume", "skip_next", "skip_next"], "stumm, und kein neues Abspielen in Album-Reihenfolge");
        // Kommt der Sprung nicht an: Ton an und weiter, nicht das Album von vorn
        s.sprung.as_mut().unwrap().seit -= SPRUNG_MAX_MS + SPRUNG_FRAGEN_MS;
        s.on_tick();
        assert_eq!(names(&s.on_tick()), ["set_volume"]);
        assert!(s.shuffle && !s.stumm());
    }

    /// Ablauf-Test 26.12.2026: zwei schnelle Tipps bei Zufall. Der zweite kam an, während die Box noch zum ersten sprang,
    /// und ging verloren
    #[test]
    fn zweiter_schneller_tipp_bei_zufall_gilt() {
        let unterwegs = || {
            let (mut s, _rx) = album(1);
            s.on_command(SpotifyCmd::Shuffle(true));
            s.on_message(&schlange(1, 6));
            s.on_command(SpotifyCmd::Track(3));
            assert!(s.on_command(SpotifyCmd::Track(4)).is_empty(), "erst ankommen");
            s.on_command(SpotifyCmd::Track(5));
            s
        };
        let mut s = unterwegs();
        assert!(s.stumm());
        s.sprung.as_mut().unwrap().seit -= SPRUNG_FRAGEN_MS;
        s.on_tick();
        let out = names(&s.on_message(&schlange(3, 6)));
        assert_eq!(out.iter().filter(|n| *n == "skip_next").count(), 2, "der letzte Tipp zählt: {out:?}");
        assert_eq!(out.last().unwrap(), "skip_next");
        s.sprung.as_mut().unwrap().seit -= SPRUNG_FRAGEN_MS;
        s.on_tick();
        let out = s.on_message(&schlange(5, 6));
        assert!(!s.stumm() && !names(&out).contains(&"skip_next".into()), "einmal genügt");
        // inzwischen etwas anderes gedrückt: Der alte Tipp ist vorbei
        for anderes in [SpotifyCmd::Pause, SpotifyCmd::Next, SpotifyCmd::Shuffle(false)] {
            let mut s = unterwegs();
            s.on_command(anderes);
            s.sprung.as_mut().unwrap().seit -= SPRUNG_FRAGEN_MS;
            s.on_tick();
            s.on_message(&schlange(3, 6));
            assert!(!s.stumm());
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
            for _ in 0..track {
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
        let Some(SpotifyCmd::Play { uri, track, position_ms, .. }) = s.weiter() else { panic!() };
        assert_eq!((uri.as_str(), track), ("spotify:album:beispiel", 2));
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
}
