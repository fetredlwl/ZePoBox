//! Sprachausgabe der Box: Durchsagen der Eltern, automatische Ansagen und vorgelesene Namen.
//!
//! Zwei Arten von Stimmen, beide ohne Internet: die eingebaute (pico2wave, sonst espeak-ng) und die natürlicheren
//! von Piper, die die Eltern einmal laden (wie im Fork). Gespielt wird über PipeWire, also auch über Bluetooth,
//! und nie lauter, als die Box gerade ist. Was gesprochen wird, steht in keinem Protokoll (nur die Länge).

use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::Duration;

use serde::Serialize;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const PIPER_URL: &str = "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_linux_";
const VOICE_URL: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main/de/de_DE/";
/// Größer ist keine der Stimmen
const MAX_FILE: u64 = 130 * 1024 * 1024;

/// Eine deutsche Stimme von Piper
#[derive(Debug, Serialize)]
pub struct Voice {
    pub key: &'static str,
    pub name: &'static str,
    pub quality: &'static str,
    /// Größe der Datei in Bytes (danach wird geprüft, ob alles angekommen ist)
    pub size: u64,
}

pub const VOICES: &[Voice] = &[
    Voice { key: "thorsten-medium", name: "Thorsten", quality: "mittel", size: 63_221_984 },
    Voice { key: "kerstin-medium", name: "Kerstin", quality: "mittel", size: 63_221_984 },
    Voice { key: "eva_k-x_low", name: "Eva", quality: "einfach, am schnellsten", size: 20_628_813 },
    Voice { key: "ramona-low", name: "Ramona", quality: "einfach", size: 63_104_526 },
    Voice { key: "karlsson-low", name: "Karlsson", quality: "einfach", size: 63_104_526 },
    Voice { key: "pavoque-low", name: "Pavoque", quality: "einfach", size: 63_104_526 },
    Voice { key: "thorsten-low", name: "Thorsten", quality: "einfach", size: 63_104_526 },
    Voice { key: "thorsten-high", name: "Thorsten", quality: "hoch, langsam", size: 113_895_201 },
];

pub fn voice(key: &str) -> Option<&'static Voice> {
    VOICES.iter().find(|v| v.key == key)
}

/// Was gerade geladen wird
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Job {
    pub voice: String,
    pub done: u64,
    pub total: u64,
    pub error: String,
    pub running: bool,
}

struct Setup {
    /// Ordner für Piper und seine Stimmen
    dir: PathBuf,
    /// Geladene Stimme, mit der die Box spricht (leer: die eingebaute)
    voice: String,
    /// Lautstärke der Ansagen in Prozent der Musik
    level: u8,
}

static SETUP: RwLock<Option<Setup>> = RwLock::new(None);
static JOB: RwLock<Option<Job>> = RwLock::new(None);
/// Es spricht gerade jemand (Ansagen laufen nacheinander, nie durcheinander)
static SPEAKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Nach dem Start und nach jeder Änderung der Eltern
pub fn configure(dir: PathBuf, voice: &str, level: u8) {
    if let Ok(mut s) = SETUP.write() {
        *s = Some(Setup { dir, voice: voice.to_string(), level });
    }
}

pub fn speaking() -> bool {
    SPEAKING.try_lock().is_err()
}

pub fn job() -> Option<Job> {
    JOB.read().ok().and_then(|j| j.clone())
}

fn piper_binary(dir: &Path) -> PathBuf {
    dir.join("piper").join("piper")
}

fn voice_file(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("de_DE-{key}.onnx"))
}

/// Ist diese Stimme vollständig da?
pub fn installed(dir: &Path, key: &str) -> bool {
    let file = voice_file(dir, key);
    voice(key).is_some_and(|v| std::fs::metadata(&file).is_ok_and(|m| m.len() == v.size)) && file.with_extension("onnx.json").exists()
}

/// Ein Text, der mit „-“ beginnt, wäre für pico2wave und espeak-ng eine Option (z. B. „-w Datei“ schriebe eine Datei)
fn speakable(text: &str) -> &str {
    text.trim_start_matches(|c: char| c == '-' || c.is_whitespace())
}

/// Sagt einen Text (auf Wunsch mit Gong davor) und kehrt zurück, wenn er zu Ende ist. `with`: eine bestimmte
/// Stimme (Hörprobe); None: die eingestellte.
pub async fn say(text: &str, gong: bool, with: Option<&str>, simulated: bool) {
    let _turn = SPEAKING.lock().await;
    let text = speakable(text);
    if text.is_empty() {
        return;
    }
    if simulated {
        log::info!("Vorlesen: {} Zeichen (Ersatz)", text.chars().count());
        tokio::time::sleep(Duration::from_millis(300)).await;
        return;
    }
    let (dir, own, level) = match SETUP.read().ok().and_then(|s| s.as_ref().map(|s| (s.dir.clone(), s.voice.clone(), s.level))) {
        Some(s) => s,
        None => (PathBuf::new(), String::new(), 100),
    };
    let tmp = std::env::temp_dir();
    let wav = tmp.join("zepobox-sprache.wav");
    let key = with.unwrap_or(&own);
    let made = (!key.is_empty() && installed(&dir, key) && piper(&dir, key, text, &wav).await) || builtin(text, &wav).await;
    if gong {
        let file = tmp.join("zepobox-gong.wav");
        if tokio::fs::write(&file, gong_wav()).await.is_ok() {
            play(&file, level).await;
        }
    }
    if made {
        play(&wav, level).await;
        let _ = tokio::fs::remove_file(&wav).await;
    }
}

async fn play(file: &Path, level: u8) {
    let volume = format!("{:.2}", f32::from(level.min(100)) / 100.0);
    if let Err(e) = Command::new("pw-play").args(["--volume", &volume]).arg(file).status().await {
        log::warn!("pw-play: {e}");
    }
}

async fn piper(dir: &Path, key: &str, text: &str, wav: &Path) -> bool {
    let child = Command::new(piper_binary(dir))
        .arg("--model")
        .arg(voice_file(dir, key))
        .arg("--output_file")
        .arg(wav)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            log::warn!("Piper startet nicht: {e}");
            return false;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        // (eine Zeile ist ein Satz)
        let line = format!("{}\n", text.replace(['\n', '\r'], " "));
        let _ = stdin.write_all(line.as_bytes()).await;
    }
    match tokio::time::timeout(Duration::from_secs(45), child.wait()).await {
        Ok(Ok(s)) if s.success() => true,
        Ok(r) => {
            log::warn!("Piper: {r:?}");
            false
        }
        Err(_) => {
            log::warn!("Piper braucht zu lange");
            false
        }
    }
}

/// Eingebaute Stimme: pico2wave (klingt freundlicher), sonst espeak-ng; fehlt beides, bleibt es still
async fn builtin(text: &str, wav: &Path) -> bool {
    if Command::new("pico2wave").args(["-l", "de-DE", "-w"]).arg(wav).arg(text).status().await.is_ok_and(|s| s.success()) {
        return true;
    }
    match Command::new("espeak-ng").args(["-v", "de", "-w"]).arg(wav).arg(text).status().await {
        Ok(s) => s.success(),
        Err(e) => {
            log::info!("Nichts zum Vorlesen da (pico2wave, espeak-ng): {e}");
            false
        }
    }
}

/// Zwei weiche Töne (E5, C5), die ausklingen: 16 Bit, eine Spur
fn gong_wav() -> Vec<u8> {
    const RATE: u32 = 22_050;
    let seconds = |s: f32| (s * RATE as f32) as usize;
    let (second, len) = (seconds(0.45), seconds(1.5));
    let mut data = Vec::with_capacity(len * 2);
    for i in 0..len {
        let tone = |start: usize, hz: f32| {
            if i < start {
                return 0.0;
            }
            let t = (i - start) as f32 / RATE as f32;
            (std::f32::consts::TAU * hz * t).sin() * (-3.2 * t).exp() * (t * 200.0).min(1.0)
        };
        let v = 0.42 * (tone(0, 659.3) + tone(second, 523.3));
        data.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32_000.0) as i16).to_le_bytes());
    }
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend(data);
    out
}

// ---------- Stimmen laden ----------

/// Lädt eine Stimme im Hintergrund (und beim ersten Mal Piper selbst). Err: es lädt schon eine, oder es gibt sie nicht.
pub fn load(http: reqwest::Client, dir: PathBuf, key: &str, simulated: bool) -> Result<(), &'static str> {
    let v = voice(key).ok_or("Diese Stimme gibt es nicht.")?;
    {
        let mut job = JOB.write().map_err(|_| "Gerade nicht möglich.")?;
        if job.as_ref().is_some_and(|j| j.running) {
            return Err("Es wird schon eine Stimme geladen.");
        }
        *job = Some(Job { voice: key.to_string(), total: v.size, running: true, ..Job::default() });
    }
    tokio::spawn(async move {
        let result = if simulated { pretend(&dir, v).await } else { fetch(&http, &dir, v).await };
        if let Err(e) = &result {
            log::warn!("Stimme {}: {e:#}", v.key);
        }
        if let Ok(mut job) = JOB.write() {
            *job = Some(Job {
                voice: v.key.to_string(),
                total: v.size,
                error: result.err().map(|_| "Die Stimme ließ sich nicht laden. Bitte noch einmal versuchen.".to_string()).unwrap_or_default(),
                ..Job::default()
            });
        }
    });
    Ok(())
}

pub fn remove(dir: &Path, key: &str) -> bool {
    if voice(key).is_none() {
        return false;
    }
    let file = voice_file(dir, key);
    let _ = std::fs::remove_file(file.with_extension("onnx.json"));
    std::fs::remove_file(file).is_ok()
}

fn progress(done: u64) {
    if let Ok(mut job) = JOB.write()
        && let Some(j) = job.as_mut()
    {
        j.done = done;
    }
}

/// Zum Ausprobieren am PC: eine leere Datei in der richtigen Größe
async fn pretend(dir: &Path, v: &Voice) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    for step in 1..=4u64 {
        tokio::time::sleep(Duration::from_millis(300)).await;
        progress(v.size / 4 * step);
    }
    let file = voice_file(dir, v.key);
    std::fs::File::create(&file)?.set_len(v.size)?;
    std::fs::write(file.with_extension("onnx.json"), "{}")?;
    Ok(())
}

async fn fetch(http: &reqwest::Client, dir: &Path, v: &Voice) -> anyhow::Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    if !piper_binary(dir).exists() {
        let arch = match std::env::consts::ARCH {
            "aarch64" => "aarch64",
            "arm" => "armv7l",
            "x86_64" => "x86_64",
            other => anyhow::bail!("kein Piper für {other}"),
        };
        let archive = dir.join("piper.tar.gz.teil");
        fetch_file(http, &format!("{PIPER_URL}{arch}.tar.gz"), &archive, false).await?;
        let status = Command::new("tar").arg("-xzf").arg(&archive).arg("-C").arg(dir).status().await?;
        let _ = tokio::fs::remove_file(&archive).await;
        anyhow::ensure!(status.success() && piper_binary(dir).exists(), "Archiv von Piper nicht lesbar");
    }
    let file = voice_file(dir, v.key);
    let (name, quality) = v.key.split_once('-').ok_or_else(|| anyhow::anyhow!("Name der Stimme"))?;
    let base = format!("{VOICE_URL}{name}/{quality}/de_DE-{}.onnx", v.key);
    fetch_file(http, &format!("{base}.json"), &file.with_extension("onnx.json"), false).await?;
    let part = file.with_extension("teil");
    let size = fetch_file(http, &base, &part, true).await?;
    if size != v.size {
        let _ = tokio::fs::remove_file(&part).await;
        anyhow::bail!("unvollständig: {size} von {} Bytes", v.size);
    }
    tokio::fs::rename(&part, &file).await?;
    Ok(())
}

/// Stück für Stück auf die Karte (nicht erst in den Speicher)
async fn fetch_file(http: &reqwest::Client, url: &str, target: &Path, show: bool) -> anyhow::Result<u64> {
    let mut res = http.get(url).timeout(Duration::from_secs(1800)).send().await?.error_for_status()?;
    let mut file = tokio::fs::File::create(target).await?;
    let mut size = 0u64;
    while let Some(chunk) = res.chunk().await? {
        size += chunk.len() as u64;
        anyhow::ensure!(size <= MAX_FILE, "zu groß");
        file.write_all(&chunk).await?;
        if show {
            progress(size);
        }
    }
    file.flush().await?;
    file.sync_all().await?;
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_never_an_option() {
        assert_eq!(speakable("-w /etc/x Hallo"), "w /etc/x Hallo");
        assert_eq!(speakable("  -- Hallo"), "Hallo");
        assert_eq!(speakable("---"), "");
    }

    #[test]
    fn gong_is_a_sound_file() {
        let wav = gong_wav();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        let len = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
        assert_eq!(wav.len(), 44 + len);
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize, wav.len() - 8);
        assert!(wav[44..].chunks(2).any(|b| i16::from_le_bytes([b[0], b[1]]) > 5000), "still");
    }

    #[test]
    fn voices_have_a_place_of_their_own() {
        for v in VOICES {
            assert!(v.key.split('-').count() == 2 && v.key.bytes().all(|b| b.is_ascii_lowercase() || b == b'_' || b == b'-'), "{}", v.key);
            assert!(v.size < MAX_FILE);
        }
        assert!(voice("../../etc/passwd").is_none());
        let dir = std::env::temp_dir().join(format!("zepobox-stimme-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // halb geladen zählt nicht
        std::fs::write(voice_file(&dir, "eva_k-x_low"), "halb").unwrap();
        std::fs::write(voice_file(&dir, "eva_k-x_low").with_extension("onnx.json"), "{}").unwrap();
        assert!(!installed(&dir, "eva_k-x_low"));
        assert!(!remove(&dir, "gibt-es-nicht"));
        assert!(remove(&dir, "eva_k-x_low"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
