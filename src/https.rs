//! Verschlüsselte Eltern-Seite (HTTPS), wie „Verschlüsselung“ im MuPiBox-Fork:
//!
//! - **Zertifikat der Box:** Die Box ist ihre eigene kleine Zertifizierungsstelle, begrenzt auf Adressen im Heimnetz
//!   (private IPv4-Bereiche und `.local`). Wer ihr Zertifikat auf dem Handy installiert, vertraut damit der Box und
//!   sonst niemandem. Sie erneuert das Server-Zertifikat selbst.
//! - **Eigenes Zertifikat:** hochgeladen (PEM, z. B. von Let's Encrypt), geprüft und ohne Neustart eingesetzt.
//!
//! Das Zertifikat der Box bleibt immer aktiv: Wer die Box über ihre IP-Adresse oder `<name>.local` öffnet, bekommt
//! ihres; wer sie über den Namen des eigenen Zertifikats öffnet, bekommt dieses.
//!
//! Alles liegt im Datenordner unter `tls/` (Ordner 0700, Schlüssel 0600) und nie im Backup.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::extract::ConnectInfo;
use axum::{Extension, Router};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use serde::{Deserialize, Serialize};
use tokio_rustls::TlsAcceptor;

use crate::ha::tls::{self, Identity, Purpose};
use crate::state::{now_secs, write_atomic, write_private};

/// So viele Tage vor dem Ablauf warnt die Eltern-Seite (eigenes Zertifikat)
const WARN_DAYS: u64 = 14;
/// Größer ist kein Zertifikat samt Zwischenzertifikaten
pub const MAX_PEM: usize = 64 * 1024;

/// Steht an jeder Anfrage, die verschlüsselt ankam
#[derive(Debug, Clone, Copy)]
pub struct Secure;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// http leitet auf https um
    pub only: bool,
    /// Name in QR-Code und Links (leer: die IP-Adresse)
    pub link_host: String,
}

/// Was in einem Zertifikat steht
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CertInfo {
    pub names: Vec<String>,
    pub issuer: String,
    /// Sekunden seit 1970
    pub valid_from: u64,
    pub valid_to: u64,
}

impl CertInfo {
    pub fn covers(&self, host: &str) -> bool {
        self.names.iter().any(|n| name_covers(n, host))
    }

    pub fn valid_now(&self) -> bool {
        now_secs() < self.valid_to
    }
}

/// `*.example.de` gilt für genau eine Ebene darunter
fn name_covers(name: &str, host: &str) -> bool {
    match name.strip_prefix("*.") {
        Some(rest) => host.split_once('.').is_some_and(|(first, tail)| !first.is_empty() && tail.eq_ignore_ascii_case(rest)),
        None => name.eq_ignore_ascii_case(host),
    }
}

/// Eigenes Zertifikat, bereit zum Ausliefern
#[derive(Debug, Clone)]
struct Own {
    info: CertInfo,
    key: Arc<CertifiedKey>,
}

/// Wählt das Zertifikat nach dem Namen, den der Browser verlangt
#[derive(Debug)]
struct Chooser {
    own_box: Arc<tls::Resolver>,
    own: Arc<RwLock<Option<Own>>>,
}

impl ResolvesServerCert for Chooser {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        if let Some(host) = hello.server_name()
            && let Ok(own) = self.own.read()
            && let Some(o) = own.as_ref()
            && o.info.covers(host)
            && o.info.valid_now()
        {
            return Some(o.key.clone());
        }
        self.own_box.resolve(hello)
    }
}

pub struct Https {
    dir: PathBuf,
    /// 0: aus
    port: u16,
    http_port: u16,
    settings: RwLock<Settings>,
    identity: RwLock<Option<Arc<Identity>>>,
    own: Arc<RwLock<Option<Own>>>,
    listening: AtomicBool,
}

/// Zertifikat (mit Zwischenzertifikaten) und Schlüssel prüfen. Err: Text für die Eltern
fn parse(cert: &str, key: &str) -> Result<Own, &'static str> {
    if cert.len() > MAX_PEM || key.len() > MAX_PEM {
        return Err("Die Datei ist zu groß.");
    }
    let chain: Vec<CertificateDer<'static>> =
        CertificateDer::pem_slice_iter(cert.as_bytes()).collect::<Result<_, _>>().map_err(|_| "Das ist kein Zertifikat im PEM-Format.")?;
    let info = chain.first().and_then(read_cert).ok_or("Das ist kein Zertifikat im PEM-Format.")?;
    let key = PrivateKeyDer::from_pem_slice(key.as_bytes()).map_err(|_| "Der Schlüssel lässt sich nicht lesen (PEM, ohne Passwort?).")?;
    let signer = tls::provider().key_provider.load_private_key(key).map_err(|_| "Der Schlüssel lässt sich nicht lesen (PEM, ohne Passwort?).")?;
    let key = CertifiedKey::new(chain, signer);
    if key.keys_match().is_err() {
        return Err("Der Schlüssel gehört nicht zu diesem Zertifikat.");
    }
    if info.names.is_empty() {
        return Err("In diesem Zertifikat steht kein Name, für den es gilt.");
    }
    Ok(Own { info, key: Arc::new(key) })
}

fn read_cert(der: &CertificateDer<'static>) -> Option<CertInfo> {
    use x509_parser::extensions::GeneralName;
    let (_, cert) = x509_parser::parse_x509_certificate(der).ok()?;
    let mut names = Vec::new();
    if let Ok(Some(san)) = cert.subject_alternative_name() {
        for n in &san.value.general_names {
            match n {
                GeneralName::DNSName(d) if valid_name(d.strip_prefix("*.").unwrap_or(d)) => names.push(d.to_ascii_lowercase()),
                GeneralName::IPAddress(b) => {
                    if let Ok(v4) = <[u8; 4]>::try_from(*b) {
                        names.push(std::net::Ipv4Addr::from(v4).to_string());
                    }
                }
                _ => {}
            }
        }
    }
    let secs = |t: i64| u64::try_from(t).unwrap_or_default();
    Some(CertInfo {
        names,
        issuer: cert.issuer().to_string().chars().filter(|c| !c.is_control()).take(120).collect(),
        valid_from: secs(cert.validity().not_before.timestamp()),
        valid_to: secs(cert.validity().not_after.timestamp()),
    })
}

/// Ein Name im Netz (nur Kleinbuchstaben, Ziffern, `-` und `.`)
pub fn valid_name(name: &str) -> bool {
    (1..=253).contains(&name.len())
        && name.split('.').all(|l| {
            (1..=63).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !l.starts_with('-') && !l.ends_with('-')
        })
}

impl Https {
    pub fn new(config: &crate::config::Config) -> Arc<Https> {
        let dir = config.data_dir.join("tls");
        let settings: Settings = std::fs::read(dir.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).ok();
        let own = match (read("own.crt"), read("own.key")) {
            (Some(c), Some(k)) => parse(&c, &k).map_err(|e| log::warn!("HTTPS: eigenes Zertifikat: {e}")).ok(),
            _ => None,
        };
        Arc::new(Https {
            dir,
            port: config.web.https_port,
            http_port: config.web.port,
            settings: RwLock::new(settings),
            identity: RwLock::new(None),
            own: Arc::new(RwLock::new(own)),
            listening: AtomicBool::new(false),
        })
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().map(|s| s.clone()).unwrap_or_default()
    }

    fn change(&self, change: impl FnOnce(&mut Settings)) -> std::io::Result<()> {
        let mut s = self.settings.write().map_err(|_| std::io::Error::other("Sperre"))?;
        let mut next = s.clone();
        change(&mut next);
        write_atomic(&self.dir.join("settings.json"), &serde_json::to_vec_pretty(&next).unwrap_or_default())?;
        *s = next;
        Ok(())
    }

    pub fn listening(&self) -> bool {
        self.listening.load(Ordering::Relaxed)
    }

    /// Leitet http gerade auf https um? (Nur wenn https wirklich läuft: sonst käme niemand mehr auf die Seite)
    pub fn only(&self) -> bool {
        self.listening() && self.settings.read().is_ok_and(|s| s.only)
    }

    pub fn own(&self) -> Option<CertInfo> {
        self.own.read().ok()?.as_ref().map(|o| o.info.clone())
    }

    pub fn identity(&self) -> Option<Arc<Identity>> {
        self.identity.read().ok().and_then(|i| i.clone())
    }

    /// Namen, unter denen die Box zusätzlich angesprochen werden darf (von den Eltern eingetragen)
    pub fn knows(&self, name: &str) -> bool {
        self.settings.read().is_ok_and(|s| !s.link_host.is_empty() && s.link_host.eq_ignore_ascii_case(name))
            || self.own.read().is_ok_and(|o| o.as_ref().is_some_and(|o| o.info.covers(name)))
    }

    /// `:8444`, wenn es nicht der übliche Port ist
    fn port_text(port: u16, usual: u16) -> String {
        if port == usual { String::new() } else { format!(":{port}") }
    }

    pub fn https_url(&self, host: &str) -> String {
        format!("https://{host}{}", Self::port_text(self.port, 443))
    }

    /// Anfang der Adresse der Eltern-Seite für QR-Code und Links: https, wenn es ohne Warnung geht oder verlangt ist
    pub fn base(&self, ip: &str) -> String {
        let s = self.settings();
        let host = if s.link_host.is_empty() { ip } else { &s.link_host };
        let trusted = self.own().is_some_and(|o| o.valid_now() && o.covers(host));
        if self.listening() && (s.only || trusted) { self.https_url(host) } else { format!("http://{host}{}", Self::port_text(self.http_port, 80)) }
    }

    // ---------- Einstellen ----------

    pub fn set_only(&self, on: bool) -> std::io::Result<()> {
        log::info!("HTTPS: „Nur sichere Verbindung“ {}", if on { "an" } else { "aus" });
        self.change(|s| s.only = on)
    }

    /// Err(None): kein gültiger Name
    pub fn set_link_host(&self, host: &str) -> Result<(), Option<std::io::Error>> {
        let host = host.trim().to_ascii_lowercase();
        if !host.is_empty() && !valid_name(&host) {
            return Err(None);
        }
        self.change(|s| s.link_host = host).map_err(Some)
    }

    /// Eigenes Zertifikat einsetzen (gilt sofort, ohne Neustart)
    pub fn install(&self, cert: &str, key: &str) -> Result<CertInfo, String> {
        let own = parse(cert, key)?;
        if !own.info.valid_now() {
            return Err("Das Zertifikat ist abgelaufen.".into());
        }
        let info = own.info.clone();
        let failed = |e: std::io::Error| {
            log::warn!("HTTPS: Zertifikat speichern: {e}");
            "Das Zertifikat ließ sich nicht speichern.".to_string()
        };
        // (erst der Schlüssel: Passen beide nach einem Stromausfall nicht zusammen, gilt das Zertifikat der Box)
        write_private(&self.dir.join("own.key"), key.as_bytes()).map_err(failed)?;
        write_private(&self.dir.join("own.crt"), cert.as_bytes()).map_err(failed)?;
        if let Ok(mut o) = self.own.write() {
            *o = Some(own);
        }
        log::info!("HTTPS: eigenes Zertifikat eingesetzt");
        Ok(info)
    }

    /// Zurück zum Zertifikat der Box
    pub fn back_to_box(&self) -> std::io::Result<()> {
        for f in ["own.crt", "own.key"] {
            match std::fs::remove_file(self.dir.join(f)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        if let Ok(mut o) = self.own.write() {
            *o = None;
        }
        // (ein öffentlicher Name geht ohne sein Zertifikat nicht mehr ohne Warnung)
        self.change(|s| {
            if !s.link_host.ends_with(".local") {
                s.link_host.clear();
            }
        })
    }

    /// Hinweis für die Startseite: Das eigene Zertifikat läuft bald ab
    pub fn warning(&self) -> Option<String> {
        let own = self.own()?;
        let days = own.valid_to.saturating_sub(now_secs()) / 86_400;
        if days > WARN_DAYS {
            return None;
        }
        let when = if own.valid_now() { format!("läuft in {days} Tagen ab") } else { "ist abgelaufen".into() };
        Some(format!("Das eigene Zertifikat {when}. Bitte ein neues hochladen."))
    }

    // ---------- Dienst ----------

    async fn names() -> Vec<String> {
        tls::wanted_names(&crate::net::hostname(), &crate::ha::local_ips().await)
    }

    /// Lauscht, bis die Box ausgeht
    pub async fn serve(self: Arc<Self>, router: Router) {
        if self.port == 0 {
            return;
        }
        let (dir, names) = (self.dir.clone(), Self::names().await);
        let identity = match tokio::task::spawn_blocking(move || Identity::load(&dir, names, Purpose::Parents)).await {
            Ok(Ok(i)) => Arc::new(i),
            Ok(Err(e)) => return log::error!("HTTPS: {e:#}"),
            Err(e) => return log::error!("HTTPS: {e}"),
        };
        if let Ok(mut i) = self.identity.write() {
            *i = Some(identity.clone());
        }
        let chooser = Chooser { own_box: identity.resolver(), own: self.own.clone() };
        let acceptor = match acceptor(Arc::new(chooser)) {
            Ok(a) => a,
            Err(e) => return log::error!("HTTPS: {e}"),
        };
        let listener = match tokio::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], self.port))).await {
            Ok(l) => l,
            Err(e) => return log::error!("HTTPS: Port {} geht nicht ({e})", self.port),
        };
        log::info!("Eltern-Seite verschlüsselt auf Port {}", self.port);
        self.listening.store(true, Ordering::Relaxed);
        let slots = Arc::new(tokio::sync::Semaphore::new(48));
        let mut checks = tokio::time::interval(Duration::from_secs(60));
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    let Ok((stream, peer)) = accepted else {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    };
                    if !crate::web::local_peer(peer.ip()) {
                        log::warn!("Eltern-Seite: Verbindung von außerhalb des Heimnetzes abgewiesen");
                        continue;
                    }
                    let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
                    let router = router.clone().layer(Extension(ConnectInfo(peer))).layer(Extension(Secure));
                    let acceptor = acceptor.clone();
                    tokio::spawn(async move {
                        let _slot = slot;
                        connection(acceptor, stream, router).await;
                    });
                }
                _ = checks.tick() => {
                    // Neue Adresse oder zu altes Zertifikat: neu ausstellen (direkt nach dem Start fehlt das WLAN oft noch)
                    let (id, names) = (identity.clone(), Self::names().await);
                    if let Ok(Err(e)) = tokio::task::spawn_blocking(move || id.refresh(&names)).await {
                        log::warn!("HTTPS: Zertifikat: {e:#}");
                    }
                }
            }
        }
    }
}

/// TLS mit diesem Aussteller (für die Eltern-Seite und die Schnittstelle für Home Assistant)
pub fn acceptor(certs: Arc<dyn ResolvesServerCert>) -> Result<TlsAcceptor, rustls::Error> {
    let mut c = rustls::ServerConfig::builder_with_provider(tls::provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_cert_resolver(certs);
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(c)))
}

/// Eine verschlüsselte Verbindung bedienen (höchstens 10 Minuten; der Browser baut dann eine neue auf)
pub async fn connection(acceptor: TlsAcceptor, stream: tokio::net::TcpStream, router: Router) {
    let Ok(Ok(tls)) = tokio::time::timeout(Duration::from_secs(10), acceptor.accept(stream)).await else { return };
    let conn = hyper::server::conn::http1::Builder::new()
        .timer(hyper_util::rt::TokioTimer::new())
        .header_read_timeout(Duration::from_secs(10))
        .serve_connection(hyper_util::rt::TokioIo::new(tls), hyper_util::service::TowerToHyperService::new(router));
    let _ = tokio::time::timeout(Duration::from_secs(600), conn).await;
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn test_https(dir: &std::path::Path) -> Arc<Https> {
        let config = crate::config::Config { data_dir: dir.to_path_buf(), simulate: true, ..Default::default() };
        let h = Https::new(&config);
        *h.identity.write().unwrap() =
            Some(Arc::new(Identity::load(&h.dir, tls::wanted_names("zepobox", &["192.168.178.42".parse().unwrap()]), Purpose::Parents).unwrap()));
        h.listening.store(true, Ordering::Relaxed);
        h
    }

    /// Erfundenes Zertifikat und sein Schlüssel (PEM)
    pub fn pretend(name: &str) -> (String, String) {
        let key = rcgen::KeyPair::generate().unwrap();
        let mut p = rcgen::CertificateParams::new(vec![name.to_string()]).unwrap();
        tls::set_validity(&mut p, 90);
        (p.self_signed(&key).unwrap().pem(), key.serialize_pem())
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zepobox-https-{name}-{}", crate::auth::random_token()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn wildcard_covers_one_level() {
        assert!(name_covers("*.example.de", "box.example.de"));
        assert!(!name_covers("*.example.de", "a.box.example.de"));
        assert!(!name_covers("*.example.de", "example.de"));
        assert!(name_covers("Box.example.de", "box.EXAMPLE.de"));
        for bad in ["", "a b", "-x.de", "x..de", "x.de/", "x.de:80", "ä.de"] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert!(valid_name("box.example.de") && valid_name("192.168.1.2"));
    }

    #[test]
    fn own_certificate_is_checked_and_used() {
        let dir = temp("own");
        let h = test_https(&dir);
        assert_eq!(h.base("192.168.178.42"), format!("http://192.168.178.42{}", Https::port_text(h.http_port, 80)));
        let (cert, key) = pretend("box.example.de");
        let (_, other) = pretend("box.example.de");
        assert_eq!(h.install("Unsinn", &key).unwrap_err(), "Das ist kein Zertifikat im PEM-Format.");
        assert!(h.install(&cert, "Unsinn").unwrap_err().contains("nicht lesen"));
        assert!(h.install(&cert, &other).unwrap_err().contains("gehört nicht"));
        assert!(h.own().is_none() && !h.knows("box.example.de"));
        let info = h.install(&cert, &key).unwrap();
        assert_eq!(info.names, ["box.example.de"]);
        assert!(h.knows("box.example.de") && !h.knows("evil.example.de"));
        assert!(h.warning().is_none());
        h.set_link_host("Box.example.de ").unwrap();
        assert!(h.set_link_host("x y").is_err());
        assert!(h.base("192.168.178.42").starts_with("https://box.example.de"));
        // bleibt nach einem Neustart
        let config = crate::config::Config { data_dir: dir.clone(), simulate: true, ..Default::default() };
        let again = Https::new(&config);
        assert_eq!((again.own(), again.settings()), (h.own(), h.settings()));
        // zurück zum Zertifikat der Box: auch der Name ist weg
        h.back_to_box().unwrap();
        assert!(h.own().is_none() && h.settings().link_host.is_empty() && !h.knows("box.example.de"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn https_only_needs_a_running_server() {
        let dir = temp("only");
        let h = test_https(&dir);
        h.set_only(true).unwrap();
        assert!(h.only() && h.base("192.168.178.42").starts_with("https://192.168.178.42"));
        h.listening.store(false, Ordering::Relaxed);
        assert!(!h.only() && h.base("192.168.178.42").starts_with("http://"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Echte Verbindungen: Wer nur dem Zertifikat der Box vertraut, erreicht sie über IP-Adresse und Namen; der
    /// eigene Name bekommt das eigene Zertifikat
    #[tokio::test]
    async fn the_right_certificate_for_each_name() {
        use rustls::pki_types::ServerName;
        let dir = temp("tls");
        let h = test_https(&dir);
        let (cert, key) = pretend("box.example.de");
        h.install(&cert, &key).unwrap();
        let id = h.identity().unwrap();
        let acc = acceptor(Arc::new(Chooser { own_box: id.resolver(), own: h.own.clone() })).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let _ = acc.accept(stream).await;
            }
        });
        let try_with = async |ca: &str, host: &str| {
            let mut roots = rustls::RootCertStore::empty();
            roots.add(tls::pem_to_der(ca).unwrap()).unwrap();
            let config = rustls::ClientConfig::builder_with_provider(tls::provider())
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth();
            let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
            tokio_rustls::TlsConnector::from(Arc::new(config)).connect(ServerName::try_from(host.to_string()).unwrap(), stream).await.is_ok()
        };
        assert!(try_with(id.ca_pem(), "192.168.178.42").await, "IP-Adresse");
        assert!(try_with(id.ca_pem(), "zepobox.local").await, "Name im Heimnetz");
        assert!(!try_with(id.ca_pem(), "192.168.178.43").await, "fremde Adresse");
        assert!(!try_with(id.ca_pem(), "box.example.de").await, "eigener Name gehört nicht zur Box-CA");
        server.abort();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Die Zertifizierungsstelle, die Eltern auf dem Handy installieren, darf nur fürs Heimnetz gelten
    #[tokio::test]
    async fn the_box_ca_is_limited_to_the_home_network() {
        let dir = temp("ca");
        let id = Identity::load(&dir, vec!["zepobox.local".into()], Purpose::Parents).unwrap();
        let der = tls::pem_to_der(id.ca_pem()).unwrap();
        let (_, ca) = x509_parser::parse_x509_certificate(&der).unwrap();
        let limits = ca.name_constraints().unwrap().expect("Grenzen fehlen");
        assert!(limits.critical);
        assert_eq!(limits.value.permitted_subtrees.as_ref().unwrap().len(), 6);
        // auch mit dem Schlüssel der Box entsteht kein gültiges Zertifikat für fremde Seiten
        let bad = Identity::load(&dir, vec!["bank.example.com".into()], Purpose::Parents).unwrap();
        let acc = acceptor(bad.resolver()).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (s, _) = listener.accept().await.unwrap();
            let _ = acc.accept(s).await;
        });
        let mut roots = rustls::RootCertStore::empty();
        roots.add(der.clone()).unwrap();
        let config = rustls::ClientConfig::builder_with_provider(tls::provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let name = rustls::pki_types::ServerName::try_from("bank.example.com").unwrap();
        assert!(tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, stream).await.is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
