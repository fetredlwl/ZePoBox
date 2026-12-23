//! Podcasts, ARD Sounds und Radio über mpv, gesteuert über seine JSON-Schnittstelle (Unix-Socket).

use tokio::sync::mpsc::UnboundedSender;

use crate::player::{Events, MpvCmd};

#[derive(Clone)]
pub struct MpvHandle {
    tx: UnboundedSender<MpvCmd>,
}

impl MpvHandle {
    pub fn send(&self, cmd: MpvCmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn from_sender(tx: UnboundedSender<MpvCmd>) -> MpvHandle {
        MpvHandle { tx }
    }
}

#[cfg(unix)]
pub fn spawn(socket: std::path::PathBuf, events: Events) -> MpvHandle {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(real::supervise(socket, events, rx));
    MpvHandle { tx }
}

#[cfg(not(unix))]
pub fn spawn(_socket: std::path::PathBuf, events: Events) -> MpvHandle {
    log::info!("mpv gibt es hier nicht: Ersatz-Abspieler");
    crate::sim::spawn_mpv(events)
}

/// Was nach dem Ende eines Streams (`end-file`, Grund `eof`) zu tun ist. Ein abgerissener Stream meldet sich bei mpv
/// genauso wie ein echtes Ende; wie die MuPiBox (`reconnectEpisode`) wird deshalb neu verbunden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(unix), allow(dead_code))]
pub enum NachEof {
    /// Wirklich zu Ende gehört
    Ende,
    /// Neu öffnen, ab dieser Stelle (Millisekunden)
    NeuLaden { start_ms: u64 },
    /// Versuche verbraucht: als Fehler melden, damit die Stelle bleibt
    Aufgeben,
}

/// Höchstens so oft neu verbinden
#[cfg_attr(not(unix), allow(dead_code))]
pub const VERSUCHE: u32 = 3;

/// `pos`/`dur`: Stelle und Länge (ms, 0 = unbekannt); `versuche`: bisher neu verbunden; `letztes_ende`: Stelle des
/// vorigen Abrisses. Endet eine Folge zweimal an derselben Stelle (unter 10 s Abstand), ist das das echte Ende.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn nach_eof(pos: u64, dur: u64, live: bool, versuche: u32, letztes_ende: Option<u64>) -> NachEof {
    if live {
        return if versuche < VERSUCHE { NachEof::NeuLaden { start_ms: 0 } } else { NachEof::Aufgeben };
    }
    let abgerissen = dur > 60_000 && pos >= 5_000 && pos + 30_000 < dur;
    if !abgerissen || letztes_ende.is_some_and(|l| l.abs_diff(pos) < 10_000) {
        return NachEof::Ende;
    }
    if versuche < VERSUCHE { NachEof::NeuLaden { start_ms: pos.saturating_sub(3_000) } } else { NachEof::Aufgeben }
}

/// Ein Sender, der nach dem Neuverbinden so lange lief, hat seine Versuche zurück: Ein Radio, das über den Tag
/// mehrmals abreißt, gibt so nicht auf. Ein kaputter Sender, der gleich wieder abbricht, nach drei Versuchen schon.
/// Folgen behalten die Grenze von drei Versuchen (wie die MuPiBox).
#[cfg_attr(not(unix), allow(dead_code))]
pub fn versuche_zurueck(live: bool, versuche: u32, laeuft_seit: std::time::Duration) -> bool {
    live && versuche > 0 && laeuft_seit >= std::time::Duration::from_secs(60)
}

#[cfg(test)]
mod tests {
    use super::{NachEof, nach_eof, versuche_zurueck};
    use std::time::Duration;

    #[test]
    fn radio_bekommt_seine_versuche_zurueck() {
        assert!(versuche_zurueck(true, 3, Duration::from_secs(61)));
        // gleich wieder abgerissen: nicht
        assert!(!versuche_zurueck(true, 3, Duration::from_secs(5)));
        // Folgen: die Grenze bleibt
        assert!(!versuche_zurueck(false, 3, Duration::from_secs(600)));
        assert!(!versuche_zurueck(true, 0, Duration::from_secs(600)));
    }

    #[test]
    fn abriss_oder_echtes_ende() {
        // echtes Ende: Stelle am Schluss
        assert_eq!(nach_eof(1_190_000, 1_200_000, false, 0, None), NachEof::Ende);
        // Abriss mitten in der Folge: 3 s vorher neu öffnen
        assert_eq!(nach_eof(400_000, 1_200_000, false, 0, None), NachEof::NeuLaden { start_ms: 397_000 });
        // zweimal an derselben Stelle: das ist das Ende
        assert_eq!(nach_eof(401_000, 1_200_000, false, 1, Some(400_000)), NachEof::Ende);
        // Versuche verbraucht: Fehler, die Stelle bleibt
        assert_eq!(nach_eof(400_000, 1_200_000, false, 3, Some(200_000)), NachEof::Aufgeben);
        // unbekannte Länge oder ganz kurze Datei: wie bisher zu Ende
        assert_eq!(nach_eof(400_000, 0, false, 0, None), NachEof::Ende);
        assert_eq!(nach_eof(2_000, 1_200_000, false, 0, None), NachEof::Ende);
        // Radio: neu verbinden, höchstens dreimal
        assert_eq!(nach_eof(0, 0, true, 0, None), NachEof::NeuLaden { start_ms: 0 });
        assert_eq!(nach_eof(0, 0, true, 3, None), NachEof::Aufgeben);
    }
}

#[cfg(unix)]
mod real {
    use std::path::PathBuf;
    use std::time::Duration;

    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixStream;
    use tokio::process::Command;
    use tokio::sync::mpsc::UnboundedReceiver;

    use crate::diagnose::{self, ereignis::Ereignis as D};
    use crate::player::{EngineEvent, EngineKind, Events, MpvCmd, NowPlaying, Status};

    /// mpv ist beendet: Code und Signal für die Diagnose
    fn beendet(status: std::process::ExitStatus) {
        diagnose::ereignis(D::MpvEnde { code: status.code(), signal: std::os::unix::process::ExitStatusExt::signal(&status) });
    }

    const POS_REQUEST: u64 = 100;

    /// Lautheit angleichen wie die MuPiBox: „soft“ (EBU R128) lässt einem Hörspiel seine Dynamik, „strong“ gleicht
    /// stärker an, sonst kein Filter
    fn filter(mode: &str) -> &'static str {
        match mode {
            "soft" => "lavfi=[loudnorm=I=-16:TP=-1.5:LRA=11]",
            "strong" => "lavfi=[dynaudnorm=f=250:g=15:p=0.9]",
            _ => "",
        }
    }

    pub async fn supervise(socket: PathBuf, events: Events, mut rx: UnboundedReceiver<MpvCmd>) {
        // (ein neu gestartetes mpv hat keinen Filter mehr)
        let mut af = "";
        // Lief gerade etwas? (stirbt mpv, muss die Box „angehalten“ zeigen, sonst steht sie für immer auf „spielt“)
        let mut lief = false;
        loop {
            if let Err(e) = run_once(&socket, &events, &mut rx, &mut af, &mut lief).await {
                log::warn!("mpv: {e:#}");
                let _ = events.send(EngineEvent::Now(EngineKind::Mpv, NowPlaying::default()));
                if std::mem::take(&mut lief) {
                    let _ = events.send(EngineEvent::Error(EngineKind::Mpv, "mpv beendet".into()));
                }
            }
            if rx.is_closed() {
                return;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    async fn run_once(
        socket: &PathBuf,
        events: &Events,
        rx: &mut UnboundedReceiver<MpvCmd>,
        af: &mut &'static str,
        lief: &mut bool,
    ) -> anyhow::Result<()> {
        if let Some(dir) = socket.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let _ = std::fs::remove_file(socket);
        let mut child = Command::new("mpv")
            .args(["--idle=yes", "--no-video", "--no-terminal", "--audio-display=no", "--volume=100"])
            .args(["--cache=yes", "--demuxer-max-bytes=8MiB", "--demuxer-max-back-bytes=2MiB"])
            .arg(format!("--input-ipc-server={}", socket.display()))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        diagnose::ereignis(D::MpvStart);

        let mut stream = None;
        for _ in 0..50 {
            if let Some(status) = child.try_wait()? {
                beendet(status);
                anyhow::bail!("mpv endete gleich ({status})");
            }
            if let Ok(s) = UnixStream::connect(socket).await {
                stream = Some(s);
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let stream = stream.ok_or_else(|| anyhow::anyhow!("mpv-Socket kommt nicht"))?;
        let (read, mut write) = stream.into_split();
        let mut lines = BufReader::new(read).lines();
        log::info!("mpv bereit");
        diagnose::ereignis(D::MpvBereit);
        // Puffert gerade (seit)
        let mut puffert: Option<std::time::Instant> = None;

        let mut out: Vec<Value> = vec![
            json!({"command": ["observe_property", 1, "pause"]}),
            json!({"command": ["observe_property", 2, "idle-active"]}),
            json!({"command": ["observe_property", 3, "duration"]}),
            json!({"command": ["observe_property", 4, "media-title"]}),
            json!({"command": ["observe_property", 5, "paused-for-cache"]}),
        ];
        if !af.is_empty() {
            out.push(json!({"command": ["set_property", "af", *af]}));
        }
        let mut now = NowPlaying::default();
        let mut live = false;
        let mut url = String::new();
        // Abgerissener Stream: so oft schon neu verbunden, Stelle des letzten Abrisses, wann neu öffnen (und ab wo)
        let mut versuche = 0u32;
        let mut letztes_ende: Option<u64> = None;
        let mut neu_laden: Option<(std::time::Instant, u64)> = None;
        // Angehalten (auch während auf das Neuverbinden gewartet wird); seit wann die Datei zuletzt geladen ist
        let mut pausiert = false;
        let mut geladen: Option<std::time::Instant> = None;
        let mut tick = tokio::time::interval(Duration::from_secs(1));

        loop {
            for v in out.drain(..) {
                let mut line = v.to_string();
                line.push('\n');
                write.write_all(line.as_bytes()).await?;
            }
            let before = now.clone();
            tokio::select! {
                status = child.wait() => {
                    let status = status?;
                    beendet(status);
                    anyhow::bail!("mpv beendet ({status})")
                }
                line = lines.next_line() => {
                    let Some(line) = line? else { anyhow::bail!("mpv-Socket zu") };
                    let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                    if v["request_id"].as_u64() == Some(POS_REQUEST) {
                        if let Some(t) = v["data"].as_f64() {
                            now.position_ms = (t * 1000.0) as u64;
                        }
                    } else if let Some(name) = v["event"].as_str() {
                        match name {
                            "property-change" => match v["name"].as_str() {
                                Some("pause") => {
                                    if now.status != Status::Idle {
                                        now.status = if v["data"].as_bool() == Some(true) { Status::Paused } else { Status::Playing };
                                    }
                                }
                                // (während neu verbunden wird, ist mpv kurz untätig: das ist kein Ende)
                                Some("idle-active") if v["data"].as_bool() == Some(true) && neu_laden.is_none() => now.status = Status::Idle,
                                Some("paused-for-cache") => match (v["data"].as_bool() == Some(true), puffert) {
                                    (true, None) => puffert = Some(std::time::Instant::now()),
                                    (false, Some(seit)) => {
                                        puffert = None;
                                        diagnose::ereignis(D::StreamPuffert { ms: seit.elapsed().as_millis() as u64 });
                                    }
                                    _ => {}
                                },
                                Some("duration") if !live => {
                                    now.duration_ms = v["data"].as_f64().map(|d| (d * 1000.0) as u64).unwrap_or(0);
                                }
                                Some("media-title") if live => {
                                    // Radio: der Sender schickt, was gerade läuft
                                    let t = v["data"].as_str().unwrap_or("");
                                    if !t.is_empty() && t != url && !url.ends_with(t) {
                                        now.subtitle = t.to_string();
                                    }
                                }
                                _ => {}
                            },
                            "file-loaded" => {
                                // (nach dem Neuverbinden bleibt eine Pause stehen)
                                now.status = if pausiert { Status::Paused } else { Status::Playing };
                                geladen = Some(std::time::Instant::now());
                                out.push(json!({"command": ["set_property", "start", "none"]}));
                            }
                            "end-file" => match v["reason"].as_str() {
                                Some("eof") => match super::nach_eof(now.position_ms, now.duration_ms, live, versuche, letztes_ende) {
                                    super::NachEof::Ende => {
                                        now.status = Status::Idle;
                                        let _ = events.send(EngineEvent::Ended(EngineKind::Mpv));
                                    }
                                    super::NachEof::NeuLaden { start_ms } => {
                                        versuche += 1;
                                        letztes_ende = Some(now.position_ms);
                                        log::warn!("mpv: Stream abgerissen, verbinde neu ({versuche}/{})", super::VERSUCHE);
                                        now.status = Status::Loading;
                                        neu_laden = Some((std::time::Instant::now() + Duration::from_secs(2), start_ms));
                                    }
                                    super::NachEof::Aufgeben => {
                                        now.status = Status::Idle;
                                        let _ = events.send(EngineEvent::Error(EngineKind::Mpv, "Verbindung abgerissen".into()));
                                    }
                                },
                                Some("error") => {
                                    now.status = Status::Idle;
                                    let why = v["file_error"].as_str().unwrap_or("unbekannt");
                                    let _ = events.send(EngineEvent::Error(EngineKind::Mpv, format!("spielt nicht: {why}")));
                                }
                                _ => {}
                            },
                            _ => {}
                        }
                    }
                }
                cmd = rx.recv() => match cmd {
                    None => { let _ = child.kill().await; return Ok(()); }
                    Some(MpvCmd::Play { url: u, title, subtitle, start_ms, live: l }) => {
                        live = l;
                        url = u.clone();
                        (versuche, letztes_ende, neu_laden, pausiert) = (0, None, None, false);
                        now = NowPlaying { status: Status::Loading, title, subtitle, position_ms: start_ms, ..NowPlaying::default() };
                        let start = if start_ms > 0 { format!("{:.1}", start_ms as f64 / 1000.0) } else { "none".into() };
                        out.push(json!({"command": ["set_property", "start", start]}));
                        out.push(json!({"command": ["set_property", "pause", false]}));
                        out.push(json!({"command": ["loadfile", u, "replace"]}));
                    }
                    Some(MpvCmd::Pause) => {
                        pausiert = true;
                        out.push(json!({"command": ["set_property", "pause", true]}));
                        // (wartet aufs Neuverbinden: gleich als angehalten zeigen, mpv meldet dann nichts)
                        if neu_laden.is_some() {
                            now.status = Status::Paused;
                        }
                    }
                    Some(MpvCmd::Resume) => {
                        pausiert = false;
                        out.push(json!({"command": ["set_property", "pause", false]}));
                        if neu_laden.is_some() {
                            now.status = Status::Loading;
                        }
                    }
                    Some(MpvCmd::SeekBy(ms)) if !live => {
                        out.push(json!({"command": ["seek", ms as f64 / 1000.0, "relative"]}));
                        now.position_ms = now.position_ms.saturating_add_signed(ms);
                    }
                    Some(MpvCmd::SeekBy(_)) => {}
                    Some(MpvCmd::SeekTo(ms)) if !live => {
                        out.push(json!({"command": ["seek", ms as f64 / 1000.0, "absolute"]}));
                        now.position_ms = ms;
                    }
                    Some(MpvCmd::SeekTo(_)) => {}
                    Some(MpvCmd::Duck(on)) => out.push(json!({"command": ["set_property", "volume", if on { 35 } else { 100 }]})),
                    Some(MpvCmd::Loudness(mode)) => {
                        *af = filter(&mode);
                        out.push(json!({"command": ["set_property", "af", *af]}));
                    }
                    Some(MpvCmd::Stop) => {
                        out.push(json!({"command": ["stop"]}));
                        now.status = Status::Idle;
                        neu_laden = None;
                    }
                },
                _ = tick.tick() => {
                    if let Some((wann, start_ms)) = neu_laden
                        && std::time::Instant::now() >= wann
                    {
                        neu_laden = None;
                        let start = if start_ms > 0 { format!("{:.1}", start_ms as f64 / 1000.0) } else { "none".into() };
                        out.push(json!({"command": ["set_property", "start", start]}));
                        out.push(json!({"command": ["set_property", "pause", pausiert]}));
                        out.push(json!({"command": ["loadfile", url.clone(), "replace"]}));
                    }
                    if now.status == Status::Playing
                        && geladen.is_some_and(|g| super::versuche_zurueck(live, versuche, g.elapsed()))
                    {
                        log::info!("mpv: Sender läuft wieder stabil, Versuche zurück");
                        versuche = 0;
                    }
                    if now.status == Status::Playing && !live {
                        out.push(json!({"command": ["get_property", "time-pos"], "request_id": POS_REQUEST}));
                    }
                }
            }
            if now != before {
                *lief = matches!(now.status, Status::Playing | Status::Loading | Status::Paused);
                let _ = events.send(EngineEvent::Now(EngineKind::Mpv, now.clone()));
            }
        }
    }
}
