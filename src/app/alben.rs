//! Kacheln, die sich am Display zu Alben öffnen: ein Spotify-Künstler (wie `getMediaByArtistID` im Fork) und ein fester
//! Suchbegriff bei Spotify (`getMediaByQuery`). Jedes Album ist für die Box ein eigener Eintrag, der nicht in der Bibliothek steht – so gehen Abspielen,
//! Titelliste und „Weiterhören“ je Album wie bei jedem anderen.

use super::*;
use crate::kuenstler::{Liste, Woher};
use crate::suche::Album;

/// Nummer des Eintrags zu einem Album des Künstlers `parent`
fn album_id(parent: &str, album: &str) -> String {
    format!("{parent}~{album}")
}

/// Eine Auswahl, die vom ältesten Album zählt, geht erst, wenn alle da sind
pub(super) const NOCH_NICHT_ALLE: &str = "Die Box holt die Alben noch.\nVersuch es morgen noch einmal.";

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

    /// Beim Start und nach Änderungen: bekannte Alben einsetzen. Fehlende liest der Hintergrund nach und nach, gefragt wird
    /// erst beim Antippen
    pub(super) fn artist_tiles(&mut self) {
        let tiles: Vec<MediaItem> = self.media.items.iter().filter(|i| Woher::von(&i.source).is_some()).cloned().collect();
        self.artist_albums.retain(|id, _| tiles.iter().any(|t| t.id == *id));
        self.media.extra.retain(|i| i.id.split_once('~').is_none_or(|(p, _)| tiles.iter().any(|t| t.id == p)));
        if crate::spotify_search::load(&self.config.spotify.search_file).is_none() {
            return;
        }
        for tile in &tiles {
            let Some(woher) = Woher::von(&tile.source) else { continue };
            let liste = crate::kuenstler::bekannt(&self.config.cache_dir, &woher);
            if liste.as_ref().is_none_or(|l| !l.alle) {
                crate::kuenstler::vormerken(&self.config.cache_dir, &woher);
            }
            if let Some(l) = liste {
                self.set_albums(tile, l);
            }
        }
    }

    fn set_albums(&mut self, tile: &MediaItem, liste: Liste) {
        let albums = liste.alben;
        if liste.alle {
            self.alben_unfertig.remove(&tile.id);
        } else {
            self.alben_unfertig.insert(tile.id.clone());
        }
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
        if self.alben_unfertig.contains(&tile.id) {
            // Noch nicht alle da: so, wie sie kommen, weitere hinten dran. Eine Auswahl der Eltern, die vom ältesten Album
            // zählt, geht erst, wenn alle da sind
            return match tile.options.pick_neueste() {
                Some(n) => albums.iter().take(n).map(|a| album_id(&tile.id, &a.id)).collect(),
                None => Vec::new(),
            };
        }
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
            let result = crate::kuenstler::oeffnen(&http, &keys, &cache, &woher).await.map_err(|e| e.text());
            let _ = tx.send(Internal::AlbumsLoaded { item, result });
        });
    }

    /// Das Kind ist in der offenen Liste bei `index`: Kommt das Ende, die nächsten Alben holen (eine Anfrage)
    pub(super) fn list_near_end(&mut self, index: usize) {
        let Some(list) = self.list.as_ref().filter(|l| index + 4 >= l.entries.len()) else { return };
        let tiles: Vec<MediaItem> = list.artist.items.iter().filter(|id| self.alben_unfertig.contains(*id)).filter_map(|id| self.media.item(id)).cloned().collect();
        let Some(keys) = crate::spotify_search::load(&self.config.spotify.search_file) else { return };
        for tile in tiles {
            let da = self.artist_albums.get(&tile.id).and_then(|a| a.as_ref()).map_or(0, Vec::len);
            let Some(woher) = Woher::von(&tile.source).filter(|_| tile.options.pick_neueste().is_some_and(|n| n > da)) else { continue };
            if !self.alben_laden.insert(tile.id.clone()) {
                continue;
            }
            let (http, keys, cache, tx) = (self.http.clone(), keys.clone(), self.config.cache_dir.clone(), self.internal.clone());
            tokio::spawn(async move {
                let result = crate::kuenstler::weiter(&http, &keys, &cache, &woher).await.map_err(|e| e.text());
                let _ = tx.send(Internal::AlbumsLoaded { item: tile.id, result });
            });
        }
    }

    /// Kommen Alben zu einer Liste dazu, die das Kind gerade ansieht: das Alte bleibt an seinem Platz, das Neue kommt ans
    /// Ende (auch wenn sie dabei fertig wird; sortiert steht sie beim nächsten Öffnen da)
    pub(super) fn anhaengen(&self, neu: Vec<Entry>) -> Vec<Entry> {
        let alt = self.list.as_ref().filter(|_| self.liste_waechst).map(|l| l.entries.clone()).unwrap_or_default();
        let mut out: Vec<Entry> = alt.into_iter().filter(|e| neu.contains(e)).collect();
        out.extend(neu.into_iter().filter(|e| !out.contains(e)).collect::<Vec<_>>());
        out
    }

    pub(super) fn albums_loaded(&mut self, item: &str, result: Result<Liste, String>) {
        self.alben_laden.remove(item);
        let Some(tile) = self.media.item(item).cloned() else { return };
        let wanted = self.pending_play.as_deref() == Some(item);
        if wanted {
            self.pending_play = None;
        }
        match result {
            Ok(liste) => {
                let gleich = matches!(self.artist_albums.get(item), Some(Some(old)) if *old == liste.alben) && self.alben_unfertig.contains(item) != liste.alle;
                if !gleich {
                    self.set_albums(&tile, liste);
                }
                // (nichts zu zeigen: Dann braucht das Kind auch beim zweiten Antippen einen Satz und keine leere Seite)
                if !gleich || self.list.as_ref().is_some_and(|l| l.entries.is_empty()) {
                    self.list_arrived(item);
                }
                if wanted && !self.play_artist(&tile) && self.alben_unfertig.contains(item) {
                    self.popup(NOCH_NICHT_ALLE);
                }
            }
            Err(e) => {
                log::warn!("Alben von {item}: {e}");
                // (in der offenen Liste kommt am Ende nichts nach)
                if self.liste_waechst && self.list.as_ref().is_some_and(|l| l.artist.items.iter().any(|i| i == item)) {
                    diagnose::absage(AbsageWo::Nachladen, AbsageGrund::GingNicht);
                }
                if !matches!(self.artist_albums.get(item), Some(Some(_))) {
                    self.artist_albums.insert(item.to_string(), None);
                }
                self.list_arrived(item);
            }
        }
    }

    /// Von der Eltern-App oder Home Assistant: das zuletzt gehörte Album weiter, sonst das erste der Liste.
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
        // (alle Tests teilen sich eine Schlange für Künstlerlisten: erst zu Ende, wenn die eigene Frage dran war)
        // (… und die geöffnete Liste da ist: Auf einem beschäftigten Rechner dauert schon das Lesen der Datei)
        let bis = Instant::now() + Duration::from_secs(15);
        let mut still = 0;
        loop {
            tokio::select! {
                Some(m) = p.inbox.internal.recv() => p.app.on_internal(m),
                Some(e) = p.inbox.events.recv() => p.app.on_event(e),
                () = tokio::time::sleep(Duration::from_millis(800)) => {
                    let laedt = p.app.list.iter().flat_map(|l| &l.artist.items).filter_map(|id| p.app.media.item(id)).any(|i| p.app.opens(i) && !p.app.list_loaded(i));
                    if laedt && Instant::now() < bis {
                        continue;
                    }
                    still += 1;
                    if still > 1 {
                        break;
                    }
                    crate::kuenstler::schlange_frei().await;
                }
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

    /// Der Hintergrund liest zu Ende, was vorgemerkt ist
    async fn nachlesen(p: &mut Play) {
        let keys = crate::spotify_search::load(&p.app.config.spotify.search_file).unwrap();
        while let Some(r) = crate::kuenstler::nachlesen(&p.app.http, &keys, &p.app.config.cache_dir, |_| true).await {
            r.unwrap();
        }
        p.app.reload().await;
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
        assert_eq!(titles(&p).len(), 10, "eine Anfrage, und schon zu sehen");
        // vorne passiert nichts, kurz vor dem Ende kommen die nächsten hinten dran
        p.app.on_command(Command::ListNearEnd(3)).await;
        settle(&mut p).await;
        assert_eq!(titles(&p).len(), 10);
        let vorher = titles(&p);
        p.app.on_command(Command::ListNearEnd(7)).await;
        settle(&mut p).await;
        assert_eq!((titles(&p).len(), &titles(&p)[..10]), (14, &vorher[..]), "nichts springt");
        p.app.on_command(Command::Back).await;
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

        // Eltern nehmen den Künstler von der Box: auch seine Alben sind weg; was läuft, behält nur Namen und Bild
        std::fs::write(p.app.config.media_file(), r#"{"items":[]}"#).unwrap();
        p.app.reload().await;
        p.app.build_resume_page();
        assert_eq!(p.app.media.extra.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["k1~Artist1Album4"]);
        assert!(p.app.home.is_empty() && p.app.resume_page.is_empty());
        // nach etwas anderem ist auch das weg
        p.app.on_command(Command::Stop).await;
        p.app.reload().await;
        assert!(p.app.media.extra.is_empty());
    }

    /// Eine Pause ist zu Ende: Einschalten mit einem Künstler mit 400 Alben, antippen, dann eine Stunde Hintergrund mit
    /// einem zweiten, freigegebenen. (dev-0.0.16: 40 Anfragen schon beim Einschalten, 40 im Hintergrund)
    #[tokio::test(start_paused = true)]
    async fn erste_stunde_nach_einer_pause() {
        let mut p = play("stunde-danach", SearchConfig::default());
        crate::spotify_api::ablehnen(1, false, crate::diagnose::ereignis::SpotifyWas::KuenstlerAlben);
        std::thread::sleep(Duration::from_millis(2100));
        let gefragt = |wer: &str| crate::spotify_api::gefragt(&format!("/artists/{wer}/albums"));
        let tile = TILE.replace("Artist1", "RieseKachel");
        std::fs::write(p.app.config.media_file(), format!(r#"{{"items":[{tile}]}}"#)).unwrap();
        p.app.reload().await;
        tokio::time::sleep(Duration::from_secs(60)).await;
        settle(&mut p).await;
        let einschalten = gefragt("RieseKachel");
        p.app.on_command(Command::OpenHome(0)).await;
        tokio::time::sleep(Duration::from_secs(60)).await;
        settle(&mut p).await;
        let antippen = gefragt("RieseKachel") - einschalten;
        p.app.suche.pool_add(crate::suche::Ding::new(crate::suche::Art::Artist, "RieseFrei", "Andere Bande", "", "")).unwrap();
        let lauf = tokio::spawn(crate::spotify_anfragen::fuer(crate::diagnose::ereignis::SpotifyVon::Vorrat, p.app.suche.clone().run()));
        tokio::time::sleep(Duration::from_secs(3600)).await;
        lauf.abort();
        let hintergrund = gefragt("RieseKachel") + gefragt("RieseFrei") - einschalten - antippen;
        println!("ZAEHLUNG einschalten {einschalten} antippen {antippen} hintergrund {hintergrund}");
        assert_eq!((einschalten, antippen, hintergrund), (0, 1, 0), "der Vorrat ruht noch");
        // Ein Abo darf gleich wieder, aber langsam
        std::fs::write(&p.app.config.spotify.sync_file, r#"{"abos":[{"id":"RieseKachel","name":"Bande"}]}"#).unwrap();
        let lauf = tokio::spawn(crate::spotify_anfragen::fuer(crate::diagnose::ereignis::SpotifyVon::Vorrat, p.app.suche.clone().run()));
        tokio::time::sleep(Duration::from_secs(3600)).await;
        lauf.abort();
        assert_eq!(gefragt("RieseKachel") - antippen, 5);
    }

    #[tokio::test]
    async fn parents_choose_and_play() {
        let mut p = with_tile("kuenstler-wahl", r#"{"sorting":"new","pick":"newest:3","shuffle":true}"#).await;
        nachlesen(&mut p).await;
        p.app.artist_albums.clear();
        p.app.media.extra.clear();
        // vom Handy gestartet, bevor die Alben da sind
        p.app.on_remote(Remote::PlayAnswer("k1".into(), tokio::sync::oneshot::channel().0)).await;
        settle(&mut p).await;
        assert_eq!(p.app.current.as_ref().map(|c| c.item.as_str()), Some("k1~Artist1Album14"));
        p.app.on_command(Command::Stop).await;
        p.app.open_list(p.app.home[0].clone(), Screen::Home);
        assert_eq!(titles(&p), ["Folge 14: Der Test", "Folge 13: Der Test", "Folge 12: Der Test"]);
        assert!(p.app.media.item("k1~Artist1Album14").unwrap().options.shuffle);
    }

    /// Jede Absage beim Abspielen steht mit ihrem Grund in der Diagnose
    #[tokio::test]
    async fn absage_beim_abspielen_nennt_den_grund() {
        use crate::diagnose::ereignis::{AbsageGrund, AbsageWo};
        let mut p = play("absage-abspielen", SearchConfig::default());
        let album = TILE.replace("spotify:artist:Artist1", "spotify:album:Artist1Album1");
        std::fs::write(p.app.config.media_file(), format!(r#"{{"items":[{album}]}}"#)).unwrap();
        p.app.reload().await;
        for (zustand, grund) in [(SpotifyState::Starting, AbsageGrund::SpotifyStartet), (SpotifyState::NotPaired, AbsageGrund::KeinKonto), (SpotifyState::Off, AbsageGrund::NichtEingerichtet), (SpotifyState::Broken("x".into()), AbsageGrund::SpotifyGehtNicht)] {
            crate::diagnose::ABSAGEN.with(|a| a.borrow_mut().clear());
            p.app.spotify_state = zustand;
            p.app.on_command(Command::OpenHome(0)).await;
            assert_eq!(crate::diagnose::ABSAGEN.with(|a| a.borrow().clone()), [(AbsageWo::Abspielen, grund)]);
            assert!(p.app.current.is_none());
        }
        p.app.spotify_state = SpotifyState::Ready;
        p.app.playtime.block_for(chrono::Local::now().timestamp(), 10);
        p.app.on_command(Command::OpenHome(0)).await;
        assert_eq!(crate::diagnose::ABSAGEN.with(|a| a.borrow().last().copied()), Some((AbsageWo::Abspielen, AbsageGrund::Spielzeit)));
    }

    /// Das Kind blättert, während der Hintergrund fertig wird: Was es sieht, bleibt an seinem Platz
    #[tokio::test]
    async fn offene_liste_waechst_hinten() {
        let mut p = play("kuenstler-waechst", SearchConfig::default());
        std::fs::write(p.app.config.media_file(), format!(r#"{{"items":[{}]}}"#, TILE.replace("Artist1", "RieseWaechst"))).unwrap();
        p.app.reload().await;
        p.app.on_command(Command::OpenHome(0)).await;
        settle(&mut p).await;
        let vorher = titles(&p);
        assert_eq!((vorher.len(), vorher[0].as_str()), (10, "Folge 400: Der Test"));
        nachlesen(&mut p).await;
        assert_eq!((titles(&p).len(), &titles(&p)[..10]), (400, &vorher[..]));
        // beim nächsten Öffnen von A bis Z
        p.app.on_command(Command::Back).await;
        p.app.on_command(Command::OpenHome(0)).await;
        assert_eq!(titles(&p)[0], "Folge 1: Der Test");
    }

    /// Ein Kind wischt bei 400 Alben bis ans Ende: höchstens 20 Seiten in einer Stunde, für Kacheln und Suche zusammen.
    /// Danach passiert still nichts, der Hintergrund liest weiter, und Suchen und Öffnen gehen immer
    #[tokio::test]
    async fn weiterblaettern_hat_eine_grenze() {
        let mut p = play("kuenstler-wischt", SearchConfig { display: true, pool: true, wishes: true, ..Default::default() });
        std::fs::write(p.app.config.media_file(), format!(r#"{{"items":[{}]}}"#, TILE.replace("Artist1", "RieseWischt"))).unwrap();
        p.app.reload().await;
        p.app.on_command(Command::OpenHome(0)).await;
        settle(&mut p).await;
        let gefragt = |wer: &str| crate::spotify_api::gefragt(&format!("/artists/{wer}/albums"));
        assert_eq!(gefragt("RieseWischt"), 1);
        for _ in 0..45 {
            let ende = p.app.list.as_ref().unwrap().entries.len() - 1;
            p.app.on_command(Command::ListNearEnd(ende)).await;
            if let Ok(Some(m)) = tokio::time::timeout(Duration::from_secs(2), p.inbox.internal.recv()).await {
                p.app.on_internal(m);
            }
        }
        println!("ZAEHLUNG wischen {}", gefragt("RieseWischt") - 1);
        assert_eq!((gefragt("RieseWischt"), titles(&p).len()), (1 + crate::spotify_anfragen::BLAETTERN, 210));
        assert!(p.app.popups.lock().unwrap().is_empty() && p.app.screen == Screen::List, "still");
        assert!(!crate::spotify_anfragen::blaettern_frei());
        // ein freigegebener Künstler: öffnen geht, weiterblättern nicht
        p.app.suche.pool_add(crate::suche::Ding::new(crate::suche::Art::Artist, "RieseSuche", "Andere Bande", "", "")).unwrap();
        assert_eq!(p.app.suche.mehr_alben("RieseSuche").await.unwrap().albums.unwrap().len(), 10);
        assert!(matches!(crate::spotify_anfragen::blaettern(p.app.suche.mehr_alben("RieseSuche")).await, Err(crate::suche::Fehler::Spaeter)));
        assert!(!p.app.suche.search("bande", 0).await.unwrap().0.is_empty());
        assert!(crate::spotify_anfragen::blaettern(p.app.suche.search("bande", 10)).await.is_err());
        // der Hintergrund liest weiter, und das Kind sieht beim Blättern, was er schon hat
        let keys = crate::spotify_search::load(&p.app.config.spotify.search_file).unwrap();
        crate::kuenstler::nachlesen(&p.app.http, &keys, &p.app.config.cache_dir, |_| true).await.unwrap().unwrap();
        p.app.on_command(Command::ListNearEnd(209)).await;
        settle(&mut p).await;
        assert_eq!(titles(&p).len(), 220);
    }

    /// Für heute sind die Anfragen nach Alben verbraucht: Bekanntes öffnet sich wie immer, auch nach dem Einschalten, und
    /// zu einem neuen Künstler sagt die Box, dass sie die Alben noch holt. Nie „WLAN“ oder „Pause“
    #[tokio::test]
    async fn alben_fuer_heute_verbraucht() {
        use crate::spotify_anfragen::{erste, nehmen};
        let mut p = with_tile("heute-genug", "{}").await;
        p.app.on_command(Command::OpenHome(0)).await;
        settle(&mut p).await;
        nachlesen(&mut p).await;
        p.app.go(Screen::Home);
        p.app.on_command(Command::OpenHome(0)).await;
        let da = titles(&p);
        assert!(!da.is_empty());
        while nehmen(SpotifyWas::KuenstlerAlben, "").is_some() {}
        // (gleich wieder fällig, und die Box war aus)
        for f in std::fs::read_dir(p.app.config.cache_dir.join("kuenstler")).unwrap() {
            let f = f.unwrap().path();
            let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
            v["gesehen"] = 1.into();
            std::fs::write(&f, v.to_string()).unwrap();
        }
        crate::kuenstler::aus_und_an(&p.app.config.cache_dir);
        p.app.go(Screen::Home);
        p.app.artist_albums.clear();
        p.app.reload().await;
        p.app.on_command(Command::OpenHome(0)).await;
        settle(&mut p).await;
        assert_eq!(titles(&p), da);
        assert!(p.app.popups.lock().unwrap().is_empty());
        // ganz neu: Dafür ist noch etwas übrig, und danach der Satz
        while erste(async { nehmen(SpotifyWas::KuenstlerAlben, "").is_some() }).await {}
        std::fs::write(p.app.config.media_file(), format!(r#"{{"items":[{}]}}"#, TILE.replace("Artist1", "ArtistNeu"))).unwrap();
        p.app.go(Screen::Home);
        p.app.reload().await;
        p.app.on_command(Command::OpenHome(0)).await;
        settle(&mut p).await;
        assert_eq!((p.app.screen, p.app.popups.lock().unwrap().pop().as_deref()), (Screen::Home, Some(NOCH_NICHT_ALLE)));
    }

    /// Spotify macht Pause, und von dem Künstler ist noch nichts da: Das liegt nicht am WLAN
    #[tokio::test]
    async fn pause_ist_kein_wlan_problem() {
        for (uri, was) in [("artist:Artist1", SpotifyWas::KuenstlerAlben), ("show:Show1", SpotifyWas::Sonstiges), ("search:Bande", SpotifyWas::Suche)] {
            let mut p = play("pause-kachel", SearchConfig::default());
            std::fs::write(p.app.config.media_file(), format!(r#"{{"items":[{}]}}"#, TILE.replace("artist:Artist1", uri))).unwrap();
            p.app.reload().await;
            crate::spotify_api::ablehnen(600, true, was);
            p.app.on_command(Command::OpenHome(0)).await;
            settle(&mut p).await;
            let popup = p.app.popups.lock().unwrap().last().cloned().unwrap_or_default();
            assert!(popup.starts_with("Spotify macht gerade Pause."), "{uri}: {popup}");
            assert_eq!(crate::spotify_anfragen::zuletzt_abgewiesen(), 1, "{uri}");
        }
    }

    /// Podcast bei Spotify ohne eigenes Bild: Einschalten fragt nichts, solange die Box ihn nicht kennt, und danach nur im
    /// Budget
    #[tokio::test]
    async fn podcast_ohne_bild_bleibt_im_budget() {
        use crate::diagnose::ereignis::SpotifyVon::Vorrat;
        let mut p = play("podcast-budget", SearchConfig::default());
        std::fs::write(p.app.config.media_file(), format!(r#"{{"items":[{}]}}"#, TILE.replace("artist:Artist1", "show:ShowBudget"))).unwrap();
        let gefragt = || crate::spotify_api::gefragt("/shows/ShowBudget");
        p.app.reload().await;
        settle(&mut p).await;
        assert_eq!(gefragt(), 0);
        p.app.on_command(Command::OpenHome(0)).await;
        settle(&mut p).await;
        let offen = gefragt();
        assert!(offen > 0);
        // die gemerkte Liste ist älter als eine halbe Stunde
        let alt = || {
            for f in std::fs::read_dir(p.app.config.cache_dir.join("folgen")).unwrap() {
                std::fs::File::options().write(true).open(f.unwrap().path()).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
            }
        };
        alt();
        p.app.prefetch_covers();
        settle(&mut p).await;
        assert_eq!(gefragt() - offen, 1);
        for f in std::fs::read_dir(p.app.config.cache_dir.join("folgen")).unwrap() {
            std::fs::File::options().write(true).open(f.unwrap().path()).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
        }
        crate::spotify_anfragen::fuer(Vorrat, async { while crate::spotify_anfragen::nehmen(SpotifyWas::KuenstlerAlben, "").is_some() {} }).await;
        p.app.prefetch_covers();
        settle(&mut p).await;
        assert_eq!(gefragt() - offen, 1, "das Budget ist aufgebraucht");
        assert!(!p.app.shows["k1"].as_ref().unwrap().gemerkt, "gilt nicht als ohne Internet: Dann ständen nur die Folgen auf der Karte da");
    }

    /// „Die drei ältesten“ kennt die Box erst, wenn alle Alben da sind: bis dahin sagt sie das, statt falsche zu zeigen
    #[tokio::test]
    async fn aelteste_erst_wenn_alle_da_sind() {
        let mut p = with_tile("kuenstler-aelteste", r#"{"pick":"oldest:3"}"#).await;
        p.app.on_command(Command::OpenHome(0)).await;
        settle(&mut p).await;
        assert!(p.app.list.as_ref().is_none_or(|l| l.entries.is_empty()) && p.app.current.is_none(), "keine falschen");
        use crate::diagnose::ereignis::{AbsageGrund, AbsageWo};
        assert_eq!(crate::diagnose::ABSAGEN.with(|a| a.borrow().clone()), [(AbsageWo::Alben, AbsageGrund::NochNichtDa)]);
        let gemeldet = |p: &Play| {
            assert_eq!((p.app.screen, p.app.popups.lock().unwrap().pop().as_deref()), (Screen::Home, Some(NOCH_NICHT_ALLE)), "keine leere Seite");
        };
        gemeldet(&p);
        // noch einmal, und nach dem Neuladen: jedes Mal der Satz, und bis dahin Punkte statt einer leeren Seite
        for neu in [false, true, false] {
            if neu {
                p.app.artist_albums.clear();
                p.app.alben_unfertig.clear();
                p.app.reload().await;
            }
            p.app.on_command(Command::OpenHome(0)).await;
            let laedt = p.app.ui.gesendet.lock().unwrap().iter().rev().find_map(|m| if let UiMsg::List { loading, .. } = m { Some(*loading) } else { None });
            assert_eq!(laedt, Some(true));
            settle(&mut p).await;
            gemeldet(&p);
        }
        // „Abspielen“ am Handy: derselbe Satz
        let (tx, rx) = tokio::sync::oneshot::channel();
        p.app.on_remote(Remote::PlayAnswer("k1".into(), tx)).await;
        assert_eq!(rx.await.unwrap(), Err("Die Box holt die Alben noch. Versuch es morgen noch einmal.".into()));
        assert!(p.app.current.is_none() && p.app.pending_play.is_none());
        nachlesen(&mut p).await;
        p.app.go(Screen::Home);
        p.app.on_command(Command::OpenHome(0)).await;
        assert_eq!(titles(&p), ["Folge 1: Der Test", "Folge 2: Der Test", "Folge 3: Der Test"]);
    }

    #[tokio::test]
    async fn search_word_opens_albums() {
        let mut p = play("suchkachel", SearchConfig::default());
        let tile = TILE.replace("spotify:artist:Artist1", "spotify:search:Erfundene%20Bande");
        std::fs::write(p.app.config.media_file(), format!(r#"{{"items":[{tile}]}}"#)).unwrap();
        p.app.reload().await;
        p.app.on_command(Command::OpenHome(0)).await;
        settle(&mut p).await;
        assert_eq!((p.app.screen, titles(&p).len()), (Screen::List, 10));
        nachlesen(&mut p).await;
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
