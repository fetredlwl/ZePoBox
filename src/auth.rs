//! Anmeldung an der Eltern-App.
//!
//! - **Einmal-Link vom Display** (wie der „Eltern-WebApp“-QR-Code der MuPiBox): gilt drei Minuten (`MAGIC_VALID`) und nur einmal.
//!   Wer ihn öffnet, ist angemeldet. Dafür muss man an der Box stehen; ein Standard-Passwort gibt es nicht.
//! - **Passwort** (freiwillig, für den PC ohne Kamera): gespeichert nur als Argon2-Hash.
//! - **Sitzungen**: zufälliges Token (256 Bit) im Cookie; auf der Box liegt nur sein SHA-256. Unbenutzt läuft eine
//!   Sitzung nach 180 Tagen ab; höchstens 20 gleichzeitig.
//! - **Raten bremsen**: nach 5 falschen Passwörtern wächst die Wartezeit (30 s, 1 min, 2 min … bis 15 min).
//!
//! Die Datei `auth.json` ist nur für den Benutzer der Box lesbar (0600).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use argon2::{PasswordHash, PasswordHasher, PasswordVerifier};
use argon2::Argon2;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// So lange gilt ein Einmal-Link bzw. sein Code (lang genug, um Adresse und Code am Handy abzutippen)
pub const MAGIC_VALID: Duration = Duration::from_secs(180);
const SESSION_DAYS: u64 = 180;
const MAX_SESSIONS: usize = 20;
const FREE_TRIES: u32 = 5;
pub const MIN_PASSWORD: usize = 6;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Stored {
    /// Argon2-Hash im PHC-Format (leer: kein Passwort gesetzt)
    #[serde(default)]
    password: String,
    #[serde(default)]
    sessions: Vec<StoredSession>,
    /// „Anmeldung verlangen“ ist aus: jeder im Heimnetz kommt ohne Anmeldung herein
    #[serde(default)]
    open: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSession {
    /// SHA-256 des Tokens (hex)
    hash: String,
    created: u64,
    last_used: u64,
    /// Art des Geräts, z. B. „iPhone · Safari“ (nur zur Anzeige)
    #[serde(default)]
    device: String,
}

/// Ein angemeldetes Gerät für die Eltern-App
#[derive(Debug, Serialize)]
pub struct DeviceInfo {
    /// Anfang des Hashs (zum Abmelden; mit ihm kann sich niemand anmelden)
    pub id: String,
    pub device: String,
    pub created: u64,
    pub last_used: u64,
    pub current: bool,
}

/// Aus der Kennung des Browsers eine kurze Bezeichnung
pub fn device_name(agent: &str) -> String {
    let find = |list: &[(&str, &'static str)]| list.iter().find(|(k, _)| agent.contains(k)).map(|(_, n)| *n);
    let system = find(&[("iPhone", "iPhone"), ("iPad", "iPad"), ("Android", "Android"), ("Windows", "Windows-PC"), ("CrOS", "Chromebook"), ("Macintosh", "Mac"), ("Linux", "Linux-PC")]);
    let browser = find(&[("Edg", "Edge"), ("OPR/", "Opera"), ("SamsungBrowser", "Samsung-Browser"), ("Firefox/", "Firefox"), ("FxiOS", "Firefox"), ("CriOS", "Chrome"), ("Chrome/", "Chrome"), ("Safari/", "Safari")]);
    match (system, browser) {
        (Some(s), Some(b)) => format!("{s} · {b}"),
        (Some(one), None) | (None, Some(one)) => one.to_string(),
        (None, None) => String::new(),
    }
}

#[derive(Default)]
struct Inner {
    stored: Stored,
    magic: Option<Magic>,
    /// Letzte Benutzung (genau; gespeichert wird sie nur einmal am Tag)
    seen: std::collections::HashMap<String, u64>,
    /// Sitzungen ohne Anmeldung (nur solange „Anmeldung verlangen“ aus ist, nur im Speicher)
    guests: Vec<String>,
    failures: u32,
    blocked_until: Option<Instant>,
}

/// Der offene Einmal-Link: Token (nur als Hash) und der kurze Code zum Abtippen
struct Magic {
    hash: String,
    code: String,
    until: Instant,
}

#[derive(Clone)]
pub struct Auth {
    inner: Arc<Mutex<Inner>>,
    /// Wer etwas ändert, das in der Datei steht, hält diese Sperre bis nach dem Schreiben (wer nur nachsieht, wartet
    /// so nie auf die Karte)
    schreibt: Arc<Mutex<()>>,
    /// Nur eine Passwortprüfung zur Zeit: Jede braucht 19 MB, und die Bremse zählt erst danach
    prueft: Arc<tokio::sync::Mutex<()>>,
    file: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoginError {
    Wrong,
    NoPassword,
    /// Zu oft falsch: so viele Sekunden warten
    Wait(u64),
}

/// Die Änderung ließ sich nicht speichern: Es gilt weiter, was vorher galt
#[derive(Debug)]
pub struct NichtGespeichert(pub std::io::Error);

impl std::fmt::Display for NichtGespeichert {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "nicht gespeichert: {}", self.0)
    }
}

impl std::error::Error for NichtGespeichert {}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Zufälliges Token, 32 Bytes als Hex
pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("Zufallszahlen des Systems");
    hex(&bytes)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

/// Vergleich, dessen Dauer nicht vom Inhalt abhängt
pub fn same(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Das CSRF-Token einer Sitzung (die Seite schickt es bei jeder Änderung als Kopfzeile mit)
pub fn csrf_of(session: &str) -> String {
    sha256_hex(&format!("zepobox-csrf:{session}"))
}

fn hash_password(password: &str) -> anyhow::Result<String> {
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|e| anyhow::anyhow!("Zufall: {e}"))?;
    Ok(Argon2::default().hash_password_with_salt(password.as_bytes(), &salt).map_err(|e| anyhow::anyhow!("{e}"))?.to_string())
}

fn verify_password(password: &str, phc: &str) -> bool {
    PasswordHash::new(phc).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

impl Auth {
    /// `file`: wo Passwort-Hash und Sitzungen liegen (None: nur im Speicher, für Tests)
    pub fn load(file: Option<PathBuf>) -> Auth {
        let stored = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str::<Stored>(&t).ok())
            .unwrap_or_default();
        Auth { inner: Arc::new(Mutex::new(Inner { stored, ..Inner::default() })), schreibt: Arc::default(), prueft: Arc::default(), file }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, stored: &Stored) -> std::io::Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        crate::state::write_private(file, &serde_json::to_vec_pretty(stored).map_err(std::io::Error::other)?).inspect_err(|e| log::warn!("auth.json nicht geschrieben: {e}"))
    }

    /// Ändern, was in der Datei steht: erst schreiben, dann gilt es. Geht das Schreiben nicht, bleibt alles, wie es
    /// war (sonst wäre die Änderung nach dem nächsten Start still wieder weg).
    fn aendern<T>(&self, tun: impl FnOnce(&mut Stored) -> T) -> std::io::Result<T> {
        let _schreibt = self.schreibt.lock().unwrap_or_else(|e| e.into_inner());
        let mut neu = self.lock().stored.clone();
        let r = tun(&mut neu);
        self.save(&neu)?;
        self.lock().stored = neu;
        Ok(r)
    }

    /// Wie `aendern`, gilt aber auch, wenn das Schreiben nicht geht: An- und Abmelden müssen auch mit voller oder
    /// defekter Karte gehen (dann eben nur bis zum nächsten Start), auch das eines verlorenen Handys
    fn aendern_trotzdem(&self, tun: impl FnOnce(&mut Stored)) -> std::io::Result<()> {
        let _schreibt = self.schreibt.lock().unwrap_or_else(|e| e.into_inner());
        let mut neu = self.lock().stored.clone();
        tun(&mut neu);
        let r = self.save(&neu);
        self.lock().stored = neu;
        r
    }

    pub fn has_password(&self) -> bool {
        !self.lock().stored.password.is_empty()
    }

    /// Neuer Einmal-Link (ersetzt den alten); gibt das Token zurück
    pub fn magic_link(&self) -> String {
        let token = random_token();
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes).expect("Zufallszahlen des Systems");
        let code = format!("{:06}", u32::from_le_bytes(bytes) % 1_000_000);
        self.lock().magic = Some(Magic { hash: sha256_hex(&token), code, until: Instant::now() + MAGIC_VALID });
        token
    }

    /// Der Code zum Einmal-Link (6 Ziffern; leer: kein Link offen)
    pub fn magic_code(&self) -> String {
        self.lock().magic.as_ref().map(|m| m.code.clone()).unwrap_or_default()
    }

    /// Der Einmal-Link ist zu (QR-Code geschlossen)
    pub fn close_magic_link(&self) {
        self.lock().magic = None;
    }

    /// Einmal-Link einlösen: gibt ein Sitzungs-Token zurück
    pub fn redeem(&self, token: &str) -> Option<String> {
        let mut inner = self.lock();
        let Magic { hash, until, .. } = inner.magic.take()?;
        if Instant::now() > until || !same(&hash, &sha256_hex(token)) {
            // (ein falscher Versuch macht den Link ungültig: kein Raten)
            return None;
        }
        drop(inner);
        Some(self.new_session())
    }

    fn new_session(&self) -> String {
        let token = random_token();
        let now = now_secs();
        let _ = self.aendern_trotzdem(|stored| {
            stored.sessions.retain(|s| now.saturating_sub(s.last_used) < SESSION_DAYS * 86400);
            stored.sessions.sort_by_key(|s| std::cmp::Reverse(s.last_used));
            stored.sessions.truncate(MAX_SESSIONS - 1);
            stored.sessions.push(StoredSession { hash: sha256_hex(&token), created: now, last_used: now, device: String::new() });
        });
        token
    }

    /// Gebremst nach zu vielen falschen Versuchen (Passwort und Code zusammen)?
    fn braked(inner: &Inner) -> Result<(), LoginError> {
        match inner.blocked_until {
            Some(until) if Instant::now() < until => Err(LoginError::Wait((until - Instant::now()).as_secs().max(1))),
            _ => Ok(()),
        }
    }

    fn wrong(&self, what: &str) -> LoginError {
        let mut inner = self.lock();
        inner.failures += 1;
        if inner.failures >= FREE_TRIES {
            let step = (inner.failures - FREE_TRIES).min(5);
            let wait = Duration::from_secs((30u64 << step).min(900));
            inner.blocked_until = Some(Instant::now() + wait);
            log::warn!("Eltern-App: {} falsche Versuche ({what}), Pause {} s", inner.failures, wait.as_secs());
        }
        LoginError::Wrong
    }

    fn right(&self) -> String {
        let mut inner = self.lock();
        inner.failures = 0;
        inner.blocked_until = None;
        drop(inner);
        self.new_session()
    }

    /// Wer ein Passwort prüfen oder setzen will, wartet hier, bis er dran ist (kostet dabei weder Speicher noch einen
    /// Thread)
    pub async fn dran(&self) -> tokio::sync::OwnedMutexGuard<()> {
        self.prueft.clone().lock_owned().await
    }

    /// Anmelden mit Passwort (langsam: Argon2; im Hintergrund-Thread aufrufen, vorher `dran`)
    pub fn login(&self, password: &str) -> Result<String, LoginError> {
        let phc = {
            let inner = self.lock();
            Self::braked(&inner)?;
            inner.stored.password.clone()
        };
        if phc.is_empty() {
            return Err(LoginError::NoPassword);
        }
        if verify_password(password, &phc) {
            return Ok(self.right());
        }
        Err(self.wrong("Passwort"))
    }

    /// Anmelden mit dem Code vom Display (für Handys ohne QR-Scanner); gilt wie der Einmal-Link nur einmal
    pub fn login_code(&self, code: &str) -> Result<String, LoginError> {
        let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        let mut inner = self.lock();
        Self::braked(&inner)?;
        let ok = inner.magic.as_ref().is_some_and(|m| Instant::now() <= m.until && code.len() == 6 && same(&m.code, &code));
        if ok {
            inner.magic = None;
            drop(inner);
            return Ok(self.right());
        }
        drop(inner);
        Err(self.wrong("Code"))
    }

    /// Gilt das Sitzungs-Token? (merkt sich die Benutzung höchstens einmal am Tag, schont die SD-Karte)
    pub fn check(&self, token: &str) -> bool {
        if token.len() != 64 {
            return false;
        }
        let hash = sha256_hex(token);
        let now = now_secs();
        let mut inner = self.lock();
        if inner.stored.open && inner.guests.iter().any(|g| same(g, &hash)) {
            return true;
        }
        let Some(session) = inner.stored.sessions.iter_mut().find(|s| same(&s.hash, &hash)) else { return false };
        if now.saturating_sub(session.last_used) >= SESSION_DAYS * 86400 {
            return false;
        }
        let old = now.saturating_sub(session.last_used) > 86400;
        if old {
            session.last_used = now;
        }
        inner.seen.insert(hash, now);
        drop(inner);
        if old {
            // (nie auf die Karte warten: Schreibt gerade ein anderer, reicht es beim nächsten Mal)
            if let Ok(_schreibt) = self.schreibt.try_lock() {
                let stand = self.lock().stored.clone();
                let _ = self.save(&stand);
            }
        }
        true
    }

    pub fn logout(&self, token: &str) {
        let hash = sha256_hex(token);
        let _ = self.aendern_trotzdem(|stored| stored.sessions.retain(|s| !same(&s.hash, &hash)));
    }

    /// Passwort setzen oder ändern (leer: entfernen). Alle anderen Sitzungen enden.
    pub fn set_password(&self, password: &str, keep_session: &str) -> anyhow::Result<()> {
        let phc = if password.is_empty() {
            String::new()
        } else {
            anyhow::ensure!(password.chars().count() >= MIN_PASSWORD, "Mindestens {MIN_PASSWORD} Zeichen");
            anyhow::ensure!(password.len() <= 200, "Höchstens 200 Zeichen");
            hash_password(password)?
        };
        let keep = sha256_hex(keep_session);
        self.aendern(|stored| {
            stored.password = phc;
            stored.sessions.retain(|s| same(&s.hash, &keep));
        })
        .map_err(NichtGespeichert)?;
        let mut inner = self.lock();
        inner.failures = 0;
        inner.blocked_until = None;
        Ok(())
    }

    /// Alle Geräte abmelden außer diesem
    pub fn logout_others(&self, keep_session: &str) -> std::io::Result<()> {
        let keep = sha256_hex(keep_session);
        self.aendern_trotzdem(|stored| stored.sessions.retain(|s| same(&s.hash, &keep)))
    }

    /// Das Gerät zu einer neuen Sitzung (aus der Kennung des Browsers)
    pub fn set_device(&self, token: &str, agent: &str) {
        let (hash, device) = (sha256_hex(token), device_name(agent));
        if device.is_empty() || !self.lock().stored.sessions.iter().any(|s| same(&s.hash, &hash) && s.device != device) {
            return;
        }
        let _ = self.aendern_trotzdem(|stored| {
            if let Some(s) = stored.sessions.iter_mut().find(|s| same(&s.hash, &hash)) {
                s.device = device;
            }
        });
    }

    /// Angemeldete Geräte, das zuletzt benutzte zuerst
    pub fn devices(&self, token: &str) -> Vec<DeviceInfo> {
        let own = sha256_hex(token);
        let now = now_secs();
        let inner = self.lock();
        let mut list: Vec<DeviceInfo> = inner
            .stored
            .sessions
            .iter()
            .filter(|s| now.saturating_sub(s.last_used) < SESSION_DAYS * 86400)
            .map(|s| DeviceInfo {
                id: s.hash[..16.min(s.hash.len())].to_string(),
                device: s.device.clone(),
                created: s.created,
                last_used: inner.seen.get(&s.hash).copied().unwrap_or(0).max(s.last_used),
                current: same(&s.hash, &own),
            })
            .collect();
        list.sort_by_key(|d| (!d.current, std::cmp::Reverse(d.last_used)));
        list
    }

    /// Ein anderes Gerät abmelden (false: dieses Gerät ist nicht mehr angemeldet)
    pub fn logout_device(&self, id: &str) -> std::io::Result<bool> {
        let gemeint = |s: &StoredSession| id.len() == 16 && s.hash.starts_with(id);
        if !self.lock().stored.sessions.iter().any(gemeint) {
            return Ok(false);
        }
        self.aendern_trotzdem(|stored| stored.sessions.retain(|s| !gemeint(s)))?;
        Ok(true)
    }

    /// Wirklich angemeldet (kein Gast)? Nach `check` fragen
    pub fn angemeldet(&self, token: &str) -> bool {
        let hash = sha256_hex(token);
        self.lock().stored.sessions.iter().any(|s| same(&s.hash, &hash))
    }

    /// Ohne Anmeldung offen („Anmeldung verlangen“ aus)?
    pub fn is_open(&self) -> bool {
        self.lock().stored.open
    }

    pub fn set_open(&self, open: bool) -> std::io::Result<()> {
        // (öffnen erst, wenn es gespeichert ist; wieder verlangen gilt sofort)
        let r = if open { self.aendern(|stored| stored.open = true) } else { self.aendern_trotzdem(|stored| stored.open = false) };
        if r.is_ok() || !open {
            self.lock().guests.clear();
        }
        r
    }

    /// Sitzung ohne Anmeldung (nur, wenn die Eltern das so eingestellt haben)
    pub fn guest(&self) -> Option<String> {
        let mut inner = self.lock();
        if !inner.stored.open {
            return None;
        }
        let token = random_token();
        if inner.guests.len() >= MAX_SESSIONS {
            inner.guests.remove(0);
        }
        inner.guests.push(sha256_hex(&token));
        Some(token)
    }

    pub fn session_count(&self) -> usize {
        self.lock().stored.sessions.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Hash, den argon2 0.5 geschrieben hat (erfundenes Passwort): Nach einem Update der Bibliothek muss er
    /// weiter gelten, sonst kommen Eltern mit Passwort nicht mehr hinein
    #[test]
    fn alter_hash_gilt_weiter() {
        let alt = "$argon2id$v=19$m=19456,t=2,p=1$Za3vRw3yt6oThy0nK3bZ5g$MtF9odCWf0aoJBKnrkqYNa+444AhkK5Q1jTtr0ACxzw";
        assert!(verify_password("Erfundenes-Testwort-42", alt));
        assert!(!verify_password("Erfundenes-Testwort-43", alt));
        let neu = hash_password("Erfundenes-Testwort-42").unwrap();
        assert!(neu.starts_with("$argon2id$v=19$") && verify_password("Erfundenes-Testwort-42", &neu));
    }

    #[test]
    fn magic_link_once() {
        let auth = Auth::load(None);
        assert!(auth.redeem("x").is_none());
        let token = auth.magic_link();
        assert!(auth.redeem(&random_token()).is_none(), "falsches Token");
        assert!(auth.redeem(&token).is_none(), "nach einem falschen Versuch ist der Link verbraucht");
        let token = auth.magic_link();
        let session = auth.redeem(&token).expect("gilt");
        assert!(auth.check(&session));
        assert!(auth.redeem(&token).is_none(), "nur einmal");
        assert!(!auth.check(&random_token()));
        assert!(!auth.check(""));
        auth.logout(&session);
        assert!(!auth.check(&session));
    }

    #[test]
    fn code_once_and_braked() {
        let auth = Auth::load(None);
        assert_eq!(auth.login_code("123456"), Err(LoginError::Wrong), "kein Link offen");
        let token = auth.magic_link();
        let code = auth.magic_code();
        assert!(code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()));
        let wrong = if code == "000000" { "000001" } else { "000000" };
        assert_eq!(auth.login_code(wrong), Err(LoginError::Wrong));
        // mit Leerzeichen wie am Display („482 913“)
        let session = auth.login_code(&format!("{} {}", &code[..3], &code[3..])).expect("gilt");
        assert!(auth.check(&session));
        assert!(auth.redeem(&token).is_none(), "Link und Code gelten zusammen nur einmal");
        assert_eq!(auth.magic_code(), "");
        // zu viele falsche Versuche: Pause
        auth.magic_link();
        let code = auth.magic_code();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..FREE_TRIES {
            let _ = auth.login_code(wrong);
        }
        assert!(matches!(auth.login_code(&code), Err(LoginError::Wait(_))));
    }

    #[test]
    fn devices_and_open_door() {
        assert_eq!(device_name("Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) Version/19.0 Mobile/15E148 Safari/604.1"), "iPhone · Safari");
        assert_eq!(device_name("Mozilla/5.0 (Windows NT 10.0; Win64) Chrome/140.0 Safari/537.36 Edg/140.0"), "Windows-PC · Edge");
        assert_eq!(device_name("curl/8"), "");
        let auth = Auth::load(None);
        let a = auth.redeem(&auth.magic_link()).unwrap();
        let b = auth.redeem(&auth.magic_link()).unwrap();
        auth.set_device(&b, "Mozilla/5.0 (Linux; Android 16) Chrome/140.0 Mobile Safari/537.36");
        let list = auth.devices(&a);
        assert_eq!((list.len(), list[0].current, list[1].device.as_str()), (2, true, "Android · Chrome"));
        assert!(!auth.logout_device("").unwrap() && !auth.logout_device("abc").unwrap());
        assert!(auth.logout_device(&list[1].id).unwrap());
        assert!(auth.check(&a) && !auth.check(&b));
        // ohne Anmeldung: nur, solange die Eltern es so eingestellt haben
        assert!(auth.guest().is_none());
        auth.set_open(true).unwrap();
        let g = auth.guest().unwrap();
        assert!(auth.check(&g));
        auth.set_open(false).unwrap();
        assert!(!auth.check(&g) && auth.check(&a));
    }

    #[test]
    fn closed_link_is_gone() {
        let auth = Auth::load(None);
        let token = auth.magic_link();
        auth.close_magic_link();
        assert!(auth.redeem(&token).is_none());
    }

    #[test]
    fn password_and_brake() {
        let auth = Auth::load(None);
        assert_eq!(auth.login("egal"), Err(LoginError::NoPassword));
        let session = auth.redeem(&auth.magic_link()).unwrap();
        assert!(auth.set_password("kurz", &session).is_err());
        auth.set_password("geheimes-wort", &session).unwrap();
        assert!(auth.check(&session), "die eigene Sitzung bleibt");
        let other = auth.login("geheimes-wort").unwrap();
        assert!(auth.check(&other));
        for _ in 0..FREE_TRIES {
            assert_eq!(auth.login("falsch"), Err(LoginError::Wrong));
        }
        assert!(matches!(auth.login("geheimes-wort"), Err(LoginError::Wait(_))), "auch das richtige wartet");
        auth.set_password("anderes-wort", &session).unwrap();
        assert!(!auth.check(&other), "andere Geräte sind abgemeldet");
        assert!(auth.has_password());
        auth.set_password("", &session).unwrap();
        assert!(!auth.has_password());
    }

    /// Karte voll oder defekt: Nichts wird als gespeichert gemeldet, und es gilt weiter, was vorher galt. Anmelden geht
    /// trotzdem
    #[test]
    fn nicht_gespeichert_heisst_nicht_geaendert() {
        let dir = std::env::temp_dir().join(format!("zepobox-auth-voll-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("auth.json");
        let auth = Auth::load(Some(file.clone()));
        let session = auth.redeem(&auth.magic_link()).unwrap();
        auth.set_password("geheimes-wort", &session).unwrap();
        let other = auth.login("geheimes-wort").unwrap();
        let vorher = std::fs::read(&file).unwrap();
        // (ein Ordner an der Stelle der Zwischendatei: Schreiben geht nicht)
        let sperre = file.with_extension("neu");
        std::fs::create_dir_all(sperre.join("x")).unwrap();
        assert!(auth.set_password("anderes-wort", &session).unwrap_err().is::<NichtGespeichert>());
        assert!(auth.set_password("", &session).unwrap_err().is::<NichtGespeichert>());
        let id = auth.devices(&session).iter().find(|d| !d.current).unwrap().id.clone();
        assert!(auth.logout_device(&id).is_err());
        assert!(!auth.check(&other), "ein verlorenes Handy ist trotzdem gleich draußen");
        assert!(auth.set_open(true).is_err() && !auth.is_open());
        assert_eq!(std::fs::read(&file).unwrap(), vorher);
        assert_eq!(auth.login("anderes-wort"), Err(LoginError::Wrong));
        let neu = auth.login("geheimes-wort").expect("Anmelden geht auch jetzt");
        assert!(auth.check(&neu));
        assert!(auth.logout_others(&session).is_err() && !auth.check(&neu) && auth.check(&session));
        let neu = auth.login("geheimes-wort").unwrap();
        auth.logout(&neu);
        assert!(!auth.check(&neu), "Abmelden auch");
        // die Karte geht wieder: nun gilt es, auch nach einem Neustart
        std::fs::remove_dir_all(&sperre).unwrap();
        auth.set_password("anderes-wort", &session).unwrap();
        let danach = Auth::load(Some(file));
        assert!(danach.login("anderes-wort").is_ok() && danach.check(&session) && !danach.check(&other));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn csrf_and_compare() {
        assert_ne!(csrf_of("a"), csrf_of("b"));
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "ab"));
        assert_eq!(random_token().len(), 64);
    }
}
