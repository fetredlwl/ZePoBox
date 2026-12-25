//! Themes des Displays wie im Fork: Sonnenhof (ab Werk), die Farb-Themes der MuPiBox im km-Aufbau und die
//! Weltkugel (mit eigenem Hintergrundbild, das Foto des Forks darf nicht weitergegeben werden).
//! Die Farben stammen aus `themes/<id>.css` des Forks; `themes_data.rs` wird daraus erzeugt.

include!("themes_data.rs");

/// Ab Werk
pub const DEFAULT: &str = "sonnenhof";

/// Das Theme mit dieser Kennung (unbekannt: das ab Werk)
pub fn find(id: &str) -> &'static Theme {
    THEMES.iter().find(|t| t.id == id).unwrap_or(&THEMES[0])
}

pub fn exists(id: &str) -> bool {
    THEMES.iter().any(|t| t.id == id)
}

/// Hintergrundbild (nur Sonnenhof und Weltkugel; die Farb-Themes haben ihre Grundfarbe)
pub fn background(id: &str) -> Option<&'static [u8]> {
    match id {
        "sonnenhof" => Some(include_bytes!("../ui/assets/sonnenhof/background.svg")),
        "earth" => Some(include_bytes!("../ui/assets/themes/earth/background.svg")),
        _ => None,
    }
}

/// Farbe über einer anderen (die obere darf durchscheinen)
fn over(top: u32, ground: u32) -> u32 {
    let a = top >> 24;
    [16, 8, 0].iter().fold(0xFF00_0000, |out, s| out | ((((top >> s) & 0xFF) * a + ((ground >> s) & 0xFF) * (255 - a)) / 255) << s)
}

/// Worauf die Schrift des Sperrbilds steht
fn lock_ground(c: &Colors) -> u32 {
    over(c.lock_shade, c.lock_bg)
}

/// Schrift und Zeichen auf dem Sperrbild: die Schriftfarbe des Themes, wenn sie gut zu lesen ist, sonst Weiß oder Schwarz
pub fn lock_ink(c: &Colors) -> u32 {
    let ground = lock_ground(c);
    if contrast(c.on_bg, ground) >= 4.5 {
        return c.on_bg;
    }
    if contrast(0xFFFF_FFFF, ground) >= contrast(0xFF00_0000, ground) { 0xFFFF_FFFF } else { 0xFF00_0000 }
}

/// Rand um „Zu“ und den laufenden Titel der Titelliste, wenn ihre Farbe dem Blatt zu ähnlich ist (0: keiner nötig)
pub fn accent_edge(c: &Colors) -> u32 {
    if contrast(c.apricot, c.sheet) >= 3.0 { 0 } else { c.ink }
}

/// Einfache Ansicht: Rand um die Knöpfe, wenn sie sich kaum vom Hintergrund oder vom Kopfband abheben (0: keiner nötig)
pub fn simple_edge(t: &Theme) -> u32 {
    let c = &t.colors;
    // (Sonnenhof und Weltkugel: helles Bild bzw. dunkles Bild, dort zählt der Grundton)
    let grund = if t.legacy { vec![c.night, over(c.band, c.night)] } else { vec![c.night] };
    if grund.iter().all(|g| contrast(c.btn, *g) >= 3.0) { 0 } else { c.on_btn }
}

/// Einfache Ansicht: Zeichen auf dem großen Knopf in der Akzentfarbe
pub fn simple_play_ink(c: &Colors) -> u32 {
    if contrast(c.ink, c.apricot) >= 3.0 {
        c.ink
    } else if contrast(0xFFFF_FFFF, c.apricot) >= contrast(0xFF00_0000, c.apricot) {
        0xFFFF_FFFF
    } else {
        0xFF00_0000
    }
}

/// Kontrast nach WCAG (deckende Farben)
pub fn contrast(a: u32, b: u32) -> f64 {
    let lum = |c: u32| {
        let ch = |s: u32| {
            let v = f64::from((c >> s) & 0xFF) / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_sound() {
        assert_eq!(THEMES[0].id, DEFAULT);
        assert_eq!(find("gibt-es-nicht").id, DEFAULT);
        let mut ids: Vec<&str> = THEMES.iter().map(|t| t.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), THEMES.len(), "Kennungen doppelt");
        for t in THEMES {
            assert!(!t.label.is_empty() && !t.cover.is_empty() && !t.mascot.is_empty(), "{}", t.id);
            // die Schrift ist auf ihrem Grund zu lesen: Namensleiste, Knöpfe, Sperrbildschirm
            let c = &t.colors;
            for (fg, bg, what) in [(c.ink, c.cream, "Namensleiste"), (c.on_btn, c.btn, "Knopf"), (c.on_bg, c.lock_bg, "Sperrbildschirm")] {
                assert!(contrast(fg, bg) >= 3.0, "{}: {what} {:.1}", t.id, contrast(fg, bg));
            }
        }
        assert!(background("earth").is_some() && background("red").is_none());
    }

    /// Sperrbild: Text überall gut zu lesen (4,5:1), das WLAN-Zeichen zu sehen (3:1), über Grund und Abdunklung
    #[test]
    fn sperrbild_in_allen_farben_lesbar() {
        for t in THEMES {
            let k = contrast(lock_ink(&t.colors), lock_ground(&t.colors));
            assert!(k >= 4.5, "{}: {k:.1}", t.id);
        }
    }

    /// Einfache Ansicht: Jeder Knopf hebt sich vom Grund ab (selbst oder mit Rand), sein Zeichen vom Knopf, der Name
    /// ist gut zu lesen
    #[test]
    fn einfache_ansicht_in_allen_farben_erkennbar() {
        for t in THEMES {
            let c = &t.colors;
            let band = over(c.band, c.night);
            let edge = simple_edge(t);
            for grund in if t.legacy { vec![c.night, band] } else { vec![c.night] } {
                let k = if edge == 0 { contrast(c.btn, grund) } else { contrast(edge, c.btn).max(contrast(edge, grund)) };
                assert!(k >= 3.0, "{}: Knopf {k:.1}", t.id);
            }
            assert!(contrast(c.on_btn, c.btn) >= 3.0, "{}: Zeichen", t.id);
            assert!(contrast(simple_play_ink(c), c.apricot) >= 3.0, "{}: Pause", t.id);
            for (grund, was) in [(c.cream, "Name"), (c.moon, "Name beim Vorlesen")] {
                let k = contrast(c.ink, over(grund, c.night));
                assert!(k >= 4.5, "{}: {was} {k:.1}", t.id);
            }
        }
    }

    /// Titelliste: „Zu“ und der laufende Titel heben sich vom Blatt ab, mit ihrer Farbe oder mit einem Rand
    #[test]
    fn titelliste_hebt_sich_ab() {
        for t in THEMES {
            let (c, edge) = (&t.colors, accent_edge(&t.colors));
            let k = if edge == 0 { contrast(c.apricot, c.sheet) } else { contrast(edge, c.sheet).min(contrast(edge, c.apricot)) };
            assert!(k >= 3.0, "{}: {k:.1}", t.id);
        }
    }
}
