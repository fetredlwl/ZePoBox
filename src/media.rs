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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Source {
    /// Spotify-Album, -Playlist, -Titel oder -Folge (`spotify:album:…`), abgespielt von Soloist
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
        out.sort_by_cached_key(|a| sort_key(&a.name));
        out
    }
}

/// A bis Z wie ein Kind sucht: ohne Groß/klein, Umlaute bei ihrem Grundbuchstaben
pub fn sort_key(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| match c {
            'ä' => 'a',
            'ö' => 'o',
            'ü' => 'u',
            'ß' => 's',
            c => c,
        })
        .collect()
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
}
