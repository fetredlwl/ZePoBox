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
    assert!(matches!(msg, Internal::HintShown), "der Satz kommt nicht");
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

/// U-04: dieselben Dinge heißen überall gleich (Display, Eltern-Seite, Hilfe, Suchwörter)
#[test]
fn u04_einheitliche_woerter() {
    let alt = [
        "Eltern-WebApp", "Eltern-Setup", "Netz hinzufügen", "WLAN-Name (SSID)", "Netzname (SSID)", "IP-Adresse der Box",
        "\"Router: \"", "Cover-Flow-Ansicht", "Hörbuch/Hörspiel", "Playlist-Präfix", "Das Präfix", "Verstecktes Netz",
        "„Einstellungen: ", "Hörspiele, Musik oder Sonstiges", "name: \"Netzwerk\"", "['Netzwerk'",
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
