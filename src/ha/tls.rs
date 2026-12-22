//! Die TLS-Identität der Home-Assistant-Schnittstelle (wie `ha_tls.sh` im MuPiBox-Fork, aber ohne root und openssl):
//!
//! - Eine eigene kleine Zertifizierungsstelle der Box (`ca.key`/`ca.crt`), einmal erzeugt. Home Assistant holt ihr
//!   Zertifikat nach dem ersten Kontakt über `/api/ha/v1/tls/ca` und prüft danach jede Verbindung damit.
//! - Ein eigener Schlüssel für den Server (`tls.key`), einmal erzeugt und nie ersetzt: Home Assistant prüft beim
//!   Koppeln seinen Fingerabdruck (SHA-256 der SubjectPublicKeyInfo), den die Eltern-Seite und das Display zeigen.
//! - Das Server-Zertifikat (`tls.crt`) wird mit demselben Schlüssel neu ausgestellt, wenn die Box eine neue Adresse
//!   hat oder es älter als 300 Tage ist – die Kopplung bleibt dabei bestehen.
//!
//! Alles liegt im Datenordner unter `ha/` (Ordner 0700, Schlüssel 0600).

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use anyhow::Context;
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType, ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, NameConstraints, PublicKeyData, SanType, SerialNumber,
};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::auth::hex;
use crate::state::{now_secs, write_atomic, write_private};

/// So lange gilt ein Server-Zertifikat (wie im Fork; Browser lassen höchstens 398 Tage zu)
const CERT_DAYS: i64 = 397;
/// Nach so vielen Tagen gibt es ein neues (mit demselben Schlüssel)
const RENEW_AFTER_DAYS: u64 = 300;
/// Die Zertifizierungsstelle gilt 20 Jahre
const CA_DAYS: i64 = 20 * 365;

/// Was zum ausgestellten Zertifikat gemerkt wird (so muss es nicht gelesen werden)
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
struct Issued {
    names: Vec<String>,
    issued: u64,
}

/// Wofür das Zertifikat ist. Jede Aufgabe hat ihre eigene Zertifizierungsstelle in ihrem eigenen Ordner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    HomeAssistant,
    /// Eltern-Seite: Diese Zertifizierungsstelle installieren Eltern auf ihrem Handy, darum gilt sie nur im Heimnetz
    Parents,
}

pub struct Identity {
    purpose: Purpose,
    dir: PathBuf,
    ca_key: KeyPair,
    ca_pem: String,
    key: KeyPair,
    /// SHA-256 der SubjectPublicKeyInfo des Server-Schlüssels, 64 Zeichen klein
    pub fingerprint: String,
    issued: RwLock<Issued>,
    resolver: Arc<Resolver>,
}

/// Liefert rustls das jeweils aktuelle Zertifikat (ein neues wird ohne Neustart übernommen)
#[derive(Debug)]
pub struct Resolver(RwLock<Arc<CertifiedKey>>);

impl ResolvesServerCert for Resolver {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.0.read().ok().map(|k| k.clone())
    }
}

/// Kryptografie von *ring*: klein und ohne cmake zu bauen. (rustls rät inzwischen zu aws-lc-rs wegen
/// Post-Quanten-Schlüsseltausch; im Heimnetz zwischen Box und Home Assistant ist ECDHE mit TLS 1.3/1.2 genug.)
#[allow(deprecated)]
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Fingerabdruck in Vierergruppen zum Lesen: „45c7 a08f d909 …“
pub fn grouped(fingerprint: &str) -> String {
    fingerprint.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
}

fn spki_sha256(key: &KeyPair) -> String {
    hex(&Sha256::digest(key.subject_public_key_info()))
}

/// Gültig ab gestern bis `days` Tage ab heute (UTC)
pub(crate) fn set_validity(p: &mut CertificateParams, days: i64) {
    let today = now_secs() as i64 / 86_400;
    let (y, m, d) = crate::web::civil_from_days(today - 1);
    p.not_before = rcgen::date_time_ymd(y as i32, m as u8, d as u8);
    let (y, m, d) = crate::web::civil_from_days(today + days);
    p.not_after = rcgen::date_time_ymd(y as i32, m as u8, d as u8);
}

fn random_serial() -> SerialNumber {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("Zufallszahlen des Systems");
    // (positiv halten: das oberste Bit aus)
    bytes[0] &= 0x7f;
    SerialNumber::from(bytes.to_vec())
}

/// Die Angaben der Zertifizierungsstelle – immer gleich, damit sie nach einem Neustart wieder zum gespeicherten
/// Zertifikat passen (Name und Schlüssel-ID bestimmen, ob ein Server-Zertifikat zu ihr gehört)
fn ca_params(purpose: Purpose) -> CertificateParams {
    let mut p = CertificateParams::default();
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, if purpose == Purpose::Parents { "ZePoBox Heimnetz" } else { "ZePoBox CA" });
    dn.push(DnType::OrganizationName, "ZePoBox");
    p.distinguished_name = dn;
    p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
    if purpose == Purpose::Parents {
        // Selbst mit dem Schlüssel von der SD-Karte lässt sich damit keine fremde Internetseite vortäuschen
        let mut permitted = vec![GeneralSubtree::DnsName("local".into())];
        permitted.extend(
            [([10, 0, 0, 0], 8), ([172, 16, 0, 0], 12), ([192, 168, 0, 0], 16), ([169, 254, 0, 0], 16), ([127, 0, 0, 0], 8)]
                .map(|(net, bits)| GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix(net, bits))),
        );
        p.name_constraints = Some(NameConstraints { permitted_subtrees: permitted, excluded_subtrees: Vec::new() });
    }
    p
}

fn load_or_make_key(path: &Path) -> anyhow::Result<(KeyPair, bool)> {
    if let Ok(pem) = std::fs::read_to_string(path) {
        return Ok((KeyPair::from_pem(&pem).with_context(|| format!("{} ist kaputt", path.display()))?, false));
    }
    let key = KeyPair::generate().context("Schlüssel erzeugen")?;
    write_private(path, key.serialize_pem().as_bytes()).with_context(|| format!("{} schreiben", path.display()))?;
    Ok((key, true))
}

/// Die Namen, die das Zertifikat tragen muss: `<name>.local`, 127.0.0.1 und die privaten IPv4-Adressen der Box
pub fn wanted_names(hostname: &str, ips: &[Ipv4Addr]) -> Vec<String> {
    let mut names = vec![format!("{}.local", hostname.to_ascii_lowercase()), "127.0.0.1".to_string()];
    for ip in ips {
        if (ip.is_private() || ip.is_link_local()) && !names.contains(&ip.to_string()) {
            names.push(ip.to_string());
        }
    }
    names.sort();
    names
}

/// Muss das Zertifikat neu? (neue Adresse, bald zu alt)
fn needs_new(issued: &Issued, wanted: &[String]) -> bool {
    wanted.iter().any(|n| !issued.names.contains(n)) || now_secs().saturating_sub(issued.issued) > RENEW_AFTER_DAYS * 86_400
}

impl Identity {
    /// Lädt die Identität aus `dir` oder legt sie an
    pub fn load(dir: &Path, names: Vec<String>, purpose: Purpose) -> anyhow::Result<Identity> {
        std::fs::create_dir_all(dir).with_context(|| format!("{} anlegen", dir.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let (ca_key, new_ca) = load_or_make_key(&dir.join("ca.key"))?;
        let ca_file = dir.join("ca.crt");
        let ca_pem = match std::fs::read_to_string(&ca_file) {
            Ok(pem) if !new_ca => pem,
            _ => {
                let mut p = ca_params(purpose);
                set_validity(&mut p, CA_DAYS);
                p.serial_number = Some(random_serial());
                let pem = p.self_signed(&ca_key).context("Zertifikat der Box-CA")?.pem();
                write_atomic(&ca_file, pem.as_bytes()).context("ca.crt schreiben")?;
                // (eine neue CA: das alte Server-Zertifikat gehört nicht mehr dazu)
                let _ = std::fs::remove_file(dir.join("tls.json"));
                pem
            }
        };
        let (key, new_key) = load_or_make_key(&dir.join("tls.key"))?;
        let mut issued: Issued =
            std::fs::read(dir.join("tls.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let cert_pem = std::fs::read_to_string(dir.join("tls.crt")).ok();
        let fingerprint = spki_sha256(&key);
        let mut identity = Identity {
            purpose,
            dir: dir.to_path_buf(),
            ca_key,
            ca_pem,
            key,
            fingerprint,
            issued: RwLock::new(issued.clone()),
            resolver: Arc::new(Resolver(RwLock::new(Arc::new(placeholder()?)))),
        };
        let cert_der = match cert_pem.as_deref().and_then(pem_to_der) {
            Some(der) if !new_key && !needs_new(&issued, &names) => der,
            _ => {
                let (der, fresh) = identity.issue(&names)?;
                issued = fresh;
                der
            }
        };
        identity.issued = RwLock::new(issued);
        identity.install(cert_der)?;
        Ok(identity)
    }

    pub fn ca_pem(&self) -> &str {
        &self.ca_pem
    }

    /// Wofür das Server-Zertifikat gerade gilt
    pub fn names(&self) -> Vec<String> {
        self.issued.read().map(|i| i.names.clone()).unwrap_or_default()
    }

    /// Gültig bis (Sekunden seit 1970)
    pub fn valid_to(&self) -> u64 {
        self.issued.read().map(|i| i.issued + CERT_DAYS as u64 * 86_400).unwrap_or_default()
    }

    pub fn resolver(&self) -> Arc<Resolver> {
        self.resolver.clone()
    }

    /// Neues Zertifikat, wenn die Namen nicht mehr passen; true: es gibt ein neues
    pub fn refresh(&self, names: &[String]) -> anyhow::Result<bool> {
        let current = self.issued.read().map(|i| i.clone()).unwrap_or_default();
        if !needs_new(&current, names) {
            return Ok(false);
        }
        let (der, issued) = self.issue(names)?;
        self.install(der)?;
        if let Ok(mut i) = self.issued.write() {
            *i = issued;
        }
        Ok(true)
    }

    /// Stellt ein Server-Zertifikat für `names` aus und speichert es
    fn issue(&self, names: &[String]) -> anyhow::Result<(CertificateDer<'static>, Issued)> {
        let mut p = CertificateParams::default();
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, names.iter().find(|n| n.ends_with(".local")).cloned().unwrap_or_else(|| "zepobox.local".into()));
        p.distinguished_name = dn;
        p.subject_alt_names = names
            .iter()
            .map(|n| match n.parse::<IpAddr>() {
                Ok(ip) => Ok(SanType::IpAddress(ip)),
                Err(_) => n.clone().try_into().map(SanType::DnsName),
            })
            .collect::<Result<_, _>>()
            .context("Namen für das Zertifikat")?;
        p.is_ca = IsCa::ExplicitNoCa;
        p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        p.use_authority_key_identifier_extension = true;
        set_validity(&mut p, CERT_DAYS);
        p.serial_number = Some(random_serial());
        let issuer = Issuer::new(ca_params(self.purpose), &self.ca_key);
        let cert = p.signed_by(&self.key, &issuer).context("Server-Zertifikat")?;
        write_atomic(&self.dir.join("tls.crt"), cert.pem().as_bytes()).context("tls.crt schreiben")?;
        let issued = Issued { names: names.to_vec(), issued: now_secs() };
        write_atomic(&self.dir.join("tls.json"), &serde_json::to_vec_pretty(&issued)?).context("tls.json schreiben")?;
        log::info!("{}: neues Zertifikat für {}", if self.purpose == Purpose::Parents { "HTTPS" } else { "Home Assistant" }, names.join(", "));
        Ok((cert.der().clone(), issued))
    }

    fn install(&self, cert: CertificateDer<'static>) -> anyhow::Result<()> {
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.serialize_der()));
        let signer = provider().key_provider.load_private_key(key).map_err(|e| anyhow::anyhow!("Schlüssel für TLS: {e}"))?;
        if let Ok(mut k) = self.resolver.0.write() {
            *k = Arc::new(CertifiedKey::new(vec![cert], signer));
        }
        Ok(())
    }
}

/// Platzhalter bis zum ersten echten Zertifikat (wird sofort ersetzt)
fn placeholder() -> anyhow::Result<CertifiedKey> {
    let key = KeyPair::generate()?;
    let cert = CertificateParams::new(vec!["localhost".to_string()])?.self_signed(&key)?;
    let signer = provider()
        .key_provider
        .load_private_key(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(CertifiedKey::new(vec![cert.der().clone()], signer))
}

/// Erstes Zertifikat aus einer PEM-Datei als DER
pub(crate) fn pem_to_der(pem: &str) -> Option<CertificateDer<'static>> {
    let body: String = pem
        .lines()
        .skip_while(|l| !l.starts_with("-----BEGIN CERTIFICATE-----"))
        .skip(1)
        .take_while(|l| !l.starts_with("-----END CERTIFICATE-----"))
        .collect();
    base64_decode(&body).map(CertificateDer::from)
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\r' | b'\n' | b'\t' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zepobox-test-{name}-{}", crate::auth::random_token()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn names_hold_only_home_addresses() {
        let ips = ["192.168.178.20".parse().unwrap(), "8.8.8.8".parse().unwrap(), "10.0.0.2".parse().unwrap()];
        let names = wanted_names("ZePoBox", &ips);
        assert_eq!(names, vec!["10.0.0.2", "127.0.0.1", "192.168.178.20", "zepobox.local"]);
    }

    #[test]
    fn key_stays_when_the_address_changes() {
        let dir = temp_dir("tls");
        let first = Identity::load(&dir, wanted_names("box", &["192.168.1.5".parse().unwrap()]), Purpose::HomeAssistant).unwrap();
        assert_eq!(first.fingerprint.len(), 64);
        assert!(first.fingerprint.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        assert!(first.ca_pem().starts_with("-----BEGIN CERTIFICATE-----"));
        // neue Adresse: neues Zertifikat, derselbe Schlüssel
        let names = wanted_names("box", &["192.168.1.9".parse().unwrap()]);
        assert!(first.refresh(&names).unwrap());
        assert!(!first.refresh(&names).unwrap());
        let again = Identity::load(&dir, names, Purpose::HomeAssistant).unwrap();
        assert_eq!(again.fingerprint, first.fingerprint);
        assert_eq!(again.ca_pem(), first.ca_pem());
        assert_eq!(grouped(&again.fingerprint).len(), 64 + 15);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn certificate_is_read_back() {
        let dir = temp_dir("pem");
        let id = Identity::load(&dir, wanted_names("box", &[]), Purpose::HomeAssistant).unwrap();
        let pem = std::fs::read_to_string(dir.join("tls.crt")).unwrap();
        let der = pem_to_der(&pem).unwrap();
        assert!(der.len() > 200);
        assert_eq!(base64_decode("aGFsbG8="), Some(b"hallo".to_vec()));
        assert_eq!(base64_decode("a b!"), None);
        drop(id);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
