//! Tests zum Usability-Report vom 23.12.2026: je umgesetztem Punkt (U-01 … U-15), soweit ohne Box prüfbar.
use super::suche::tests::play;
use super::*;
use crate::config::SearchConfig;

const KOPFHOERER: &str = "00:11:22:33:44:55";
const LAUTSPRECHER: &str = "66:77:88:99:AA:BB";

/// Nächste Antwort aus den Einstellungen (Bluetooth, WLAN) abwarten und verarbeiten
async fn einstellungen(p: &mut super::suche::tests::Play) {
    let msg = tokio::time::timeout(Duration::from_secs(10), p.inbox.internal.recv()).await.unwrap().unwrap();
    if let Internal::Settings(msg) = msg {
        p.app.on_settings(msg).await;
    }
}

fn verbunden(p: &super::suche::tests::Play) -> Vec<String> {
    p.app.settings.bt.paired.iter().filter(|d| d.connected).map(|d| d.mac.clone()).collect()
}

/// U-01: Auf der Bluetooth-Seite verbindet ein Tipp einen gekoppelten Kopfhörer, ein zweiter trennt ihn
#[tokio::test]
async fn u01_kopfhoerer_auf_der_bluetooth_seite_verbinden_und_trennen() {
    let mut p = play("u01", SearchConfig::default());
    p.app.settings.bt = p.app.bt.status().await;
    assert!(verbunden(&p).is_empty());
    p.app.screen = Screen::Bluetooth;
    p.app.on_command(Command::BtChoose(KOPFHOERER.into())).await;
    assert!(p.app.settings.switching && p.app.settings.switching_mac == KOPFHOERER, "Zeile zeigt „verbindet …“");
    einstellungen(&mut p).await;
    einstellungen(&mut p).await;
    assert_eq!(verbunden(&p), [KOPFHOERER]);
    assert!(!p.app.settings.switching);
    // noch einmal: trennen
    p.app.on_command(Command::BtChoose(KOPFHOERER.into())).await;
    einstellungen(&mut p).await;
    einstellungen(&mut p).await;
    assert!(verbunden(&p).is_empty());
    // ein unbekanntes Gerät: nichts
    p.app.on_command(Command::BtChoose("AA:AA:AA:AA:AA:AA".into())).await;
    assert!(!p.app.settings.switching);
}

/// U-08: Ab zwei gekoppelten Kopfhörern wählt das Kind im Player, über welchen es hört; ein anderer trennt sich vorher
#[tokio::test]
async fn u08_hoeren_mit_waehlt_unter_mehreren_kopfhoerern() {
    let mut p = play("u08", SearchConfig::default());
    p.app.config.display.output_picker = true;
    p.app.bt.pair(LAUTSPRECHER).await.unwrap();
    p.app.settings.bt = p.app.bt.status().await;
    assert_eq!(p.app.settings.bt.paired.len(), 2);
    assert_eq!(verbunden(&p), [LAUTSPRECHER]);
    p.app.screen = Screen::Player;
    p.app.on_command(Command::OutputPick(KOPFHOERER.into())).await;
    einstellungen(&mut p).await;
    einstellungen(&mut p).await;
    assert_eq!(verbunden(&p), [KOPFHOERER], "der gewählte, nicht der zuletzt gekoppelte");
    // derselbe noch einmal: bleibt
    p.app.on_command(Command::OutputPick(KOPFHOERER.into())).await;
    assert!(!p.app.settings.switching);
    // „Box“: über den Lautsprecher der Box
    p.app.on_command(Command::OutputPick(String::new())).await;
    einstellungen(&mut p).await;
    einstellungen(&mut p).await;
    assert!(verbunden(&p).is_empty());
    // dürfen die Kinder nicht wechseln, geht es auch hier nicht
    p.app.config.display.output_picker = false;
    p.app.on_command(Command::OutputPick(KOPFHOERER.into())).await;
    assert!(!p.app.settings.switching);
}

/// U-08: Das Fenster zu öffnen trennt nichts; meldet sich der Kopfhörer nicht, steht es an seiner Kachel, bis man es
/// neu öffnet oder noch einmal versucht
#[tokio::test]
async fn u08_hoeren_mit_oeffnen_trennt_nicht() {
    let mut p = play("u08b", SearchConfig::default());
    p.app.config.display.output_picker = true;
    p.app.bt.connect(KOPFHOERER).await.unwrap();
    p.app.settings.bt = p.app.bt.status().await;
    p.app.screen = Screen::Player;
    p.app.on_command(Command::OutputOpen).await;
    assert!(!p.app.settings.switching);
    einstellungen(&mut p).await;
    assert_eq!(verbunden(&p), [KOPFHOERER]);
    // nicht gefunden
    p.app.bt.disconnect(KOPFHOERER).await.unwrap();
    p.app.settings.bt = p.app.bt.status().await;
    p.app.settings.switching = true;
    p.app.settings.switching_mac = KOPFHOERER.into();
    p.app.on_settings(SettingsMsg::Output(Err("aus".into()))).await;
    assert_eq!(p.app.settings.missing_mac, KOPFHOERER);
    assert!(!p.app.settings.switching);
    p.app.on_command(Command::OutputOpen).await;
    assert!(p.app.settings.missing_mac.is_empty(), "alte Meldung ist weg");
}

/// U-03: In der Einrichtung geht es ab dem zweiten Schritt einen Schritt zurück (nicht während ein Update lädt)
#[tokio::test]
async fn u03_einrichtung_einen_schritt_zurueck() {
    let mut p = play("u03", SearchConfig::default());
    p.app.wizard.setup.done = false;
    p.app.wizard.setup.step = crate::setup::Step::Update;
    assert!(p.app.setup_active());
    p.app.on_command(Command::SetupPrev).await;
    assert_eq!(p.app.wizard.setup.step, crate::setup::Step::Name, "Name falsch getippt: zurück zum Namen");
    p.app.on_command(Command::SetupPrev).await;
    assert_eq!(p.app.wizard.setup.step, crate::setup::Step::Wifi);
    p.app.on_command(Command::SetupPrev).await;
    p.app.on_command(Command::SetupPrev).await;
    assert_eq!(p.app.wizard.setup.step, crate::setup::Step::Welcome, "weiter zurück als zum Anfang geht es nicht");
    // während ein Update lädt, bleibt die Einrichtung stehen
    p.app.wizard.setup.step = crate::setup::Step::Update;
    p.app.wizard.update = wizard::UpdateState::Running;
    p.app.on_command(Command::SetupPrev).await;
    assert_eq!(p.app.wizard.setup.step, crate::setup::Step::Update);
}

/// U-07: Ein Hinweis, wo das Kind ihn sieht, bringt den Satz für das Kind mit; in den Einstellungen nicht
#[tokio::test]
async fn u07_hinweis_fuer_kinder_mit_satz() {
    let mut p = play("u07", SearchConfig::default());
    p.app.screen = Screen::Home;
    p.app.popup("Spotify ist mit keinem Konto verbunden.");
    let msg = tokio::time::timeout(Duration::from_secs(2), p.inbox.internal.recv()).await.unwrap().unwrap();
    assert!(matches!(msg, Internal::HintShown { startet: false }), "der Satz kommt nicht");
    // in den Einstellungen sind die Eltern da: kein Satz
    p.app.screen = Screen::Wifi;
    p.app.popup("Das WLAN ließ sich nicht löschen.");
    assert!(tokio::time::timeout(Duration::from_millis(300), p.inbox.internal.recv()).await.is_err());
    // der Satz ist einstellbar, leer heißt ab Werk
    let mut c = crate::config::SpeechConfig::default();
    assert!(c.hint);
    assert_eq!(c.hint_text(), "Das geht gerade nicht. Hol bitte Mama oder Papa.");
    c.text_hint = "  Ruf bitte Oma.\n ".into();
    assert_eq!(c.clamped().hint_text(), "Ruf bitte Oma.");
}

/// U-13: Aus „Weiterhören“ geht eine Folge immer an der gemerkten Stelle weiter, auch wenn die Folgenliste
/// von vorn beginnt (Schalter aus) oder die Stelle dort schon zu alt wäre
#[tokio::test]
async fn u13_weiterhoeren_haelt_was_es_verspricht() {
    let mut p = play("u13", SearchConfig::default());
    p.app.mark_episode("p1", "2", 400_000, 1_000_000, false);
    p.app.config.display.episode_resume = false;
    assert_eq!(p.app.episode_start_with("p1", "2", false), 0, "Folgenliste: von vorn, wie eingestellt");
    assert_eq!(p.app.episode_start_with("p1", "2", true), 397_000, "Weiterhören: an der Stelle");
    p.app.config.display.episode_resume = true;
    p.app.config.display.episode_days = 1;
    p.app.state.episodes.get_mut(&State::episode_key("p1", "2")).unwrap().updated -= 5 * 86_400;
    assert_eq!(p.app.episode_start_with("p1", "2", false), 0);
    assert_eq!(p.app.episode_start_with("p1", "2", true), 397_000);
}

/// U-04: dieselben Dinge heißen überall gleich (Display, Eltern-App, Hilfe, Suchwörter)
#[test]
fn u04_einheitliche_woerter() {
    let alt = [
        "Eltern-WebApp", "Eltern-Seite", "Eltern-Setup", "Netz hinzufügen", "WLAN-Name (SSID)", "Netzname (SSID)", "IP-Adresse der Box",
        "\"Router: \"", "Cover-Flow-Ansicht", "Hörbuch/Hörspiel", "Playlist-Präfix", "Das Präfix", "Verstecktes Netz",
        "„Einstellungen: ", "Hörspiele, Musik oder Sonstiges", "Verwaltete Inhalte<", "'Verwaltete Inhalte'", "Reiter am Display", "Ordner oder Künstler", "Vom Sync", "Farb-Themes",
        "Jetzt abgleichen", "Neues Zeitfenster", "Lampe im Taster", "im Vorrat", "Letzter Tag'", "name: \"Netzwerk\"", "['Netzwerk'",
    ];
    let mut dateien: Vec<std::path::PathBuf> = vec!["ui/app.slint".into(), "src/config.rs".into(), "src/app/settings.rs".into(), "src/web.rs".into()];
    for e in std::fs::read_dir("web").unwrap().flatten() {
        if e.path().extension().is_some_and(|x| x == "js") {
            dateien.push(e.path());
        }
    }
    for datei in dateien {
        let text = std::fs::read_to_string(&datei).unwrap();
        for wort in alt {
            // (Kommentare dürfen die alten Namen nennen, z. B. „wie im Fork“)
            let treffer = text.lines().filter(|l| l.contains(wort) && !l.trim_start().starts_with("//")).count();
            assert_eq!(treffer, 0, "„{wort}“ steht noch in {}", datei.display());
        }
    }
}

/// Usability-Report 24.12.2026, E-05: Jeder Weg „Einstellungen › X“ in App, Handbuch, Meldungen und Anleitungen nennt eine
/// Seite, die es unter diesem Namen gibt
#[test]
fn e05_wege_zu_den_einstellungen_stimmen() {
    let app = std::fs::read_to_string("web/app.js").unwrap();
    let seiten = app.split("const PAGES = {").nth(1).unwrap().split("\nconst GROUPS").next().unwrap();
    let namen: Vec<&str> = seiten.lines().filter_map(|l| l.split("title: '").nth(1)?.split('\'').next()).filter(|n| !n.is_empty()).collect();
    assert!(namen.len() > 25 && namen.contains(&"Farben"));
    let mut dateien: Vec<std::path::PathBuf> = ["ui/app.slint", "README.md", "docs/sd-karte.md", "docs/updates.md"].map(Into::into).to_vec();
    let mut ordner: Vec<std::path::PathBuf> = vec!["web".into(), "src".into()];
    while let Some(o) = ordner.pop() {
        for e in std::fs::read_dir(o).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                ordner.push(p);
            // (https.js nennt die Wege im Handy, diese Datei verbotene Wörter)
            } else if p.extension().is_some_and(|x| x == "js" || x == "rs") && !p.ends_with("https.js") && !p.ends_with("usability.rs") {
                dateien.push(p);
            }
        }
    }
    let mut wege = 0;
    for datei in dateien {
        let text = std::fs::read_to_string(&datei).unwrap().replace("&amp;", "&").replace("<b>", "").replace("**", "");
        for (i, _) in text.match_indices("Einstellungen › ") {
            let davor: String = text[..i].chars().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect();
            let ziel = text[i + "Einstellungen › ".len()..].trim_start();
            // (die Einstellungen einer MuPiBox und die am Display der Box haben eigene Namen)
            if davor.contains("MuPiBox") || davor.contains("ihrer") || davor.ends_with("Display: ") || ziel.starts_with("Netzwerk") {
                continue;
            }
            wege += 1;
            let kurz: String = ziel.chars().take(50).collect();
            assert!(namen.iter().any(|n| ziel.starts_with(n)), "{}: „Einstellungen › {kurz}“ gibt es nicht", datei.display());
        }
    }
    assert!(wege > 30, "{wege}");
}

/// Rückmeldung 24.12.2026 (Kopfhörer zu laut): Ein neuer Ausgang bekommt sofort die Lautstärke der Box, nicht seine
/// eigene; zu laut heißt zurück; beim Ausblenden stellt das Ausblenden selbst
#[tokio::test]
async fn neuer_ausgang_bekommt_sofort_die_lautstaerke_der_box() {
    let mut p = play("ausgang", SearchConfig::default());
    p.app.volume = 30;
    let grenze = p.app.volume_cap();
    assert!(grenze > 30 && grenze < 100);
    assert_eq!(p.app.on_ausgang(ausgang(40, "box", 30)).await, Some(30), "der erste: einmal stellen");
    assert_eq!(p.app.on_ausgang(ausgang(40, "box", 30)).await, None);
    // neuer Ausgang mit 100 %
    assert_eq!(p.app.on_ausgang(ausgang(41, "box", 100)).await, Some(30));
    // Der Ausgang steht anders, als die Box es anzeigt: lauter wie leiser zurück
    assert_eq!(p.app.on_ausgang(ausgang(41, "box", grenze + 1)).await, Some(30));
    assert_eq!(p.app.on_ausgang(ausgang(41, "box", 10)).await, Some(30), "heimlich leiser");
    assert_eq!(p.app.on_ausgang(ausgang(41, "box", 30)).await, None);
    // Schlaftimer blendet aus: nicht dazwischenfunken, der neue Ausgang kommt danach dran
    let jetzt = Instant::now();
    p.app.sleep = Some(Sleep { until: jetzt, fade_from: Some((jetzt, 30)) });
    assert_eq!(p.app.on_ausgang(ausgang(42, "bluez_a", 20)).await, None);
    p.app.sleep = None;
    assert!(p.app.on_ausgang(ausgang(42, "bluez_a", 20)).await.is_some());
    // Nach dem Ausblenden klingt es über Bluetooth nach: noch nicht wieder laut
    p.app.laut_wieder = Some(Instant::now() + Duration::from_secs(1));
    assert_eq!(p.app.on_ausgang(ausgang(42, "bluez_a", 0)).await, None);
}

fn ausgang(id: u32, name: &str, lautstaerke: u8) -> crate::system::Ausgang {
    crate::system::Ausgang { id, name: name.into(), lautstaerke, stumm: false, bluetooth: name.starts_with("bluez") }
}

/// Wunsch 24.12.2026: Jeder neu verbundene Kopfhörer oder Bluetooth-Lautsprecher startet mit der „Lautstärke beim
/// Einschalten“, nie über der Grenze; der Lautsprecher der Box behält seine eigene Lautstärke
#[tokio::test]
async fn kopfhoerer_startet_mit_der_lautstaerke_beim_einschalten() {
    let mut p = play("btstart", SearchConfig::default());
    p.app.config.volume.fixed_start = true;
    p.app.config.volume.start = 20;
    p.app.volume = 40;
    p.app.on_ausgang(ausgang(50, "box", 40)).await;
    assert_eq!(p.app.volume, 40, "Lautsprecher der Box: bleibt");
    assert_eq!(p.app.on_ausgang(ausgang(51, "bluez_a", 100)).await, Some(20));
    // Kind dreht lauter, Kopfhörer weg: Der Lautsprecher ist wieder so laut wie vorher
    p.app.volume = 45;
    p.app.on_ausgang(ausgang(50, "box", 45)).await;
    assert_eq!(p.app.volume, 40);
    // später wieder aufgesetzt: wieder die Start-Lautstärke
    p.app.kopfhoerer_war.as_mut().unwrap().2 = Instant::now().checked_sub(ABRISS).unwrap();
    assert_eq!(p.app.on_ausgang(ausgang(52, "bluez_a", 80)).await, Some(20));
    // nie über der Grenze für Kopfhörer
    p.app.config.volume.bt_max = Some(15);
    assert_eq!(p.app.on_ausgang(ausgang(53, "bluez_b", 80)).await, Some(15));
    // ohne feste Start-Lautstärke: die der Box (höchstens die Grenze)
    p.app.config.volume.fixed_start = false;
    p.app.config.volume.bt_max = None;
    p.app.volume = 35;
    assert_eq!(p.app.on_ausgang(ausgang(54, "bluez_c", 80)).await, Some(35));
}

/// Rückmeldung 24.12.2026: „plötzlich ganz laut“. Ein kurzer Abriss ist kein neues Aufsetzen
#[tokio::test]
async fn kopfhoerer_nach_abriss_gleich_laut() {
    let mut p = play("btabriss", SearchConfig::default());
    p.app.config.volume.fixed_start = true;
    p.app.config.volume.start = 50;
    p.app.volume = 50;
    p.app.on_ausgang(ausgang(60, "box", 50)).await;
    p.app.on_ausgang(ausgang(61, "bluez_a", 50)).await;
    p.app.volume = 10;
    // Funkloch: kurz der Lautsprecher, dann derselbe Kopfhörer mit neuer Nummer
    p.app.on_ausgang(ausgang(60, "box", 50)).await;
    assert_eq!(p.app.on_ausgang(ausgang(62, "bluez_a", 50)).await, Some(10));
    // auch ohne Umweg über den Lautsprecher
    assert_eq!(p.app.on_ausgang(ausgang(63, "bluez_a", 50)).await, Some(10));
    // ein anderer Kopfhörer: Start-Lautstärke
    assert_eq!(p.app.on_ausgang(ausgang(64, "bluez_b", 90)).await, Some(50));
}
