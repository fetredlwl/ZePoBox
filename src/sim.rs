//! Ersatz-Abspieler zum Entwickeln am PC: tut so, als ob er spielt (kein Ton, keine Daten von Spotify).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tokio::sync::mpsc::unbounded_channel;

use crate::mpv::MpvHandle;
use crate::player::{EngineEvent, EngineKind, Events, MpvCmd, NowPlaying, SpotifyCmd, SpotifyState, Status};
use crate::soloist::SpotifyHandle;

/// Wäre der Ersatz-Abspieler gerade zu hören? (fragt der Selbsttest, src/poweruser/hoeren.rs)
static LAUT_SPOTIFY: AtomicBool = AtomicBool::new(false);
static LAUT_MPV: AtomicBool = AtomicBool::new(false);

#[cfg(feature = "poweruser")]
pub fn hoerbar() -> bool {
    LAUT_SPOTIFY.load(Ordering::Relaxed) || LAUT_MPV.load(Ordering::Relaxed) || soloist_ersatz().is_some_and(|p| p.with_file_name("soloist-data").join("laut").exists())
}

/// Umgebung ZEPOBOX_SIM_SOLOIST: dieses Programm statt Soloist (tests/ton/ersatz.py). Dann läuft auch am PC alles durch
/// src/soloist.rs, samt den Grenzen der Warteschlange (höchstens 20 vorige); der Ersatz unten kennt nur ganze Listen
pub fn soloist_ersatz() -> Option<&'static PathBuf> {
    static P: OnceLock<Option<PathBuf>> = OnceLock::new();
    P.get_or_init(|| std::env::var_os("ZEPOBOX_SIM_SOLOIST").filter(|p| !p.is_empty()).map(PathBuf::from)).as_ref()
}

/// Eingebaute Fehler, wie sie auf einer echten Box vorkamen: Der Selbsttest muss sie finden (tests/e2e/gegenprobe.sh).
/// Umgebung ZEPOBOX_SIM_FEHLER: vorspulen, langsam, falscher_titel, reihenfolge, schlaf, ohne_singles
pub fn fehler(wort: &str) -> bool {
    static F: OnceLock<String> = OnceLock::new();
    F.get_or_init(|| std::env::var("ZEPOBOX_SIM_FEHLER").unwrap_or_default()) == wort
}

/// Fehler „schlaf“: Nach kurzer Stille bleibt der Ausgang stumm, bis ein Podcast ihn weckt
static STILL_SEIT: Mutex<Option<Instant>> = Mutex::new(None);
static EINGESCHLAFEN: AtomicBool = AtomicBool::new(false);

fn ausgang_stumm(spielt: bool, podcast: bool) -> bool {
    if !fehler("schlaf") {
        return false;
    }
    let mut seit = STILL_SEIT.lock().unwrap_or_else(|e| e.into_inner());
    if !spielt {
        seit.get_or_insert_with(Instant::now);
    } else if seit.take().is_some_and(|t| t.elapsed() > Duration::from_secs(2)) {
        EINGESCHLAFEN.store(true, Ordering::Relaxed);
    }
    if spielt && podcast {
        EINGESCHLAFEN.store(false, Ordering::Relaxed);
    }
    EINGESCHLAFEN.load(Ordering::Relaxed)
}

/// So lange dauert ein erfundener Spotify-Titel, so viele hat ein erfundenes Album
const SIM_TRACK_MS: u64 = 3 * 60_000;
const SIM_TRACKS: u32 = 8;

pub fn spawn_spotify(events: Events) -> SpotifyHandle {
    if let Some(programm) = soloist_ersatz() {
        let daneben = |name: &str| programm.with_file_name(name);
        let settings = crate::soloist::Settings {
            device_name: "Test".into(),
            binary: programm.clone(),
            key_file: daneben("soloist.key"),
            data_dir: daneben("soloist-data"),
            cache_dir: daneben("soloist-cache"),
            auto_update: false,
        };
        return crate::soloist::spawn(settings, events, reqwest::Client::new());
    }
    let (tx, mut rx) = unbounded_channel::<SpotifyCmd>();
    tokio::spawn(async move {
        let _ = events.send(EngineEvent::Spotify(SpotifyState::Ready));
        let mut now = NowPlaying::default();
        // (nur für die eingebauten Fehler: spult bis dann stumm vor; danach blieb der Ton aus)
        let mut spult: Option<Instant> = None;
        let mut stumm = false;
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            let before = now.clone();
            tokio::select! {
                cmd = rx.recv() => match cmd {
                    None => return,
                    Some(SpotifyCmd::Play { track, position_ms, .. } | SpotifyCmd::Weiter { track, position_ms, .. }) => {
                        if fehler("vorspulen") {
                            stumm = track == 0 && spult.is_some_and(|b| Instant::now() < b);
                            spult = (track > 0).then(|| Instant::now() + Duration::from_secs(2));
                        }
                        let track = track.min(SIM_TRACKS - 1);
                        now = NowPlaying {
                            status: Status::Playing,
                            title: format!("{:02} Kapitel {}", track + 1, track + 1),
                            subtitle: "Ersatz-Abspieler".into(),
                            cover: String::new(),
                            position_ms,
                            duration_ms: SIM_TRACK_MS,
                            track_index: Some(track),
                            noch: None,
                            tracks: (1..=SIM_TRACKS).map(|n| format!("{n:02} Kapitel {n}")).collect(),
                            kennungen: vec![],
                            tracks_ganz: true,
                            mischt_vielleicht: false,
                            fremd: None,
                            zufall: None,
                            nicht_da: false,
                            nicht_geschafft: false,
                        };
                    }
                    Some(SpotifyCmd::Pause) if now.status == Status::Playing => now.status = Status::Paused,
                    Some(SpotifyCmd::Resume) if now.status == Status::Paused => now.status = Status::Playing,
                    Some(SpotifyCmd::Next) => step(&mut now, 1),
                    Some(SpotifyCmd::Prev) => step(&mut now, -1),
                    Some(SpotifyCmd::Seek(ms)) => now.position_ms = ms.min(now.duration_ms),
                    Some(SpotifyCmd::Shuffle(on)) => log::info!("Zufall: {on} (Ersatz)"),
                    Some(SpotifyCmd::Track(n) | SpotifyCmd::Lied(n, _) | SpotifyCmd::AlbumTitel(n) | SpotifyCmd::AlbumLied(n, _)) => {
                        let zurueck = now.track_index.is_some_and(|bei| n < bei);
                        now.track_index = Some(if fehler("falscher_titel") { n + 1 } else { n }.min(SIM_TRACKS - 1));
                        step(&mut now, 0);
                        now.status = Status::Playing;
                        if fehler("vorspulen") || fehler("langsam") {
                            spult = Some(Instant::now() + Duration::from_secs(if fehler("langsam") { 7 } else { 2 }));
                        }
                        if fehler("reihenfolge") && !zurueck {
                            now.tracks[..n as usize].reverse();
                        }
                    }
                    Some(_) => {}
                },
                _ = tick.tick() => {
                    if now.status == Status::Playing {
                        now.position_ms += 1000;
                        if now.position_ms >= now.duration_ms {
                            if now.track_index.unwrap_or(0) + 1 >= SIM_TRACKS {
                                now.status = Status::Idle;
                                let _ = events.send(EngineEvent::Ended(EngineKind::Spotify));
                            } else {
                                step(&mut now, 1);
                            }
                        }
                    }
                }
            }
            if spult.is_some_and(|b| Instant::now() >= b) {
                spult = None;
            }
            let spielt = now.status == Status::Playing;
            LAUT_SPOTIFY.store(spielt && spult.is_none() && !stumm && !ausgang_stumm(true, false), Ordering::Relaxed);
            if !spielt && !LAUT_MPV.load(Ordering::Relaxed) {
                ausgang_stumm(false, false);
            }
            if now != before {
                let _ = events.send(EngineEvent::Now(EngineKind::Spotify, now.clone()));
            }
        }
    });
    SpotifyHandle::from_sender(tx)
}

fn step(now: &mut NowPlaying, by: i32) {
    let index = (now.track_index.unwrap_or(0) as i32 + by).clamp(0, SIM_TRACKS as i32 - 1) as u32;
    now.track_index = Some(index);
    now.position_ms = 0;
    now.title = format!("{:02} Kapitel {}", index + 1, index + 1);
}

pub fn spawn_mpv(events: Events) -> MpvHandle {
    let (tx, mut rx) = unbounded_channel::<MpvCmd>();
    tokio::spawn(async move {
        let mut now = NowPlaying::default();
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            let before = now.clone();
            tokio::select! {
                cmd = rx.recv() => match cmd {
                    None => return,
                    Some(MpvCmd::Play { url, title, subtitle, start_ms, live }) => {
                        log::info!("Ersatz spielt {url}");
                        now = NowPlaying {
                            status: Status::Playing,
                            title,
                            subtitle,
                            position_ms: start_ms,
                            duration_ms: if live { 0 } else { 20 * 60_000 },
                            ..NowPlaying::default()
                        };
                    }
                    Some(MpvCmd::Pause) if now.status == Status::Playing => now.status = Status::Paused,
                    Some(MpvCmd::Resume) if now.status == Status::Paused => now.status = Status::Playing,
                    Some(MpvCmd::SeekBy(ms)) if now.duration_ms > 0 => {
                        now.position_ms = now.position_ms.saturating_add_signed(ms).min(now.duration_ms);
                    }
                    Some(MpvCmd::SeekTo(ms)) if now.duration_ms > 0 => now.position_ms = ms.min(now.duration_ms),
                    Some(MpvCmd::Duck(on)) => log::debug!("Musik leiser: {on}"),
                    Some(MpvCmd::Loudness(mode)) => log::info!("Lautstärke angleichen: {mode} (Ersatz)"),
                    Some(MpvCmd::Stop) => now.status = Status::Idle,
                    Some(_) => {}
                },
                _ = tick.tick() => {
                    if now.status == Status::Playing {
                        now.position_ms += 1000;
                        if now.duration_ms > 0 && now.position_ms >= now.duration_ms {
                            now.status = Status::Idle;
                            let _ = events.send(EngineEvent::Ended(EngineKind::Mpv));
                        }
                    }
                }
            }
            let spielt = now.status == Status::Playing;
            LAUT_MPV.store(spielt && !ausgang_stumm(true, now.duration_ms > 0), Ordering::Relaxed);
            if now != before {
                let _ = events.send(EngineEvent::Now(EngineKind::Mpv, now.clone()));
            }
        }
    });
    MpvHandle::from_sender(tx)
}
