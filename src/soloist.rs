//! Spotify über Spotify Soloist, den offiziellen Connect-Player ohne Oberfläche.
//!
//! Die Box lädt Soloist selbst von Spotify (weitergeben dürfen wir es nicht), startet es mit dem
//! Schlüssel der Eltern und steuert es über seine WebSocket-Schnittstelle. Ein Build läuft 90 Tage;
//! danach beendet sich Soloist mit Code 10 und die Box holt einen neuen.

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::process::{Child, Command};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_tungstenite::tungstenite::Message;

use crate::player::{EngineEvent, EngineKind, Events, NowPlaying, SpotifyCmd, SpotifyState, Status, now_ms};

/// Exit-Code von Soloist, wenn der Build abgelaufen ist
const EXIT_EXPIRED: i32 = 10;
/// Nach so vielen Tagen holt die Box beim Start einen frischen Build
const REFRESH_AFTER_DAYS: u64 = 30;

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
    loop {
        // Schlüssel
        let key = match std::fs::read_to_string(&settings.key_file) {
            Ok(k) if !k.trim().is_empty() => k.trim().to_string(),
            _ => {
                state(&events, SpotifyState::NoKey);
                if wait_or_drain(&mut rx, &events, Duration::from_secs(10), "Spotify ist noch nicht eingerichtet").await {
                    return;
                }
                continue;
            }
        };

        // Programm
        state(&events, SpotifyState::Starting);
        let stale = !refreshed && settings.auto_update && older_than_days(&settings.binary, REFRESH_AFTER_DAYS);
        if settings.auto_update && (!settings.binary.exists() || stale) {
            refreshed = true;
            match download(&http, &settings.binary).await {
                Ok(()) => log::info!("Soloist geladen nach {}", settings.binary.display()),
                Err(e) if settings.binary.exists() => log::warn!("Soloist nicht erneuert ({e:#}), nehme den alten"),
                Err(e) => {
                    state(&events, SpotifyState::Broken(format!("Soloist nicht geladen: {e:#}")));
                    if wait_or_drain(&mut rx, &events, backoff, "Spotify startet noch").await {
                        return;
                    }
                    backoff = (backoff * 2).min(Duration::from_secs(300));
                    continue;
                }
            }
        }
        if !settings.binary.exists() {
            state(&events, SpotifyState::Broken(format!("{} fehlt", settings.binary.display())));
            if wait_or_drain(&mut rx, &events, Duration::from_secs(30), "Spotify ist nicht da").await {
                return;
            }
            continue;
        }

        // Starten und verbinden
        match run_once(&settings, &key, &events, &mut rx).await {
            Ok(Some(EXIT_EXPIRED)) => {
                log::warn!("Soloist-Build abgelaufen, hole einen neuen");
                let _ = std::fs::remove_file(&settings.binary);
                backoff = Duration::from_secs(2);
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
        if wait_or_drain(&mut rx, &events, backoff, "Spotify startet neu").await {
            return;
        }
        backoff = (backoff * 2).min(Duration::from_secs(120));
    }
}

/// Wartet; Befehle in der Zeit werden mit einer Meldung beantwortet. true = Box beendet sich
async fn wait_or_drain(rx: &mut UnboundedReceiver<SpotifyCmd>, events: &Events, wait: Duration, why: &str) -> bool {
    let sleep = tokio::time::sleep(wait);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            _ = &mut sleep => return false,
            cmd = rx.recv() => match cmd {
                None => return true,
                Some(SpotifyCmd::Play { .. }) => error(events, why),
                Some(SpotifyCmd::Restart) => return false,
                Some(_) => {}
            },
        }
    }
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
    let bytes = http.get(&url).timeout(Duration::from_secs(300)).send().await?.error_for_status()?.bytes().await?;
    let archive = work.join("soloist.tar.gz");
    tokio::fs::write(&archive, &bytes).await?;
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
    forward_output(&mut child);

    // Auf die Adresse der Schnittstelle warten
    let mut url = None;
    for _ in 0..100 {
        if let Some(status) = child.try_wait()? {
            return Ok(status.code());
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
        let _ = child.kill().await;
        anyhow::bail!("Soloist meldet keine WebSocket-Adresse");
    };
    log::info!("Soloist läuft, verbinde mit {url}");

    let mut session = Session::new(events.clone());
    loop {
        let (ws, _) = match tokio_tungstenite::connect_async(url.as_str()).await {
            Ok(ok) => ok,
            Err(e) => {
                log::warn!("Soloist-Verbindung: {e}");
                tokio::select! {
                    status = child.wait() => return Ok(status?.code()),
                    _ = tokio::time::sleep(Duration::from_secs(1)) => continue,
                }
            }
        };
        let (mut sink, mut stream) = ws.split();
        loop {
            tokio::select! {
                status = child.wait() => {
                    state(events, SpotifyState::Starting);
                    return Ok(status?.code());
                }
                msg = stream.next() => match msg {
                    Some(Ok(Message::Text(text))) => {
                        for out in session.on_message(text.as_str()) {
                            sink.send(Message::text(out.to_string())).await?;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(e)) => { log::warn!("Soloist-Verbindung: {e}"); break; }
                },
                cmd = rx.recv() => match cmd {
                    None => { let _ = child.kill().await; return Ok(Some(0)); }
                    Some(SpotifyCmd::Restart) => {
                        log::info!("Soloist startet neu (neuer Schlüssel)");
                        let _ = child.kill().await;
                        state(events, SpotifyState::Starting);
                        return Ok(Some(0));
                    }
                    Some(cmd) => {
                        for out in session.on_command(cmd) {
                            sink.send(Message::text(out.to_string())).await?;
                        }
                    }
                },
                _ = tokio::time::sleep(Duration::from_secs(1)), if session.resume.is_some() => {
                    for out in session.on_tick() {
                        sink.send(Message::text(out.to_string())).await?;
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

fn forward_output(child: &mut Child) {
    use tokio::io::{AsyncBufReadExt, BufReader};
    if let Some(out) = child.stdout.take() {
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                log::debug!("soloist: {line}");
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                log::info!("soloist: {line}");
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
}

/// Der Zustand einer Verbindung zu Soloist. Reine Logik ohne Netz, damit sie sich testen lässt.
struct Session {
    events: Events,
    logged_in: bool,
    volume: u8,
    now: NowPlaying,
    position_anchor: (u64, u64, f64),
    resume: Option<PendingResume>,
    /// Die nächste Warteschlange ist erfragt (ganz, nicht auf 10 gekürzt)
    queue_requested: bool,
    /// Was zuletzt gestartet wurde (Album / Playlist), für „Titel n“
    context_uri: Option<String>,
}

fn cmd(name: &str) -> Value {
    json!({ "type": "command", "command": name })
}

fn cmd_with(name: &str, key: &str, value: Value) -> Value {
    let mut v = cmd(name);
    v[key] = value;
    v
}

impl Session {
    fn new(events: Events) -> Session {
        Session {
            events,
            logged_in: false,
            volume: 100,
            now: NowPlaying::default(),
            position_anchor: (0, 0, 0.0),
            resume: None,
            queue_requested: false,
            context_uri: None,
        }
    }

    fn on_command(&mut self, command: SpotifyCmd) -> Vec<Value> {
        if !self.logged_in {
            if let SpotifyCmd::Play { .. } = command {
                let _ = self.events.send(EngineEvent::Spotify(SpotifyState::NotPaired));
                error(&self.events, "Spotify ist mit keinem Konto verbunden");
            }
            return vec![];
        }
        match command {
            SpotifyCmd::Play { uri, track, position_ms } => {
                let mut out = vec![
                    cmd_with("set_shuffle", "enabled", json!(false)),
                    cmd_with("set_repeat_track", "enabled", json!(false)),
                    cmd_with("set_repeat_context", "enabled", json!(false)),
                ];
                let is_list = uri.starts_with("spotify:album:") || uri.starts_with("spotify:playlist:");
                if (track > 0 && is_list) || position_ms > 0 {
                    let restore = if self.volume == 0 { 100 } else { self.volume };
                    self.resume = Some(PendingResume {
                        skips_left: if is_list { track } else { 0 },
                        position_ms,
                        restore_volume: restore,
                        started_ms: now_ms(),
                    });
                    out.push(cmd_with("set_volume", "volume", json!(0)));
                } else {
                    self.resume = None;
                }
                self.context_uri = Some(uri.clone());
                self.now = NowPlaying { status: Status::Loading, track_index: Some(0), ..NowPlaying::default() };
                self.emit();
                out.push(cmd_with("play", "uri", json!(uri)));
                out
            }
            SpotifyCmd::Pause => vec![cmd("pause")],
            SpotifyCmd::Resume => vec![cmd("play")],
            SpotifyCmd::Next => vec![cmd("skip_next")],
            SpotifyCmd::Prev => vec![cmd("skip_prev")],
            SpotifyCmd::Seek(ms) => {
                self.now.position_ms = ms;
                self.position_anchor = (ms, now_ms(), self.position_anchor.2);
                self.emit();
                vec![cmd_with("seek", "position_ms", json!(ms))]
            }
            SpotifyCmd::Track(n) => {
                // (wie Weiterhören: vom Anfang des Albums n Titel weiter, leise bis dahin)
                let Some(uri) = self.context_uri.clone() else { return vec![] };
                self.on_command(SpotifyCmd::Play { uri, track: n, position_ms: 0 })
            }
            SpotifyCmd::Restart => vec![],
        }
    }

    /// Weiterhören, das hängt (kein Titelwechsel kam): Lautstärke zurück, so wie es ist weiterspielen
    fn on_tick(&mut self) -> Vec<Value> {
        match &self.resume {
            Some(r) if now_ms().saturating_sub(r.started_ms) > 15_000 => {
                log::warn!("Weiterhören bei Spotify hing, spiele ab der aktuellen Stelle");
                let restore = r.restore_volume;
                self.resume = None;
                vec![cmd_with("set_volume", "volume", json!(restore))]
            }
            _ => vec![],
        }
    }

    fn on_message(&mut self, text: &str) -> Vec<Value> {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            log::debug!("Soloist: unlesbare Nachricht");
            return vec![];
        };
        let kind = v["type"].as_str().unwrap_or("");
        let mut out = Vec::new();
        match kind {
            "auth_state" => {
                self.logged_in = v["logged_in"].as_bool().unwrap_or(false);
                let s = if self.logged_in { SpotifyState::Ready } else { SpotifyState::NotPaired };
                let _ = self.events.send(EngineEvent::Spotify(s));
                if self.logged_in {
                    out.push(cmd("get_state"));
                }
            }
            "playback_state" => {
                if let Some(item) = v.get("item").filter(|i| !i.is_null()) {
                    self.set_item(item);
                }
                if let Some(vol) = v["volume"].as_u64() {
                    self.volume = vol.min(100) as u8;
                }
                if let Some(p) = v.get("position") {
                    self.set_position(p);
                }
                self.now.status = status_of(v["status"].as_str());
                self.emit();
            }
            "track_changed" => {
                if let Some(item) = v.get("item").filter(|i| !i.is_null()) {
                    self.set_item(item);
                }
                self.now.position_ms = 0;
                self.position_anchor = (0, now_ms(), self.position_anchor.2);
                out.extend(self.advance_resume());
                out.push(cmd_with("get_queue", "limit", json!(0)));
                self.queue_requested = true;
                self.emit();
            }
            "playback_changed" => {
                self.now.status = status_of(v["status"].as_str());
                self.emit();
            }
            "position_sync" => {
                if let Some(p) = v.get("position") {
                    self.set_position(p);
                    self.emit();
                }
            }
            "volume_changed" => {
                if let Some(vol) = v["volume"].as_u64() {
                    self.volume = vol.min(100) as u8;
                }
            }
            "device_changed" => {
                if v["is_active"].as_bool() == Some(false) && self.now.status == Status::Playing {
                    // Jemand hat Spotify auf ein anderes Gerät geholt
                    self.now.status = Status::Paused;
                    self.emit();
                }
            }
            "queue_changed" => {
                // Die Nummer des Titels: wie viele Titel aus dem Album schon vorbei sind.
                // Ungefragt geschickte Listen sind auf 10 gekürzt; dann zählt sie nur, wenn sie kürzer ist.
                let requested = std::mem::take(&mut self.queue_requested);
                let previous = v["previous"].as_array().map(Vec::as_slice).unwrap_or_default();
                let upcoming = v["upcoming"].as_array().map(Vec::as_slice).unwrap_or_default();
                let from_context = |e: &&Value| e["source"].as_str() == Some("context");
                let done = previous.iter().filter(from_context).count();
                let trusted = requested || previous.len() < 10 || done > self.now.track_index.unwrap_or(0) as usize;
                let mut changed = false;
                if trusted && self.now.track_index != Some(done as u32) {
                    self.now.track_index = Some(done as u32);
                    changed = true;
                }
                // Die Titelliste: nur aus einer ganzen Liste (erfragt, oder beide Teile kürzer als 10)
                if requested || (previous.len() < 10 && upcoming.len() < 10) {
                    let name = |e: &Value| {
                        let item = &e["item"];
                        item["decorations"]["identity"]["name"].as_str().or(item["name"].as_str()).unwrap_or("").to_string()
                    };
                    let mut tracks: Vec<String> = previous.iter().filter(from_context).map(name).collect();
                    tracks.push(self.now.title.clone());
                    tracks.extend(upcoming.iter().filter(from_context).map(name));
                    if self.now.tracks != tracks {
                        self.now.tracks = tracks;
                        changed = true;
                    }
                }
                if changed {
                    self.emit();
                }
            }
            "error" => {
                let message = v["message"].as_str().unwrap_or("Fehler").to_string();
                log::warn!("Soloist meldet: {message}");
                if message.contains("authentic") {
                    self.logged_in = false;
                    let _ = self.events.send(EngineEvent::Spotify(SpotifyState::NotPaired));
                }
                error(&self.events, message);
            }
            _ => {}
        }
        out
    }

    fn advance_resume(&mut self) -> Vec<Value> {
        let Some(r) = self.resume.as_mut() else { return vec![] };
        if r.skips_left > 0 {
            r.skips_left -= 1;
            r.started_ms = now_ms();
            return vec![cmd("skip_next")];
        }
        let r = self.resume.take().expect("da");
        let mut out = Vec::new();
        if r.position_ms > 0 {
            out.push(cmd_with("seek", "position_ms", json!(r.position_ms)));
            self.now.position_ms = r.position_ms;
        }
        out.push(cmd_with("set_volume", "volume", json!(r.restore_volume)));
        out
    }

    fn set_item(&mut self, item: &Value) {
        let d = &item["decorations"];
        self.now.title = d["identity"]["name"].as_str().unwrap_or("").to_string();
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
        if self.resume.is_some() {
            // Während des leisen Vorspulens nichts zeigen, außer „lädt“
            let loading = NowPlaying { status: Status::Loading, ..self.now.clone() };
            let _ = self.events.send(EngineEvent::Now(EngineKind::Spotify, loading));
            return;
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
mod tests {
    use super::*;

    fn session() -> (Session, UnboundedReceiver<EngineEvent>) {
        let (tx, rx) = unbounded_channel();
        let mut s = Session::new(tx);
        s.on_message(r#"{"type":"auth_state","logged_in":true,"is_active":false,"device_name":"Test"}"#);
        (s, rx)
    }

    fn names(out: &[Value]) -> Vec<String> {
        out.iter().map(|v| v["command"].as_str().unwrap_or("").to_string()).collect()
    }

    #[test]
    fn resume_skips_then_seeks_and_restores_volume() {
        let (mut s, _rx) = session();
        let out = s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 2, position_ms: 42_000 });
        assert_eq!(names(&out), ["set_shuffle", "set_repeat_track", "set_repeat_context", "set_volume", "play"]);
        assert_eq!(out[3]["volume"], 0);
        let track = r#"{"type":"track_changed","item":{"uri":"spotify:track:t","entity_type":"track","decorations":{"identity":{"name":"Titel"}}}}"#;
        assert_eq!(names(&s.on_message(track)), ["skip_next", "get_queue"]);
        assert_eq!(names(&s.on_message(track)), ["skip_next", "get_queue"]);
        let out = s.on_message(track);
        assert_eq!(names(&out), ["seek", "set_volume", "get_queue"]);
        assert_eq!(out[0]["position_ms"], 42_000);
        assert_eq!(out[1]["volume"], 100);
        assert!(s.resume.is_none());
    }

    #[test]
    fn plain_play_needs_no_resume() {
        let (mut s, _rx) = session();
        let out = s.on_command(SpotifyCmd::Play { uri: "spotify:album:beispiel".into(), track: 0, position_ms: 0 });
        assert_eq!(names(&out).last().unwrap(), "play");
        assert!(s.resume.is_none());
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
    fn not_logged_in_reports_not_paired() {
        let (tx, mut rx) = unbounded_channel();
        let mut s = Session::new(tx);
        s.on_message(r#"{"type":"auth_state","logged_in":false}"#);
        assert!(s.on_command(SpotifyCmd::Play { uri: "spotify:album:x".into(), track: 0, position_ms: 0 }).is_empty());
        let mut saw = false;
        while let Ok(e) = rx.try_recv() {
            saw |= matches!(e, EngineEvent::Spotify(SpotifyState::NotPaired));
        }
        assert!(saw);
    }
}
