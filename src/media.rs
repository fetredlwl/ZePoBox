//! Die Medienliste der Box (`media.json`), aufgebaut wie die `data.json` der MuPiBox:
//! jeder Eintrag gehört zu einer der drei Kategorien (Hörspiele, Musik, Sonstiges) und meist zu einem
//! Künstler. Die Startseite zeigt die Künstler, ein Tipp darauf ihre Einträge (Alben, Folgen).
//! Einträge ohne Künstler stehen selbst auf der Startseite und spielen sofort.
//!
//! Ab Stufe 2 pflegt die Eltern-Webseite diese Datei. In Stufe 1 wird sie von Hand angelegt oder aus einer
//! MuPiBox übernommen (Beispiel: `fixtures/media.json`, nur erfundene Einträge).

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Die Kategorien der MuPiBox, in ihrer Reihenfolge (Reiter der Startseite)
pub const CATEGORIES: [&str; 3] = ["audiobook", "music", "other"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaList {
    #[serde(default)]
    pub items: Vec<MediaItem>,
    /// Aus der Suche angespielt, ohne auf der Startseite zu stehen (wird nie gespeichert)
    #[serde(skip)]
    pub extra: Vec<MediaItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaItem {
    /// Eindeutig in der Liste; daran hängt auch das Weiterhören
    pub id: String,
    /// Künstler (wie `artist` der MuPiBox); leer: der Eintrag steht selbst auf der Startseite
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub artist: String,
    /// Name des Eintrags (Album, Playlist, Sender, Podcast)
    pub title: String,
    /// `audiobook`, `music` oder `other`
    pub category: String,
    /// Cover: Internet-Adresse oder Pfad auf der Box (leer: Cover der Quelle, sonst der Platzhalter)
    #[serde(default)]
    pub cover: String,
    pub source: Source,
    /// Von wem der Eintrag stammt: leer = von Hand, `spotify` = Smart-Sync oder Künstler-Abo (spotify_sync.rs)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sync: String,
    /// Vom Kind über die Suche am Display geholt (suche.rs): nur solche Einträge darf es selbst entfernen
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kid: Option<Kid>,
    /// Was die Eltern dazu eingestellt haben (Reihenfolge, Auswahl der Folgen, Zufall)
    #[serde(default, skip_serializing_if = "Options::is_default")]
    pub options: Options,
}

/// Einstellungen eines Eintrags („Inhalte verwalten“ im Fork: sorting, episodePick, shuffle, artistcover)
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Bild des Künstlers auf der Startseite (leer: Cover des ersten Eintrags)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub artist_cover: String,
    /// Folgen bzw. Alben des Künstlers: `new` neueste zuerst, `old` älteste zuerst, `az`, `za` (leer: Standard)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sorting: String,
    /// Titel in zufälliger Reihenfolge (nur Spotify)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shuffle: bool,
    /// Welche Folgen das Display zeigt: `newest:N`, `oldest:N` oder `span:A-B` (0 = die neueste); leer: alle
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pick: String,
    /// So viele der neuesten Folgen bleiben auf der Karte, zum Hören ohne Internet (Podcast, ARD; höchstens 50)
    #[serde(skip_serializing_if = "is_zero")]
    pub offline: u8,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

impl Options {
    pub fn is_default(&self) -> bool {
        *self == Options::default()
    }

    /// Auswahl gelesen: (erste, letzte) Nummer von `total` Folgen, neueste zuerst; None: unverständlich
    fn parse_pick(&self) -> Option<(char, usize, usize)> {
        let (kind, rest) = self.pick.split_once(':')?;
        let num = |s: &str| s.parse::<usize>().ok().filter(|n| *n <= 99_999);
        match kind {
            "newest" => Some(('n', num(rest)?, 0)),
            "oldest" => Some(('o', num(rest)?, 0)),
            "span" => {
                let (a, b) = rest.split_once('-')?;
                let (a, b) = (num(a)?, num(b)?);
                Some(('s', a.min(b), a.max(b)))
            }
            // (aus einer älteren MuPiBox: gezählt ab der ältesten Folge, 1 = die älteste)
            "range" => {
                let (a, b) = rest.split_once('-')?;
                let (a, b) = (num(a)?, num(b)?);
                Some(('r', a.min(b), a.max(b)))
            }
            _ => None,
        }
    }

    /// `range` gibt es nur aus einer MuPiBox
    pub fn pick_range(&self, total: usize) -> std::ops::Range<usize> {
        match self.parse_pick() {
            Some(('n', n, _)) => 0..n.min(total),
            Some(('o', n, _)) => total.saturating_sub(n)..total,
            Some(('s', a, b)) => a.min(total)..(b + 1).min(total),
            Some(('r', a, b)) => total.saturating_sub(b)..(total + 1).saturating_sub(a.max(1)),
            _ => 0..total,
        }
    }

    /// So viele der neuesten sind gemeint (ohne Auswahl: alle). None: Sie zählt vom ältesten
    pub fn pick_neueste(&self) -> Option<usize> {
        match self.parse_pick() {
            None => Some(usize::MAX),
            Some(('n', n, _)) => Some(n),
            Some(('s', 0, b)) => Some(b + 1),
            _ => None,
        }
    }

    /// Von der Eltern-App: nur, was die Box versteht
    pub fn valid(&self) -> bool {
        ["", "new", "old", "az", "za"].contains(&self.sorting.as_str()) && (self.pick.is_empty() || self.parse_pick().is_some()) && usize::from(self.offline) <= crate::offline::MAX_BEHALTEN
    }
}

/// Vom Kind geholt: wann, und woher
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kid {
    /// Sekunden seit 1970
    pub at: u64,
    /// Nummer im Vorrat oder des Wunsches
    pub pool: String,
    /// Playlist des eigenen Kontos: das Kind darf Songs hinein- und herausnehmen
    pub own: bool,
}

impl Kid {
    /// Wie es auf die Startseite kam: am Display geholt oder als Wunsch freigegeben (leer: unbekannt)
    pub fn woher(&self) -> &'static str {
        match self.pool.as_str() {
            "kids" => "display",
            p if p.starts_with("p_") => "display",
            p if p.starts_with("w_") => "wunsch",
            _ => "",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Source {
    /// Spotify-Album, -Playlist, -Titel oder -Folge (`spotify:album:…`), abgespielt von Soloist. Kacheln, die sich
    /// öffnen: Künstler (`artist`), Podcast (`show`) und ein fester Suchbegriff (`spotify:search:Wort%20Wort`)
    Spotify { uri: String },
    /// Podcast-Feed (RSS): Internet-Adresse oder, für Tests, ein Pfad
    Podcast { feed: String },
    /// Sendung in ARD Sounds (die Nummer aus der Adresse der Sendung)
    Ard { show: String },
    /// Radiosender: Adresse des Streams
    Radio { stream: String },
}

impl Source {
    /// Folgen statt eines einzelnen Eintrags (Podcast, ARD-Sendung)
    pub fn has_episodes(&self) -> bool {
        matches!(self, Source::Podcast { .. } | Source::Ard { .. })
    }

    /// Kachel eines Spotify-Künstlers: seine Nummer
    pub fn artist_id(&self) -> Option<&str> {
        match self {
            Source::Spotify { uri } => uri.strip_prefix("spotify:artist:"),
            _ => None,
        }
    }

    /// Kachel eines Spotify-Podcasts: seine Nummer
    pub fn show_id(&self) -> Option<&str> {
        match self {
            Source::Spotify { uri } => uri.strip_prefix("spotify:show:"),
            _ => None,
        }
    }

    /// Kachel mit einem festen Suchbegriff bei Spotify
    pub fn search_term(&self) -> Option<String> {
        match self {
            Source::Spotify { uri } => search_term_of(uri),
            _ => None,
        }
    }

    /// Adresse zu einem Suchbegriff (None: zu kurz oder zu lang)
    pub fn search_uri(term: &str) -> Option<String> {
        let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
        if !(2..=200).contains(&term.chars().count()) || term.chars().any(char::is_control) {
            return None;
        }
        let mut uri = String::from("spotify:search:");
        for b in term.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { uri.push(b as char) } else { uri.push_str(&format!("%{b:02X}")) }
        }
        Some(uri)
    }

    /// Woran die Box dieselbe Sache wiedererkennt (`album:<Nummer>`, `podcast:<Adresse ohne http>`, …)
    pub fn ident(&self) -> String {
        match self {
            Source::Spotify { uri } => uri.strip_prefix("spotify:").unwrap_or(uri).to_string(),
            Source::Podcast { feed } => format!("podcast:{}", without_scheme(feed)),
            Source::Ard { show } => format!("ard:{show}"),
            Source::Radio { stream } => format!("radio:{}", without_scheme(stream)),
        }
    }
}

/// Der Suchbegriff aus `spotify:search:…`, nur genau so geschrieben, wie `search_uri` ihn schreibt
fn search_term_of(uri: &str) -> Option<String> {
    let text = uri.strip_prefix("spotify:search:").filter(|t| t.len() <= 2500)?;
    let (mut out, mut bytes) = (Vec::new(), text.bytes());
    while let Some(b) = bytes.next() {
        out.push(if b == b'%' {
            let hex = |b: u8| (b as char).to_digit(16);
            (hex(bytes.next()?)? * 16 + hex(bytes.next()?)?) as u8
        } else {
            b
        });
    }
    let term = String::from_utf8(out).ok()?;
    (Source::search_uri(&term).as_deref() == Some(uri)).then_some(term)
}

/// Adresse ohne `https://`: ein Feed ist mit http und https derselbe
fn without_scheme(url: &str) -> &str {
    url.split_once("://").map_or(url, |(_, rest)| rest).trim_end_matches('/')
}

/// Ein Cover auf der Startseite: ein Künstler mit seinen Einträgen oder ein einzelner Eintrag
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artist {
    pub name: String,
    /// Nummern der Einträge, in der Reihenfolge der Liste; der erste gibt das Cover
    pub items: Vec<String>,
    /// Eintrag ohne Künstler: spielt sofort (MuPiBox: Playlist oder Sender ohne Künstler)
    pub standalone: bool,
}

impl Artist {
    /// Woran die Reihenfolge des Kindes ein Cover der Startseite wiedererkennt (start_order im Fork)
    pub fn key(&self) -> String {
        if self.standalone { format!("item:{}", self.items.first().map(String::as_str).unwrap_or_default()) } else { format!("artist:{}", self.name) }
    }
}

impl MediaList {
    pub fn load(path: &Path) -> anyhow::Result<MediaList> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                log::warn!("{} fehlt: die Box startet ohne Einträge", path.display());
                return Ok(MediaList::default());
            }
            Err(e) => return Err(anyhow::anyhow!("{}: {e}", path.display())),
        };
        let mut list: MediaList = serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
        list.clean();
        Ok(list)
    }

    /// Doppelte Nummern und Einträge mit unbekannter Kategorie fallen weg
    fn clean(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.items.retain(|item| {
            let known = CATEGORIES.contains(&item.category.as_str());
            if !known {
                log::warn!("Eintrag {:?}: Kategorie {:?} unbekannt", item.id, item.category);
            }
            known && seen.insert(item.id.clone())
        });
        for item in &mut self.items {
            item.artist = item.artist.trim().to_string();
        }
    }

    pub fn item(&self, id: &str) -> Option<&MediaItem> {
        self.items.iter().chain(&self.extra).find(|i| i.id == id)
    }

    /// Kategorien mit Einträgen (die anderen Reiter blendet die MuPiBox aus)
    pub fn categories(&self) -> Vec<&'static str> {
        CATEGORIES.iter().copied().filter(|c| self.items.iter().any(|i| i.category == *c)).collect()
    }

    /// Die Startseite einer Kategorie: Künstler und Einträge ohne Künstler, von A bis Z
    pub fn artists(&self, category: &str) -> Vec<Artist> {
        let mut out: Vec<Artist> = Vec::new();
        for item in self.items.iter().filter(|i| i.category == category) {
            if item.artist.is_empty() {
                out.push(Artist { name: item.title.clone(), items: vec![item.id.clone()], standalone: true });
            } else if let Some(a) = out.iter_mut().find(|a| !a.standalone && a.name == item.artist) {
                a.items.push(item.id.clone());
            } else {
                out.push(Artist { name: item.artist.clone(), items: vec![item.id.clone()], standalone: false });
            }
        }
        // Reihenfolge der Alben: bestimmt der erste Eintrag des Künstlers, der eine eingestellt hat
        for a in out.iter_mut().filter(|a| a.items.len() > 1) {
            let sorting = a.items.iter().filter_map(|id| self.item(id)).map(|i| i.options.sorting.as_str()).find(|s| !s.is_empty()).unwrap_or_default();
            if matches!(sorting, "az" | "za") {
                a.items.sort_by_cached_key(|id| self.item(id).map(|i| sort_key(&i.title)).unwrap_or_default());
            }
            if matches!(sorting, "za" | "new") {
                a.items.reverse();
            }
        }
        out.sort_by_cached_key(|a| sort_key(&a.name));
        out
    }
}

/// A bis Z wie ein Kind sucht: ohne Groß/klein, Umlaute bei ihrem Grundbuchstaben, „Folge 2“ vor „Folge 10“
pub fn sort_key(name: &str) -> String {
    let mut out = String::new();
    let mut digits = String::new();
    let flush = |digits: &mut String, out: &mut String| {
        if !digits.is_empty() {
            let n = digits.trim_start_matches('0');
            out.push_str(&format!("{n:0>12}"));
            digits.clear();
        }
    };
    for c in name.to_lowercase().chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        flush(&mut digits, &mut out);
        out.push(match c {
            'ä' => 'a',
            'ö' => 'o',
            'ü' => 'u',
            'ß' => 's',
            c => c,
        });
    }
    flush(&mut digits, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_artists_and_drops_unknown_categories() {
        let mut list: MediaList = serde_json::from_str(
            r#"{
              "items": [
                {"id":"1","artist":"Zebra","title":"Eins","category":"audiobook","source":{"kind":"spotify","uri":"spotify:album:x"}},
                {"id":"2","artist":"Zebra","title":"Zwei","category":"audiobook","source":{"kind":"podcast","feed":"f.xml"}},
                {"id":"3","artist":"Äffchen","title":"Drei","category":"audiobook","source":{"kind":"ard","show":"123"}},
                {"id":"4","title":"Vier","category":"other","source":{"kind":"radio","stream":"http://x"}},
                {"id":"5","title":"Fünf","category":"gibtsnicht","source":{"kind":"radio","stream":"http://x"}},
                {"id":"1","title":"Doppelt","category":"music","source":{"kind":"radio","stream":"http://x"}}
              ]
            }"#,
        )
        .unwrap();
        list.clean();
        assert_eq!(list.items.len(), 4);
        assert_eq!(list.categories(), vec!["audiobook", "other"]);
        let artists = list.artists("audiobook");
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[0].name, "Äffchen");
        assert_eq!(artists[1].items, vec!["1", "2"]);
        assert!(list.artists("other")[0].standalone);
    }

    #[test]
    fn search_tile() {
        let uri = Source::search_uri("  Bär & Co:  artist:\"X\" ").unwrap();
        assert_eq!(uri, "spotify:search:B%C3%A4r%20%26%20Co%3A%20artist%3A%22X%22");
        assert_eq!(Source::Spotify { uri }.search_term().as_deref(), Some("Bär & Co: artist:\"X\""));
        for bad in ["spotify:search:", "spotify:search:a", "spotify:search:a b", "spotify:search:%zz", "spotify:search:ab%2", "spotify:search:%ff%ff", "spotify:album:ab"] {
            assert_eq!(Source::Spotify { uri: bad.into() }.search_term(), None, "{bad}");
        }
        assert!(Source::search_uri("a").is_none() && Source::search_uri(&"x".repeat(201)).is_none());
        assert_eq!(Source::Spotify { uri: "spotify:show:S1".into() }.show_id(), Some("S1"));
    }

    #[test]
    fn order_and_choice_of_the_parents() {
        let mut names = vec!["Folge 10", "folge 2", "Äpfel", "Folge 1"];
        names.sort_by_cached_key(|n| sort_key(n));
        assert_eq!(names, ["Äpfel", "Folge 1", "folge 2", "Folge 10"]);

        let pick = |p: &str| Options { pick: p.into(), ..Options::default() };
        assert_eq!(pick("").pick_range(5), 0..5);
        assert_eq!(pick("newest:2").pick_range(5), 0..2);
        assert_eq!(pick("newest:9").pick_range(5), 0..5);
        assert_eq!(pick("oldest:2").pick_range(5), 3..5);
        assert_eq!(pick("span:3-1").pick_range(5), 1..4);
        assert_eq!(pick("span:7-9").pick_range(5), 5..5);
        assert!(!pick("alles").valid() && !pick("span:1").valid() && pick("oldest:3").valid());
        assert!(!Options { sorting: "quer".into(), ..Options::default() }.valid());

        let entry = |id: &str, title: &str, sorting: &str| {
            format!(r#"{{"id":"{id}","artist":"A","title":"{title}","category":"music","options":{{"sorting":"{sorting}"}},"source":{{"kind":"spotify","uri":"spotify:album:{id}"}}}}"#)
        };
        let list = |s: &str| -> Vec<String> {
            let text = format!(r#"{{"items":[{},{},{}]}}"#, entry("1", "Folge 2", s), entry("2", "Folge 10", ""), entry("3", "Folge 1", ""));
            serde_json::from_str::<MediaList>(&text).unwrap().artists("music")[0].items.clone()
        };
        assert_eq!(list(""), ["1", "2", "3"]);
        assert_eq!(list("az"), ["3", "1", "2"]);
        assert_eq!(list("za"), ["2", "1", "3"]);
        assert_eq!(list("new"), ["3", "2", "1"]);
    }
}
