//! Ein Kind folgt dem Hinweis „Tipp es noch einmal an“: Soloist ist langsam, der Sprung weit, und es tippt immer dieselbe Zeile, bis
//! das Lied da ist. Jeder Tipp muss die Box näher heranbringen, sonst kommt sie nie an

use super::*;

/// So viele Lieder fehlen noch (gezählt an dem, was wirklich läuft)
fn fehlen(w: &Welt, ziel: usize) -> usize {
    w.sp.lieder.iter().position(|l| *l == w.sp.jetzt).unwrap().abs_diff(ziel)
}

/// Von Zeile `von` nach `ziel`, mit so viel Tipps wie nötig. Was nicht stimmt, steht im Ergebnis
async fn bis_es_da_ist(nr: u64, r: Regler, von: usize, ziel: usize) -> Vec<String> {
    let was = format!("{:?} {:?}, von {} nach {}", r.takt, r.vorige, von + 1, ziel + 1);
    let mut w = fremde(nr, Regler { takt: Takt::Langsam, ..r }, lieder(143)).await;
    if von > 0 {
        w.tipp(von).await;
        assert_eq!(w.sp.jetzt, format!("Lied {}", von + 1), "{was}: der Anfang");
    }
    w.sp.takt = r.takt;
    let (mut f, mut weg, name) = (vec![], vec![fehlen(&w, ziel)], format!("Lied {}", ziel + 1));
    // (in den erlaubten 30 s schafft er bei 0,15 s je Lied 200, sonst entsprechend weniger; ein Stillstand kostet einen Tipp mehr)
    let je_tipp = match r.takt {
        Takt::Langsamer(n) => 200 / n,
        Takt::LangsamUndStockt(_) => 40,
        _ => 200,
    };
    let erlaubt = weg[0].div_ceil(je_tipp) + 2;
    for _ in 0..12 {
        w.p.app.popups.lock().unwrap().clear();
        w.tipp(ziel).await;
        weg.push(fehlen(&w, ziel));
        if w.p.app.now.status == Status::Playing && w.sp.spielt {
            break;
        }
        if w.p.app.popups.lock().unwrap().is_empty() {
            f.push(format!("still ohne Hinweis nach Tipp {}", weg.len() - 1));
        }
    }
    let tipps = weg.len() - 1;
    println!("GEDULD {was}: {tipps} Tipps (erlaubt {erlaubt}), es fehlten {weg:?}");
    if (w.sp.jetzt.as_str(), w.sp.spielt, w.sp.laut) != (&name, true, 100) {
        f.push(format!("nicht angekommen: {} spielt {} laut {}", w.sp.jetzt, w.sp.spielt, w.sp.laut));
    } else if w.zeigt().track != name || w.zeigt().track_index != ziel {
        f.push(format!("oben steht {} in Zeile {}", w.zeigt().track, w.zeigt().track_index + 1));
    }
    if tipps > erlaubt {
        f.push(format!("{tipps} Tipps statt höchstens {erlaubt}"));
    }
    if weg.windows(2).any(|p| p[1] >= p[0] && p[0] > 0) {
        f.push("ein Tipp brachte nichts".into());
    }
    f.into_iter().map(|f| format!("{was}: {f}, es fehlten {weg:?}")).collect()
}

#[tokio::test(start_paused = true)]
async fn nach_dem_hinweis_kommt_jeder_tipp_naeher() {
    let takte = [Takt::Langsamer(3), Takt::Langsamer(5), Takt::Langsamer(10), Takt::LangsamUndStockt(true), Takt::LangsamUndStockt(false), Takt::Stockt(15, true), Takt::Stockt(15, false)];
    let mut fehler = vec![];
    for (i, takt) in takte.into_iter().enumerate() {
        for (k, (von, ziel)) in [(0, 142), (0, 119), (0, 77), (142, 20), (100, 60), (30, 110)].into_iter().enumerate() {
            let r = Regler { takt, vorige: if (i + k) % 2 == 0 { Vorige::Playlist } else { Vorige::Gehoert }, ..NORMAL };
            fehler.extend(bis_es_da_ist((i * 10 + k) as u64, r, von, ziel).await);
        }
    }
    assert!(fehler.is_empty(), "{} Fehler:\n{}", fehler.len(), fehler.join("\n"));
}
