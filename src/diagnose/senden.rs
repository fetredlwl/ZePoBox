//! Fehlerberichte senden: die Datei eines abgeschlossenen Tages, verschlüsselt mit dem **öffentlichen**
//! Schlüssel (age, ML-KEM + X25519, post-quanten-sicher), an die feste Empfangsstelle. Nur wenn die Eltern es erlauben (Einstellung
//! „Fehlerberichte senden“, beim Einrichten gefragt).
//!
//! - Auf der Box steht kein Passwort und kein Zugang: nur Adresse und öffentlicher Schlüssel.
//! - Entschlüsseln kann nur, wer den privaten Schlüssel hat (liegt nie auf der Box oder dem Webspace).
//! - Kein Rückkanal: Die Antwort wird nur als „angekommen ja/nein“ gelesen. Keine Weiterleitungen.
//! - Keine Kennung der Box, keine Cookies. Klappt es 7 Tage nicht, wird der Bericht verworfen.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::datei::{Ablage, ist_bericht};
use crate::config::Config;

/// Empfangsstelle (HTTPS), z. B. "https://diagnose.example.de/empfang.php". Leer: Senden ist aus.
pub const ZIEL: &str = "https://diagnose.zepobox.de/empfang.php";
/// Öffentlicher Schlüssel ("age1pq1…", post-quanten-sicher). Leer: Senden ist aus.
pub const SCHLUESSEL: &str = "age1pq18dxrjaae3au8cad0qqcmrzma3rzr0gw4vav9jpy02dyefa327yuqejtx2kmc5996v29xts6ew0rj5vwn522l9ywn7gtvjw236en3zlck3uhcwn9gvuv7xmr0y0dkqdau5yj4kdlqpdmp8qyzvwy2c62z88rf9q2a5w6dc7vz3re5ekxqqa8crxfmqya934ceqlux7g0gtr324gj2576zxg36374r0kafz6e90d3m9rxagzcq9rptpa68e4yyq7qnezsdud5t3zpg4v7u8zzsf8d58pn0jgn0z3dgz5t9nr2gdj7c6wrhu2j89jsp58lkg4azcapg2pcx0v2njwvjmywvwfvexajlu4w8g5ff5r4ce55z2zpjrde5vamq4uqh5t929zfvgjz9d28pujvlhlztynf8dwage4gjnr64qdjrlserxv520tttz0c5fqy6rf5jsvn48de6lqvvgszus65rkcqvsz24r9dnf4eh90gd9p60uzgv7p320kz3zjz4kfr8rfdnq4j7hup4sqgnzf0mkackp0tqfnqxt6z9324ur6p9k6up0zwxad4pljez54gsf0quxld4wrq553n6jcscs9ttp9hsyrwvx0ptzwhc8g4yczggc70t28ed49wjkxc0pgrwmgayjptpcy0apy0mts826z6y3wjkkf3e0almjdf7ldn97gg8nrrvc5023k9xpvcdxey3gcw0fr6jkumeevh8waangugc3u46qvfysjdc35tnhr8s5u3l54mzk5xrxlsqkuv0xgfpvstku7d8wyrf3d59du2s5p69nwu3lrph8gsnkn9fs3d7yds7wfgy3e9ppnnt3mfzcndxserx4zuygdwx6qd3a6urkyhkcmarz9n09dgrfyrmgg6ysdyxpn93d3mpuuaechgeayjjze2ywy9xzj3mppsfalnpnspzr8tfhwld6ky96yncn7xqpet4hdh4032jr9f6w3sjsd34tj0tx62at8z3cwyrkdp9897r28uzr0rq8sj6rwct3zw9cne84kyu55vpwsmylfaxxspl3p2zxwg4qexyrqdhvuw5qz7fj66h0c7skqcksa5mqd6em4ddqvg8w0y52nvdg0ep5hr5u42ntjg6fac8sl24sqyyaq4dakjyj3nyjmkuh9kfhy673pjvnnzf2x5yt8dphxu5sv54lt8cqy9urhdfjed8ellh2uu3ct8ymcjkq7vgdrsh59668wqscztlqe46d56mgjlc47dvjkpfwx06kyywjx2qz0tv9z8ak2d4xsg2vrr999jg50dc3ksw2ag6rzsnd2zg7f7xyz49crwkcy7vyptd62c5c99tfud6k9qa5ftnafm65j6y5smnkpz5j7wtt9txjywdtuu5nz3f4rtvc5x5wmv0z8ya2ymdnpgs322k48mec9a5zsjxmgmn6svpvxncdum5rxgrv68zvqzply2udhvh8dn3dzx2x6yv3ws4wt2p0pn3rg0g5llnywsx7evwj92y5tgn3ufaz3zac2jcvz4rkh45xh3rfyw9v8mk5gvuue5nurjrkej2f9279zkrn9m5hpekpmfv3w7nkdzwqujg3z4ge9g6jkgewg6ntwe8rq7wzamy4ef3ty9ffxggjh89w7p0gpqtu3s2ccr6kwunxxf7pwryvjl0pa5ds0q67yj4y894rxx5xhxwfk4am5tgej4qsm82ge7yue7qy9e7rgrgmwf5rn4q4nvrq443n9gtzzvjlg7tjvnhks5wj9njgstup8yvnjzqf06s2sqsc33cpp239zqv4avtsx795a8eezfut5c75dt6kfz5825zyyeuavzud7ek6faeyknekwkl807wykkmxhxml6s8r364z8t69xhwlqywc5h02wg043xu6540wddnm48xqwtnc0276lskplnl6uhffp2hm49pfs56zv0c";

/// Größter Bericht (die Empfangsstelle nimmt bis 256 KB an)
const MAX_BERICHT: usize = 240 * 1024;
/// So lange bleibt ein Bericht, der nicht gesendet werden konnte (so lange wie die Diagnose selbst)
const AUFHEBEN: Duration = Duration::from_secs(7 * 86_400);

/// Dürfen Berichte gesendet werden? (Einstellung der Eltern; wird mit jeder Runde neu gelesen)
static ERLAUBT: AtomicBool = AtomicBool::new(false);

/// Beim Programmstart, vor dem ersten Schreiben: War die Box über Nacht aus, wird dabei der letzte Tag vorgemerkt
pub fn erlaubnis_lesen(config: &Config) {
    ERLAUBT.store(erlaubt(config), Ordering::Relaxed);
}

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
    let wichtig = |l: &str| l.contains("\"art\":\"befund\"") || l.contains("\"art\":\"kopf\"") || l.contains("\"art\":\"zaehler\"") || l.contains("\"e\":\"TEST");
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
/// automatische Senden aus ist. Nichts wird vorgemerkt oder wiederholt. Ergebnis: Text für die Eltern-App.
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
    let kopf = Kopf { v: FORMAT, version: kopf_version(""), board: Board::Pc, display: Display::Keins, mupihat: false, soloist_alter_tage: None, poweruser: false };
    let zeilen = [
        Zeile { lauf: 1, t: 0, inhalt: Inhalt::Kopf(kopf) },
        Zeile { lauf: 1, t: 5, inhalt: Inhalt::Ereignis(Ereignis::AppStart { vorher: Vorher::Erst, hochgefahren: None }) },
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

/// Vorgemerkte Berichte, der älteste zuerst: Die Empfangsstelle nimmt je Anschluss nur wenige am Tag, und er
/// verfällt als Erster. Zu alte (oder ohne Erlaubnis: alle) werden gelöscht.
fn vorgemerkt(dir: &Path, darf: bool) -> Vec<PathBuf> {
    let Ok(liste) = std::fs::read_dir(ausgang(dir)) else { return Vec::new() };
    let mut bleibt = Vec::new();
    for datei in liste.flatten().map(|e| e.path()).filter(|p| ist_bericht(p)) {
        let seit = std::fs::metadata(&datei).and_then(|m| m.modified()).ok();
        if !darf || seit.and_then(|t| t.elapsed().ok()).is_some_and(|a| a > AUFHEBEN) {
            let _ = std::fs::remove_file(&datei);
        } else {
            bleibt.push((seit, datei));
        }
    }
    bleibt.sort();
    bleibt.into_iter().map(|(_, datei)| datei).collect()
}

async fn runde(http: &reqwest::Client, dir: &Path, darf: bool) {
    for datei in vorgemerkt(dir, darf && bereit()) {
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
    fn eine_woche_ohne_internet_geht_nichts_verloren() {
        let dir = std::env::temp_dir().join(format!("zepobox-diag-ausgang-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(ausgang(&dir)).unwrap();
        // (die Namen sind Zufall: Sie sagen nichts über das Alter)
        for (name, stunden) in [("c", 6 * 24 + 20), ("a", 1), ("d", 7 * 24 + 1), ("b", 4 * 24)] {
            let f = std::fs::File::create(ausgang(&dir).join(format!("{name}.jsonl"))).unwrap();
            f.set_modified(std::time::SystemTime::now() - Duration::from_secs(stunden * 3_600)).unwrap();
        }
        let namen = |darf: bool| vorgemerkt(&dir, darf).iter().map(|p| p.file_stem().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(namen(true), ["c", "b", "a"], "sieben Tage bleiben, der älteste zuerst");
        assert!(!ausgang(&dir).join("d.jsonl").exists(), "danach gelöscht");
        // Eltern haben das Senden ausgeschaltet: alles weg
        assert!(namen(false).is_empty() && std::fs::read_dir(ausgang(&dir)).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(&dir);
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
