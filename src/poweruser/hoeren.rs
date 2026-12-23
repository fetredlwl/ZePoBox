//! Kommt wirklich Ton? „Spielt“ heißt für die Box auch dann „spielt“, wenn nur Stille herauskommt (Spotify auf
//! Lautstärke 0, ein Ausgang, der nicht aufwacht). Hier wird am Ausgang gemessen:
//!   1. Wohin geht der Ton, und ist er dort stumm geschaltet?
//!   2. Bewegt sich das Tongerät (`hw_ptr`)? Das wird nur gelesen und weckt nichts auf.
//!   3. Wie laut ist es am Ausgang? `pw-record` liefert ihn direkt an dieses Programm; behalten wird nur der Pegel als
//!      Zahl, eine Aufnahme entsteht nicht.
//!
//! Grenze: Das ist der **digitale** Ausgang. Bleibt der Verstärker oder der Lautsprecher stumm, merkt es nur ein Mensch.

use std::path::Path;
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;

use crate::diagnose::ereignis::TonErgebnis;

/// Leiser als das gilt als still (dBFS, Spitze). Leise Stellen liegen darüber, digitale Stille weit darunter
const STILL_DB: i8 = -60;
const RATE: usize = 16_000;
/// So viele Werte am Stück ergeben einen Pegel (64 ms)
const BLOCK: usize = 1_024;
/// So viele laute Blöcke braucht es (ein Knacken beim Umschalten ist noch kein Ton)
const LAUTE_BLOECKE: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Klang {
    pub ergebnis: TonErgebnis,
    /// Lautester gemessener Pegel (dBFS)
    pub pegel_db: Option<i8>,
    /// Seit wann es zu hören war
    pub ab: Option<Instant>,
}

impl Klang {
    fn nur(ergebnis: TonErgebnis) -> Klang {
        Klang { ergebnis, pegel_db: None, ab: None }
    }
}

/// Hören, bis Ton kommt, höchstens so lange. `sofort`: zuerst den Pegel (zum Messen der Zeit bis zum Ton)
pub async fn hoeren(simulate: bool, hoechstens: Duration, sofort: bool) -> Klang {
    if simulate {
        return ersatz(hoechstens).await;
    }
    if sofort {
        let k = pegel(hoechstens).await;
        // (eine Aufnahme gelingt auch an einem Ausgang, der den Ton gar nicht weitergibt)
        return match weg().await {
            Some(schlecht) => Klang { ergebnis: schlecht, ..k },
            None => k,
        };
    }
    // Zuerst nur lesen: Das Mithören selbst könnte einen eingeschlafenen Ausgang wecken und den Fehler verdecken
    if let Some(schlecht) = weg().await {
        return Klang::nur(schlecht);
    }
    pegel(hoechstens).await
}

/// Der Ersatz-Abspieler am PC sagt selbst, ob er zu hören wäre
async fn ersatz(hoechstens: Duration) -> Klang {
    let ende = Instant::now() + hoechstens;
    loop {
        if crate::sim::hoerbar() {
            return Klang { ergebnis: TonErgebnis::Hoerbar, pegel_db: Some(-12), ab: Some(Instant::now()) };
        }
        if Instant::now() >= ende {
            return Klang { ergebnis: TonErgebnis::Still, pegel_db: Some(-100), ab: None };
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Was auf dem Weg zum Lautsprecher nicht stimmt (None: nichts gefunden)
async fn weg() -> Option<TonErgebnis> {
    let ausgang = wpctl(&["inspect", "@DEFAULT_AUDIO_SINK@"]).await.unwrap_or_default();
    if ist_ersatz_ausgang(&ausgang) {
        return Some(TonErgebnis::AusgangErsatz);
    }
    if wpctl(&["get-volume", "@DEFAULT_AUDIO_SINK@"]).await.is_some_and(|t| ist_stumm(&t)) {
        return Some(TonErgebnis::AusgangStumm);
    }
    // (bei Bluetooth steht das eingebaute Tongerät zu Recht still: dann entscheidet der Pegel)
    if ausgang.contains("\"bluez") {
        return None;
    }
    let asound = Path::new("/proc/asound");
    let mut vorher = geraete(asound)?;
    for _ in 0..6 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let jetzt = geraete(asound)?;
        if rueckt_vor(&vorher, &jetzt) {
            return None;
        }
        vorher = jetzt;
    }
    Some(TonErgebnis::GeraetSteht)
}

async fn wpctl(args: &[&str]) -> Option<String> {
    let lauf = tokio::process::Command::new("wpctl").args(args).stderr(std::process::Stdio::null()).kill_on_drop(true).output();
    let out = tokio::time::timeout(Duration::from_secs(3), lauf).await.ok()?.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Ohne echtes Tongerät legt PipeWire einen Ausgang an, der alles verschluckt
fn ist_ersatz_ausgang(inspect: &str) -> bool {
    inspect.lines().any(|l| l.contains("node.name") && l.contains("\"auto_null\""))
}

fn ist_stumm(volume: &str) -> bool {
    volume.contains("[MUTED]") || volume.split_whitespace().nth(1).and_then(|v| v.parse::<f32>().ok()).is_some_and(|v| v <= 0.0)
}

/// Laufende Wiedergabe-Kanäle und wie weit sie gespielt haben. None: Es gibt keinen Wiedergabe-Kanal
fn geraete(asound: &Path) -> Option<Vec<(String, u64)>> {
    let ordner = |p: &Path, passt: &dyn Fn(&str) -> bool| -> Vec<std::path::PathBuf> {
        std::fs::read_dir(p).into_iter().flatten().flatten().filter(|e| e.file_name().to_str().is_some_and(passt)).map(|e| e.path()).collect()
    };
    let mut gesehen = false;
    let mut out = Vec::new();
    for karte in ordner(asound, &|n| n.starts_with("card")) {
        for pcm in ordner(&karte, &|n| n.starts_with("pcm") && n.ends_with('p')) {
            for sub in ordner(&pcm, &|n| n.starts_with("sub")) {
                let Ok(status) = std::fs::read_to_string(sub.join("status")) else { continue };
                gesehen = true;
                if let Some(stelle) = hw_ptr(&status) {
                    out.push((sub.to_string_lossy().into_owned(), stelle));
                }
            }
        }
    }
    gesehen.then_some(out)
}

fn hw_ptr(status: &str) -> Option<u64> {
    let wert = |name: &str| status.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.trim() == name).map(|(_, w)| w.trim().to_string()));
    if wert("state")? != "RUNNING" {
        return None;
    }
    wert("hw_ptr")?.parse().ok()
}

fn rueckt_vor(vorher: &[(String, u64)], jetzt: &[(String, u64)]) -> bool {
    jetzt.iter().any(|(n, s)| vorher.iter().any(|(m, t)| n == m && s != t))
}

/// Am Ausgang mithören, bis es laut genug ist
async fn pegel(hoechstens: Duration) -> Klang {
    let rate = RATE.to_string();
    let kind = tokio::process::Command::new("pw-record")
        .args(["--format", "s16", "--channels", "1", "--rate", &rate, "-P", "{ stream.capture.sink = true }", "-"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn();
    let Some((mut kind, mut aus)) = kind.ok().and_then(|mut k| k.stdout.take().map(|a| (k, a))) else { return Klang::nur(TonErgebnis::NichtGemessen) };
    let ende = tokio::time::Instant::now() + hoechstens;
    let mut zaehler = Pegel::default();
    let mut puffer = [0u8; 4096];
    let k = loop {
        match tokio::time::timeout_at(ende, aus.read(&mut puffer)).await {
            // (das Werkzeug fehlt oder kennt etwas nicht: Das ist kein Urteil über den Ton)
            Ok(Ok(0) | Err(_)) if zaehler.bloecke == 0 => break Klang::nur(TonErgebnis::NichtGemessen),
            Ok(Ok(0) | Err(_)) | Err(_) => break Klang { ergebnis: TonErgebnis::Still, pegel_db: Some(zaehler.spitze_db()), ab: None },
            Ok(Ok(n)) => {
                if zaehler.dazu(&puffer[..n]) {
                    break Klang { ergebnis: TonErgebnis::Hoerbar, pegel_db: Some(zaehler.spitze_db()), ab: Some(Instant::now()) };
                }
            }
        }
    };
    let _ = kind.kill().await;
    k
}

/// Rechnet den Pegel aus, ohne etwas aufzuheben
#[derive(Default)]
struct Pegel {
    halb: Option<u8>,
    werte: usize,
    block_spitze: u16,
    spitze: u16,
    laut: usize,
    bloecke: usize,
}

impl Pegel {
    /// Neue Werte (s16, kleinstes Byte zuerst). Ist jetzt sicher Ton da?
    fn dazu(&mut self, bytes: &[u8]) -> bool {
        for b in bytes {
            let Some(erst) = self.halb.take() else {
                self.halb = Some(*b);
                continue;
            };
            self.block_spitze = self.block_spitze.max(i16::from_le_bytes([erst, *b]).unsigned_abs());
            self.werte += 1;
            if self.werte == BLOCK {
                self.spitze = self.spitze.max(self.block_spitze);
                self.laut += usize::from(db(self.block_spitze) > STILL_DB);
                self.bloecke += 1;
                (self.werte, self.block_spitze) = (0, 0);
            }
        }
        self.laut >= LAUTE_BLOECKE
    }

    fn spitze_db(&self) -> i8 {
        db(self.spitze)
    }
}

/// Pegel in dBFS, -100: nichts
fn db(spitze: u16) -> i8 {
    if spitze == 0 { -100 } else { (20.0 * (f32::from(spitze) / 32_768.0).log10()).round() as i8 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(werte: impl Iterator<Item = i16>) -> Vec<u8> {
        werte.flat_map(i16::to_le_bytes).collect()
    }

    #[test]
    fn stille_leises_und_knacken() {
        // digitale Stille, auch mit Rauschen im letzten Bit
        let mut p = Pegel::default();
        assert!(!p.dazu(&bytes((0..RATE * 3).map(|n| (n % 2) as i16))));
        assert!(p.spitze_db() < STILL_DB);
        // leise Musik (-46 dB), in Stücken mit ungerader Länge
        let mut p = Pegel::default();
        let leise = bytes((0..RATE).map(|n| if n % 40 < 20 { 160 } else { -160 }));
        assert!(leise.chunks(333).any(|c| p.dazu(c)));
        assert_eq!(p.spitze_db(), -46);
        // ein Knacken in der Stille ist kein Ton
        let mut p = Pegel::default();
        assert!(!p.dazu(&bytes((0..RATE * 3).map(|n| if n == 5_000 { i16::MIN } else { 0 }))));
        assert_eq!(p.spitze_db(), 0);
    }

    #[test]
    fn ausgang_und_tongeraet() {
        assert!(ist_ersatz_ausgang("id 33, type PipeWire:Interface:Node\n  * node.name = \"auto_null\"\n"));
        assert!(!ist_ersatz_ausgang("  * node.name = \"alsa_output.platform-soc_sound.stereo-fallback\"\n"));
        assert!(ist_stumm("Volume: 0.12 [MUTED]\n") && ist_stumm("Volume: 0.00\n") && !ist_stumm("Volume: 0.12\n"));
        assert_eq!(hw_ptr("state: RUNNING\nowner_pid   : 700\nhw_ptr      : 48000\nappl_ptr    : 49000\n"), Some(48_000));
        assert_eq!(hw_ptr("closed\n"), None);
        assert_eq!(hw_ptr("state: PREPARED\nhw_ptr      : 0\n"), None);

        let dir = std::env::temp_dir().join(format!("zepobox-asound-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(geraete(&dir).is_none(), "keine Tonkarte");
        let sub = dir.join("card1/pcm0p/sub0");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("status"), "closed\n").unwrap();
        assert_eq!(geraete(&dir), Some(vec![]), "Karte da, spielt nicht");
        std::fs::write(sub.join("status"), "state: RUNNING\nhw_ptr      : 100\n").unwrap();
        let a = geraete(&dir).unwrap();
        assert!(!rueckt_vor(&a, &a), "RUNNING, aber es steht");
        std::fs::write(sub.join("status"), "state: RUNNING\nhw_ptr      : 24100\n").unwrap();
        assert!(rueckt_vor(&a, &geraete(&dir).unwrap()));
        let _ = std::fs::remove_dir_all(dir);
    }
}
