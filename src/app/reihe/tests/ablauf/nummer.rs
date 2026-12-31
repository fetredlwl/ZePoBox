//! Rückmeldung 31.12.2026 (0.0.24): Lied 78 angetippt, und die Box blieb bei „Lied 21“. Soloist nennt nur ein Fenster um das
//! laufende Lied; wie viele vorige darin stehen, sagt nichts über die Nummer.

use super::*;
use crate::titel::tests as seite;

const GRENZEN: [usize; 4] = [10, 20, 50, usize::MAX];
const ZIELE: [usize; 9] = [20, 21, 22, 38, 78, 100, 101, 120, 143];

/// Eine fremde Playlist mit so vielen Liedern läuft bei Lied 1
async fn welt(nr: u64, anzahl: usize, grenze: usize, zufall: bool) -> Welt {
    let mut w = Welt::neu(lang::eigene(nr), Lage::FremdLang { zufall }).await;
    (w.sp.zufall, w.sp.grenze) = (zufall, grenze);
    w.sp.fremd = (1..=anzahl).map(|n| format!("Lied {n}")).collect();
    seite::fremd_mit(&w.sp.fremd);
    w.p.app.play_item("f1", false, Screen::Home);
    w.ruhe(false).await;
    w.sp.takt = Takt::Langsam;
    w.p.app.popups.lock().unwrap().clear();
    w
}

/// Richtiges Lied, richtige Nummer, kein falscher Name, keine Meldung, Ton an. Ergebnis: was nicht stimmt
fn pruefen(w: &Welt, lied: &str, was: &str) -> Vec<String> {
    let z = w.zeigt();
    let mut fehler = vec![];
    let mut soll = |gut: bool, text: String| if !gut { fehler.push(format!("{was}: {text}")) };
    soll(w.sp.jetzt == lied, format!("es läuft {} statt {lied}", w.sp.jetzt));
    soll(z.track == w.sp.jetzt, format!("oben steht {}, es läuft {}", z.track, w.sp.jetzt));
    soll(z.tracks.get(z.track_index) == Some(&w.sp.jetzt), format!("markiert ist {:?}", z.tracks.get(z.track_index)));
    if !w.p.app.shuffle {
        let nummer = w.sp.lieder.iter().position(|l| *l == w.sp.jetzt).unwrap() + 1;
        soll(z.counter == format!("{nummer} / {}", w.sp.lieder.len()), format!("Zahl {:?} statt {nummer}", z.counter));
        let falsch = z.tracks.iter().enumerate().filter(|(n, t)| !t.ends_with(OHNE_NAMEN) && w.sp.lieder.get(*n) != Some(t)).count();
        soll(falsch == 0, format!("{falsch} falsche Namen"));
    }
    let hinweise = w.p.app.popups.lock().unwrap().clone();
    soll(hinweise.is_empty(), format!("Hinweis {hinweise:?}"));
    soll(w.sp.spielt && w.sp.laut == 100 && w.p.app.now.status == Status::Playing, format!("spielt {}, laut {}, {:?}", w.sp.spielt, w.sp.laut, w.p.app.now.status));
    soll(w.sp.da_nach * 150 <= 30_000, format!("{} s", w.sp.da_nach * 150 / 1000));
    fehler
}

fn melden(fehler: &[String]) {
    assert!(fehler.is_empty(), "{} Fehler:\n{}", fehler.len(), fehler[..fehler.len().min(25)].join("\n"));
}

/// Alle Ziele hintereinander, vorwärts und zurück, während es läuft oder angehalten ist
async fn hin_und_her(grenze: usize, anzahl: usize) {
    let ziele: Vec<usize> = ZIELE.into_iter().filter(|z| *z <= anzahl).collect();
    let mut fehler = vec![];
    for pausiert in [false, true] {
        // (jedes Ziel von Lied 1 aus, das genügt mit einer Grenze; dann alle nacheinander von einem zum anderen)
        for &ziel in ziele.iter().filter(|_| grenze == 20) {
            let was = format!("Grenze {grenze}, {anzahl} Lieder, pausiert {pausiert}, 1 -> {ziel}");
            let mut w = welt(ziel as u64, anzahl, grenze, false).await;
            if pausiert {
                w.p.app.on_command(Command::TogglePlay).await;
                w.treiben().await;
            }
            let gezeigt = w.tipp(ziel - 1).await;
            fehler.extend(pruefen(&w, &format!("Lied {ziel}"), &was));
            let fremd = gezeigt.iter().filter(|(_, n)| *n != ziel - 1).count();
            if fremd > 0 {
                fehler.push(format!("{was}: {fremd} andere Nummern unterwegs"));
            }
            // … und von dort weiter wie immer
            if ziel < anzahl {
                w.p.app.on_command(Command::Next).await;
                w.treiben().await;
                fehler.extend(pruefen(&w, &format!("Lied {}", ziel + 1), &format!("{was}, weiter")));
            }
        }
        let mut w = welt(500, anzahl, grenze, false).await;
        for &ziel in ziele.iter().chain(ziele.iter().rev()).chain([&2, &ziele[ziele.len() - 1], &1]) {
            if pausiert {
                w.p.app.on_command(Command::TogglePlay).await;
                w.treiben().await;
            }
            let von = w.sp.jetzt.clone();
            w.tipp(ziel - 1).await;
            fehler.extend(pruefen(&w, &format!("Lied {ziel}"), &format!("Grenze {grenze}, {anzahl} Lieder, pausiert {pausiert}, {von} -> {ziel}")));
        }
    }
    melden(&fehler);
}

#[tokio::test(start_paused = true)]
async fn jedes_ziel_143_grenze_20() {
    hin_und_her(20, 143).await;
}

#[tokio::test(start_paused = true)]
async fn jedes_ziel_143_andere_grenzen() {
    for grenze in [10, 50, usize::MAX] {
        hin_und_her(grenze, 143).await;
    }
}

#[tokio::test(start_paused = true)]
async fn jedes_ziel_40() {
    for grenze in GRENZEN {
        hin_und_her(grenze, 40).await;
    }
}

/// „Weiterhören“ bei Lied n, und gleich nach dem Start ein Tipp auf Lied n
#[tokio::test(start_paused = true)]
async fn frisch_gestartet() {
    let mut fehler = vec![];
    for grenze in GRENZEN {
        for anzahl in [40, 143] {
            for ziel in ZIELE.into_iter().filter(|z| *z <= anzahl) {
                let was = format!("Grenze {grenze}, {anzahl} Lieder, Weiterhören bei {ziel}");
                let mut w = welt(ziel as u64, anzahl, grenze, false).await;
                let uri = w.p.app.titel.uri.clone();
                w.p.app.spotify.send(SpotifyCmd::Play { uri, track: ziel as u32 - 1, position_ms: 42_000, shuffle: false });
                (w.sp.uhr, w.sp.da_nach) = (0, 0);
                w.treiben().await;
                fehler.extend(pruefen(&w, &format!("Lied {ziel}"), &was));
                // von dort zurück und wieder hin
                for dann in [1, ziel] {
                    w.tipp(dann - 1).await;
                    fehler.extend(pruefen(&w, &format!("Lied {dann}"), &format!("{was}, dann {dann}")));
                }
                // die Kachel angetippt und sofort das Lied, bevor Soloist etwas gesagt hat
                w.p.app.stop_playing();
                w.treiben().await;
                w.p.app.play_item("f1", false, Screen::Home);
                w.hintergrund().await;
                w.tipp(ziel - 1).await;
                fehler.extend(pruefen(&w, &format!("Lied {ziel}"), &format!("{was}, sofort getippt")));
            }
        }
    }
    melden(&fehler);
}

/// Noch einmal getippt, während die Box unterwegs ist: dasselbe Lied oder ein anderes
#[tokio::test(start_paused = true)]
async fn zweimal_getippt() {
    let mut fehler = vec![];
    for grenze in GRENZEN {
        for (erst, dann) in [(78, 78), (78, 22), (22, 143), (120, 101), (143, 1), (38, 39)] {
            let mut w = welt(erst as u64 * 1000 + dann as u64, 143, grenze, false).await;
            w.p.app.on_command(Command::Track(erst - 1)).await;
            while let Ok(c) = w.rx.try_recv() {
                for v in w.probe.befehl(c) {
                    w.auftrag(v);
                }
            }
            for _ in 0..12 {
                let v = w.sp.auftraege.pop_front();
                v.iter().for_each(|v| w.sp.befehl(v));
                while let Some(m) = w.sp.antworten.pop_front() {
                    for v in w.probe.meldung(&m) {
                        w.auftrag(v);
                    }
                }
            }
            w.tipp(dann - 1).await;
            fehler.extend(pruefen(&w, &format!("Lied {dann}"), &format!("Grenze {grenze}, {erst} und gleich {dann}")));
        }
    }
    melden(&fehler);
}

/// Mit „Zufall“, eingeschaltet, ausgeschaltet und mittendrin umgeschaltet: Es kommt das angetippte Lied, und markiert ist das laufende
#[tokio::test(start_paused = true)]
async fn mit_zufall() {
    let mut fehler = vec![];
    for grenze in GRENZEN {
        for anzahl in [40, 143] {
            for (nr, zuerst) in [(1, true), (2, false)] {
                let mut w = welt(nr, anzahl, grenze, zuerst).await;
                for runde in 0..4 {
                    for ziel in ZIELE.into_iter().filter(|z| *z <= anzahl) {
                        let was = format!("Grenze {grenze}, {anzahl} Lieder, erst {zuerst}, Runde {runde}, Zufall {}, Platz {ziel}", w.p.app.shuffle);
                        // (gemischt kennt die Box nur, was Soloist schon genannt hat)
                        let ziel = ziel.min(w.zeigt().tracks.len());
                        let lied = w.zeigt().tracks[ziel - 1].clone();
                        w.tipp(ziel - 1).await;
                        let lied = if lied.ends_with(OHNE_NAMEN) { w.sp.jetzt.clone() } else { lied };
                        fehler.extend(pruefen(&w, &lied, &was));
                    }
                    let vorher = w.sp.jetzt.clone();
                    w.p.app.on_command(Command::Shuffle).await;
                    (w.sp.uhr, w.sp.da_nach) = (0, 0);
                    w.treiben().await;
                    fehler.extend(pruefen(&w, &vorher, &format!("Grenze {grenze}, {anzahl} Lieder, erst {zuerst}, umgeschaltet {runde}")));
                }
            }
        }
    }
    melden(&fehler);
}

/// Lied für Lied gehört, 143 Stück: Die Nummer zählt mit, und die Namen hinter Lied 100 kommen dazu
#[tokio::test(start_paused = true)]
async fn lied_fuer_lied() {
    let mut fehler = vec![];
    for grenze in GRENZEN {
        let mut w = welt(1, 143, grenze, false).await;
        for n in 2..=143 {
            w.sp.weiter();
            w.sp.titel();
            w.treiben().await;
            fehler.extend(pruefen(&w, &format!("Lied {n}"), &format!("Grenze {grenze}, gehört bis {n}")));
        }
        let ohne = w.zeigt().tracks.iter().filter(|t| t.ends_with(OHNE_NAMEN)).count();
        if ohne > 0 {
            fehler.push(format!("Grenze {grenze}: {ohne} Namen fehlen noch"));
        }
    }
    melden(&fehler);
}
