//! Wie laut war der Ausgang bei den letzten Starts, bevor die Box etwas daran gestellt hat, danach und beim ersten Ton?
//!
//! Nach dem Einschalten war es manchmal laut, obwohl die richtige Zahl da stand (27.12.2026), und das Protokoll überlebt
//! den Neustart nicht. Darum hebt die Box das Wenige selbst auf und schreibt es beim nächsten Start ins Protokoll
//! (Eltern-App → Protokolle, Suche „Ausgang“). Es wird nur gelesen, bleibt auf der Box, steht nicht in der Diagnose und
//! enthält keine Namen oder Adressen von Geräten.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::process::Command;

/// So viele Starts bleiben (rund 8 KB)
const STARTS: usize = 20;
/// Länger wartet der Start nie auf das Lesen
const LESEN_MAX: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Start {
    /// Uhrzeit (kurz nach dem Einschalten kann die Uhr noch falsch gehen)
    zeit: String,
    /// So viele Sekunden nach dem Hochfahren war der Ausgang da (viele: nur das Programm startete neu)
    nach_s: u64,
    art: String,
    /// Vor dem ersten Stellen
    vorgefunden: String,
    danach: String,
    erster_ton: String,
    /// Wie dieser Lauf endete (leer: Strom weg oder abgestürzt)
    ende: String,
}

struct Heute {
    datei: PathBuf,
    alte: Vec<Start>,
    seit: Instant,
    start: Option<Start>,
}

static HEUTE: Mutex<Option<Heute>> = Mutex::new(None);

/// Als Erstes beim Start: die letzten Starts ins Protokoll schreiben
pub fn beginnen(ordner: &Path) {
    let datei = ordner.join("starts.json");
    let mut alte: Vec<Start> = std::fs::read(&datei).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    alte.drain(..alte.len().saturating_sub(STARTS - 1));
    for s in &alte {
        log::info!("Ausgang bei früherem Start: {}", zeile(s));
    }
    *HEUTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Heute { datei, alte, seit: Instant::now(), start: None });
}

fn zeile(s: &Start) -> String {
    let oder = |t: &str, leer: &str| if t.is_empty() { leer.to_string() } else { t.to_string() };
    format!(
        "{}, {} s nach dem Hochfahren, {}; vorgefunden: {}; nach dem Stellen: {}; erster Ton: {}; Ende: {}",
        s.zeit,
        s.nach_s,
        s.art,
        s.vorgefunden,
        oder(&s.danach, "–"),
        oder(&s.erster_ton, "keiner"),
        oder(&s.ende, "ohne Ausschalten")
    )
}

/// Ändert den Eintrag dieses Starts und schreibt ihn. Ohne Eintrag (am PC, kein Ausgang) geschieht nichts
fn merken(aendern: impl FnOnce(&mut Start)) {
    let (datei, liste) = {
        let mut g = HEUTE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(h) = g.as_mut() else { return };
        let Some(s) = h.start.as_mut() else { return };
        aendern(s);
        (h.datei.clone(), h.alte.iter().chain(&h.start).cloned().collect::<Vec<_>>())
    };
    if let Err(e) = crate::state::write_atomic(&datei, &serde_json::to_vec(&liste).unwrap_or_default()) {
        log::warn!("Starts merken: {e}");
    }
}

/// Der Ausgang ist zum ersten Mal da und noch nichts gestellt
pub async fn vorgefunden(a: &crate::system::Ausgang) {
    let stand = lesen(a.id).await;
    let art = if a.bluetooth { "Bluetooth" } else if a.name.contains("hdmi") { "HDMI" } else { "Lautsprecher" };
    let hochgefahren = tokio::fs::read_to_string("/proc/uptime").await.unwrap_or_default();
    let nach_s = hochgefahren.split('.').next().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    let seit = {
        let mut g = HEUTE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(h) = g.as_mut().filter(|h| h.start.is_none()) else { return };
        h.start = Some(Start { zeit: jetzt(), nach_s, art: art.into(), vorgefunden: stand.clone(), ..Start::default() });
        h.seit.elapsed().as_millis()
    };
    // (geschrieben wird erst mit `danach`)
    log::info!("Ausgang vorgefunden ({art}), {nach_s} s nach dem Hochfahren, {seit} ms nach dem Programmstart, noch nichts gestellt: {stand}");
}

/// Der Anlauf ist vorbei
pub async fn danach(id: Option<u32>, bestaetigt: bool, soll: u8) {
    let stand = match id {
        Some(id) => lesen(id).await,
        None => "kein Ausgang".into(),
    };
    let text = format!("{} {soll} %: {stand}", if bestaetigt { "bestätigt" } else { "NICHT bestätigt" });
    log::info!("Ausgang nach dem Stellen: {text}");
    merken(|s| {
        // (die Uhr ist inzwischen eher gestellt)
        s.zeit = jetzt();
        s.danach = text;
    });
}

/// Beim allerersten Ton nach dem Start. Auch der Regler von Soloist: So ist zu trennen, ob der Ausgang zu laut war,
/// Spotify oder etwas dahinter
pub fn ton(was: &'static str) {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    static SCHON: AtomicBool = AtomicBool::new(false);
    if SCHON.swap(true, SeqCst) {
        return;
    }
    tokio::spawn(async move {
        let stand = match crate::system::ausgang(false).await {
            Some(a) => lesen(a.id).await,
            None => "nicht zu lesen".into(),
        };
        let prozent = |v: u8| if v > 100 { "unbekannt".to_string() } else { format!("{v} %") };
        let regler = prozent(crate::soloist::REGLER.load(SeqCst));
        let text = format!("{was}, gestellt {}, {stand}, Regler von Soloist {regler}", prozent(crate::system::gestellt()));
        log::info!("Ausgang beim ersten Ton: {text}");
        merken(|s| s.erster_ton = text);
    });
}

pub fn ende(neustart: bool) {
    merken(|s| s.ende = if neustart { "Neustart" } else { "ausgeschaltet" }.into());
}

fn jetzt() -> String {
    chrono::Local::now().format("%d.%m. %H:%M:%S").to_string()
}

/// Lautstärke am Knoten, am Gerät (Route) und am Mischer der Tonkarte
async fn lesen(id: u32) -> String {
    tokio::time::timeout(LESEN_MAX, async {
        let (knoten, geraet, karte) = match dump(id).await.as_ref().and_then(|v| knoten(v, id)) {
            Some(k) => {
                let route = match k.geraet {
                    Some(g) => dump(g).await.and_then(|v| route(&v, g, k.profil)),
                    None => None,
                };
                (k.laut, route, k.karte)
            }
            None => return "nicht zu lesen".to_string(),
        };
        let mischer = match karte {
            Some(k) => ausgabe("amixer", &["-c", &k.to_string(), "scontents"]).await.map(|t| mischer(&t)).unwrap_or_default(),
            None => String::new(),
        };
        let oder = |t: Option<String>| t.unwrap_or_else(|| "–".into());
        format!("Knoten {}, Gerät {}, Mischer {}", knoten, oder(geraet), if mischer.is_empty() { "–" } else { &mischer })
    })
    .await
    .unwrap_or_else(|_| "nicht rechtzeitig zu lesen".into())
}

async fn ausgabe(programm: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(programm).args(args).stdin(std::process::Stdio::null()).kill_on_drop(true).output().await.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

async fn dump(id: u32) -> Option<Value> {
    serde_json::from_str(&ausgabe("pw-dump", &[&id.to_string()]).await?).ok()
}

struct Knoten {
    laut: String,
    geraet: Option<u32>,
    profil: Option<u64>,
    karte: Option<u64>,
}

/// (Zahlen stehen je nach Eigenschaft als Zahl oder als Text da)
fn zahl(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn objekt(dump: &Value, id: u32) -> Option<&Value> {
    dump.as_array()?.iter().find(|o| o["id"].as_u64() == Some(u64::from(id)))
}

fn knoten(dump: &Value, id: u32) -> Option<Knoten> {
    let info = &objekt(dump, id)?["info"];
    let p = &info["props"];
    Some(Knoten {
        laut: info["params"]["Props"].as_array()?.iter().find_map(laut)?,
        geraet: zahl(&p["device.id"]).and_then(|g| u32::try_from(g).ok()),
        profil: zahl(&p["card.profile.device"]),
        karte: ["alsa.card", "api.alsa.card", "api.alsa.pcm.card"].iter().find_map(|n| zahl(&p[*n])),
    })
}

/// Die Einstellung, die das Gerät für diesen Ausgang führt
fn route(dump: &Value, id: u32, profil: Option<u64>) -> Option<String> {
    let routen = objekt(dump, id)?["info"]["params"]["Route"].as_array()?;
    routen.iter().filter(|r| r["direction"] == "Output").find(|r| profil.is_none() || r["device"].as_u64() == profil).and_then(|r| laut(&r["props"]))
}

/// „20 % (Software 100 %)“: die Zahl wie bei wpctl, und was davon PipeWire selbst rechnet (der Rest ist Sache der Karte)
fn laut(props: &Value) -> Option<String> {
    let hoechste = |name: &str| props[name].as_array()?.iter().filter_map(Value::as_f64).reduce(f64::max).map(|v| (v.max(0.0).cbrt() * 100.0).round());
    let mut text = format!("{} %", hoechste("channelVolumes")?);
    if let Some(s) = hoechste("softVolumes") {
        text += &format!(" (Software {s} %)");
    }
    if props["mute"] == true {
        text += " stumm";
    }
    Some(text)
}

/// Die Regler für die Wiedergabe aus `amixer scontents`: „PCM 100 %, Digital 81 %“ (höchstens sechs)
fn mischer(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut name = "";
    for l in text.lines() {
        if let Some(n) = l.strip_prefix("Simple mixer control '") {
            name = n.split('\'').next().unwrap_or_default();
        } else if !name.is_empty()
            && l.contains("Playback")
            && let Some(p) = l.split_once('[').and_then(|(_, r)| r.split_once("%]")).map(|(p, _)| p)
        {
            out.push(format!("{name} {p} %{}", if l.contains("[off]") { " aus" } else { "" }));
            name = "";
        }
    }
    out.truncate(6);
    out.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn was_die_box_beim_start_vorfindet() {
        let k = serde_json::json!([{"id": 55, "info": {
            "props": {"device.id": 42, "card.profile.device": 3, "alsa.card": "1", "node.name": "alsa_output.geheim"},
            "params": {"Props": [{"channelVolumes": [0.008, 0.008], "softVolumes": [1.0, 1.0], "mute": false}, {"params": []}]}}}]);
        let k = knoten(&k, 55).unwrap();
        assert_eq!((k.laut.as_str(), k.geraet, k.profil, k.karte), ("20 % (Software 100 %)", Some(42), Some(3), Some(1)));
        let g = serde_json::json!([{"id": 42, "info": {"params": {"Route": [
            {"direction": "Input", "device": 3, "props": {"channelVolumes": [1.0]}},
            {"direction": "Output", "device": 1, "props": {"channelVolumes": [1.0]}},
            {"direction": "Output", "device": 3, "props": {"channelVolumes": [0.064], "mute": true}}]}}}]);
        assert_eq!(route(&g, 42, Some(3)).as_deref(), Some("40 % stumm"));
        assert_eq!(route(&g, 41, Some(3)), None);
        let m = "Simple mixer control 'Digital',0\n  Capabilities: pvolume pswitch\n  Playback channels: Front Left - Front Right\n  Limits: Playback 0 - 207\n  \
            Front Left: Playback 207 [100%] [0.00dB] [on]\n  Front Right: Playback 100 [48%] [on]\nSimple mixer control 'Mic',0\n  Mono: Capture 3 [20%] [on]\n\
            Simple mixer control 'PCM',0\n  Mono: Playback 1 [5%] [-40.00dB] [off]\n";
        assert_eq!(mischer(m), "Digital 100 %, PCM 5 % aus");
    }

    /// Höchstens zwanzig Starts, ohne Ausgang wird nichts geschrieben, und eine kaputte Datei stört nicht
    #[test]
    fn letzte_starts_bleiben_klein() {
        let dir = std::env::temp_dir().join(format!("zepobox-starts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let datei = dir.join("starts.json");
        std::fs::write(&datei, "kaputt").unwrap();
        for i in 0..25 {
            beginnen(&dir);
            ende(true);
            HEUTE.lock().unwrap().as_mut().unwrap().start = Some(Start { nach_s: i, ..Start::default() });
            ende(i % 2 == 0);
        }
        let liste: Vec<Start> = serde_json::from_slice(&std::fs::read(&datei).unwrap()).unwrap();
        assert_eq!((liste.len(), liste[0].nach_s, liste[19].nach_s), (STARTS, 5, 24));
        assert_eq!((liste[18].ende.as_str(), liste[19].ende.as_str()), ("ausgeschaltet", "Neustart"));
        assert!(zeile(&Start::default()).contains("Ende: ohne Ausschalten"));
        *HEUTE.lock().unwrap() = None;
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
