//! Sprachausgabe der Box: Durchsagen der Eltern, automatische Ansagen und vorgelesene Namen.
//!
//! Gesprochen wird ausschließlich mit der Stimme von Google (wie im Fork ab Werk): Selbst zu sprechen wäre für die
//! kleinen Boxen zu langsam. Der Text geht dafür einmal an Google; die fertige Ansage bleibt auf der Box und wird beim
//! nächsten Mal von dort gespielt. Ohne Internet sagt die Box nur, was sie schon einmal gesagt hat.
//!
//! Gespielt wird über PipeWire, also auch über Bluetooth, und nie lauter, als die Box gerade ist. Was gesprochen wird,
//! steht in keinem Protokoll (nur die Länge).

use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};
use tokio::process::Command;

use crate::diagnose::{self, ereignis::{Dienst, DienstFehlerArt}};

const URL: &str = "https://translate.google.com/translate_tts";
/// Länger nimmt Google einen Text nicht an (Zeichen)
const PART: usize = 190;
/// So viel Platz dürfen gemerkte Ansagen belegen; die am längsten nicht gebrauchten gehen zuerst
const CACHE_MAX: u64 = 40 * 1024 * 1024;

pub const OFFLINE: &str = "Die Box erreicht die Stimme von Google gerade nicht. Hat sie Internet?";

#[derive(Debug, Clone)]
struct Setup {
    dir: PathBuf,
    /// Lautstärke der Ansagen in Prozent der Musik
    level: u8,
}

static SETUP: RwLock<Option<Setup>> = RwLock::new(None);
/// Es spricht gerade jemand (Ansagen laufen nacheinander, nie durcheinander)
#[cfg(not(test))]
fn spricht() -> &'static tokio::sync::Mutex<()> {
    static SPEAKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    &SPEAKING
}
// (jeder Test spricht für sich: Sonst wartet er auf die Ansagen der anderen, bis seine eigene verfallen ist)
#[cfg(test)]
fn spricht() -> &'static tokio::sync::Mutex<()> {
    thread_local!(static SPEAKING: &'static tokio::sync::Mutex<()> = Box::leak(Box::default()));
    SPEAKING.with(|s| *s)
}

/// Nach dem Start und nach jeder Änderung der Eltern. `dir`: hier liegen die gemerkten Ansagen
pub fn configure(dir: PathBuf, level: u8) {
    if let Ok(mut s) = SETUP.write() {
        *s = Some(Setup { dir, level });
    }
}

pub fn speaking() -> bool {
    spricht().try_lock().is_err()
}

fn setup() -> Setup {
    SETUP.read().ok().and_then(|s| s.clone()).unwrap_or_else(|| Setup { dir: std::env::temp_dir().join("zepobox-sprache"), level: 100 })
}

/// In Stücke teilen, die Google annimmt: am liebsten nach einem Satz, sonst nach einem Komma oder Wort
fn parts(text: &str) -> Vec<String> {
    let mut rest: Vec<char> = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    let mut out = Vec::new();
    while rest.len() > PART {
        let find = |ends: &[char]| (PART / 3..PART).rev().find(|&i| ends.contains(&rest[i]));
        let cut = find(&['.', '!', '?', ':', ';']).or_else(|| find(&[','])).or_else(|| find(&[' '])).unwrap_or(PART - 1) + 1;
        let tail = rest.split_off(cut);
        out.push(rest.iter().collect::<String>().trim().to_string());
        rest = tail;
    }
    out.push(rest.iter().collect::<String>().trim().to_string());
    // (nur Satzzeichen: darauf antwortet Google mit einem Fehler)
    out.retain(|p| p.chars().any(char::is_alphanumeric));
    out
}

fn file_for(dir: &Path, part: &str) -> PathBuf {
    let hash = crate::auth::hex(&Sha256::digest(format!("de|{part}")));
    dir.join(format!("{}.mp3", &hash[..32]))
}

/// Eine Tondatei? (MP3 beginnt mit „ID3“ oder dem Zeichen eines Tonblocks – eine Fehlerseite nicht)
fn is_mp3(data: &[u8]) -> bool {
    data.len() > 200 && (data.starts_with(b"ID3") || (data[0] == 0xff && data[1] & 0xe0 == 0xe0))
}

/// Die Ansage besorgen: gemerkt oder von Google. Err: Text für die Eltern
async fn files(http: &reqwest::Client, dir: &Path, text: &str) -> Result<Vec<PathBuf>, &'static str> {
    let mut out = Vec::new();
    for part in parts(text) {
        let file = file_for(dir, &part);
        if tokio::fs::metadata(&file).await.is_ok_and(|m| m.len() > 200) {
            // (für das Aufräumen: gerade gebraucht)
            let _ = std::fs::File::options().append(true).open(&file).and_then(|f| f.set_modified(SystemTime::now()));
            out.push(file);
            continue;
        }
        let res = http
            .get(URL)
            .query(&[("ie", "UTF-8"), ("q", &part), ("tl", "de"), ("client", "tw-ob")])
            .timeout(Duration::from_secs(10))
            .send()
            .await
            // (nie die Adresse ins Protokoll: darin steht der Text)
            .map_err(|e| {
                diagnose::dienst_netz(Dienst::GoogleStimme, &e);
                OFFLINE
            })?;
        if !res.status().is_success() {
            log::warn!("Stimme von Google: Antwort {}", res.status().as_u16());
            diagnose::dienst_fehler(Dienst::GoogleStimme, DienstFehlerArt::Status, Some(res.status().as_u16()));
            return Err("Google hat die Ansage gerade abgelehnt. Bitte später noch einmal versuchen.");
        }
        let data = crate::episodes::read_limited(res, 2 * 1024 * 1024).await.map_err(|_| OFFLINE)?;
        if !is_mp3(&data) {
            log::warn!("Stimme von Google: keine Tondatei");
            diagnose::dienst_fehler(Dienst::GoogleStimme, DienstFehlerArt::Antwort, None);
            return Err("Google hat die Ansage gerade abgelehnt. Bitte später noch einmal versuchen.");
        }
        crate::state::write_private(&file, &data).map_err(|_| "Die Ansage ließ sich nicht speichern.")?;
        out.push(file);
    }
    Ok(out)
}

/// Ansage im Voraus holen: So hält die Musik nicht an, während Google noch spricht, und die Eltern erfahren gleich,
/// wenn es nicht geht
pub async fn prepare(http: &reqwest::Client, text: &str, simulated: bool) -> Result<(), &'static str> {
    if simulated {
        return Ok(());
    }
    let dir = setup().dir;
    files(http, &dir, text).await?;
    let _ = tokio::task::spawn_blocking(move || tidy(&dir, CACHE_MAX)).await;
    Ok(())
}

/// Zu viel gemerkt: die am längsten nicht gebrauchten Ansagen löschen
fn tidy(dir: &Path, max: u64) {
    let Ok(list) = std::fs::read_dir(dir) else { return };
    let mut all: Vec<(SystemTime, u64, PathBuf)> = list
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "mp3"))
        .filter_map(|e| e.metadata().ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), e.path())))
        .collect();
    let mut sum: u64 = all.iter().map(|a| a.1).sum();
    all.sort();
    for (_, size, path) in all {
        if sum <= max {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            sum -= size;
        }
    }
}

/// Wann eine Ansage nichts mehr zu sagen hat. Früher warteten alle in einer Schlange: Wer durch die Cover wischte, hörte
/// die Namen noch, wenn längst etwas anderes zu sehen war (Rückmeldung 24.12.2026: ein Ton „völlig zeitversetzt“)
#[derive(Debug, Clone, Copy)]
pub struct Gilt {
    /// Fürs Protokoll: Was für eine Ansage (nie der Text) und seit wann sie gewünscht ist
    art: &'static str,
    seit: Instant,
    /// Bis dahin muss sie angefangen haben
    bis: Option<Instant>,
    /// Nummer des Namens: Ein neuerer löst ihn ab, auch mitten im Wort
    name: Option<u64>,
}

type Namen = tokio::sync::watch::Sender<u64>;
#[cfg(not(test))]
static NAME: std::sync::LazyLock<Namen> = std::sync::LazyLock::new(|| tokio::sync::watch::channel(0).0);
// (Tests laufen nebeneinander, jeder auf seinem Faden: Die Seitenwechsel des einen beenden nicht die Namen des anderen)
#[cfg(test)]
thread_local!(static NAME: Namen = tokio::sync::watch::channel(0).0);

#[cfg(not(test))]
fn namen() -> Namen {
    NAME.clone()
}
#[cfg(test)]
fn namen() -> Namen {
    NAME.with(Clone::clone)
}

/// Vorgelesene Namen gelten nicht mehr (neuer Name, andere Seite)
pub fn namen_verwerfen() -> u64 {
    let mut nr = 0;
    namen().send_modify(|n| {
        *n += 1;
        nr = *n;
    });
    nr
}

impl Gilt {
    pub fn immer(art: &'static str) -> Gilt {
        Gilt { art, seit: Instant::now(), bis: None, name: None }
    }
    pub fn hoechstens(art: &'static str, frist: Duration) -> Gilt {
        Gilt { bis: Some(Instant::now() + frist), ..Gilt::immer(art) }
    }
    /// Der Name eines Covers: löst den vorigen ab
    pub fn name(frist: Duration) -> Gilt {
        Gilt { name: Some(namen_verwerfen()), ..Gilt::hoechstens("Name eines Covers", frist) }
    }
    fn noch(&self) -> bool {
        self.bis.is_none_or(|t| Instant::now() < t) && self.name.is_none_or(|n| *namen().borrow() == n)
    }
    /// Kehrt zurück, sobald ein neuerer Name gilt
    async fn abgeloest(&self) {
        let Some(nr) = self.name else { return std::future::pending().await };
        let mut rx = namen().subscribe();
        let _ = rx.wait_for(|n| *n != nr).await;
    }
}

/// Sagt einen Text (auf Wunsch mit Gong davor) und kehrt zurück, wenn er zu Ende ist. Ergebnis: Wurde er gesagt?
pub async fn say(http: &reqwest::Client, text: &str, gong: bool, simulated: bool, gilt: Gilt) -> bool {
    tokio::select! {
        gesagt = sagen(http, text, gong, simulated, gilt) => gesagt,
        () = gilt.abgeloest() => false,
    }
}

async fn sagen(http: &reqwest::Client, text: &str, gong: bool, simulated: bool, gilt: Gilt) -> bool {
    let _turn = spricht().lock().await;
    if text.trim().is_empty() || !gilt.noch() {
        return false;
    }
    if simulated {
        log::info!("Vorlesen: {} Zeichen (Ersatz)", text.chars().count());
        tokio::time::sleep(Duration::from_millis(300)).await;
        return true;
    }
    let s = setup();
    let list = match files(http, &s.dir, text).await {
        Ok(l) => l,
        // (dann auch kein Gong: Danach käme nichts)
        Err(e) => {
            log::warn!("Ansage: {e}");
            return false;
        }
    };
    crate::system::TON.warten().await;
    // (Google brauchte zu lange: gemerkt ist sie jetzt, gesagt wird sie beim nächsten Mal)
    if !gilt.noch() {
        return false;
    }
    // (hört jemand eine Stimme, die er nicht zuordnen kann: Steht hier nichts, kam sie nicht von der Box)
    log::info!("Ansage ({}): {} Zeichen, {} ms nach dem Anlass", gilt.art, text.chars().count(), gilt.seit.elapsed().as_millis());
    crate::starts::ton("Ansage");
    if gong {
        let file = std::env::temp_dir().join("zepobox-gong.wav");
        if tokio::fs::write(&file, gong_wav()).await.is_ok() {
            play(&[file], s.level).await;
        }
    }
    play(&list, s.level).await;
    true
}

/// Mit einem eigenen mpv (die Musik behält ihres); höchstens zwei Minuten
async fn play(files: &[PathBuf], level: u8) {
    let child = Command::new("mpv")
        .args(["--no-config", "--no-video", "--really-quiet", "--no-terminal", "--ao=pipewire", "--audio-client-name=zepobox-ansage", "--gapless-audio=yes"])
        .arg(format!("--volume={}", level.min(100)))
        .arg("--")
        .args(files)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .status();
    match tokio::time::timeout(Duration::from_secs(120), child).await {
        Ok(Ok(s)) if s.success() => return,
        Ok(Ok(s)) => log::warn!("Ansage: mpv {s}"),
        Ok(Err(e)) => log::warn!("Ansage: mpv {e}"),
        Err(_) => log::warn!("Ansage: mpv wurde nicht fertig"),
    }
    diagnose::ereignis(diagnose::ereignis::Ereignis::AnsageStumm);
}

/// Stille, am Tor vorbei, bis die Aufgabe abgebrochen wird (höchstens zwanzig Sekunden). Ein Ausgang, auf dem seit dem
/// Einschalten noch nichts spielte, nimmt oder meldet die Lautstärke nicht zuverlässig (`app::anlauf`)
pub fn stille() -> tokio::task::AbortHandle {
    tokio::spawn(async {
        let datei = std::env::temp_dir().join("zepobox-stille.wav");
        if let Err(e) = tokio::fs::write(&datei, wav(&vec![0; 22_050 * 2 * 20], 22_050)).await {
            return log::warn!("Ausgang wecken: {e}");
        }
        // (pw-play gehört zu PipeWire und ist viel schneller da als mpv)
        for (programm, args) in [("pw-play", &[][..]), ("mpv", &["--no-config", "--really-quiet", "--no-terminal", "--ao=pipewire"][..])] {
            match Command::new(programm).args(args).arg(&datei).stdin(std::process::Stdio::null()).kill_on_drop(true).status().await {
                Ok(s) if s.success() => return,
                Ok(s) => log::warn!("Ausgang wecken: {programm} {s}"),
                Err(e) => log::warn!("Ausgang wecken: {programm} {e}"),
            }
        }
    })
    .abort_handle()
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
    wav(&data, RATE)
}

/// 16 Bit, eine Spur
fn wav(data: &[u8], rate: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_texts_are_cut_between_words() {
        assert_eq!(parts("Das Essen ist fertig!"), ["Das Essen ist fertig!"]);
        assert!(parts("  … !  ").is_empty());
        let long = "Bitte kommt alle zum Essen. ".repeat(10) + &"Wort ".repeat(60) + &"x".repeat(250);
        let p = parts(&long);
        assert!(p.len() > 3 && p.iter().all(|x| x.chars().count() <= PART), "{p:?}");
        assert!(p[0].ends_with("Essen."));
        // nichts geht verloren
        let plain = |t: &str| t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        assert_eq!(plain(&p.concat()), plain(&long));
        // Umlaute zählen als ein Zeichen
        assert!(parts(&"Ärger über Öl ".repeat(40)).iter().all(|x| x.chars().count() <= PART));
    }

    #[tokio::test]
    async fn spoken_once_needs_no_internet_again() {
        let dir = std::env::temp_dir().join(format!("zepobox-ansage-{}", crate::auth::random_token()));
        std::fs::create_dir_all(&dir).unwrap();
        // (nirgendwohin: Jede Anfrage scheitert sofort)
        let http = reqwest::Client::builder().proxy(reqwest::Proxy::all("http://127.0.0.1:1").unwrap()).build().unwrap();
        assert_eq!(files(&http, &dir, "Zähne putzen!").await.unwrap_err(), OFFLINE);
        let file = file_for(&dir, "Zähne putzen!");
        std::fs::write(&file, vec![0xffu8; 400]).unwrap();
        assert_eq!(files(&http, &dir, " Zähne  putzen! ").await.unwrap(), std::slice::from_ref(&file));
        assert!(!file.to_string_lossy().contains("putzen"));
        // Platz begrenzt: das Älteste geht zuerst
        let newer = file_for(&dir, "Essen!");
        std::fs::write(&newer, vec![0xffu8; 400]).unwrap();
        std::fs::File::options().append(true).open(&file).unwrap().set_modified(SystemTime::now() - Duration::from_secs(900)).unwrap();
        tidy(&dir, 500);
        assert!(!file.exists() && newer.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Rückmeldung 24.12.2026: Töne kamen „völlig zeitversetzt“
    #[tokio::test]
    async fn verspaetete_ansagen_entfallen() {
        let http = reqwest::Client::new();
        let alt = Gilt::name(Duration::from_secs(3));
        let neu = Gilt::name(Duration::from_secs(3));
        assert!(!say(&http, "Lumi", false, true, alt).await, "ein neuerer Name löst ihn ab");
        assert!(say(&http, "Nori", false, true, neu).await);
        // mitten im Wort abgelöst
        let laeuft = Gilt::name(Duration::from_secs(3));
        let (gesagt, _) = tokio::join!(say(&http, "Lumi", false, true, laeuft), async { namen_verwerfen() });
        assert!(!gesagt);
        // zu spät dran
        let spaet = Gilt::hoechstens("Hinweis", Duration::from_millis(20));
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert!(!say(&http, "Hinweis", false, true, spaet).await);
        // eine Durchsage der Eltern kommt immer
        assert!(say(&http, "Essen!", false, true, Gilt::immer("Durchsage")).await);
    }

    #[test]
    fn error_pages_are_no_sound() {
        assert!(!is_mp3(b"<html>".repeat(100).as_slice()) && !is_mp3(b"ID3"));
        assert!(is_mp3(&[&b"ID3"[..], &[0u8; 300]].concat()) && is_mp3(&[&[0xff, 0xf3][..], &[0u8; 300]].concat()));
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
}
