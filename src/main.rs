//! ZePoBox – Kinder-Hörbox (Spotify, Podcasts, ARD Sounds, Radio).
//!
//! Ein einziges Programm: Oberfläche am Display, Eltern-Webseite, Steuerung von
//! Spotify Soloist und mpv. Aufbau und Stufen: docs/bauplan.md
//!
//! Aufruf: `zepobox [config.toml]` (Vorgabe auf der Box: /etc/zepobox/config.toml)
//! Display-Prüfung: `zepobox --screenshots ORDNER [TEIL-DES-NAMENS …]`
//! Ohne Display (Browser-Test der Eltern-App): `zepobox --ohne-display [config.toml]`
//! Kacheln aus einer MuPiBox übernehmen: `zepobox --import-mupibox data.json [media.json]`
//! Diagnose am PC: `zepobox --diagnose-schluessel DATEI`, `zepobox --diagnose-auswerten ORDNER [--schluessel DATEI]`

mod app;
mod auth;
mod bilder;
mod bt;
mod config;
mod cover_suche;
mod covers;
mod diagnose;
mod entwickler;
mod episodes;
mod gesund;
mod ha;
mod headless;
mod history;
mod https;
mod import;
mod kanal;
mod kopien;
mod kuenstler;
mod led;
mod liedpruefung;
mod media;
mod mpv;
mod net;
mod player;
#[cfg(feature = "poweruser")]
mod poweruser;
mod playtime;
mod remote;
mod schaden;
mod schreiber;
mod search;
mod setup;
mod shots;
mod sim;
mod soloist;
mod spotify_anfragen;
mod spotify_api;
mod spotify_konto;
mod spotify_search;
mod spotify_sync;
mod sprache;
mod starts;
mod startzeiten;
mod state;
mod mupibox;
mod offline;
mod suche;
mod system;
mod system_update;
mod themes;
mod titel;
mod ui;
mod web;
mod absturz;
mod adresse;
mod wps;

use std::path::PathBuf;

slint::include_modules!();

fn main() -> anyhow::Result<()> {
    // (als Allererstes, solange es nur diesen Thread gibt)
    let speicher = speicher_zurueckgeben();
    // (ausführlich nur auf Wunsch: Eltern-App › Protokolle schaltet es bis zum nächsten Neustart ein)
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,zepobox=debug")).format_timestamp_secs().init();
    if std::env::var_os("RUST_LOG").is_none() {
        log::set_max_level(log::LevelFilter::Info);
    }
    log::info!("ZePoBox {}", env!("CARGO_PKG_VERSION"));
    if !speicher {
        log::warn!("Speicher: glibc nimmt eine Einstellung nicht an");
    }
    #[cfg(target_os = "linux")]
    anzeige_schalter(std::path::Path::new("/boot/firmware/zepobox-anzeige.txt"));
    if std::env::args().nth(1).as_deref() == Some("--screenshots") {
        let dir = std::env::args().nth(2).unwrap_or_else(|| "screenshots".into());
        return shots::run(std::path::Path::new(&dir), &std::env::args().skip(3).collect::<Vec<_>>());
    }
    if std::env::args().nth(1).as_deref() == Some("--startbilder") {
        let dir = std::env::args().nth(2).ok_or_else(|| anyhow::anyhow!("Aufruf: zepobox --startbilder ORDNER"))?;
        return bilder::fuer_neue_karte(std::path::Path::new(&dir));
    }
    if std::env::args().nth(1).as_deref() == Some("--import-mupibox") {
        let input = std::env::args().nth(2).ok_or_else(|| anyhow::anyhow!("Aufruf: zepobox --import-mupibox data.json [media.json]"))?;
        let output = std::env::args().nth(3).map(PathBuf::from);
        return import::run(std::path::Path::new(&input), output.as_deref());
    }
    if std::env::args().nth(1).as_deref() == Some("--diagnose-schluessel") {
        let pfad = std::env::args().nth(2).unwrap_or_else(|| "diagnose-schluessel.age".into());
        return diagnose::auswerten::schluessel_erzeugen(std::path::Path::new(&pfad));
    }
    if std::env::args().nth(1).as_deref() == Some("--diagnose-testbericht") {
        return diagnose::senden::testbericht();
    }
    if std::env::args().nth(1).as_deref() == Some("--diagnose-auswerten") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        return diagnose::auswerten::auswerten(&args);
    }

    if let Some(befehl) = std::env::args().nth(1).filter(|a| a.starts_with("--entwickler-")) {
        let args: Vec<String> = std::env::args().skip(2).collect();
        return match befehl.as_str() {
            "--entwickler-schluessel" => entwickler::schluessel_erzeugen(std::path::Path::new(args.first().map_or("entwickler-schluessel.age", |s| s.as_str()))),
            "--entwickler-freigabe" => entwickler::freigabe_ausstellen(&args),
            "--entwickler-pruefen" => entwickler::pruefen_befehl(&args),
            _ => anyhow::bail!("Unbekannter Aufruf: {befehl}"),
        };
    }

    let headless = std::env::args().nth(1).as_deref() == Some("--ohne-display");
    let config_path = std::env::args().nth(if headless { 2 } else { 1 }).map(PathBuf::from).unwrap_or_else(|| {
        if cfg!(target_os = "linux") { PathBuf::from("/etc/zepobox/config.toml") } else { PathBuf::from("dev-data/config.toml") }
    });
    #[allow(unused_mut)]
    let mut config = config::Config::load(&config_path)?;
    for dir in [&config.data_dir, &config.cache_dir, &config.runtime_dir] {
        std::fs::create_dir_all(dir).map_err(|e| anyhow::anyhow!("{}: {e}", dir.display()))?;
    }
    // Poweruser-Modus: Testdaten einrichten, dann mit ihnen starten (nur im Testpaket, nur mit Freigabe)
    #[cfg(feature = "poweruser")]
    let testet = entwickler::testet(&config);
    #[cfg(feature = "poweruser")]
    if testet {
        poweruser::nur_testordner(&mut config);
        poweruser::vorbereiten(&config)?;
        config = config::Config::load(&config_path)?;
        poweruser::nur_testordner(&mut config);
    }
    if !config.simulate {
        startzeiten::marke(startzeiten::Marke::Programm);
    }
    schaden::pruefen(&config);
    // Diagnose: ab hier zeichnet die Box auf, wo es hakt (ohne Namen und Inhalte)
    diagnose::init(&config);
    // (nach `schaden::pruefen`: Ist eine Kopie eingesprungen, steht das als Auslöser dabei)
    diagnose::startseite::beim_start(&config, &web::installed_version());

    if headless {
        headless::install()?;
    }
    let window = AppWindow::new()?;
    startzeiten::marke(startzeiten::Marke::Fenster);
    let (command_tx, command_rx) = tokio::sync::mpsc::unbounded_channel();
    #[cfg(feature = "poweruser")]
    if testet {
        ui::bind(&window, poweruser::finger::zwischen(command_tx.clone()));
    } else {
        ui::bind(&window, command_tx.clone());
    }
    #[cfg(not(feature = "poweruser"))]
    ui::bind(&window, command_tx.clone());
    ui::zeichnen_melden(&window);
    let handle = ui::Ui::new(&window);

    // Kern in tokio (zwei Threads reichen), Oberfläche im Haupt-Thread
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    // Eltern-App und Kern teilen sich Anmeldung, WLAN, Bluetooth und den Zustand der Box
    let auth = auth::Auth::load(Some(config.auth_file()));
    if config.simulate {
        // (nur am PC: Anmelde-Link fürs Ausprobieren, drei Minuten gültig)
        log::info!("Eltern-App zum Ausprobieren: http://localhost:{}/#login={}", config.web.port, auth.magic_link());
    }
    let shared = remote::Shared::default();
    let (remote_tx, remote_rx) = tokio::sync::mpsc::unbounded_channel();
    let net = net::Net::new(config.simulate);
    runtime.spawn(net.clone().onboard_guard(config.onboard_wifi_off_file()));
    runtime.spawn(net.clone().waechter());
    if !config.simulate {
        runtime.spawn(led::run());
    }
    let bt = bt::Bt::new(config.simulate);
    // (einer für alle: jeder eigene hielte seine Verbindungen und Zertifikate noch einmal im Speicher)
    let http = episodes::http_client();
    // Suche am Display: Vorrat, Wünsche, Playlists des Kindes (von Display und Eltern-App gemeinsam benutzt)
    let media_lock = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    let kopien_lock = media_lock.clone();
    let suche = std::sync::Arc::new(suche::Suche::new(config.clone(), http.clone(), remote_tx.clone(), media_lock.clone()));
    runtime.spawn(spotify_anfragen::fuer(diagnose::ereignis::SpotifyVon::Vorrat, suche.clone().run()));
    runtime.spawn(suche.offline.clone().run());
    runtime.spawn(kopien::laufen(config.clone(), kopien_lock));
    // Home Assistant (eigener HTTPS-Port, nur wenn die Eltern es einschalten)
    let ha = ha::Ha::new(config.clone(), shared.clone(), remote_tx.clone(), bt.clone(), http.clone(), handle.clone(), suche.clone());
    runtime.spawn(ha.clone().run());
    // Verschlüsselte Eltern-App (eigenes Zertifikat der Box oder ein hochgeladenes)
    let https = https::Https::new(&config);
    let web_state = std::sync::Arc::new(web::Web {
        auth: auth.clone(),
        shared: shared.clone(),
        remote: remote_tx,
        config: config.clone(),
        net: net.clone(),
        bt: bt.clone(),
        http: http.clone(),
        media_lock,
        suche: suche.clone(),
        ha: ha.clone(),
        https: https.clone(),
    });
    runtime.spawn(https.clone().serve(web::router(web_state.clone())));
    runtime.spawn(spotify_anfragen::fuer(diagnose::ereignis::SpotifyVon::Abgleich, spotify_sync::run(web_state.clone())));
    runtime.spawn(spotify_konto::auffrischen(web_state.http.clone(), config.spotify.search_file.clone(), config.spotify.konto_file.clone()));
    runtime.spawn(web::serve(web_state, config.web.port));
    runtime.spawn(diagnose::laufen(config.clone(), shared.clone()));
    #[cfg(feature = "poweruser")]
    if testet {
        runtime.spawn(poweruser::laufen(config.clone(), window.as_weak(), auth.clone(), shared.clone()));
    }
    #[cfg(unix)]
    runtime.spawn(async {
        // systemd beendet den Dienst (Ausschalten, Update, Neustart): sauber vermerken
        if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            term.recv().await;
            #[cfg(feature = "poweruser")]
            poweruser::beenden();
            schreiber::global().warten(schreiber::FRIST);
            diagnose::beenden(diagnose::ereignis::Grund::System);
            std::process::exit(0);
        }
    });
    let links = app::Links { auth, shared, remote: remote_rx, net, bt, ha, suche, https, http };
    let abstuerze = config.data_dir.join("absturz.json");
    runtime.spawn(gesund::melden(gesund::datei(config.simulate, &config.runtime_dir), web::installed_version()));
    let kern = runtime.spawn(app::run(config, handle, command_rx, command_tx, links));
    // (ohne `diagnose::beenden`: Der nächste Start soll wissen, dass es kein sauberes Ende war)
    runtime.spawn(absturz::waechter(kern, abstuerze, || {
        schreiber::global().warten(schreiber::FRIST);
        std::process::exit(70)
    }));
    // Diagnose: Herzschlag der Oberfläche (hängt sie, merkt es der Wächter)
    let herz = slint::Timer::default();
    herz.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(500), diagnose::herzschlag);
    // Berührung und Zeichnen zuerst (alle anderen Fäden laufen schon und behalten ihren Vorrang): „event processing
    // lagging behind“ stand im Protokoll, wenn die Oberfläche auf andere Arbeit warten musste
    covers::vorrang(-10);
    window.run()?;
    schreiber::global().warten(schreiber::FRIST);
    diagnose::beenden(diagnose::ereignis::Grund::System);
    runtime.shutdown_timeout(std::time::Duration::from_secs(3));
    Ok(())
}

/// Freien Speicher gleich an das System zurückgeben. Ab Werk hebt die glibc die Grenze, ab der ein Puffer für sich
/// steht, von selbst an (bis 32 MB): Ausgepackte Bilder landen dann zwischen kleinen Stücken und bleiben liegen.
/// Hier und nicht in zepobox.service, sonst erbten es mpv und Soloist. false: Eine Einstellung ging nicht.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn speicher_zurueckgeben() -> bool {
    [(libc::M_ARENA_MAX, 2), (libc::M_MMAP_THRESHOLD, 128 * 1024), (libc::M_TRIM_THRESHOLD, 128 * 1024)]
        .into_iter()
        // SAFETY: mallopt bekommt nur Zahlen, und es läuft noch kein weiterer Thread
        .fold(true, |ok, (was, wert)| (unsafe { libc::mallopt(was, wert) } != 0) && ok)
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn speicher_zurueckgeben() -> bool {
    true
}

/// Schalter für die Anzeige, ohne SSH: eine Textdatei auf der Boot-Partition der SD-Karte (am PC lesbar),
/// zum Beispiel `SLINT_BACKEND=linuxkms-software`, wenn das Zeichnen über die Grafikeinheit nicht klappt.
/// Erlaubt sind nur die Einstellungen der Anzeige, alles andere wird übergangen.
#[cfg(target_os = "linux")]
fn anzeige_schalter(pfad: &std::path::Path) {
    let Ok(text) = std::fs::read_to_string(pfad) else { return };
    for (schluessel, wert) in anzeige_einstellungen(&text) {
        log::info!("Anzeige: {schluessel}={wert} (aus {})", pfad.display());
        // SAFETY: ganz am Anfang von main, bevor ein weiterer Thread läuft
        unsafe { std::env::set_var(schluessel, wert) };
    }
}

/// Liest `SCHLÜSSEL=WERT`-Zeilen (Windows-Zeilenenden, BOM und `#`-Kommentare sind erlaubt).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn anzeige_einstellungen(text: &str) -> Vec<(&'static str, String)> {
    const ERLAUBT: [&str; 5] = ["SLINT_BACKEND", "SLINT_BACKEND_LINUXFB", "SLINT_DRM_MODE", "SLINT_DRM_OUTPUT", "SLINT_KMS_ROTATION"];
    let mut aus = Vec::new();
    for zeile in text.trim_start_matches('\u{feff}').lines() {
        let zeile = zeile.trim();
        if zeile.is_empty() || zeile.starts_with('#') {
            continue;
        }
        let Some((k, v)) = zeile.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim().trim_matches('"'));
        if let Some(erlaubt) = ERLAUBT.iter().find(|e| **e == k)
            && !v.is_empty()
            && v.chars().all(|c| c.is_ascii_alphanumeric() || "-_@.x".contains(c))
        {
            aus.push((*erlaubt, v.to_string()));
        }
    }
    aus
}

#[cfg(test)]
mod anzeige_tests {
    use super::anzeige_einstellungen;

    #[test]
    fn liest_nur_erlaubte_einstellungen() {
        let text = "\u{feff}# Kommentar\r\nSLINT_BACKEND = linuxkms-software\r\nPATH=/tmp\r\nSLINT_KMS_ROTATION=\"180\"\r\nSLINT_DRM_MODE=800x480;rm\r\n";
        assert_eq!(
            anzeige_einstellungen(text),
            vec![("SLINT_BACKEND", "linuxkms-software".to_string()), ("SLINT_KMS_ROTATION", "180".to_string())]
        );
    }
}
