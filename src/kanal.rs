//! Update-Kanäle, wie in der MuPiBox: woher eine Box ihre Versionen holt.
//!
//! - `stabil`: die geprüfte Version für den Alltag, eine Veröffentlichung `v1.0` auf GitHub
//! - `dev`: der letzte Entwicklungsstand (die Vorabversion `dev`, bei jeder Änderung neu)
//! - `tag`: ein benannter Entwicklungsstand (`dev-2026-12-23…`), der so bleibt, wie er ist
//!
//! Eingespielt wird von packaging/update.sh mit root-Rechten. Die Box legt dafür nur ihre Wahl ab; das Skript prüft
//! sie noch einmal selbst und nimmt auf einer Karte „nur stabil“ nie etwas anderes.

use std::path::Path;
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, StatusCode};
use serde::Serialize;
use serde_json::Value;

const PAKET: &str = "zepobox-aarch64.tar.gz";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kanal {
    Stabil,
    Dev,
    Tag,
}

impl Kanal {
    fn wort(self) -> &'static str {
        match self {
            Kanal::Stabil => "stabil",
            Kanal::Dev => "dev",
            Kanal::Tag => "tag",
        }
    }

    /// So heißt er in der Schnittstelle für Home Assistant (wie in der MuPiBox)
    pub fn api_name(self) -> &'static str {
        match self {
            Kanal::Stabil => "stable",
            Kanal::Dev => "dev",
            Kanal::Tag => "tag",
        }
    }
}

/// Ein Kanal und, außer bei `dev`, der Name der Version darin (`v1.0`, `dev-2026-12-23`)
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Wahl {
    pub kanal: Kanal,
    pub name: String,
}

impl Wahl {
    /// „stabil v1.0“, „tag dev-2026-12-23“, „dev“ – nur, was es geben kann
    pub fn lesen(kanal: &str, name: &str) -> Option<Self> {
        let (kanal, ok) = match kanal {
            "stabil" => (Kanal::Stabil, stabiler_name(name)),
            "tag" => (Kanal::Tag, tag_name(name)),
            "dev" => (Kanal::Dev, name.is_empty()),
            _ => return None,
        };
        ok.then(|| Self { kanal, name: name.into() })
    }

    fn zeile(&self) -> String {
        format!("{} {}", self.kanal.wort(), self.name).trim_end().to_string()
    }
}

/// `v1.0` oder `v1.0.2`
fn stabiler_name(name: &str) -> bool {
    nummern(name).is_some()
}

fn nummern(name: &str) -> Option<Vec<u32>> {
    let teile: Vec<&str> = name.strip_prefix('v')?.split('.').collect();
    let ok = (2..=3).contains(&teile.len()) && teile.iter().all(|t| (1..=6).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit()));
    ok.then(|| teile.iter().filter_map(|t| t.parse().ok()).collect())
}

/// `dev-2026-12-23`, danach darf noch etwas stehen (`dev-2026-12-23-kanaele`); oder mit Nummer: `dev-0.0.1`
fn tag_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("dev-") else { return false };
    if nummern(&format!("v{rest}")).is_some() {
        return true;
    }
    let muster = rest.len() >= 10 && rest.bytes().take(10).enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() });
    muster && rest.len() <= 70 && rest.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
}

/// Woher die installierte Version kommt (schreibt install.sh); ohne Angabe: Entwicklung, etwas anderes gab es früher nicht
pub fn installiert() -> Wahl {
    let text = std::fs::read_to_string("/opt/zepobox/KANAL").unwrap_or_default();
    let (kanal, name) = text.trim().split_once(' ').unwrap_or((text.trim(), ""));
    Wahl::lesen(kanal, name).unwrap_or(Wahl { kanal: Kanal::Dev, name: String::new() })
}

/// Beim Bau der SD-Karte so festgelegt: Diese Box nimmt nur stabile Versionen
pub fn nur_stabil() -> bool {
    std::fs::read_to_string("/etc/zepobox/install.conf").is_ok_and(|t| t.lines().any(|l| l.trim() == "KANAELE=stabil"))
}

/// Eine Version auf GitHub
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Version {
    pub kanal: Kanal,
    pub name: String,
    /// Kurz-Kennung des Commits
    pub version: String,
    /// Von wann sie ist
    pub datum: String,
}

impl Version {
    pub fn wahl(&self) -> Wahl {
        Wahl { kanal: self.kanal, name: self.name.clone() }
    }
}

/// „Stand: …“ im Text einer Veröffentlichung (siehe build.yml)
fn stand(text: &str) -> Option<&str> {
    let datum = text.split("Stand: ").nth(1)?.split_whitespace().next()?;
    chrono::DateTime::parse_from_rfc3339(datum).is_ok().then_some(datum)
}

fn kurz(sha: &str) -> Option<String> {
    let kurz: String = sha.chars().take(7).take_while(char::is_ascii_hexdigit).collect();
    (kurz.len() == 7).then_some(kurz)
}

/// Eine Veröffentlichung, wie GitHub sie beschreibt. None: Entwurf, ohne Paket oder keine für die Box.
fn version(r: &Value) -> Option<Version> {
    let name = r["tag_name"].as_str()?;
    let vorab = r["prerelease"].as_bool()?;
    // („stabil“ ist nur, was GitHub auch als fertige Version führt)
    let kanal = match name {
        "dev" => Kanal::Dev,
        n if !vorab && stabiler_name(n) => Kanal::Stabil,
        n if vorab && tag_name(n) => Kanal::Tag,
        _ => return None,
    };
    if r["draft"].as_bool() == Some(true) {
        return None;
    }
    // (ohne Paket ist sie gerade erst im Entstehen)
    let paket = r["assets"].as_array()?.iter().find(|a| a["name"] == PAKET)?;
    let text = r["body"].as_str().unwrap_or_default();
    // (bei einer Marke nennt GitHub als Ziel oft nur „main“: dann gilt die Kennung im Text)
    let version = text.split("gebaut aus ").nth(1).and_then(kurz).or_else(|| kurz(r["target_commitish"].as_str()?))?;
    let datum = stand(text).or(paket["updated_at"].as_str()).unwrap_or_default().to_string();
    Some(Version { kanal, name: if kanal == Kanal::Dev { String::new() } else { name.into() }, version, datum })
}

/// Je Kanal die neueste, in der Reihenfolge der Seite: stabil, Entwicklung, letzter Tag
fn neueste(alle: &Value, nur_stabil: bool) -> Vec<Version> {
    let alle: Vec<Version> = alle.as_array().into_iter().flatten().filter_map(version).collect();
    let suche = |k: Kanal| alle.iter().filter(move |v| v.kanal == k);
    // (nach der Nummer: v1.10 ist neuer als v1.9)
    let stabil = suche(Kanal::Stabil).max_by_key(|v| nummern(&v.name));
    // (zwei am selben Tag: die später gebaute)
    let tag = suche(Kanal::Tag).max_by(|a, b| (a.name.get(4..14), &a.datum).cmp(&(b.name.get(4..14), &b.datum)));
    let liste = [stabil, suche(Kanal::Dev).next(), tag];
    liste.into_iter().flatten().filter(|v| !nur_stabil || v.kanal == Kanal::Stabil).cloned().collect()
}

/// Warum es keine Liste gibt
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fehler {
    Offline,
    /// GitHub nimmt ohne Anmeldung nur 60 Anfragen je Stunde und Internetanschluss an: wieder ab (Sekunden seit 1970)
    Gebremst(u64),
}

/// So alt darf die Liste sein: für die Eltern, die gerade nachsehen, und für Home Assistant, das von selbst oft fragt
pub const FRISCH: Duration = Duration::from_secs(60);
pub const STUNDE: Duration = Duration::from_secs(3600);

struct Gemerkt {
    liste: Option<(Instant, Vec<Version>)>,
    gebremst_bis: u64,
}

/// (gesperrt, solange eine Anfrage läuft: Wer gleichzeitig fragt, bekommt dieselbe Antwort)
static GEMERKT: tokio::sync::Mutex<Gemerkt> = tokio::sync::Mutex::const_new(Gemerkt { liste: None, gebremst_bis: 0 });

/// Bremst GitHub mit dieser Antwort? Dann: bis wann (höchstens eine Stunde, falls die Uhr der Box falsch geht)
fn gebremst(status: StatusCode, kopf: &HeaderMap, jetzt: u64) -> Option<u64> {
    if !matches!(status, StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS) {
        return None;
    }
    let zahl = |name: &str| kopf.get(name)?.to_str().ok()?.parse::<u64>().ok();
    let bis = match (zahl("retry-after"), zahl("x-ratelimit-remaining")) {
        (Some(sekunden), _) => jetzt.saturating_add(sekunden),
        (None, Some(0)) => zahl("x-ratelimit-reset")?,
        _ if status == StatusCode::TOO_MANY_REQUESTS => jetzt + 60,
        _ => return None,
    };
    Some(bis.clamp(jetzt + 1, jetzt + 3600))
}

/// Was es auf GitHub gibt, höchstens `alter` alt. Bremst GitHub, gilt die letzte Liste weiter.
pub async fn auf_github(http: &reqwest::Client, alter: Duration) -> Result<Vec<Version>, Fehler> {
    let mut g = GEMERKT.lock().await;
    let jetzt = crate::state::now_secs();
    if let Some((seit, liste)) = &g.liste
        && (seit.elapsed() < alter || jetzt < g.gebremst_bis)
    {
        return Ok(liste.clone());
    }
    if jetzt < g.gebremst_bis {
        return Err(Fehler::Gebremst(g.gebremst_bis));
    }
    let url = format!("https://api.github.com/repos/{}/releases?per_page=100", crate::web::REPO);
    let res = http.get(&url).header("Accept", "application/vnd.github+json").send().await.map_err(|_| Fehler::Offline)?;
    let status = res.status();
    let liste = if status == StatusCode::NOT_FOUND {
        Vec::new()
    } else if status.is_success() {
        neueste(&res.json().await.map_err(|_| Fehler::Offline)?, nur_stabil())
    } else {
        crate::diagnose::dienst_fehler(crate::diagnose::ereignis::Dienst::Github, crate::diagnose::ereignis::DienstFehlerArt::Status, Some(status.as_u16()));
        let Some(bis) = gebremst(status, res.headers(), jetzt) else { return Err(Fehler::Offline) };
        log::warn!("GitHub bremst für {} s", bis - jetzt);
        g.gebremst_bis = bis;
        return g.liste.as_ref().map(|(_, liste)| liste.clone()).ok_or(Fehler::Gebremst(bis));
    };
    g.liste = Some((Instant::now(), liste.clone()));
    Ok(liste)
}

/// Der Kanal, aus dem diese Box ihre Updates bekommt
pub fn eigener() -> Kanal {
    if nur_stabil() { Kanal::Stabil } else { installiert().kanal }
}

/// Die neueste Version im Kanal dieser Box, wenn sie eine andere ist als die installierte.
/// Äußeres None: GitHub nicht erreichbar oder gebremst.
pub async fn neuer(http: &reqwest::Client) -> Option<Option<Version>> {
    let eigener = eigener();
    let alle = auf_github(http, FRISCH).await.ok()?;
    Some(alle.into_iter().find(|v| v.kanal == eigener && v.version != crate::web::installed_version()))
}

/// Update starten: Die Wahl kommt in eine Datei, den Rest macht der Dienst mit root-Rechten (polkit erlaubt nur den Start)
pub async fn starten(wunsch: &Path, wahl: &Wahl) -> anyhow::Result<()> {
    tokio::fs::write(wunsch, format!("{}\n", wahl.zeile())).await?;
    let status = tokio::process::Command::new("systemctl").args(["start", "--no-block", "zepobox-update.service"]).status().await?;
    if !status.success() {
        let _ = tokio::fs::remove_file(wunsch).await;
        anyhow::bail!("systemctl start zepobox-update: {status}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn r(name: &str, vorab: bool, text: &str) -> Value {
        json!({ "tag_name": name, "prerelease": vorab, "draft": false, "target_commitish": "main", "body": text,
            "assets": [{ "name": PAKET, "updated_at": "2026-12-01T00:00:00Z" }] })
    }

    fn text(sha: &str, tag: &str) -> String {
        format!("Automatisch gebaut aus {sha}. Stand: 2026-12-{tag}T10:00:00Z")
    }

    #[test]
    fn nur_bekannte_worte() {
        for (kanal, name) in [("stabil", "v1.0"), ("stabil", "v1.12.3"), ("dev", ""), ("tag", "dev-2026-12-23"), ("tag", "dev-2026-12-23-kanaele.2"), ("tag", "dev-0.0.1"), ("tag", "dev-1.2")] {
            let wahl = Wahl::lesen(kanal, name).unwrap_or_else(|| panic!("{kanal} {name}"));
            assert_eq!(wahl.zeile(), format!("{kanal} {name}").trim_end());
        }
        for (kanal, name) in [
            ("stabil", ""), ("stabil", "v1"), ("stabil", "v1.0.0.0"), ("stabil", "v1.x"), ("stabil", "dev"), ("stabil", "v1.0\nboese"), ("dev", "v1.0"), ("beta", ""),
            ("tag", "dev"), ("tag", "dev-heute"), ("tag", "dev-2026-12-23/../../x"), ("tag", "dev-2026-12-23 x"), ("tag", "dev-2026-12-23$(x)"), ("tag", "v1.0"), ("tag", "dev-0.0.1.1"), ("tag", "dev-1"), ("tag", "dev-0.0.1-x"), ("tag", "dev-0..1"),
        ] {
            assert!(Wahl::lesen(kanal, name).is_none(), "{kanal} {name}");
        }
    }

    #[test]
    fn neueste_je_kanal() {
        let mut halb = r("v3.0", false, &text("9999999", "25"));
        halb["assets"] = json!([]);
        let mut entwurf = r("v4.0", false, &text("8888888", "25"));
        entwurf["draft"] = json!(true);
        let alle = json!([
            r("dev", true, &text("ddddddd", "23")),
            r("dev-2026-12-20", true, &text("aaaaaaa", "20")),
            r("dev-2026-12-22-z", true, &text("bbbbbbb", "21")),
            r("dev-2026-12-22-a", true, &text("ccccccc", "22")),
            r("v1.9", false, &text("1111111", "10")),
            r("v1.10", false, &text("2222222", "09")),
            // (eine Vorabversion ist nie stabil, auch wenn sie so heißt)
            r("v2.0", true, &text("3333333", "24")),
            r("poweruser", true, &text("4444444", "24")),
            halb,
            entwurf,
        ]);
        let v: Vec<_> = neueste(&alle, false).into_iter().map(|v| (v.kanal, v.name, v.version)).collect();
        let soll = [(Kanal::Stabil, "v1.10", "2222222"), (Kanal::Dev, "", "ddddddd"), (Kanal::Tag, "dev-2026-12-22-a", "ccccccc")];
        assert_eq!(v, soll.map(|(k, n, s)| (k, n.to_string(), s.to_string())));
        // Karte „nur stabil“: alles andere gibt es für sie nicht
        let v = neueste(&alle, true);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].kanal, Kanal::Stabil);
        assert!(neueste(&json!([r("dev", true, &text("ddddddd", "23"))]), true).is_empty());
        assert!(neueste(&json!({ "message": "?" }), false).is_empty());
    }

    /// GitHub sortiert nach dem Namen: dev-0.0.10 steht dort hinter dev-0.0.9. Es gilt trotzdem als das neueste
    #[test]
    fn zweistellige_nummer_ist_neuer() {
        let alle = json!([r("dev-0.0.9", true, &text("9999999", "20")), r("dev-0.0.2", true, &text("2222222", "10")), r("dev-0.0.10", true, &text("aaaaaaa", "21"))]);
        let v = neueste(&alle, false);
        assert_eq!((v.len(), v[0].name.as_str()), (1, "dev-0.0.10"));
    }

    #[test]
    fn bremse_von_github() {
        let kopf = |paare: &[(&'static str, &str)]| paare.iter().map(|(k, v)| (axum::http::HeaderName::from_static(k), v.parse().unwrap())).collect::<HeaderMap>();
        let leer = kopf(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "10700")]);
        assert_eq!(gebremst(StatusCode::FORBIDDEN, &leer, 10_000), Some(10_700));
        // (die Uhr der Box geht falsch: nie länger als eine Stunde)
        assert_eq!(gebremst(StatusCode::FORBIDDEN, &leer, 1_000), Some(4_600));
        assert_eq!(gebremst(StatusCode::TOO_MANY_REQUESTS, &kopf(&[("retry-after", "30")]), 10_000), Some(10_030));
        // Andere Fehler sind keine Bremse
        assert_eq!(gebremst(StatusCode::FORBIDDEN, &kopf(&[("x-ratelimit-remaining", "12")]), 10_000), None);
        assert_eq!(gebremst(StatusCode::BAD_GATEWAY, &leer, 10_000), None);
    }

    #[test]
    fn kennung_und_datum() {
        let mut v = r("dev", true, "ohne Angaben");
        assert!(version(&v).is_none());
        v["target_commitish"] = json!("31df63a0c2b1");
        let v = version(&v).unwrap();
        assert_eq!((v.version.as_str(), v.datum.as_str()), ("31df63a", "2026-12-01T00:00:00Z"));
        assert_eq!(stand("gebaut aus 31df63a. Stand: 2026-12-22T21:00:00Z"), Some("2026-12-22T21:00:00Z"));
        assert_eq!(stand("Stand: gestern"), None);
    }
}
