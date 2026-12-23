//! Freigabe für den Poweruser-Modus: Nur wer den privaten Schlüssel des Entwicklers hat, kann eine Box dorthin
//! schalten. Konzept: docs/poweruser-konzept.md
//!
//! - In jeder ZePoBox steckt nur der **öffentliche** Schlüssel (`entwickler-schluessel.txt`). Er kann prüfen, nicht
//!   freigeben. Fehlt er, ist der Modus überall gesperrt.
//! - Eine Freigabe gilt für **eine** Box (Kennung aus Karte und Gerät), höchstens 30 Tage, und muss frisch sein.
//! - Geprüft wird zweimal: von der Eltern-Seite und noch einmal vom Dienst mit root-Rechten (packaging/poweruser.sh),
//!   der dem Programm der Box nicht glaubt.
//!
//! ```text
//! zepobox --entwickler-schluessel DATEI                    Schlüsselpaar erzeugen (fragt ein Passwort)
//! zepobox --entwickler-freigabe DATEI KENNUNG ZAHL TAGE    Freigabe ausstellen (am PC)
//! zepobox --entwickler-pruefen DATEI [--neu]               Gilt die Freigabe hier? (Ende 0 = ja)
//! ```

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use age::secrecy::SecretString;
use anyhow::Context;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

use crate::auth::{hex, random_token, sha256_hex};

const SCHLUESSEL_DATEI: &str = include_str!("entwickler-schluessel.txt");
/// Hier liegt die geprüfte Freigabe, solange der Modus an ist (schreiben kann dort nur root)
pub const AKTIV: &str = "/etc/zepobox/poweruser.json";
/// Länger gilt keine Freigabe
pub const MAX_TAGE: u64 = 30;
/// So alt darf eine Freigabe beim Einschalten höchstens sein
const FRISCH: u64 = 3600;
/// So lange gilt die Zufallszahl, die die Box für eine Freigabe nennt
const ZAHL_GILT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Freigabe {
    /// Kennung der Box
    pub kennung: String,
    /// Zufallszahl der Box (einmal gültig)
    pub zahl: String,
    /// Ausgestellt und gültig bis (Sekunden seit 1970)
    pub von: u64,
    pub bis: u64,
    /// Signatur über alles darüber
    pub signatur: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Abgelehnt {
    /// In diesem Programm steckt kein Schlüssel
    Gesperrt,
    Signatur,
    AndereBox,
    Abgelaufen,
}

fn ist_hex(t: &str, laenge: usize) -> bool {
    t.len() == laenge && t.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn aus_hex(t: &str) -> Option<Vec<u8>> {
    if !t.len().is_multiple_of(2) || !ist_hex(t, t.len()) {
        return None;
    }
    (0..t.len()).step_by(2).map(|i| u8::from_str_radix(&t[i..i + 2], 16).ok()).collect()
}

fn schluessel_aus(text: &str) -> Option<Vec<u8>> {
    text.lines().map(str::trim).find(|z| ist_hex(z, 64)).and_then(aus_hex)
}

/// Steckt der Schlüssel des Entwicklers in diesem Programm?
pub fn moeglich() -> bool {
    schluessel_aus(SCHLUESSEL_DATEI).is_some()
}

impl Freigabe {
    fn text(&self) -> String {
        format!("zepobox-poweruser-1|{}|{}|{}|{}", self.kennung, self.zahl, self.von, self.bis)
    }

    fn ausstellen(paar: &Ed25519KeyPair, kennung: &str, zahl: &str, von: u64, tage: u64) -> Freigabe {
        let mut f = Freigabe { kennung: kennung.into(), zahl: zahl.into(), von, bis: von + tage.clamp(1, MAX_TAGE) * 86_400, signatur: String::new() };
        f.signatur = hex(paar.sign(f.text().as_bytes()).as_ref());
        f
    }

    /// Gilt sie auf dieser Box und jetzt? `neu`: beim Einschalten, dann muss sie frisch sein
    fn pruefen_mit(&self, oeffentlich: Option<&[u8]>, kennung: Option<&str>, jetzt: u64, neu: bool) -> Result<(), Abgelehnt> {
        let schluessel = oeffentlich.ok_or(Abgelehnt::Gesperrt)?;
        let signatur = aus_hex(&self.signatur).ok_or(Abgelehnt::Signatur)?;
        UnparsedPublicKey::new(&ED25519, schluessel).verify(self.text().as_bytes(), &signatur).map_err(|_| Abgelehnt::Signatur)?;
        if kennung != Some(self.kennung.as_str()) {
            return Err(Abgelehnt::AndereBox);
        }
        // (der Raspberry Pi hat keine Uhr mit Batterie: Vor dem ersten Abgleich mit dem Internet geht sie nach. Das
        // darf eine laufende Freigabe nicht beenden; eine neue braucht eine richtige Uhr)
        let zu_lang = self.bis <= self.von || self.bis - self.von > MAX_TAGE * 86_400;
        let nicht_frisch = neu && jetzt.abs_diff(self.von) > FRISCH;
        if zu_lang || jetzt >= self.bis || nicht_frisch {
            return Err(Abgelehnt::Abgelaufen);
        }
        Ok(())
    }

    pub fn pruefen(&self, neu: bool) -> Result<(), Abgelehnt> {
        self.pruefen_mit(schluessel_aus(SCHLUESSEL_DATEI).as_deref(), kennung().as_deref(), crate::state::now_secs(), neu)
    }

    pub fn laden(pfad: &Path) -> Option<Freigabe> {
        serde_json::from_str(&std::fs::read_to_string(pfad).ok()?).ok()
    }
}

/// Kennung dieser Box: aus der Nummer des Systems (je SD-Karte) und der Seriennummer des Raspberry Pi. So gilt eine
/// Freigabe weder für eine kopierte Karte in einem anderen Gerät noch für eine andere Karte im selben. Nur der Hash
/// verlässt die Box, die Nummern selbst nie.
pub fn kennung() -> Option<String> {
    let system = std::fs::read_to_string("/etc/machine-id").ok()?;
    let geraet = std::fs::read("/proc/device-tree/serial-number").unwrap_or_default();
    kennung_aus(&system, &geraet)
}

fn kennung_aus(system: &str, geraet: &[u8]) -> Option<String> {
    let system = system.trim();
    if !ist_hex(system, 32) {
        return None;
    }
    let geraet: String = geraet.iter().filter(|b| b.is_ascii_alphanumeric()).map(|b| *b as char).collect();
    Some(sha256_hex(&format!("zepobox-entwickler-1|{system}|{geraet}")).chars().take(32).collect())
}

/// Ist der Poweruser-Modus auf dieser Box an und gilt die Freigabe noch?
pub fn aktiv() -> bool {
    Freigabe::laden(Path::new(AKTIV)).is_some_and(|f| f.pruefen(false).is_ok())
}

/// Läuft diese Box gerade mit den Testdaten (auch wenn die Freigabe schon abgelaufen ist)? Dann führt „Update“ zurück
pub fn eingeschaltet() -> bool {
    Path::new(AKTIV).exists()
}

/// Testet sich diese Box jetzt selbst? Braucht dreierlei: das Testprogramm (steckt nie im normalen Paket), den Ordner
/// mit den Testdaten (die Datei `poweruser` legt nur poweruser.sh an) und eine gültige Freigabe. Am PC mit
/// Ersatz-Abspielern statt der Freigabe die Umgebungsvariable ZEPOBOX_POWERUSER.
pub fn testet(config: &crate::config::Config) -> bool {
    cfg!(feature = "poweruser")
        && config.data_dir.join("poweruser").is_file()
        && (aktiv() || (config.simulate && std::env::var_os("ZEPOBOX_POWERUSER").is_some()))
}

static ZAHL: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// Neue Zufallszahl für eine Freigabe
pub fn neue_zahl() -> String {
    let zahl: String = random_token().chars().take(32).collect();
    *ZAHL.lock().unwrap_or_else(|e| e.into_inner()) = Some((zahl.clone(), Instant::now()));
    zahl
}

/// Ist das die zuletzt genannte Zahl? Danach gilt sie nicht mehr
pub fn zahl_einloesen(zahl: &str) -> bool {
    let offen = ZAHL.lock().unwrap_or_else(|e| e.into_inner()).take();
    offen.is_some_and(|(z, seit)| seit.elapsed() < ZAHL_GILT && crate::auth::same(&z, zahl))
}

// ---------- Am PC ----------

fn paar_erzeugen() -> anyhow::Result<(Vec<u8>, Ed25519KeyPair)> {
    let roh = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).map_err(|_| anyhow::anyhow!("Schlüssel erzeugen"))?;
    let paar = Ed25519KeyPair::from_pkcs8(roh.as_ref()).map_err(|e| anyhow::anyhow!("Schlüssel: {e}"))?;
    Ok((roh.as_ref().to_vec(), paar))
}

pub fn schluessel_erzeugen(pfad: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(!pfad.exists(), "{} gibt es schon – nicht überschreiben", pfad.display());
    if let Some(ordner) = pfad.parent().filter(|o| !o.as_os_str().is_empty()) {
        std::fs::create_dir_all(ordner).with_context(|| format!("Ordner {} anlegen", ordner.display()))?;
    }
    eprintln!("Neuer Entwickler-Schlüssel. Wer ihn und das Passwort hat, kann Boxen in den Poweruser-Modus schalten.");
    let pw = rpassword::prompt_password("Passwort (mind. 12 Zeichen): ")?;
    anyhow::ensure!(pw.chars().count() >= 12, "Das Passwort ist zu kurz");
    let pw2 = rpassword::prompt_password("Passwort wiederholen: ")?;
    anyhow::ensure!(pw == pw2, "Die Passwörter sind verschieden");
    let (roh, paar) = paar_erzeugen()?;
    let geheim = age::encrypt(&age::scrypt::Recipient::new(SecretString::from(pw)), &roh).map_err(|e| anyhow::anyhow!("{e}"))?;
    std::fs::write(pfad, geheim).with_context(|| format!("{} schreiben", pfad.display()))?;
    eprintln!("Gespeichert: {}\nBitte eine Sicherung offline ablegen. Nie ins Repository.", pfad.display());
    // (nur der öffentliche Schlüssel auf der normalen Ausgabe: tools/poweruser.ps1 trägt ihn ein)
    println!("{}", hex(paar.public_key().as_ref()));
    Ok(())
}

pub fn freigabe_ausstellen(args: &[String]) -> anyhow::Result<()> {
    let [datei, kennung, zahl, tage] = args else { anyhow::bail!("Aufruf: zepobox --entwickler-freigabe DATEI KENNUNG ZAHL TAGE") };
    anyhow::ensure!(ist_hex(kennung, 32) && ist_hex(zahl, 32), "Kennung oder Zahl der Box passt nicht");
    let tage: u64 = tage.parse().ok().filter(|t| (1..=MAX_TAGE).contains(t)).ok_or_else(|| anyhow::anyhow!("Tage: 1 bis {MAX_TAGE}"))?;
    let geheim = std::fs::read(datei).with_context(|| datei.clone())?;
    let pw = rpassword::prompt_password("Passwort des Entwickler-Schlüssels: ")?;
    let roh = age::decrypt(&age::scrypt::Identity::new(SecretString::from(pw)), &geheim).map_err(|_| anyhow::anyhow!("Passwort falsch oder Datei beschädigt"))?;
    let paar = Ed25519KeyPair::from_pkcs8(&roh).map_err(|e| anyhow::anyhow!("Schlüssel: {e}"))?;
    println!("{}", serde_json::to_string(&Freigabe::ausstellen(&paar, kennung, zahl, crate::state::now_secs(), tage))?);
    Ok(())
}

/// Für poweruser.sh (läuft als root)
pub fn pruefen_befehl(args: &[String]) -> anyhow::Result<()> {
    let datei = args.first().ok_or_else(|| anyhow::anyhow!("Aufruf: zepobox --entwickler-pruefen DATEI [--neu]"))?;
    let f = Freigabe::laden(Path::new(datei)).ok_or_else(|| anyhow::anyhow!("Keine lesbare Freigabe"))?;
    f.pruefen(args.iter().any(|a| a == "--neu")).map_err(|e| anyhow::anyhow!("Freigabe gilt nicht: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: &str = "00112233445566778899aabbccddeeff";
    const ZAHL: &str = "ffeeddccbbaa99887766554433221100";
    const T: u64 = 1_800_000_000;

    #[test]
    fn nur_der_entwickler_nur_diese_box_nur_eine_zeit() {
        let (_, paar) = paar_erzeugen().unwrap();
        let oeffentlich = paar.public_key().as_ref().to_vec();
        let f = Freigabe::ausstellen(&paar, BOX, ZAHL, T, 14);
        let pruefe = |f: &Freigabe, k: Option<&[u8]>, kennung: Option<&str>, jetzt, neu| f.pruefen_mit(k, kennung, jetzt, neu);
        assert_eq!(pruefe(&f, Some(&oeffentlich), Some(BOX), T + 60, true), Ok(()));
        // kein Schlüssel im Programm: überall gesperrt
        assert_eq!(pruefe(&f, None, Some(BOX), T, true), Err(Abgelehnt::Gesperrt));
        // jemand anderes hat unterschrieben
        let (_, fremd) = paar_erzeugen().unwrap();
        assert_eq!(pruefe(&Freigabe::ausstellen(&fremd, BOX, ZAHL, T, 14), Some(&oeffentlich), Some(BOX), T, true), Err(Abgelehnt::Signatur));
        // von Hand verlängert oder umgeschrieben
        assert_eq!(pruefe(&Freigabe { bis: f.bis + 86_400, ..f.clone() }, Some(&oeffentlich), Some(BOX), T, true), Err(Abgelehnt::Signatur));
        let andere = "a".repeat(32);
        assert_eq!(pruefe(&Freigabe { kennung: andere.clone(), ..f.clone() }, Some(&oeffentlich), Some(&andere), T, true), Err(Abgelehnt::Signatur));
        // die Box eines Freundes, kopierte Karte, Box ohne Kennung
        assert_eq!(pruefe(&f, Some(&oeffentlich), Some(&andere), T, false), Err(Abgelehnt::AndereBox));
        assert_eq!(pruefe(&f, Some(&oeffentlich), None, T, false), Err(Abgelehnt::AndereBox));
        // eine alte Freigabe schaltet nichts mehr ein, eine laufende gilt bis zum Ende
        assert_eq!(pruefe(&f, Some(&oeffentlich), Some(BOX), T + 2 * FRISCH, true), Err(Abgelehnt::Abgelaufen));
        assert_eq!(pruefe(&f, Some(&oeffentlich), Some(BOX), T + 13 * 86_400, false), Ok(()));
        assert_eq!(pruefe(&f, Some(&oeffentlich), Some(BOX), T + 14 * 86_400, false), Err(Abgelehnt::Abgelaufen));
        // Uhr nach dem Einschalten noch von gestern: läuft weiter
        assert_eq!(pruefe(&f, Some(&oeffentlich), Some(BOX), T - 86_400, false), Ok(()));
        // höchstens 30 Tage
        assert_eq!(Freigabe::ausstellen(&paar, BOX, ZAHL, T, 999).bis, T + MAX_TAGE * 86_400);
    }

    #[test]
    fn kennung_je_karte_und_geraet() {
        let a = kennung_aus("0123456789abcdef0123456789abcdef\n", b"100000001234abcd\0").unwrap();
        assert!(ist_hex(&a, 32));
        assert_ne!(Some(&a), kennung_aus("0123456789abcdef0123456789abcdef", b"10000000ffffffff").as_ref());
        assert_ne!(Some(&a), kennung_aus("1123456789abcdef0123456789abcdef", b"100000001234abcd").as_ref());
        assert_eq!(kennung_aus("", b"100000001234abcd"), None);
        assert_eq!(kennung_aus("uninitialized", b""), None);
    }

    #[test]
    fn schluessel_datei() {
        assert_eq!(schluessel_aus("# nur Text\n"), None);
        assert_eq!(schluessel_aus(&format!("# x\n{}\n", "ab".repeat(32))).unwrap().len(), 32);
        assert_eq!(schluessel_aus(&"ab".repeat(31)), None);
    }

    #[test]
    fn zahl_gilt_einmal() {
        let z = neue_zahl();
        assert!(!zahl_einloesen("falsch"));
        assert!(!zahl_einloesen(&z), "ein falscher Versuch macht sie ungültig");
        let z = neue_zahl();
        assert!(zahl_einloesen(&z) && !zahl_einloesen(&z));
    }
}
