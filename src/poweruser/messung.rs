//! Wie viele vorige und kommende Lieder nennt Soloist bei langen Playlists? (Test `titel_lang`)
//!
//! Hört in src/soloist.rs nur mit und ändert nichts. Was Soloist nennt, bleibt im Speicher und dient nur dem Vergleich;
//! gemeldet werden Zahlen und ja/nein, nie Titel, Namen, Kennungen oder die Adresse.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::diagnose::ereignis::{Ereignis, MessOffen, MessSchritt};
use crate::titel::{Platz, kennung};

/// Vom Entwickler angegebene Playlist (tools/poweruser.ps1), nur für den nächsten Test
static ADRESSE: Mutex<Option<String>> = Mutex::new(None);
static STAND: Mutex<Option<Stand>> = Mutex::new(None);

pub fn adresse_setzen(uri: Option<String>) {
    *ADRESSE.lock().unwrap_or_else(|e| e.into_inner()) = uri;
}

pub fn adresse() -> Option<String> {
    ADRESSE.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[derive(Default)]
struct Stand {
    /// Die Playlist in ihrer Reihenfolge, so weit Soloist sie genannt hat
    liste: Vec<Platz>,
    /// Beim ersten Start wächst die Liste noch; danach kommen nur Lieder am Ende dazu
    anfang: bool,
    /// „Zufall“ war an: Was er danach nennt, sagt nichts über die Reihenfolge der Playlist
    mischt: bool,
    gehoert: Vec<Platz>,
    seit_wechsel: Option<Instant>,
    a: Abschnitt,
    /// Dieser Schritt läuft und ist noch nicht gemeldet
    laeuft: Option<(MessSchritt, u32)>,
}

/// Was seit dem letzten Schritt geschah
#[derive(Default)]
struct Abschnitt {
    wechsel: u32,
    erfragt: u32,
    ungefragt: u32,
    ungefragt_davor: u32,
    davor_max: u32,
    danach_max: u32,
    folge: Vec<(u32, u32)>,
    /// Die längste Antwort seit dem letzten Titelwechsel
    beste: Option<Antwort>,
}

#[derive(Clone, Default)]
struct Antwort {
    davor: u32,
    danach: u32,
    andere: u32,
    ohne_namen: u32,
    wie_liste: u32,
    wie_gehoert: u32,
}

fn platz(item: &Value) -> Platz {
    let name = item["decorations"]["identity"]["name"].as_str().or(item["name"].as_str()).unwrap_or_default().to_string();
    Platz { name, kennung: kennung(item) }
}

fn leer(p: &Platz) -> bool {
    p.name.is_empty() && p.kennung.is_empty()
}

/// Dasselbe Lied: Nennt Soloist beide Kennungen, zählen nur sie
fn dasselbe(a: &Platz, b: &Platz) -> bool {
    if a.kennung.is_empty() || b.kennung.is_empty() { !a.name.is_empty() && a.name == b.name } else { a.kennung == b.kennung }
}

impl Stand {
    /// Platz des laufenden Lieds (None: unbekannt, oder es steht mehrfach darin)
    fn bei(&self) -> Option<usize> {
        let jetzt = self.gehoert.last()?;
        let mut da = self.liste.iter().enumerate().filter(|(_, p)| dasselbe(p, jetzt)).map(|(n, _)| n);
        let n = da.next()?;
        da.next().is_none().then_some(n)
    }

    fn titel(&mut self, item: &Value) {
        let neu = platz(item);
        if leer(&neu) || self.gehoert.last().is_some_and(|p| dasselbe(p, &neu)) {
            return;
        }
        self.gehoert.push(neu);
        self.seit_wechsel = Some(Instant::now());
        self.a.beste = None;
    }

    fn schlange(&mut self, v: &Value, erfragt: bool) {
        let alle = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        let (vorige, kommende) = (alle("previous"), alle("upcoming"));
        let aus_liste = |l: &[Value]| -> Vec<Platz> { l.iter().filter(|e| e["source"].as_str() == Some("context")).map(|e| platz(&e["item"])).collect() };
        // („previous“ beginnt mit dem zuletzt gespielten Lied)
        let (davor, danach) = (aus_liste(&vorige), aus_liste(&kommende));
        let (zd, zk) = (davor.len() as u32, danach.len() as u32);
        if !erfragt {
            self.a.ungefragt += 1;
            self.a.ungefragt_davor = self.a.ungefragt_davor.max(zd);
            return;
        }
        self.a.erfragt += 1;
        self.a.davor_max = self.a.davor_max.max(zd);
        self.a.danach_max = self.a.danach_max.max(zk);
        // (die ersten drei und die letzten sechs: Bei einem weiten Sprung kommt nach jedem Lied eine)
        if self.a.folge.len() >= 9 {
            self.a.folge.remove(3);
        }
        self.a.folge.push((zd, zk));
        let Some(jetzt) = self.gehoert.last().cloned() else { return };
        // (eine Antwort von vor dem Titelwechsel gehört nicht zu diesem Lied)
        if davor.iter().chain(&danach).any(|p| !jetzt.kennung.is_empty() && p.kennung == jetzt.kennung) {
            return;
        }
        if self.anfang {
            if danach.len() + 1 >= self.liste.len() {
                self.liste = std::iter::once(jetzt).chain(danach.iter().cloned()).collect();
            }
        } else if let Some(n) = self.bei().filter(|_| !self.mischt) {
            let passt = match (self.liste.get(n + 1), danach.first()) {
                (Some(a), Some(b)) => dasselbe(a, b),
                (None, Some(_)) => n > 0 && davor.first().is_some_and(|p| dasselbe(p, &self.liste[n - 1])),
                _ => false,
            };
            if passt {
                self.liste.extend(danach.iter().skip(self.liste.len() - n - 1).cloned());
            }
        }
        let gleich = |soll: &mut dyn Iterator<Item = &Platz>| davor.iter().zip(soll).take_while(|(a, b)| dasselbe(a, b)).count() as u32;
        let wie_liste = self.bei().map_or(0, |n| gleich(&mut self.liste[..n].iter().rev()));
        let wie_gehoert = gleich(&mut self.gehoert.iter().rev().skip(1));
        let neu = Antwort {
            davor: zd,
            danach: zk,
            andere: (vorige.len() + kommende.len()) as u32 - zd - zk,
            ohne_namen: davor.iter().chain(&danach).filter(|p| p.name.is_empty()).count() as u32,
            wie_liste,
            wie_gehoert,
        };
        if self.a.beste.as_ref().is_none_or(|b| b.davor + b.danach <= zd + zk) {
            self.a.beste = Some(neu);
        }
    }
}

/// Jede Meldung von Soloist (src/soloist.rs). `erfragt`: Die Box wartet gerade auf die ganze Warteschlange
pub fn mitlesen(v: &Value, erfragt: bool) {
    let mut stand = STAND.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = stand.as_mut() else { return };
    match v["type"].as_str() {
        Some("track_changed") => {
            s.a.wechsel += 1;
            s.titel(&v["item"]);
        }
        Some("playback_state") => s.titel(&v["item"]),
        Some("queue_changed") => s.schlange(v, erfragt),
        _ => {}
    }
}

/// Eine neue Playlist: alles von vorn
pub fn beginnen(schritt: MessSchritt, ziel: u32) {
    *STAND.lock().unwrap_or_else(|e| e.into_inner()) = Some(Stand { anfang: true, laeuft: Some((schritt, ziel)), ..Stand::default() });
}

pub fn beenden() {
    *STAND.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn mit<T: Default>(f: impl FnOnce(&mut Stand) -> T) -> T {
    STAND.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(f).unwrap_or_default()
}

/// Ab jetzt zählt der nächste Schritt
pub fn schritt(schritt: MessSchritt, ziel: u32) {
    mit(|s| (s.a, s.laeuft) = (Abschnitt::default(), Some((schritt, ziel))));
}

/// Welcher Schritt läuft noch? (Für einen Abbruch mittendrin)
pub fn unfertig() -> Option<(MessSchritt, u32)> {
    mit(|s| s.laeuft)
}

/// Die Playlist ist gewählt: Ihre Reihenfolge steht fest
pub fn anfang_vorbei() {
    mit(|s| s.anfang = false);
}

/// „Zufall“ geht an oder aus
pub fn mischt(an: bool) {
    mit(|s| s.mischt = an);
}

/// Das wievielte Lied der Playlist wirklich läuft (ab 1; None: unbekannt)
pub fn laeuft() -> Option<u32> {
    mit(|s| s.bei().map(|n| n as u32 + 1))
}

/// So viele kommende nannte Soloist in diesem Schritt höchstens
pub fn kommende() -> u32 {
    mit(|s| s.a.danach_max)
}

/// Seit so langer Zeit läuft dasselbe Lied, und Soloist hat dazu geantwortet
pub fn ruhig(seit: Duration) -> bool {
    mit(|s| s.a.beste.is_some() && s.seit_wechsel.is_none_or(|t| t.elapsed() >= seit))
}

/// Was ein Schritt ergab. Nichts gesetzt: Er stimmte
#[derive(Default)]
pub struct Urteil {
    pub zeile: Option<u32>,
    pub zu_spaet: bool,
    pub offen: Option<MessOffen>,
    /// Bis zum Ton
    pub ms: Option<u64>,
}

/// Den Schritt melden. `ziel` und alle Nummern ab 1; `box_nummer`, `hinweis`: was am Display steht
pub fn melden(schritt: MessSchritt, ziel: u32, urteil: Urteil, box_nummer: u32, hinweis: bool) {
    let Urteil { zeile, zu_spaet, offen, ms } = urteil;
    let vorn = matches!(schritt, MessSchritt::AuswahlBefehl | MessSchritt::AuswahlSuche | MessSchritt::AuswahlFest | MessSchritt::AuswahlKurz | MessSchritt::Neustart);
    let Some(e) = mit(|s| {
        s.laeuft = None;
        let laeuft = s.bei().map(|n| n as u32 + 1);
        let b = s.a.beste.clone();
        let zahl = |f: fn(&Antwort) -> u32| b.as_ref().map(f);
        Some(Ereignis::SoloistMisst {
            schritt,
            ziel,
            zeile,
            zu_spaet,
            offen,
            laeuft,
            // (bei der Auswahl ist `ziel` der wievielte Kandidat: Er beginnt vorn. 0 oder „Zufall“: Es gibt keine Nummer)
            richtig: laeuft.filter(|_| ziel > 0 && !s.mischt && offen.is_none()).map(|n| n == if vorn { 1 } else { ziel }),
            box_nummer,
            hinweis,
            ms,
            wechsel: s.a.wechsel,
            davor: zahl(|b| b.davor),
            danach: zahl(|b| b.danach),
            wie_liste: zahl(|b| b.wie_liste),
            wie_gehoert: zahl(|b| b.wie_gehoert),
            andere: zahl(|b| b.andere),
            ohne_namen: zahl(|b| b.ohne_namen),
            davor_max: s.a.davor_max,
            danach_max: s.a.danach_max,
            erfragt: s.a.erfragt,
            ungefragt: s.a.ungefragt,
            ungefragt_davor: s.a.ungefragt_davor,
            folge: s.a.folge.clone(),
        })
    }) else {
        return;
    };
    // (nur Zahlen und feste Wörter)
    log::info!("Poweruser: titel_lang {}", serde_json::to_string(&e).unwrap_or_default());
    crate::diagnose::ereignis(e);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(n: u32) -> Value {
        json!({ "uri": format!("spotify:track:x{n}"), "decorations": { "identity": { "name": format!("Lied {n}") } } })
    }

    fn schlange(davor: impl Iterator<Item = u32>, danach: impl Iterator<Item = u32>) -> Value {
        let e = |n| json!({ "source": "context", "item": item(n) });
        json!({ "type": "queue_changed", "previous": davor.map(e).collect::<Vec<_>>(), "upcoming": danach.map(e).collect::<Vec<_>>() })
    }

    /// Höchstens 20 vorige: Die Messung kennt trotzdem die wahre Nummer und sagt, in welcher Reihenfolge die vorigen stehen
    #[test]
    fn misst_die_wahre_nummer() {
        let mut s = Stand { anfang: true, ..Stand::default() };
        s.titel(&item(1));
        s.schlange(&schlange(0..0, 2..82), true);
        s.anfang = false;
        for n in 2..=101 {
            s.titel(&item(n));
            s.schlange(&schlange((n.saturating_sub(20).max(1)..n).rev(), n + 1..(n + 81).min(143)), true);
        }
        assert_eq!((s.bei(), s.liste.len()), (Some(100), 142), "auch hinter dem, was der Start nannte");
        let b = s.a.beste.clone().unwrap();
        assert_eq!((b.davor, b.wie_liste, b.wie_gehoert, s.a.davor_max, s.a.folge.len()), (20, 20, 20, 20, 9));
        // zurück: Die vorigen stehen einmal wie in der Playlist, einmal so, wie gehört
        for n in (5..=100).rev() {
            s.titel(&item(n));
        }
        s.schlange(&schlange((1..5).rev(), 6..86), true);
        let b = s.a.beste.clone().unwrap();
        assert_eq!((s.bei(), b.wie_liste, b.wie_gehoert), (Some(4), 4, 0));
        s.schlange(&schlange(6..26, 6..86), true);
        // (das laufende Lied steht nicht darin: Die Antwort zählt)
        let b = s.a.beste.clone().unwrap();
        assert_eq!((b.davor, b.wie_liste, b.wie_gehoert), (20, 0, 20));
        // eine Antwort von vor dem Titelwechsel zählt nicht
        s.titel(&item(6));
        s.schlange(&schlange((1..5).rev(), 6..86), true);
        assert!(s.a.beste.is_none());
    }
}
