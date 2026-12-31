//! Titel einer eigenen Playlist umsortieren, mit dem Finger in der Titelliste (Wunsch 24.12.2026). Dieselbe Reihenfolge
//! gilt danach auch bei Spotify.
//!
//! Der laufende Titel spielt dabei ungestört weiter. Soloist kennt aber noch die alte Reihenfolge; deshalb startet die
//! Box die Playlist an der richtigen Stelle neu, sobald der Titel zu Ende ist oder das Kind weiterblättert.

use std::collections::VecDeque;

use super::*;
use crate::titel::{Playlist, Sortiert};

/// Eine Verschiebung, die Spotify noch nicht kennt
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Zug {
    von: u32,
    vor: u32,
}

/// Was gerade zu Spotify unterwegs ist (eins nach dem anderen, in der Reihenfolge des Kindes)
#[derive(Default)]
pub(super) struct Umzug {
    /// Playlist und wie sie bei Spotify wirklich steht
    bestaetigt: Option<(String, Playlist)>,
    pub(super) offen: VecDeque<Zug>,
    laeuft: bool,
    /// Dieser Titel soll laufen, sobald Spotify alles übernommen hat
    pub(super) danach: Option<usize>,
}

/// Sätze für das Kind: kurz, und die Box liest sie vor
const FOLGEN: &str = "Die Folgen bleiben, wie sie sind.\nSortieren kannst du deine eigenen Playlists.";
const ALBUM: &str = "Das Album bleibt, wie es ist.\nSortieren kannst du deine eigenen Playlists.";
const FREMD: &str = "Diese Playlist gehört jemand anderem.\nSortieren kannst du deine eigenen Playlists.";
const KACHELN: &str = "Hier bleibt alles, wie es ist.\nSortieren kannst du deine eigenen Playlists.";
const GEMISCHT: &str = "Gerade ist alles gemischt.\nMach zuerst den Zufall aus.";
const LAEDT: &str = "Einen Moment noch.\nDie Lieder werden gerade geholt.";
const UNFERTIG: &str = "Sortieren geht erst, wenn alle Lieder da sind.\nDas dauert noch.";
const RECHT: &str = "Das Sortieren ist noch nicht fertig eingerichtet.\nDas machen die Eltern.";
/// Nach [`crate::soloist::TIPP_MAX_MS`] kam Spotify nicht bei dem angetippten Lied an
pub(super) const NICHT_GESCHAFFT: &str = "Das Lied kommt gerade nicht.\nTipp es noch einmal an.";
const NICHT_DA: &str = "Dieses Lied ist nicht mehr in der Playlist.\nSuch dir ein anderes aus.";
const MISSLUNGEN: &str = "Das hat leider nicht geklappt.\nDie Lieder stehen wieder wie vorher.";

/// Danach springt die Box nicht mehr von selbst: Das Kind hört schon zu
const ANFANG_MAX: std::time::Duration = std::time::Duration::from_secs(10);

impl App {
    /// Hinweis, den die Box selbst vorliest (Kinder können ihn noch nicht lesen)
    pub(super) fn hinweis(&mut self, text: &str) {
        #[cfg(test)]
        self.popups.lock().expect("popups").push(text.to_string());
        self.ui.send(UiMsg::Popup(Some(text.to_string())));
        self.hinweis_vorlesen(text);
    }

    pub(super) fn hinweis_vorlesen(&mut self, text: &str) {
        if self.config.speech.hint {
            self.speak(ansagen::Kind::Hint, text.replace('\n', " "));
        }
    }

    /// Warum sich die laufende Liste nicht sortieren lässt (None: es geht)
    fn sortieren_verboten(&self) -> Option<&'static str> {
        let uri = self.titel.uri.as_str();
        if !self.current.as_ref().is_some_and(|c| c.list) || crate::titel::playlist_id(uri).is_none() {
            return Some(ALBUM);
        }
        // (die vorige Playlist ist noch unterwegs zu Spotify)
        if !self.umzug.offen.is_empty() && self.umzug.bestaetigt.as_ref().map(|b| b.0.as_str()) != crate::titel::playlist_id(uri) {
            return Some(LAEDT);
        }
        match &self.titel.playlist {
            None if self.titel.laedt => Some(LAEDT),
            // (geändert und noch nicht ganz gelesen: Die gezeigten Titel stehen bei Spotify vielleicht anders)
            Some(p) if p.eigen && self.titel.unklar => Some(if self.suche.playlist_unfertig(crate::titel::playlist_id(uri).unwrap_or_default()) { UNFERTIG } else { LAEDT }),
            Some(p) if p.eigen => {
                if self.shuffle {
                    Some(GEMISCHT)
                } else if !self.suche.darf_sortieren() {
                    Some(RECHT)
                } else if self.titelliste(true).0 != p.namen() {
                    // (Soloist kennt schon mehr Titel als die gemerkte Liste: Die neue ist gleich da)
                    Some(LAEDT)
                } else {
                    None
                }
            }
            _ => Some(FREMD),
        }
    }

    /// Die eigene Playlist steht bei Soloist noch in einer anderen Reihenfolge als bei Spotify
    pub(super) fn soloist_haengt_nach(&self) -> bool {
        let (t, da) = (&self.titel, &self.now.tracks);
        t.playlist.as_ref().is_some_and(|p| p.eigen) && !t.gemischt && da.len() == t.alle.len() && !da.iter().any(String::is_empty) && *da != t.alle
    }

    /// Die eigene Playlist wurde gerade angetippt: Es beginnt mit dem Lied, das oben steht. Kennt Soloist noch die alte
    /// Reihenfolge, fängt er mit deren erstem an; dann springt die Box
    pub(super) fn anfang_pruefen(&mut self) {
        let Some((n, seit)) = self.titel.anfang else { return };
        let (t, now) = (&self.titel, &self.now);
        if seit.elapsed() > ANFANG_MAX || t.sortiert.is_some() || t.gemischt {
            self.titel.anfang = None;
            return;
        }
        let sicher = !t.laedt && !t.unklar && t.playlist.as_ref().is_some_and(|p| p.eigen) && self.umzug.offen.is_empty();
        if !sicher || now.status != Status::Playing || now.mischt_vielleicht || now.title.is_empty() {
            return;
        }
        // (steht Soloist schon beim nächsten, hat er richtig begonnen oder jemand hat geblättert)
        let Some(soll) = t.alle.get(n).filter(|_| now.track_index == Some(n as u32)) else { return };
        if now.title == *soll {
            self.titel.anfang = None;
        } else if let Some(dort) = now.tracks.iter().position(|t| t == soll) {
            log::info!("Spotify begann mit einem anderen Lied als dem gewählten, springe dorthin");
            self.titel.anfang = None;
            self.spotify.send(SpotifyCmd::Track(dort as u32));
        }
    }

    /// Ein Titel lange gedrückt
    pub(super) fn titel_gehalten(&mut self) {
        if !self.kind_darf(self.config.search.playlist_sort) {
            return;
        }
        match self.sortieren_verboten() {
            Some(text) => self.hinweis(text),
            None => self.ui.send(UiMsg::TrackSorting(true)),
        }
    }

    /// Ein Cover in einer Albumliste oder bei den Folgen lange gedrückt: Dort lässt sich nichts sortieren
    pub(super) fn liste_gehalten(&mut self) {
        if !self.kind_darf(self.config.search.playlist_sort) {
            return;
        }
        let folgen = self.list.as_ref().is_some_and(|l| l.entries.iter().any(|e| matches!(e, Entry::Episode(..))));
        self.hinweis(if folgen { FOLGEN } else { KACHELN });
    }

    /// Die Box hat an der laufenden Playlist inzwischen etwas geändert (Lied dazu oder heraus): wie sie jetzt aussieht
    pub(super) fn playlist_geaendert(&self) -> Option<Playlist> {
        let gezeigt = self.titel.playlist.as_ref().filter(|_| self.umzug.offen.is_empty())?;
        let karte = crate::titel::playlist_gemerkt(&self.config.cache_dir, crate::titel::playlist_id(&self.titel.uri)?)?;
        (!karte.lieder.is_empty() && karte.namen() != gezeigt.namen()).then_some(karte)
    }

    /// Ab jetzt zeigt und zählt die Box diese Liste
    pub(super) fn playlist_gilt(&mut self, p: Playlist) {
        self.titel.alle = p.namen();
        self.titel.playlist = Some(p);
        (self.titel.soloist, self.titel.gesamt) = (None, None);
    }

    /// Losgelassen: Titel `von` steht jetzt an Stelle `nach`
    pub(super) fn titel_verschieben(&mut self, von: usize, nach: usize) {
        if !self.kind_darf(self.config.search.playlist_sort) || self.sortieren_verboten().is_some() {
            self.ui.send(UiMsg::TrackSorting(false));
            return self.push_now();
        }
        let (gezeigt, mut stelle) = self.titelliste(true);
        let (mut von, mut nach) = (von, nach);
        // (Spotify zählt nach der jetzigen Playlist, nicht nach der, die beim Antippen darin stand)
        if let Some(neu) = self.playlist_geaendert() {
            let namen = neu.namen();
            let dort = |n| crate::titel::umrechnen(&gezeigt, n, &namen);
            // (an der Stelle stand ein Lied, das es nicht mehr gibt: hinter das davor)
            let davor = || (0..nach).rev().find_map(&dort);
            let ziel = dort(nach).unwrap_or_else(|| davor().map_or(0, |i| if von > nach { i + 1 } else { i }));
            let (jetzt, v) = (dort(stelle), dort(von));
            if let Some(jetzt) = jetzt {
                stelle = jetzt;
                self.titel.sortiert = Some(Sortiert { stelle, titel: self.now.title.clone() });
                self.playlist_gilt(neu);
            }
            let (Some(_), Some(v)) = (jetzt, v) else {
                self.ui.send(UiMsg::TrackSorting(false));
                self.hinweis(LAEDT);
                return self.push_now();
            };
            (von, nach) = (v, ziel);
        }
        let Some(p) = &mut self.titel.playlist else { return };
        let vorher = p.clone();
        let Some((start, vor)) = p.verschieben(von, nach) else { return self.push_now() };
        self.titel.alle = p.namen();
        let s = self.titel.sortiert.get_or_insert_with(|| Sortiert { stelle, titel: self.now.title.clone() });
        s.mitgehen(von, nach);
        // (ein Titel, der noch auf Spotify wartet, wandert mit)
        if let Some(d) = self.umzug.danach.take() {
            let mut ziel = Sortiert { stelle: d, titel: String::new() };
            ziel.mitgehen(von, nach);
            self.umzug.danach = Some(ziel.stelle);
        }
        if !self.umzug.laeuft && self.umzug.offen.is_empty() {
            let id = crate::titel::playlist_id(&self.titel.uri).unwrap_or_default().to_string();
            self.umzug.bestaetigt = Some((id, vorher));
        }
        self.umzug.offen.push_back(Zug { von: start, vor });
        self.push_now();
        self.umzug_weiter();
    }

    fn umzug_weiter(&mut self) {
        if self.umzug.laeuft {
            return;
        }
        let Some((id, p)) = &self.umzug.bestaetigt else { return };
        let Some(zug) = self.umzug.offen.front().cloned() else { return };
        self.umzug.laeuft = true;
        let (id, stand, suche, tx) = (id.clone(), p.stand.clone(), self.suche.clone(), self.internal.clone());
        tokio::spawn(async move {
            let r = suche.umsortieren(&id, zug.von, zug.vor, &stand).await;
            let _ = tx.send(Internal::Umsortiert(r));
        });
    }

    /// Spotify hat geantwortet
    pub(super) fn umsortiert(&mut self, r: Result<String, crate::suche::Fehler>) {
        self.umzug.laeuft = false;
        let Some(zug) = self.umzug.offen.pop_front() else { return };
        let Some((id, p)) = &mut self.umzug.bestaetigt else { return };
        let hier = crate::titel::playlist_id(&self.titel.uri) == Some(id.as_str());
        match r {
            Ok(stand) => {
                p.nachziehen(zug.von, zug.vor);
                p.stand = stand;
                p.geprueft = crate::state::now_secs();
                // (inzwischen kam ein Lied dazu oder weg: Das steht schon auf der Karte und bleibt)
                match crate::titel::playlist_gemerkt(&self.config.cache_dir, id).filter(|k| k.lieder.len() != p.lieder.len()) {
                    Some(mut karte) => {
                        karte.nachziehen(zug.von, zug.vor);
                        crate::titel::playlist_merken(&self.config.cache_dir, id, &karte);
                    }
                    // (keine mehr da: Dann war nicht zu erkennen, was herausgenommen wurde. Neu lesen statt die alte merken)
                    None if crate::titel::playlist_gemerkt(&self.config.cache_dir, id).is_none() => {}
                    None => crate::titel::playlist_merken(&self.config.cache_dir, id, p),
                }
                if !self.umzug.offen.is_empty() {
                    return self.umzug_weiter();
                }
                if hier {
                    self.titel.alle = p.namen();
                    self.titel.playlist = Some(p.clone());
                    if let Some(n) = self.umzug.danach.take() {
                        self.ab_titel(n);
                    }
                }
            }
            Err(e) => {
                log::warn!("Playlist umsortieren: {}", e.text());
                let p = p.clone();
                let danach = self.umzug.danach.and_then(|n| self.titel.alle.get(n)).cloned();
                self.umzug = Umzug::default();
                let grund = if matches!(e, crate::suche::Fehler::Gesperrt | crate::suche::Fehler::Spaeter) { AbsageGrund::SpotifyPause } else { AbsageGrund::GingNicht };
                diagnose::absage(AbsageWo::Sortieren, grund);
                if hier {
                    // Zurück auf das, was bei Spotify steht; der laufende Titel behält seinen Platz dort
                    let platz = self.titel.sortiert.as_ref().and_then(|s| p.lieder.iter().position(|l| l.name == s.titel));
                    self.titel.alle = p.namen();
                    self.titel.playlist = Some(p);
                    if let (Some(s), Some(n)) = (&mut self.titel.sortiert, platz) {
                        s.stelle = n;
                    }
                    self.ui.send(UiMsg::TrackSorting(false));
                    self.hinweis(MISSLUNGEN);
                    self.push_now();
                    // (das Kind wartet auf einen Titel, oder der vorige ist inzwischen aus)
                    if let Some(n) = danach.and_then(|name| self.titel.alle.iter().position(|t| *t == name)) {
                        self.ab_titel(n);
                    }
                }
            }
        }
    }

    /// Umsortiert, und Soloist spielt noch in der alten Reihenfolge: die Playlist an dieser Stelle neu starten (sobald
    /// Spotify die neue Reihenfolge kennt)
    pub(super) fn ab_titel(&mut self, n: usize) {
        if n >= self.titel.alle.len() {
            return;
        }
        if !self.umzug.offen.is_empty() {
            self.umzug.danach = Some(n);
            return;
        }
        // (Soloist liest sie dabei neu: Es zählt, was jetzt darin steht. Ist gerade dieses Lied weg, kommt das nächste)
        let mut n = n;
        if let Some(neu) = self.playlist_geaendert() {
            let (alle, namen) = (&self.titel.alle, neu.namen());
            n = (n..alle.len()).find_map(|i| crate::titel::umrechnen(alle, i, &namen)).unwrap_or(namen.len() - 1);
            self.playlist_gilt(neu);
        }
        self.titel.sortiert = None;
        self.titel.gemischt = false;
        // (am Handy kann sie sich eben geändert haben: Gemeint ist das Lied, nicht die Zeile)
        let (uri, track) = (self.titel.uri.clone(), n as u32);
        self.spotify.send(match self.titel.alle.get(n).filter(|t| !t.is_empty()).cloned() {
            Some(name) => SpotifyCmd::Weiter { uri, track, position_ms: 0, lied: crate::titel::Platz { kennung: self.kennung_von(n, &name), name } },
            None => SpotifyCmd::Play { uri, track, position_ms: 0, shuffle: false },
        });
    }

    /// Weiter (`true`) oder zurück, vom Display, der Eltern-App oder Home Assistant
    pub(super) fn blaettern(&mut self, weiter: bool) {
        self.titel.anfang = None;
        if !self.current.as_ref().is_some_and(|c| c.engine == EngineKind::Spotify) {
            return;
        }
        match self.titel.sortiert.as_ref().map(|s| s.stelle) {
            None => self.spotify.send(if weiter { SpotifyCmd::Next } else { SpotifyCmd::Prev }),
            Some(n) if weiter => self.ab_titel(n + 1),
            // (wie bei Spotify: mitten im Titel zuerst an seinen Anfang)
            Some(n) if n == 0 || self.position_now() > 3_000 => self.spotify.send(SpotifyCmd::Seek(0)),
            Some(n) => self.ab_titel(n - 1),
        }
    }

    /// Läuft das letzte Lied der Reihenfolge, die Soloist noch hat? (kamen inzwischen Lieder dazu, ist sie kürzer als unsere)
    pub(super) fn letzter_der_alten(&self) -> bool {
        let (seine, unsere) = (self.now.tracks.len(), self.titel.alle.len());
        self.now.track_index.is_some_and(|i| i as usize + 1 >= if seine > 0 { seine.min(unsere) } else { unsere })
    }

    /// Soloist ist nach dem Sortieren von selbst weitergegangen, in der alten Reihenfolge. Ergebnis: Darum hat sich die
    /// Box gekümmert, die Meldung zählt nicht
    pub(super) fn nach_sortieren(&mut self, neu: &NowPlaying) -> bool {
        let Some(s) = &self.titel.sortiert else { return false };
        let gewechselt = !neu.title.is_empty() && neu.title != s.titel;
        // (der letzte der alten Reihenfolge ist aus: Soloist hält an, in der neuen kommt aber noch etwas)
        let alter_letzter = self.letzter_der_alten();
        let zu_ende = (self.now.status == Status::Playing || self.am_schluss.is_some())
            && matches!(neu.status, Status::Paused | Status::Idle)
            && alter_letzter
            && self.now.duration_ms > 0
            && self.position_now() + AUSGEHOERT_MS >= self.now.duration_ms;
        if !gewechselt && !zu_ende {
            return false;
        }
        if self.umzug.danach.is_some() {
            return true;
        }
        let n = s.stelle + 1;
        if self.playtime.track_ended(false).is_some() {
            self.stop_remote();
        } else if n < self.titel.alle.len() {
            self.ab_titel(n);
            if self.umzug.danach.is_some() {
                // (Spotify braucht noch einen Moment: bis dahin still, nicht der falsche Titel)
                self.spotify.send(SpotifyCmd::Pause);
            }
        } else {
            // Der letzte Titel der neuen Reihenfolge ist aus: beim nächsten Mal von vorn
            let id = self.current.as_ref().map(|c| c.item.clone());
            diagnose::bedient(Grund::Ende);
            self.now.status = Status::Idle;
            self.stop_remote();
            if let Some(id) = id {
                self.state.resume.remove(&id);
                self.save_state();
            }
        }
        true
    }

    /// Die Titel einer Playlist: gemerkt sofort, und nebenbei nachsehen, ob sie noch stimmen
    pub(super) fn playlist_holen(&mut self, uri: &str, id: &str) {
        let alt = crate::titel::playlist_gemerkt(&self.config.cache_dir, id);
        let frisch = self.titel.lange_holen(&self.config.cache_dir, id);
        if let Some(p) = &alt {
            self.titel.alle = p.namen();
            self.titel.playlist = alt.clone();
            // (geändert und noch nicht ganz gelesen: Die alte Zahl stimmt nicht mehr)
            self.titel.unklar = self.suche.playlist_unfertig(id);
            let frisch = p.frisch(crate::state::now_secs());
            if frisch && p.eigen {
                return;
            }
            if frisch {
                return self.oeffentlich_nachsehen(uri, id);
            }
            // (bis Spotify sie bestätigt, kann sie sich geändert haben)
            self.titel.unklar = true;
        } else if self.titel.gesamt.is_some() {
            // (lang und fremd: was auf der Karte steht, gleich zeigen, gleich wie alt)
            self.titel.unklar = !self.config.simulate;
            if frisch {
                return self.oeffentlich_nachsehen(uri, id);
            }
        } else {
            self.titel.laedt = true;
        }
        let (suche, tx, uri, id) = (self.suche.clone(), self.internal.clone(), uri.to_string(), id.to_string());
        tokio::spawn(async move {
            let p = tokio::time::timeout(Duration::from_secs(20), suche.playlist_titel(&id, alt)).await.unwrap_or(None);
            let _ = tx.send(Internal::PlaylistGeladen { uri, playlist: p });
        });
    }

    /// Eine fremde Playlist, erst neulich bestätigt: bei jedem Start nur auf der öffentlichen Seite nachsehen (das zählt nicht zu
    /// den Anfragen, die Spotify bremst)
    fn oeffentlich_nachsehen(&self, uri: &str, id: &str) {
        let (http, cache, tx, uri, id) = (self.http.clone(), self.config.cache_dir.clone(), self.internal.clone(), uri.to_string(), id.to_string());
        tokio::spawn(async move {
            let p = crate::titel::fremde_playlist(&http, &cache, &id).await;
            if let Some(p) = &p {
                crate::titel::playlist_merken(&cache, &id, p);
            }
            let _ = tx.send(Internal::PlaylistGeladen { uri, playlist: p });
        });
    }

    /// Das angetippte Lied gibt es nicht mehr: es sagen und die Liste neu holen
    pub(super) fn lied_nicht_mehr_da(&mut self) {
        self.hinweis(NICHT_DA);
        let uri = self.titel.uri.clone();
        let Some(id) = crate::titel::playlist_id(&uri).map(str::to_string) else { return };
        let alt = crate::titel::playlist_gemerkt(&self.config.cache_dir, &id);
        let (suche, tx) = (self.suche.clone(), self.internal.clone());
        tokio::spawn(async move {
            let p = tokio::time::timeout(Duration::from_secs(20), suche.playlist_titel(&id, alt)).await.unwrap_or(None);
            let _ = tx.send(Internal::PlaylistGeladen { uri, playlist: p });
        });
    }

    pub(super) fn playlist_geladen(&mut self, uri: &str, p: Option<Playlist>) {
        // (hat das Kind inzwischen sortiert, ist diese Antwort schon veraltet)
        if self.titel.uri != uri || self.titel.sortiert.is_some() || !self.umzug.offen.is_empty() {
            return;
        }
        self.titel.laedt = false;
        // (geändert und noch nicht ganz gelesen: Die gemerkten Titel zeigen, aber ihre Zahl stimmt nicht mehr)
        let id = crate::titel::playlist_id(uri).unwrap_or_default();
        let unfertig = self.suche.playlist_unfertig(id);
        // (inzwischen kann der Hintergrund fertig geworden sein)
        match p.or_else(|| if unfertig { None } else { crate::titel::playlist_gemerkt(&self.config.cache_dir, id).filter(|k| self.titel.playlist.as_ref() != Some(k)) }) {
            Some(p) => {
                (self.titel.unklar, self.titel.gesamt) = (false, None);
                // (was Soloist nachweislich spielt, gilt bis zum nächsten Antippen)
                let bleibt = self.titel.soloist.is_some_and(|sicher| if sicher { p.lieder.len() != self.titel.alle.len() } else { p.lieder.len() < self.titel.alle.len() });
                if !bleibt {
                    self.titel.alle = p.namen();
                    self.titel.soloist = None;
                }
                self.titel.playlist = Some(p);
            }
            None => {
                let lang_frisch = self.titel.lange_holen(&self.config.cache_dir, id);
                let leer = self.titel.alle.is_empty();
                let frisch = self.titel.playlist.as_ref().is_some_and(|p| p.frisch(crate::state::now_secs()));
                self.titel.unklar = unfertig || if leer { !self.config.simulate } else { !frisch };
                if unfertig || leer && self.titel.unklar && !lang_frisch {
                    self.titel_nachholen();
                }
            }
        }
        self.playlist_abgleichen();
        self.push_now();
    }
}

#[cfg(test)]
mod tests;
