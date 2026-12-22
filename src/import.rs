//! Übernahme der Kacheln aus einer MuPiBox: `zepobox --import-mupibox data.json [media.json]`.
//!
//! Läuft auf der Box oder am PC des Nutzers; die Inhalte bleiben dort. Auf dem Bildschirm erscheinen nur Zahlen.
//! Kategorie und Künstler bleiben wie in der MuPiBox, so sieht die Startseite gleich aus.
//! Was ZePoBox (noch) nicht spielen kann, wird gezählt und ausgelassen: ganze Künstler und Spotify-Podcasts
//! (brauchen die Web API, Stufe 3), Suchen, Hörbücher, lokale Dateien, NAS, TIDAL.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::media::{CATEGORIES, MediaItem, MediaList, Source};

#[derive(Deserialize, Default)]
#[serde(default)]
struct MupiEntry {
    #[serde(rename = "type")]
    kind: String,
    category: String,
    artist: Option<String>,
    title: Option<String>,
    id: Option<String>,
    playlistid: Option<String>,
    artistid: Option<String>,
    showid: Option<String>,
    audiobookid: Option<String>,
    query: Option<String>,
    cover: Option<String>,
}

pub fn convert(data: &str) -> anyhow::Result<(MediaList, BTreeMap<&'static str, usize>)> {
    let entries: Vec<MupiEntry> = serde_json::from_str(data)?;
    let mut skipped: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for e in entries {
        let artist = e.artist.clone().unwrap_or_default().trim().to_string();
        let name = e.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or(artist.clone()).trim().to_string();
        // die Kategorie der MuPiBox bleibt (unbekannte: Hörspiele, wie dort)
        let category = if CATEGORIES.contains(&e.category.as_str()) { e.category.as_str() } else { "audiobook" };
        let id = e.id.clone().unwrap_or_default().trim().to_string();
        let source = match e.kind.as_str() {
            "spotify" => {
                let uri = if let Some(p) = e.playlistid.as_deref().filter(|p| !p.is_empty()) {
                    format!("spotify:playlist:{p}")
                } else if e.artistid.as_deref().is_some_and(|a| !a.is_empty()) {
                    *skipped.entry("Spotify-Künstler (ganze Diskografie)").or_default() += 1;
                    continue;
                } else if e.showid.as_deref().is_some_and(|s| !s.is_empty()) {
                    *skipped.entry("Spotify-Podcasts").or_default() += 1;
                    continue;
                } else if e.audiobookid.as_deref().is_some_and(|s| !s.is_empty()) {
                    *skipped.entry("Spotify-Hörbücher").or_default() += 1;
                    continue;
                } else if e.query.as_deref().is_some_and(|q| !q.is_empty()) {
                    *skipped.entry("Spotify-Suchen").or_default() += 1;
                    continue;
                } else if !id.is_empty() {
                    format!("spotify:album:{id}")
                } else {
                    *skipped.entry("ohne Spotify-Nummer").or_default() += 1;
                    continue;
                };
                Source::Spotify { uri }
            }
            "rss" if id.starts_with("ard:") => Source::Ard { show: id.trim_start_matches("ard:").to_string() },
            "rss" if id.starts_with("http") => Source::Podcast { feed: id.clone() },
            "radio" if id.starts_with("http") => Source::Radio { stream: id.clone() },
            "rss" | "radio" => {
                *skipped.entry("ohne Adresse").or_default() += 1;
                continue;
            }
            "library" | "nas" => {
                *skipped.entry("lokale Dateien / NAS").or_default() += 1;
                continue;
            }
            "tidal" => {
                *skipped.entry("TIDAL").or_default() += 1;
                continue;
            }
            _ => {
                *skipped.entry("unbekannte Art").or_default() += 1;
                continue;
            }
        };
        let key = match &source {
            Source::Spotify { uri } => uri.clone(),
            Source::Podcast { feed } => feed.clone(),
            Source::Ard { show } => format!("ard:{show}"),
            Source::Radio { stream } => stream.clone(),
        };
        if !seen.insert(key.clone()) {
            *skipped.entry("doppelt").or_default() += 1;
            continue;
        }
        let cover = e.cover.filter(|c| c.starts_with("http")).unwrap_or_default();
        items.push(MediaItem {
            id: format!("{:012x}", crate::episodes::fnv1a(&key) & 0xffff_ffff_ffff),
            artist,
            title: if name.is_empty() { "Ohne Namen".into() } else { name },
            category: category.to_string(),
            cover,
            source,
            sync: String::new(),
            kid: None,
            options: Default::default(),
        });
    }
    Ok((MediaList { items, ..MediaList::default() }, skipped))
}

pub fn run(input: &Path, output: Option<&Path>) -> anyhow::Result<()> {
    let data = std::fs::read_to_string(input).map_err(|e| anyhow::anyhow!("{}: {e}", input.display()))?;
    let (list, skipped) = convert(&data)?;
    let json = serde_json::to_string_pretty(&list)?;
    match output {
        Some(path) => {
            crate::state::write_atomic(path, json.as_bytes())?;
            eprintln!("{} Kacheln nach {} geschrieben", list.items.len(), path.display());
        }
        None => println!("{json}"),
    }
    for category in list.categories() {
        eprintln!("  {}: {}", category, list.items.iter().filter(|i| i.category == category).count());
    }
    for (why, count) in skipped {
        eprintln!("  ausgelassen, {why}: {count}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_invented_mupibox_entries() {
        let data = r#"[
          {"type":"spotify","category":"audiobook","artist":"Erfundene Reihe","id":"beispielalbum1"},
          {"type":"spotify","category":"music","artist":"Erfundene Band","title":"Lieder","playlistid":"beispielliste1"},
          {"type":"spotify","category":"audiobook","artist":"Erfundene Reihe","artistid":"beispielkuenstler"},
          {"type":"spotify","category":"audiobook","artist":"Erfundener Podcast","showid":"beispielshow"},
          {"type":"rss","category":"other","artist":"Beispiel-Podcast","id":"http://example.org/feed.xml"},
          {"type":"rss","category":"other","artist":"Beispiel-Sendung","id":"ard:12345678"},
          {"type":"radio","category":"other","artist":"Beispiel-Radio","id":"http://example.org/stream.mp3"},
          {"type":"library","category":"audiobook","artist":"Lokal","title":"X"},
          {"type":"spotify","category":"audiobook","artist":"Doppelt","id":"beispielalbum1"}
        ]"#;
        let (list, skipped) = convert(data).unwrap();
        assert_eq!(list.items.len(), 5);
        assert_eq!(list.items[0].source, Source::Spotify { uri: "spotify:album:beispielalbum1".into() });
        assert_eq!(list.items[0].category, "audiobook");
        assert_eq!(list.items[0].artist, "Erfundene Reihe");
        assert_eq!(list.items[0].title, "Erfundene Reihe");
        assert_eq!(list.items[1].title, "Lieder");
        assert_eq!(list.items[1].category, "music");
        assert_eq!(list.items[3].source, Source::Ard { show: "12345678".into() });
        assert_eq!(list.categories(), vec!["audiobook", "music", "other"]);
        assert_eq!(skipped.values().sum::<usize>(), 4);
    }
}
