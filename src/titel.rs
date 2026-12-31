//! Alle Titel eines Albums für die Titelliste („Titel 1 von 12“).
//!
//! Soloist kennt gleich nach dem Start nur die nächsten paar Titel; der Rest kommt erst nach und nach. Die ganze Liste
//! holt die Box deshalb einmal und merkt sie sich auf der Karte: Ein Album ändert sich nicht, jedes weitere Abspielen
//! kostet keine Anfrage. Zuerst fragt sie die öffentliche Seite des Albums (die zum Einbetten auf Webseiten): Die geht
//! ohne Zugang und auch dann, wenn Spotify die Box bremst; vorher stand dann nur „1 / 4“ da (Rückmeldung 24.12.2026).
//! Erst wenn das nicht klappt, fragt sie mit den Zugangsdaten der Eltern. Sonst gilt, was Soloist meldet.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::spotify_api::ApiError;
use crate::spotify_search::{self, Keys};

/// So lange wartet die Anzeige höchstens auf die ganze Liste
const WARTEN: Duration = Duration::from_secs(8);
const WARTEN_SEITE: Duration = Duration::from_secs(4);
/// … und nebenbei, wenn niemand darauf wartet
const WARTEN_NEBENBEI: Duration = Duration::from_secs(15);
/// Hat es nicht geklappt: Pausen vor den nächsten Versuchen in Sekunden, die letzte wiederholt sich
const PAUSEN: [u64; 4] = [10, 30, 120, 300];
const VERSUCHE: usize = 12;
/// Vorrat: so oft noch einmal für die Alben, die nicht zu bekommen waren, mit dieser Pause davor
const VORRAT_RUNDEN: usize = 4;
const VORRAT_PAUSE: Duration = Duration::from_secs(15 * 60);
const MAX_SEITEN: usize = 20;
/// Mehr Titel nennt die öffentliche Seite nicht: So viele heißt „vielleicht noch mehr“
const SEITE_HOECHSTENS: usize = 100;
/// Mehr Titel lässt Spotify in einer Playlist nicht zu
const ANZAHL_HOECHSTENS: usize = 10_000;
/// So viel vom Kopf der großen öffentlichen Seite höchstens lesen (die Anzahl stand am 26.12.2026 bei 19 KB)
const KOPF_HOECHSTENS: usize = 128 * 1024;
/// So viele Titel kennt Soloist gleich nach dem Start: Mehr sagt eine so kurze Liste nicht
pub const ANFANGS_BEKANNT: usize = 4;

#[derive(Serialize, Deserialize)]
struct Gemerkt {
    titel: Vec<String>,
}

/// Ein Titel einer Playlist: `platz` ist seine Stelle bei Spotify. Dort zählen auch Einträge mit, die die Box nicht
/// zeigt (gesperrte Titel, eigene Dateien am PC)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lied {
    pub name: String,
    /// Spotifys Kennung (leer: unbekannt)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kennung: String,
    pub platz: u32,
}

/// Eine Playlist, auf der Karte gemerkt. Anders als ein Album ändert sie sich: Die Box zeigt die gemerkte gleich und
/// sieht nebenbei nach, ob sie noch stimmt
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub lieder: Vec<Lied>,
    /// Gehört dem Konto der Box: nur dann lässt sie sich umsortieren
    #[serde(default)]
    pub eigen: bool,
    /// Stand bei Spotify (leer: von der öffentlichen Seite)
    #[serde(default)]
    pub stand: String,
    /// zuletzt nachgesehen (Sekunden seit 1970)
    #[serde(default)]
    pub geprueft: u64,
}

impl Playlist {
    pub fn namen(&self) -> Vec<String> {
        self.lieder.iter().map(|l| l.name.clone()).collect()
    }

    /// Von Stelle `von` an Stelle `nach` (beide in der gezeigten Liste). Ergebnis: dasselbe für Spotify
    /// (`range_start`, `insert_before`; beide zählen vor dem Verschieben)
    pub fn verschieben(&mut self, von: usize, nach: usize) -> Option<(u32, u32)> {
        if von == nach || von >= self.lieder.len() || nach >= self.lieder.len() {
            return None;
        }
        let start = self.lieder[von].platz;
        let vor = if nach > von { self.lieder[nach].platz + 1 } else { self.lieder[nach].platz };
        let lied = self.lieder.remove(von);
        for l in &mut self.lieder {
            if l.platz > start && l.platz < vor {
                l.platz -= 1;
            } else if l.platz >= vor && l.platz < start {
                l.platz += 1;
            }
        }
        self.lieder.insert(nach, Lied { platz: if vor > start { vor - 1 } else { vor }, ..lied });
        Some((start, vor))
    }
}

impl Playlist {
    /// Dieselbe Verschiebung, wie Spotify sie bekommen hat
    pub fn nachziehen(&mut self, start: u32, vor: u32) {
        let Some(von) = self.lieder.iter().position(|l| l.platz == start) else { return };
        let nach = if vor > start { self.lieder.iter().rposition(|l| l.platz < vor) } else { self.lieder.iter().position(|l| l.platz >= vor) };
        if let Some(nach) = nach {
            self.verschieben(von, nach);
        }
    }
}

impl Playlist {
    /// Die Box hat hinten ein Lied angehängt. Der Stand bei Spotify ist danach unbekannt (vielleicht hat auch jemand am
    /// Handy etwas geändert): Beim nächsten Nachsehen liest die Box sie neu
    pub fn anhaengen(&mut self, name: &str) {
        let platz = self.lieder.last().map_or(0, |l| l.platz + 1);
        self.lieder.push(Lied { name: name.trim().chars().take(200).collect(), kennung: String::new(), platz });
        self.stand.clear();
    }

    /// Die Box hat ein Lied herausgenommen; steht es mehrfach darin, sind alle `anzahl` weg. false: Hier heißen nicht
    /// genau so viele so, es ist also nicht zu erkennen, welche es waren
    pub fn herausnehmen(&mut self, name: &str, anzahl: usize) -> bool {
        let name: String = name.trim().chars().take(200).collect();
        if anzahl == 0 || self.lieder.iter().filter(|l| l.name == name).count() != anzahl {
            return false;
        }
        let mut weg = 0;
        self.lieder.retain_mut(|l| {
            l.platz -= weg;
            weg += u32::from(l.name == name);
            l.name != name
        });
        self.stand.clear();
        true
    }
}

/// So lange gilt eine gemerkte Playlist, ohne nachzusehen: eigene, fremde
const FRISCH_EIGENE: u64 = 10 * 60;
const FRISCH_FREMDE: u64 = 6 * 3600;

impl Playlist {
    pub fn frisch(&self, jetzt: u64) -> bool {
        // (geht die Uhr nach dem Start noch falsch, lieber nachsehen)
        jetzt.checked_sub(self.geprueft).is_some_and(|s| s < if self.eigen { FRISCH_EIGENE } else { FRISCH_FREMDE })
    }
}

/// Nummer der Playlist, wenn die Adresse eine ist
pub fn playlist_id(uri: &str) -> Option<&str> {
    uri.strip_prefix("spotify:playlist:").filter(|id| crate::spotify_sync::valid_spotify_id(id))
}

pub fn playlist_gemerkt(cache_dir: &Path, id: &str) -> Option<Playlist> {
    let p: Playlist = serde_json::from_slice(&std::fs::read(datei(cache_dir, &format!("playlist-{id}"))).ok()?).ok()?;
    (!p.lieder.is_empty()).then_some(p)
}

pub fn playlist_merken(cache_dir: &Path, id: &str, p: &Playlist) {
    schreiben(&datei(cache_dir, &format!("playlist-{id}")), p);
}

/// Eine lange fremde Playlist, die niemand ganz nennt: DIE eine Liste, auf der Karte gemerkt. Jeder Platz gehört nur sich
/// selbst; wer ihn füllen darf, steht bei [`einpflegen`]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Lang {
    /// So viele sind es (0: unbekannt)
    pub anzahl: usize,
    /// Die Namen, so weit sie jemand genannt hat (leer: noch niemand)
    #[serde(default)]
    pub namen: Vec<String>,
    /// Spotifys Kennungen dazu, gleich viele (leer: niemand hat eine genannt). Sie bleiben auf der Karte
    #[serde(default)]
    pub kennungen: Vec<String>,
    /// Nennt die öffentliche Seite Kennungen? (None: noch nicht gesehen; nur für die Diagnose)
    #[serde(default)]
    pub seite_nennt: Option<bool>,
    /// Die Plätze sind selbst gezählt. Bis dev-0.0.24 kamen sie aus der Zahl der vorigen Lieder, ab dem 21. stehen dort falsche
    /// Namen: Ohne dieses Feld gilt die Datei nicht. Die alte Version übergeht es und schreibt sie wieder ohne
    #[serde(default)]
    pub gezaehlt: bool,
    /// Zuletzt auf der öffentlichen Seite nachgesehen (Sekunden seit 1970, 0: noch nie)
    pub geprueft: u64,
}

/// Ein Platz in der Liste: Name und, wenn die Quelle sie nennt, Spotifys Kennung des Lieds
#[derive(Clone, Default, PartialEq)]
pub struct Platz {
    pub name: String,
    pub kennung: String,
}

// (steht im Protokoll und in Tests: Die Kennung gehört dort nicht hin)
impl std::fmt::Debug for Platz {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.name.fmt(f)
    }
}

impl Platz {
    /// Dasselbe Lied? Die gleiche Kennung genügt. Verschiedene sagen nichts: Für andere Länder führt Spotify dasselbe Lied unter
    /// einer anderen; dann zählt der Name
    pub fn gleich(&self, andere: &Platz) -> bool {
        !self.kennung.is_empty() && self.kennung == andere.kennung || gleicher_name(&self.name, &andere.name)
    }

    pub fn liste(namen: &[String], kennungen: &[String]) -> Vec<Platz> {
        let da = kennungen.len() == namen.len();
        namen.iter().enumerate().map(|(n, name)| Platz { name: name.clone(), kennung: if da { kennungen[n].clone() } else { String::new() } }).collect()
    }

    /// Namen und Kennungen getrennt (keine einzige Kennung: leer)
    pub fn trennen(liste: Vec<Platz>) -> (Vec<String>, Vec<String>) {
        let nennt = liste.iter().any(|p| !p.kennung.is_empty());
        let (namen, kennungen) = liste.into_iter().map(|p| (p.name, p.kennung)).unzip();
        (namen, if nennt { kennungen } else { Vec::new() })
    }
}

/// Spotifys Kennung eines Lieds, bei Soloist und auf der öffentlichen Seite an derselben Stelle (leer: keine)
pub fn kennung(v: &Value) -> String {
    v["uri"].as_str().and_then(|u| u.strip_prefix("spotify:track:")).filter(|k| k.len() <= 40 && k.bytes().all(|b| b.is_ascii_alphanumeric())).unwrap_or_default().to_string()
}

impl Lang {
    pub fn liste(&self) -> Vec<Platz> {
        Platz::liste(&self.namen, &self.kennungen)
    }

    pub fn setzen(&mut self, liste: Vec<Platz>) {
        (self.namen, self.kennungen) = Platz::trennen(liste);
    }

    pub fn frisch(&self, jetzt: u64) -> bool {
        self.anzahl > 0 && jetzt.checked_sub(self.geprueft).is_some_and(|s| s < FRISCH_FREMDE)
    }
}

pub fn playlist_anzahl(cache_dir: &Path, id: &str) -> Option<usize> {
    lange_playlist(cache_dir, id).map(|l| l.anzahl).filter(|n| *n > 0)
}

/// Was auf der Karte steht, gleich wie alt: Altes zeigen und nebenbei nachsehen ist besser als nichts zeigen
pub fn lange_playlist(cache_dir: &Path, id: &str) -> Option<Lang> {
    let l: Lang = serde_json::from_slice(&std::fs::read(datei(cache_dir, &format!("anzahl-{id}"))).ok()?).ok()?;
    // (von der alten Version: Nur die Anzahl kam nie aus dem Fenster von Soloist. Die Namen nennt die Seite gleich neu)
    Some(if l.gezaehlt { l } else { Lang { anzahl: l.anzahl, ..Lang::default() } })
}

pub fn lange_merken(cache_dir: &Path, id: &str, l: &Lang) {
    schreiben(&datei(cache_dir, &format!("anzahl-{id}")), &Lang { gezaehlt: true, ..l.clone() });
}

/// So viele Namen hintereinander müssen versetzt passen, damit der Rest mitrückt
const BELEGT_AB: usize = 3;
/// So weit rückt der Rest höchstens mit (Lieder dazu, heraus oder gesperrt)
const RUECKT_HOECHSTENS: usize = 20;

/// Derselbe Titel? Soloist und die öffentliche Seite schreiben manches verschieden: Leerzeichen, groß und klein, gekürzt,
/// ein Zusatz wie „(Remastered)“
pub fn gleicher_name(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    // (Zeichen für Zeichen: Die Titelliste vergleicht viele Namen, und die meisten unterscheiden sich früh)
    fn glatt(s: &str) -> impl Iterator<Item = char> + '_ {
        s.split_whitespace().enumerate().flat_map(|(n, wort)| (n > 0).then_some(' ').into_iter().chain(wort.chars().flat_map(char::to_lowercase)))
    }
    let (mut a, mut b) = (glatt(a), glatt(b));
    let mut gleich = 0;
    let zusatz: String = loop {
        match (a.next(), b.next()) {
            (Some(x), Some(y)) if x == y => gleich += 1,
            (Some(_), Some(_)) => return false,
            (None, None) => return true,
            (Some(x), None) => break std::iter::once(x).chain(a).take(3).collect(),
            (None, Some(x)) => break std::iter::once(x).chain(b).take(3).collect(),
        }
    };
    // (der Zusatz beginnt mit einem Leerzeichen: „Lied 1“ ist nicht „Lied 12“. Gekürzt wird erst ab 200 Zeichen)
    gleich >= 199 || gleich >= 3 && (zusatz.starts_with(" (") || zusatz.starts_with(" - ") || zusatz.starts_with(" ["))
}

/// Neue Angaben (`neu`, ab Platz 0, leer: unbekannt) in die eine Liste einpflegen. Playlists verändern sich, und ein falscher
/// Name ist schlimmer als keiner. Deshalb:
/// 1. Wer einen Platz nennt, füllt genau diesen Platz. Das Jüngere gilt.
/// 2. Der Rest dahinter bleibt, wenn die letzten genannten Namen dort stehen, wo sie bisher standen.
/// 3. Stehen sie versetzt (vorn kam etwas dazu oder weg), rückt der Rest genauso weit mit.
/// 4. Ist es nicht zu erkennen (ausgetauscht, umsortiert, lauter gleiche Namen), ist der Rest wieder unbekannt.
///
/// Ergebnis: so viele Plätze ist der Rest nach vorn gerückt (0: keinen, None: unbekannt)
pub fn einpflegen(liste: &mut Vec<Platz>, neu: &[Platz]) -> Option<isize> {
    let passen = |liste: &[Platz], d: isize| {
        // Von hinten: so viele Namen passen, wenn der Rest um `d` versetzt ist (Unbekanntes zählt weder so noch so)
        let mut mal = 0;
        for (n, neu) in neu.iter().enumerate().rev().filter(|(_, neu)| !neu.name.is_empty()) {
            let Some(n) = n.checked_add_signed(d) else { break };
            match liste.get(n) {
                // (hinter dem Bekannten ist es ebenso unbekannt: Soloist nennt beim Hören immer mehr)
                None => {}
                Some(da) if da.name.is_empty() => {}
                Some(da) if da.gleich(neu) => mal += 1,
                _ => break,
            }
        }
        mal
    };
    let widerspruch = liste.iter().zip(neu).any(|(a, n)| !a.name.is_empty() && !n.name.is_empty() && !a.gleich(n));
    let weit = RUECKT_HOECHSTENS as isize;
    let versatz = if !widerspruch {
        Some(0)
    } else {
        let laengen: Vec<(isize, usize)> = (-weit..=weit).map(|d| (d, passen(liste, d))).collect();
        let hoechste = laengen.iter().map(|l| l.1).max().unwrap_or(0);
        let mut beste = laengen.iter().filter(|l| l.1 == hoechste);
        match (beste.next(), beste.next()) {
            (Some(&(d, mal)), None) if mal >= if d == 0 { 1 } else { BELEGT_AB } => Some(d),
            _ => None,
        }
    };
    let rest = |d: isize| neu.len().checked_add_signed(d).map(|ab| liste.get(ab..).unwrap_or_default().to_vec()).unwrap_or_default();
    // (stände ein Lied danach einmal mehr da als vorher, ist es gewandert und nicht neu dazugekommen: Dann ist der Rest unklar)
    let oft = |l: &[Platz], name: &String| l.iter().filter(|t| t.name == *name).count();
    let gewandert = |r: &[Platz]| neu.iter().map(|p| &p.name).any(|name| !name.is_empty() && oft(r, name) > 0 && oft(neu, name) + oft(r, name) > oft(liste, name));
    let versatz = versatz.filter(|d| !widerspruch || !gewandert(&rest(*d)));
    let rest = versatz.map(rest).unwrap_or_default();
    // (ein Platz, den `neu` nicht nennt, behält seinen Namen nur, wenn alles andere passt)
    let kopf = neu.iter().enumerate().map(|(n, neu)| match liste.get(n) {
        Some(da) if neu.name.is_empty() && !widerspruch => da.clone(),
        // (nennt die eine Quelle keine Kennung, gilt weiter die der anderen)
        Some(da) if neu.kennung.is_empty() && gleicher_name(&da.name, &neu.name) => Platz { name: neu.name.clone(), kennung: da.kennung.clone() },
        _ => neu.clone(),
    });
    let kopf: Vec<Platz> = kopf.collect();
    *liste = kopf;
    liste.extend(rest);
    versatz
}

/// Die Anzahl steht im Kopf der großen öffentlichen Seite; nur bis dahin lesen (die ganze hat fast 600 KB)
async fn anzahl_holen(http: &reqwest::Client, id: &str, warten: Duration) -> Seite<usize> {
    #[cfg(test)]
    if let Some(kopf) = tests::kopf() {
        return anzahl_im_kopf(&kopf.ok_or(Fehlt::Nochmal)?);
    }
    let lesen = async {
        let mut antwort = http.get(format!("https://open.spotify.com/playlist/{id}")).send().await.ok()?.error_for_status().ok()?;
        let mut kopf = Vec::new();
        while let Some(stueck) = antwort.chunk().await.ok()? {
            let ab = kopf.len().saturating_sub(8);
            kopf.extend_from_slice(&stueck);
            if kopf.len() >= KOPF_HOECHSTENS || kopf[ab..].windows(7).any(|w| w == b"</head>") {
                break;
            }
        }
        Some(kopf)
    };
    let kopf = tokio::time::timeout(warten, lesen).await.ok().flatten().ok_or(Fehlt::Nochmal)?;
    anzahl_im_kopf(&String::from_utf8_lossy(&kopf))
}

/// Unsinniges zählt nicht: Gefragt wird nur, wenn es mindestens so viele sind, wie die kleine Seite nennt
fn anzahl_im_kopf(html: &str) -> Seite<usize> {
    let zahl = || html.split_once("name=\"music:song_count\"")?.1.split_once('>')?.0.split_once("content=\"")?.1.split_once('"')?.0.parse().ok();
    zahl().filter(|n| (SEITE_HOECHSTENS..=ANZAHL_HOECHSTENS).contains(n)).ok_or(Fehlt::ZuLang)
}

/// Wo das Lied, das in `alt` an Stelle `n` steht, in `neu` steht (gleiche Namen: das wievielte es ist)
pub fn umrechnen(alt: &[String], n: usize, neu: &[String]) -> Option<usize> {
    let name = alt.get(n)?;
    let davor = alt[..n].iter().filter(|t| *t == name).count();
    neu.iter().enumerate().filter(|(_, t)| *t == name).nth(davor).map(|(i, _)| i)
}

pub fn playlist_vergessen(cache_dir: &Path, id: &str) {
    let _ = std::fs::remove_file(datei(cache_dir, &format!("playlist-{id}")));
}

/// Eine Playlist aus den Seiten der Schnittstelle: `items` mit allen Einträgen in ihrer Reihenfolge
pub fn lieder(eintraege: &[Value]) -> Vec<Lied> {
    eintraege
        .iter()
        .enumerate()
        .filter(|(_, e)| e["is_local"].as_bool() != Some(true) && e["item"].is_object() && e["item"]["is_playable"].as_bool() != Some(false))
        .map(|(n, e)| Lied { name: e["item"]["name"].as_str().unwrap_or_default().trim().chars().take(200).collect(), kennung: String::new(), platz: n as u32 })
        .collect()
}

/// Eine lange eigene Playlist, von der noch Seiten fehlen
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Teil {
    pub stand: String,
    /// Die Einträge, wie Spotify sie nennt (nur Name und ob er spielbar ist)
    pub eintraege: Vec<Value>,
}

pub fn teil_gemerkt(cache_dir: &Path, id: &str) -> Option<Teil> {
    serde_json::from_slice(&std::fs::read(datei(cache_dir, &format!("teil-{id}"))).ok()?).ok()
}

pub fn teil_merken(cache_dir: &Path, id: &str, teil: Option<&Teil>) {
    match teil {
        Some(t) => schreiben(&datei(cache_dir, &format!("teil-{id}")), t),
        None => {
            let _ = std::fs::remove_file(datei(cache_dir, &format!("teil-{id}")));
        }
    }
}

/// Titel einer fremden Playlist: Die Schnittstelle verrät sie nur dem Besitzer, die öffentliche Seite jedem. Nennt die
/// Seite nicht alle, merkt sich die Box nur, wie viele es sind ([`playlist_anzahl`])
pub async fn fremde_playlist(http: &reqwest::Client, cache_dir: &Path, id: &str) -> Option<Playlist> {
    #[cfg(test)]
    if !tests::fremde() {
        return None;
    }
    #[cfg(not(test))]
    if crate::spotify_api::simulated() {
        return None;
    }
    // (steht sie schon auf der Karte, wartet niemand darauf)
    let warten = if lange_playlist(cache_dir, id).is_some() { WARTEN } else { WARTEN_SEITE };
    playlist_seite(http, cache_dir, id, warten).await.ok()
}

async fn playlist_seite(http: &reqwest::Client, cache_dir: &Path, id: &str, warten: Duration) -> Seite<Playlist> {
    let namen = match oeffentlich(http, "playlist", id, warten).await {
        Err(Fehlt::NurAnfang(namen)) => {
            let jetzt = crate::state::now_secs();
            let mut l = lange_playlist(cache_dir, id).unwrap_or_default();
            // (bei jedem Start: Dass weiter hinten etwas dazukam oder wegfiel, verrät nur die Anzahl)
            let anzahl = anzahl_holen(http, id, warten).await;
            // (inzwischen kann Soloist etwas genannt haben)
            l = lange_playlist(cache_dir, id).unwrap_or(l);
            l.seite_nennt = Some(namen.iter().any(|p| !p.kennung.is_empty()));
            let mut liste = l.liste();
            let versatz = einpflegen(&mut liste, &namen);
            if let Ok(n) = anzahl {
                // (andere Zahl als erwartet: Geändert hat sich etwas hinter dem, was die Seite nennt. Wo, weiß niemand)
                if l.anzahl > 0 && versatz.is_some_and(|d| l.anzahl.checked_add_signed(-d) != Some(n)) {
                    liste.truncate(namen.len());
                }
                (l.anzahl, l.geprueft) = (n, jetzt);
                liste.truncate(n.max(namen.len()));
            }
            l.setzen(liste);
            lange_merken(cache_dir, id, &l);
            return Err(anzahl.err().unwrap_or(Fehlt::ZuLang));
        }
        namen => namen?,
    };
    let lieder = namen.into_iter().enumerate().map(|(n, p)| Lied { name: p.name, kennung: p.kennung, platz: n as u32 }).collect();
    Ok(Playlist { lieder, geprueft: crate::state::now_secs(), ..Playlist::default() })
}

/// „Sortiert, aber Soloist spielt noch in der alten Reihenfolge“: Der laufende Titel spielt ungestört zu Ende, erst
/// danach beginnt die neue Reihenfolge
#[derive(Debug, Clone, PartialEq)]
pub struct Sortiert {
    /// Wo der laufende Titel in der neuen Reihenfolge steht
    pub stelle: usize,
    /// Sein Name: Wechselt er, ist der Titel zu Ende
    pub titel: String,
}

impl Sortiert {
    /// Ein Titel ist von `von` nach `nach` gewandert: Wo steht der laufende jetzt?
    pub fn mitgehen(&mut self, von: usize, nach: usize) {
        self.stelle = if self.stelle == von {
            nach
        } else if von < self.stelle && nach >= self.stelle {
            self.stelle - 1
        } else if von > self.stelle && nach <= self.stelle {
            self.stelle + 1
        } else {
            self.stelle
        };
    }
}

/// Woher die Namen kommen (für die Diagnose: nur ja oder nein und eine Anzahl)
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Quellen {
    pub soloist: Option<bool>,
    pub seite: Option<bool>,
    pub widersprueche: u32,
}

/// Titel des laufenden Albums
#[derive(Debug, Default)]
pub struct Titel {
    /// Die Playlist dazu (None: ein Album, oder noch unbekannt)
    pub playlist: Option<Playlist>,
    /// Gerade angetippt: Mit diesem Titel soll es beginnen (Nummer, seit wann)
    pub anfang: Option<(usize, std::time::Instant)>,
    /// Umsortiert, während sie läuft
    pub sortiert: Option<Sortiert>,
    /// Die ganze Liste war nicht zu bekommen: Titel zeigen, aber keine Gesamtzahl (es ständen die ersten 4 da)
    pub unklar: bool,
    /// So viele Titel hat die Playlist, auch wenn niemand sie alle nennt
    pub gesamt: Option<usize>,
    /// Weitere Versuche im Hintergrund; enden mit dem Abspielen
    pub nachholen: Option<Nachholen>,
    pub uri: String,
    /// `alle` kommt von Soloist, weil Spotifys Liste nicht zu dem passt, was läuft. Some(true): Es sind sicher alle
    pub soloist: Option<bool>,
    /// Die Antwort steht noch aus: so lange keine Gesamtzahl zeigen (sie wäre zu klein)
    pub laedt: bool,
    pub alle: Vec<String>,
    /// Fremde Playlist, die niemand ganz nennt: alle Namen, die bisher bekannt wurden (Karte, öffentliche Seite, Soloist)
    pub namen: Vec<String>,
    /// So steht es auf der Karte
    pub auf_karte: Vec<Platz>,
    /// Kennungen zu `namen`
    pub kennungen: Vec<String>,
    /// Für die Diagnose: Nennen Soloist und die öffentliche Seite Kennungen, und wie viele Plätze widersprachen sich?
    pub quellen: Quellen,
    /// In diesem Abspielen war einmal „Zufall“ an: Dann gilt die Reihenfolge von Soloist
    pub gemischt: bool,
}

impl Titel {
    /// Eine lange fremde Playlist: Anzahl und Namen von der Karte, dazu, was in diesem Abspielen schon jemand genannt hat.
    /// Ergebnis: Es ist noch frisch, niemand muss nachsehen
    pub fn lange_holen(&mut self, cache_dir: &Path, id: &str) -> bool {
        let Some(l) = lange_playlist(cache_dir, id) else {
            self.gesamt = None;
            return false;
        };
        self.gesamt = Some(l.anzahl).filter(|n| *n > 0);
        self.auf_karte = l.liste();
        self.quellen.seite = l.seite_nennt.or(self.quellen.seite);
        let frisch = l.frisch(crate::state::now_secs());
        (self.namen, self.kennungen) = (l.namen, l.kennungen);
        frisch
    }

    /// Was Soloist nennt, füllt seine Plätze ([`einpflegen`])
    pub fn namen_merken(&mut self, da: &[Platz]) {
        if !da.is_empty() && self.lernt() {
            let mut liste = self.liste();
            self.quellen.soloist = Some(da.iter().any(|p| !p.kennung.is_empty()));
            self.quellen.widersprueche += liste.iter().zip(da).filter(|(a, n)| !a.name.is_empty() && !n.name.is_empty() && !a.gleich(n)).count() as u32;
            let versatz = einpflegen(&mut liste, da);
            (self.namen, self.kennungen) = Platz::trennen(liste);
            // (vorn kam ein Lied dazu oder weg: Dann sind es auch so viele mehr oder weniger, bis die Seite es genau sagt)
            if let (Some(d), Some(n)) = (versatz, self.gesamt) {
                self.gesamt = n.checked_add_signed(-d);
            }
        }
    }

    fn liste(&self) -> Vec<Platz> {
        Platz::liste(&self.namen, &self.kennungen)
    }

    /// Eine Playlist in ihrer Reihenfolge, deren ganze Liste niemand kennt
    fn lernt(&self) -> bool {
        !self.gemischt && self.alle.is_empty() && playlist_id(&self.uri).is_some()
    }

    /// Gelernte Namen auf die Karte, wenn neue dazukamen
    pub fn namen_sichern(&mut self, cache_dir: &Path) {
        if !self.lernt() || self.gesamt.is_none() || self.namen.len() <= ANFANGS_BEKANNT {
            return;
        }
        let liste = self.liste();
        let Some(id) = playlist_id(&self.uri).filter(|_| liste != self.auf_karte) else { return };
        let mut l = lange_playlist(cache_dir, id).unwrap_or_default();
        l.anzahl = self.gesamt.unwrap_or(l.anzahl);
        l.setzen(liste.clone());
        lange_merken(cache_dir, id, &l);
        self.auf_karte = liste;
    }
}

/// Eine Aufgabe im Hintergrund, die endet, sobald sie niemand mehr braucht
#[derive(Debug)]
pub struct Nachholen(pub tokio::task::AbortHandle);

impl Drop for Nachholen {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Es noch einmal versuchen, mit wachsendem Abstand und einer Obergrenze
async fn erneut<T, F: Future<Output = Seite<T>>>(mut versuch: impl FnMut() -> F) -> Option<T> {
    for n in 0..VERSUCHE {
        tokio::time::sleep(Duration::from_secs(PAUSEN[n.min(PAUSEN.len() - 1)])).await;
        match versuch().await {
            Ok(da) => {
                log::info!("Titelliste beim {}. Versuch bekommen", n + 2);
                return Some(da);
            }
            Err(Fehlt::ZuLang | Fehlt::NurAnfang(_)) => return None,
            Err(Fehlt::Nochmal) => {}
        }
    }
    None
}

/// Titel des laufenden Albums nachholen: nur von der öffentlichen Seite, damit keine Anfragen dazukommen, die Spotify
/// bremst
pub async fn album_nachholen(http: &reqwest::Client, cache_dir: &Path, id: &str) -> Option<Vec<String>> {
    let titel = Platz::trennen(erneut(|| oeffentlich(http, "album", id, WARTEN_NEBENBEI)).await?).0;
    merken(cache_dir, id, &titel);
    Some(titel)
}

/// Dasselbe für eine Playlist. Gemerkt wird sie nicht: Ob sie dem Konto der Box gehört, sagt die Seite nicht
pub async fn playlist_nachholen(http: &reqwest::Client, cache_dir: &Path, id: &str) -> Option<Playlist> {
    erneut(|| playlist_seite(http, cache_dir, id, WARTEN_NEBENBEI)).await
}

/// Nummer des Albums, wenn die Adresse eins ist
pub fn album_id(uri: &str) -> Option<&str> {
    uri.strip_prefix("spotify:album:").filter(|id| crate::spotify_sync::valid_spotify_id(id))
}

fn datei(cache_dir: &Path, id: &str) -> PathBuf {
    cache_dir.join("titel").join(format!("{id}.json"))
}

/// Die gemerkten Titel, ohne Spotify zu fragen
pub fn gemerkt(cache_dir: &Path, id: &str) -> Option<Vec<String>> {
    let g: Gemerkt = serde_json::from_slice(&std::fs::read(datei(cache_dir, id)).ok()?).ok()?;
    (!g.titel.is_empty()).then_some(g.titel)
}

/// Namen aus einer Seite. Titel, die es hier nicht gibt, überspringt auch Soloist.
fn namen(seite: &Value) -> Vec<String> {
    let items = seite["items"].as_array().map(Vec::as_slice).unwrap_or_default();
    items.iter().filter(|t| t["is_playable"].as_bool() != Some(false)).map(|t| t["name"].as_str().unwrap_or_default().trim().chars().take(200).collect()).collect()
}

/// Warum die öffentliche Seite keine Titel hergab
#[derive(Debug, Clone, PartialEq)]
enum Fehlt {
    /// Vielleicht klappt es später
    Nochmal,
    /// Mehr Titel, als die Seite nennt: Es noch einmal zu versuchen bringt nichts
    ZuLang,
    /// Dasselbe, und das sind die ersten (ein Titel ohne Namen: leer)
    NurAnfang(Vec<Platz>),
}

type Seite<T> = Result<T, Fehlt>;

/// Die Titel aus der öffentlichen Seite, wenn sie vollständig sind
fn aus_seite(html: &str) -> Seite<Vec<Platz>> {
    let liste = titel_der_seite(html).ok_or(Fehlt::Nochmal)?;
    let titel: Vec<Platz> = liste
        .iter()
        .filter(|t| t["isPlayable"].as_bool() != Some(false))
        .map(|t| Platz { name: t["title"].as_str().unwrap_or_default().trim().chars().take(200).collect(), kennung: kennung(t) })
        .collect();
    if liste.len() >= SEITE_HOECHSTENS {
        return Err(Fehlt::NurAnfang(titel));
    }
    if titel.is_empty() || titel.iter().any(|t| t.name.is_empty()) { Err(Fehlt::Nochmal) } else { Ok(titel) }
}

fn titel_der_seite(html: &str) -> Option<Vec<Value>> {
    let (_, rest) = html.split_once("id=\"__NEXT_DATA__\"")?;
    let json = rest.split_once('>')?.1.split_once("</script>")?.0;
    let mut v: Value = serde_json::from_str(json).ok()?;
    match v.pointer_mut("/props/pageProps/state/data/entity/trackList")?.take() {
        Value::Array(liste) => Some(liste),
        _ => None,
    }
}

/// Titel eines Albums von der öffentlichen Seite (ohne Zugang, zählt nicht zu den Anfragen, die Spotify bremst)
async fn oeffentlich(http: &reqwest::Client, art: &str, id: &str, warten: Duration) -> Seite<Vec<Platz>> {
    #[cfg(test)]
    if let Some(antwort) = tests::seite() {
        return antwort;
    }
    let seite = async {
        let antwort = http.get(format!("https://open.spotify.com/embed/{art}/{id}")).send().await.ok()?.error_for_status().ok()?;
        crate::episodes::read_limited(antwort, 4 * 1024 * 1024).await.ok()
    };
    let bytes = tokio::time::timeout(warten, seite).await.ok().flatten().ok_or(Fehlt::Nochmal)?;
    aus_seite(&String::from_utf8_lossy(&bytes))
}

/// Alle Titel holen und merken
pub async fn holen(http: &reqwest::Client, keys: Option<&Keys>, cache_dir: &Path, id: &str) -> Result<Vec<String>, ApiError> {
    // (am PC wird nur so getan: nichts ins Internet)
    let titel = match if crate::spotify_api::simulated() || cfg!(test) { None } else { oeffentlich(http, "album", id, WARTEN_SEITE).await.ok().map(|t| Platz::trennen(t).0) } {
        Some(titel) => titel,
        None => mit_zugang(http, keys.ok_or(ApiError::Offline)?, id).await?,
    };
    merken(cache_dir, id, &titel);
    Ok(titel)
}

/// Nebenbei die Titel aller Alben der Bibliothek holen: Dann stimmt die Anzahl schon beim ersten Antippen
pub async fn vorrat(http: &reqwest::Client, cache_dir: &Path, ids: Vec<String>) {
    let mut offen = ids;
    for runde in 0..=VORRAT_RUNDEN {
        if runde > 0 {
            tokio::time::sleep(VORRAT_PAUSE).await;
        }
        let mut fehlt = Vec::new();
        for id in offen {
            if gemerkt(cache_dir, &id).is_some() {
                continue;
            }
            match oeffentlich(http, "album", &id, WARTEN_NEBENBEI).await {
                Ok(titel) => merken(cache_dir, &id, &Platz::trennen(titel).0),
                Err(Fehlt::Nochmal) => fehlt.push(id),
                Err(Fehlt::ZuLang | Fehlt::NurAnfang(_)) => {}
            }
            // (langsam: Es eilt nicht, und die Box hat anderes zu tun)
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        if fehlt.is_empty() {
            return;
        }
        offen = fehlt;
    }
}

fn merken(cache_dir: &Path, id: &str, titel: &[String]) {
    if titel.is_empty() {
        return;
    }
    schreiben(&datei(cache_dir, id), &Gemerkt { titel: titel.to_vec() });
}

fn schreiben(datei: &Path, was: &impl Serialize) {
    let Ok(json) = serde_json::to_vec(was) else { return };
    if let Some(ordner) = datei.parent() {
        let _ = std::fs::create_dir_all(ordner);
    }
    if let Err(e) = crate::state::write_atomic(datei, &json) {
        log::warn!("Titelliste nicht gemerkt: {e}");
    }
}

/// Mit den Zugangsdaten der Eltern (bis 50 Titel: eine Anfrage)
async fn mit_zugang(http: &reqwest::Client, keys: &Keys, id: &str) -> Result<Vec<String>, ApiError> {
    let alles = async {
        let mut seite = spotify_search::catalog(http, keys, &format!("/albums/{id}?market=DE")).await?["tracks"].take();
        let mut titel = namen(&seite);
        for _ in 1..MAX_SEITEN {
            let Some(next) = seite["next"].as_str().map(str::to_string) else { break };
            seite = spotify_search::catalog(http, keys, &next).await?;
            titel.extend(namen(&seite));
        }
        Ok(titel)
    };
    tokio::time::timeout(WARTEN, alles).await.map_err(|_| ApiError::Offline)?
}

/// `liste`, und wo sie noch keinen Namen hat, der aus `alle`
pub fn ergaenzt(liste: &[String], alle: &[String]) -> Vec<String> {
    liste.iter().enumerate().map(|(n, t)| if t.is_empty() { alle.get(n).cloned().unwrap_or_default() } else { t.clone() }).collect()
}

/// Was die Titelliste zeigt: `gemeldet` von Soloist (anfangs unvollständig), `alle` vom Album
pub fn zeigen(gemeldet: &[String], alle: &[String], gemischt: bool) -> Vec<String> {
    let ganz = gemeldet.len() >= alle.len() && (alle.is_empty() || gemeldet.len() > alle.len() || !gemeldet.iter().any(String::is_empty));
    if ganz {
        return if gemischt { gemeldet.to_vec() } else { ergaenzt(gemeldet, alle) };
    }
    if !gemischt {
        return alle.to_vec();
    }
    // Zufall: die bekannte Reihenfolge, dahinter die Titel, die noch nicht dran sind
    let mut rest = alle.to_vec();
    for t in gemeldet {
        if let Some(i) = rest.iter().position(|r| r == t) {
            rest.remove(i);
        }
    }
    let platz = alle.len().saturating_sub(gemeldet.len());
    gemeldet.iter().cloned().chain(rest.into_iter().take(platz)).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::RefCell;

    type Antwort = Option<Vec<String>>;

    thread_local! {
        /// Erfundene Antworten der öffentlichen Seite, der Reihe nach (leer: keine), und wie oft gefragt wurde
        static SEITEN: RefCell<Option<(Vec<Antwort>, usize)>> = const { RefCell::new(None) };
    }

    pub fn seiten(antworten: Vec<Antwort>) {
        SEITEN.set(Some((antworten, 0)));
    }

    thread_local! {
        /// Erfundener Kopf der großen Seite (Some(None): keine Antwort), und ob es fremde Playlists geben soll
        static KOPF: RefCell<Option<(Option<String>, usize)>> = const { RefCell::new(None) };
    }

    /// Eine fremde Playlist mit so vielen Titeln: kleine und große Seite
    pub fn fremd(titel: usize, anzahl: Option<&str>) {
        seiten((0..4).map(|_| Some((1..=titel.min(SEITE_HOECHSTENS)).map(|n| format!("Lied {n}")).collect())).collect());
        KOPF.set(Some((anzahl.map(|n| format!(r#"<head><meta property="og:type"/><meta name="music:song_count" content="{n}"/></head>"#)), 0)));
    }

    /// Eine fremde Playlist mit genau diesen Titeln; so nennen sie die kleine und die große Seite
    pub fn fremd_mit(titel: &[String]) {
        seiten((0..4).map(|_| Some(titel.iter().take(SEITE_HOECHSTENS).cloned().collect())).collect());
        KOPF.set(Some((Some(format!(r#"<head><meta name="music:song_count" content="{}"/></head>"#, titel.len())), 0)));
    }

    /// Nur Namen, wie bisher
    fn einpflegen(liste: &mut Vec<String>, neu: &[String]) -> Option<isize> {
        let mut l = Platz::liste(liste, &[]);
        let versatz = super::einpflegen(&mut l, &Platz::liste(neu, &[]));
        *liste = Platz::trennen(l).0;
        versatz
    }

    fn lieder_bis(n: usize) -> Vec<String> {
        (1..=n).map(|n| format!("Lied {n}")).collect()
    }

    /// Jede Änderung, auf jede bekannte Länge: Nie steht danach ein falscher Name da, und was sicher ist, bleibt
    #[test]
    fn nach_jeder_aenderung_steht_kein_falscher_name_da() {
        type Aendern = fn(&mut Vec<String>, usize);
        let aendern: [(&str, Aendern); 5] = [
            ("dazu", |l, n| l.insert(n, "Neu".into())),
            ("zwei dazu", |l, n| l.splice(n..n, ["Neu".to_string(), "Neuer".to_string()]).for_each(drop)),
            ("weg", |l, n| drop(l.remove(n))),
            ("ausgetauscht", |l, n| l[n] = "Neu".into()),
            ("nach vorn", |l, n| {
                let t = l.remove(n);
                l.insert(0, t);
            }),
        ];
        for nennt in [4, 10, 81] {
            for (was, aendern) in &aendern {
                for n in 0..nennt {
                    let mut dort = lieder_bis(143);
                    aendern(&mut dort, n);
                    let mut liste = lieder_bis(143);
                    let versatz = einpflegen(&mut liste, &dort[..nennt]);
                    for (i, t) in liste.iter().enumerate() {
                        assert!(t.is_empty() || dort.get(i) == Some(t), "{was} an {n}, genannt {nennt}: Platz {i} heißt {t}, nicht {:?}", dort.get(i));
                    }
                    if n + 4 < nennt {
                        assert!(versatz.is_some() && liste == dort, "{was} an {n}, genannt {nennt}: der Rest ist bekannt");
                    }
                }
            }
        }
    }

    #[test]
    fn umsortiert_oder_ausgetauscht_ist_der_rest_unbekannt() {
        let mut anders = lieder_bis(143);
        anders.reverse();
        let neu: Vec<String> = (1..=81).map(|n| format!("Neues {n}")).collect();
        for dort in [&anders[..81], &neu] {
            let mut liste = lieder_bis(143);
            assert_eq!(einpflegen(&mut liste, dort), None);
            assert_eq!(liste, dort);
        }
    }

    #[test]
    fn gleiche_kennung_ist_dasselbe_lied() {
        let platz = |name: &str, kennung: &str| Platz { name: name.into(), kennung: kennung.into() };
        // (die Seite nennt andere Namen als Soloist: Mit der Kennung passt alles, ohne wären es lauter Widersprüche)
        let seite: Vec<Platz> = (1..=143).map(|n| platz(&format!("Song {n}"), &format!("K{n}"))).collect();
        let soloist: Vec<Platz> = (1..=81).map(|n| platz(&format!("Lied {n}"), &format!("K{n}"))).collect();
        let mut liste = seite.clone();
        assert_eq!(super::einpflegen(&mut liste, &soloist), Some(0));
        assert_eq!((liste.len(), &liste[80], &liste[81]), (143, &soloist[80], &seite[81]));
        // Eins vorn weg: Der Rest rückt mit, samt Kennung
        let mut liste = seite.clone();
        assert_eq!(super::einpflegen(&mut liste, &soloist[1..]), Some(1));
        assert_eq!((liste.len(), &liste[80]), (142, &seite[81]));
        // Eine Quelle ohne Kennung nimmt der anderen nichts weg
        let mut liste = soloist.clone();
        super::einpflegen(&mut liste, &[platz("Lied 1", ""), platz("Lied 2", "")]);
        assert_eq!(liste, soloist);
        // Andere Kennung, gleicher Name: für ein anderes Land dasselbe Lied
        assert!(platz("Mond", "A").gleich(&platz("Mond", "B")) && !platz("Mond", "").gleich(&platz("Sonne", "")));
        for (v, k) in [(serde_json::json!({ "uri": "spotify:track:abc123" }), "abc123"), (serde_json::json!({ "uri": "spotify:episode:abc" }), ""), (serde_json::json!({}), "")] {
            assert_eq!(kennung(&v), k);
        }
    }

    #[test]
    fn gleiche_namen_und_leere() {
        // (lauter gleiche: Wohin der Rest gerückt ist, verrät niemand)
        let mut liste = [lieder_bis(1), vec!["Pause".to_string(); 20], lieder_bis(3)].concat();
        let dort = vec!["Pause".to_string(); 10];
        assert_eq!(einpflegen(&mut liste, &dort), None);
        assert_eq!(liste, dort);
        // (doppelt, aber mit anderen dazwischen: eindeutig)
        let mut liste = [lieder_bis(20), lieder_bis(20)].concat();
        let dort = liste[1..].to_vec();
        assert_eq!(einpflegen(&mut liste, &dort[..30]), Some(1));
        assert_eq!(liste, dort);
        // (ein Platz ohne Namen behält den bekannten)
        let mut liste = lieder_bis(20);
        assert_eq!(einpflegen(&mut liste, &["Lied 1".into(), String::new(), "Lied 3".into()]), Some(0));
        assert_eq!(liste, lieder_bis(20));
    }

    #[test]
    fn schreibweisen() {
        for (a, b) in [("Lied 2", "Lied 2 "), ("Das  Lied", "das lied"), ("Mond", "Mond (Remastered)"), ("Mond", "Mond - Radio Edit")] {
            assert!(gleicher_name(a, b) && gleicher_name(b, a), "{a} {b}");
        }
        for (a, b) in [("Lied 1", "Lied 12"), ("Mond", "Mondschein"), ("Mond", "Mond und Sterne"), ("", "Mond")] {
            assert!(!gleicher_name(a, b), "{a} {b}");
        }
    }

    pub(super) fn fremde() -> bool {
        KOPF.with_borrow(Option::is_some)
    }

    /// So oft wurde die große Seite gelesen
    pub fn kopf_gefragt() -> usize {
        KOPF.with_borrow(|k| k.as_ref().map_or(0, |k| k.1))
    }

    pub(super) fn kopf() -> Option<Option<String>> {
        KOPF.with_borrow_mut(|k| k.as_mut().map(|(html, n)| {
            *n += 1;
            html.clone()
        }))
    }

    #[test]
    fn anzahl_aus_dem_kopf_der_seite() {
        let kopf = |c: &str| format!(r#"<html><head><meta name="music:song_count" content="{c}"/><meta name="music:song" content="x"/>"#);
        assert_eq!(anzahl_im_kopf(&kopf("143")), Ok(143));
        assert_eq!(anzahl_im_kopf(&kopf("100")), Ok(100));
        for unsinn in ["99", "0", "-5", "", "viele", "99999999"] {
            assert_eq!(anzahl_im_kopf(&kopf(unsinn)), Err(Fehlt::ZuLang), "{unsinn}");
        }
        assert_eq!(anzahl_im_kopf("<html><head></head>"), Err(Fehlt::ZuLang));
        assert_eq!(anzahl_im_kopf(r#"<meta name="music:song_count" content="14"#), Err(Fehlt::ZuLang), "abgeschnitten");
    }

    pub fn gefragt() -> usize {
        SEITEN.with_borrow(|s| s.as_ref().map_or(0, |s| s.1))
    }

    /// „Name|Kennung“ oder nur der Name
    pub fn mit_kennung(t: &str) -> Platz {
        let (name, kennung) = t.split_once('|').unwrap_or((t, ""));
        Platz { name: name.into(), kennung: kennung.into() }
    }

    /// (eine erfundene Liste mit 100 Titeln steht wie bei Spotify für „vielleicht noch mehr“)
    pub(super) fn seite() -> Option<Seite<Vec<Platz>>> {
        SEITEN.with_borrow_mut(|s| {
            let (antworten, n) = s.as_mut()?;
            *n += 1;
            let antwort = if antworten.is_empty() { None } else { antworten.remove(0) };
            Some(antwort.ok_or(Fehlt::Nochmal).map(|t| t.iter().map(|t| mit_kennung(t)).collect::<Vec<_>>()).and_then(|t| if t.len() >= SEITE_HOECHSTENS { Err(Fehlt::NurAnfang(t)) } else { Ok(t) }))
        })
    }

    #[tokio::test(start_paused = true)]
    async fn nachholen_hoert_irgendwann_auf() {
        let (http, dir) = (reqwest::Client::new(), std::env::temp_dir().join(format!("zepobox-nachholen-{}", std::process::id())));
        seiten(vec![]);
        let start = tokio::time::Instant::now();
        assert_eq!(album_nachholen(&http, &dir, "Nie").await, None);
        assert_eq!(gefragt(), VERSUCHE);
        assert!(start.elapsed() > Duration::from_secs(30 * 60) && start.elapsed() < Duration::from_secs(3600));
        seiten(vec![None, Some(liste(0..24))]);
        assert_eq!(album_nachholen(&http, &dir, "Spaeter").await.unwrap().len(), 24);
        assert_eq!((gefragt(), gemerkt(&dir, "Spaeter").unwrap().len()), (2, 24));
    }

    /// Ein Album war beim ersten Mal nicht zu bekommen: später noch einmal, nicht erst nach dem nächsten Einschalten
    #[tokio::test(start_paused = true)]
    async fn vorrat_versucht_es_spaeter_noch_einmal() {
        let (http, dir) = (reqwest::Client::new(), std::env::temp_dir().join(format!("zepobox-vorrat-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&dir);
        seiten(vec![None, Some(liste(0..3)), Some(liste(0..24))]);
        vorrat(&http, &dir, vec!["A".into(), "B".into()]).await;
        assert_eq!((gemerkt(&dir, "B").unwrap().len(), gemerkt(&dir, "A").unwrap().len(), gefragt()), (3, 24, 3));
        seiten(vec![]);
        vorrat(&http, &dir, vec!["C".into()]).await;
        assert_eq!(gefragt(), 1 + VORRAT_RUNDEN);
        // zu lang für die Seite: nicht vergeblich weiterfragen
        seiten(vec![Some(liste(0..100))]);
        vorrat(&http, &dir, vec!["D".into()]).await;
        assert_eq!(gefragt(), 1);
        seiten(vec![Some(liste(0..100))]);
        assert_eq!((album_nachholen(&http, &dir, "D").await, gefragt()), (None, 1));
    }

    fn liste(n: std::ops::Range<usize>) -> Vec<String> {
        n.map(|n| format!("Titel {n}")).collect()
    }

    #[test]
    fn titelliste_zeigt_gleich_alle() {
        let alle = liste(0..12);
        assert_eq!(zeigen(&[], &alle, false), alle);
        assert_eq!(zeigen(&liste(0..4), &alle, false), alle, "Soloist kennt erst 4");
        assert_eq!(zeigen(&liste(0..12), &alle, false), alle);
        assert_eq!(zeigen(&liste(0..4), &[], false), liste(0..4), "ohne Zugang gilt Soloist");
        let mut luecke = alle.clone();
        luecke[0].clear();
        assert_eq!(zeigen(&luecke, &alle, false), alle, "leerer Name");
        // Zufall: erst die gemischten, dann der Rest, zusammen so viele wie das Album
        let gemischt: Vec<String> = [7, 2, 9].map(|n| format!("Titel {n}")).to_vec();
        let z = zeigen(&gemischt, &alle, true);
        assert_eq!((z.len(), &z[..3]), (12, &gemischt[..]));
        assert_eq!(z.iter().collect::<std::collections::HashSet<_>>().len(), 12);
        // (der Name des laufenden Titels fehlt noch: trotzdem nicht einer zu viel)
        assert_eq!(zeigen(&[String::new(), "Titel 2".into()], &alle, true).len(), 12);
    }

    #[test]
    fn titel_von_der_oeffentlichen_seite() {
        let seite = |titel: Value| {
            let v = serde_json::json!({"props":{"pageProps":{"state":{"data":{"entity":{"name":"Erfundenes Album","trackList":titel}}}}}});
            format!("<html><script id=\"__NEXT_DATA__\" type=\"application/json\">{v}</script></html>")
        };
        let drei = serde_json::json!([{"title":" Eins ","isPlayable":true},{"title":"Zwei","isPlayable":false},{"title":"Drei"}]);
        assert_eq!(aus_seite(&seite(drei)), Ok(vec![mit_kennung("Eins"), mit_kennung("Drei")]));
        // Anders aufgebaut, leer oder vielleicht abgeschnitten: lieber keine Angabe als eine falsche
        assert_eq!(aus_seite("<html></html>"), Err(Fehlt::Nochmal));
        assert_eq!(aus_seite(&seite(serde_json::json!([]))), Err(Fehlt::Nochmal));
        let viele: Vec<Value> = (0..100).map(|n| serde_json::json!({"title":format!("Titel {n}")})).collect();
        assert!(matches!(aus_seite(&seite(viele.into())), Err(Fehlt::NurAnfang(n)) if n.len() == 100 && n[99].name == "Titel 99"));
    }

    /// Verschoben wird die gezeigte Liste und dasselbe bei Spotify, auch wenn dort Einträge dazwischen stehen, die die
    /// Box nicht zeigt
    #[test]
    fn lied_verschieben_trifft_dieselbe_stelle_bei_spotify() {
        let eintraege = serde_json::json!([
            {"item":{"name":"A"}}, {"item":null}, {"item":{"name":"B"}}, {"is_local":true,"item":{"name":"PC"}},
            {"item":{"name":"C"}}, {"item":{"name":"weg","is_playable":false}}, {"item":{"name":"D"}}]);
        let roh = ["A", "-", "B", "PC", "C", "weg", "D"];
        let start = Playlist { lieder: lieder(eintraege.as_array().unwrap()), ..Playlist::default() };
        assert_eq!(start.namen(), ["A", "B", "C", "D"]);
        for von in 0..4 {
            for nach in 0..4 {
                let mut p = start.clone();
                let mut soll = start.namen();
                let n = soll.remove(von);
                soll.insert(nach, n);
                let Some((s, vor)) = p.verschieben(von, nach) else {
                    assert_eq!(von, nach);
                    continue;
                };
                assert_eq!(p.namen(), soll);
                let mut q = start.clone();
                q.nachziehen(s, vor);
                assert_eq!(q, p);
                // (so rechnet Spotify)
                let mut dort = roh.to_vec();
                let x = dort.remove(s as usize);
                dort.insert(if vor > s { vor - 1 } else { vor } as usize, x);
                for l in &p.lieder {
                    assert_eq!(dort[l.platz as usize], l.name, "{von} nach {nach}");
                }
            }
        }
        assert!(start.clone().verschieben(0, 4).is_none());
    }

    #[test]
    fn laufender_titel_geht_beim_sortieren_mit() {
        for stelle in 0..5 {
            for von in 0..5 {
                for nach in 0..5 {
                    let mut l: Vec<usize> = (0..5).collect();
                    let x = l.remove(von);
                    l.insert(nach, x);
                    let mut s = Sortiert { stelle, titel: String::new() };
                    s.mitgehen(von, nach);
                    assert_eq!(l[s.stelle], stelle, "{stelle}: {von} nach {nach}");
                }
            }
        }
    }

    #[test]
    fn gesperrte_titel_zaehlen_nicht() {
        let seite = serde_json::json!({"items":[{"name":"A"},{"name":"B","is_playable":false},{"name":"C","is_playable":true}]});
        assert_eq!(namen(&seite), ["A", "C"]);
    }
}
