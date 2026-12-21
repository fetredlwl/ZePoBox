//! Fehlerberichte senden: die Datei eines abgeschlossenen Tages, verschlüsselt mit dem **öffentlichen**
//! Schlüssel (age, ML-KEM + X25519, post-quanten-sicher), an die feste Empfangsstelle. Nur wenn die Eltern es erlauben (Einstellung
//! „Fehlerberichte senden“, beim Einrichten gefragt).
//!
//! - Auf der Box steht kein Passwort und kein Zugang: nur Adresse und öffentlicher Schlüssel.
//! - Entschlüsseln kann nur, wer den privaten Schlüssel hat (liegt nie auf der Box oder dem Webspace).
//! - Kein Rückkanal: Die Antwort wird nur als „angekommen ja/nein“ gelesen. Keine Weiterleitungen.
//! - Keine Kennung der Box, keine Cookies. Klappt es 3 Tage nicht, wird der Bericht verworfen.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::datei::{Ablage, ist_bericht};
use crate::config::Config;

/// Empfangsstelle (HTTPS), z. B. "https://diagnose.example.de/empfang.php". Leer: Senden ist aus.
pub const ZIEL: &str = "https://diagnose.zepobox.de/empfang.php";
/// Öffentlicher Schlüssel ("age1pq1…", post-quanten-sicher). Leer: Senden ist aus.
pub const SCHLUESSEL: &str = "age1pq14nv5dcy6te89rfpkv4mt8gcx7xz9gmdken5ej683zcctdwdztg5v4w4430znhjq5zz7ek3qhgdwrnsj3w8dxjfj4y8pvdpc055kgm9tcxkxsgmam5vrld3s6hrs69wlfxl6xz6002247vv95yvw9f6pxy6wtv5fmfqulw22ceka5zt6v8u7k5vppjqyluazux66chzxmzqgm40zyggnwamzp5ntcpxlqrf8v29ckk2e4ffc69uwr9h758caz802rr90k4s66jw4s4hdj900czfkmfdejhf4j384g5y0x2mekzm26df0uy7qq83p9wr8y56wwpyqe6qea2pq4ytekdgnu2cvl8z9943m0ecrwf8gcrvggr34ngp8e6uu9jp99uruxa09tqhu723w25frufe9wnuwr29v223h0hndpv2yck5tjvqjvf48rjp4tj3pjj5d0vdsrwt3e84wyzrj65zhq6ycr4xcpgz2cfy8s47u9s0ej3fhc4cjthdc3vqafnfc60yzzxkr26h9a9xe3uerm3fdeer2nzmqmxq5wzq5hwe0cx495rs995xrdjfsww9z2j3v5fujn0q2c7j4m2wesr0ep26kv9kwue95yl95h9mqev7jryc6456yq5yuhxqfqm9tr0us4atj5pk982xsuywtfngtumvyzz0xnskfpn3jvlffz2ur9ewk9hm2mezyfgk4r23gxl7qnsamelwug3gf0vwvvn2nvfew22razddcz8twmkxkt27c3u74zlunrqgfjyck2yw0cmv2gmzdrvqcz4zxu2gr8cx8nuff02uk8u072q60ej36z59tsz0qd9agrruagdjs3055e0n9yy8zckx7zeumkss85y327q5srhd8kffa2d8rk66q6fgvfhyzfdwjdkg7dedepxv0jvl7j0puhd9duxrxvj23u4wc3x08f2g8kfr9655plp62sw542yahz5e3n2z8w3zxge6w8kf7zqwdqdj4cpqhzjz3snvj8k3g5sa9pgf74yjvlwqeq6aec2f3v0dwk5py8udzxmzes003ha0kqsavv9nl2tjyaazny58nvg9p5t0zaqjl5397fgfteh0yhdwfnne4lqetncy396swdfu948tx8n6pax8urvqc505vdqtshqm6xfff6njny3qgvlstagastx72qjxq8scz8ve520vu5pwsgxdrmhn2ekgauxv4r2frscrs3lu7r5j4gqj2qwzhzd7d0fj4s7376479mz0a4s4lt89fvk8ct8t2xrl8d4wpzwyg2caqqqjsu33wg38r5r3w8727cg2mrq6prjvu4xh4c30mzu3swh8zswwm6u4aqj2rxr3hdka67f3r6hvavdvspcsem0jce3yrtyx5zww2phhe64yyl4grax59yz5yhak4e4hn24dm0e0tewpjva0qgt2nzqhj6sjz49fg27skjmxtfwsyy54fkjqmszrmpn8xmxgyw09zcyu0mjeh20fk75gg5dj652s9xl9yns5tccrv3hrx032kf4u3c6rzp9mxy89nzr3mavq55659t976hnvkgk0aywmx2vgdal0f55re9q5y3ksmgjlrg5ddpw0ehg6d2qhru8s0ueveh4ctlrg6uhdfx8thyv858cdjk7cnvzacc453vwdlc2fkjlfjflk2yuv6yfzffpwnmhdwk2yjg2qc5d8xg7wu99mj8dfwqjpghj4gsvjnu8qu2yp3xppuvnf70gptll6f23ymv530t90k37ymg92wpehyr3jwq45pn40p05s2lkd9s3zfy7tn6wqlpdgpjwqjn5j5jhhj63f448kl9w4a2my2pvegymyytzcvcjdmnk36s2ms8sxkmyd3qedwf24tx6t5dnhjwuxej4mwyxn99ru0uy6wft9mk7kst2dutrd2fxtdp08sfgp9qhtudw5jejx9c";

/// Größter Bericht (die Empfangsstelle nimmt bis 256 KB an)
const MAX_BERICHT: usize = 240 * 1024;
/// So lange bleibt ein Bericht, der nicht gesendet werden konnte
const AUFHEBEN: Duration = Duration::from_secs(3 * 86_400);

/// Dürfen Berichte gesendet werden? (Einstellung der Eltern; wird mit jeder Runde neu gelesen)
static ERLAUBT: AtomicBool = AtomicBool::new(false);

pub fn bereit() -> bool {
    ZIEL.starts_with("https://") && SCHLUESSEL.starts_with("age1")
}

fn ausgang(dir: &Path) -> PathBuf {
    dir.join("ausgang")
}

/// Ein Tag ist zu Ende: seine Datei zum Senden vormerken (nur wenn erlaubt und eine Empfangsstelle da ist)
pub fn einreihen(ablage: &Ablage, tag: usize) {
    if !bereit() || !ERLAUBT.load(Ordering::Relaxed) {
        return;
    }
    let text = ablage.lesen(tag);
    if text.trim().is_empty() {
        return;
    }
    let mut zufall = [0u8; 8];
    let _ = getrandom::fill(&mut zufall);
    let name: String = zufall.iter().map(|b| format!("{b:02x}")).collect();
    let dir = ausgang(&ablage.dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(format!("{name}.jsonl")), kuerzen(&text));
}

/// Auf die Größengrenze kürzen: Befunde, Kopf und Zähler bleiben, Ereignisse fallen von vorn weg
fn kuerzen(text: &str) -> String {
    if text.len() <= MAX_BERICHT {
        return text.to_string();
    }
    let wichtig = |l: &str| l.contains("\"art\":\"befund\"") || l.contains("\"art\":\"kopf\"") || l.contains("\"art\":\"zaehler\"");
    let mut laenge = text.len();
    let mut out = String::with_capacity(MAX_BERICHT);
    for zeile in text.lines() {
        if laenge > MAX_BERICHT && !wichtig(zeile) {
            laenge -= zeile.len() + 1;
            continue;
        }
        out.push_str(zeile);
        out.push('\n');
    }
    out
}

/// Verschlüsseln mit dem öffentlichen Schlüssel
pub fn verschluesseln(klartext: &[u8], schluessel: &str) -> anyhow::Result<Vec<u8>> {
    let empfaenger: age::pq::Recipient = schluessel.parse().map_err(|e| anyhow::anyhow!("Schlüssel: {e}"))?;
    age::encrypt(&empfaenger, klartext).map_err(|e| anyhow::anyhow!("Verschlüsseln: {e}"))
}

/// Wann zuletzt erfolgreich gesendet ("heute", "gestern", "vor 3 Tagen"), None: noch nie
pub fn zuletzt(dir: &Path) -> Option<String> {
    let datum = std::fs::read_to_string(dir.join("gesendet.txt")).ok()?;
    let datum = chrono::NaiveDate::parse_from_str(datum.trim(), "%Y-%m-%d").ok()?;
    let tage = (chrono::Local::now().date_naive() - datum).num_days();
    Some(match tage {
        ..=0 => "heute".into(),
        1 => "gestern".into(),
        n => format!("vor {n} Tagen"),
    })
}

/// Hintergrund: alle 15 Minuten nachsehen, ob etwas zu senden ist (das erste Mal 10–40 min nach dem Start)
pub async fn schleife(config: Config, dir: PathBuf) {
    ERLAUBT.store(erlaubt(&config), Ordering::Relaxed);
    let mut zufall = [0u8; 2];
    let _ = getrandom::fill(&mut zufall);
    let erst = 600 + u64::from(u16::from_le_bytes(zufall)) % 1800;
    tokio::time::sleep(Duration::from_secs(erst)).await;
    let http = match client() {
        Ok(h) => h,
        Err(e) => {
            log::warn!("Diagnose senden: {e}");
            return;
        }
    };
    loop {
        let darf = erlaubt(&config);
        ERLAUBT.store(darf, Ordering::Relaxed);
        runde(&http, &dir, darf).await;
        tokio::time::sleep(Duration::from_secs(15 * 60)).await;
    }
}

/// Auf Wunsch der Eltern (akutes Problem): Diagnose von gestern und heute einmal sofort senden, auch wenn das
/// automatische Senden aus ist. Nichts wird vorgemerkt oder wiederholt. Ergebnis: Text für die Eltern-Seite.
pub async fn sofort(dir: &Path, text: String) -> Result<(), &'static str> {
    if !bereit() {
        return Err("Die Empfangsstelle für Berichte ist nicht eingerichtet.");
    }
    if text.trim().is_empty() {
        return Err("Es gibt noch nichts zu senden.");
    }
    let daten = verschluesseln(kuerzen(&text).as_bytes(), SCHLUESSEL).map_err(|_| "Verschlüsseln ging nicht.")?;
    let http = client().map_err(|_| "Senden ging nicht.")?;
    match http.post(ZIEL).header("Content-Type", "application/octet-stream").body(daten).send().await {
        Ok(r) if r.status().is_success() => {
            let _ = std::fs::write(dir.join("gesendet.txt"), chrono::Local::now().format("%Y-%m-%d").to_string());
            log::info!("Diagnose: auf Wunsch gesendet");
            Ok(())
        }
        Ok(r) if r.status().as_u16() == 429 => Err("Heute wurden von diesem Anschluss schon genug Berichte gesendet. Bitte morgen nochmal."),
        Ok(r) => {
            log::info!("Diagnose: Empfangsstelle antwortet {}", r.status().as_u16());
            Err("Die Empfangsstelle hat den Bericht nicht angenommen. Bitte später nochmal.")
        }
        Err(_) => Err("Keine Verbindung zur Empfangsstelle. Ist die Box im Internet?"),
    }
}

/// Ohne Weiterleitungen, Cookies und Versionsangabe
fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(30)).user_agent("ZePoBox-Diagnose").build()
}

/// Einmal-Test am PC (`zepobox --diagnose-testbericht`): ein erfundener Bericht (Gerät „pc“) geht verschlüsselt an
/// die Empfangsstelle. Danach abholen und auswerten: Kommt er an und lässt er sich lesen, stimmt die ganze Kette.
pub fn testbericht() -> anyhow::Result<()> {
    anyhow::ensure!(bereit(), "Adresse oder Schlüssel fehlen in src/diagnose/senden.rs");
    let daten = verschluesseln(testbericht_text().as_bytes(), SCHLUESSEL)?;
    println!("Sende einen erfundenen Testbericht ({} Bytes, verschlüsselt) an {ZIEL} …", daten.len());
    let status = tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        client()?.post(ZIEL).header("Content-Type", "application/octet-stream").body(daten).send().await.map(|r| r.status())
    })?;
    match status.as_u16() {
        204 => println!("Angekommen (204). Jetzt mit tools\\diagnose-abholen.ps1 abholen und auswerten."),
        429 => println!("Abgelehnt (429): heute schon 5 Berichte von dieser Adresse. Morgen nochmal."),
        c => println!("Empfangsstelle antwortet {c}. Siehe server/README.md, „Was empfang.php tut“."),
    }
    Ok(())
}

/// Der erfundene Testbericht (nur feste Beispielwerte)
fn testbericht_text() -> String {
    use super::ereignis::*;
    let kopf = Kopf { v: FORMAT, version: kopf_version(""), board: Board::Pc, display: Display::Keins, mupihat: false, soloist_alter_tage: None };
    let zeilen = [
        Zeile { lauf: 1, t: 0, inhalt: Inhalt::Kopf(kopf) },
        Zeile { lauf: 1, t: 5, inhalt: Inhalt::Ereignis(Ereignis::AppStart { vorher: Vorher::Erst }) },
        Zeile { lauf: 1, t: 900, inhalt: Inhalt::Ereignis(Ereignis::SoloistStart) },
        Zeile { lauf: 1, t: 4_200, inhalt: Inhalt::Ereignis(Ereignis::SoloistWsAdresse { ms: 3_300 }) },
        Zeile {
            lauf: 1,
            t: 9_000,
            inhalt: Inhalt::Befund(BefundZeile {
                b: Befund::SpotifyStartetNicht,
                ursache: Ursache::Unklar,
                sicher: Sicher::Unklar,
                quelle: None,
                vorher_ab_t: 0,
                zustand: Zustand::default(),
            }),
        },
    ];
    zeilen.iter().filter_map(|z| serde_json::to_string(z).ok()).map(|z| z + "\n").collect()
}

/// Die aktuelle Einstellung der Eltern (settings.json kann sich jederzeit ändern)
fn erlaubt(config: &Config) -> bool {
    // (am PC und im automatischen Test nie: sonst kämen erfundene Berichte beim Empfang an)
    if config.simulate {
        return false;
    }
    let mut c = config.clone();
    c.apply_parent_settings();
    c.diagnose.senden
}

async fn runde(http: &reqwest::Client, dir: &Path, darf: bool) {
    let Ok(liste) = std::fs::read_dir(ausgang(dir)) else { return };
    for datei in liste.flatten().map(|e| e.path()).filter(|p| ist_bericht(p)) {
        let alt = std::fs::metadata(&datei).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > AUFHEBEN);
        if !darf || !bereit() || alt {
            let _ = std::fs::remove_file(&datei);
            continue;
        }
        let Ok(text) = std::fs::read(&datei) else { continue };
        let Ok(daten) = verschluesseln(&text, SCHLUESSEL) else { continue };
        let antwort = http.post(ZIEL).header("Content-Type", "application/octet-stream").body(daten).send().await;
        match antwort {
            Ok(r) if r.status().is_success() => {
                let _ = std::fs::remove_file(&datei);
                let _ = std::fs::write(dir.join("gesendet.txt"), chrono::Local::now().format("%Y-%m-%d").to_string());
                log::info!("Diagnose: Bericht gesendet");
            }
            Ok(r) => {
                log::info!("Diagnose: Empfangsstelle antwortet {}", r.status().as_u16());
                return;
            }
            Err(_) => return,
        }
    }
}

/// Senden wurde ausgeschaltet: vorgemerkte Berichte sofort löschen
pub fn ausschalten(dir: &Path) {
    ERLAUBT.store(false, Ordering::Relaxed);
    if let Ok(liste) = std::fs::read_dir(ausgang(dir)) {
        for d in liste.flatten() {
            let _ = std::fs::remove_file(d.path());
        }
    }
}

pub fn einschalten() {
    ERLAUBT.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use age::secrecy::ExposeSecret;

    #[test]
    fn nur_mit_privatem_schluessel_lesbar() {
        let privat = age::pq::Identity::generate();
        let oeffentlich = privat.to_public().to_string();
        let geheim = verschluesseln(b"{\"art\":\"kopf\"}\n", &oeffentlich).unwrap();
        assert!(!String::from_utf8_lossy(&geheim).contains("kopf"));
        assert_eq!(age::decrypt(&privat, &geheim).unwrap(), b"{\"art\":\"kopf\"}\n");
        // ein anderer Schlüssel kann es nicht
        assert!(age::decrypt(&age::pq::Identity::generate(), &geheim).is_err());
        assert!(privat.to_string().expose_secret().starts_with("AGE-SECRET-KEY-PQ-"));
    }

    #[test]
    fn eingebauter_schluessel_ist_gueltig() {
        assert!(bereit());
        assert!(ZIEL.starts_with("https://"));
        assert!(SCHLUESSEL.parse::<age::pq::Recipient>().is_ok());
        assert!(verschluesseln(b"x", SCHLUESSEL).is_ok());
        // der Testbericht hält die strenge Prüfung der Auswertung aus
        let text = testbericht_text();
        assert_eq!(text.lines().count(), 5);
        assert!(text.lines().all(|z| super::super::auswerten::pruefen(z).is_some()));
    }

    #[test]
    fn kuerzen_behaelt_befunde() {
        let mut text = String::from("{\"art\":\"kopf\"}\n");
        for _ in 0..20_000 {
            text.push_str("{\"art\":\"ereignis\",\"e\":\"SOLOIST_START\"}\n");
        }
        text.push_str("{\"art\":\"befund\"}\n");
        let k = kuerzen(&text);
        assert!(k.len() <= MAX_BERICHT + 64);
        assert!(k.starts_with("{\"art\":\"kopf\"}"));
        assert!(k.contains("befund"));
    }
}
