//! Weiterhören bei einem Lied, dessen Name mehrfach in der Playlist steht: Es muss die gemerkte Nummer spielen, nicht der Namensvetter.

use super::*;
use crate::titel::tests as seite;

/// Was, wie viele Lieder, jede wievielte Nummer geprüft wird (alle dauert minutenlang; 1 und 86 sind immer dabei), Name
type Muster = (&'static str, usize, usize, fn(usize) -> String);
const MUSTER: [Muster; 5] = [
    ("fast alle doppelt, 143", 143, 5, |n| if n % 3 == 0 { "Zwischenspiel".into() } else { format!("Kapitel {}", n % 17) }),
    ("jedes zehnte heißt Zwischenspiel, 143", 143, 1, |n| if n % 10 == 0 { "Zwischenspiel".into() } else { format!("Lied {n}") }),
    ("ein Paar: 1 und 86 gleich, 143", 143, 1, |n| if n == 86 { "Lied 1".into() } else { format!("Lied {n}") }),
    ("sechs Folgen mit Kapitel 1 bis 10, 60", 60, 5, |n| format!("Kapitel {}", (n - 1) % 10 + 1)),
    ("vier Alben mit Intro, 45", 45, 1, |n| if n % 12 == 1 { "Intro".into() } else { format!("Lied {n}") }),
];

#[test]
fn weiterhoeren_doppelt() {
    let mut schlecht = vec![];
    for (was, anzahl, stufe, name) in MUSTER {
        let (mut geprueft, mut falsch, mut ohne, mut beispiele) = (0, 0, 0, vec![]);
        for vorige in [Vorige::Playlist, Vorige::Gehoert] {
            for n in (1..=anzahl).step_by(stufe) {
                if (1..=anzahl).filter(|m| name(*m) == name(n)).count() < 2 {
                    continue;
                }
                let (laeuft, da, hinweis) = std::thread::spawn(move || {
                    let rt = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap();
                    rt.block_on(async move {
                        let mut w = Welt::neu(lang::eigene(7_000 + n as u64), Lage::FremdLang { zufall: false }).await;
                        (w.sp.zufall, w.sp.grenze, w.sp.vorige) = (false, 20, vorige);
                        w.sp.fremd = (1..=anzahl).map(name).collect();
                        seite::fremd_mit(&w.sp.fremd);
                        w.p.app.play_item("f1", false, Screen::Home);
                        w.ruhe(false).await;
                        w.sp.takt = Takt::Langsam;
                        w.tipp(n - 1).await;
                        let da = w.sp.davor.len() + 1 == n;
                        w.p.app.stop_playing();
                        w.treiben().await;
                        w.p.app.popups.lock().unwrap().clear();
                        w.p.app.play_item("f1", true, Screen::Home);
                        w.treiben().await;
                        (w.sp.davor.len() + 1, da, !w.p.app.popups.lock().unwrap().is_empty())
                    })
                })
                .join()
                .unwrap_or((0, true, false));
                // (der Tipp davor ging daneben: zählt hier nicht)
                if !da {
                    continue;
                }
                geprueft += 1;
                if laeuft != n {
                    falsch += 1;
                    ohne += usize::from(!hinweis);
                    beispiele.push(format!("{n}→{laeuft}"));
                }
            }
        }
        println!("DOPPELT {was}: {geprueft} geprüft, {falsch} falsches Lied, davon {ohne} ohne Hinweis {:?}", &beispiele[..beispiele.len().min(14)]);
        assert!(geprueft > 0, "{was}: nichts geprüft");
        if falsch > 0 {
            schlecht.push(format!("{was}: {beispiele:?}"));
        }
    }
    assert!(schlecht.is_empty(), "{schlecht:#?}");
}
