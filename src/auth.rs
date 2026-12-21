//! Anmeldung an der Eltern-Seite.
//!
//! - **Einmal-Link vom Display** (wie der „Eltern-WebApp“-QR-Code der MuPiBox): gilt 60 Sekunden und nur einmal.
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

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAGIC_VALID: Duration = Duration::from_secs(60);
const SESSION_DAYS: u64 = 180;
const MAX_SESSIONS: usize = 20;
const FREE_TRIES: u32 = 5;
pub const MIN_PASSWORD: usize = 6;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Stored {
    /// Argon2-Hash im PHC-Format (leer: kein Passwort gesetzt)
    #[serde(default)]
    password: String,
    #[serde(default)]
    sessions: Vec<StoredSession>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSession {
    /// SHA-256 des Tokens (hex)
    hash: String,
    created: u64,
    last_used: u64,
}

#[derive(Default)]
struct Inner {
    stored: Stored,
    magic: Option<(String, Instant)>,
    failures: u32,
    blocked_until: Option<Instant>,
}

#[derive(Clone)]
pub struct Auth {
    inner: Arc<Mutex<Inner>>,
    file: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoginError {
    Wrong,
    NoPassword,
    /// Zu oft falsch: so viele Sekunden warten
    Wait(u64),
}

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
    let salt = SaltString::encode_b64(&salt).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(Argon2::default().hash_password(password.as_bytes(), &salt).map_err(|e| anyhow::anyhow!("{e}"))?.to_string())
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
        Auth { inner: Arc::new(Mutex::new(Inner { stored, ..Inner::default() })), file }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, stored: &Stored) {
        let Some(file) = &self.file else { return };
        let text = serde_json::to_string_pretty(stored).unwrap_or_default();
        if let Err(e) = crate::state::write_private(file, text.as_bytes()) {
            log::warn!("auth.json nicht geschrieben: {e}");
        }
    }

    pub fn has_password(&self) -> bool {
        !self.lock().stored.password.is_empty()
    }

    /// Neuer Einmal-Link (ersetzt den alten); gibt das Token zurück
    pub fn magic_link(&self) -> String {
        let token = random_token();
        self.lock().magic = Some((sha256_hex(&token), Instant::now() + MAGIC_VALID));
        token
    }

    /// Der Einmal-Link ist zu (QR-Code geschlossen)
    pub fn close_magic_link(&self) {
        self.lock().magic = None;
    }

    /// Einmal-Link einlösen: gibt ein Sitzungs-Token zurück
    pub fn redeem(&self, token: &str) -> Option<String> {
        let mut inner = self.lock();
        let (hash, until) = inner.magic.take()?;
        if Instant::now() > until || !same(&hash, &sha256_hex(token)) {
            // (ein falscher Versuch macht den Link ungültig: kein Raten)
            return None;
        }
        drop(inner);
        Some(self.new_session())
    }

    fn new_session(&self) -> String {
        let token = random_token();
        let mut inner = self.lock();
        let now = now_secs();
        inner.stored.sessions.retain(|s| now.saturating_sub(s.last_used) < SESSION_DAYS * 86400);
        inner.stored.sessions.sort_by_key(|s| std::cmp::Reverse(s.last_used));
        inner.stored.sessions.truncate(MAX_SESSIONS - 1);
        inner.stored.sessions.push(StoredSession { hash: sha256_hex(&token), created: now, last_used: now });
        let stored = inner.stored.clone();
        drop(inner);
        self.save(&stored);
        token
    }

    /// Anmelden mit Passwort (langsam: Argon2; im Hintergrund-Thread aufrufen)
    pub fn login(&self, password: &str) -> Result<String, LoginError> {
        let phc = {
            let inner = self.lock();
            if let Some(until) = inner.blocked_until {
                let now = Instant::now();
                if now < until {
                    return Err(LoginError::Wait((until - now).as_secs().max(1)));
                }
            }
            inner.stored.password.clone()
        };
        if phc.is_empty() {
            return Err(LoginError::NoPassword);
        }
        if verify_password(password, &phc) {
            let mut inner = self.lock();
            inner.failures = 0;
            inner.blocked_until = None;
            drop(inner);
            return Ok(self.new_session());
        }
        let mut inner = self.lock();
        inner.failures += 1;
        if inner.failures >= FREE_TRIES {
            let step = (inner.failures - FREE_TRIES).min(5);
            let wait = Duration::from_secs((30u64 << step).min(900));
            inner.blocked_until = Some(Instant::now() + wait);
            log::warn!("Eltern-Seite: {} falsche Passwörter, Pause {} s", inner.failures, wait.as_secs());
        }
        Err(LoginError::Wrong)
    }

    /// Gilt das Sitzungs-Token? (merkt sich die Benutzung höchstens einmal am Tag, schont die SD-Karte)
    pub fn check(&self, token: &str) -> bool {
        if token.len() != 64 {
            return false;
        }
        let hash = sha256_hex(token);
        let now = now_secs();
        let mut inner = self.lock();
        let Some(session) = inner.stored.sessions.iter_mut().find(|s| same(&s.hash, &hash)) else { return false };
        if now.saturating_sub(session.last_used) >= SESSION_DAYS * 86400 {
            return false;
        }
        if now.saturating_sub(session.last_used) > 86400 {
            session.last_used = now;
            let stored = inner.stored.clone();
            drop(inner);
            self.save(&stored);
        }
        true
    }

    pub fn logout(&self, token: &str) {
        let hash = sha256_hex(token);
        let mut inner = self.lock();
        inner.stored.sessions.retain(|s| !same(&s.hash, &hash));
        let stored = inner.stored.clone();
        drop(inner);
        self.save(&stored);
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
        let mut inner = self.lock();
        inner.stored.password = phc;
        inner.stored.sessions.retain(|s| same(&s.hash, &keep));
        inner.failures = 0;
        inner.blocked_until = None;
        let stored = inner.stored.clone();
        drop(inner);
        self.save(&stored);
        Ok(())
    }

    /// Alle Geräte abmelden außer diesem
    pub fn logout_others(&self, keep_session: &str) {
        let keep = sha256_hex(keep_session);
        let mut inner = self.lock();
        inner.stored.sessions.retain(|s| same(&s.hash, &keep));
        let stored = inner.stored.clone();
        drop(inner);
        self.save(&stored);
    }

    pub fn session_count(&self) -> usize {
        self.lock().stored.sessions.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn csrf_and_compare() {
        assert_ne!(csrf_of("a"), csrf_of("b"));
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "ab"));
        assert_eq!(random_token().len(), 64);
    }
}
