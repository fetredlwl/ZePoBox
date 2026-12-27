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

/// Die eingebauten Lua-Skripte (Bedienleiste, Statistik, Konsole …) braucht eine Box ohne mpv-Fenster nicht; jedes
/// hielte eine eigene Lua-Umgebung im Speicher. Namen aus mpv 0.40 (Debian Trixie).
const OHNE_SKRIPTE: [&str; 7] = ["--osc=no", "--ytdl=no", "--load-stats-overlay=no", "--load-console=no", "--load-select=no", "--load-positioning=no", "--load-commands=no"];

/// Womit mpv startet. Eine andere Fassung kennt vielleicht nicht jede dieser Einstellungen, und eine unbekannte
/// beendet mpv sofort. Dann startet die Box es ohne sie: Podcasts gehen vor Speicher.
#[cfg_attr(not(any(unix, test)), allow(dead_code))]
struct Start {
    ohne_skripte: bool,
}

#[cfg_attr(not(any(unix, test)), allow(dead_code))]
impl Start {
    fn neu() -> Start {
        Start { ohne_skripte: true }
    }

    fn einstellungen(&self) -> Vec<&'static str> {
        let mut alle = vec!["--idle=yes", "--no-video", "--no-terminal", "--audio-display=no", "--volume=100", "--cache=yes", "--demuxer-max-bytes=8MiB", "--demuxer-max-back-bytes=2MiB"];
        if self.ohne_skripte {
            alle.extend(OHNE_SKRIPTE);
        }
        alle
    }

    /// mpv endete, bevor es bereit war: ab jetzt ohne die Zusätze (gemerkt, bis die Box neu startet)
    fn endete_gleich(&mut self) {
        if std::mem::take(&mut self.ohne_skripte) {
            log::warn!("mpv endete gleich: nächster Versuch mit seinen eingebauten Skripten");
        }
    }
}

/// Was nach dem Ende eines Streams (`end-file`, Grund `eof`) zu tun ist. Ein abgerissener Stream meldet sich bei mpv
/// genauso wie ein echtes Ende; wie die MuPiBox (`reconnectEpisode`) wird deshalb neu verbunden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NachEof {
    /// Wirklich zu Ende gehört
    Ende,
    /// Neu öffnen, ab dieser Stelle (Millisekunden)
    NeuLaden { start_ms: u64 },
    /// Versuche verbraucht: als Fehler melden, damit die Stelle bleibt
    Aufgeben,
}

/// Höchstens so oft neu verbinden
pub const VERSUCHE: u32 = 3;

/// `pos`/`dur`: Stelle und Länge (ms, 0 = unbekannt); `versuche`: bisher neu verbunden; `letztes_ende`: Stelle des
/// vorigen Abrisses. Endet eine Folge zweimal an derselben Stelle (unter 10 s Abstand), ist das das echte Ende.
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
pub fn versuche_zurueck(live: bool, versuche: u32, laeuft_seit: std::time::Duration) -> bool {
    live && versuche > 0 && laeuft_seit >= std::time::Duration::from_secs(60)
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

/// Die Unterhaltung mit einem laufenden mpv über seine JSON-Schnittstelle, bis `ende` eintritt (mpv beendet) oder
/// keiner mehr Befehle schickt. Gestartet und verbunden wird in `real` (nur unter Linux); die Unterhaltung selbst
/// läuft überall und wird in den Tests mit einem erfundenen mpv geprüft.
#[cfg_attr(not(any(unix, test)), allow(dead_code))]
async fn sitzung<R, W>(
    read: R,
    mut write: W,
    ende: impl std::future::Future<Output = anyhow::Error>,
    events: &Events,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<MpvCmd>,
    stand: &mut Stand,
) -> anyhow::Result<()>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    use crate::diagnose::{self, ereignis::Ereignis as D};
    use crate::player::{EngineEvent, EngineKind, NowPlaying, Status};
    use serde_json::{Value, json};
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let mut lines = BufReader::new(read).lines();
    tokio::pin!(ende);
    // Puffert gerade (seit)
    let mut puffert: Option<tokio::time::Instant> = None;

    let mut out: Vec<Value> = vec![
        json!({"command": ["observe_property", 1, "pause"]}),
        json!({"command": ["observe_property", 2, "idle-active"]}),
        json!({"command": ["observe_property", 3, "duration"]}),
        json!({"command": ["observe_property", 4, "media-title"]}),
        json!({"command": ["observe_property", 5, "paused-for-cache"]}),
    ];
    if !stand.af.is_empty() {
        out.push(json!({"command": ["set_property", "af", stand.af]}));
    }
    if stand.leise {
        out.push(json!({"command": ["set_property", "volume", LEISE]}));
    }
    let mut now = NowPlaying::default();
    let mut live = false;
    let mut url = String::new();
    // Abgerissener Stream: so oft schon neu verbunden, Stelle des letzten Abrisses, wann neu öffnen (und ab wo)
    let mut versuche = 0u32;
    let mut letztes_ende: Option<u64> = None;
    let mut neu_laden: Option<(tokio::time::Instant, u64)> = None;
    // Angehalten (auch während auf das Neuverbinden gewartet wird); seit wann die Datei zuletzt geladen ist
    let mut pausiert = false;
    let mut geladen: Option<tokio::time::Instant> = None;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    // Seit wann nichts zu tun ist
    let mut ruht = tokio::time::Instant::now();

    loop {
        for v in out.drain(..) {
            let mut line = v.to_string();
            line.push('\n');
            write.write_all(line.as_bytes()).await?;
        }
        let before = now.clone();
        tokio::select! {
            e = &mut ende => return Err(e),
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
                                (true, None) => puffert = Some(tokio::time::Instant::now()),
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
                            geladen = Some(tokio::time::Instant::now());
                            out.push(json!({"command": ["set_property", "start", "none"]}));
                        }
                        "end-file" => match v["reason"].as_str() {
                            Some("eof") => match nach_eof(now.position_ms, now.duration_ms, live, versuche, letztes_ende) {
                                NachEof::Ende => {
                                    now.status = Status::Idle;
                                    let _ = events.send(EngineEvent::Ended(EngineKind::Mpv));
                                }
                                NachEof::NeuLaden { start_ms } => {
                                    versuche += 1;
                                    letztes_ende = Some(now.position_ms);
                                    log::warn!("mpv: Stream abgerissen, verbinde neu ({versuche}/{})", VERSUCHE);
                                    now.status = Status::Loading;
                                    neu_laden = Some((tokio::time::Instant::now() + Duration::from_secs(2), start_ms));
                                }
                                NachEof::Aufgeben => {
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
            // (das Abspielen, für das mpv gestartet wurde, kommt vor allem anderen)
            cmd = async { if stand.zuerst.is_some() { stand.zuerst.take() } else { rx.recv().await } } => match cmd {
                None => return Ok(()),
                Some(MpvCmd::Play { url: u, title, subtitle, start_ms, live: l }) => {
                    crate::system::TON.warten().await;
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
                Some(MpvCmd::Duck(on)) => {
                    stand.leise = on;
                    out.push(json!({"command": ["set_property", "volume", if on { LEISE } else { 100 }]}));
                }
                Some(MpvCmd::Loudness(mode)) => {
                    stand.af = filter(&mode);
                    out.push(json!({"command": ["set_property", "af", stand.af]}));
                }
                Some(MpvCmd::Stop) => {
                    out.push(json!({"command": ["stop"]}));
                    now.status = Status::Idle;
                    neu_laden = None;
                }
            },
            _ = tick.tick() => {
                if now.status != Status::Idle || neu_laden.is_some() {
                    ruht = tokio::time::Instant::now();
                } else if ruht.elapsed() >= RUHE {
                    return Ok(());
                }
                if let Some((wann, start_ms)) = neu_laden
                    && tokio::time::Instant::now() >= wann
                {
                    neu_laden = None;
                    let start = if start_ms > 0 { format!("{:.1}", start_ms as f64 / 1000.0) } else { "none".into() };
                    out.push(json!({"command": ["set_property", "start", start]}));
                    out.push(json!({"command": ["set_property", "pause", pausiert]}));
                    out.push(json!({"command": ["loadfile", url.clone(), "replace"]}));
                }
                if now.status == Status::Playing
                    && geladen.is_some_and(|g| versuche_zurueck(live, versuche, g.elapsed()))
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
            stand.lief = matches!(now.status, Status::Playing | Status::Loading | Status::Paused);
            let _ = events.send(EngineEvent::Now(EngineKind::Mpv, now.clone()));
        }
    }
}

/// So leise während einer Ansage
const LEISE: u8 = 35;
/// So lange ohne Podcast oder Radio, dann endet mpv und gibt seinen Speicher frei
const RUHE: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// So oft darf mpv hintereinander nicht starten, dann sagt die Box es
#[cfg_attr(not(unix), allow(dead_code))]
const STARTS: u32 = 3;

/// Was über mehrere Starts von mpv hinweg gilt
#[derive(Default)]
struct Stand {
    /// Lautstärke angleichen (ein neu gestartetes mpv hat keinen Filter mehr)
    af: &'static str,
    /// Gerade spricht die Box
    leise: bool,
    /// Lief gerade etwas? (stirbt mpv, muss die Box „angehalten“ zeigen, sonst steht sie für immer auf „spielt“)
    lief: bool,
    /// Das Abspielen, für das mpv startet
    zuerst: Option<MpvCmd>,
}

/// mpv läuft nicht: warten, bis etwas abzuspielen ist. Einstellungen merkt sich die Box so lange; alles andere gilt
/// einem Abspielen, das es nicht gibt. false: Die Box endet
#[cfg_attr(not(any(unix, test)), allow(dead_code))]
async fn auf_abspielen(rx: &mut tokio::sync::mpsc::UnboundedReceiver<MpvCmd>, stand: &mut Stand) -> bool {
    while let Some(cmd) = rx.recv().await {
        match cmd {
            MpvCmd::Play { .. } => {
                stand.zuerst = Some(cmd);
                return true;
            }
            MpvCmd::Loudness(mode) => stand.af = filter(&mode),
            MpvCmd::Duck(on) => stand.leise = on,
            MpvCmd::Pause | MpvCmd::Resume | MpvCmd::Stop | MpvCmd::SeekBy(_) | MpvCmd::SeekTo(_) => {}
        }
    }
    false
}

/// So lange darf mpv zum Starten brauchen (gleich nach dem Einschalten hat der Pi viel zu tun). Es vorher abzubrechen
/// und neu zu starten, kostete nur noch mehr Zeit
#[cfg(any(unix, test))]
const START_MAX: std::time::Duration = std::time::Duration::from_secs(20);

/// Warten, bis mpv Verbindungen annimmt. `Ok(Err(…))`: Es hat sich vorher beendet. Befehle bleiben solange in der Schlange.
#[cfg(any(unix, test))]
async fn bereit<S, E, F: Future<Output = std::io::Result<S>>>(
    mut verbinden: impl FnMut() -> F,
    mut beendet: impl FnMut() -> std::io::Result<Option<E>>,
) -> anyhow::Result<Result<S, E>> {
    let seit = tokio::time::Instant::now();
    while seit.elapsed() < START_MAX {
        if let Some(ende) = beendet()? {
            return Ok(Err(ende));
        }
        if let Ok(s) = verbinden().await {
            return Ok(Ok(s));
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    anyhow::bail!("mpv-Socket kommt nicht")
}

#[cfg(unix)]
mod real {
    use std::path::PathBuf;
    use std::time::Duration;

    use tokio::net::UnixStream;
    use tokio::process::Command;
    use tokio::sync::mpsc::UnboundedReceiver;

    use crate::diagnose::{self, ereignis::Ereignis as D};
    use crate::player::{EngineEvent, EngineKind, Events, MpvCmd, NowPlaying};

    /// mpv ist beendet: Code und Signal für die Diagnose
    fn beendet(status: std::process::ExitStatus) {
        diagnose::ereignis(D::MpvEnde { code: status.code(), signal: std::os::unix::process::ExitStatusExt::signal(&status) });
    }

    pub async fn supervise(socket: PathBuf, events: Events, mut rx: UnboundedReceiver<MpvCmd>) {
        let mut stand = super::Stand::default();
        let mut start = super::Start::neu();
        let mut vergeblich = 0;
        // (nur für Podcasts und Radio: Wer nur Spotify hört, spart den Speicher)
        while stand.zuerst.is_some() || super::auf_abspielen(&mut rx, &mut stand).await {
            match run_once(&socket, &events, &mut rx, &mut stand, &mut start).await {
                Ok(()) => vergeblich = 0,
                Err(e) => {
                    log::warn!("mpv: {e:#}");
                    // (gar nicht erst gestartet: gleich noch einmal, das Kind wartet)
                    vergeblich = if stand.zuerst.is_some() { vergeblich + 1 } else { 0 };
                    if stand.zuerst.is_none() || vergeblich >= super::STARTS {
                        let _ = events.send(EngineEvent::Now(EngineKind::Mpv, NowPlaying::default()));
                        let (lief, offen) = (std::mem::take(&mut stand.lief), stand.zuerst.take());
                        if lief || offen.is_some() {
                            let _ = events.send(EngineEvent::Error(EngineKind::Mpv, "mpv beendet".into()));
                        }
                        vergeblich = 0;
                    }
                    tokio::time::sleep(Duration::from_millis(if stand.zuerst.is_some() { 300 } else { 2_000 })).await;
                }
            }
            if rx.is_closed() {
                return;
            }
        }
    }

    async fn run_once(
        socket: &PathBuf,
        events: &Events,
        rx: &mut UnboundedReceiver<MpvCmd>,
        stand: &mut super::Stand,
        start: &mut super::Start,
    ) -> anyhow::Result<()> {
        if let Some(dir) = socket.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let _ = std::fs::remove_file(socket);
        let mut child = Command::new("mpv")
            .args(start.einstellungen())
            .arg(format!("--input-ipc-server={}", socket.display()))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        diagnose::ereignis(D::MpvStart);

        let stream = match super::bereit(|| UnixStream::connect(socket), || child.try_wait()).await? {
            Ok(stream) => stream,
            Err(status) => {
                beendet(status);
                start.endete_gleich();
                anyhow::bail!("mpv endete gleich ({status})");
            }
        };
        let (read, write) = stream.into_split();
        log::info!("mpv bereit");
        diagnose::ereignis(D::MpvBereit);
        let ende = async {
            match child.wait().await {
                Ok(status) => {
                    beendet(status);
                    anyhow::anyhow!("mpv beendet ({status})")
                }
                Err(e) => e.into(),
            }
        };
        let r = super::sitzung(read, write, ende, events, rx, stand).await;
        if r.is_ok() {
            log::info!("mpv beendet, bis wieder etwas zu spielen ist");
        }
        let _ = child.kill().await;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::{NachEof, OHNE_SKRIPTE, START_MAX, Stand, Start, auf_abspielen, bereit, nach_eof, versuche_zurueck};
    use std::time::Duration;

    /// Kennt mpv eine Einstellung nicht, startet es beim nächsten Mal ohne die Zusätze, und dabei bleibt es
    #[test]
    fn mpv_startet_notfalls_ohne_die_zusaetze() {
        let mut start = Start::neu();
        assert!(OHNE_SKRIPTE.iter().all(|o| start.einstellungen().contains(o)));
        for _ in 0..2 {
            start.endete_gleich();
            assert!(!start.einstellungen().iter().any(|e| OHNE_SKRIPTE.contains(e)));
            assert!(start.einstellungen().contains(&"--idle=yes"));
        }
    }

    /// Gleich nach dem Einschalten braucht mpv auch einmal länger: abwarten statt neu starten
    #[tokio::test(start_paused = true)]
    async fn mpv_darf_zum_starten_laenger_brauchen() {
        let start = tokio::time::Instant::now();
        let nach = |s: u64| move || {
            let da = start.elapsed() >= Duration::from_secs(s);
            async move { if da { Ok(s) } else { Err(std::io::ErrorKind::NotFound.into()) } }
        };
        let laeuft = || Ok(None::<i32>);
        assert_eq!(bereit(nach(12), laeuft).await.unwrap(), Ok(12), "nach 5 s abgebrochen");
        assert!(start.elapsed() < Duration::from_secs(13), "sobald es da ist, geht es los");
        // endet es wirklich: gleich neu starten
        let start = tokio::time::Instant::now();
        assert_eq!(bereit(nach(3600), || Ok(Some(1))).await.unwrap(), Err(1));
        assert!(start.elapsed() < Duration::from_secs(1));
        // hängt es: nicht ewig warten
        assert!(bereit(nach(3600), laeuft).await.is_err());
        assert!(start.elapsed() < START_MAX + Duration::from_secs(1));
    }

    /// Ein Befehl aus der Zeit, in der mpv noch startete, geht nicht verloren
    #[tokio::test(start_paused = true)]
    async fn befehl_waehrend_mpv_startet_kommt_an() {
        let mut m = Mpv::neu();
        m.tx.send(MpvCmd::Play { url: "https://radio.example/live".into(), title: "T".into(), subtitle: String::new(), start_ms: 0, live: true }).unwrap();
        assert!(m.befehle(500, 0.0).await.iter().any(|c| c.contains("loadfile")));
    }

    /// Wer nur Spotify hört, braucht kein mpv: Es startet erst zum Abspielen und kennt dann Lautstärke und Ansage
    #[tokio::test(start_paused = true)]
    async fn mpv_startet_erst_zum_abspielen() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut stand = Stand::default();
        for cmd in [MpvCmd::Loudness("soft".into()), MpvCmd::Stop, MpvCmd::Duck(true), MpvCmd::Pause] {
            tx.send(cmd).unwrap();
        }
        assert!(tokio::time::timeout(Duration::from_secs(3600), auf_abspielen(&mut rx, &mut stand)).await.is_err());
        assert!(stand.leise && stand.af == super::filter("soft") && !stand.af.is_empty());
        tx.send(MpvCmd::Play { url: "https://radio.example/live".into(), title: "T".into(), subtitle: String::new(), start_ms: 0, live: true }).unwrap();
        assert!(auf_abspielen(&mut rx, &mut stand).await);
        let mut m = Mpv::gestartet_fuer(stand.zuerst.take());
        // (inzwischen angehalten: gilt danach)
        m.tx.send(MpvCmd::Pause).unwrap();
        let b = m.befehle(500, 0.0).await;
        let stelle = |t: &str| b.iter().position(|c| c.contains(t)).unwrap_or_else(|| panic!("{t}: {b:?}"));
        assert!(stelle("loadfile") < stelle(r#""pause",true"#));
        drop(tx);
        assert!(!auf_abspielen(&mut rx, &mut stand).await, "die Box endet");
    }

    /// Zehn Minuten nichts zu tun: mpv endet ohne Fehler. Nicht, solange etwas spielt oder angehalten ist
    #[tokio::test(start_paused = true)]
    async fn mpv_endet_nach_langer_ruhe() {
        let mut m = Mpv::neu();
        m.spiele(false, 400.0).await;
        m.befehle(3_600_000, 400.0).await;
        assert!(!m.sitzung.is_finished(), "spielt");
        m.tx.send(MpvCmd::Pause).unwrap();
        m.sende(serde_json::json!({"event": "property-change", "name": "pause", "data": true})).await;
        m.befehle(3_600_000, 400.0).await;
        assert!(!m.sitzung.is_finished(), "angehalten");
        m.ereignisse();
        m.tx.send(MpvCmd::Stop).unwrap();
        m.befehle(9 * 60_000, 0.0).await;
        assert!(!m.sitzung.is_finished(), "vielleicht kommt gleich der nächste");
        m.befehle(2 * 60_000, 0.0).await;
        let (r, lief) = tokio::time::timeout(Duration::from_secs(5), &mut m.sitzung).await.unwrap().unwrap();
        assert!(r.is_ok() && !lief);
        assert_eq!((m.ereignisse().0, m.ereignisse().1), (0, 0), "kein Ende einer Folge, kein Fehler");
    }

    /// Ein erfundenes mpv am anderen Ende der Verbindung; die Unterhaltung ist die echte (`sitzung`). Die Uhr steht
    /// im Test (start_paused) und springt, sobald alle warten: 60 s stabiler Lauf kosten keine echte Zeit.
    mod falsches_mpv {
        use crate::player::{EngineEvent, MpvCmd, NowPlaying, Status};
        use serde_json::{Value, json};
        use std::time::Duration;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf};
        use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

        pub struct Mpv {
            lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
            w: WriteHalf<DuplexStream>,
            ev: UnboundedReceiver<EngineEvent>,
            pub tx: UnboundedSender<MpvCmd>,
            /// mpv „stirbt“, wenn das gesendet wird
            sterben: Option<tokio::sync::oneshot::Sender<()>>,
            pub sitzung: tokio::task::JoinHandle<(anyhow::Result<()>, bool)>,
        }

        impl Mpv {
            pub fn neu() -> Mpv {
                Mpv::gestartet_fuer(None)
            }

            pub fn gestartet_fuer(zuerst: Option<MpvCmd>) -> Mpv {
                let (box_seite, mpv_seite) = tokio::io::duplex(1 << 16);
                let (r, w) = tokio::io::split(box_seite);
                let (etx, ev) = unbounded_channel();
                let (tx, mut rx) = unbounded_channel();
                let (sterben, tot) = tokio::sync::oneshot::channel::<()>();
                let sitzung = tokio::spawn(async move {
                    let mut stand = super::super::Stand { zuerst, ..super::super::Stand::default() };
                    let ende = async move {
                        let _ = tot.await;
                        anyhow::anyhow!("mpv beendet")
                    };
                    let r = super::super::sitzung(r, w, ende, &etx, &mut rx, &mut stand).await;
                    (r, stand.lief)
                });
                let (r, w) = tokio::io::split(mpv_seite);
                Mpv { lines: BufReader::new(r).lines(), w, ev, tx, sterben: Some(sterben), sitzung }
            }

            pub async fn sende(&mut self, v: Value) {
                self.w.write_all(format!("{v}\n").as_bytes()).await.unwrap();
            }

            /// Befehle an mpv sammeln, bis `ms` vergangen sind; Fragen nach der Stelle beantwortet es mit `pos` (s)
            pub async fn befehle(&mut self, ms: u64, pos: f64) -> Vec<String> {
                let mut out = vec![];
                let ende = tokio::time::Instant::now() + Duration::from_millis(ms);
                while let Ok(Ok(Some(l))) = tokio::time::timeout_at(ende, self.lines.next_line()).await {
                    let v: Value = serde_json::from_str(&l).unwrap();
                    if v["request_id"] == 100 {
                        self.sende(json!({"request_id": 100, "data": pos, "error": "success"})).await;
                        continue;
                    }
                    if v["command"][0] == "loadfile" || (v["command"][0] == "set_property" && v["command"][1] != "af") {
                        out.push(v["command"].to_string());
                    }
                }
                out
            }

            /// Abspielen und die Datei laden lassen; spielt danach seit 1,5 s
            pub async fn spiele(&mut self, live: bool, pos: f64) {
                let url = if live { "https://radio.example/live" } else { "https://f.example/folge.mp3" };
                self.tx.send(MpvCmd::Play { url: url.into(), title: "T".into(), subtitle: String::new(), start_ms: 0, live }).unwrap();
                self.befehle(300, pos).await;
                self.laedt(live).await;
                self.befehle(1500, pos).await;
            }

            pub async fn laedt(&mut self, live: bool) {
                self.sende(json!({"event": "property-change", "name": "idle-active", "data": false})).await;
                self.sende(json!({"event": "file-loaded"})).await;
                if !live {
                    self.sende(json!({"event": "property-change", "name": "duration", "data": 1200.0})).await;
                }
            }

            /// So meldet mpv einen abgerissenen Stream (genauso wie ein echtes Ende)
            pub async fn abriss(&mut self) {
                self.sende(json!({"event": "end-file", "reason": "eof"})).await;
                self.sende(json!({"event": "property-change", "name": "duration"})).await;
                self.sende(json!({"event": "property-change", "name": "idle-active", "data": true})).await;
            }

            pub fn stirbt(&mut self) {
                let _ = self.sterben.take().unwrap().send(());
            }

            /// (zu Ende, Fehler, letzter Stand) seit dem letzten Aufruf
            pub fn ereignisse(&mut self) -> (usize, usize, Option<NowPlaying>) {
                let (mut ende, mut fehler, mut now) = (0, 0, None);
                while let Ok(e) = self.ev.try_recv() {
                    match e {
                        EngineEvent::Ended(_) => ende += 1,
                        EngineEvent::Error(..) => fehler += 1,
                        EngineEvent::Now(_, n) => now = Some(n),
                        _ => {}
                    }
                }
                (ende, fehler, now)
            }

            pub fn status(&mut self) -> Option<Status> {
                self.ereignisse().2.map(|n| n.status)
            }
        }
    }
    use crate::player::{MpvCmd, Status};
    use falsches_mpv::Mpv;

    /// BUG-03: Ein abgerissener Stream gilt nicht als gehört, die Folge geht 3 s vor der Stelle weiter
    #[tokio::test(start_paused = true)]
    async fn abriss_verbindet_neu_an_der_stelle() {
        let mut m = Mpv::neu();
        m.spiele(false, 400.0).await;
        m.ereignisse();
        m.abriss().await;
        let b = m.befehle(3500, 400.0).await;
        assert_eq!(m.ereignisse().0, 0, "als zu Ende gehört gemeldet");
        assert!(b.iter().any(|c| c.contains("loadfile")) && b.iter().any(|c| c.contains("397.0")), "{b:?}");
    }

    /// Das echte Ende einer Folge bleibt ein Ende
    #[tokio::test(start_paused = true)]
    async fn echtes_ende_bleibt_ende() {
        let mut m = Mpv::neu();
        m.spiele(false, 1195.0).await;
        m.ereignisse();
        m.abriss().await;
        let b = m.befehle(3000, 1195.0).await;
        assert_eq!(m.ereignisse().0, 1, "echtes Ende nicht gemeldet");
        assert!(!b.iter().any(|c| c.contains("loadfile")), "{b:?}");
    }

    /// BUG-36: Pause in den 2 s vor dem Neuverbinden bleibt stehen, die Box zeigt „angehalten“, Weiter geht weiter
    #[tokio::test(start_paused = true)]
    async fn pause_waehrend_des_neuverbindens_bleibt() {
        let mut m = Mpv::neu();
        m.spiele(false, 400.0).await;
        m.abriss().await;
        m.befehle(300, 400.0).await;
        m.tx.send(MpvCmd::Pause).unwrap();
        let b = m.befehle(3500, 400.0).await;
        assert_eq!(m.status(), Some(Status::Paused), "zeigt nicht „angehalten“");
        let letzte = b.iter().rfind(|c| c.contains("\"pause\"")).cloned().unwrap_or_default();
        assert!(letzte.contains("true") && b.iter().any(|c| c.contains("loadfile")), "Pause gedrückt, die Folge läuft trotzdem los: {b:?}");
        m.laedt(false).await;
        m.befehle(300, 400.0).await;
        assert_eq!(m.status(), Some(Status::Paused), "nach dem Neuladen nicht mehr angehalten");
        m.tx.send(MpvCmd::Resume).unwrap();
        let b = m.befehle(300, 400.0).await;
        assert!(b.iter().any(|c| c.contains("\"pause\",false")), "{b:?}");
    }

    /// BUG-37: Ein Radio, das nach dem Neuverbinden eine Minute lief, darf wieder neu verbinden; es gibt auch nach
    /// dem vierten Abriss am Tag nicht auf
    #[tokio::test(start_paused = true)]
    async fn radio_ueber_den_tag_mehrmals_abgerissen() {
        let mut m = Mpv::neu();
        m.spiele(true, 0.0).await;
        for n in 1..=5 {
            m.ereignisse();
            m.abriss().await;
            let b = m.befehle(3300, 0.0).await;
            let fehler = m.ereignisse().1;
            assert!(fehler == 0 && b.iter().any(|c| c.contains("loadfile")), "Abriss {n}: kein neuer Versuch, {fehler} Fehler");
            m.laedt(true).await;
            // (läuft wieder über eine Minute)
            m.befehle(61_000, 0.0).await;
        }
    }

    /// Gegenstück: Ein kaputter Sender, der gleich wieder abbricht, gibt nach drei Versuchen auf
    #[tokio::test(start_paused = true)]
    async fn kaputter_sender_gibt_nach_drei_versuchen_auf() {
        let mut m = Mpv::neu();
        m.spiele(true, 0.0).await;
        for n in 1..=4 {
            m.ereignisse();
            m.abriss().await;
            let b = m.befehle(3300, 0.0).await;
            let laedt = b.iter().any(|c| c.contains("loadfile"));
            assert_eq!((laedt, m.ereignisse().1), if n < 4 { (true, 0) } else { (false, 1) }, "Abriss {n}");
            if n < 4 {
                m.laedt(true).await;
                m.befehle(200, 0.0).await;
            }
        }
    }

    /// BUG-09: Stirbt mpv mitten im Abspielen, endet die Unterhaltung mit einem Fehler und meldet „lief gerade“:
    /// daran zeigt supervise „angehalten“ und meldet den Fehler, statt für immer auf „spielt“ zu stehen
    #[tokio::test(start_paused = true)]
    async fn absturz_wird_gemeldet() {
        let mut m = Mpv::neu();
        m.spiele(false, 400.0).await;
        m.stirbt();
        let (r, lief) = tokio::time::timeout(Duration::from_secs(5), &mut m.sitzung).await.unwrap().unwrap();
        assert!(r.is_err() && lief, "{r:?} {lief}");
    }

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
