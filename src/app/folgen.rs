//! Podcasts und ARD-Sendungen am Display: wie weit jede Folge gehört ist, welche neu sind, welche die Eltern
//! zeigen lassen (wie `episode-state.ts` und `episode-pick.ts` im Fork).

use super::*;
use crate::state::EpisodeMark;

/// So viele Folgen merkt sich die Box höchstens
const MAX_MARKS: usize = 3000;

impl App {
    /// Gehörter Teil (0…1) und „zu Ende gehört“ für das Display
    pub(super) fn episode_progress(&self, item: &str, episode: &Episode) -> (f32, bool) {
        if !self.config.display.episode_progress {
            return (0.0, false);
        }
        let Some(m) = self.state.episodes.get(&State::episode_key(item, &episode.id)) else { return (0.0, false) };
        let total = if m.duration_ms > 0 { m.duration_ms } else { episode.duration * 1000 };
        if m.done || total == 0 {
            return (0.0, m.done);
        }
        ((m.position_ms as f32 / total as f32).clamp(0.02, 1.0), false)
    }

    /// Hier geht die Folge weiter (0: von vorn), aus der Folgenliste
    #[cfg(test)]
    pub(super) fn episode_start(&self, item: &str, episode: &str) -> u64 {
        self.episode_start_with(item, episode, false)
    }

    /// `weiterhoeren`: aus „Weiterhören“ geöffnet. Dort steht die Folge mit Balken, also geht sie auch immer an der
    /// Stelle weiter; der Schalter „An der letzten Stelle weiterhören“ (und wie lange gemerkt) gilt nur für die Folgenliste.
    pub(super) fn episode_start_with(&self, item: &str, episode: &str, weiterhoeren: bool) -> u64 {
        let d = &self.config.display;
        if !d.episode_resume && !weiterhoeren {
            return 0;
        }
        let Some(m) = self.state.episodes.get(&State::episode_key(item, episode)) else { return 0 };
        let old = !weiterhoeren && d.episode_days > 0 && crate::state::now_secs().saturating_sub(m.updated) > u64::from(d.episode_days) * 86_400;
        // Wie die MuPiBox: kaum angehört (höchstens 10 s) oder fast fertig (unter 30 s übrig) beginnt von vorn
        let kaum = m.position_ms <= 10_000;
        let fast_fertig = m.duration_ms > 0 && m.position_ms + 30_000 > m.duration_ms;
        // (3 Sekunden vorher, damit man wieder hineinfindet)
        if m.done || old || kaum || fast_fertig { 0 } else { m.position_ms.saturating_sub(3000) }
    }

    pub(super) fn mark_episode(&mut self, item: &str, episode: &str, position_ms: u64, duration_ms: u64, done: bool) {
        // in den letzten 30 Sekunden (Abspann) gilt die Folge schon als gehört
        let done = done || (duration_ms > 60_000 && position_ms + 30_000 >= duration_ms);
        let key = State::episode_key(item, episode);
        self.state.episodes.insert(key, EpisodeMark { position_ms, duration_ms, done, updated: crate::state::now_secs() });
        if self.state.episodes.len() > MAX_MARKS {
            let oldest = self.state.episodes.iter().min_by_key(|(_, m)| m.updated).map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                self.state.episodes.remove(&k);
            }
        }
    }

    /// Ab wann neue Folgen dieses Eintrags zählen: seit die Box ihn zum ersten Mal geladen hat
    pub(super) fn show_seen(&mut self, item: &str) {
        if !self.state.shows_since.contains_key(item) {
            self.state.shows_since.insert(item.to_string(), crate::state::now_secs());
            self.save_state();
        }
    }

    /// Neu: nach dem Hinzufügen erschienen, höchstens so alt wie eingestellt, noch nicht angespielt
    pub(super) fn episode_is_new(&self, item: &str, episode: &Episode) -> bool {
        let d = &self.config.display;
        if !d.episode_new || episode.published == 0 {
            return false;
        }
        let since = self.state.shows_since.get(item).copied().unwrap_or(u64::MAX);
        let oldest = crate::state::now_secs().saturating_sub(u64::from(d.episode_new_days) * 86_400);
        episode.published > since && episode.published > oldest && !self.state.episodes.contains_key(&State::episode_key(item, &episode.id))
    }

    /// Hat einer der Einträge eine neue Folge (unter denen, die gezeigt werden)?
    pub(super) fn has_new_episode(&self, items: &[String]) -> bool {
        self.config.display.episode_new
            && items.iter().any(|id| {
                let Some(Some(show)) = self.shows.get(id) else { return false };
                self.shown_episodes(id).into_iter().any(|i| self.episode_is_new(id, &show.episodes[i]))
            })
    }

    /// Die neueste der Folgen, die das Display zeigt
    pub(super) fn newest_shown(&self, item: &str) -> Option<Episode> {
        let Some(Some(show)) = self.shows.get(item) else { return None };
        self.shown_episodes(item).into_iter().min().map(|i| show.episodes[i].clone())
    }

    /// Nummern der Folgen, die das Display zeigt: die Auswahl der Eltern in ihrer Reihenfolge
    pub(super) fn shown_episodes(&self, item: &str) -> Vec<usize> {
        let Some(Some(show)) = self.shows.get(item) else { return Vec::new() };
        let options = self.media.item(item).map(|i| i.options.clone()).unwrap_or_default();
        let mut picked: Vec<usize> = options.pick_range(show.episodes.len()).collect();
        // Ohne Internet nur die Folgen auf der Karte (gibt es keine: alle, wie sonst)
        let offline = show.gemerkt || (!self.config.simulate && self.settings.net_known && self.settings.net.ip.is_empty());
        if offline {
            let da: Vec<usize> = (0..show.episodes.len()).filter(|i| self.suche.offline.datei(&show.episodes[*i].url).is_some()).collect();
            if !da.is_empty() {
                picked = da;
            }
        }
        match options.sorting.as_str() {
            "old" => picked.reverse(),
            "az" => picked.sort_by_cached_key(|i| crate::media::sort_key(&show.episodes[*i].title)),
            "za" => {
                picked.sort_by_cached_key(|i| crate::media::sort_key(&show.episodes[*i].title));
                picked.reverse();
            }
            _ => {}
        }
        picked
    }
}
