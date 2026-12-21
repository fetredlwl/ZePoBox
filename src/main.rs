//! ZePoBox – Kinder-Hörbox (Spotify, Podcasts, ARD Sounds, Radio).
//!
//! Ein einziges Programm: Oberfläche am Display, Eltern-Webseite, Steuerung von
//! Spotify Soloist und mpv. Aufbau und Stufen: docs/bauplan.md
//!
//! Aufruf: `zepobox [config.toml]` (Vorgabe auf der Box: /etc/zepobox/config.toml)
//! Display-Prüfung: `zepobox --screenshots ORDNER`
//! Kacheln aus einer MuPiBox übernehmen: `zepobox --import-mupibox data.json [media.json]`
//! Diagnose am PC: `zepobox --diagnose-schluessel DATEI`, `zepobox --diagnose-auswerten ORDNER [--schluessel DATEI]`

mod app;
mod auth;
mod bt;
mod config;
mod covers;
mod diagnose;
mod episodes;
mod ha;
mod history;
mod import;
mod media;
mod mpv;
mod net;
mod player;
mod playtime;
mod remote;
mod search;
mod setup;
mod shots;
mod sim;
mod soloist;
mod state;
mod system;
mod themes;
mod ui;
mod web;
mod wps;

use std::path::PathBuf;

slint::include_modules!();

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).format_timestamp_secs().init();
    log::info!("ZePoBox {}", env!("CARGO_PKG_VERSION"));
    if std::env::args().nth(1).as_deref() == Some("--screenshots") {
        let dir = std::env::args().nth(2).unwrap_or_else(|| "screenshots".into());
        return shots::run(std::path::Path::new(&dir));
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

    let config_path = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| {
        if cfg!(target_os = "linux") { PathBuf::from("/etc/zepobox/config.toml") } else { PathBuf::from("dev-data/config.toml") }
    });
    let config = config::Config::load(&config_path)?;
    for dir in [&config.data_dir, &config.cache_dir, &config.runtime_dir] {
        std::fs::create_dir_all(dir).map_err(|e| anyhow::anyhow!("{}: {e}", dir.display()))?;
    }
    // Diagnose: ab hier zeichnet die Box auf, wo es hakt (ohne Namen und Inhalte)
    diagnose::init(&config);

    let window = AppWindow::new()?;
    let (command_tx, command_rx) = tokio::sync::mpsc::unbounded_channel();
    ui::bind(&window, command_tx.clone());
    let handle = ui::Ui::new(&window);

    // Kern in tokio (zwei Threads reichen), Oberfläche im Haupt-Thread
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    // Eltern-Seite und Kern teilen sich Anmeldung, WLAN, Bluetooth und den Zustand der Box
    let auth = auth::Auth::load(Some(config.auth_file()));
    if config.simulate {
        // (nur am PC: Anmelde-Link fürs Ausprobieren, 60 Sekunden gültig)
        log::info!("Eltern-Seite zum Ausprobieren: http://localhost:{}/#login={}", config.web.port, auth.magic_link());
    }
    let shared = remote::Shared::default();
    let (remote_tx, remote_rx) = tokio::sync::mpsc::unbounded_channel();
    let net = net::Net::new(config.simulate);
    let bt = bt::Bt::new(config.simulate);
    // Home Assistant (eigener HTTPS-Port, nur wenn die Eltern es einschalten)
    let ha = ha::Ha::new(config.clone(), shared.clone(), remote_tx.clone(), bt.clone(), episodes::http_client(), handle.clone());
    runtime.spawn(ha.clone().run());
    let web_state = std::sync::Arc::new(web::Web {
        auth: auth.clone(),
        shared: shared.clone(),
        remote: remote_tx,
        config: config.clone(),
        net: net.clone(),
        bt: bt.clone(),
        http: episodes::http_client(),
        media_lock: tokio::sync::Mutex::new(()),
        ha: ha.clone(),
    });
    runtime.spawn(web::serve(web_state, config.web.port));
    runtime.spawn(diagnose::laufen(config.clone(), shared.clone()));
    #[cfg(unix)]
    runtime.spawn(async {
        // systemd beendet den Dienst (Ausschalten, Update, Neustart): sauber vermerken
        if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            term.recv().await;
            diagnose::beenden(diagnose::ereignis::Grund::System);
            std::process::exit(0);
        }
    });
    let links = app::Links { auth, shared, remote: remote_rx, net, bt, ha };
    runtime.spawn(app::run(config, handle, command_rx, command_tx, links));
    // Diagnose: Herzschlag der Oberfläche (hängt sie, merkt es der Wächter)
    let herz = slint::Timer::default();
    herz.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(500), diagnose::herzschlag);
    window.run()?;
    diagnose::beenden(diagnose::ereignis::Grund::System);
    runtime.shutdown_timeout(std::time::Duration::from_secs(3));
    Ok(())
}
