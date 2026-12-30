//! Etwas aus der Spotify-App auf dem Handy gestartet (Rückmeldung 28.12.2026): Die Box zeigt, was wirklich läuft, zählt
//! die Spielzeit und spielt immer nur eines. Dafür fragt sie Spotify nichts zusätzlich, alles kommt von Soloist.

use super::*;
use crate::soloist::{gleiche_adresse, ist_liste};
use crate::titel::Titel;

/// Zeile über dem Lied, wenn es nichts aus der Bibliothek ist
const VOM_HANDY: &str = "Vom Handy gestartet";
/// So lange nach einem Tipp auf der Box (oder dem Ende) können noch Meldungen von vorher unterwegs sein
const NACHZUEGLER: Duration = Duration::from_secs(2);
/// Kam ein Titelwechsel so kurz vor der Nachricht, dass etwas anderes läuft, gehörte er schon dazu
const GEHOERT_DAZU: Duration = Duration::from_secs(5);

impl App {
    /// Vor dem Sichern der neuen Stelle: die alte behalten, falls der neue Titel gar nicht zu diesem Eintrag gehört
    pub(super) fn stelle_behalten(&mut self) {
        let Some(c) = self.current.as_ref().filter(|c| c.engine == EngineKind::Spotify) else { return };
        if self.stelle_davor.as_ref().is_none_or(|(t, id, _)| t.elapsed() >= GEHOERT_DAZU || *id != c.item) {
            self.stelle_davor = Some((Instant::now(), c.item.clone(), self.state.resume.get(&c.item).cloned()));
        }
    }

    /// Eine Meldung von Spotify, das am Handy gestartet wurde. Ergebnis: Sie zählt nicht
    pub(super) fn vom_handy(&mut self, now: &NowPlaying) -> bool {
        let spotify = self.current.as_ref().is_some_and(|c| c.engine == EngineKind::Spotify);
        let Some(uri) = &now.fremd else {
            if spotify {
                self.fremd = None;
            }
            return false;
        };
        if self.selbst.is_some_and(|t| t.elapsed() < NACHZUEGLER) {
            return true;
        }
        if spotify && self.fremd.as_ref() == Some(uri) {
            return false;
        }
        // (steht nur im Handy bereit, hier spielt etwas anderes oder nichts)
        if now.status != Status::Playing && !spotify {
            return true;
        }
        if self.playtime_refuses() || self.shutting_down {
            log::info!("Vom Handy gestartet, aber die Spielzeit ist um");
            self.spotify.send(SpotifyCmd::Pause);
            return true;
        }
        let eintrag = self.media.items.iter().find(|i| matches!(&i.source, Source::Spotify { uri: u } if gleiche_adresse(u, uri))).cloned();
        let schon = |c: &Current| c.engine == EngineKind::Spotify && c.episode.is_none() && eintrag.as_ref().is_some_and(|i| i.id == c.item);
        diagnose::ereignis(diagnose::ereignis::Ereignis::VomHandy { adresse: !uri.is_empty(), eintrag: eintrag.is_some() });
        self.fremd = Some(uri.clone());
        if self.current.as_ref().is_some_and(schon) {
            return false;
        }
        // Die Stelle im bisherigen Eintrag: Kam der Titelwechsel vor dieser Nachricht, gilt die von davor
        match self.stelle_davor.take().filter(|(t, id, _)| t.elapsed() < GEHOERT_DAZU && self.current.as_ref().is_some_and(|c| c.item == *id)) {
            Some((_, id, Some(r))) => _ = self.state.resume.insert(id, r),
            Some((_, id, None)) => _ = self.state.resume.remove(&id),
            None => self.save_progress(false),
        }
        self.save_state();
        if self.current.as_ref().is_some_and(|c| c.engine == EngineKind::Mpv) {
            self.mpv.send(MpvCmd::Stop);
        }
        self.speech_leaves_music();
        self.shuffle = now.zufall.unwrap_or(false);
        self.titel_melden();
        self.titel = Titel { uri: uri.clone(), gemischt: self.shuffle, unklar: true, ..Titel::default() };
        self.umzug.danach = None;
        // (nur was schon auf der Karte liegt)
        if let Some(alle) = crate::titel::album_id(uri).and_then(|id| crate::titel::gemerkt(&self.config.cache_dir, id)) {
            (self.titel.alle, self.titel.unklar) = (alle, false);
        } else if let Some(id) = crate::titel::playlist_id(uri) {
            self.titel.lange_holen(&self.config.cache_dir, id);
            if let Some(p) = crate::titel::playlist_gemerkt(&self.config.cache_dir, id) {
                self.titel.alle = p.namen();
                self.titel.playlist = Some(p);
            }
        }
        let name = if eintrag.is_none() { VOM_HANDY.to_string() } else { String::new() };
        let current = Current { item: eintrag.map(|i| i.id).unwrap_or_default(), engine: EngineKind::Spotify, episode: None, show_title: name, live: false, list: ist_liste(uri) };
        if let Some((title, artist)) = self.history_names(&current) {
            self.history.started(&today(), &current.item, &title, &artist);
        }
        self.current = Some(current);
        self.now = NowPlaying { status: Status::Loading, ..NowPlaying::default() };
        (self.now_at, self.last_save) = (Instant::now(), Instant::now());
        (self.beginnt, self.von_hand, self.am_schluss) = (None, false, None);
        self.player_back = Screen::Home;
        // (nicht mitten in den Einstellungen oder beim Tippen in der Suche)
        if matches!(self.screen, Screen::Home | Screen::List | Screen::Resume) && !self.playtime.locked(chrono::Local::now().timestamp()) {
            self.go(Screen::Player);
        }
        false
    }

    /// Am Handy wurde „Zufall“ umgestellt: wie der Knopf im Player, nur bleibt die Einstellung am Eintrag, wie sie ist
    pub(super) fn zufall_vom_handy(&mut self, an: bool) {
        if self.shuffle == an || !self.current.as_ref().is_some_and(|c| c.engine == EngineKind::Spotify && c.list) {
            return;
        }
        self.shuffle = an;
        self.titel.gemischt = true;
        self.titel.anfang = None;
        (self.titel.sortiert, self.umzug.danach) = (None, None);
    }
}

#[cfg(test)]
mod tests;
