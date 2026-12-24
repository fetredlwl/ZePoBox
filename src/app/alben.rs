//! Kacheln, die sich am Display zu Alben öffnen: ein Spotify-Künstler (wie `getMediaByArtistID` im Fork) und ein fester
//! Suchbegriff bei Spotify (`getMediaByQuery`). Jedes Album ist für die Box ein eigener Eintrag, der nicht in der Bibliothek steht – so gehen Abspielen,
//! Titelliste und „Weiterhören“ je Album wie bei jedem anderen.

use super::*;
use crate::kuenstler::Woher;
use crate::suche::Album;

/// Nummer des Eintrags zu einem Album des Künstlers `parent`
fn album_id(parent: &str, album: &str) -> String {
    format!("{parent}~{album}")
}

impl App {
    /// Kachel, deren Alben die Box holen kann (ohne die Spotify-Suche spielt die eines Künstlers wie ein Album)
    pub(super) fn is_album_tile(&self, item: &MediaItem) -> bool {
        Woher::von(&item.source).is_some() && crate::spotify_search::load(&self.config.spotify.search_file).is_some()
    }

    /// Podcast, ARD-Sendung oder Spotify-Podcast (der ohne die Spotify-Suche wie ein Album spielt)
    pub(super) fn has_episodes(&self, item: &MediaItem) -> bool {
        item.source.has_episodes() || item.source.show_id().is_some() && crate::spotify_search::load(&self.config.spotify.search_file).is_some()
    }

    /// Öffnet sich ein Eintrag zu einer Liste (Folgen, Alben), statt gleich zu spielen?
    pub(super) fn opens(&self, item: &MediaItem) -> bool {
        self.has_episodes(item) || self.is_album_tile(item)
    }

    /// Alles da oder schon vergeblich versucht?
    pub(super) fn list_loaded(&self, item: &MediaItem) -> bool {
        self.shows.contains_key(&item.id) || self.artist_albums.contains_key(&item.id)
    }

    /// Beim Start und nach Änderungen: gemerkte Alben einsetzen, fehlende holen
    pub(super) fn artist_tiles(&mut self) {
        let tiles: Vec<MediaItem> = self.media.items.iter().filter(|i| Woher::von(&i.source).is_some()).cloned().collect();
        self.artist_albums.retain(|id, _| tiles.iter().any(|t| t.id == *id));
        self.media.extra.retain(|i| i.id.split_once('~').is_none_or(|(p, _)| tiles.iter().any(|t| t.id == p)));
        if crate::spotify_search::load(&self.config.spotify.search_file).is_none() {
            return;
        }
        for tile in &tiles {
            let known = match self.artist_albums.get(&tile.id) {
                Some(Some(albums)) => Some(albums.clone()),
                _ => Woher::von(&tile.source).and_then(|w| crate::kuenstler::gemerkt(&self.config.cache_dir, &w)),
            };
            match known {
                Some(albums) => self.set_albums(tile, albums),
                None => self.load_show(tile),
            }
        }
    }

    fn set_albums(&mut self, tile: &MediaItem, albums: Vec<Album>) {
        let front = format!("{}~", tile.id);
        self.media.extra.retain(|i| !i.id.starts_with(&front));
        let artist = if tile.artist.is_empty() { &tile.title } else { &tile.artist };
        self.media.extra.extend(albums.iter().map(|a| MediaItem {
            id: album_id(&tile.id, &a.id),
            artist: artist.clone(),
            title: a.name.clone(),
            category: tile.category.clone(),
            cover: a.cover.clone(),
            source: Source::Spotify { uri: format!("spotify:album:{}", a.id) },
            sync: String::new(),
            kid: None,
            options: crate::media::Options { shuffle: tile.options.shuffle, ..Default::default() },
        }));
        // (zu einem Suchbegriff gibt es bei Spotify kein Bild: das des neuesten Albums)
        if tile.source.search_term().is_some()
            && let Some(a) = albums.iter().find(|a| !a.cover.is_empty())
        {
            self.item_covers.insert(tile.id.clone(), a.cover.clone());
        }
        self.artist_albums.insert(tile.id.clone(), Some(albums));
    }

    /// Einträge der Alben, die das Display zeigt: Auswahl und Reihenfolge der Eltern, sonst A bis Z
    pub(super) fn shown_albums(&self, tile: &MediaItem) -> Vec<String> {
        let Some(Some(albums)) = self.artist_albums.get(&tile.id) else { return Vec::new() };
        let mut picked: Vec<&Album> = albums[tile.options.pick_range(albums.len())].iter().collect();
        match tile.options.sorting.as_str() {
            "new" => {}
            "old" => picked.reverse(),
            sorting => {
                picked.sort_by_cached_key(|a| crate::media::sort_key(&a.name));
                if sorting == "za" {
                    picked.reverse();
                }
            }
        }
        picked.into_iter().map(|a| album_id(&tile.id, &a.id)).collect()
    }

    pub(super) fn load_albums_of(&self, tile: &MediaItem) {
        let (Some(woher), Some(keys)) = (Woher::von(&tile.source), crate::spotify_search::load(&self.config.spotify.search_file)) else { return };
        let (http, cache, tx, item) = (self.http.clone(), self.config.cache_dir.clone(), self.internal.clone(), tile.id.clone());
        tokio::spawn(async move {
            let result = crate::kuenstler::alben(&http, &keys, &cache, &woher).await.map_err(|e| e.text());
            let _ = tx.send(Internal::AlbumsLoaded { item, result });
        });
    }

    pub(super) fn albums_loaded(&mut self, item: &str, result: Result<Vec<Album>, String>) {
        let Some(tile) = self.media.item(item).cloned() else { return };
        let wanted = self.pending_play.as_deref() == Some(item);
        if wanted {
            self.pending_play = None;
        }
        match result {
            Ok(albums) => {
                if !matches!(self.artist_albums.get(item), Some(Some(old)) if *old == albums) {
                    self.set_albums(&tile, albums);
                    self.list_arrived(item);
                }
                if wanted {
                    let _ = self.play_artist(&tile);
                }
            }
            Err(e) => {
                log::warn!("Alben von {item}: {e}");
                if !matches!(self.artist_albums.get(item), Some(Some(_))) {
                    self.artist_albums.insert(item.to_string(), None);
                }
                self.list_arrived(item);
            }
        }
    }

    /// Von der Eltern-Seite oder Home Assistant: das zuletzt gehörte Album weiter, sonst das erste der Liste.
    /// Falsch: die Alben müssen erst geholt werden.
    pub(super) fn play_artist(&mut self, tile: &MediaItem) -> bool {
        let shown = self.shown_albums(tile);
        let last = shown.iter().filter_map(|id| Some((self.state.resume.get(id)?.updated, id))).max().map(|(_, id)| id.clone());
        let Some(id) = last.or_else(|| shown.first().cloned()) else { return false };
        self.play_item(&id, true, Screen::Home);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::suche::tests::{Play, play};
    use super::*;
    use crate::config::SearchConfig;

    const TILE: &str = r#"{"id":"k1","artist":"","title":"Erfundene Bande","category":"audiobook","cover":"","source":{"kind":"spotify","uri":"spotify:artist:Artist1"}}"#;

    /// Meldungen abarbeiten, bis eine Weile nichts mehr kommt
    async fn settle(p: &mut Play) {
        loop {
            tokio::select! {
                Some(m) = p.inbox.internal.recv() => p.app.on_internal(m),
                Some(e) = p.inbox.events.recv() => p.app.on_event(e),
                () = tokio::time::sleep(Duration::from_millis(800)) => break,
            }
        }
    }

    async fn with_tile(name: &str, options: &str) -> Play {
        let mut p = play(name, SearchConfig::default());
        let tile = TILE.replace(r#""cover":"""#, &format!(r#""cover":"","options":{options}"#));
        std::fs::write(p.app.config.media_file(), format!(r#"{{"items":[{tile}]}}"#)).unwrap();
        p.app.reload().await;
        p
    }

    fn titles(p: &Play) -> Vec<String> {
        let list = p.app.list.as_ref().expect("Liste offen");
        list.entries
            .iter()
            .map(|e| match e {
                Entry::Item(id) => p.app.media.item(id).expect("Eintrag").title.clone(),
                Entry::Episode(..) => panic!("keine Folge"),
            })
            .collect()
    }

    #[tokio::test]
    async fn artist_opens_albums_and_songs() {
        let mut p = with_tile("kuenstler-kachel", "{}").await;
        // gleich getippt, die Alben sind noch unterwegs: die Liste steht schon da, und man kann zurück
        p.app.on_command(Command::OpenHome(0)).await;
        assert_eq!(p.app.screen, Screen::List);
        assert!(p.app.current.is_none(), "spielt nicht einfach los");
        p.app.on_command(Command::Back).await;
        assert_eq!(p.app.screen, Screen::Home);
        p.app.on_command(Command::OpenHome(0)).await;
        settle(&mut p).await;
        let t = titles(&p);
        assert_eq!((t.len(), t[0].as_str(), t[13].as_str()), (14, "Folge 1: Der Test", "Folge 14: Der Test"), "A bis Z, Folge 2 vor Folge 10");
        assert!(p.app.media.items.len() == 1, "die Bibliothek der Eltern bleibt, wie sie ist");

        // Album antippen: es spielt, mit Titelliste
        p.app.on_command(Command::OpenList(3)).await;
        settle(&mut p).await;
        let c = p.app.current.clone().expect("spielt");
        assert_eq!((c.item.as_str(), c.list, p.app.screen), ("k1~Artist1Album4", true, Screen::Player));
        assert!(p.app.now.tracks.len() > 2, "Titel zum Aussuchen");
        // (und die ganze Liste des Albums ist geholt und gemerkt: das nächste Mal ohne Anfrage)
        assert_eq!((p.app.titel.alle.len(), p.app.titel.laedt), (8, false));
        assert_eq!(crate::titel::gemerkt(&p.app.config.cache_dir, "Artist1Album4").map(|t| t.len()), Some(8));
        p.app.on_command(Command::Track(2)).await;
        settle(&mut p).await;
        assert_eq!(p.app.now.track_index, Some(2));

        // „Weiterhören“ kennt das Album, auch nach einem Neustart ohne Netz
        p.app.save_progress(true);
        p.app.build_resume_page();
        assert_eq!(p.app.resume_page, ["k1~Artist1Album4"]);
        p.app.media.extra.clear();
        p.app.artist_albums.clear();
        p.app.artist_tiles();
        p.app.build_resume_page();
        assert_eq!(p.app.resume_page, ["k1~Artist1Album4"]);
        p.app.on_command(Command::Back).await;
        assert_eq!(p.app.screen, Screen::List);

        // Eltern nehmen den Künstler von der Box: auch seine Alben sind weg
        std::fs::write(p.app.config.media_file(), r#"{"items":[]}"#).unwrap();
        p.app.reload().await;
        p.app.build_resume_page();
        assert!(p.app.media.extra.is_empty() && p.app.resume_page.is_empty());
    }

    #[tokio::test]
    async fn parents_choose_and_play() {
        let mut p = with_tile("kuenstler-wahl", r#"{"sorting":"new","pick":"newest:3","shuffle":true}"#).await;
        // vom Handy gestartet, bevor die Alben da sind
        p.app.on_remote(Remote::PlayAnswer("k1".into(), tokio::sync::oneshot::channel().0)).await;
        settle(&mut p).await;
        assert_eq!(p.app.current.as_ref().map(|c| c.item.as_str()), Some("k1~Artist1Album14"));
        p.app.on_command(Command::Stop).await;
        p.app.open_list(p.app.home[0].clone(), Screen::Home);
        assert_eq!(titles(&p), ["Folge 14: Der Test", "Folge 13: Der Test", "Folge 12: Der Test"]);
        assert!(p.app.media.item("k1~Artist1Album14").unwrap().options.shuffle);
    }

    #[tokio::test]
    async fn search_word_opens_albums() {
        let mut p = play("suchkachel", SearchConfig::default());
        let tile = TILE.replace("spotify:artist:Artist1", "spotify:search:Erfundene%20Bande");
        std::fs::write(p.app.config.media_file(), format!(r#"{{"items":[{tile}]}}"#)).unwrap();
        p.app.reload().await;
        p.app.on_command(Command::OpenHome(0)).await;
        settle(&mut p).await;
        assert_eq!((p.app.screen, titles(&p).len()), (Screen::List, 14));
        p.app.on_command(Command::OpenList(0)).await;
        assert_eq!(p.app.current.as_ref().map(|c| c.item.as_str()), Some("k1~Artist1Album1"));

        // ohne Zugangsdaten gibt es nichts zu spielen
        std::fs::remove_file(&p.app.config.spotify.search_file).unwrap();
        p.app.on_command(Command::Stop).await;
        p.app.go(Screen::Home);
        p.app.on_command(Command::OpenHome(0)).await;
        assert!(p.app.current.is_none());
    }

    #[tokio::test]
    async fn spotify_podcast_opens_episodes() {
        let mut p = play("spotify-podcast", SearchConfig::default());
        let tile = TILE.replace("spotify:artist:Artist1", "spotify:show:Show1");
        std::fs::write(p.app.config.media_file(), format!(r#"{{"items":[{tile}]}}"#)).unwrap();
        p.app.reload().await;
        p.app.on_command(Command::OpenHome(0)).await;
        settle(&mut p).await;
        let show = p.app.shows.get("k1").cloned().flatten().expect("Folgen da");
        assert_eq!((show.title.as_str(), show.episodes.len()), ("Erfundenes Wissen", 23));
        assert_eq!(p.app.list.as_ref().unwrap().entries.len(), 23, "Folgen statt einer Kachel, die gleich spielt");
        p.app.on_command(Command::OpenList(1)).await;
        settle(&mut p).await;
        let c = p.app.current.clone().expect("spielt");
        assert_eq!((c.engine, c.list, c.episode.as_ref().unwrap().url.as_str()), (EngineKind::Spotify, false, "spotify:episode:Show1Folge22"));

        // gemerkt je Folge, und „Weiterhören“ spielt sie über Spotify weiter
        p.app.now.position_ms = 60_000;
        p.app.now.duration_ms = 600_000;
        p.app.save_progress(true);
        assert_eq!(p.app.episode_start("k1", "Show1Folge22"), 57_000);
        p.app.on_command(Command::Stop).await;
        p.app.on_remote(Remote::PlayAnswer("k1".into(), tokio::sync::oneshot::channel().0)).await;
        assert_eq!(p.app.current.as_ref().unwrap().engine, EngineKind::Spotify);
        assert_eq!(p.app.current.as_ref().unwrap().episode.as_ref().unwrap().id, "Show1Folge22");
    }

    #[tokio::test]
    async fn plays_as_before_without_the_search() {
        let mut p = with_tile("kuenstler-ohne", "{}").await;
        std::fs::remove_file(&p.app.config.spotify.search_file).unwrap();
        p.app.on_command(Command::OpenHome(0)).await;
        assert_eq!(p.app.current.as_ref().map(|c| c.item.as_str()), Some("k1"));
    }
}
