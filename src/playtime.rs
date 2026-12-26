//! Spielzeit wie bei der MuPiBox: Tageslimits, Ruhezeiten und die Sofort-Aktionen der Eltern.
//!
//! - **Tageslimit**: Minuten je Wochentag; gezählt wird nur, was wirklich spielt. Der Tag beginnt um
//!   `reset_hour` (z. B. 4 Uhr, damit spätes Hören nicht mittendrin abbricht). Bonus-Minuten gelten nur heute.
//! - **Ruhezeiten**: Zeitfenster je Wochentag („Schlafenszeit 19:30–7:00“); ein Fenster über Mitternacht gehört
//!   zu seinem Starttag.
//! - **Sofort-Aktionen**: „Sperren aufheben“ (N Minuten frei) und „Ruhe sofort“ (N Minuten Stopp, gewinnt immer).
//!
//! Zustände: normal → Nachlauf (der Titel, das Album, die Folge darf zu Ende spielen, höchstens
//! `grace_max_minutes`) → gesperrt. Gesperrt nimmt die Box nichts Neues an (Abspielen, Weiter, Spulen);
//! Pause, Stopp und Lautstärke gehen immer. Die Logik hier ist rein (Uhrzeit und Zustand kommen von außen),
//! damit sie sich ohne Box prüfen lässt.

use std::path::Path;

use chrono::{DateTime, Datelike, Duration as CDuration, Local, NaiveDateTime, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

/// Nachlauf, in dem nichts mehr spielt: dann ist nichts mehr zu Ende zu spielen (wenige Sekunden, damit ein
/// Titelwechsel nicht als „gestoppt“ gilt)
pub const GRACE_IDLE_SECONDS: u32 = 5;
/// Der Zählerstand wird höchstens so oft auf die Karte geschrieben
pub const CHECKPOINT_SECONDS: i64 = 60;


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GraceMode {
    /// Sofort stoppen
    Stop,
    /// Titel zu Ende spielen
    Track,
    /// Album zu Ende spielen
    Album,
}

/// Ein Zeitfenster der Ruhezeiten
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    /// "HH:MM"
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LimitRules {
    pub enabled: bool,
    pub reset_hour: u32,
    pub grace_mode: GraceMode,
    pub grace_max_minutes: u32,
    /// Minuten je Wochentag, Mo … So (0: an diesem Tag gesperrt)
    pub minutes: [u32; 7],
}

impl Default for LimitRules {
    fn default() -> Self {
        // (die Vorgabe der MuPiBox: 2 Stunden, sonntags 1,5)
        LimitRules { enabled: false, reset_hour: 0, grace_mode: GraceMode::Track, grace_max_minutes: 15, minutes: [120, 120, 120, 120, 120, 120, 90] }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuietRules {
    pub enabled: bool,
    pub grace_mode: GraceMode,
    pub grace_max_minutes: u32,
    /// Zeitfenster je Wochentag, Mo … So
    pub schedule: [Vec<Window>; 7],
}

impl Default for QuietRules {
    fn default() -> Self {
        QuietRules { enabled: false, grace_mode: GraceMode::Track, grace_max_minutes: 15, schedule: Default::default() }
    }
}

/// Die Regeln, wie die Eltern sie einstellen (`playtime.json`)
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub limit: LimitRules,
    pub quiet: QuietRules,
}

pub const MAX_WINDOWS_PER_DAY: usize = 12;

impl Rules {
    pub fn load(path: &Path) -> Rules {
        match std::fs::read(path) {
            Ok(data) => match serde_json::from_slice::<Rules>(&data) {
                Ok(r) => r.checked().unwrap_or_default(),
                Err(e) => {
                    log::warn!("{}: {e}", path.display());
                    Rules::default()
                }
            },
            Err(_) => Rules::default(),
        }
    }

    /// Werte in Grenzen; ungültige Zeitfenster sind ein Fehler (die Seite soll es sagen, nicht still verwerfen)
    pub fn checked(mut self) -> Result<Rules, String> {
        let l = &mut self.limit;
        l.reset_hour = l.reset_hour.min(23);
        l.grace_max_minutes = l.grace_max_minutes.clamp(1, 180);
        for m in &mut l.minutes {
            *m = (*m).min(1440);
        }
        let q = &mut self.quiet;
        q.grace_max_minutes = q.grace_max_minutes.clamp(1, 180);
        for day in &mut q.schedule {
            if day.len() > MAX_WINDOWS_PER_DAY {
                return Err("Zu viele Ruhezeiten an einem Tag".into());
            }
            for w in day.iter_mut() {
                let (Some(from), Some(to)) = (hhmm(&w.from), hhmm(&w.to)) else {
                    return Err("Uhrzeit im Format HH:MM".into());
                };
                if from == to {
                    return Err("Von und Bis dürfen nicht gleich sein.".into());
                }
                w.label = w.label.trim().chars().filter(|c| !c.is_control()).take(80).collect();
            }
        }
        Ok(self)
    }
}

/// "HH:MM" → Minuten des Tages
pub fn hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    // (nur Ziffern: „+1“ ließe sich sonst als Zahl lesen)
    if h.len() != 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Was der Zähler über einen Neustart behält (`playtime-state.json`)
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Logischer Tag "JJJJ-MM-TT"
    pub date: String,
    pub used_seconds: u64,
    /// Bonus der Eltern, nur für `bonus_date`
    pub bonus_minutes: u32,
    pub bonus_date: String,
    /// „Sperren aufheben“ bis (Unix-Sekunden)
    pub allow_until: i64,
    /// „Ruhe sofort“ bis (Unix-Sekunden)
    pub block_until: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Normal,
    Grace,
    Blocked,
}

/// Was gerade läuft, so weit es für den Nachlauf zählt
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Playing {
    /// Spielt wirklich (nicht Pause, nicht Laden)
    pub active: bool,
    /// Radio (kein Ende: wird immer sofort gestoppt)
    pub live: bool,
    /// Folge (Podcast, ARD, Spotify-Sendung): darf immer zu Ende spielen
    pub episode: bool,
    /// Album oder Playlist der Reihe nach
    pub album: bool,
}

#[derive(Debug, Clone, Default)]
struct Part {
    phase: Phase,
    /// Nachlauf: so (Titel/Album)
    mode: Option<GraceMode>,
    grace_ends: Option<i64>,
    idle: u32,
}

/// Was der Kern tun soll
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Wiedergabe beenden (leise ausblenden, außer `now`)
    Stop { now: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Limit,
    Quiet,
    Override,
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Source::Limit => "playtime",
            Source::Quiet => "quiet",
            Source::Override => "override",
        }
    }
}

pub struct Playtime {
    pub rules: Rules,
    pub saved: Saved,
    limit: Part,
    quiet: Part,
    window: Option<Window>,
    /// „Ruhe sofort“ hatte schon gestoppt
    forced: bool,
    last_checkpoint: i64,
    checkpoint_used: u64,
    /// Das erreichte Limit steht auf der Karte
    limit_gesichert: bool,
    /// Die Uhr kommt aus dem Netz (sonst stimmt der Tag vielleicht nicht)
    pub clock_synced: bool,
}

/// Der Stand für Eltern-App, Display und Home Assistant
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Status {
    /// Irgendeine Regel oder Sofort-Aktion ist an
    pub enabled: bool,
    /// "normal", "grace", "blocked"
    pub state: String,
    /// "playtime", "quiet", "override" (sonst leer)
    pub block_source: String,
    pub limit_enabled: bool,
    pub limit_minutes: u32,
    pub used_seconds: u64,
    pub remaining_seconds: u64,
    pub grace_ends_in: u64,
    pub reset_hour: u32,
    pub quiet_enabled: bool,
    pub in_window: bool,
    pub quiet_label: String,
    /// Nächstes Zeitfenster heute ("19:30") oder leer
    pub next_window: String,
    pub allow_until: i64,
    pub block_until: i64,
    pub clock_synced: bool,
}

/// Logischer Tag (verschoben um die Stunde des Tageswechsels): Datum und Wochentag 0 = Mo
pub fn logical_day<Tz: TimeZone>(now: &DateTime<Tz>, reset_hour: u32) -> (String, usize) {
    let shifted = now.naive_local() - CDuration::hours(i64::from(reset_hour));
    (shifted.format("%Y-%m-%d").to_string(), shifted.weekday().num_days_from_monday() as usize)
}

/// Minuten bis zum nächsten 7 Uhr nach der Uhr der Box (aufgerundet, höchstens ein Tag); ist es heute?
pub fn bis_sieben<Tz: TimeZone>(now: &DateTime<Tz>) -> (u32, bool) {
    let heute = now.hour() < 7;
    let tag = now.date_naive() + CDuration::days(i64::from(!heute));
    // (über die Zeitzone gerechnet: In der Nacht der Zeitumstellung ist es eine Stunde mehr oder weniger)
    let sekunden = tag
        .and_hms_opt(7, 0, 0)
        .and_then(|t| now.timezone().from_local_datetime(&t).earliest())
        .map_or(3600, |ziel| ziel.timestamp() - now.timestamp());
    (u32::try_from((sekunden + 59) / 60).unwrap_or(60).clamp(1, 1440), heute)
}

/// Das Zeitfenster, in dem `now` liegt (auch das von gestern, das über Mitternacht reicht)
pub fn active_window(now: &NaiveDateTime, schedule: &[Vec<Window>; 7]) -> Option<Window> {
    let today = now.weekday().num_days_from_monday() as usize;
    let yesterday = (today + 6) % 7;
    let minute = now.hour() * 60 + now.minute();
    for w in &schedule[today] {
        let (Some(from), Some(to)) = (hhmm(&w.from), hhmm(&w.to)) else { continue };
        if (from < to && minute >= from && minute < to) || (from > to && minute >= from) {
            return Some(w.clone());
        }
    }
    for w in &schedule[yesterday] {
        let (Some(from), Some(to)) = (hhmm(&w.from), hhmm(&w.to)) else { continue };
        if from > to && minute < to {
            return Some(w.clone());
        }
    }
    None
}

/// Das nächste Zeitfenster, das heute noch beginnt ("19:30")
pub fn next_window(now: &NaiveDateTime, schedule: &[Vec<Window>; 7]) -> String {
    let today = now.weekday().num_days_from_monday() as usize;
    let minute = now.hour() * 60 + now.minute();
    schedule[today].iter().filter_map(|w| hhmm(&w.from).filter(|f| *f > minute).map(|f| (f, w.from.clone()))).min().map(|(_, s)| s).unwrap_or_default()
}

impl Playtime {
    pub fn new(rules: Rules, saved: Saved) -> Playtime {
        let used = saved.used_seconds;
        Playtime {
            rules,
            saved,
            limit: Part::default(),
            quiet: Part::default(),
            window: None,
            forced: false,
            last_checkpoint: 0,
            checkpoint_used: used,
            limit_gesichert: false,
            clock_synced: true,
        }
    }

    pub fn load(rules_file: &Path, state_file: &Path) -> Playtime {
        let saved = std::fs::read(state_file).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
        Playtime::new(Rules::load(rules_file), saved)
    }

    fn allowed(&self, now: i64) -> bool {
        now < self.saved.allow_until
    }

    fn forced_block(&self, now: i64) -> bool {
        now < self.saved.block_until
    }

    pub fn limit_minutes(&self, day: usize, date: &str) -> u32 {
        let bonus = if self.saved.bonus_date == date { self.saved.bonus_minutes.min(1440) } else { 0 };
        self.rules.limit.minutes[day] + bonus
    }

    /// Wie der Nachlauf aussieht: Radio stoppt sofort, eine Folge darf zu Ende, „Album“ nur der Reihe nach
    fn grace_for(configured: GraceMode, p: Playing) -> GraceMode {
        if p.live {
            GraceMode::Stop
        } else if p.episode || (configured == GraceMode::Album && !p.album) {
            GraceMode::Track
        } else {
            configured
        }
    }

    /// Neue Abspielvorgänge sind gesperrt (Nachlauf zählt mit: nichts Neues mehr anfangen)
    pub fn blocks_new(&self, now: i64) -> bool {
        if self.forced_block(now) {
            return true;
        }
        if self.allowed(now) {
            return false;
        }
        self.limit.phase != Phase::Normal || self.quiet.phase != Phase::Normal
    }

    /// Der Sperrbildschirm gehört aufs Display
    pub fn locked(&self, now: i64) -> bool {
        self.forced_block(now) || (!self.allowed(now) && (self.limit.phase == Phase::Blocked || self.quiet.phase == Phase::Blocked))
    }

    /// Eine Sekunde ist vergangen. Gibt zurück, ob jetzt gestoppt werden soll.
    pub fn tick(&mut self, now: &DateTime<Local>, playing: Playing) -> Option<Action> {
        self.advance(now, playing, true)
    }

    /// Nach einer Änderung der Eltern gleich auswerten (ohne eine Sekunde zu zählen)
    pub fn evaluate(&mut self, now: &DateTime<Local>, playing: Playing) -> Option<Action> {
        self.advance(now, playing, false)
    }

    fn advance(&mut self, now: &DateTime<Local>, playing: Playing, count: bool) -> Option<Action> {
        let secs = now.timestamp();
        // Ruhe sofort: gewinnt immer, stoppt einmal
        if self.forced_block(secs) {
            if !self.forced {
                self.forced = true;
                return Some(Action::Stop { now: false });
            }
            return None;
        }
        self.forced = false;
        let mut action = self.tick_limit(now, playing, count);
        if let Some(a) = self.tick_quiet(now, playing, count) {
            action = Some(a);
        }
        action
    }

    fn tick_limit(&mut self, now: &DateTime<Local>, playing: Playing, count: bool) -> Option<Action> {
        let rules = self.rules.limit.clone();
        if !rules.enabled {
            self.limit = Part::default();
            return None;
        }
        let secs = now.timestamp();
        let (date, day) = logical_day(now, rules.reset_hour);
        if date != self.saved.date {
            log::info!("Spielzeit: neuer Tag {date}");
            self.saved.date = date.clone();
            self.saved.used_seconds = 0;
            self.limit = Part::default();
        }
        if playing.active && count {
            self.saved.used_seconds += 1;
        }
        let limit = u64::from(self.limit_minutes(day, &date)) * 60;
        let allowed = self.allowed(secs);
        if self.saved.used_seconds < limit {
            if self.limit.phase != Phase::Normal {
                log::info!("Spielzeit: wieder frei (Limit erhöht)");
            }
            self.limit = Part::default();
            return None;
        }
        if allowed {
            // (die Eltern haben freigegeben: kein Nachlauf, kein Stopp; danach geht es normal weiter)
            return None;
        }
        Self::step(&mut self.limit, rules.grace_mode, rules.grace_max_minutes, secs, playing, count, "Tageslimit")
    }

    fn tick_quiet(&mut self, now: &DateTime<Local>, playing: Playing, count: bool) -> Option<Action> {
        let secs = now.timestamp();
        if self.allowed(secs) {
            // (während der Freigabe ändert sich nichts: danach beginnt die Ruhezeit mit Nachlauf)
            return None;
        }
        let rules = self.rules.quiet.clone();
        if !rules.enabled {
            self.quiet = Part::default();
            self.window = None;
            return None;
        }
        match active_window(&now.naive_local(), &rules.schedule) {
            Some(w) => {
                if self.quiet.phase == Phase::Normal {
                    log::info!("Ruhezeit beginnt: {}–{}", w.from, w.to);
                }
                self.window = Some(w);
                Self::step(&mut self.quiet, rules.grace_mode, rules.grace_max_minutes, secs, playing, count, "Ruhezeit")
            }
            None => {
                if self.quiet.phase != Phase::Normal {
                    log::info!("Ruhezeit vorbei");
                }
                self.quiet = Part::default();
                self.window = None;
                None
            }
        }
    }

    /// normal → Nachlauf → gesperrt
    fn step(part: &mut Part, configured: GraceMode, max_minutes: u32, secs: i64, playing: Playing, count: bool, what: &str) -> Option<Action> {
        match part.phase {
            Phase::Normal => {
                let mode = Self::grace_for(configured, playing);
                if mode != GraceMode::Stop && playing.active {
                    log::info!("{what}: {mode:?} darf zu Ende spielen");
                    *part = Part { phase: Phase::Grace, mode: Some(mode), grace_ends: Some(secs + i64::from(max_minutes) * 60), idle: 0 };
                    None
                } else {
                    log::info!("{what}: gesperrt");
                    *part = Part { phase: Phase::Blocked, ..Part::default() };
                    Some(Action::Stop { now: false })
                }
            }
            Phase::Grace => {
                if count {
                    part.idle = if playing.active { 0 } else { part.idle + 1 };
                }
                if part.grace_ends.is_some_and(|t| secs >= t) || part.idle >= GRACE_IDLE_SECONDS {
                    log::info!("{what}: Nachlauf vorbei");
                    *part = Part { phase: Phase::Blocked, ..Part::default() };
                    Some(Action::Stop { now: false })
                } else {
                    None
                }
            }
            Phase::Blocked => None,
        }
    }

    /// Der Titel wechselt (Spotify) oder ist zu Ende: im Nachlauf „Titel“ ist jetzt Schluss
    pub fn track_ended(&mut self, album_ended: bool) -> Option<Action> {
        let mut action = None;
        for part in [&mut self.limit, &mut self.quiet] {
            if part.phase == Phase::Grace && (part.mode == Some(GraceMode::Track) || album_ended) {
                *part = Part { phase: Phase::Blocked, ..Part::default() };
                action = Some(Action::Stop { now: true });
            }
        }
        action
    }

    // ---------- Sofort-Aktionen der Eltern ----------

    /// + N Minuten zum heutigen Limit
    pub fn add_bonus(&mut self, now: &DateTime<Local>, minutes: u32) {
        let (date, day) = logical_day(now, self.rules.limit.reset_hour);
        if self.saved.bonus_date != date {
            self.saved.bonus_date = date.clone();
            self.saved.bonus_minutes = 0;
        }
        // Lief der Nachlauf schon über das Limit, ist dieser Überhang mit drin: ab jetzt sind wirklich N Minuten frei
        // (nur ganze Minuten Überhang: ein paar Sekunden über dem Limit sind kein Nachlauf)
        let used = if self.saved.date == date { self.saved.used_seconds / 60 } else { 0 };
        let limit = u64::from(self.rules.limit.minutes[day]) + u64::from(self.saved.bonus_minutes);
        let overhang = u32::try_from(used.saturating_sub(limit)).unwrap_or(1440);
        self.saved.bonus_minutes = (self.saved.bonus_minutes + overhang + minutes).min(1440);
    }

    /// N Minuten freie Wiedergabe (hebt „Ruhe sofort“ auf)
    pub fn allow_for(&mut self, now: i64, minutes: u32) {
        self.saved.allow_until = now + i64::from(minutes) * 60;
        self.saved.block_until = 0;
        self.limit = Part::default();
        self.quiet = Part::default();
        self.window = None;
    }

    /// N Minuten Stopp (hebt „Sperren aufheben“ auf)
    pub fn block_for(&mut self, now: i64, minutes: u32) {
        self.saved.block_until = now + i64::from(minutes) * 60;
        self.saved.allow_until = 0;
        self.forced = false;
    }

    /// „Ruhe beenden“ / „Aufhebung beenden“
    pub fn clear_override(&mut self) {
        self.saved.allow_until = 0;
        self.saved.block_until = 0;
        self.forced = false;
    }

    /// Neue Regeln von der Eltern-App (ein abgeschaltetes Limit gibt beim Auswerten frei)
    pub fn set_rules(&mut self, rules: Rules) {
        self.rules = rules;
    }

    /// Zählerstand sichern (höchstens jede Minute, außer `force`; sofort, wenn das Limit erreicht ist: Nach einem Absturz
    /// oder Stromausfall gäbe es sonst einen zweiten Nachlauf). Gibt die Daten zurück, wenn zu schreiben ist.
    pub fn checkpoint(&mut self, now: i64, force: bool) -> Option<Vec<u8>> {
        let erreicht = self.limit.phase != Phase::Normal;
        let gleich = force || erreicht && !self.limit_gesichert;
        self.limit_gesichert = erreicht;
        if !gleich && (now - self.last_checkpoint < CHECKPOINT_SECONDS || self.saved.used_seconds == self.checkpoint_used) {
            return None;
        }
        self.last_checkpoint = now;
        self.checkpoint_used = self.saved.used_seconds;
        serde_json::to_vec_pretty(&self.saved).ok()
    }

    pub fn status(&self, now: &DateTime<Local>) -> Status {
        let secs = now.timestamp();
        let forced = self.forced_block(secs);
        let allowed = self.allowed(secs);
        let l = &self.rules.limit;
        let (date, day) = logical_day(now, l.reset_hour);
        let limit = if l.enabled { self.limit_minutes(day, &date) } else { 0 };
        let used = if l.enabled && date == self.saved.date { self.saved.used_seconds } else { 0 };
        let (state, source) = if forced {
            (Phase::Blocked, Some(Source::Override))
        } else if allowed {
            (Phase::Normal, None)
        } else {
            let state = if self.limit.phase == Phase::Blocked || self.quiet.phase == Phase::Blocked {
                Phase::Blocked
            } else if self.limit.phase == Phase::Grace || self.quiet.phase == Phase::Grace {
                Phase::Grace
            } else {
                Phase::Normal
            };
            let source = match state {
                Phase::Normal => None,
                _ if self.quiet.phase != Phase::Normal => Some(Source::Quiet),
                _ => Some(Source::Limit),
            };
            (state, source)
        };
        let grace_ends = [&self.limit, &self.quiet].iter().filter(|p| p.phase == Phase::Grace).filter_map(|p| p.grace_ends).min();
        Status {
            enabled: l.enabled || self.rules.quiet.enabled || forced || allowed,
            state: match state {
                Phase::Normal => "normal",
                Phase::Grace => "grace",
                Phase::Blocked => "blocked",
            }
            .into(),
            block_source: source.map(|s| s.key().to_string()).unwrap_or_default(),
            limit_enabled: l.enabled,
            limit_minutes: limit,
            used_seconds: used,
            remaining_seconds: (u64::from(limit) * 60).saturating_sub(used),
            grace_ends_in: grace_ends.map(|t| (t - secs).max(0) as u64).unwrap_or(0),
            reset_hour: l.reset_hour,
            quiet_enabled: self.rules.quiet.enabled,
            in_window: self.window.is_some(),
            quiet_label: self.window.as_ref().map(|w| w.label.clone()).unwrap_or_default(),
            next_window: if self.rules.quiet.enabled { next_window(&now.naive_local(), &self.rules.quiet.schedule) } else { String::new() },
            allow_until: if allowed { self.saved.allow_until } else { 0 },
            block_until: if forced { self.saved.block_until } else { 0 },
            clock_synced: self.clock_synced,
        }
    }
}

/// Die Uhr kommt aus dem Netz (systemd-timesyncd); am PC immer
pub fn clock_synced() -> bool {
    if !cfg!(target_os = "linux") {
        return true;
    }
    Path::new("/run/systemd/timesync/synchronized").exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).single().expect("Zeit")
    }

    /// „Ruhe bis morgen früh (7 Uhr)“: nach Mitternacht ist es heute; nie mehr als ein Tag
    #[test]
    fn ruhe_bis_sieben_uhr_frueh() {
        let zone = chrono::FixedOffset::east_opt(3600).unwrap();
        let um = |h, mi, s| bis_sieben(&zone.with_ymd_and_hms(2026, 12, 25, h, mi, s).unwrap());
        assert_eq!(um(20, 15, 0), (645, false));
        assert_eq!(um(23, 59, 30), (421, false));
        assert_eq!(um(0, 0, 0), (420, true));
        assert_eq!(um(6, 59, 59), (1, true));
        assert_eq!(um(7, 0, 0), (1440, false));
        // (Jahreswechsel)
        assert_eq!(bis_sieben(&zone.with_ymd_and_hms(2026, 12, 31, 22, 0, 0).unwrap()), (540, false));
    }

    fn win(from: &str, to: &str) -> Window {
        Window { from: from.into(), to: to.into(), label: String::new() }
    }

    const SONG: Playing = Playing { active: true, live: false, episode: false, album: false };
    const RADIO: Playing = Playing { active: true, live: true, episode: false, album: false };
    const NOTHING: Playing = Playing { active: false, live: false, episode: false, album: false };

    fn limited(minutes: u32, mode: GraceMode) -> Playtime {
        let mut r = Rules::default();
        r.limit.enabled = true;
        r.limit.minutes = [minutes; 7];
        r.limit.grace_mode = mode;
        Playtime::new(r, Saved::default())
    }

    fn run(p: &mut Playtime, from: DateTime<Local>, seconds: i64, playing: Playing) -> (DateTime<Local>, Vec<Action>) {
        let mut actions = Vec::new();
        let mut t = from;
        for _ in 0..seconds {
            t += CDuration::seconds(1);
            if let Some(a) = p.tick(&t, playing) {
                actions.push(a);
            }
        }
        (t, actions)
    }

    #[test]
    fn times_and_days() {
        assert_eq!(hhmm("07:30"), Some(450));
        assert_eq!(hhmm("24:00"), None);
        assert_eq!(hhmm("7:30"), None);
        assert_eq!(hhmm("ab:cd"), None);
        assert_eq!(hhmm("+1:+2"), None);
        assert_eq!(hhmm("-1:30"), None);
        // Montag 21.12.2026, 2 Uhr, Tageswechsel um 4: zählt noch zum Sonntag
        assert_eq!(logical_day(&at(2026, 12, 21, 2, 0), 4), ("2026-12-20".to_string(), 6));
        assert_eq!(logical_day(&at(2026, 12, 21, 5, 0), 4), ("2026-12-21".to_string(), 0));
    }

    #[test]
    fn windows_over_midnight() {
        let mut s: [Vec<Window>; 7] = Default::default();
        s[0] = vec![win("19:30", "07:00")]; // Montag
        s[2] = vec![win("13:00", "15:00")]; // Mittwoch
        let mon = |h, m| at(2026, 12, 21, h, m).naive_local();
        assert!(active_window(&mon(19, 29), &s).is_none());
        assert!(active_window(&mon(19, 30), &s).is_some());
        assert!(active_window(&mon(6, 0), &s).is_none(), "Montagmorgen: das Fenster von Sonntag gibt es nicht");
        let tue = |h, m| at(2026, 12, 22, h, m).naive_local();
        assert!(active_window(&tue(6, 59), &s).is_some(), "Dienstagmorgen: noch das Fenster von Montag");
        assert!(active_window(&tue(7, 0), &s).is_none());
        let wed = |h, m| at(2026, 12, 23, h, m).naive_local();
        assert!(active_window(&wed(14, 0), &s).is_some());
        assert!(active_window(&wed(15, 0), &s).is_none());
        assert_eq!(next_window(&wed(10, 0), &s), "13:00");
        assert_eq!(next_window(&wed(14, 0), &s), "");
    }

    #[test]
    fn counts_only_while_playing_and_blocks_radio_at_once() {
        let mut p = limited(1, GraceMode::Track);
        let t0 = at(2026, 12, 21, 10, 0);
        let (t, a) = run(&mut p, t0, 30, NOTHING);
        assert!(a.is_empty());
        assert_eq!(p.status(&t).used_seconds, 0);
        let (t, a) = run(&mut p, t, 60, RADIO);
        assert_eq!(a, vec![Action::Stop { now: false }]);
        assert!(p.locked(t.timestamp()) && p.blocks_new(t.timestamp()));
        let s = p.status(&t);
        assert_eq!((s.state.as_str(), s.block_source.as_str(), s.remaining_seconds), ("blocked", "playtime", 0));
    }

    #[test]
    fn a_song_may_finish_but_not_forever() {
        let mut p = limited(1, GraceMode::Track);
        let (t, a) = run(&mut p, at(2026, 12, 21, 10, 0), 61, SONG);
        assert!(a.is_empty());
        assert_eq!(p.status(&t).state, "grace");
        assert!(p.blocks_new(t.timestamp()) && !p.locked(t.timestamp()));
        assert_eq!(p.track_ended(false), Some(Action::Stop { now: true }));
        assert!(p.locked(t.timestamp()));
        // ein Titel, der nicht endet: nach höchstens 15 Minuten
        let mut p = limited(1, GraceMode::Track);
        let (_, a) = run(&mut p, at(2026, 12, 21, 10, 0), 60 + 15 * 60 + 1, SONG);
        assert_eq!(a, vec![Action::Stop { now: false }]);
        // „Album“ beim Einzeltitel heißt Titel; beim Album endet erst das Album
        let mut p = limited(1, GraceMode::Album);
        run(&mut p, at(2026, 12, 21, 10, 0), 61, Playing { album: true, ..SONG });
        assert_eq!(p.track_ended(false), None);
        assert_eq!(p.track_ended(true), Some(Action::Stop { now: true }));
    }

    /// Limit erreicht, Absturz, Neustart: gesperrt, kein zweiter Nachlauf
    #[test]
    fn neustart_im_nachlauf_gibt_keinen_zweiten() {
        let mut p = limited(2, GraceMode::Track);
        let (mut t, mut karte) = (at(2026, 12, 21, 10, 0), None);
        for sekunde in 1..=121 {
            t += CDuration::seconds(1);
            p.tick(&t, SONG);
            // (versetzt: Sonst fiele das minütliche Speichern zufällig genau auf das Ende des Limits)
            karte = p.checkpoint(t.timestamp(), sekunde == 30).or(karte);
        }
        assert_eq!(p.status(&t).state, "grace");
        let mut neu = Playtime::new(p.rules.clone(), serde_json::from_slice(&karte.unwrap()).unwrap());
        neu.tick(&t, NOTHING);
        assert_eq!(neu.status(&t).state, "blocked");
        assert!(neu.blocks_new(t.timestamp()));
    }

    #[test]
    fn nothing_playing_in_grace_blocks_soon() {
        let mut p = limited(1, GraceMode::Track);
        let (t, _) = run(&mut p, at(2026, 12, 21, 10, 0), 61, SONG);
        let (_, a) = run(&mut p, t, i64::from(GRACE_IDLE_SECONDS), NOTHING);
        assert_eq!(a, vec![Action::Stop { now: false }]);
    }

    #[test]
    fn bonus_releases_and_new_day_resets() {
        let mut p = limited(1, GraceMode::Stop);
        let (t, _) = run(&mut p, at(2026, 12, 21, 10, 0), 61, SONG);
        assert!(p.locked(t.timestamp()));
        p.add_bonus(&t, 15);
        let (t, a) = run(&mut p, t, 1, NOTHING);
        assert!(a.is_empty() && !p.locked(t.timestamp()));
        assert_eq!(p.status(&t).limit_minutes, 16);
        // nächster Tag: Zähler und Bonus weg
        let (t, _) = run(&mut p, at(2026, 12, 22, 0, 0), 1, NOTHING);
        let s = p.status(&t);
        assert_eq!((s.used_seconds, s.limit_minutes), (0, 1));
    }

    #[test]
    fn zero_minutes_locks_the_day() {
        let mut p = limited(0, GraceMode::Track);
        let (t, a) = run(&mut p, at(2026, 12, 21, 10, 0), 1, NOTHING);
        assert_eq!(a.len(), 1);
        assert!(p.locked(t.timestamp()));
    }

    #[test]
    fn quiet_time_with_label_and_release() {
        let mut r = Rules::default();
        r.quiet.enabled = true;
        r.quiet.grace_mode = GraceMode::Stop;
        r.quiet.schedule[0] = vec![Window { from: "19:30".into(), to: "07:00".into(), label: "Gute Nacht".into() }];
        let mut p = Playtime::new(r, Saved::default());
        let (t, a) = run(&mut p, at(2026, 12, 21, 19, 29), 60, SONG);
        assert_eq!(a.len(), 1);
        let s = p.status(&t);
        assert_eq!((s.block_source.as_str(), s.quiet_label.as_str()), ("quiet", "Gute Nacht"));
        let (t, a) = run(&mut p, at(2026, 12, 22, 7, 0), 1, NOTHING);
        assert!(a.is_empty() && !p.locked(t.timestamp()), "nach der Ruhezeit frei, ohne selbst loszuspielen");
    }

    #[test]
    fn parents_overrides() {
        let mut p = limited(1, GraceMode::Stop);
        let t0 = at(2026, 12, 21, 10, 0);
        // Ruhe sofort: stoppt einmal, sperrt, endet von selbst
        p.block_for(t0.timestamp(), 30);
        let (t, a) = run(&mut p, t0, 10, SONG);
        assert_eq!(a, vec![Action::Stop { now: false }]);
        assert_eq!(p.status(&t).block_source, "override");
        assert!(p.locked(t.timestamp()));
        p.clear_override();
        assert!(!p.locked(t.timestamp()));
        // Sperren aufheben: über dem Limit frei; danach wieder gesperrt
        let (t, _) = run(&mut p, t, 120, SONG);
        assert!(p.locked(t.timestamp()));
        p.allow_for(t.timestamp(), 1);
        let (t, a) = run(&mut p, t, 30, SONG);
        assert!(a.is_empty() && !p.blocks_new(t.timestamp()));
        assert_eq!(p.status(&t).state, "normal");
        let (t, a) = run(&mut p, t, 40, SONG);
        assert_eq!(a.len(), 1);
        assert!(p.locked(t.timestamp()));
    }

    #[test]
    fn rules_are_checked() {
        let mut r = Rules::default();
        r.quiet.schedule[1] = vec![win("08:00", "08:00")];
        assert!(r.clone().checked().is_err());
        r.quiet.schedule[1] = vec![win("8:00", "09:00")];
        assert!(r.clone().checked().is_err());
        r.quiet.schedule[1] = vec![Window { from: "08:00".into(), to: "09:00".into(), label: format!("  a\u{7}{}", "x".repeat(100)) }];
        r.limit.minutes[0] = 99999;
        r.limit.reset_hour = 99;
        r.limit.grace_max_minutes = 0;
        let c = r.checked().expect("gültig");
        assert_eq!(c.quiet.schedule[1][0].label.chars().count(), 80);
        assert!(!c.quiet.schedule[1][0].label.contains('\u{7}'));
        assert_eq!((c.limit.minutes[0], c.limit.reset_hour, c.limit.grace_max_minutes), (1440, 23, 1));
    }

    #[test]
    fn checkpoint_only_when_changed() {
        let mut p = limited(60, GraceMode::Track);
        let t0 = at(2026, 12, 21, 10, 0);
        assert!(p.checkpoint(t0.timestamp(), false).is_none());
        let (t, _) = run(&mut p, t0, 61, SONG);
        let data = p.checkpoint(t.timestamp(), false).expect("geändert");
        let back: Saved = serde_json::from_slice(&data).expect("json");
        assert_eq!(back.used_seconds, 61);
        assert!(p.checkpoint(t.timestamp() + 5, false).is_none());
    }
}
