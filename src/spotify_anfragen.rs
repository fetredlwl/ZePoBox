//! Wie viele Anfragen die Box an Spotify stellt, und was einer Pause vorausging.
//!
//! Spotify sagt nur „zu viele Anfragen“, nicht welche. Das Protokoll reicht oft nur bis zum letzten Einschalten zurück,
//! die Ursache einer Pause war danach nicht mehr zu finden (Rückmeldung 25.12.2026). Darum zählt die Box je Stunde mit
//! und merkt sich das auf der Karte: nur Art, Anlass und Anzahl, nie Namen, Nummern oder Suchwörter.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::diagnose::ereignis::{SpotifyAnfragen, SpotifyVon, SpotifyWas};
use crate::state::now_secs;

const STUNDE: u64 = 3600;
const TAG: u64 = 86_400;
const MAX_STUNDEN: usize = 60;
/// Auf die Karte: nach so vielen Anfragen oder nach dieser Zeit
const SCHREIBEN_ANZAHL: u32 = 50;
const SCHREIBEN_ZEIT: Duration = Duration::from_secs(300);

tokio::task_local! {
    static VON: SpotifyVon;
}

/// Alle Anfragen in `arbeit` zählen zu diesem Anlass
pub async fn fuer<T>(von: SpotifyVon, arbeit: impl Future<Output = T>) -> T {
    VON.scope(von, arbeit).await
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Stunde {
    /// Beginn (Sekunden seit 1970)
    ab: u64,
    zahl: Vec<SpotifyAnfragen>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Pause {
    seit: u64,
    bis: u64,
    /// Anfragen der 24 Stunden davor
    davor: Vec<SpotifyAnfragen>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Buch {
    stunden: Vec<Stunde>,
    pause: Option<Pause>,
}

fn dazu(liste: &mut Vec<SpotifyAnfragen>, was: SpotifyWas, von: SpotifyVon, n: u32) {
    match liste.iter_mut().find(|a| (a.was, a.von) == (was, von)) {
        Some(a) => a.n = a.n.saturating_add(n),
        None => liste.push(SpotifyAnfragen { was, von, n }),
    }
}

impl Buch {
    fn zaehlen(&mut self, jetzt: u64, was: SpotifyWas, von: SpotifyVon) {
        let ab = jetzt - jetzt % STUNDE;
        // (Stunden „in der Zukunft“ bleiben: Direkt nach dem Einschalten geht die Uhr manchmal noch nach)
        self.stunden.retain(|s| s.ab + TAG + STUNDE > jetzt);
        match self.stunden.iter_mut().find(|s| s.ab == ab) {
            Some(s) => dazu(&mut s.zahl, was, von, 1),
            None => self.stunden.push(Stunde { ab, zahl: vec![SpotifyAnfragen { was, von, n: 1 }] }),
        }
        if self.stunden.len() > MAX_STUNDEN {
            self.stunden.remove(0);
        }
    }

    /// Die letzten 24 Stunden, das meiste zuerst
    fn tag(&self, jetzt: u64) -> Vec<SpotifyAnfragen> {
        let mut out = Vec::new();
        for a in self.stunden.iter().filter(|s| s.ab <= jetzt && s.ab + TAG > jetzt).flat_map(|s| &s.zahl) {
            dazu(&mut out, a.was, a.von, a.n);
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.n));
        out
    }

    /// Spotify bremst. Falsch: Es ist noch dieselbe Pause (eine zweite Anfrage war schon unterwegs)
    fn pause(&mut self, jetzt: u64, bis: u64) -> bool {
        if let Some(p) = self.pause.as_mut().filter(|p| p.seit <= jetzt && p.bis > jetzt) {
            p.bis = p.bis.max(bis);
            return false;
        }
        self.pause = Some(Pause { seit: jetzt, bis, davor: self.tag(jetzt) });
        true
    }
}

#[derive(Default)]
struct Stand {
    buch: Buch,
    datei: Option<PathBuf>,
    offen: u32,
    geschrieben: Option<Instant>,
}

impl Stand {
    /// Was zu schreiben ist (geschrieben wird ohne die Sperre: Niemand wartet auf die Karte)
    fn auftrag(&mut self) -> Option<(PathBuf, Vec<u8>)> {
        (self.offen, self.geschrieben) = (0, Some(Instant::now()));
        Some((self.datei.clone()?, serde_json::to_vec(&self.buch).ok()?))
    }
}

fn schreiben(auftrag: Option<(PathBuf, Vec<u8>)>) {
    if let Some((datei, text)) = auftrag
        && let Err(e) = crate::state::write_atomic(&datei, &text)
    {
        log::warn!("Spotify-Anfragen nicht gemerkt: {e}");
    }
}

static STAND: Mutex<Option<Stand>> = Mutex::new(None);

fn mit<T>(f: impl FnOnce(&mut Stand) -> T) -> T {
    f(STAND.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

pub fn init(datei: &Path) {
    let buch = std::fs::read(datei).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    mit(|s| *s = Stand { buch, datei: Some(datei.to_path_buf()), ..Stand::default() });
}

/// `art`: wie im Protokoll, z. B. „artists/albums“
fn was(art: &str) -> SpotifyWas {
    match art {
        "artists/albums" => SpotifyWas::KuenstlerAlben,
        "search" => SpotifyWas::Suche,
        "me" => SpotifyWas::Konto,
        a if a.contains("playlists") => SpotifyWas::Playlists,
        a if a.starts_with("albums") => SpotifyWas::Album,
        _ => SpotifyWas::Sonstiges,
    }
}

pub fn zaehlen(art: &str) {
    let von = VON.try_with(|v| *v).unwrap_or(SpotifyVon::Wunsch);
    let auftrag = mit(|s| {
        s.buch.zaehlen(now_secs(), was(art), von);
        s.offen += 1;
        if s.offen >= SCHREIBEN_ANZAHL || s.geschrieben.is_none_or(|g| g.elapsed() >= SCHREIBEN_ZEIT) { s.auftrag() } else { None }
    });
    schreiben(auftrag);
}

/// Spotify nimmt `sekunden` lang keine Anfragen an: festhalten, was vorausging (auch in der Diagnose)
pub fn gebremst(sekunden: u64) {
    let jetzt = now_secs();
    let (davor, auftrag) = mit(|s| {
        let neu = s.buch.pause(jetzt, jetzt + sekunden);
        (if neu { s.buch.pause.as_ref().map(|p| p.davor.clone()) } else { None }, s.auftrag())
    });
    schreiben(auftrag);
    if let Some(davor) = davor {
        crate::diagnose::ereignis(crate::diagnose::ereignis::Ereignis::SpotifyBremst { minuten: sekunden.div_ceil(60), davor });
    }
}

/// Für die Eltern-App: die letzten 24 Stunden und die jüngste Pause
pub fn uebersicht() -> Value {
    mit(|s| json!({ "tag": s.buch.tag(now_secs()), "pause": s.buch.pause }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use SpotifyVon::{Abgleich, Vorrat, Wunsch};
    use SpotifyWas::{KuenstlerAlben, Suche};

    #[test]
    fn pause_merkt_sich_was_vorausging() {
        let start = 1_000 * TAG;
        let mut b = Buch::default();
        b.zaehlen(start, Suche, Wunsch); // vor mehr als einem Tag
        for n in 0..30 {
            b.zaehlen(start + TAG + n * 60, KuenstlerAlben, Vorrat);
        }
        b.zaehlen(start + TAG + STUNDE, KuenstlerAlben, Abgleich);
        b.zaehlen(start + TAG + STUNDE, Suche, Wunsch);
        b.zaehlen(start + TAG + STUNDE, Suche, Wunsch);
        let jetzt = start + TAG + 2 * STUNDE;
        let soll = vec![
            SpotifyAnfragen { was: KuenstlerAlben, von: Vorrat, n: 30 },
            SpotifyAnfragen { was: Suche, von: Wunsch, n: 2 },
            SpotifyAnfragen { was: KuenstlerAlben, von: Abgleich, n: 1 },
        ];
        assert_eq!(b.tag(jetzt), soll);
        assert!(b.pause(jetzt, jetzt + 600));
        // eine zweite Absage gehört zur selben Pause und verkürzt sie nicht
        assert!(!b.pause(jetzt + 1, jetzt + 60) && !b.pause(jetzt + 2, jetzt + 900));
        // übersteht das Ausschalten
        let mut b: Buch = serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        assert_eq!(b.pause, Some(Pause { seit: jetzt, bis: jetzt + 900, davor: soll }));
        // Tage später eine neue: Die alten Anfragen zählen nicht mehr
        assert!(b.pause(jetzt + 5 * TAG, jetzt + 5 * TAG + 60));
        assert_eq!(b.pause.as_ref().unwrap().davor, []);
        // die Uhr geht nach dem Einschalten nach: nichts geht verloren
        b.zaehlen(start, Suche, Wunsch);
        assert_eq!(b.tag(jetzt).iter().map(|a| a.n).sum::<u32>(), 33);
        assert_eq!(serde_json::from_str::<Buch>("{}").unwrap(), Buch::default());
    }

    #[tokio::test]
    async fn anlass_und_art_der_anfragen() {
        assert_eq!(fuer(Vorrat, async { VON.try_with(|v| *v).ok() }).await, Some(Vorrat));
        assert!(VON.try_with(|v| *v).is_err(), "sonst hat es sich jemand gewünscht");
        for (art, soll) in [
            ("artists/albums", KuenstlerAlben),
            ("search", Suche),
            ("me", SpotifyWas::Konto),
            ("me/playlists", SpotifyWas::Playlists),
            ("playlists/items", SpotifyWas::Playlists),
            ("albums", SpotifyWas::Album),
            ("shows/episodes", SpotifyWas::Sonstiges),
        ] {
            assert_eq!(was(art), soll, "{art}");
        }
    }
}
