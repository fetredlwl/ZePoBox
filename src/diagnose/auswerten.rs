//! Am PC: Schlüssel erzeugen und Diagnose-Dateien auswerten.
//!
//! ```text
//! zepobox --diagnose-schluessel diagnose-schluessel.age
//! zepobox --diagnose-auswerten ORDNER [--schluessel diagnose-schluessel.age] [--ausgabe bericht.md] [--archiv ORDNER]
//! ```
//!
//! Der private Schlüssel wird mit einem Passwort verschlüsselt gespeichert (age/scrypt) und bleibt auf dem PC.
//! Jede Zeile einer Diagnose-Datei wird gegen das feste Format geprüft; was nicht passt, wird verworfen.

use anyhow::Context;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use age::secrecy::{ExposeSecret, SecretString};
use serde_json::Value;

use super::ereignis::{Befund, Ereignis, Inhalt, Kopf, Leistung, MessOffen, Sicher, SignalStufe, Test, TestErgebnis, TonErgebnis, TonSchritt, Ursache, Zeile, Zustand, kopf_version, panik_datei};
use super::muster;

/// Neues Schlüsselpaar: privater Schlüssel mit Passwort in `pfad`, öffentlicher auf den Bildschirm
pub fn schluessel_erzeugen(pfad: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(!pfad.exists(), "{} gibt es schon – nicht überschreiben", pfad.display());
    // (Ordner anlegen, bevor nach dem Passwort gefragt wird)
    if let Some(ordner) = pfad.parent().filter(|o| !o.as_os_str().is_empty()) {
        std::fs::create_dir_all(ordner).with_context(|| format!("Ordner {} anlegen", ordner.display()))?;
    }
    println!("Neuer Schlüssel für die Diagnose.\nDas Passwort schützt den privaten Schlüssel. Ohne Passwort sind die Berichte nicht lesbar.");
    let pw = rpassword::prompt_password("Passwort (mind. 12 Zeichen): ")?;
    anyhow::ensure!(pw.chars().count() >= 12, "Das Passwort ist zu kurz");
    let pw2 = rpassword::prompt_password("Passwort wiederholen: ")?;
    anyhow::ensure!(pw == pw2, "Die Passwörter sind verschieden");
    let privat = age::pq::Identity::generate();
    let empfaenger = age::scrypt::Recipient::new(SecretString::from(pw));
    let geheim = age::encrypt(&empfaenger, privat.to_string().expose_secret().as_bytes()).map_err(|e| anyhow::anyhow!("{e}"))?;
    std::fs::write(pfad, geheim).with_context(|| format!("{} schreiben", pfad.display()))?;
    println!("\nGespeichert: {}", pfad.display());
    println!("Bitte eine Sicherung offline ablegen (z. B. USB-Stick). Nie ins Repository, nie auf den Webspace.\n");
    println!("Öffentlicher Schlüssel (kommt in src/diagnose/senden.rs, darf jeder sehen):\n\n{}\n", privat.to_public());
    Ok(())
}

fn privat_laden(pfad: &Path, passwort: Option<String>) -> anyhow::Result<age::pq::Identity> {
    let geheim = std::fs::read(pfad).map_err(|e| anyhow::anyhow!("{}: {e}", pfad.display()))?;
    let pw = match passwort {
        Some(p) => p,
        None => rpassword::prompt_password("Passwort des Schlüssels: ")?,
    };
    let id = age::scrypt::Identity::new(SecretString::from(pw));
    let klar = age::decrypt(&id, &geheim).map_err(|_| anyhow::anyhow!("Passwort falsch oder Datei beschädigt"))?;
    let text = String::from_utf8(klar)?;
    text.trim().parse().map_err(|e| anyhow::anyhow!("Schlüssel: {e}"))
}

/// Eine Zeile prüfen: muss genau dem Format entsprechen (keine fremden Felder, Texte nur wie erlaubt)
pub fn pruefen(zeile: &str) -> Option<Zeile> {
    let roh: Value = serde_json::from_str(zeile).ok()?;
    let z: Zeile = serde_json::from_value(roh.clone()).ok()?;
    if serde_json::to_value(&z).ok()? != roh {
        return None;
    }
    let ok = match &z.inhalt {
        Inhalt::Kopf(k) => kopf_version(&k.version) == k.version,
        Inhalt::Ereignis(Ereignis::Panik { datei, .. }) => panik_datei(datei) == *datei,
        Inhalt::Ereignis(Ereignis::Meldung { abdruck: Some(a), .. }) => muster::abdruck_ok(a),
        _ => true,
    };
    ok.then_some(z)
}

/// Ein Bericht (eine Datei) nach Prüfung
struct Bericht {
    name: String,
    zeilen: Vec<Zeile>,
    verworfen: usize,
}

pub fn auswerten(args: &[String]) -> anyhow::Result<()> {
    let mut ordner = None;
    let mut schluessel = None;
    let mut ausgabe = None;
    let mut passwort = None;
    let mut archiv: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--schluessel" => schluessel = it.next().map(PathBuf::from),
            // (für die tägliche Auswertung ohne Nachfrage: tools/diagnose-abholen.ps1 schickt es über stdin)
            "--passwort-stdin" => {
                let mut zeile = String::new();
                std::io::stdin().read_line(&mut zeile)?;
                passwort = Some(zeile.trim_start_matches('\u{feff}').trim_end_matches(['\r', '\n']).to_string());
            }
            // (schon ausgewertete Berichte: nur für die Lücken in den Laufnummern)
            "--archiv" => archiv = it.next().map(PathBuf::from),
            "--ausgabe" => ausgabe = it.next().map(PathBuf::from),
            _ => ordner = Some(PathBuf::from(a)),
        }
    }
    let ordner = ordner.ok_or_else(|| anyhow::anyhow!("Aufruf: zepobox --diagnose-auswerten ORDNER [--schluessel DATEI] [--ausgabe bericht.md]"))?;
    let dateien = if ordner.is_dir() { berichte_in(&ordner)? } else { vec![ordner.clone()] };
    anyhow::ensure!(!dateien.is_empty(), "Keine Berichte (*.age, *.jsonl) in {}", ordner.display());
    let privat = if dateien.iter().any(|p| p.extension().is_some_and(|e| e == "age")) {
        let s = schluessel.ok_or_else(|| anyhow::anyhow!("Verschlüsselte Berichte: bitte --schluessel DATEI angeben"))?;
        Some(privat_laden(&s, passwort)?)
    } else {
        None
    };
    let (berichte, unlesbar) = berichte_lesen(&dateien, privat.as_ref())?;
    let mut text = bericht(&berichte, unlesbar, &alter_aus_git(&berichte));
    let frueher = match archiv.filter(|a| a.is_dir()) {
        Some(a) => berichte_lesen(&berichte_in(&a)?, privat.as_ref())?.0,
        None => Vec::new(),
    };
    text.push_str(&meldungen_der_boxen(frueher.iter().chain(&berichte), chrono::Local::now().date_naive()));
    let ziel = ausgabe.unwrap_or_else(|| if ordner.is_dir() { ordner.join("bericht.md") } else { PathBuf::from("bericht.md") });
    std::fs::write(&ziel, &text)?;
    let befunde: usize = berichte.iter().map(|b| b.zeilen.iter().filter(|z| matches!(z.inhalt, Inhalt::Befund(_))).count()).sum();
    println!("{} Berichte, {} Befunde. Auswertung: {}", berichte.len(), befunde, ziel.display());
    Ok(())
}

/// Ein Ereignis kurz: Name und Felder („SOLOIST_ENDE signal=9 laufzeit_s=42“)
fn kurz(e: &Ereignis) -> String {
    let v = serde_json::to_value(e).unwrap_or(Value::Null);
    let mut s = v["e"].as_str().unwrap_or("?").to_string();
    if let Some(o) = v.as_object() {
        for (k, w) in o.iter().filter(|(k, _)| *k != "e") {
            let w = match w {
                Value::String(x) => x.clone(),
                other => other.to_string(),
            };
            let _ = write!(s, " {k}={w}");
        }
    }
    s
}

fn prozent(teil: usize, ganz: usize) -> String {
    (teil * 100).checked_div(ganz).map_or_else(|| "–".into(), |p| format!("{p} %"))
}

fn name<T: serde::Serialize>(x: &T) -> String {
    serde_json::to_value(x).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| "?".into())
}

fn median(mut v: Vec<u64>) -> String {
    if v.is_empty() {
        return "–".into();
    }
    v.sort_unstable();
    format!("{} ms (n={}, 90 %: {} ms)", v[v.len() / 2], v.len(), v[(v.len() * 9 / 10).min(v.len() - 1)])
}

/// Merkmale eines Zustands, die oft mit Problemen zusammenhängen
fn merkmale(z: &Zustand) -> Vec<&'static str> {
    let mut m = Vec::new();
    if z.netz.signal == Some(SignalStufe::Schwach) {
        m.push("WLAN schwach");
    }
    if !z.netz.wlan {
        m.push("kein WLAN");
    }
    if z.netz.internet == Some(false) {
        m.push("kein Internet");
    }
    if z.system.unterspannung == Some(true) || z.system.unterspannung_seit_start == Some(true) {
        m.push("Unterspannung");
    }
    if z.system.ram_frei_mb.is_some_and(|r| r <= 50) {
        m.push("Speicher knapp");
    }
    if z.system.temp_c.is_some_and(|t| t >= 70) {
        m.push("warm (≥ 70 °C)");
    }
    m
}

fn berichte_in(ordner: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut dateien: Vec<PathBuf> = std::fs::read_dir(ordner)?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "age" || e == "jsonl")).collect();
    dateien.sort();
    Ok(dateien)
}

/// Berichte entschlüsseln und jede Zeile prüfen. Dazu: wie viele Dateien nicht zu entschlüsseln waren
fn berichte_lesen(dateien: &[PathBuf], privat: Option<&age::pq::Identity>) -> anyhow::Result<(Vec<Bericht>, usize)> {
    let mut berichte = Vec::new();
    let mut unlesbar = 0;
    for p in dateien {
        let roh = std::fs::read(p)?;
        let text = if p.extension().is_some_and(|e| e == "age") {
            let Some(klar) = privat.and_then(|id| age::decrypt(id, &roh).ok()) else {
                unlesbar += 1;
                continue;
            };
            String::from_utf8_lossy(&klar).into_owned()
        } else {
            String::from_utf8_lossy(&roh).into_owned()
        };
        let mut zeilen = Vec::new();
        let mut verworfen = 0;
        for l in text.lines().filter(|l| !l.trim().is_empty()) {
            match pruefen(l) {
                Some(z) => zeilen.push(z),
                None => verworfen += 1,
            }
        }
        berichte.push(Bericht { name: p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), zeilen, verworfen });
    }
    Ok((berichte, unlesbar))
}

/// Mehr fehlende Laufnummern am Stück: Dann ist es eher eine andere Box als eine Lücke
const LUECKE_MAX: u32 = 10;

/// Empfangstag aus dem Dateinamen („20260102-….age“)
fn empfangen(name: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(name.get(..8)?, "%Y%m%d").ok()
}

/// Wann kam zuletzt etwas, und fehlt dazwischen ein Programmstart? Die Berichte tragen absichtlich keine Kennung der Box:
/// Zusammen gehört nur, was mit den Laufnummern aneinander anschließt. Das ist eine Schätzung, keine Zuordnung
fn meldungen_der_boxen<'a>(berichte: impl Iterator<Item = &'a Bericht>, heute: chrono::NaiveDate) -> String {
    let mut liste: Vec<(chrono::NaiveDate, BTreeSet<u32>)> =
        berichte.filter_map(|b| Some((empfangen(&b.name)?, b.zeilen.iter().map(|z| z.lauf).collect::<BTreeSet<_>>()))).filter(|(_, l)| !l.is_empty()).collect();
    liste.sort_by_key(|(tag, l)| (*tag, l.first().copied()));
    let mut reihen: Vec<(chrono::NaiveDate, BTreeSet<u32>)> = Vec::new();
    for (tag, laeufe) in liste {
        let (von, bis) = (laeufe.first().copied().unwrap_or(0), laeufe.last().copied().unwrap_or(0));
        // (Abstand 0: schließt an oder überschneidet sich; ein Bericht kann auch später kommen als der nächste)
        let abstand = |r: &BTreeSet<u32>| {
            let (erster, letzter) = (r.first().copied().unwrap_or(0), r.last().copied().unwrap_or(0));
            von.saturating_sub(letzter.saturating_add(1)).max(erster.saturating_sub(bis.saturating_add(1)))
        };
        let passt = reihen.iter_mut().filter(|(_, r)| abstand(r) <= LUECKE_MAX).min_by_key(|(_, r)| (abstand(r), r.last().copied().unwrap_or(0).abs_diff(von)));
        match passt {
            Some((zuletzt, r)) => {
                *zuletzt = tag.max(*zuletzt);
                r.extend(laeufe);
            }
            None => reihen.push((tag, laeufe)),
        }
    }
    let mut o = String::from("\n## Kommen noch Berichte?\n\n");
    let tage = |tag: chrono::NaiveDate| (heute - tag).num_days().max(0);
    match reihen.iter().map(|r| r.0).max() {
        None => o.push_str("Kein Bericht mit Datum im Namen: nicht zu sagen.\n"),
        Some(tag) => {
            let _ = writeln!(o, "- Letzter Bericht: {tag}, **seit {} Tagen kein neuer**", tage(tag));
            let _ = writeln!(o, "- Die Berichte haben keine Kennung. Jede Reihe ist eine Folge von Laufnummern, die zusammenpassen: vermutlich eine Box, sicher ist das nicht.\n");
            let _ = writeln!(o, "| Reihe | Laufnummern | es fehlen | zuletzt | seit Tagen |\n|---:|---|---|---|---:|");
            for (n, (zuletzt, laeufe)) in reihen.iter().enumerate() {
                let (von, bis) = (laeufe.first().copied().unwrap_or(0), laeufe.last().copied().unwrap_or(0));
                let fehlen: Vec<String> = (von..=bis).filter(|l| !laeufe.contains(l)).map(|l| l.to_string()).collect();
                let _ = writeln!(o, "| {} | {von}–{bis} | {} | {zuletzt} | {} |", n + 1, if fehlen.is_empty() { "–".into() } else { fehlen.join(", ") }, tage(*zuletzt));
            }
        }
    }
    o
}

/// Von Eltern gemeldet: Bericht, Lauf, Zeit, Bereich, Ereignisse der 5 Minuten davor
type Gemeldet<'a> = (&'a str, u32, u64, super::ereignis::Bereich, Vec<(u64, Ereignis)>);

/// Was um einen Fehlschlag herum passierte: Bericht, Lauf, Beginn, Ereignisse
type Ablauf = (String, u32, u64, Vec<(u64, Ereignis)>);

/// Je Version (7 Zeichen der Commit-Kennung): Datum und wie viele Änderungen am Programm seitdem dazukamen
type Alter = HashMap<String, (String, usize)>;

/// Fragt Git im aktuellen Ordner. Unbekannte Versionen fehlen im Ergebnis.
fn alter_aus_git(berichte: &[Bericht]) -> Alter {
    let git = |args: &[&str]| -> Option<String> {
        let a = std::process::Command::new("git").args(args).output().ok().filter(|a| a.status.success())?;
        Some(String::from_utf8_lossy(&a.stdout).trim().to_string()).filter(|t| !t.is_empty())
    };
    let mut alter = Alter::new();
    for z in berichte.iter().flat_map(|b| &b.zeilen) {
        let Inhalt::Kopf(k) = &z.inhalt else { continue };
        // (kommt aus dem Internet: nur eine echte Commit-Kennung geht an Git)
        if k.version.len() != 7 || !k.version.chars().all(|c| c.is_ascii_hexdigit()) || alter.contains_key(&k.version) {
            continue;
        }
        let Some(datum) = git(&["show", "-s", "--format=%cs", &format!("{}^{{commit}}", k.version)]) else { continue };
        let bereich = format!("{}..origin/main", k.version);
        let Some(n) = git(&["rev-list", "--count", &bereich, "--", "src", "ui", "web", "packaging"]).and_then(|n| n.parse().ok()) else { continue };
        alter.insert(k.version.clone(), (datum, n));
    }
    alter
}

/// So viele Abläufe zeigt der Bericht je Befund
const BEISPIELE: usize = 5;

/// Wie viele Änderungen ist die Version zurück? (auch „c392d72 (Poweruser)“)
fn zurueck(alter: &Alter, version: &str) -> Option<usize> {
    alter.get(version.split(' ').next().unwrap_or_default()).map(|(_, n)| *n)
}

fn alter_text(alter: &Alter, version: &str) -> String {
    match alter.get(version.split(' ').next().unwrap_or_default()) {
        Some((datum, 0)) => format!("{datum}, aktuell"),
        Some((datum, n)) => format!("{datum}, {n} Änderungen zurück"),
        None => "unbekannt".into(),
    }
}

/// Version, wie sie im Bericht steht: Die Test-Box des Entwicklers ist von den anderen zu unterscheiden
fn version_text(k: &Kopf) -> String {
    if k.poweruser { format!("{} (Poweruser)", k.version) } else { k.version.clone() }
}

/// Die Box hat sich selbst getestet: Was ging nicht, und was passierte dabei?
fn poweruser(berichte: &[Bericht]) -> String {
    #[derive(Default)]
    struct Zahl {
        ok: usize,
        fehler: usize,
        wackelig: usize,
        abgebrochen: usize,
        uebersprungen: usize,
        stellen: BTreeMap<(String, u32), usize>,
        /// Der jüngste Fehlschlag
        ablauf: Option<Ablauf>,
    }
    let mut tests: BTreeMap<Test, Zahl> = BTreeMap::new();
    let mut runden = 0;
    // je Schritt: was kam heraus, wie laut, wie lange bis zum Ton
    type Ton = (BTreeMap<TonErgebnis, usize>, Vec<i8>, Vec<u64>);
    let mut ton: BTreeMap<TonSchritt, Ton> = BTreeMap::new();
    let (mut messung, mut tabelle) = (Vec::new(), Vec::new());
    for b in berichte {
        let mut versionen: HashMap<u32, String> = HashMap::new();
        let mut beginn: HashMap<u32, usize> = HashMap::new();
        for (n, z) in b.zeilen.iter().enumerate() {
            match &z.inhalt {
                Inhalt::Kopf(k) => {
                    versionen.insert(z.lauf, k.version.clone());
                }
                Inhalt::Ereignis(Ereignis::TestRunde { .. }) => runden += 1,
                Inhalt::Ereignis(Ereignis::TestTon { schritt, ergebnis, pegel_db, bis_ton_ms }) => {
                    let t = ton.entry(*schritt).or_default();
                    *t.0.entry(*ergebnis).or_default() += 1;
                    // (der Pegel zählt nur, wo es zu hören war: Er zeigt, wie nah die Grenze ist)
                    t.1.extend(pegel_db.filter(|_| *ergebnis == TonErgebnis::Hoerbar));
                    t.2.extend(*bis_ton_ms);
                }
                Inhalt::Ereignis(e @ Ereignis::SoloistMisst { schritt, ziel, zeile, zu_spaet, offen, laeuft, box_nummer, hinweis, ms, davor, danach, .. }) => {
                    let zahl = |n: &Option<u32>| n.map_or_else(|| "?".into(), |n| n.to_string());
                    let urteil = match (offen, zeile, zu_spaet) {
                        (Some(MessOffen::Ausgelassen), ..) => "**nicht geprüft**, keine Zeit mehr".into(),
                        (Some(MessOffen::Unterbrochen), ..) => "**unterbrochen**, nicht zu Ende geprüft".into(),
                        (None, Some(z), false) => format!("**falsch** (Zeile {z})"),
                        (None, Some(z), true) => format!("**falsch** (Zeile {z}), zu spät"),
                        (None, None, true) => "richtig, aber zu spät".into(),
                        (None, None, false) => "ok".into(),
                    };
                    let zeit = ms.map_or_else(|| "–".into(), |ms| format!("{:.1} s", ms as f64 / 1000.0));
                    tabelle.push(format!("| {} | {ziel} | {} | {box_nummer} | {} | {zeit} | {} / {} | {urteil} |", name(schritt), zahl(laeuft), if *hinweis { "ja" } else { "nein" }, zahl(davor), zahl(danach)));
                    messung.push(serde_json::to_string(e).unwrap_or_default());
                }
                Inhalt::Ereignis(Ereignis::TestStart { .. }) => {
                    beginn.insert(z.lauf, n);
                }
                Inhalt::Ereignis(Ereignis::Test { test, ergebnis, zeile, .. }) => {
                    let t = tests.entry(*test).or_default();
                    match ergebnis {
                        TestErgebnis::Ok => t.ok += 1,
                        TestErgebnis::Fehler => t.fehler += 1,
                        TestErgebnis::Wackelig => t.wackelig += 1,
                        TestErgebnis::Abgebrochen => t.abgebrochen += 1,
                        TestErgebnis::Uebersprungen => t.uebersprungen += 1,
                    }
                    if let Some(zeile) = zeile {
                        *t.stellen.entry((versionen.get(&z.lauf).cloned().unwrap_or_else(|| "?".into()), *zeile)).or_default() += 1;
                    }
                    // (abgebrochen meldet erst der nächste Start: Der Ablauf steht im Lauf davor)
                    let (lauf, ende) = if *ergebnis == TestErgebnis::Abgebrochen { (z.lauf.wrapping_sub(1), u64::MAX) } else { (z.lauf, z.t) };
                    if !matches!(ergebnis, TestErgebnis::Ok | TestErgebnis::Uebersprungen)
                        && let Some(von) = beginn.get(&lauf)
                    {
                        let dazu = b.zeilen[*von..n]
                            .iter()
                            .filter(|x| x.lauf == lauf && x.t <= ende)
                            .filter_map(|x| if let Inhalt::Ereignis(e) = &x.inhalt { Some((x.t, e.clone())) } else { None })
                            .collect();
                        t.ablauf = Some((b.name.clone(), lauf, b.zeilen[*von].t, dazu));
                    }
                }
                _ => {}
            }
        }
    }
    // (Strom weg oder Bericht geholt, während `titel_lang` läuft: Das Ergebnis fehlt, die fertigen Schritte zählen trotzdem)
    if tests.is_empty() && messung.is_empty() {
        return String::new();
    }
    let mut o = String::new();
    let schlecht = |z: &Zahl| z.fehler + z.abgebrochen + z.wackelig;
    let rot = tests.values().filter(|z| z.fehler + z.abgebrochen > 0).count();
    let gelb = tests.values().filter(|z| z.fehler + z.abgebrochen == 0 && z.wackelig > 0).count();
    let _ = writeln!(o, "## Poweruser-Tests (die Box testet sich selbst)\n");
    let _ = writeln!(o, "{runden} ganze Runden, {} verschiedene Tests: **{rot} mit Fehlern, {gelb} wackelig**. Die Zeile meint src/poweruser/pruefungen.rs in dieser Version.\n", tests.len());
    let _ = writeln!(o, "| Test | ok | Fehler | wackelig | abgebrochen | übersprungen | Stellen |");
    let _ = writeln!(o, "|---|---:|---:|---:|---:|---:|---|");
    let mut liste: Vec<_> = tests.iter().collect();
    liste.sort_by_key(|(_, z)| std::cmp::Reverse((z.fehler + z.abgebrochen, z.wackelig)));
    for (t, z) in &liste {
        let stellen = z.stellen.iter().map(|((v, zeile), n)| format!("{v}:{zeile} ({n})")).collect::<Vec<_>>().join(", ");
        let _ = writeln!(o, "| {} | {} | {} | {} | {} | {} | {stellen} |", name(*t), z.ok, z.fehler, z.wackelig, z.abgebrochen, z.uebersprungen);
    }
    if !ton.is_empty() {
        let _ = writeln!(o, "\n### Kam Ton?\n\nGemessen am **digitalen Ausgang** der Box. Ob Verstärker und Lautsprecher tönen, kann sie nicht hören.\n");
        let _ = writeln!(o, "| Schritt | Ergebnis | leisester Pegel | bis zum Ton: kürzeste / mittlere / längste Zeit |\n|---|---|---:|---|");
        for (schritt, (ergebnisse, pegel, zeiten)) in &mut ton {
            let ergebnisse = ergebnisse.iter().map(|(e, n)| format!("{n}× {}", name(e))).collect::<Vec<_>>().join(", ");
            let pegel = pegel.iter().min().map_or_else(|| "–".into(), |p| format!("{p} dB"));
            zeiten.sort_unstable();
            let s = |ms: u64| format!("{:.1}", ms as f64 / 1000.0);
            let zeit = match zeiten.as_slice() {
                [] => "–".into(),
                z => format!("{} / {} / {} s ({}-mal)", s(z[0]), s(z[z.len() / 2]), s(z[z.len() - 1]), z.len()),
            };
            let _ = writeln!(o, "| {} | {ergebnisse} | {pegel} | {zeit} |", name(schritt));
        }
    }
    if !messung.is_empty() {
        let _ = writeln!(o, "\n### Lange Playlists: Schritt für Schritt\n\n| Schritt | Lied gewählt | läuft wirklich | Box zeigt | Hinweis | bis zum Ton | Soloist nennt davor / danach | Urteil |\n|---|---:|---:|---:|---|---:|---:|---|\n{}\n\nAlle Zahlen. Bedeutung der Zahlen: src/diagnose/ereignis.rs, `SoloistMisst`.\n\n```\n{}\n```", tabelle.join("\n"), messung.join("\n"));
    }
    let _ = writeln!(o);
    for (t, z) in liste.iter().filter(|(_, z)| schlecht(z) > 0).take(12) {
        let Some((bericht, lauf, von, ereignisse)) = &z.ablauf else { continue };
        let _ = writeln!(o, "### {} – zuletzt: {bericht} · Lauf {lauf}\n\n```", name(*t));
        let anfang = ereignisse.len().saturating_sub(40);
        for (te, e) in &ereignisse[anfang..] {
            let _ = writeln!(o, "{:>+9.1} s  {}", (*te as f64 - *von as f64) / 1000.0, kurz(e));
        }
        let _ = writeln!(o, "```\n");
    }
    o
}

/// Schätzung: So viel bleibt auf einem Pi Zero 2 W (512 MB) nach Abzug für Grafik und Kernel
const ZERO_RAM_MB: u32 = 420;
/// Bis hierher passt es bequem, ab dem zweiten Wert wird es zu eng (belegter Speicher, Höchstwert)
const ZERO_BEQUEM_MB: u32 = 350;
const ZERO_ENG_MB: u32 = 400;
/// So viele Viertelstunden mit Wiedergabe braucht ein Urteil (zusammen 5 Stunden)
const ZERO_MINDESTENS: usize = 20;

/// Speicher und Prozessor im Alltag, getrennt nach Gerät und danach, ob sich die Box gerade selbst testet
fn leistung(berichte: &[Bericht]) -> String {
    let mut gruppen: BTreeMap<(String, bool), Vec<&Leistung>> = BTreeMap::new();
    for b in berichte {
        let mut kopf = None;
        for z in &b.zeilen {
            match &z.inhalt {
                Inhalt::Kopf(k) => kopf = Some((name(&k.board), k.poweruser)),
                Inhalt::Leistung(l) => gruppen.entry(kopf.clone().unwrap_or(("?".into(), false))).or_default().push(l),
                _ => {}
            }
        }
    }
    let mut o = String::new();
    if gruppen.is_empty() {
        return o;
    }
    let _ = writeln!(o, "## Leistung (reicht ein Pi Zero 2 W?)\n");
    let _ = writeln!(o, "Je Viertelstunde eine Zeile, auf der Box nur mitgelesen. „Belegt“ = gesamt minus verfügbar, alles zusammen mit dem System.\n");
    for ((board, selbsttest), l) in &gruppen {
        let mitte = |f: &dyn Fn(&Leistung) -> Option<u32>| -> String {
            let mut v: Vec<u32> = l.iter().filter_map(|x| f(x)).collect();
            v.sort_unstable();
            if v.is_empty() { "–".into() } else { v[v.len() / 2].to_string() }
        };
        let hoechst = |f: &dyn Fn(&Leistung) -> Option<u32>| l.iter().filter_map(|x| f(x)).max();
        let text = |v: Option<u32>| v.map_or("–".into(), |v| v.to_string());
        let spielt = l.iter().filter(|x| x.wiedergabe).count();
        let _ = writeln!(o, "### {board}{} – {} Viertelstunden, davon {spielt} mit Wiedergabe\n", if *selbsttest { ", mit Selbsttest" } else { "" }, l.len());
        let _ = writeln!(o, "| Wert | üblich | Höchstwert |\n|---|---:|---:|");
        let belegt = hoechst(&|x| Some(x.ram_gesamt_mb.saturating_sub(x.ram_frei_min_mb))).unwrap_or(0);
        let _ = writeln!(o, "| Arbeitsspeicher belegt (MB, von {}) | {} | {belegt} |", text(hoechst(&|x| Some(x.ram_gesamt_mb))), mitte(&|x| Some(x.ram_gesamt_mb.saturating_sub(x.ram_frei_mittel_mb))));
        let zram = if l.iter().any(|x| x.zram) { "gepackt im Arbeitsspeicher" } else { "auf die SD-Karte" };
        let _ = writeln!(o, "| Ausgelagert {zram} (MB) | {} | {} |", mitte(&|x| Some(x.ausgelagert_max_mb)), text(hoechst(&|x| Some(x.ausgelagert_max_mb))));
        let _ = writeln!(o, "| ZePoBox (MB) | {} | {} |", mitte(&|x| x.zepobox_max_mb), text(hoechst(&|x| x.zepobox_max_mb)));
        let _ = writeln!(o, "| Spotify-Player (MB) | {} | {} |", mitte(&|x| x.spotify_max_mb), text(hoechst(&|x| x.spotify_max_mb)));
        let _ = writeln!(o, "| mpv (MB) | {} | {} |", mitte(&|x| x.mpv_max_mb), text(hoechst(&|x| x.mpv_max_mb)));
        let _ = writeln!(o, "| Prozessor (%, alle Kerne) | {} | {} |", mitte(&|x| x.cpu_mittel), text(hoechst(&|x| x.cpu_max)));
        let _ = writeln!(o, "| Last × 100 | {} | {} |", mitte(&|x| x.last100_max), text(hoechst(&|x| x.last100_max)));
        let _ = writeln!(o, "| Temperatur (°C) | {} | {} |\n", mitte(&|x| x.temp_max_c), text(hoechst(&|x| x.temp_max_c)));
        // (was ausgelagert ist, fehlt in „belegt“ und käme auf dem Zero dazu)
        let bedarf = l.iter().map(|x| x.ram_gesamt_mb.saturating_sub(x.ram_frei_min_mb) + if x.zram { 0 } else { x.ausgelagert_max_mb }).max().unwrap_or(0);
        let urteil = if board == "zero2w" {
            continue;
        } else if spielt < ZERO_MINDESTENS {
            format!("noch zu wenig Messwerte (mindestens {ZERO_MINDESTENS} Viertelstunden mit Wiedergabe)")
        } else if bedarf <= ZERO_BEQUEM_MB {
            "Speicher sollte reichen".to_string()
        } else if bedarf < ZERO_ENG_MB {
            "Speicher wird knapp, nur mit einem Versuch auf einem echten Zero".to_string()
        } else {
            "Speicher reicht wahrscheinlich nicht ohne Auslagern".to_string()
        };
        let _ = writeln!(o, "**Pi Zero 2 W: {urteil}.** Bedarf hier höchstens {bedarf} MB, dort sind grob {ZERO_RAM_MB} MB nutzbar (Schätzung). WLAN, Bluetooth und Anzeige zeigt nur ein echter Zero.\n");
    }
    o
}

/// Der Bericht beginnt damit: Was wollte ein Kind, und es ging nicht?
fn kinder(berichte: &[Bericht]) -> String {
    use super::ereignis::{AbsageGrund, AbsageWo, Zaehler};
    use super::regeln::{ABSAGE_ANZAHL, ABSAGE_VERSUCH_MS, ABSAGE_ZEIT_MS};
    #[derive(Default)]
    struct Fall {
        n: usize,
        laeufe: usize,
        /// Längste Spanne, in der es immer wieder nicht ging
        spanne: u64,
        pause_min: u64,
        befund: bool,
    }
    #[derive(Default)]
    struct Stocken {
        n: usize,
        max: u64,
        ohne_netz: usize,
        ausgang: usize,
    }
    let wo_text = |w: AbsageWo| match w {
        AbsageWo::Suche => "Suchen",
        AbsageWo::SucheKuenstler => "Künstler in der Suche öffnen",
        AbsageWo::SucheTitel => "Titel eines Treffers ansehen",
        AbsageWo::Wunsch => "Wünschen oder hinzufügen",
        AbsageWo::Alben => "Künstler-Kachel öffnen",
        AbsageWo::Folgen => "Podcast oder Sendung öffnen",
        AbsageWo::Abspielen => "Abspielen",
        AbsageWo::Nachladen => "In einer Liste weiterblättern",
        AbsageWo::Sortieren => "Titel einer Playlist verschieben",
        AbsageWo::Kopfhoerer => "Hören mit Kopfhörer",
        AbsageWo::Ausschalten => "Ausschalten",
    };
    let grund_text = |g: AbsageGrund| match g {
        AbsageGrund::SpotifyPause => "Spotify verlangt eine Pause",
        AbsageGrund::SpotifyStartet => "Spotify startet noch",
        AbsageGrund::SpotifyGehtNicht => "Spotify geht nicht",
        AbsageGrund::KeinKonto => "Spotify mit keinem Konto verbunden",
        AbsageGrund::NichtEingerichtet => "nicht eingerichtet oder aus",
        AbsageGrund::NochNichtDa => "Box holt die Alben noch",
        AbsageGrund::GingNicht => "hat nicht geklappt",
        AbsageGrund::Leer => "nichts da",
        AbsageGrund::LaedtNoch => "getippt, während es noch lädt",
        AbsageGrund::Update => "ein Update läuft",
        AbsageGrund::KeinInternet => "kein Internet",
        AbsageGrund::Spielzeit => "Spielzeit ist um",
        AbsageGrund::Grenze => "Grenze der Eltern erreicht",
        AbsageGrund::NichtFuerKinder => "nicht für Kinder",
    };
    let mut faelle: BTreeMap<(String, String), Fall> = BTreeMap::new();
    let mut gewollt: BTreeMap<&str, usize> = BTreeMap::new();
    let mut alt = false;
    let mut geholt = 0;
    let mut start_laut: Vec<String> = Vec::new();
    let (mut allein, mut bedient) = (Stocken::default(), Stocken::default());
    let mut summe = Zaehler::default();
    for b in berichte {
        let mut je_lauf: BTreeMap<u32, Vec<&Zeile>> = BTreeMap::new();
        for z in &b.zeilen {
            alt |= matches!(&z.inhalt, Inhalt::Kopf(k) if k.v < 11);
            je_lauf.entry(z.lauf).or_default().push(z);
        }
        for zeilen in je_lauf.values() {
            // (Zeiten der Absagen und das Ende der laufenden Pause; was die Box an sich selbst testet, war kein Kind)
            let mut zeiten: BTreeMap<(AbsageWo, AbsageGrund), Vec<u64>> = BTreeMap::new();
            let mut andere: BTreeMap<(&str, &str), usize> = BTreeMap::new();
            let (mut pause, mut testet) = (0, false);
            for z in zeilen {
                match &z.inhalt {
                    Inhalt::Ereignis(Ereignis::TestStart { .. }) => testet = true,
                    Inhalt::Ereignis(Ereignis::Test { .. }) => testet = false,
                    Inhalt::Zaehler(n) => {
                        summe.bt_versucht += n.bt_versucht;
                        summe.bt_verbunden += n.bt_verbunden;
                        summe.bt_vergeblich += n.bt_vergeblich;
                        summe.bt_von_allein += n.bt_von_allein;
                        summe.bild_fehler += n.bild_fehler;
                    }
                    _ if testet => {}
                    Inhalt::Ereignis(Ereignis::Stockung { ms, davor_s, ohne_netz, ausgang_neu, .. }) => {
                        let s = if davor_s.is_some_and(|d| d < 5) { &mut bedient } else { &mut allein };
                        s.n += 1;
                        s.max = s.max.max(*ms);
                        s.ohne_netz += usize::from(*ohne_netz);
                        s.ausgang += usize::from(*ausgang_neu);
                    }
                    Inhalt::Ereignis(Ereignis::SpotifyBremst { minuten, .. }) => pause = *minuten,
                    Inhalt::Ereignis(Ereignis::Absage { wo, grund }) if grund.gewollt() => *gewollt.entry(grund_text(*grund)).or_default() += 1,
                    Inhalt::Ereignis(Ereignis::Absage { wo, grund }) => {
                        zeiten.entry((*wo, *grund)).or_default().push(z.t);
                        if *grund == AbsageGrund::SpotifyPause {
                            let f = faelle.entry((wo_text(*wo).into(), grund_text(*grund).into())).or_default();
                            f.pause_min = f.pause_min.max(pause);
                        }
                    }
                    Inhalt::Ereignis(Ereignis::MehrfachGetippt { .. }) => *andere.entry(("Abspielen", "dreimal dieselbe Kachel getippt")).or_default() += 1,
                    Inhalt::Ereignis(Ereignis::VomKind { tipp_ms, tipps, .. }) if !(tipp_ms.is_some_and(|t| t < 1_500) || tipps.is_some_and(|n| n > 10)) => geholt += 1,
                    Inhalt::Ereignis(Ereignis::StartZuLaut { mehr, ms, hoerbar }) => {
                        let mehr = mehr.map_or("Ausgang nicht lesbar".into(), |m| format!("{} zu laut", name(&m)));
                        let ton = if *hoerbar { "**Ton war schon frei**" } else { "Ton zurückgehalten" };
                        let bis = if *ms >= 60_000 { "immer noch nicht richtig" } else { "richtig" };
                        start_laut.push(format!("{mehr}, nach {} s {bis}, {ton}", ms.div_ceil(1000)));
                    }
                    // (bewusst geholt ist kein Fehler; ganz schnell oder wild getippt war wohl keine Absicht)
                    Inhalt::Ereignis(Ereignis::VomKind { .. }) => {
                        *andere.entry(("Auf die Startseite geholt", "schnell oder wild getippt, vielleicht keine Absicht")).or_default() += 1;
                    }
                    Inhalt::Befund(x) => {
                        let was = match x.b {
                            Befund::StartOhneTon => "getippt, nach 15 Sekunden lief nichts",
                            Befund::StoppUnerwartet => "hörte von selbst auf",
                            Befund::TonStumm => "lief, aber ohne Ton",
                            Befund::KernHaengt => "Box reagierte nicht",
                            _ => continue,
                        };
                        *andere.entry(("Hören", was)).or_default() += 1;
                    }
                    _ => {}
                }
            }
            // Ein Befund zählt wie auf der Box über alle Stellen mit demselben Grund
            let mut versuche: BTreeMap<AbsageGrund, Vec<u64>> = BTreeMap::new();
            for ((_, g), t) in zeiten.iter().filter(|((wo, g), _)| g.zaehlt(*wo)) {
                versuche.entry(*g).or_default().extend(t);
            }
            let befund: Vec<AbsageGrund> = versuche
                .into_iter()
                .filter(|(_, t)| {
                    let mut t = t.clone();
                    t.sort_unstable();
                    let mut einzeln: Vec<u64> = Vec::new();
                    for t in t {
                        if einzeln.last().is_none_or(|l| t - l >= ABSAGE_VERSUCH_MS) {
                            einzeln.push(t);
                        }
                    }
                    einzeln.windows(ABSAGE_ANZAHL).any(|w| w[ABSAGE_ANZAHL - 1] - w[0] < ABSAGE_ZEIT_MS)
                })
                .map(|(g, _)| g)
                .collect();
            for ((wo, grund), t) in zeiten {
                let f = faelle.entry((wo_text(wo).into(), grund_text(grund).into())).or_default();
                f.n += t.len();
                f.laeufe += 1;
                f.befund |= grund.zaehlt(wo) && befund.contains(&grund);
                let mut ab = t[0];
                for w in t.windows(2) {
                    if w[1].saturating_sub(w[0]) >= ABSAGE_ZEIT_MS {
                        ab = w[1];
                    }
                    f.spanne = f.spanne.max(w[1].saturating_sub(ab));
                }
            }
            for ((wo, was), n) in andere {
                let f = faelle.entry((wo.into(), was.into())).or_default();
                f.n += n;
                f.laeufe += 1;
                f.befund = wo == "Hören";
            }
        }
    }
    let mut o = String::from("## Was ging für die Kinder nicht?\n\n");
    if faelle.is_empty() {
        o.push_str("Nichts gemeldet.\n");
    } else {
        let mut liste: Vec<_> = faelle.into_iter().collect();
        liste.sort_by_key(|(_, f)| std::cmp::Reverse(f.n));
        o.push_str("| Was | Warum | wie oft | in Starts | wie lange | Befund |\n|---|---|---:|---:|---|---|\n");
        for ((wo, warum), f) in liste {
            let mut lange = match f.spanne / 1000 {
                0 => "–".to_string(),
                s @ 1..=119 => format!("{s} s"),
                s => format!("{} min", s / 60),
            };
            if f.pause_min > 0 {
                let _ = write!(lange, " (Pause {} min)", f.pause_min);
            }
            let _ = writeln!(o, "| {wo} | {warum} | {} | {} | {lange} | {} |", f.n, f.laeufe, if f.befund { "**ja**" } else { "–" });
        }
        let _ = writeln!(o, "\nWie lange: vom ersten bis zum letzten vergeblichen Versuch, längster Fall. Befund bei Absagen: {ABSAGE_ANZAHL} Versuche aus demselben Grund in {} Minuten.", ABSAGE_ZEIT_MS / 60_000);
    }
    for (was, s) in [("Musik stockte von allein", allein), ("Musik kam nach einer Bedienung spät", bedient)] {
        if s.n > 0 {
            let _ = writeln!(o, "\n{was}: {} mal, längste Pause {} s (ohne Netz: {}, Tonausgang gewechselt: {}).", s.n, s.max.div_ceil(1000), s.ohne_netz, s.ausgang);
        }
    }
    if !start_laut.is_empty() {
        let _ = writeln!(o, "\nLautstärke nach dem Start falsch: {} mal. Zuletzt: {}.", start_laut.len(), start_laut[start_laut.len().saturating_sub(5)..].join("; "));
    }
    if geholt > 0 {
        let _ = writeln!(o, "\nVom Kind auf die Startseite geholt: {geholt}.");
    }
    if summe.bild_fehler > 0 {
        let _ = writeln!(o, "\nBilder nicht geladen: {} mal.", summe.bild_fehler);
    }
    if summe.bt_versucht > 0 {
        let _ = writeln!(o, "\nKopfhörer von selbst verbinden: {} Versuche, {} mal verbunden, {} mal vergeblich.", summe.bt_versucht, summe.bt_verbunden, summe.bt_vergeblich);
    }
    if summe.bt_von_allein > 0 {
        let _ = writeln!(o, "\n{} mal hat sich ein Kopfhörer selbst gemeldet, ohne dass die Box ihn rief.", summe.bt_von_allein);
    }
    if !gewollt.is_empty() {
        let _ = writeln!(o, "\nVon den Eltern so gewollt: {}", gewollt.iter().map(|(g, n)| format!("{g} ({n})")).collect::<Vec<_>>().join(", "));
    }
    if alt {
        o.push_str("\nEinige Berichte stammen von einer Version, die Absagen am Display noch nicht meldet (Format unter 11).\n");
    }
    o.push('\n');
    o
}

/// Einträge auf der Startseite, die niemand bewusst geholt hat: steht nur da, wenn es welche gibt
fn startseite(berichte: &[Bericht]) -> String {
    use super::ereignis::{Alter, Ausloeser};
    let mut faelle: BTreeMap<String, u32> = BTreeMap::new();
    for z in berichte.iter().flat_map(|b| &b.zeilen) {
        let (ausloeser, wieder, nach_update, n, was) = match &z.inhalt {
            Inhalt::Ereignis(Ereignis::Startseite { ausloeser, dazu, quelle, rubrik, vom_kind, alter, schon_einmal, nach_update }) => {
                let kind = if *vom_kind { ", als „vom Kind“" } else { "" };
                let datum = match alter {
                    None => "",
                    Some(Alter::Heute) => ", Datum von heute",
                    Some(Alter::Woche) => ", Datum 1 bis 7 Tage alt",
                    Some(Alter::Aelter) => ", Datum älter",
                    Some(Alter::Unklar) => ", Datum unklar",
                };
                let da = if *dazu { "kam dazu" } else { "verschwand" };
                (*ausloeser, *schon_einmal == Some(true), *nach_update, 1, format!("{da}: {}, Rubrik {rubrik}{kind}{datum}", name(quelle)))
            }
            Inhalt::Ereignis(Ereignis::StartseiteViele { ausloeser, dazu, entfernt, vom_kind, wieder_da, nach_update }) => {
                (*ausloeser, *wieder_da > 0, *nach_update, 1, format!("viele auf einmal: {dazu} dazu ({vom_kind} als „vom Kind“), {entfernt} verschwunden"))
            }
            _ => continue,
        };
        if !ausloeser.ungeklaert(wieder) {
            continue;
        }
        let wer = match ausloeser {
            Ausloeser::Kopie => "Sicherungskopie eingesprungen",
            Ausloeser::Abgleich => "entfernt und ohne Tippen zurück (Abgleich mit Spotify)",
            _ => "Auslöser unbekannt",
        };
        let mehr = [(wieder && ausloeser != Ausloeser::Abgleich, "war schon einmal entfernt"), (nach_update, "nach einem Update")].iter().filter(|x| x.0).map(|x| format!(", {}", x.1)).collect::<String>();
        *faelle.entry(format!("**{wer}**, {was}{mehr}")).or_default() += n;
    }
    if faelle.is_empty() {
        return String::new();
    }
    let mut o = String::from("## BEFUND: Startseite änderte sich von selbst\n\n");
    for (was, n) in faelle {
        let _ = writeln!(o, "- {was}: {n} mal");
    }
    o.push('\n');
    o
}

fn bericht(berichte: &[Bericht], unlesbar: usize, alter: &Alter) -> String {
    let mut o = String::new();
    let zeilen: usize = berichte.iter().map(|b| b.zeilen.len()).sum();
    let verworfen: usize = berichte.iter().map(|b| b.verworfen).sum();
    let _ = writeln!(o, "# ZePoBox – Auswertung der Diagnose\n");
    o.push_str(&startseite(berichte));
    o.push_str(&kinder(berichte));
    let _ = writeln!(o, "## Berichte\n");
    let _ = writeln!(o, "- Berichte: {} (nicht entschlüsselbar: {unlesbar})", berichte.len());
    let _ = writeln!(o, "- Zeilen: {zeilen} geprüft, {verworfen} verworfen (passten nicht zum Format)");

    // Köpfe
    let mut versionen: BTreeMap<String, usize> = BTreeMap::new();
    let mut boards: BTreeMap<String, usize> = BTreeMap::new();
    let mut laeufe = 0;
    for b in berichte {
        for z in &b.zeilen {
            if let Inhalt::Kopf(k) = &z.inhalt {
                *versionen.entry(version_text(k)).or_default() += 1;
                *boards.entry(name(&k.board)).or_default() += 1;
                laeufe += 1;
            }
        }
    }
    let _ = writeln!(o, "- Programmstarts/Tage (Köpfe): {laeufe}");
    let _ = writeln!(o, "- Versionen: {}", versionen.iter().map(|(v, n)| format!("{v} ({n})")).collect::<Vec<_>>().join(", "));
    let _ = writeln!(o, "- Boards: {}\n", boards.iter().map(|(v, n)| format!("{v} ({n})")).collect::<Vec<_>>().join(", "));

    o.push_str(&poweruser(berichte));
    o.push_str(&leistung(berichte));

    // Befunde mit Ablauf davor
    struct Fall<'a> {
        bericht: &'a str,
        lauf: u32,
        t: u64,
        vorher: Vec<(u64, Ereignis)>,
        ursache: Ursache,
        sicher: Sicher,
        zustand: Zustand,
        version: String,
    }
    let mut faelle: BTreeMap<Befund, Vec<Fall>> = BTreeMap::new();
    let mut alle_zustaende = Vec::new();
    let mut heilungen: BTreeMap<(String, String), (usize, usize, Vec<u64>)> = BTreeMap::new();
    let mut soloist_ende: BTreeMap<String, usize> = BTreeMap::new();
    let mut start_ms: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let mut ws_ms = Vec::new();
    let mut sprung_ms: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    // (wie ein Sprung ausging, und wie viele vorige und kommende Titel Soloist dabei höchstens nannte)
    let mut sprung_ende: BTreeMap<String, (usize, u32, u32)> = BTreeMap::new();
    let mut messungen: BTreeMap<String, u32> = BTreeMap::new();
    let mut meldungen: BTreeMap<String, usize> = BTreeMap::new();
    let mut geraete: BTreeMap<String, usize> = BTreeMap::new();
    let mut stoerungen: BTreeMap<String, usize> = BTreeMap::new();
    let mut bremsen: Vec<(String, u64, Vec<super::ereignis::SpotifyAnfragen>, Option<super::ereignis::SpotifyDavor>)> = Vec::new();
    let mut nach_pausen: Vec<u32> = Vec::new();
    let mut trotz_pause: BTreeMap<String, usize> = BTreeMap::new();
    let mut befunde_je_version: BTreeMap<String, usize> = BTreeMap::new();
    // Von Eltern gemeldet: (Bericht, Lauf, Zeit, Bereich, Ereignisse der 5 Minuten davor)
    let mut gemeldet: Vec<Gemeldet> = Vec::new();
    for b in berichte {
        let mut je_lauf: HashMap<u32, Vec<(u64, Ereignis)>> = HashMap::new();
        let mut version = String::from("?");
        let mut version_je_lauf: HashMap<u32, String> = HashMap::new();
        for z in &b.zeilen {
            match &z.inhalt {
                Inhalt::Kopf(k) => {
                    version = version_text(k);
                    version_je_lauf.insert(z.lauf, version.clone());
                }
                Inhalt::Ereignis(e) => {
                    je_lauf.entry(z.lauf).or_default().push((z.t, e.clone()));
                    match e {
                        Ereignis::HeilungErgebnis { fuer, massnahme, geholfen, ms } => {
                            let h = heilungen.entry((name(fuer), name(massnahme))).or_default();
                            h.0 += 1;
                            if *geholfen {
                                h.1 += 1;
                                h.2.push(*ms);
                            }
                        }
                        Ereignis::SoloistEnde { code, signal, .. } => {
                            *soloist_ende.entry(format!("Code {} / Signal {}", code.map_or("–".into(), |c| c.to_string()), signal.map_or("–".into(), |s| s.to_string()))).or_default() += 1;
                        }
                        Ereignis::WiedergabeLaeuft { quelle, ms } => start_ms.entry(name(quelle)).or_default().push(*ms),
                        Ereignis::SoloistWsAdresse { ms } => ws_ms.push(*ms),
                        Ereignis::SoloistSprung { weg, weite, ms, neustart } => sprung_ms.entry(format!("{} · {}{}", name(weg), name(weite), if *neustart { " · neu begonnen" } else { "" })).or_default().push(*ms),
                        Ereignis::SoloistSprungEnde { davor, danach, ende, .. } => {
                            let e = sprung_ende.entry(name(ende)).or_default();
                            *e = (e.0 + 1, e.1.max(*davor), e.2.max(*danach));
                        }
                        Ereignis::Meldung { von, muster, abdruck } => {
                            *meldungen.entry(format!("{} · {} · {}", name(von), name(muster), abdruck.clone().unwrap_or_default())).or_default() += 1;
                        }
                        Ereignis::DienstFehler { .. } | Ereignis::SeiteFehler { .. } | Ereignis::Wps { .. } | Ereignis::UpdateErgebnis { .. } | Ereignis::BtEinschalten { .. } | Ereignis::WlanWaechter { .. } | Ereignis::SystemUpdate { .. } | Ereignis::AnsageStumm | Ereignis::Panik { .. } | Ereignis::LautstaerkeUnlesbar | Ereignis::KernHaengt { .. } | Ereignis::ImStillstandAus { .. } => {
                            *stoerungen.entry(kurz(e)).or_default() += 1;
                        }
                        Ereignis::StartZeiten { .. } | Ereignis::ErstesLied { .. } | Ereignis::VorDemProgramm { .. } | Ereignis::SpotifyTag { .. } | Ereignis::BtSuche { .. } | Ereignis::VomHandy { .. } | Ereignis::TitelListe { .. } | Ereignis::SystemStand { .. } | Ereignis::SoloistGewechselt { .. } | Ereignis::SoloistZurueck { .. } | Ereignis::SoloistBestanden | Ereignis::SoloistLaden { .. } | Ereignis::SoloistAbgelaufen | Ereignis::SoloistOhneInternet | Ereignis::SoloistWiederDa { .. } => *messungen.entry(kurz(e)).or_default() += 1,
                        Ereignis::SpotifyBremst { minuten, davor, genau } => bremsen.push((version.clone(), *minuten, davor.clone(), genau.clone())),
                        Ereignis::SpotifyPauseEnde { abgewiesen } => nach_pausen.push(*abgewiesen),
                        Ereignis::SpotifyTrotzPause { ruht, geht } => *trotz_pause.entry(format!("{} ruht, {} geht", name(ruht), name(geht))).or_default() += 1,
                        Ereignis::WlanVerbinden { ergebnis, .. } => *stoerungen.entry(format!("WLAN_VERBINDEN {}", name(ergebnis))).or_default() += 1,
                        _ => {}
                    }
                }
                Inhalt::Geraet(g) => *geraete.entry(serde_json::to_string(g).unwrap_or_default()).or_default() += 1,
                Inhalt::Zustand(zu) => alle_zustaende.push(zu.clone()),
                _ => {}
            }
        }
        for (lauf, liste) in &je_lauf {
            // Ausfälle, nachdem beim Einschalten ein neuer Soloist kam (0 und Signal 15: gewollt)
            if let Some(ab) = liste.iter().find(|(_, e)| matches!(e, Ereignis::SoloistGewechselt { gut: true })).map(|(t, _)| *t) {
                let aus = liste.iter().filter(|(t, e)| *t >= ab && matches!(e, Ereignis::SoloistEnde { code, signal, .. } if *code != Some(0) && *signal != Some(15))).count();
                if aus > 0 {
                    *messungen.entry("SOLOIST_ENDE nach einem Wechsel (Abstürze)".into()).or_default() += aus as u32;
                }
            }
            for (t, e) in liste {
                if let Ereignis::ProblemGemeldet { bereich } = e {
                    let vorher = liste.iter().filter(|(te, _)| *te + 300_000 >= *t && te < t).cloned().collect();
                    gemeldet.push((&b.name, *lauf, *t, *bereich, vorher));
                }
            }
        }
        for z in &b.zeilen {
            if let Inhalt::Befund(bz) = &z.inhalt {
                let v = version_je_lauf.get(&z.lauf).cloned().unwrap_or_else(|| version.clone());
                *befunde_je_version.entry(v.clone()).or_default() += 1;
                let vorher = je_lauf
                    .get(&z.lauf)
                    .map(|l| l.iter().filter(|(t, _)| *t >= bz.vorher_ab_t && *t <= z.t + 2_000).cloned().collect())
                    .unwrap_or_default();
                faelle.entry(bz.b).or_default().push(Fall {
                    bericht: &b.name,
                    lauf: z.lauf,
                    t: z.t,
                    vorher,
                    ursache: bz.ursache,
                    sicher: bz.sicher,
                    zustand: bz.zustand.clone(),
                    version: v,
                });
            }
        }
    }

    let gesamt: usize = faelle.values().map(Vec::len).sum();
    let unklar: usize = faelle.values().flatten().filter(|f| f.ursache == Ursache::Unklar).count();
    let _ = writeln!(o, "## Befunde\n");
    let _ = writeln!(o, "{gesamt} Befunde, davon **{} ohne erkannte Ursache** (Ziel: unter 10 %).\n", prozent(unklar, gesamt));
    let _ = writeln!(o, "| Befund | Anzahl | Ursachen | sicher | Versionen (neueste zuerst) |");
    let _ = writeln!(o, "|---|---:|---|---|---|");
    let mut sortiert: Vec<_> = faelle.iter().collect();
    sortiert.sort_by_key(|(_, f)| std::cmp::Reverse(f.len()));
    for (b, f) in &sortiert {
        let mut u: BTreeMap<String, usize> = BTreeMap::new();
        for x in f.iter() {
            *u.entry(name(&x.ursache)).or_default() += 1;
        }
        let mut v: BTreeMap<&str, usize> = BTreeMap::new();
        for x in f.iter() {
            *v.entry(&x.version).or_default() += 1;
        }
        let mut v: Vec<_> = v.into_iter().collect();
        v.sort_by_key(|(v, _)| zurueck(alter, v).unwrap_or(usize::MAX));
        let hoch = f.iter().filter(|x| x.sicher == Sicher::Hoch).count();
        let _ = writeln!(
            o,
            "| {} | {} | {} | {} hoch | {} |",
            name(*b),
            f.len(),
            u.iter().map(|(k, n)| format!("{k} {}", prozent(*n, f.len()))).collect::<Vec<_>>().join(", "),
            prozent(hoch, f.len()),
            v.iter().map(|(k, n)| format!("{k} ({n})")).collect::<Vec<_>>().join(", ")
        );
    }
    // Lief danach eine neuere Version ohne diesen Befund? (Unbekannte Versionen: nichts behaupten)
    let mut behoben = Vec::new();
    for (b, f) in &sortiert {
        let Some(stand) = f.iter().map(|x| zurueck(alter, &x.version)).collect::<Option<Vec<_>>>().and_then(|v| v.into_iter().min()) else { continue };
        let ohne: usize = versionen.iter().filter(|(v, _)| zurueck(alter, v).is_some_and(|n| n < stand)).map(|(_, n)| *n).sum();
        if ohne > 0
            && let Some(x) = f.iter().find(|x| zurueck(alter, &x.version) == Some(stand))
        {
            behoben.push(format!("- {}: zuletzt in {} ({}), seither {ohne} Starts/Tage ohne", name(*b), x.version, alter_text(alter, &x.version)));
        }
    }
    if !behoben.is_empty() {
        let _ = writeln!(o, "\n### Vielleicht schon behoben (in neueren Versionen nicht mehr vorgekommen)\n\n{}", behoben.join("\n"));
    }

    let _ = writeln!(o, "\n## Je Version\n");
    let _ = writeln!(o, "| Version | Stand | Starts/Tage | Befunde | je Start |");
    let _ = writeln!(o, "|---|---|---:|---:|---:|");
    for (v, n) in &versionen {
        let bf = befunde_je_version.get(v).copied().unwrap_or(0);
        let _ = writeln!(o, "| {v} | {} | {n} | {bf} | {:.1} |", alter_text(alter, v), bf as f64 / (*n).max(1) as f64);
    }

    if !geraete.is_empty() {
        let _ = writeln!(o, "\n## Geräte (Anzeige, WLAN-Empfänger, Meldungen des Kernels)\n");
        for (g, n) in &geraete {
            let _ = writeln!(o, "- {n} × `{g}`");
        }
    }
    if !stoerungen.is_empty() {
        let _ = writeln!(o, "\n## Dienste, Eltern-App, WLAN, Updates\n");
        let mut s: Vec<_> = stoerungen.iter().collect();
        s.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        for (k, n) in s.iter().take(40) {
            let _ = writeln!(o, "- {n} × {k}");
        }
    }

    if !bremsen.is_empty() || !nach_pausen.is_empty() {
        let _ = writeln!(o, "\n## Spotify bremst die Box\n\nAnfragen der 24 Stunden davor, je Art und Anlass:\n");
        for (version, minuten, davor, genau) in &bremsen {
            let summe: u32 = davor.iter().map(|a| a.n).sum();
            let teile: Vec<String> = davor.iter().map(|a| format!("{} × {} ({})", a.n, name(&a.was), name(&a.von))).collect();
            let _ = writeln!(o, "- {version}: Pause {minuten} min nach {summe} Anfragen: {}", if teile.is_empty() { "keine gezählt".into() } else { teile.join(", ") });
            if let Some(g) = genau {
                let _ = writeln!(
                    o,
                    "  - Auslöser: {} ({}), Seite {} · Grund laut Spotify: {} · davor: {} in 30 s, {} in 5 min, {} in 60 min, {} in 24 h · Künstler in 60 min: {}",
                    name(&g.was), name(&g.von), g.seite, name(&g.grund), g.in_30_s, g.in_5_min, g.in_60_min, g.in_24_h, g.kuenstler_60_min
                );
            }
        }
        if !nach_pausen.is_empty() {
            let _ = writeln!(o, "- Am Display abgewiesen, je beendeter Pause: {}", nach_pausen.iter().map(u32::to_string).collect::<Vec<_>>().join(", "));
        }
    }

    if !trotz_pause.is_empty() {
        let _ = writeln!(o, "\nGetrennte Kontingente, Anzahl der Pausen:\n");
        for (was, n) in &trotz_pause {
            let _ = writeln!(o, "- {n} × {was}");
        }
    }

    if !messungen.is_empty() {
        let _ = writeln!(o, "\nGemessen (Startzeiten in Millisekunden, Bluetooth-Suche, vom Handy gestartet):\n");
        for (was, n) in &messungen {
            let _ = writeln!(o, "- {n} × {was}");
        }
    }

    let mut haenger: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    for z in berichte.iter().flat_map(|b| &b.zeilen) {
        if let Inhalt::Ereignis(Ereignis::UiHaengt { ms, bei, stelle, faden, nachgeladen, system_ms, .. }) = &z.inhalt {
            let text = |x: Option<String>| x.unwrap_or_else(|| "–".into());
            // (Bereiche statt einzelner Zahlen, sonst stünde jeder Hänger für sich)
            let seiten = nachgeladen.map(|n| match n { 0 => "keine", 1..=99 => "1–99", _ => "ab 100" }.to_string());
            let system = if system_ms.is_some() { "ja" } else { "–" };
            let zeile = format!("{} | {} | {} | {} | {system}", text(stelle.as_ref().map(name)), text(bei.as_ref().map(name)), text(faden.as_ref().map(name)), text(seiten));
            haenger.entry(zeile).or_default().push(*ms);
        }
    }
    if !haenger.is_empty() {
        let _ = writeln!(o, "\n## Anzeige hing: wo und wobei\n");
        let _ = writeln!(o, "| Stelle | längste Arbeit | Faden | von der Karte nachgeladen | ganzes System stand | Anzahl | Dauer |\n|---|---|---|---|---|---:|---|");
        for (k, v) in &haenger {
            let _ = writeln!(o, "| {k} | {} | {} |", v.len(), median(v.clone()));
        }
    }

    let _ = writeln!(o, "\n## Zusammenhänge\n");
    let _ = writeln!(o, "Anteil der Befunde mit diesem Umstand, verglichen mit allen gemessenen Zuständen (Grundrate).\n");
    let alle: Vec<&str> = ["WLAN schwach", "kein WLAN", "kein Internet", "Unterspannung", "Speicher knapp", "warm (≥ 70 °C)"].to_vec();
    let grund = |m: &str| prozent(alle_zustaende.iter().filter(|z| merkmale(z).contains(&m)).count(), alle_zustaende.len());
    let _ = writeln!(o, "| Befund | {} |", alle.join(" | "));
    let _ = writeln!(o, "|---|{}|", alle.iter().map(|_| "---:").collect::<Vec<_>>().join("|"));
    let _ = writeln!(o, "| *Grundrate* | {} |", alle.iter().map(|m| grund(m)).collect::<Vec<_>>().join(" | "));
    for (b, f) in &sortiert {
        let werte: Vec<String> = alle.iter().map(|m| prozent(f.iter().filter(|x| merkmale(&x.zustand).contains(m)).count(), f.len())).collect();
        let _ = writeln!(o, "| {} | {} |", name(*b), werte.join(" | "));
    }

    if !gemeldet.is_empty() {
        let _ = writeln!(o, "\n## Von Eltern gemeldet (Problem jetzt melden)\n");
        let mut je_bereich: BTreeMap<String, usize> = BTreeMap::new();
        for g in &gemeldet {
            *je_bereich.entry(name(&g.3)).or_default() += 1;
        }
        let _ = writeln!(o, "{}\n", je_bereich.iter().map(|(k, n)| format!("{k} ({n})")).collect::<Vec<_>>().join(", "));
        for (bericht, lauf, t, bereich, vorher) in gemeldet.iter().take(10) {
            let _ = writeln!(o, "### {} – {bericht} · Lauf {lauf}\n", name(bereich));
            let _ = writeln!(o, "```");
            for (te, e) in vorher {
                let _ = writeln!(o, "{:>+9.1} s  {}", (*te as f64 - *t as f64) / 1000.0, kurz(e));
            }
            let _ = writeln!(o, "{:>+9.1} s  >>> gemeldet: {}", 0.0, name(bereich));
            let _ = writeln!(o, "```\n");
        }
    }

    let _ = writeln!(o, "\n## Abläufe vor den Befunden\n");
    for (b, f) in &sortiert {
        let _ = writeln!(o, "### {} ({})\n", name(*b), f.len());
        // Welche Ereignisse kamen davor, in wie vielen Fällen?
        let mut haeufig: BTreeMap<String, usize> = BTreeMap::new();
        for x in f.iter() {
            let mut gesehen: Vec<String> = x.vorher.iter().map(|(_, e)| e.name()).collect();
            gesehen.sort();
            gesehen.dedup();
            for g in gesehen {
                *haeufig.entry(g).or_default() += 1;
            }
        }
        let mut h: Vec<_> = haeufig.into_iter().collect();
        h.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let _ = writeln!(o, "In der Minute davor: {}\n", h.iter().take(8).map(|(k, n)| format!("{k} ({})", prozent(*n, f.len()))).collect::<Vec<_>>().join(", "));
        // (ohne erkannte Ursache zuerst, dann die neueste Version: dort gibt es am meisten zu lernen)
        let mut beispiele: Vec<_> = f.iter().collect();
        beispiele.sort_by_key(|x| (x.ursache != Ursache::Unklar, zurueck(alter, &x.version).unwrap_or(usize::MAX)));
        for (i, x) in beispiele.into_iter().take(BEISPIELE).enumerate() {
            let _ = writeln!(o, "Beispiel {} – {} · Lauf {} · Version {} · Ursache {} ({})\n", i + 1, x.bericht, x.lauf, x.version, name(&x.ursache), name(&x.sicher));
            let _ = writeln!(o, "```");
            for (t, e) in &x.vorher {
                let _ = writeln!(o, "{:>+9.1} s  {}", (*t as f64 - x.t as f64) / 1000.0, kurz(e));
            }
            let _ = writeln!(o, "{:>+9.1} s  >>> {}", 0.0, name(*b));
            let _ = writeln!(o, "Zustand: {}", serde_json::to_string(&x.zustand).unwrap_or_default());
            let _ = writeln!(o, "```\n");
        }
    }

    let _ = writeln!(o, "## Selbstheilung\n");
    let _ = writeln!(o, "| für | Maßnahme | Versuche | geholfen | Dauer bis es lief |");
    let _ = writeln!(o, "|---|---|---:|---:|---|");
    for ((fuer, m), (n, ok, ms)) in &heilungen {
        let _ = writeln!(o, "| {fuer} | {m} | {n} | {} | {} |", prozent(*ok, *n), median(ms.clone()));
    }

    let _ = writeln!(o, "\n## Spotify\n");
    let _ = writeln!(o, "- WebSocket-Adresse nach dem Start: {}", median(ws_ms));
    let _ = writeln!(o, "- Soloist beendet:");
    for (k, n) in &soloist_ende {
        let _ = writeln!(o, "  - {k}: {n}");
    }
    let _ = writeln!(o, "\n## Zeit vom Antippen bis es läuft\n");
    for (q, v) in &start_ms {
        let _ = writeln!(o, "- {q}: {}", median(v.clone()));
    }
    if !sprung_ms.is_empty() {
        let _ = writeln!(o, "\nVorspulen bei Spotify bis zum Ton (NAH 1–9 Titel, MITTEL 10–29, WEIT ab 30):\n");
        for (was, v) in &sprung_ms {
            let _ = writeln!(o, "- {was}: {}", median(v.clone()));
        }
    }
    if !sprung_ende.is_empty() {
        let _ = writeln!(o, "\nWie Sprünge ausgingen, und wie viele Titel Soloist dabei höchstens nannte:\n");
        for (was, (n, davor, danach)) in &sprung_ende {
            let _ = writeln!(o, "- {was}: {n}-mal, höchstens {davor} vorige und {danach} kommende");
        }
    }
    let _ = writeln!(o, "\n## Meldungen von Soloist und mpv\n");
    let mut m: Vec<_> = meldungen.into_iter().collect();
    m.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    for (k, n) in m.iter().take(30) {
        let _ = writeln!(o, "- {n} × {k}");
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boxen mit dev-0.0.23 (Format 15) kennen `neustart` nicht: Ihre Sprünge zählen weiter, und umgekehrt
    #[test]
    fn spruenge_aus_format_15_bleiben_lesbar() {
        let alt = r#"{"lauf":1,"t":5,"art":"ereignis","e":"SOLOIST_SPRUNG","weg":"TIPP","weite":"WEIT","ms":2500}"#;
        let z = pruefen(alt).expect("die Zeile einer älteren Box");
        assert_eq!(serde_json::to_value(&z).unwrap(), serde_json::from_str::<Value>(alt).unwrap(), "ohne Neubeginn schreibt sie auch die neue so");
        assert!(pruefen(&alt.replace(r#""ms":2500"#, r#""ms":2500,"neustart":true"#)).is_some());
    }

    /// Ohne Internet eingeschaltet: Der Bericht sagt, wie oft, und wie die Anmeldung danach kam
    #[test]
    fn start_ohne_internet_steht_bei_den_messungen() {
        let zeilen = [
            r#"{"lauf":1,"t":5,"art":"ereignis","e":"SOLOIST_OHNE_INTERNET"}"#,
            r#"{"lauf":1,"t":9000,"art":"ereignis","e":"SOLOIST_WIEDER_DA","wie":"von_selbst"}"#,
            r#"{"lauf":2,"t":5,"art":"ereignis","e":"SOLOIST_OHNE_INTERNET"}"#,
            r#"{"lauf":2,"t":9000,"art":"ereignis","e":"SOLOIST_WIEDER_DA","wie":"gesichert","blind":true}"#,
            r#"{"lauf":3,"t":9000,"art":"ereignis","e":"SOLOIST_WIEDER_DA","wie":"nicht"}"#,
        ];
        let b = Bericht { name: "20270101-a.age".into(), zeilen: zeilen.iter().map(|z| pruefen(z).expect(z)).collect(), verworfen: 0 };
        let o = bericht(&[b], 0, &Alter::new());
        for soll in ["SOLOIST_OHNE_INTERNET", "SOLOIST_WIEDER_DA wie=von_selbst", "wie=gesichert", "blind=true", "SOLOIST_WIEDER_DA wie=nicht"] {
            assert!(o.contains(soll), "{soll} fehlt:\n{o}");
        }
    }

    #[test]
    fn fremde_felder_werden_verworfen() {
        assert!(pruefen(r#"{"lauf":1,"t":5,"art":"ereignis","e":"SOLOIST_START"}"#).is_some());
        // zusätzliches Feld
        assert!(pruefen(r#"{"lauf":1,"t":5,"art":"ereignis","e":"SOLOIST_START","titel":"Erfundenes Hörspiel"}"#).is_none());
        // Text, wo keiner sein darf
        assert!(pruefen(r#"{"lauf":1,"t":5,"art":"ereignis","e":"MELDUNG","von":"soloist","muster":"unbekannt","abdruck":"error Lea"}"#).is_none());
        assert!(pruefen(r#"{"lauf":1,"t":5,"art":"ereignis","e":"MELDUNG","von":"soloist","muster":"unbekannt","abdruck":"error ‹›"}"#).is_some());
        assert!(pruefen(r#"{"lauf":1,"t":5,"art":"ereignis","e":"PANIK","datei":"/home/lea/x.rs","zeile":3}"#).is_none());
        assert!(pruefen("kein json").is_none());
    }

    #[test]
    fn fehlende_berichte_fallen_auf() {
        let b = |name: &str, laeufe: &[u32]| {
            let zeilen = laeufe.iter().map(|l| pruefen(&format!(r#"{{"lauf":{l},"t":5,"art":"ereignis","e":"SOLOIST_START"}}"#)).unwrap()).collect();
            Bericht { name: name.into(), zeilen, verworfen: 0 }
        };
        let heute = chrono::NaiveDate::from_ymd_opt(2026, 1, 9).unwrap();
        // Zwei Boxen (Läufe um 40 und um 200). Von der ersten fehlen die Läufe 43 und 44, die zweite schweigt seit dem 3.
        let alle = [b("20260102-a.age", &[40, 41]), b("20260102-b.age", &[200]), b("20260103-c.age", &[200, 201]), b("20260107-d.age", &[45, 46]), b("20260107-e.age", &[41, 42])];
        let o = meldungen_der_boxen(alle.iter(), heute);
        assert!(o.contains("seit 2 Tagen kein neuer"), "{o}");
        assert!(o.contains("| 1 | 40–46 | 43, 44 | 2026-01-07 | 2 |"), "{o}");
        assert!(o.contains("| 2 | 200–201 | – | 2026-01-03 | 6 |"), "{o}");
        assert!(meldungen_der_boxen([b("ohne-datum.jsonl", &[1])].iter(), heute).contains("nicht zu sagen"));
    }

    #[test]
    fn neue_stillstand_zeilen_und_alte_berichte() {
        for l in [
            r#"{"lauf":1,"t":1,"art":"ereignis","e":"UI_STEHT","stelle":"ausgabe","faden":"wartet"}"#,
            r#"{"lauf":1,"t":1,"art":"ereignis","e":"KERN_STEHT"}"#,
            r#"{"lauf":1,"t":1,"art":"ereignis","e":"KERN_HAENGT","ms":21000}"#,
            r#"{"lauf":2,"t":0,"art":"ereignis","e":"IM_STILLSTAND_AUS","was":"beide"}"#,
            r#"{"lauf":2,"t":0,"art":"ereignis","e":"LAUTSTAERKE_UNLESBAR"}"#,
            // Format 7 bleibt lesbar
            r#"{"lauf":1,"t":0,"art":"ereignis","e":"APP_START","vorher":"unsauber","hochgefahren":true}"#,
            r#"{"lauf":1,"t":1,"art":"ereignis","e":"UI_HAENGT","ms":9100,"stelle":"ausgabe"}"#,
        ] {
            assert!(pruefen(l).is_some(), "{l}");
        }
        assert!(pruefen(r#"{"lauf":2,"t":0,"art":"ereignis","e":"IM_STILLSTAND_AUS","was":"Lea"}"#).is_none());
        let zeilen = vec![pruefen(r#"{"lauf":2,"t":0,"art":"ereignis","e":"IM_STILLSTAND_AUS","was":"kern"}"#).unwrap()];
        let o = bericht(&[Bericht { name: "s.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new());
        assert!(o.contains("- 1 × IM_STILLSTAND_AUS was=kern"), "{o}");
    }

    #[test]
    fn bericht_mit_ablauf() {
        let text = [
            r#"{"lauf":1,"t":0,"art":"kopf","v":1,"version":"c392d72","board":"pi3","display":"ws-43","mupihat":true}"#,
            r#"{"lauf":1,"t":1000,"art":"ereignis","e":"SOLOIST_START"}"#,
            r#"{"lauf":1,"t":50000,"art":"ereignis","e":"OOM_KILL","anzahl":1}"#,
            r#"{"lauf":1,"t":50010,"art":"ereignis","e":"SOLOIST_ENDE","signal":9,"laufzeit_s":49}"#,
            r#"{"lauf":1,"t":50020,"art":"befund","b":"SPOTIFY_ABSTURZ","ursache":"SPEICHER","sicher":"hoch","vorher_ab_t":0,"zustand":{"netz":{"wlan":true},"system":{},"ton":{"ausgang":"lautsprecher"},"spotify":{"zustand":"bereit"}}}"#,
        ];
        let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
        let o = bericht(&[Bericht { name: "a.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new());
        assert!(o.contains("| SPOTIFY_ABSTURZ | 1 | SPEICHER 100 %"));
        assert!(o.contains("OOM_KILL anzahl=1"));
        assert!(o.contains("Code – / Signal 9: 1"));
    }

    /// Eine Pause bei Spotify mit drei abgewiesenen Suchen steht ganz oben
    #[test]
    fn was_fuer_kinder_nicht_ging_steht_vorn() {
        let absage = |t: u64, wo: &str, grund: &str| format!(r#"{{"lauf":4,"t":{t},"art":"ereignis","e":"ABSAGE","wo":"{wo}","grund":"{grund}"}}"#);
        let mut text = vec![
            r#"{"lauf":4,"t":0,"art":"kopf","v":11,"version":"c392d72","board":"pi3","display":"ws-43","mupihat":false}"#.to_string(),
            r#"{"lauf":4,"t":1000,"art":"ereignis","e":"MEHRFACH_GETIPPT","quelle":"spotify_album"}"#.into(),
            absage(2_000, "abspielen", "spotify_startet"),
            r#"{"lauf":4,"t":50000,"art":"ereignis","e":"SPOTIFY_BREMST","minuten":600,"davor":[]}"#.into(),
            absage(60_000, "suche", "spotify_pause"),
            absage(200_000, "suche", "spotify_pause"),
            absage(360_000, "suche", "spotify_pause"),
        ];
        text.extend((0..5).map(|n| absage(400_000 + n * 1000, "abspielen", "spielzeit")));
        // (der Selbsttest der Box ist kein Kind)
        text.push(r#"{"lauf":4,"t":500000,"art":"ereignis","e":"TEST_START","test":"suche_tippen"}"#.into());
        text.extend((0..5).map(|n| absage(501_000 + n * 1000, "wunsch", "ging_nicht")));
        text.push(r#"{"lauf":4,"t":600000,"art":"ereignis","e":"TEST","test":"suche_tippen","ergebnis":"ok","ms":9}"#.into());
        let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
        let o = bericht(&[Bericht { name: "a.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new());
        assert!(o.starts_with("# ZePoBox – Auswertung der Diagnose\n\n## Was ging für die Kinder nicht?"), "{o}");
        let erste = o.lines().skip_while(|l| !l.starts_with("|---")).nth(1).unwrap();
        assert_eq!(erste, "| Suchen | Spotify verlangt eine Pause | 3 | 1 | 5 min (Pause 600 min) | **ja** |");
        assert!(o.contains("| Abspielen | Spotify startet noch | 1 | 1 | – | – |") && o.contains("gewollt: Spielzeit ist um (5)") && !o.contains("| Wünschen"), "{o}");
        // nur die feste Auswahl, nie ein Wort des Kindes
        assert!(pruefen(&absage(1, "suche", "Lumi")).is_none() && pruefen(&absage(1, "Lumi", "leer")).is_none());
    }

    /// Ungeklärtes steht ganz oben, Gewöhnliches gar nicht
    #[test]
    fn startseite_von_selbst_steht_oben() {
        let zeile = |a: &str, mehr: &str| format!(r#"{{"lauf":1,"t":1000,"art":"ereignis","e":"STARTSEITE","ausloeser":"{a}","dazu":true,"quelle":"podcast","rubrik":3,"vom_kind":true,"alter":"heute","nach_update":false{mehr}}}"#);
        let o = |z: &[String]| bericht(&[Bericht { name: "s.age".into(), zeilen: z.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect(), verworfen: 0 }], 0, &Alter::new());
        let normal = [zeile("display", ""), zeile("abgleich", r#","schon_einmal":false"#), zeile("display", r#","schon_einmal":true"#), zeile("eltern_app", "")];
        assert!(!o(&normal).contains("BEFUND: Startseite"));
        let viele = r#"{"lauf":1,"t":1,"art":"ereignis","e":"STARTSEITE_VIELE","ausloeser":"unbekannt","dazu":12,"entfernt":0,"vom_kind":4,"wieder_da":0,"nach_update":true}"#.to_string();
        let text = o(&[zeile("unbekannt", ""), zeile("kopie", ""), zeile("abgleich", r#","schon_einmal":true"#), viele]);
        assert!(text.starts_with("# ZePoBox – Auswertung der Diagnose\n\n## BEFUND: Startseite änderte sich von selbst"), "{text}");
        for da in ["**Auslöser unbekannt**, kam dazu", "**Sicherungskopie eingesprungen**", "**entfernt und ohne Tippen zurück", "12 dazu (4 als „vom Kind“), 0 verschwunden, nach einem Update: 1 mal"] {
            assert!(text.contains(da), "{da} fehlt: {text}");
        }
    }

    #[test]
    fn start_zu_laut_im_bericht() {
        let zeilen = [r#""mehr":"deutlich","ms":5300,"hoerbar":false"#, r#""ms":60000,"hoerbar":true"#]
            .map(|m| pruefen(&format!(r#"{{"lauf":1,"t":1,"art":"ereignis","e":"START_ZU_LAUT",{m}}}"#)).unwrap());
        let text = kinder(&[Bericht { name: "l.age".into(), zeilen: zeilen.into(), verworfen: 0 }]);
        assert!(text.contains("falsch: 2 mal. Zuletzt: deutlich zu laut, nach 6 s richtig, Ton zurückgehalten; Ausgang nicht lesbar, nach 60 s immer noch nicht richtig, **Ton war schon frei**"), "{text}");
    }

    /// Bewusst geholt steht nicht im Bericht, hastig oder wild getippt schon
    #[test]
    fn hastig_auf_die_startseite_im_bericht() {
        let zeile = |mehr: &str| format!(r#"{{"lauf":1,"t":1000,"art":"ereignis","e":"VOM_KIND","weg":"kinder_angebot","quelle":"podcast","rubrik":3{mehr}}}"#);
        let o = |mehr: &[&str]| {
            let zeilen: Vec<Zeile> = mehr.iter().map(|m| pruefen(&zeile(m)).unwrap_or_else(|| panic!("{m}"))).collect();
            kinder(&[Bericht { name: "k.age".into(), zeilen, verworfen: 0 }])
        };
        let ruhig = r#","seite_ms":2500,"tipp_ms":2500,"tipps":4,"war_dunkel":false"#;
        assert!(o(&[ruhig, ""]).contains("Nichts gemeldet."));
        let hastig = r#","seite_ms":800,"tipp_ms":800,"tipps":4,"war_dunkel":true"#;
        let wild = r#","seite_ms":2500,"tipp_ms":2500,"tipps":11,"war_dunkel":false"#;
        let text = o(&[ruhig, hastig, wild]);
        assert!(text.contains("| Auf die Startseite geholt | schnell oder wild getippt, vielleicht keine Absicht | 2 | 1 |"), "{text}");
    }

    #[test]
    fn stocken_und_bluetooth_im_bericht() {
        let text = [
            r#"{"lauf":1,"t":1000,"art":"ereignis","e":"STOCKUNG","quelle":"spotify_album","ms":2000,"bedient":"display","davor_s":40,"ohne_netz":true,"ausgang_neu":false,"weiter":true}"#,
            r#"{"lauf":1,"t":9000,"art":"ereignis","e":"STOCKUNG","quelle":"podcast","ms":4200,"ohne_netz":false,"ausgang_neu":true,"weiter":false}"#,
            r#"{"lauf":1,"t":19000,"art":"ereignis","e":"STOCKUNG","quelle":"spotify_album","ms":6000,"bedient":"display","davor_s":1,"ohne_netz":false,"ausgang_neu":false,"weiter":true}"#,
            r#"{"lauf":1,"t":20000,"art":"zaehler","verworfen":0,"wiederholt":0,"meldungen_wiederholt":0,"bt_versucht":7,"bt_verbunden":2,"bt_vergeblich":5}"#,
            // (Zähler aus der Zeit davor)
            r#"{"lauf":1,"t":21000,"art":"zaehler","verworfen":0,"wiederholt":0,"meldungen_wiederholt":0}"#,
        ];
        let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
        let o = bericht(&[Bericht { name: "s.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new());
        assert!(o.contains("Musik stockte von allein: 2 mal, längste Pause 5 s (ohne Netz: 1, Tonausgang gewechselt: 1)."), "{o}");
        assert!(o.contains("nach einer Bedienung spät: 1 mal, längste Pause 6 s"), "{o}");
        assert!(o.contains("7 Versuche, 2 mal verbunden, 5 mal vergeblich"), "{o}");
        assert!(!o.contains("selbst gemeldet, ohne"), "das zählen erst neuere Boxen: {o}");
    }

    #[test]
    fn bluetooth_ging_nicht_an_im_bericht() {
        let text = [
            r#"{"lauf":1,"t":1000,"art":"ereignis","e":"BT_EINSCHALTEN","grund":"KEINE_ANTWORT","unterspannung":true}"#,
            r#"{"lauf":1,"t":9000,"art":"ereignis","e":"BT_EINSCHALTEN","grund":"ABGELEHNT"}"#,
            r#"{"lauf":1,"t":20000,"art":"zaehler","verworfen":0,"wiederholt":0,"meldungen_wiederholt":0,"bt_von_allein":3}"#,
        ];
        let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
        let o = bericht(&[Bericht { name: "s.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new());
        assert!(o.contains("BT_EINSCHALTEN grund=KEINE_ANTWORT unterspannung=true"), "{o}");
        assert!(o.contains("BT_EINSCHALTEN grund=ABGELEHNT"), "{o}");
        assert!(o.contains("3 mal hat sich ein Kopfhörer selbst gemeldet"), "{o}");
    }

    #[test]
    fn leistung_im_bericht() {
        let zeile = |frei: u32, ausgelagert: u32| {
            format!(r#"{{"lauf":1,"t":900000,"art":"leistung","messungen":90,"wiedergabe":true,"ram_gesamt_mb":900,"ram_frei_min_mb":{frei},"ram_frei_mittel_mb":600,"swap_gesamt_mb":200,"ausgelagert_max_mb":{ausgelagert},"zram":false,"cpu_mittel":9,"cpu_max":41,"last100_max":55,"temp_max_c":52,"zepobox_max_mb":81,"spotify_max_mb":64}}"#)
        };
        let kopf = r#"{"lauf":1,"t":0,"art":"kopf","v":4,"version":"c392d72","board":"pi3","display":"ws-43","mupihat":true}"#;
        let auswertung = |n: usize, frei: u32, ausgelagert: u32| {
            let mut text = vec![kopf.to_string()];
            text.extend((0..n).map(|_| zeile(frei, ausgelagert)));
            let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
            bericht(&[Bericht { name: "l.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new())
        };
        let o = auswertung(20, 580, 0);
        assert!(o.contains("### pi3 – 20 Viertelstunden, davon 20 mit Wiedergabe"), "{o}");
        assert!(o.contains("| Arbeitsspeicher belegt (MB, von 900) | 300 | 320 |") && o.contains("| ZePoBox (MB) | 81 | 81 |") && o.contains("| mpv (MB) | – | – |"), "{o}");
        assert!(o.contains("Speicher sollte reichen"), "{o}");
        // Ausgelagertes zählt mit; zu wenige Messwerte ergeben kein Urteil
        assert!(auswertung(20, 580, 50).contains("wird knapp"));
        assert!(auswertung(20, 480, 0).contains("reicht wahrscheinlich nicht"));
        assert!(auswertung(19, 580, 0).contains("noch zu wenig Messwerte"));
        // Ohne Messwerte (alte Berichte) kein Abschnitt; keine Texte in der Zeile
        assert!(!auswertung(0, 0, 0).contains("## Leistung"));
        assert!(pruefen(&zeile(1, 1).replace("\"zram\"", "\"programm\":\"Lea\",\"zram\"")).is_none());
    }

    #[test]
    fn alte_befunde_sind_als_alt_zu_erkennen() {
        let kopf = |lauf: u32, version: &str| format!(r#"{{"lauf":{lauf},"t":0,"art":"kopf","v":2,"version":"{version}","board":"pi3","display":"ws-43","mupihat":true}}"#);
        let befund = |lauf: u32, b: &str| {
            format!(r#"{{"lauf":{lauf},"t":9000,"art":"befund","b":"{b}","ursache":"UNKLAR","sicher":"unklar","vorher_ab_t":0,"zustand":{{"netz":{{"wlan":true}},"system":{{}},"ton":{{"ausgang":"lautsprecher"}},"spotify":{{"zustand":"bereit"}}}}}}"#)
        };
        let text = [
            kopf(1, "aaaaaa1"),
            befund(1, "UI_HAENGT"),
            befund(1, "MPV_ABSTURZ"),
            kopf(2, "bbbbbb2"),
            befund(2, "MPV_ABSTURZ"),
            kopf(3, "bbbbbb2"),
            // (Version, die Git nicht kennt: darüber lässt sich nichts sagen)
            kopf(4, "ccccccc"),
            befund(4, "TON_STUMM"),
        ];
        let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
        let alter = Alter::from([("aaaaaa1".into(), ("2026-01-02".into(), 40)), ("bbbbbb2".into(), ("2026-01-09".into(), 3))]);
        let o = bericht(&[Bericht { name: "v.age".into(), zeilen, verworfen: 0 }], 0, &alter);
        assert!(o.contains("| MPV_ABSTURZ | 2 | UNKLAR 100 % | 0 % hoch | bbbbbb2 (1), aaaaaa1 (1) |"), "{o}");
        assert!(o.contains("| aaaaaa1 | 2026-01-02, 40 Änderungen zurück | 1 | 2 | 2.0 |"), "{o}");
        assert!(o.contains("| ccccccc | unbekannt | 1 | 1 | 1.0 |"), "{o}");
        // nur der Hänger ist in der neueren Version nicht mehr vorgekommen
        let alt = o.split("### Vielleicht schon behoben").nth(1).and_then(|t| t.split("\n## ").next()).expect("Abschnitt fehlt");
        assert!(alt.contains("- UI_HAENGT: zuletzt in aaaaaa1 (2026-01-02, 40 Änderungen zurück), seither 2 Starts/Tage ohne"), "{alt}");
        assert!(!alt.contains("MPV_ABSTURZ") && !alt.contains("TON_STUMM"));
        // das erste Beispiel stammt aus der neuesten Version
        let ablauf = o.split("### MPV_ABSTURZ (2)").nth(1).expect("Abschnitt fehlt");
        assert!(ablauf.find("Version bbbbbb2") < ablauf.find("Version aaaaaa1"), "{ablauf}");
    }

    #[test]
    fn haenger_nach_stelle() {
        let text = [
            r#"{"lauf":1,"t":50000,"art":"ereignis","e":"UI_HAENGT","ms":9000,"stelle":"ausgabe","faden":"wartet","nachgeladen":0}"#,
            r#"{"lauf":1,"t":60000,"art":"ereignis","e":"UI_HAENGT","ms":9200,"stelle":"ausgabe","faden":"wartet","nachgeladen":0}"#,
            r#"{"lauf":1,"t":90000,"art":"ereignis","e":"UI_HAENGT","ms":4000,"bei":"cover","bei_ms":3900,"stelle":"meldung","faden":"system","nachgeladen":240,"system_ms":1500}"#,
            // (aus einer älteren Version)
            r#"{"lauf":1,"t":99000,"art":"ereignis","e":"UI_HAENGT","ms":3500}"#,
        ];
        let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
        let o = bericht(&[Bericht { name: "h.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new());
        assert!(o.contains("| ausgabe | – | wartet | keine | – | 2 |"), "{o}");
        assert!(o.contains("| meldung | cover | system | ab 100 | ja | 1 |"), "{o}");
        assert!(o.contains("| – | – | – | – | – | 1 |"), "{o}");
        assert!(!bericht(&[], 0, &Alter::new()).contains("## Anzeige hing"));
        assert!(pruefen(r#"{"lauf":1,"t":1,"art":"ereignis","e":"UI_HAENGT","ms":1,"stelle":"Leas Lied"}"#).is_none());
    }

    #[test]
    fn unklare_befunde_stehen_vorn() {
        let kopf = r#"{"lauf":1,"t":0,"art":"kopf","v":4,"version":"bbbbbb2","board":"pi3","display":"ws-43","mupihat":true}"#.to_string();
        let stopp = |t: u64, ursache: &str| {
            format!(r#"{{"lauf":1,"t":{t},"art":"befund","b":"STOPP_UNERWARTET","ursache":"{ursache}","sicher":"mittel","vorher_ab_t":0,"zustand":{{"netz":{{"wlan":true}},"system":{{}},"ton":{{"ausgang":"lautsprecher"}},"spotify":{{"zustand":"bereit"}}}}}}"#)
        };
        let mut text = vec![kopf];
        text.extend((1..=6).map(|n| stopp(n * 100_000, "KEIN_INTERNET")));
        text.push(stopp(900_000, "UNKLAR"));
        let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
        let o = bericht(&[Bericht { name: "u.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new());
        assert!(o.contains("Beispiel 1 – u.age · Lauf 1 · Version bbbbbb2 · Ursache UNKLAR"), "{o}");
        assert!(o.contains("Beispiel 5 –") && !o.contains("Beispiel 6 –"), "{o}");
    }

    #[test]
    fn geraet_und_stoerungen_im_bericht() {
        let text = [
            r#"{"lauf":1,"t":0,"art":"kopf","v":2,"version":"c392d72","board":"pi3","display":"ws-43","mupihat":true}"#,
            r#"{"lauf":1,"t":30000,"art":"geraet","breite":800,"hoehe":480,"hz":60,"zeichnet":"grafikeinheit","overlay":"waveshare","dsi_fehler":0}"#,
            r#"{"lauf":1,"t":40000,"art":"ereignis","e":"DIENST_FEHLER","dienst":"google_stimme","was":"status","status":403}"#,
            r#"{"lauf":1,"t":41000,"art":"ereignis","e":"WLAN_VERBINDEN","ergebnis":"passwort","ms":9000}"#,
            r#"{"lauf":1,"t":42000,"art":"ereignis","e":"SEITE_FEHLER","stelle":"app","zeile":120}"#,
            r#"{"lauf":1,"t":43000,"art":"ereignis","e":"SPOTIFY_BREMST","minuten":60,"davor":[{"was":"kuenstler_alben","von":"vorrat","n":240},{"was":"suche","von":"wunsch","n":12}]}"#,
            // (seit Format 9 mit Auslöser; die Zeile darüber muss trotzdem lesbar bleiben)
            r#"{"lauf":1,"t":44000,"art":"ereignis","e":"SPOTIFY_BREMST","minuten":530,"davor":[],"genau":{"grund":"kontingent","was":"kuenstler_alben","von":"wunsch","seite":40,"in_30_s":38,"in_5_min":40,"in_60_min":41,"in_24_h":44,"kuenstler_60_min":1}}"#,
            r#"{"lauf":1,"t":45000,"art":"ereignis","e":"SPOTIFY_PAUSE_ENDE","abgewiesen":3}"#,
            r#"{"lauf":1,"t":46000,"art":"ereignis","e":"SPOTIFY_TROTZ_PAUSE","ruht":"kuenstler_alben","geht":"suche"}"#,
        ];
        // (nur Wörter aus der festen Liste)
        assert!(pruefen(r#"{"lauf":1,"t":5,"art":"ereignis","e":"SPOTIFY_BREMST","minuten":60,"davor":[{"was":"Lea","von":"vorrat","n":1}]}"#).is_none());
        let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
        let o = bericht(&[Bericht { name: "c.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new());
        assert!(o.contains("- 1 × `{\"breite\":800,\"hoehe\":480,\"hz\":60"));
        assert!(o.contains("DIENST_FEHLER") && o.contains("dienst=google_stimme") && o.contains("status=403"));
        assert!(o.contains("Pause 60 min nach 252 Anfragen: 240 × kuenstler_alben (vorrat), 12 × suche (wunsch)"), "{o}");
        assert!(o.contains("Auslöser: kuenstler_alben (wunsch), Seite 40 · Grund laut Spotify: kontingent · davor: 38 in 30 s, 40 in 5 min, 41 in 60 min, 44 in 24 h · Künstler in 60 min: 1"), "{o}");
        assert!(o.contains("Am Display abgewiesen, je beendeter Pause: 3"), "{o}");
        assert!(o.contains("- 1 × kuenstler_alben ruht, suche geht"), "{o}");
        assert!(o.contains("- 1 × WLAN_VERBINDEN passwort"));
        // Texte, wo keine sein dürfen
        assert!(pruefen(r#"{"lauf":1,"t":1,"art":"geraet","overlay":"Leas Display"}"#).is_none());
        assert!(pruefen(r#"{"lauf":1,"t":1,"art":"ereignis","e":"DIENST_FEHLER","dienst":"google_stimme","was":"status","text":"Gute Nacht"}"#).is_none());
    }

    #[test]
    fn poweruser_tests_im_bericht() {
        let text = [
            r#"{"lauf":4,"t":0,"art":"kopf","v":3,"version":"c392d72","board":"pi3","display":"ws-43","mupihat":true,"poweruser":true}"#,
            r#"{"lauf":4,"t":1000,"art":"ereignis","e":"TEST_START","test":"radio_spielt"}"#,
            r#"{"lauf":4,"t":2000,"art":"ereignis","e":"MPV_ENDE","code":2}"#,
            r#"{"lauf":4,"t":30000,"art":"ereignis","e":"TEST_TON","schritt":"spielt","ergebnis":"still","pegel_db":-91}"#,
            r#"{"lauf":4,"t":30100,"art":"ereignis","e":"TEST_TON","schritt":"titel3","ergebnis":"hoerbar","pegel_db":-20,"bis_ton_ms":900}"#,
            r#"{"lauf":4,"t":30200,"art":"ereignis","e":"TEST_TON","schritt":"titel3","ergebnis":"hoerbar","pegel_db":-31,"bis_ton_ms":16200}"#,
            r#"{"lauf":4,"t":31000,"art":"ereignis","e":"TEST","test":"radio_spielt","ergebnis":"fehler","zeile":210,"ms":30000}"#,
            r#"{"lauf":4,"t":32000,"art":"ereignis","e":"TEST","test":"reiter","ergebnis":"ok","ms":900}"#,
            r#"{"lauf":4,"t":33000,"art":"ereignis","e":"TEST_START","test":"toben"}"#,
            r#"{"lauf":4,"t":34000,"art":"ereignis","e":"PANIK","datei":"src/app.rs","zeile":7}"#,
            r#"{"lauf":5,"t":0,"art":"kopf","v":3,"version":"c392d72","board":"pi3","display":"ws-43","mupihat":true,"poweruser":true}"#,
            r#"{"lauf":5,"t":600,"art":"ereignis","e":"TEST","test":"toben","ergebnis":"abgebrochen","ms":0}"#,
        ];
        let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
        let o = bericht(&[Bericht { name: "p.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new());
        assert!(o.contains("**2 mit Fehlern, 0 wackelig**"), "{o}");
        assert!(o.contains("| radio_spielt | 0 | 1 | 0 | 0 | 0 | c392d72:210 (1) |"));
        assert!(o.contains("+1.0 s  MPV_ENDE code=2"));
        assert!(o.contains("| spielt | 1× still | – | – |"), "{o}");
        assert!(o.contains("| titel3 | 2× hoerbar | -31 dB | 0.9 / 16.2 / 16.2 s (2-mal) |"), "{o}");
        assert!(o.contains("**digitalen Ausgang**") && o.contains("TEST_TON ergebnis=still"));
        // der Absturz steht im Lauf davor
        assert!(o.contains("### toben – zuletzt: p.age · Lauf 4") && o.contains("PANIK datei=src/app.rs"));
        assert!(o.contains("c392d72 (Poweruser)"));
        // kein freier Text, auch hier nicht
        assert!(pruefen(r#"{"lauf":4,"t":1,"art":"ereignis","e":"TEST_START","test":"Leas Test"}"#).is_none());
        // Berichte der anderen Boxen haben diesen Teil nicht
        assert!(!bericht(&[], 0, &Alter::new()).contains("Poweruser"));
    }

    /// `titel_lang` wird nie fertig (Strom weg, Mensch, Zeit um): Alles bis dahin steht trotzdem im Bericht
    #[test]
    fn lange_playlists_auch_ohne_testende() {
        let schritt = |ziel: u32, dazu: &str| {
            format!(r#"{{"lauf":4,"t":2000,"art":"ereignis","e":"SOLOIST_MISST","schritt":"sprung","ziel":{ziel},"zu_spaet":false{dazu},"laeuft":21,"richtig":null,"box_nummer":21,"hinweis":false,"ms":null,"wechsel":1,"davor":20,"danach":80,"wie_liste":20,"wie_gehoert":1,"andere":0,"ohne_namen":0,"davor_max":20,"danach_max":80,"erfragt":1,"ungefragt":0,"ungefragt_davor":0,"folge":[[20,80]]}}"#)
        };
        let text = [
            r#"{"lauf":4,"t":0,"art":"kopf","v":3,"version":"c392d72","board":"pi3","display":"ws-43","mupihat":true,"poweruser":true}"#.to_string(),
            r#"{"lauf":4,"t":1000,"art":"ereignis","e":"TEST_START","test":"titel_lang"}"#.to_string(),
            schritt(10, ""),
            schritt(78, r#","zeile":1293"#),
            schritt(101, r#","offen":"unterbrochen""#),
            schritt(120, r#","offen":"ausgelassen""#),
        ];
        let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
        let o = bericht(&[Bericht { name: "p.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new());
        for soll in ["| sprung | 10 |", "20 / 80 | ok |", "**falsch** (Zeile 1293)", "**unterbrochen**", "**nicht geprüft**"] {
            assert!(o.contains(soll), "{soll}: {o}");
        }
    }

    #[test]
    fn schluessel_mit_passwort_ohne_nachfrage() {
        let pfad = std::env::temp_dir().join(format!("zepobox-schluessel-{}.age", crate::auth::random_token()));
        let privat = age::pq::Identity::generate();
        let mut r = age::scrypt::Recipient::new(SecretString::from("Erfundenes Paßwort 1".to_string()));
        r.set_work_factor(2);
        std::fs::write(&pfad, age::encrypt(&r, privat.to_string().expose_secret().as_bytes()).unwrap()).unwrap();
        let geladen = privat_laden(&pfad, Some("Erfundenes Paßwort 1".into())).unwrap();
        assert_eq!(geladen.to_public().to_string(), privat.to_public().to_string());
        assert!(privat_laden(&pfad, Some("falsch".into())).is_err());
        std::fs::remove_file(&pfad).unwrap();
    }

    #[test]
    fn eltern_meldung_mit_ablauf() {
        let text = [
            r#"{"lauf":2,"t":0,"art":"kopf","v":1,"version":"c392d72","board":"pi3","display":"ws-43","mupihat":false}"#,
            r#"{"lauf":2,"t":60000,"art":"ereignis","e":"WIEDERGABE_ANGEFORDERT","quelle":"spotify_album"}"#,
            r#"{"lauf":2,"t":61000,"art":"ereignis","e":"MEHRFACH_GETIPPT","quelle":"spotify_album"}"#,
            r#"{"lauf":2,"t":90000,"art":"ereignis","e":"PROBLEM_GEMELDET","bereich":"spotify"}"#,
        ];
        let zeilen: Vec<Zeile> = text.iter().map(|l| pruefen(l).unwrap_or_else(|| panic!("{l}"))).collect();
        let o = bericht(&[Bericht { name: "b.age".into(), zeilen, verworfen: 0 }], 0, &Alter::new());
        assert!(o.contains("## Von Eltern gemeldet"));
        assert!(o.contains("spotify (1)"));
        assert!(o.contains("-29.0 s  MEHRFACH_GETIPPT quelle=spotify_album"));
        // ein unbekannter Bereich (freier Text) wird verworfen
        assert!(pruefen(r#"{"lauf":2,"t":1,"art":"ereignis","e":"PROBLEM_GEMELDET","bereich":"Lea weint"}"#).is_none());
    }
}
