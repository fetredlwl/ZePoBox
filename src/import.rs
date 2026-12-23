//! Übernahme der Kacheln aus einer MuPiBox: `zepobox --import-mupibox data.json [media.json]`; das ganze Backup einer
//! MuPiBox übersetzt mupibox.rs.
//!
//! Läuft auf der Box oder am PC des Nutzers; die Inhalte bleiben dort. Auf dem Bildschirm erscheinen nur Zahlen.
//! Kategorie und Künstler bleiben wie in der MuPiBox, so sieht die Startseite gleich aus.
//! Was die ZePoBox nicht spielen kann, wird gezählt und ausgelassen: Hörbücher von Spotify, lokale Dateien, NAS, TIDAL.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::media::{CATEGORIES, Kid, MediaItem, MediaList, Options, Source};

const SORTINGS: [(&str, &str); 4] = [("az", "AlphabeticalAscending"), ("za", "AlphabeticalDescending"), ("old", "ReleaseDateAscending"), ("new", "ReleaseDateDescending")];

/// Reihenfolge, wie die MuPiBox sie nennt
pub fn sorting_there(here: &str) -> Option<&'static str> {
    SORTINGS.iter().find(|(h, _)| *h == here).map(|(_, t)| *t)
}

/// Text eines Feldes; was die Eltern bei einem abgeglichenen Eintrag geändert haben (`…_override`), geht vor
fn text(row: &Value, key: &str) -> String {
    let own = row[format!("{key}_override")].as_str().filter(|t| !t.trim().is_empty());
    own.or(row[key].as_str()).unwrap_or_default().chars().filter(|c| !c.is_control()).take(2000).collect::<String>().trim().to_string()
}

fn picture(row: &Value, key: &str) -> String {
    Some(text(row, key)).filter(|c| c.starts_with("http")).unwrap_or_default()
}

/// Eine Zeile der `data.json`; Err: warum sie nicht mitkommt
pub fn from_row(row: &Value) -> Result<MediaItem, &'static str> {
    let artist = text(row, "artist");
    let title = Some(text(row, "title")).filter(|t| !t.is_empty()).unwrap_or(artist.clone());
    let id = text(row, "id");
    let source = match row["type"].as_str().unwrap_or_default() {
        "spotify" => {
            let uri = |kind: &str, key: &str| Some(text(row, key)).filter(|v| !v.is_empty()).map(|v| format!("spotify:{kind}:{v}"));
            let query = text(row, "query");
            let uri = if let Some(u) = uri("playlist", "playlistid") {
                u
            } else if let Some(u) = uri("show", "showid") {
                u
            } else if !text(row, "audiobookid").is_empty() {
                return Err("Spotify-Hörbücher");
            } else if let Some(u) = uri("album", "id") {
                u
            } else if let Some(u) = uri("artist", "artistid") {
                u
            } else if !query.is_empty() {
                Source::search_uri(&query).ok_or("Spotify-Suchen")?
            } else {
                return Err("ohne Spotify-Nummer");
            };
            if !crate::web::valid_spotify_uri(&uri) {
                return Err("ohne Spotify-Nummer");
            }
            Source::Spotify { uri }
        }
        "rss" if id.starts_with("ard:") => Source::Ard { show: id.trim_start_matches("ard:").to_string() },
        "rss" if id.starts_with("http") => Source::Podcast { feed: id },
        "radio" if id.starts_with("http") => Source::Radio { stream: id },
        "rss" | "radio" => return Err("ohne Adresse"),
        "library" | "nas" => return Err("lokale Dateien / NAS"),
        "tidal" => return Err("TIDAL"),
        _ => return Err("unbekannte Art"),
    };
    // die Kategorie der MuPiBox bleibt (unbekannte: Hörspiele, wie dort)
    let category = Some(text(row, "category")).filter(|c| CATEGORIES.contains(&c.as_str())).unwrap_or("audiobook".into());
    let sorting = text(row, "sorting");
    let mut options = Options {
        artist_cover: picture(row, "artistcover"),
        sorting: SORTINGS.iter().find(|(_, t)| *t == sorting).map(|(h, _)| h.to_string()).unwrap_or_default(),
        shuffle: row["shuffle"] == true,
        pick: text(row, "episodePick"),
        offline: row["offline"].as_u64().unwrap_or(0).min(crate::offline::MAX_BEHALTEN as u64) as u8,
    };
    if !options.valid() {
        options.pick.clear();
    }
    let synced = row["source"] == "spotify-sync";
    let kid = (row["kidAdded"] == true).then(|| Kid {
        at: row["addedAt"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map_or(0, |d| d.timestamp().max(0) as u64),
        pool: text(row, "poolId"),
        own: row["own"] == true,
    });
    Ok(MediaItem {
        id: format!("{:012x}", crate::episodes::fnv1a(&key_of(&source)) & 0xffff_ffff_ffff),
        artist,
        title: if title.is_empty() { "Ohne Namen".into() } else { title },
        category,
        cover: picture(row, "cover"),
        source,
        sync: if synced { crate::spotify_sync::MARK.into() } else { String::new() },
        kid,
        options,
    })
}

fn key_of(source: &Source) -> String {
    match source {
        Source::Spotify { uri } => uri.clone(),
        Source::Podcast { feed } => feed.clone(),
        Source::Ard { show } => format!("ard:{show}"),
        Source::Radio { stream } => stream.clone(),
    }
}

pub fn convert_rows(rows: &[Value]) -> (MediaList, BTreeMap<&'static str, usize>) {
    let mut skipped: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for row in rows {
        match from_row(row) {
            Ok(item) if seen.insert(item.source.ident()) => items.push(item),
            Ok(_) => *skipped.entry("doppelt").or_default() += 1,
            Err(why) => *skipped.entry(why).or_default() += 1,
        }
    }
    (MediaList { items, ..MediaList::default() }, skipped)
}

pub fn convert(data: &str) -> anyhow::Result<(MediaList, BTreeMap<&'static str, usize>)> {
    Ok(convert_rows(&serde_json::from_str::<Vec<Value>>(data)?))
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
          {"type":"spotify","category":"music","artist":"Beispiel-Suche","query":"Lieder zum Tanzen","shuffle":true},
          {"type":"library","category":"audiobook","artist":"Lokal","title":"X"},
          {"type":"spotify","category":"audiobook","artist":"Doppelt","id":"beispielalbum1"}
        ]"#;
        let (list, skipped) = convert(data).unwrap();
        assert_eq!(list.items.len(), 8);
        assert_eq!(list.items[0].source, Source::Spotify { uri: "spotify:album:beispielalbum1".into() });
        assert_eq!(list.items[0].category, "audiobook");
        assert_eq!(list.items[0].artist, "Erfundene Reihe");
        assert_eq!(list.items[0].title, "Erfundene Reihe");
        assert_eq!(list.items[1].title, "Lieder");
        assert_eq!(list.items[1].category, "music");
        assert_eq!(list.items[2].source, Source::Spotify { uri: "spotify:artist:beispielkuenstler".into() });
        assert_eq!(list.items[3].source, Source::Spotify { uri: "spotify:show:beispielshow".into() });
        assert_eq!(list.items[5].source, Source::Ard { show: "12345678".into() });
        assert_eq!(list.items[7].source.search_term().as_deref(), Some("Lieder zum Tanzen"));
        assert!(list.items[7].options.shuffle);
        assert_eq!(list.categories(), vec!["audiobook", "music", "other"]);
        assert_eq!(skipped.values().sum::<usize>(), 2);
    }
}
