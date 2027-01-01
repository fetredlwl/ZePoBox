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

/// Gemerkt ist Lied 50. Bis zum Weiterhören fallen vorn Lieder weg, und derselbe Name steht weit dahinter noch einmal: Es spielt Lied 50,
/// nicht das, was jetzt an Nummer 50 steht. Welches der beiden gemeint war, weiß die Box nicht: Es ist das, das näher an der 50 steht
#[test]
fn weiterhoeren_kuerzer_und_weit_hinten_doppelt() {
    let mut schlecht = vec![];
    for vorige in [Vorige::Playlist, Vorige::Gehoert] {
        for weg in [1_usize, 3, 10] {
            for dahinter in [5_usize, 20, 40, 70, 90] {
                let (laeuft, nummer, hinweis, spielt) = std::thread::spawn(move || {
                    let rt = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap();
                    rt.block_on(async move {
                        let mut w = Welt::neu(lang::eigene(8_000 + weg as u64), Lage::FremdLang { zufall: false }).await;
                        (w.sp.zufall, w.sp.grenze, w.sp.vorige) = (false, 20, vorige);
                        w.sp.fremd = (1..=143).map(|n| if n == 50 + dahinter { "Lied 50".into() } else { format!("Lied {n}") }).collect();
                        seite::fremd_mit(&w.sp.fremd);
                        w.p.app.play_item("f1", false, Screen::Home);
                        w.ruhe(false).await;
                        w.sp.takt = Takt::Langsam;
                        w.tipp(49).await;
                        w.p.app.stop_playing();
                        w.treiben().await;
                        w.sp.fremd.drain(..weg);
                        seite::fremd_mit(&w.sp.fremd);
                        w.p.app.popups.lock().unwrap().clear();
                        w.p.app.play_item("f1", true, Screen::Home);
                        w.treiben().await;
                        (w.sp.jetzt.clone(), w.sp.davor.len() + 1, !w.p.app.popups.lock().unwrap().is_empty(), w.sp.spielt && w.sp.laut == 100)
                    })
                })
                .join()
                .unwrap_or(("Absturz".into(), 0, false, false));
                let nah = weg.min(dahinter.abs_diff(weg));
                if (laeuft.as_str(), nummer.abs_diff(50), hinweis, spielt) != ("Lied 50", nah, false, true) {
                    schlecht.push(format!("{vorige:?}, vorn {weg} weg, noch einmal {dahinter} dahinter: es läuft {laeuft} an Nummer {nummer}, spielt {spielt}, Hinweis {hinweis}"));
                }
            }
        }
    }
    println!("KUERZER: {} von 30 falsch\n{}", schlecht.len(), schlecht.join("\n"));
    assert!(schlecht.is_empty());
}
