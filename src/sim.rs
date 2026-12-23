//! Ersatz-Abspieler zum Entwickeln am PC: tut so, als ob er spielt (kein Ton, keine Daten von Spotify).

use std::time::Duration;

use tokio::sync::mpsc::unbounded_channel;

use crate::mpv::MpvHandle;
use crate::player::{EngineEvent, EngineKind, Events, MpvCmd, NowPlaying, SpotifyCmd, SpotifyState, Status};
use crate::soloist::SpotifyHandle;

/// So lange dauert ein erfundener Spotify-Titel, so viele hat ein erfundenes Album
const SIM_TRACK_MS: u64 = 3 * 60_000;
const SIM_TRACKS: u32 = 8;

pub fn spawn_spotify(events: Events) -> SpotifyHandle {
    let (tx, mut rx) = unbounded_channel::<SpotifyCmd>();
    tokio::spawn(async move {
        let _ = events.send(EngineEvent::Spotify(SpotifyState::Ready));
        let mut now = NowPlaying::default();
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            let before = now.clone();
            tokio::select! {
                cmd = rx.recv() => match cmd {
                    None => return,
                    Some(SpotifyCmd::Play { uri: _, track, position_ms, shuffle: _ }) => {
                        let track = track.min(SIM_TRACKS - 1);
                        now = NowPlaying {
                            status: Status::Playing,
                            title: format!("{:02} Kapitel {}", track + 1, track + 1),
                            subtitle: "Ersatz-Abspieler".into(),
                            cover: String::new(),
                            position_ms,
                            duration_ms: SIM_TRACK_MS,
                            track_index: Some(track),
                            tracks: (1..=SIM_TRACKS).map(|n| format!("{n:02} Kapitel {n}")).collect(),
                        };
                    }
                    Some(SpotifyCmd::Pause) if now.status == Status::Playing => now.status = Status::Paused,
                    Some(SpotifyCmd::Resume) if now.status == Status::Paused => now.status = Status::Playing,
                    Some(SpotifyCmd::Next) => step(&mut now, 1),
                    Some(SpotifyCmd::Prev) => step(&mut now, -1),
                    Some(SpotifyCmd::Seek(ms)) => now.position_ms = ms.min(now.duration_ms),
                    Some(SpotifyCmd::Shuffle(on)) => log::info!("Zufall: {on} (Ersatz)"),
                    Some(SpotifyCmd::Track(n)) => {
                        now.track_index = Some(n.min(SIM_TRACKS - 1));
                        step(&mut now, 0);
                        now.status = Status::Playing;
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
            if now != before {
                let _ = events.send(EngineEvent::Now(EngineKind::Mpv, now.clone()));
            }
        }
    });
    MpvHandle::from_sender(tx)
}
