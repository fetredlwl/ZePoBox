//! Was die Box von sich aus sagt: vorgelesene Namen, Durchsagen der Eltern und die automatischen Ansagen
//! (Restzeit, Beginn einer Ruhezeit, Ende des Schlaftimers). Die Musik wird solange leiser oder hält an.

use super::*;

/// Was gesagt wird
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Name eines Covers am Display
    Name,
    /// Durchsage der Eltern oder aus Home Assistant
    Parents,
    /// Restzeit, Ruhezeit
    Auto,
    /// Ende des Schlaftimers: ohne Gong, die Musik nur leiser
    SleepEnd,
    /// Satz zu einem Hinweis am Display („Hol bitte Mama oder Papa“): ohne Gong
    Hint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Music {
    Ducked,
    /// Angehalten: dieser Eintrag geht danach weiter
    Paused,
}

#[derive(Default)]
pub(super) struct Speech {
    /// So viele Ansagen stehen noch aus
    pub(super) pending: u32,
    music: Option<Music>,
    /// Schon gesagt: Restzeit, Ruhezeit, Schlaftimer
    rest_said: bool,
    in_quiet: Option<bool>,
    sleep_until: Option<Instant>,
}

impl App {
    pub(super) fn speak(&mut self, kind: Kind, text: String) {
        let c = self.config.speech.clone();
        if !c.on || text.is_empty() {
            return;
        }
        let playing = self.current.is_some() && self.now.status == Status::Playing;
        // (blendet die Box gerade aus, bleibt die Musik, wie sie ist)
        let fading = self.pt_fade.is_some() || self.sleep.as_ref().is_some_and(|s| s.fade_from.is_some());
        if playing && !fading && self.speech.music.is_none() {
            let pause = match kind {
                Kind::Name => c.names_music == "pause",
                Kind::Parents | Kind::Auto | Kind::Hint => c.announce_pause,
                Kind::SleepEnd => false,
            };
            if pause {
                self.pause_engine();
                self.speech.music = Some(Music::Paused);
            } else if kind != Kind::Name || c.names_music == "duck" {
                self.duck(true);
                self.speech.music = Some(Music::Ducked);
            }
        }
        self.speech.pending += 1;
        let gong = c.gong && matches!(kind, Kind::Parents | Kind::Auto);
        // Was erst viel später dran wäre, passt nicht mehr zu dem, was gerade zu sehen ist
        use crate::sprache::Gilt;
        let gilt = match kind {
            Kind::Name => Gilt::name(Duration::from_secs(3)),
            Kind::Hint => Gilt::hoechstens("Hinweis", Duration::from_secs(4)),
            Kind::Auto | Kind::SleepEnd => Gilt::hoechstens("automatisch", Duration::from_secs(20)),
            Kind::Parents => Gilt::immer("Durchsage"),
        };
        let (simulated, tx, http) = (self.config.simulate, self.internal.clone(), self.http.clone());
        tokio::spawn(async move {
            crate::sprache::say(&http, &text, gong, simulated, gilt).await;
            tokio::time::sleep(Duration::from_millis(400)).await;
            let _ = tx.send(Internal::Spoken);
        });
    }

    /// Eine Ansage ist zu Ende; nach der letzten kommt die Musik zurück
    pub(super) fn spoken(&mut self) {
        self.speech.pending = self.speech.pending.saturating_sub(1);
        if self.speech.pending > 0 {
            return;
        }
        self.abspieler_nachsehen();
        match self.speech.music.take() {
            Some(Music::Ducked) => self.duck(false),
            Some(Music::Paused) if self.now.status == Status::Paused && !self.playtime_refuses() => match self.current.as_ref().map(|c| c.engine) {
                Some(EngineKind::Spotify) => self.spotify.send(SpotifyCmd::Resume),
                Some(EngineKind::Mpv) => self.mpv.send(MpvCmd::Resume),
                None => {}
            },
            _ => {}
        }
    }

    /// Das Kind oder die Eltern haben inzwischen selbst etwas gewählt: nach der Ansage nicht von selbst weiter
    pub(super) fn speech_leaves_music(&mut self) {
        if self.speech.music == Some(Music::Paused) {
            self.speech.music = None;
        }
    }

    fn pause_engine(&mut self) {
        diagnose::bedient(Grund::Ansage);
        match self.current.as_ref().map(|c| c.engine) {
            Some(EngineKind::Spotify) => self.spotify.send(SpotifyCmd::Pause),
            Some(EngineKind::Mpv) => self.mpv.send(MpvCmd::Pause),
            None => {}
        }
    }

    fn duck(&mut self, on: bool) {
        self.spotify.send(SpotifyCmd::Duck(on));
        self.mpv.send(MpvCmd::Duck(on));
    }

    /// Jede Sekunde: ist eine automatische Ansage fällig?
    pub(super) fn speech_tick(&mut self) {
        let c = self.config.speech.clone();
        let playing = self.now.status == Status::Playing;
        let now = chrono::Local::now();
        let st = self.playtime.status(&now);
        if c.rest && c.on && st.limit_enabled && st.state == "normal" && playing {
            let left = st.remaining_seconds;
            if left > 0 && left <= u64::from(c.rest_minutes) * 60 {
                // (einmal; mit Bonus-Zeit oder am nächsten Tag ist wieder mehr übrig, dann noch einmal)
                if !self.speech.rest_said {
                    self.speech.rest_said = true;
                    self.speak(Kind::Auto, c.rest_text(((left + 30) / 60).max(1)));
                }
            } else if left > u64::from(c.rest_minutes) * 60 {
                self.speech.rest_said = false;
            }
        }
        let quiet = st.in_window;
        // (steht die Box beim Einschalten schon in der Ruhezeit, sagt sie nichts)
        if self.speech.in_quiet.replace(quiet) == Some(false) && quiet && c.bedtime && c.on && playing {
            self.speak(Kind::Auto, c.bedtime_text(st.quiet_label.trim()));
        }
        if let Some(until) = self.sleep.as_ref().map(|s| s.until) {
            let left = until.saturating_duration_since(Instant::now()).as_secs();
            if c.sleep_end && c.on && (40..=70).contains(&left) && self.speech.sleep_until != Some(until) {
                self.speech.sleep_until = Some(until);
                if playing {
                    self.speak(Kind::SleepEnd, c.sleep_text());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::suche::tests::play;
    use super::*;
    use crate::config::SearchConfig;
    use crate::episodes::{Episode, Show};
    use crate::media::Options;

    #[tokio::test]
    async fn music_waits_for_announcements() {
        let mut p = play("ansagen", SearchConfig::default());
        let app = &mut p.app;
        app.play_item("r1", false, Screen::Home);
        app.now.status = Status::Playing;
        // Name am Display: nur leiser
        app.speak(Kind::Name, "Lumi".into());
        assert_eq!((app.speech.music, app.speech.pending), (Some(Music::Ducked), 1));
        app.spoken();
        assert_eq!((app.speech.music, app.speech.pending), (None, 0));
        // Durchsage: anhalten; erst nach der letzten geht es weiter
        app.speak(Kind::Parents, "Essen!".into());
        app.speak(Kind::Parents, "Jetzt!".into());
        assert_eq!((app.speech.music, app.speech.pending), (Some(Music::Paused), 2));
        app.spoken();
        assert_eq!(app.speech.music, Some(Music::Paused));
        // inzwischen selbst etwas gewählt: nicht von selbst weiter
        app.speech_leaves_music();
        assert_eq!(app.speech.music, None);
        app.spoken();
        // „Unverändert“ und ausgeschaltet
        app.config.speech.names_music = "over".into();
        app.speak(Kind::Name, "Lumi".into());
        assert_eq!((app.speech.music, app.speech.pending), (None, 1));
        app.spoken();
        app.config.speech.on = false;
        app.speak(Kind::Parents, "Essen!".into());
        assert_eq!(app.speech.pending, 0);
    }

    #[tokio::test]
    async fn starts_with_the_chosen_category() {
        let mut p = play("startet-mit", SearchConfig::default());
        let app = &mut p.app;
        let da = app.categories();
        assert!(da.len() > 1, "{da:?}");
        for (i, c) in da.iter().enumerate() {
            app.config.display.start_category = c.to_string();
            app.start_category();
            assert_eq!(app.category, i);
        }
        // Reiter ausgeblendet oder leer: der erste
        app.config.display.start_category = "gibtesnicht".into();
        app.start_category();
        assert_eq!(app.category, 0);
    }

    #[tokio::test]
    async fn muted_until_someone_turns_it_up() {
        let mut p = play("stumm", SearchConfig::default());
        let app = &mut p.app;
        app.volume = 40;
        app.set_muted(true).await;
        app.publish();
        let state = app.shared.read().unwrap().clone();
        assert_eq!((state.muted, state.volume), (true, 40));
        app.on_command(Command::Volume(1)).await;
        assert!(!app.muted && app.volume > 40);
        app.set_muted(true).await;
        app.on_remote(Remote::Volume(30)).await;
        assert_eq!((app.muted, app.volume), (false, 30));
    }

    #[tokio::test]
    async fn episodes_marks_and_choice() {
        let mut p = play("folgen", SearchConfig::default());
        let app = &mut p.app;
        let now = crate::state::now_secs();
        let day = 86_400;
        let ep = |n: u64, published: u64| Episode { id: format!("e{n}"), title: format!("Folge {n}"), date: String::new(), published, duration: 100, url: "https://x.example/1".into(), ..Default::default() };
        let episodes = vec![ep(12, now - day), ep(11, now - 9 * day), ep(2, now - 40 * day), ep(1, now - 50 * day)];
        app.shows.insert("a1".into(), Some(Show { title: "Lumi".into(), image: String::new(), episodes: episodes.clone(), gemerkt: false }));
        // neu ist nur, was nach dem Hinzufügen erschien und jung genug ist
        assert!(!app.has_new_episode(&["a1".into()]), "noch nie gesehen");
        app.state.shows_since.insert("a1".into(), now - 20 * day);
        assert!(app.episode_is_new("a1", &episodes[0]) && !app.episode_is_new("a1", &episodes[1]));
        assert!(app.has_new_episode(&["a1".into()]));
        app.config.display.episode_new_days = 14;
        assert!(app.episode_is_new("a1", &episodes[1]));
        // angespielt: nicht mehr neu, geht kurz vor der Stelle weiter
        app.mark_episode("a1", "e12", 50_000, 100_000, false);
        assert!(!app.episode_is_new("a1", &episodes[0]));
        assert_eq!(app.episode_start("a1", "e12"), 47_000);
        assert_eq!(app.episode_progress("a1", &episodes[0]), (0.5, false));
        app.mark_episode("a1", "e11", 100_000, 100_000, true);
        assert_eq!((app.episode_start("a1", "e11"), app.episode_progress("a1", &episodes[1])), (0, (0.0, true)));
        // zu alt gemerkt
        app.state.episodes.get_mut(&State::episode_key("a1", "e12")).unwrap().updated = now - 200 * day;
        assert_eq!(app.episode_start("a1", "e12"), 0);
        app.config.display.episode_days = 0;
        assert_eq!(app.episode_start("a1", "e12"), 47_000, "unbegrenzt");
        app.config.display.episode_resume = false;
        assert_eq!(app.episode_start("a1", "e12"), 0);
        // Auswahl und Reihenfolge der Eltern
        let mut set = |pick: &str, sorting: &str| {
            app.media.items.iter_mut().find(|i| i.id == "a1").unwrap().options = Options { pick: pick.into(), sorting: sorting.into(), ..Options::default() };
            app.shown_episodes("a1")
        };
        assert_eq!(set("", ""), [0, 1, 2, 3]);
        assert_eq!(set("newest:2", "old"), [1, 0]);
        assert_eq!(set("oldest:1", ""), [3]);
        assert_eq!(set("span:1-2", ""), [1, 2]);
        assert_eq!(set("", "az"), [3, 2, 1, 0], "Folge 2 vor Folge 11");
    }

    #[tokio::test]
    async fn headphones_connect_by_themselves() {
        let mut p = play("bt", SearchConfig::default());
        p.app.config.bt_auto = true;
        p.app.settings.bt = p.app.bt.status().await;
        p.app.bt_auto();
        assert!(p.app.settings.bt_auto_runs);
        let msg = tokio::time::timeout(Duration::from_secs(5), p.inbox.internal.recv()).await.unwrap().unwrap();
        if let Internal::Settings(msg) = msg {
            p.app.on_settings(msg).await;
        }
        assert!(p.app.settings.bt.paired[0].connected && !p.app.settings.bt_auto_runs);
        // von Hand getrennt: nicht gleich wieder verbinden
        let mac = p.app.settings.bt.paired[0].mac.clone();
        p.app.bt.disconnect(&mac).await.unwrap();
        p.app.settings.bt = p.app.bt.status().await;
        p.app.settings.last_bt_auto = None;
        p.app.bt_auto();
        assert!(!p.app.settings.bt_auto_runs);
    }

    /// Diagnose vom 29.12.2026: 994 vergebliche Versuche, einer alle 30 s, solange kein Kopfhörer an war
    #[tokio::test]
    async fn vergebliche_versuche_werden_seltener() {
        let mut p = play("bt-abstand", SearchConfig::default());
        p.app.config.bt_auto = true;
        let frei = p.app.bt.status().await;
        p.app.settings.bt = frei.clone();
        let vor = |s: u64| Instant::now().checked_sub(Duration::from_secs(s));
        assert!(p.app.bt_faellig(), "nach dem Start sofort");
        for abstand in [30, 60, 120, 300, 300, 300] {
            p.app.on_settings(SettingsMsg::BtAuto(frei.clone(), Some(false))).await;
            p.app.settings.last_bt_auto = vor(abstand - 2);
            assert!(!p.app.bt_faellig(), "noch keine {abstand} s");
            p.app.settings.last_bt_auto = vor(abstand);
            assert!(p.app.bt_faellig(), "nach {abstand} s");
        }
        // Spielt etwas, höchstens eine Minute: Das Kind hört über den Lautsprecher und schaltet nur den Kopfhörer ein
        for (status, abstand) in [(Status::Playing, 60), (Status::Loading, 60), (Status::Paused, 300), (Status::Idle, 300)] {
            p.app.now.status = status;
            p.app.settings.last_bt_auto = vor(abstand - 2);
            assert!(!p.app.bt_faellig(), "noch keine {abstand} s");
            p.app.settings.last_bt_auto = vor(abstand);
            assert!(p.app.bt_faellig(), "nach {abstand} s");
        }
        // Der Stand alle 15 s ändert daran nichts
        p.app.settings.last_bt_auto = vor(60);
        p.app.on_settings(SettingsMsg::Bt(frei.clone())).await;
        assert!(!p.app.bt_faellig());
        p.app.on_settings(SettingsMsg::BtAuto(frei, None)).await;
        assert!(p.app.bt_faellig(), "jemand war dazwischen: nicht vergeblich");
    }

    /// Bedient jemand die Box oder ging der Kopfhörer gerade aus, wartet niemand fünf Minuten. Öfter als alle 30 s nie
    #[tokio::test]
    async fn bei_bedienung_gleich_ein_versuch() {
        for was in ["Hören mit", "abspielen", "weiter", "eingeschaltet", "getrennt", "ein, Eltern-App", "Verbinden ging nicht", "Automatisch verbinden wieder an"] {
            let mut p = play("bt-gleich", SearchConfig::default());
            p.app.config.bt_auto = true;
            let frei = p.app.bt.status().await;
            let mut anders = frei.clone();
            p.app.settings.bt = frei.clone();
            for _ in 0..5 {
                p.app.on_settings(SettingsMsg::BtAuto(frei.clone(), Some(false))).await;
            }
            let vor = |s: u64| Instant::now().checked_sub(Duration::from_secs(s));
            p.app.settings.last_bt_auto = vor(31);
            assert!(!p.app.bt_faellig(), "{was}: vorher");
            match was {
                "Hören mit" => p.app.on_command(Command::OutputOpen).await,
                "abspielen" => p.app.play_item("r1", false, Screen::Home),
                "weiter" => {
                    p.app.play_item("r1", false, Screen::Home);
                    p.app.now.status = Status::Paused;
                    p.app.settings.bt_vergeblich = 5;
                    p.app.toggle_play();
                }
                "eingeschaltet" => {
                    anders.powered = false;
                    p.app.on_settings(SettingsMsg::Bt(anders)).await;
                    p.app.on_settings(SettingsMsg::Bt(frei)).await;
                }
                "getrennt" => {
                    anders.paired[0].connected = true;
                    p.app.on_settings(SettingsMsg::Bt(anders)).await;
                    p.app.settings.bt_vergeblich = 5;
                    p.app.on_settings(SettingsMsg::Bt(frei)).await;
                }
                "ein, Eltern-App" => p.app.bt.set_power(true).await.unwrap(),
                "Verbinden ging nicht" => drop(p.app.bt.connect("66:77:88:99:AA:00").await),
                _ => {
                    p.app.config.bt_auto = false;
                    p.app.bt_auto();
                    p.app.config.bt_auto = true;
                }
            }
            p.app.settings.last_bt_auto = vor(28);
            p.app.bt_auto();
            assert!(!p.app.settings.bt_auto_runs, "{was}: höchstens einer je 30 s");
            p.app.settings.last_bt_auto = vor(31);
            p.app.bt_auto();
            assert!(p.app.settings.bt_auto_runs, "{was}: sofort");
        }
    }
}
