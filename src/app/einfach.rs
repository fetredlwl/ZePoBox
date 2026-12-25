//! Einfache Ansicht (Eltern-App › Startseite & Player): für Kinder von 3 bis 7, die noch nicht lesen. Dieselbe Box mit
//! denselben Einstellungen; nur das Display zeigt eigene Seiten (ui/app.slint, `Simple…`).

use super::*;
use crate::ui::Tile;

/// Höchstens so oft liest ein Tipp auf die Figur im Sperrbild vor
const SPERRE_PAUSE: Duration = Duration::from_secs(60);

const TINTE: u32 = 0xFF2A_1D00;

/// Zwölf Zeichnungen für Einträge ohne Bild, jede mit eigener Farbe. Selbst gezeichnet für die ZePoBox (24 × 24, nur
/// Linien), keine fremden Vorlagen.
const ZEICHNUNGEN: [(&str, u32); 12] = [
    // Sonne
    ("M 8 12 A 4 4 0 1 0 16 12 A 4 4 0 1 0 8 12 M 12 3 L 12 5.5 M 12 18.5 L 12 21 M 3 12 L 5.5 12 M 18.5 12 L 21 12 M 5.6 5.6 L 7.4 7.4 M 16.6 16.6 L 18.4 18.4 M 5.6 18.4 L 7.4 16.6 M 16.6 7.4 L 18.4 5.6", 0xFFFF_D66B),
    // Mond
    ("M 14 3.5 A 8.6 8.6 0 1 0 20.5 14 A 7 7 0 0 1 14 3.5 Z", 0xFFB9_C9FF),
    // Stern
    ("M 12 3 L 14.7 8.6 L 20.8 9.5 L 16.4 13.8 L 17.4 19.9 L 12 17 L 6.6 19.9 L 7.6 13.8 L 3.2 9.5 L 9.3 8.6 Z", 0xFFFF_CB8A),
    // Herz
    ("M 12 20 C 5 15 3 12 3 8.8 A 4.5 4.5 0 0 1 12 7.6 A 4.5 4.5 0 0 1 21 8.8 C 21 12 19 15 12 20 Z", 0xFFFF_A8B8),
    // Haus
    ("M 3.5 11.5 L 12 4 L 20.5 11.5 M 6 9.5 L 6 20 L 18 20 L 18 9.5 M 10 20 L 10 14 L 14 14 L 14 20", 0xFFF5_A79A),
    // Fisch
    ("M 4 12 C 7 6.5 13 6.5 16.5 12 C 13 17.5 7 17.5 4 12 Z M 16.5 12 L 21 8 L 21 16 Z M 8 11 L 8 11.2", 0xFF8F_D3F0),
    // Boot
    ("M 3 15.5 L 21 15.5 L 17.5 20 L 6.5 20 Z M 12.5 15.5 L 12.5 3.5 L 18.5 12.5 L 12.5 12.5 M 10 6.5 L 5.5 12.5 L 10 12.5 Z", 0xFF9B_E0D6),
    // Blume
    ("M 10 5.2 A 2 2 0 1 0 14 5.2 A 2 2 0 1 0 10 5.2 M 13.6 7.8 A 2 2 0 1 0 17.6 7.8 A 2 2 0 1 0 13.6 7.8 M 12.2 12.1 A 2 2 0 1 0 16.2 12.1 A 2 2 0 1 0 12.2 12.1 M 7.8 12.1 A 2 2 0 1 0 11.8 12.1 A 2 2 0 1 0 7.8 12.1 M 6.4 7.8 A 2 2 0 1 0 10.4 7.8 A 2 2 0 1 0 6.4 7.8 M 12 13.8 L 12 21.5 M 12 19.5 C 13.5 16.8 16.5 16.5 18 17.2 C 17 19.6 14.5 20.2 12 19.5", 0xFFE3_B8F0),
    // Apfel
    ("M 12 8 C 9 5.8 4.5 7 4.5 12 C 4.5 17 8 20.5 10 20.5 C 11 20.5 11.3 20 12 20 C 12.7 20 13 20.5 14 20.5 C 16 20.5 19.5 17 19.5 12 C 19.5 7 15 5.8 12 8 Z M 12 8 C 12 6 12.5 4.5 14 3.2", 0xFFB7_DE8A),
    // Baum
    ("M 12 2.8 L 17 9 L 14.8 9 L 19 15.5 L 5 15.5 L 9.2 9 L 7 9 Z M 12 15.5 L 12 21", 0xFF9F_DDB0),
    // Luftballon
    ("M 12 3 C 8 3 5.8 5.8 5.8 9 C 5.8 12.8 9 16 12 16 C 15 16 18.2 12.8 18.2 9 C 18.2 5.8 16 3 12 3 Z M 12 16 C 10.5 18 13.5 19 12 21.5", 0xFFFF_B38A),
    // Pilz
    ("M 3.5 12.5 C 3.5 7 7.5 4 12 4 C 16.5 4 20.5 7 20.5 12.5 Z M 9 12.5 L 9 18.5 C 9 20.5 15 20.5 15 18.5 L 15 12.5 M 8.5 8.8 L 8.5 9 M 14.5 7.8 L 14.5 8", 0xFFE8_D3B0),
];

/// Die Zeichnung eines Eintrags: fest aus seiner Kennung, also auch nach einem Neustart dieselbe
pub fn zeichnung(id: &str) -> Tile {
    let (icon, farbe) = ZEICHNUNGEN[(episodes::fnv1a(id) % ZEICHNUNGEN.len() as u64) as usize];
    Tile::new(icon, (farbe, TINTE))
}

impl App {
    /// Tageslimit erreicht und die Figur angetippt: sagen, was dasteht. In der Ruhezeit bleibt es still.
    pub(super) fn sperre_vorlesen(&mut self) {
        let l = &self.lock_view;
        if !self.config.display.simple_view || !self.config.speech.on || !l.locked || l.quiet {
            return;
        }
        if self.sperre_gesagt.is_some_and(|t| t.elapsed() < SPERRE_PAUSE) {
            return;
        }
        self.sperre_gesagt = Some(Instant::now());
        let text = format!("{}. {}.", l.heading.trim_end_matches(['.', '!']), l.sub.trim_end_matches(['.', '!']));
        self.speak(ansagen::Kind::Hint, text);
    }
}

#[cfg(test)]
mod tests;
