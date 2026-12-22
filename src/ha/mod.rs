//! Home Assistant: die Schnittstelle `/api/ha/v1` wie im MuPiBox-Fork, nach dem Vertrag der Integration „MuPiBox“
//! (HACS, splitti; docs/classic-api-contract.md 1.1.1). Damit sieht und steuert Home Assistant die Box wie eine
//! MuPiBox Classic – ohne Änderung an der Integration.
//!
//! - Eigener HTTPS-Port 8443 (TLS 1.2+), nur aus dem Heimnetz. Aus, solange die Eltern ihn nicht einschalten.
//! - Vertrauen: Home Assistant prüft den Fingerabdruck des Server-Schlüssels (`tls.rs`), den die Eltern-Seite zum
//!   Kopieren zeigt, und holt sich danach die CA der Box.
//! - Koppeln: auf der Eltern-Seite 60 s erlauben → Home Assistant fragt an (`/pair/start`) → das Display zeigt die
//!   gewünschten Rechte (Nachrichten, Ausschalten nur nach „Alles erlauben“) und dann einen sechsstelligen Code →
//!   Home Assistant schickt ihn (`/pair/confirm`) und bekommt ein Token. Der Code steht nie in einer Antwort und nie
//!   im Protokoll; das Token wird nur als SHA-256 gespeichert und kann auf der Eltern-Seite entzogen werden.
//! - Bekannt gemacht über mDNS (`_mupibox._tcp`, avahi-publish), damit Home Assistant die Box von selbst findet.

pub mod api;
pub mod tls;

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;

use crate::auth::{random_token, same, sha256_hex};
use crate::bt::Bt;
use crate::config::Config;
use crate::remote::{Remote, Shared};
use crate::state::{now_secs, write_atomic, write_private};
use crate::suche::Suche;
use crate::ui::Ui;

pub const PORT: u16 = 8443;
/// So lange ist Koppeln nach „Koppeln erlauben“ offen
const WINDOW: Duration = Duration::from_secs(60);
/// So lange gilt eine Anfrage samt Code
const PENDING: Duration = Duration::from_secs(300);
const MAX_FAILS: u32 = 5;
const COOLDOWN: Duration = Duration::from_secs(60);
/// Mit dem Code allein
pub const BASIC: [&str; 2] = ["read", "control"];
/// Nur nach „Alles erlauben“ am Display
pub const EXTRA: [&str; 2] = ["notify", "power"];
/// Rechte, die die Integration anfragen kann; was die Box nicht hat, wird nicht vergeben
const KNOWN: [&str; 10] =
    ["read", "control", "notify", "power", "admin", "parental_control", "parental_settings", "user_profile_control", "library_refresh", "ui_restart"];

/// Ein gekoppeltes Home Assistant
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Client {
    pub client_id: String,
    pub client_name: String,
    pub token_sha256: String,
    pub scopes: Vec<String>,
    /// Sekunden seit 1970
    pub paired_at: u64,
}

/// Was das Display zur Kopplung zeigt
#[derive(Debug, Clone, PartialEq, Default)]
pub enum View {
    #[default]
    Hidden,
    /// Koppeln erlaubt, Home Assistant hat noch nicht angefragt
    Waiting { seconds: u64, fingerprint: String },
    /// Home Assistant möchte auch Nachrichten/Ausschalten: erlauben?
    Approve { client: String, scopes: Vec<String>, extra: Vec<String>, seconds: u64, fingerprint: String },
    /// Der Code zum Eintippen in Home Assistant
    Code { client: String, code: String, scopes: Vec<String>, seconds: u64, fingerprint: String },
}

struct Pending {
    pairing_id: String,
    client_id: String,
    client_name: String,
    granted: Vec<String>,
    extra: Vec<String>,
    decided: bool,
    code: String,
    until: Instant,
    fails: u32,
}

#[derive(Default)]
struct Pairing {
    window_until: Option<Instant>,
    pending: Option<Pending>,
    cooldown_until: Option<Instant>,
    hits: HashMap<String, Vec<Instant>>,
    shown: View,
}

impl Pairing {
    fn pending_alive(&mut self) -> Option<&mut Pending> {
        if self.pending.as_ref().is_some_and(|p| Instant::now() > p.until) {
            self.pending = None;
        }
        self.pending.as_mut()
    }

    /// Wartezeit in Sekunden, wenn `key` in `per` schon `max`-mal kam (0: geht)
    fn limited(&mut self, key: &str, max: usize, per: Duration) -> u64 {
        let now = Instant::now();
        // (alte Einträge weg, damit die Liste nicht wächst)
        if self.hits.len() > 256 {
            self.hits.retain(|_, l| l.last().is_some_and(|t| now.duration_since(*t) < Duration::from_secs(120)));
        }
        let list = self.hits.entry(key.to_string()).or_default();
        list.retain(|t| now.duration_since(*t) < per);
        if list.len() >= max {
            return per.saturating_sub(now.duration_since(list[0])).as_secs().max(1);
        }
        list.push(now);
        0
    }
}

/// Fehler im Format des Vertrags: `{"success":false,"error":…,"message":…}`
#[derive(Debug, Clone, PartialEq)]
pub struct ApiError {
    pub status: u16,
    pub error: &'static str,
    pub message: String,
    pub retry_after: Option<u64>,
}

impl ApiError {
    pub fn new(status: u16, error: &'static str, message: impl Into<String>) -> ApiError {
        ApiError { status, error, message: message.into(), retry_after: None }
    }
    fn wait(message: &str, secs: u64) -> ApiError {
        ApiError { status: 429, error: "rate_limited", message: message.into(), retry_after: Some(secs) }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Settings {
    enabled: bool,
}

#[derive(Serialize, Deserialize)]
struct Device {
    device_id: String,
    created: u64,
}

pub struct Ha {
    pub dir: PathBuf,
    pub config: Config,
    pub shared: Shared,
    pub remote: UnboundedSender<Remote>,
    pub bt: Bt,
    pub http: reqwest::Client,
    pub ui: Ui,
    pub suche: Arc<Suche>,
    pub device_id: String,
    enabled: AtomicBool,
    pairing: Mutex<Pairing>,
    clients: Mutex<Vec<Client>>,
    identity: RwLock<Option<Arc<tls::Identity>>>,
    server: tokio::sync::Mutex<Option<JoinHandle<()>>>,
    /// Letztes Bild vom Display (höchstens eins alle 2 s)
    pub(crate) shot: tokio::sync::Mutex<Option<(Instant, Arc<Vec<u8>>)>>,
    pub(crate) cpu: Mutex<Option<(u64, u64)>>,
}

/// Eine UUID (Version 4) aus dem Zufall des Systems
pub fn new_uuid() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("Zufallszahlen des Systems");
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = crate::auth::hex(&b);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// Zeichen, die auf dem Display und in Home Assistant nichts verloren haben, weg; Länge begrenzt
pub fn clean_text(text: &str, max: usize, newlines: bool) -> String {
    let t: String = text.chars().filter(|c| !c.is_control() || (newlines && *c == '\n')).take(max).collect();
    t.trim().to_string()
}

fn valid_client_id(id: &str) -> bool {
    (8..=100).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b".:_-".contains(&b))
}

/// Die IPv4-Adressen der Box (für das Zertifikat)
pub async fn local_ips() -> Vec<Ipv4Addr> {
    let mut ips = Vec::new();
    if cfg!(target_os = "linux")
        && let Ok(out) = tokio::process::Command::new("hostname").arg("-I").output().await
    {
        ips.extend(String::from_utf8_lossy(&out.stdout).split_whitespace().filter_map(|s| s.parse::<Ipv4Addr>().ok()));
    }
    // (sonst: die Adresse, über die die Box ins Netz ginge – es wird nichts gesendet)
    if ips.is_empty()
        && let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0")
        && sock.connect("192.0.2.1:9").is_ok()
        && let Ok(SocketAddr::V4(a)) = sock.local_addr()
    {
        ips.push(*a.ip());
    }
    ips
}

impl Ha {
    /// Bild vom Display (für Home Assistant und die Eltern-Seite), höchstens alle 2 s ein neues.
    /// Err(true): es zeigt gerade etwas Geheimes, Err(false): ging nicht
    pub async fn picture(&self) -> Result<Arc<Vec<u8>>, bool> {
        let mut last = self.shot.lock().await;
        if let Some((at, png)) = last.as_ref()
            && at.elapsed() < Duration::from_secs(2)
        {
            return Ok(png.clone());
        }
        *last = None;
        let png = Arc::new(self.ui.screenshot_png().await?);
        *last = Some((Instant::now(), png.clone()));
        Ok(png)
    }

    pub fn new(config: Config, shared: Shared, remote: UnboundedSender<Remote>, bt: Bt, http: reqwest::Client, ui: Ui, suche: Arc<Suche>) -> Arc<Ha> {
        let dir = config.data_dir.join("ha");
        let _ = std::fs::create_dir_all(&dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        let settings: Settings = std::fs::read(dir.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let clients: Vec<Client> = std::fs::read(dir.join("clients.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // Die Geräte-ID bleibt über Neustarts, neue Adressen und Updates gleich
        let device_file = dir.join("device.json");
        let device_id = match std::fs::read(&device_file).ok().and_then(|b| serde_json::from_slice::<Device>(&b).ok()) {
            Some(d) if d.device_id.len() == 36 => d.device_id,
            _ => {
                let d = Device { device_id: new_uuid(), created: now_secs() };
                if let Err(e) = write_atomic(&device_file, &serde_json::to_vec_pretty(&d).unwrap_or_default()) {
                    log::warn!("Home Assistant: device.json: {e}");
                }
                d.device_id
            }
        };
        Arc::new(Ha {
            dir,
            config,
            shared,
            remote,
            bt,
            http,
            ui,
            suche,
            device_id,
            enabled: AtomicBool::new(settings.enabled),
            pairing: Mutex::new(Pairing::default()),
            clients: Mutex::new(clients),
            identity: RwLock::new(None),
            server: tokio::sync::Mutex::new(None),
            shot: tokio::sync::Mutex::new(None),
            cpu: Mutex::new(None),
        })
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn identity(&self) -> Option<Arc<tls::Identity>> {
        self.identity.read().ok().and_then(|i| i.clone())
    }

    pub fn fingerprint(&self) -> Option<String> {
        self.identity().map(|i| i.fingerprint.clone())
    }

    /// Beim Start der Box: an, wenn die Eltern es eingeschaltet haben
    pub async fn run(self: Arc<Self>) {
        if self.enabled()
            && let Err(e) = self.start().await
        {
            log::warn!("Home Assistant: {e:#}");
        }
    }

    /// Ein- oder ausschalten (Eltern-Seite); true: hört jetzt zu
    pub async fn set_enabled(self: &Arc<Self>, on: bool) -> anyhow::Result<bool> {
        write_atomic(&self.dir.join("settings.json"), &serde_json::to_vec(&Settings { enabled: on })?)?;
        self.enabled.store(on, Ordering::Relaxed);
        if on {
            self.start().await?;
        } else {
            self.stop().await;
        }
        Ok(self.listening().await)
    }

    pub async fn listening(&self) -> bool {
        self.server.lock().await.as_ref().is_some_and(|h| !h.is_finished())
    }

    async fn start(self: &Arc<Self>) -> anyhow::Result<()> {
        let mut server = self.server.lock().await;
        if server.as_ref().is_some_and(|h| !h.is_finished()) {
            return Ok(());
        }
        let names = tls::wanted_names(&crate::net::hostname(), &local_ips().await);
        let dir = self.dir.clone();
        let identity = Arc::new(tokio::task::spawn_blocking(move || tls::Identity::load(&dir, names, tls::Purpose::HomeAssistant)).await??);
        if let Ok(mut i) = self.identity.write() {
            *i = Some(identity.clone());
        }
        let listener = tokio::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], PORT)))
            .await
            .map_err(|e| anyhow::anyhow!("Port {PORT} geht nicht: {e}"))?;
        log::info!("Home Assistant: HTTPS auf Port {PORT} (Gerät {}, Schlüssel {}…)", self.device_id, &identity.fingerprint[..16]);
        *server = Some(tokio::spawn(api::serve(self.clone(), listener, identity)));
        Ok(())
    }

    async fn stop(&self) {
        if let Some(h) = self.server.lock().await.take() {
            h.abort();
            let _ = h.await;
            log::info!("Home Assistant: aus");
        }
        if let Ok(mut p) = self.pairing.lock() {
            p.window_until = None;
            p.pending = None;
        }
        self.push_view();
    }

    // ---------- Gekoppelte Home Assistants ----------

    pub fn clients(&self) -> Vec<Client> {
        self.clients.lock().map(|c| c.clone()).unwrap_or_default()
    }

    fn change_clients(&self, change: impl FnOnce(&mut Vec<Client>)) -> std::io::Result<()> {
        let mut list = self.clients.lock().map_err(|_| std::io::Error::other("Sperre"))?;
        let mut next = list.clone();
        change(&mut next);
        write_private(&self.dir.join("clients.json"), &serde_json::to_vec_pretty(&next).unwrap_or_default())?;
        *list = next;
        Ok(())
    }

    /// Das Home Assistant mit diesem Token (None: kein, falsches oder entzogenes Token)
    pub fn client_by_token(&self, token: &str) -> Option<Client> {
        if token.is_empty() {
            return None;
        }
        let hash = sha256_hex(token);
        self.clients().into_iter().find(|c| same(&c.token_sha256, &hash))
    }

    /// Kopplung entfernen (Eltern-Seite oder Home Assistant selbst); false: gab es nicht
    pub fn remove_client(&self, client_id: &str) -> std::io::Result<bool> {
        let known = self.clients().iter().any(|c| c.client_id == client_id);
        if known {
            self.change_clients(|l| l.retain(|c| c.client_id != client_id))?;
        }
        Ok(known)
    }

    // ---------- Koppeln ----------

    /// „Koppeln erlauben“ auf der Eltern-Seite: 60 s offen
    pub fn open_window(&self) -> Result<u64, &'static str> {
        let mut p = self.pairing.lock().map_err(|_| "busy")?;
        if p.pending_alive().is_some() {
            return Err("pairing_in_progress");
        }
        p.window_until = Some(Instant::now() + WINDOW);
        drop(p);
        log::info!("Home Assistant: Koppeln für 60 s erlaubt");
        self.push_view();
        Ok(WINDOW.as_secs())
    }

    /// Beenden (Eltern-Seite oder „Abbrechen“ am Display)
    pub fn end_pairing(&self) {
        if let Ok(mut p) = self.pairing.lock() {
            if p.window_until.is_some() || p.pending.is_some() {
                log::info!("Home Assistant: Koppeln beendet");
            }
            p.window_until = None;
            p.pending = None;
        }
        self.push_view();
    }

    /// Am Display entschieden: auch Nachrichten und Ausschalten erlauben (`all`) oder nur Anzeigen und Steuern
    pub fn decide(&self, all: bool) {
        if let Ok(mut p) = self.pairing.lock()
            && let Some(pending) = p.pending_alive()
            && !pending.decided
        {
            if all {
                let extra = pending.extra.clone();
                pending.granted.extend(extra);
            }
            pending.decided = true;
            log::info!("Home Assistant: Rechte am Display entschieden: {}", pending.granted.join(", "));
        }
        self.push_view();
    }

    /// Noch Sekunden, die Koppeln offen ist (0: zu)
    pub fn pairing_left(&self) -> u64 {
        let Ok(mut p) = self.pairing.lock() else { return 0 };
        let now = Instant::now();
        if let Some(pending) = p.pending_alive() {
            return pending.until.saturating_duration_since(now).as_secs().max(1);
        }
        p.window_until.filter(|t| *t > now).map(|t| t.saturating_duration_since(now).as_secs().max(1)).unwrap_or(0)
    }

    /// Was das Display gerade zeigen soll
    pub fn view(&self) -> View {
        let fingerprint = self.fingerprint().map(|f| tls::grouped(&f)).unwrap_or_default();
        let Ok(mut p) = self.pairing.lock() else { return View::Hidden };
        let now = Instant::now();
        if let Some(pending) = p.pending_alive() {
            let seconds = pending.until.saturating_duration_since(now).as_secs();
            return if pending.decided {
                View::Code {
                    client: pending.client_name.clone(),
                    code: pending.code.clone(),
                    scopes: pending.granted.clone(),
                    seconds,
                    fingerprint,
                }
            } else {
                View::Approve {
                    client: pending.client_name.clone(),
                    scopes: pending.granted.clone(),
                    extra: pending.extra.clone(),
                    seconds,
                    fingerprint,
                }
            };
        }
        match p.window_until {
            Some(t) if t > now => View::Waiting { seconds: t.saturating_duration_since(now).as_secs(), fingerprint },
            _ => {
                p.window_until = None;
                View::Hidden
            }
        }
    }

    /// Dem Display sagen, was es zeigen soll (nur bei Änderung)
    pub fn push_view(&self) {
        let view = self.view();
        let changed = match self.pairing.lock() {
            Ok(mut p) if p.shown != view => {
                p.shown = view.clone();
                true
            }
            _ => false,
        };
        if changed {
            let _ = self.remote.send(Remote::HaView(view));
        }
    }

    /// POST /pair/start: eine Anfrage von Home Assistant (nur während Koppeln erlaubt ist)
    pub fn pair_start(&self, ip: &str, client_id: &str, client_name: &str, requested: &[String]) -> Result<(String, u64), ApiError> {
        let mut p = self.pairing.lock().map_err(|_| ApiError::new(500, "internal_error", "Sperre"))?;
        let wait = p.limited("start", 10, Duration::from_secs(60)).max(p.limited(&format!("start:{ip}"), 5, Duration::from_secs(60)));
        if wait > 0 {
            return Err(ApiError::wait("Too many pairing attempts", wait));
        }
        if let Some(until) = p.cooldown_until.filter(|t| *t > Instant::now()) {
            return Err(ApiError::wait("Too many wrong codes - wait a moment", until.saturating_duration_since(Instant::now()).as_secs().max(1)));
        }
        let name = clean_text(client_name, 60, false);
        if !valid_client_id(client_id) || name.is_empty() {
            return Err(ApiError::new(400, "invalid_request", "client_id and client_name are needed"));
        }
        if requested.len() > 16 || requested.iter().any(|s| s.len() > 40 || !s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')) {
            return Err(ApiError::new(400, "invalid_value", "Unknown scope"));
        }
        let granted: Vec<String> = BASIC.iter().filter(|s| requested.iter().any(|r| r == *s)).map(|s| s.to_string()).collect();
        let extra: Vec<String> = EXTRA.iter().filter(|s| requested.iter().any(|r| r == *s)).map(|s| s.to_string()).collect();
        if granted.is_empty() {
            return Err(ApiError::new(400, "invalid_value", "None of the requested scopes can be granted"));
        }
        let unknown: Vec<&String> = requested.iter().filter(|r| !KNOWN.contains(&r.as_str())).collect();
        if !unknown.is_empty() {
            log::info!("Home Assistant fragt nach unbekannten Rechten (nicht vergeben): {unknown:?}");
        }
        if p.pending_alive().is_some() {
            return Err(ApiError::new(409, "pairing_in_progress", "Another pairing is waiting for its code"));
        }
        if !p.window_until.is_some_and(|t| t > Instant::now()) {
            return Err(ApiError::new(403, "pairing_not_enabled", "Open the pairing on the ZePoBox parents' page first (Einstellungen › Home Assistant)"));
        }
        p.window_until = None;
        let mut code_bytes = [0u8; 4];
        getrandom::fill(&mut code_bytes).map_err(|_| ApiError::new(500, "internal_error", "No randomness"))?;
        let code = format!("{:06}", u32::from_le_bytes(code_bytes) % 1_000_000);
        let pairing_id = new_uuid();
        log::info!(
            "Home Assistant: „{name}“ möchte koppeln ({}{}) – der Code steht am Display",
            granted.join(", "),
            if extra.is_empty() { String::new() } else { format!(", fragt nach {}", extra.join(", ")) }
        );
        p.pending = Some(Pending {
            pairing_id: pairing_id.clone(),
            client_id: client_id.to_string(),
            client_name: name,
            decided: extra.is_empty(),
            granted,
            extra,
            code,
            until: Instant::now() + PENDING,
            fails: 0,
        });
        drop(p);
        self.push_view();
        Ok((pairing_id, PENDING.as_secs()))
    }

    /// POST /pair/confirm: der Code vom Display → Token
    pub fn pair_confirm(&self, ip: &str, pairing_id: &str, client_id: &str, code: &str) -> Result<(String, Vec<String>), ApiError> {
        let mut p = self.pairing.lock().map_err(|_| ApiError::new(500, "internal_error", "Sperre"))?;
        let wait = p.limited("confirm", 30, Duration::from_secs(60)).max(p.limited(&format!("confirm:{ip}"), 10, Duration::from_secs(60)));
        if wait > 0 {
            return Err(ApiError::wait("Too many attempts", wait));
        }
        let Some(pending) = p.pending_alive().filter(|x| x.pairing_id == pairing_id) else {
            return Err(ApiError::new(410, "pairing_expired", "This pairing has expired or was ended"));
        };
        if pending.client_id != client_id {
            return Err(ApiError::new(400, "invalid_request", "client_id is not the one of the start"));
        }
        if !pending.decided {
            return Err(ApiError::new(403, "invalid_pairing_code", "The rights are not decided on the display yet"));
        }
        // (nur Leerzeichen raus; Vergleich mit gleicher Dauer)
        let given: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        if !same(&given, &pending.code) {
            pending.fails += 1;
            if pending.fails >= MAX_FAILS {
                let name = pending.client_name.clone();
                p.pending = None;
                p.cooldown_until = Some(Instant::now() + COOLDOWN);
                drop(p);
                log::warn!("Home Assistant: Koppeln von „{name}“ nach {MAX_FAILS} falschen Codes beendet");
                self.push_view();
                return Err(ApiError::new(410, "pairing_expired", "Too many wrong codes - start the pairing again"));
            }
            return Err(ApiError::new(403, "invalid_pairing_code", "The code is not right"));
        }
        let Some(done) = p.pending.take() else { return Err(ApiError::new(410, "pairing_expired", "Expired")) };
        drop(p);
        self.push_view();
        let token = random_token();
        let client = Client {
            client_id: done.client_id.clone(),
            client_name: done.client_name.clone(),
            token_sha256: sha256_hex(&token),
            scopes: done.granted.clone(),
            paired_at: now_secs(),
        };
        // (neu koppeln ersetzt das alte Token dieses Home Assistant)
        self.change_clients(|l| {
            l.retain(|c| c.client_id != client.client_id);
            l.push(client);
        })
        .map_err(|e| {
            log::warn!("Home Assistant: Kopplung nicht gespeichert: {e}");
            ApiError::new(500, "internal_error", "The pairing could not be kept")
        })?;
        log::info!("Home Assistant: „{}“ gekoppelt ({})", done.client_name, done.granted.join(", "));
        Ok((token, done.granted))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Eine Box zum Ausprobieren in einem eigenen Ordner
    pub fn test_ha(name: &str) -> (Arc<Ha>, tokio::sync::mpsc::UnboundedReceiver<Remote>) {
        let dir = std::env::temp_dir().join(format!("zepobox-ha-{name}-{}", random_token()));
        // (eigene Medienliste im Ordner der Test-Box, nie die Beispiele in fixtures/)
        let config = Config { data_dir: dir, simulate: true, media_file: None, ..Config::default() };
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let suche = Arc::new(Suche::new(config.clone(), reqwest::Client::new(), tx.clone(), Arc::new(tokio::sync::Mutex::new(()))));
        let ha = Ha::new(config, Shared::default(), tx, Bt::new(true), reqwest::Client::new(), Ui::detached(), suche);
        (ha, rx)
    }

    fn shown_code(ha: &Ha) -> String {
        match ha.view() {
            View::Code { code, .. } => code,
            other => panic!("kein Code am Display: {other:?}"),
        }
    }

    #[test]
    fn pairing_needs_the_window_and_the_code() {
        let (ha, _rx) = test_ha("pair");
        let scopes = vec!["read".to_string(), "control".to_string()];
        // ohne „Koppeln erlauben“ geht nichts
        let e = ha.pair_start("10.0.0.2", "ha-client-1", "Home Assistant", &scopes).unwrap_err();
        assert_eq!((e.status, e.error), (403, "pairing_not_enabled"));
        ha.open_window().unwrap();
        assert!(matches!(ha.view(), View::Waiting { .. }));
        let (id, ttl) = ha.pair_start("10.0.0.2", "ha-client-1", "Home Assistant", &scopes).unwrap();
        assert_eq!(ttl, 300);
        // eine zweite Anfrage ersetzt die erste nicht
        assert_eq!(ha.pair_start("10.0.0.3", "ha-client-2", "Fremd", &scopes).unwrap_err().error, "pairing_in_progress");
        let code = shown_code(&ha);
        assert_eq!(code.len(), 6);
        // falscher Code, falsche Kennung
        let wrong = if code == "000000" { "111111" } else { "000000" };
        assert_eq!(ha.pair_confirm("10.0.0.2", &id, "ha-client-1", wrong).unwrap_err().error, "invalid_pairing_code");
        assert_eq!(ha.pair_confirm("10.0.0.2", &id, "anderer-client", &code).unwrap_err().error, "invalid_request");
        // richtig (Leerzeichen dürfen drin sein)
        let spaced = format!("{} {}", &code[..3], &code[3..]);
        let (token, granted) = ha.pair_confirm("10.0.0.2", &id, "ha-client-1", &spaced).unwrap();
        assert_eq!(granted, scopes);
        assert_eq!(ha.view(), View::Hidden);
        // nur einmal
        assert_eq!(ha.pair_confirm("10.0.0.2", &id, "ha-client-1", &code).unwrap_err().error, "pairing_expired");
        let client = ha.client_by_token(&token).unwrap();
        assert_eq!(client.client_name, "Home Assistant");
        assert_ne!(client.token_sha256, token);
        // gespeichert wird nur der Hash
        let file = std::fs::read_to_string(ha.dir.join("clients.json")).unwrap();
        assert!(!file.contains(&token) && file.contains(&client.token_sha256));
        assert!(ha.remove_client("ha-client-1").unwrap());
        assert!(ha.client_by_token(&token).is_none());
        let _ = std::fs::remove_dir_all(&ha.dir);
    }

    #[test]
    fn extra_rights_only_after_allow_all() {
        let (ha, _rx) = test_ha("extra");
        let wants: Vec<String> = ["read", "control", "notify", "power", "parental_control"].iter().map(|s| s.to_string()).collect();
        ha.open_window().unwrap();
        let (id, _) = ha.pair_start("10.0.0.2", "ha-client-1", "Home Assistant", &wants).unwrap();
        // erst entscheiden, dann Code
        assert!(matches!(ha.view(), View::Approve { .. }));
        assert_eq!(ha.pair_confirm("10.0.0.2", &id, "ha-client-1", "123456").unwrap_err().error, "invalid_pairing_code");
        ha.decide(false);
        let code = shown_code(&ha);
        let (_, granted) = ha.pair_confirm("10.0.0.2", &id, "ha-client-1", &code).unwrap();
        assert_eq!(granted, vec!["read", "control"]);

        ha.open_window().unwrap();
        let (id, _) = ha.pair_start("10.0.0.2", "ha-client-1", "Home Assistant", &wants).unwrap();
        ha.decide(true);
        let code = shown_code(&ha);
        let (_, granted) = ha.pair_confirm("10.0.0.2", &id, "ha-client-1", &code).unwrap();
        // „parental_control“ hat die Box nicht: nie vergeben
        assert_eq!(granted, vec!["read", "control", "notify", "power"]);
        // dasselbe Home Assistant neu gekoppelt: nur ein Eintrag
        assert_eq!(ha.clients().len(), 1);
        let _ = std::fs::remove_dir_all(&ha.dir);
    }

    #[test]
    fn five_wrong_codes_end_the_pairing() {
        let (ha, _rx) = test_ha("wrong");
        let scopes = vec!["read".to_string(), "control".to_string()];
        ha.open_window().unwrap();
        let (id, _) = ha.pair_start("10.0.0.2", "ha-client-1", "HA", &scopes).unwrap();
        let code = shown_code(&ha);
        let wrong = if code == "000000" { "111111" } else { "000000" };
        for _ in 0..4 {
            assert_eq!(ha.pair_confirm("10.0.0.2", &id, "ha-client-1", wrong).unwrap_err().error, "invalid_pairing_code");
        }
        assert_eq!(ha.pair_confirm("10.0.0.2", &id, "ha-client-1", wrong).unwrap_err().error, "pairing_expired");
        // auch der richtige Code geht dann nicht mehr, und eine Weile keine neue Anfrage
        assert_eq!(ha.pair_confirm("10.0.0.2", &id, "ha-client-1", &code).unwrap_err().error, "pairing_expired");
        ha.open_window().unwrap();
        assert_eq!(ha.pair_start("10.0.0.2", "ha-client-1", "HA", &scopes).unwrap_err().error, "rate_limited");
        let _ = std::fs::remove_dir_all(&ha.dir);
    }

    #[test]
    fn names_and_ids_are_checked() {
        assert_eq!(clean_text("  Haus\u{1b}[31m\nAssistant ", 60, false), "Haus[31mAssistant");
        assert_eq!(clean_text("Zeile 1\nZeile 2", 60, true), "Zeile 1\nZeile 2");
        assert_eq!(clean_text("abcdef", 3, false), "abc");
        assert!(valid_client_id("ha-8c4c4f52-6e35-44dd-930a-bdb838cd60d8"));
        assert!(!valid_client_id("kurz"));
        assert!(!valid_client_id("mit leerzeichen drin"));
        let id = new_uuid();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        let (ha, _rx) = test_ha("names");
        ha.open_window().unwrap();
        let bad = vec!["READ".to_string()];
        assert_eq!(ha.pair_start("10.0.0.2", "ha-client-1", "HA", &bad).unwrap_err().error, "invalid_value");
        assert_eq!(ha.pair_start("10.0.0.2", "ha-client-1", "\u{7}", &["read".into()]).unwrap_err().error, "invalid_request");
        let _ = std::fs::remove_dir_all(&ha.dir);
    }
}
