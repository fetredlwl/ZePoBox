use super::super::suche::tests::play;
use super::*;
use crate::config::{ParentSettings, SearchConfig};

fn alles_an() -> SearchConfig {
    SearchConfig { display: true, wishes: true, tracks: true, playlists: true, sort_start: true, playlist_sort: true, ..SearchConfig::default() }
}

/// Wie die Eltern-App: Einstellung in die Datei, dann lädt die Box neu
async fn schalten(app: &mut App, an: bool) {
    let mut p = ParentSettings::from_config(&app.config);
    p.display.simple_view = an;
    std::fs::write(app.config.parent_settings_file(), serde_json::to_vec(&p).unwrap()).unwrap();
    app.reload().await;
}

/// Zwölf Zeichnungen, je Eintrag immer dieselbe, und gut zu erkennen
#[test]
fn zeichnungen_fest_je_eintrag() {
    let mut da = std::collections::HashSet::new();
    for i in 0..300 {
        let id = format!("eintrag-{i}");
        let t = zeichnung(&id);
        assert_eq!(t, zeichnung(&id));
        da.insert(t.icon);
    }
    assert_eq!(da.len(), ZEICHNUNGEN.len(), "jede kommt vor");
    // (fest verdrahtet: Ändert sich die Rechnung, hätte nach einem Update jeder Eintrag ein anderes Bild)
    for (id, nr) in [("a1", 11), ("r1", 4), ("p1", 2)] {
        assert_eq!(zeichnung(id).icon, ZEICHNUNGEN[nr].0, "{id}");
    }
    let farben: std::collections::HashSet<u32> = ZEICHNUNGEN.iter().map(|z| z.1).collect();
    assert_eq!(farben.len(), ZEICHNUNGEN.len(), "jede hat ihre Farbe");
    for (_, farbe) in ZEICHNUNGEN {
        assert!(crate::themes::contrast(farbe, TINTE) >= 4.5, "{farbe:08x}");
    }
}

/// Neue Box: aus. An und wieder aus: Alle anderen Einstellungen sind dieselben, auch Suche, Sortieren und Reihenfolge
#[tokio::test]
async fn einfache_ansicht_laesst_einstellungen_stehen() {
    assert!(!ParentSettings::default().display.simple_view, "ab Werk aus");
    let alt: ParentSettings = serde_json::from_str(r#"{"display":{"stage":false}}"#).unwrap();
    assert!(!alt.display.simple_view && !alt.display.stage, "Einstellungen von früher: aus");
    let mut p = play("einfach", alles_an());
    let app = &mut p.app;
    app.config.display.stage = false;
    app.config.display.scrollbar = "full".into();
    app.config.display.auto_read = true;
    app.suche.set_order("audiobook", vec![app.home[1].key(), app.home[0].key()]);
    schalten(app, false).await;
    let vorher = serde_json::to_value(ParentSettings::from_config(&app.config)).unwrap();
    let reihenfolge: Vec<String> = app.home.iter().map(|a| a.name.clone()).collect();
    assert_eq!(reihenfolge, ["Tilo", "Lumi"]);
    schalten(app, true).await;
    assert!(app.config.display.simple_view);
    assert_eq!(app.home.iter().map(|a| a.name.clone()).collect::<Vec<_>>(), reihenfolge, "die Reihenfolge des Kindes bleibt");
    // Neustart: bleibt an
    let mut neu = app.config.clone();
    neu.display.simple_view = false;
    neu.apply_parent_settings();
    assert!(neu.display.simple_view);
    schalten(app, false).await;
    assert_eq!(serde_json::to_value(ParentSettings::from_config(&app.config)).unwrap(), vorher);
}

/// Suche und Sortieren ruhen; ist das Kind gerade darin, geht es zur Startseite. Danach geht wieder alles
#[tokio::test]
async fn einfache_ansicht_ohne_suche_und_sortieren() {
    let mut p = play("einfach-suche", alles_an());
    let app = &mut p.app;
    app.on_command(Command::Search).await;
    assert!(app.screen == Screen::Search);
    schalten(app, true).await;
    assert!(app.screen == Screen::Home, "die Suche ist zu");
    app.on_command(Command::Search).await;
    assert!(app.screen == Screen::Home, "und bleibt zu");
    app.on_command(Command::SortStart).await;
    assert!(!app.search.sorting);
    app.popups.lock().unwrap().clear();
    app.on_command(Command::ListHeld).await;
    app.on_command(Command::TrackHeld).await;
    assert!(app.popups.lock().unwrap().is_empty(), "langes Drücken tut nichts");
    schalten(app, false).await;
    app.on_command(Command::SortStart).await;
    assert!(app.search.sorting, "wieder erlaubt");
    // beim Sortieren eingeschaltet: fertig
    schalten(app, true).await;
    assert!(!app.search.sorting);
    schalten(app, false).await;
    app.on_command(Command::Search).await;
    assert!(app.screen == Screen::Search);
}

/// Umschalten, während etwas läuft: Die Musik läuft weiter, die Seite bleibt
#[tokio::test]
async fn einfache_ansicht_beim_hoeren_umschalten() {
    let mut p = play("einfach-laeuft", SearchConfig::default());
    let app = &mut p.app;
    app.play_item("r1", false, Screen::Home);
    assert!(app.screen == Screen::Player && app.current.is_some());
    for an in [true, false] {
        schalten(app, an).await;
        assert!(app.screen == Screen::Player && app.current.as_ref().is_some_and(|c| c.item == "r1"));
    }
    // eigene Zeichnung nur in der Einfachen Ansicht und nur ohne Bild
    assert!(app.zeichnung("a1", "").is_none());
    schalten(app, true).await;
    assert!(app.zeichnung("a1", "").is_some() && app.zeichnung("a1", "https://bilder.example/1.jpg").is_none());
}

/// Sperrbild: Ein Tipp auf die Figur liest beim Tageslimit einmal in der Minute vor, in der Ruhezeit nie; ohne
/// Einfache Ansicht und ohne Sprache auch nicht
#[tokio::test]
async fn sperrbild_vorlesen_nur_beim_tageslimit() {
    let mut p = play("einfach-sperre", SearchConfig::default());
    let app = &mut p.app;
    let gesagt = async |app: &mut App| {
        let vorher = app.speech.pending;
        app.on_command(Command::LockSay).await;
        app.speech.pending - vorher
    };
    app.config.speech.on = true;
    app.lock_view = LockView { locked: true, heading: "Heute war genug Musik".into(), sub: "Morgen geht's weiter".into(), ..LockView::default() };
    assert_eq!(gesagt(app).await, 0, "Einfache Ansicht ist aus");
    app.config.display.simple_view = true;
    app.config.speech.on = false;
    assert_eq!(gesagt(app).await, 0, "Sprache ist aus");
    app.config.speech.on = true;
    app.lock_view.quiet = true;
    assert_eq!(gesagt(app).await, 0, "Ruhezeit");
    app.lock_view.quiet = false;
    assert_eq!(gesagt(app).await, 1);
    assert_eq!(gesagt(app).await, 0, "zweimal getippt: ein Satz");
    app.sperre_gesagt = Instant::now().checked_sub(Duration::from_secs(61));
    assert_eq!(gesagt(app).await, 1, "eine Minute später wieder");
    app.sperre_gesagt = None;
    app.lock_view.locked = false;
    assert_eq!(gesagt(app).await, 0, "nicht gesperrt");
}
