//! Hör-Verlauf wie im Fork (Hören › Hör-Verlauf): was wann wie lange lief. Gezählt wird je Tag und Eintrag der
//! Medienliste, nur solange wirklich etwas spielt. Die Box behält 30 Tage; die Daten bleiben auf der Box.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// So viele Tage bleiben
pub const KEEP_DAYS: usize = 30;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub title: String,
    pub artist: String,
    pub seconds: u64,
    /// So oft angefangen
    pub count: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    /// Tag "JJJJ-MM-TT" → Eintrag der Medienliste → gehört
    pub days: BTreeMap<String, BTreeMap<String, Entry>>,
    #[serde(skip)]
    dirty: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub name: String,
    pub artist: String,
    pub minutes: u64,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayTotal {
    pub date: String,
    pub minutes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub today_minutes: u64,
    pub today_count: u32,
    pub today_top: String,
    /// Die letzten 7 Tage, der älteste zuerst
    pub week: Vec<DayTotal>,
    /// Meistgehört in den letzten 7 Tagen
    pub artists: Vec<Row>,
    pub titles: Vec<Row>,
}

impl History {
    pub fn load(path: &Path) -> History {
        std::fs::read(path).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
    }

    fn entry(&mut self, date: &str, item: &str, title: &str, artist: &str) -> &mut Entry {
        self.dirty = true;
        let day = self.days.entry(date.to_string()).or_default();
        let e = day.entry(item.to_string()).or_default();
        // (der Name, wie er zuletzt hieß: bleibt, auch wenn der Eintrag später gelöscht wird)
        e.title = title.chars().take(200).collect();
        e.artist = artist.chars().take(200).collect();
        e
    }

    /// Etwas wurde angefangen
    pub fn started(&mut self, date: &str, item: &str, title: &str, artist: &str) {
        self.entry(date, item, title, artist).count += 1;
        self.trim();
    }

    /// Eine Sekunde lief es
    pub fn second(&mut self, date: &str, item: &str, title: &str, artist: &str) {
        self.entry(date, item, title, artist).seconds += 1;
    }

    fn trim(&mut self) {
        while self.days.len() > KEEP_DAYS {
            let first = self.days.keys().next().cloned().expect("nicht leer");
            self.days.remove(&first);
        }
    }

    /// Daten zum Sichern, wenn sich etwas geändert hat
    pub fn take_changes(&mut self) -> Option<Vec<u8>> {
        if !self.dirty {
            return None;
        }
        self.dirty = false;
        serde_json::to_vec(self).ok()
    }

    /// `week`: die letzten 7 Tage als "JJJJ-MM-TT", heute zuletzt
    pub fn report(&self, week: &[String]) -> Report {
        let empty = BTreeMap::new();
        let today = week.last().and_then(|d| self.days.get(d)).unwrap_or(&empty);
        let mut artists: BTreeMap<String, Row> = BTreeMap::new();
        let mut titles: BTreeMap<String, Row> = BTreeMap::new();
        for date in week {
            for e in self.days.get(date).unwrap_or(&empty).values() {
                if !e.artist.is_empty() {
                    let a = artists.entry(e.artist.clone()).or_insert_with(|| Row { name: e.artist.clone(), artist: String::new(), minutes: 0, count: 0 });
                    a.minutes += e.seconds;
                    a.count += e.count;
                }
                let key = format!("{}\u{1f}{}", e.title, e.artist);
                let t = titles.entry(key).or_insert_with(|| Row { name: e.title.clone(), artist: e.artist.clone(), minutes: 0, count: 0 });
                t.minutes += e.seconds;
                t.count += e.count;
            }
        }
        let top = |m: BTreeMap<String, Row>| {
            let mut v: Vec<Row> = m.into_values().filter(|r| r.minutes >= 60).map(|r| Row { minutes: r.minutes / 60, ..r }).collect();
            v.sort_by(|a, b| b.minutes.cmp(&a.minutes).then_with(|| a.name.cmp(&b.name)));
            v.truncate(10);
            v
        };
        let today_top = today.values().filter(|e| !e.artist.is_empty()).max_by_key(|e| e.seconds).map(|e| e.artist.clone()).unwrap_or_default();
        Report {
            today_minutes: today.values().map(|e| e.seconds).sum::<u64>() / 60,
            today_count: today.values().map(|e| e.count).sum(),
            today_top,
            week: week
                .iter()
                .map(|d| DayTotal { date: d.clone(), minutes: self.days.get(d).map(|m| m.values().map(|e| e.seconds).sum::<u64>() / 60).unwrap_or(0) })
                .collect(),
            artists: top(artists),
            titles: top(titles),
        }
    }
}

/// Die letzten 7 Tage bis heute (Ortszeit)
pub fn last_week(today: chrono::NaiveDate) -> Vec<String> {
    (0..7).rev().map(|i| (today - chrono::Duration::days(i)).format("%Y-%m-%d").to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_reports() {
        let mut h = History::default();
        let week = last_week(chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap());
        assert_eq!(week.first().unwrap(), "2026-12-15");
        assert_eq!(week.last().unwrap(), "2026-12-21");
        h.started("2026-12-21", "lumi1", "Lumi 1", "Lumi");
        for _ in 0..600 {
            h.second("2026-12-21", "lumi1", "Lumi 1", "Lumi");
        }
        h.started("2026-12-20", "igel", "Igel fährt Rad", "Igel");
        for _ in 0..1200 {
            h.second("2026-12-20", "igel", "Igel fährt Rad", "Igel");
        }
        // vor der Woche: zählt nicht
        h.second("2026-12-01", "alt", "Alt", "Alt");
        let r = h.report(&week);
        assert_eq!((r.today_minutes, r.today_count, r.today_top.as_str()), (10, 1, "Lumi"));
        assert_eq!(r.week.iter().map(|d| d.minutes).collect::<Vec<_>>(), vec![0, 0, 0, 0, 0, 20, 10]);
        assert_eq!(r.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["Igel", "Lumi"]);
        assert_eq!(r.titles[0].name, "Igel fährt Rad");
        assert!(h.take_changes().is_some());
        assert!(h.take_changes().is_none());
    }

    #[test]
    fn keeps_thirty_days() {
        let mut h = History::default();
        for d in 1..=40 {
            h.started(&format!("2026-11-{d:02}"), "a", "A", "");
        }
        assert_eq!(h.days.len(), KEEP_DAYS);
        assert!(!h.days.contains_key("2026-11-01"));
    }
}
