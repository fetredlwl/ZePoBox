//! Der Finger: tippt, hält und wischt auf dem echten Fenster der Box. Was dabei an Befehlen herauskommt, geht durch
//! `zwischen`: Dort hält der Test fest, was angekommen ist, sperrt Gefährliches (Ausschalten, WLAN vergessen …) und
//! merkt, ob gerade ein Mensch tippt.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, Weak};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::AppWindow;
use crate::ui::Command;

/// So lange nach einer eigenen Berührung gehört ein Befehl zum Test (lange Drücke und Wischen eingerechnet)
const NACHLAUF_MS: u64 = 2_500;
const GEMERKT: usize = 64;

/// ms seit dem ersten Aufruf (0: noch nie)
fn jetzt() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

static EIGEN_BIS: AtomicU64 = AtomicU64::new(0);
static MENSCH_UM: AtomicU64 = AtomicU64::new(0);
/// Wann ein Mensch zuletzt selbst etwas zum Hören gewählt hat
static WAHL_UM: AtomicU64 = AtomicU64::new(0);
static BEFEHLE: Mutex<VecDeque<Command>> = Mutex::new(VecDeque::new());

/// Was der Test nie auslösen darf: Es würde die Box aus dem Netz nehmen, ausschalten oder Verbindungen ändern
pub fn gesperrt(c: &Command) -> bool {
    matches!(
        c,
        Command::Power(_)
            | Command::PowerButton
            | Command::WifiRow(_)
            | Command::WifiForget(_)
            | Command::WifiChange(_)
            | Command::WifiSubmit { .. }
            | Command::WifiWps
            | Command::BtPower(_)
            | Command::BtPair(_)
            | Command::BtRemove(_)
            | Command::BtChoose(_)
            | Command::OutputPick(_)
            | Command::HaDecide(_)
            | Command::HaCancel
            | Command::SetupNext
            | Command::SetupWifi
            | Command::SetupName(_)
            | Command::SetupQr
    )
}

/// Befehle, die die Oberfläche auch ohne Berührung schickt
fn von_selbst(c: &Command) -> bool {
    matches!(c, Command::SearchNearEnd(_) | Command::ListNearEnd(_) | Command::ParentsClose | Command::WifiScan | Command::BtScan | Command::Say(_))
}

/// Für Tests: Ein Mensch tippt
#[cfg(test)]
pub fn mensch_tippt() {
    MENSCH_UM.store(jetzt(), Ordering::Relaxed);
}

/// Befehle, mit denen jemand etwas zum Hören wählt
fn waehlt(c: &Command) -> bool {
    matches!(c, Command::OpenHome(_) | Command::OpenList(_) | Command::OpenResume(_) | Command::Track(_) | Command::Next | Command::Prev)
}

/// Zwischen Oberfläche und Kern
pub fn zwischen(kern: UnboundedSender<Command>) -> UnboundedSender<Command> {
    let (tx, mut rx) = unbounded_channel::<Command>();
    std::thread::Builder::new()
        .name("poweruser".into())
        .spawn(move || {
            while let Some(c) = rx.blocking_recv() {
                let eigen = jetzt() <= EIGEN_BIS.load(Ordering::Relaxed);
                if !eigen && !von_selbst(&c) {
                    MENSCH_UM.store(jetzt(), Ordering::Relaxed);
                    if waehlt(&c) {
                        WAHL_UM.store(jetzt(), Ordering::Relaxed);
                    }
                }
                if eigen {
                    let mut b = BEFEHLE.lock().unwrap_or_else(|e| e.into_inner());
                    if b.len() >= GEMERKT {
                        b.pop_front();
                    }
                    b.push_back(c.clone());
                    if gesperrt(&c) {
                        continue;
                    }
                }
                if kern.send(c).is_err() {
                    return;
                }
            }
        })
        .expect("Faden");
    tx
}

/// Was das Display gerade zeigt (Nummern, keine Texte)
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Lage {
    pub seite: i32,
    pub breite: f32,
    pub hoehe: f32,
    pub reiter: usize,
    pub kacheln: usize,
    pub liste: usize,
    pub weiterhoeren: usize,
    pub treffer: usize,
    pub spielt: bool,
    pub suche_an: bool,
    pub suchtext: usize,
    pub tasten: bool,
    pub eltern_code: bool,
    pub aus: bool,
    /// Ein Hinweis steht da (er schluckt jeden Tipp, bis jemand „OK“ drückt)
    pub hinweis: bool,
    /// Player: welcher Titel (ab 0), wie viele, Titelliste offen
    pub titel: i32,
    pub titel_anzahl: usize,
    pub titelliste: bool,
    /// Wie der Player: 0 spielt, 1 Pause, 2 „Verbinde …“
    pub zustand: i32,
    /// „Zufall“ ist an
    pub zufall: bool,
    /// So weit ist sie nach oben gezogen (Pixel)
    pub titel_gezogen: f32,
}

#[derive(Clone)]
pub struct Finger {
    fenster: Weak<AppWindow>,
}

impl Finger {
    pub fn new(fenster: Weak<AppWindow>) -> Finger {
        jetzt();
        Finger { fenster }
    }

    /// Im Faden der Oberfläche etwas tun. None: Sie antwortet seit fünf Sekunden nicht
    async fn im_fenster<R: Send + 'static>(&self, f: impl FnOnce(&AppWindow) -> R + Send + 'static) -> Option<R> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.fenster
            .upgrade_in_event_loop(move |w| {
                let _ = tx.send(f(&w));
            })
            .ok()?;
        tokio::time::timeout(Duration::from_secs(5), rx).await.ok()?.ok()
    }

    pub async fn lage(&self) -> Option<Lage> {
        self.im_fenster(|w| {
            let g = w.window().size().to_logical(w.window().scale_factor());
            Lage {
                seite: w.get_screen(),
                breite: g.width,
                hoehe: g.height,
                reiter: w.get_categories().row_count(),
                kacheln: w.get_home_items().row_count(),
                liste: w.get_list_items().row_count(),
                weiterhoeren: w.get_resume_items().row_count(),
                treffer: w.get_search_items().row_count(),
                spielt: w.get_now_active(),
                suche_an: w.get_search_on(),
                suchtext: w.get_search_text().chars().count(),
                tasten: w.get_search_keys(),
                eltern_code: w.get_parents_visible(),
                aus: w.get_display_off(),
                hinweis: w.get_popup_visible(),
                titel: w.get_track_index(),
                titel_anzahl: w.get_tracks().row_count(),
                titelliste: w.get_track_list_open(),
                zustand: w.get_now_state(),
                zufall: w.get_now_shuffle() == 2,
                titel_gezogen: -w.get_track_list_y(),
            }
        })
        .await
    }

    /// Die Titelliste, wie sie dasteht. Nur zum Vergleichen in der Box: nie melden, nie ins Protokoll
    pub async fn titelnamen(&self) -> Vec<String> {
        self.im_fenster(|w| w.get_tracks().iter().map(|t| t.name.to_string()).collect()).await.unwrap_or_default()
    }

    /// Was der Player als Lied nennt, auch der kleine oben auf der Startseite. Nur zum Vergleichen in der Box, wie `titelnamen`
    pub async fn spielt_titel(&self) -> String {
        self.im_fenster(|w| w.get_now_track().to_string()).await.unwrap_or_default()
    }

    /// Die Namen unter den Covern der Suche. Nur zum Vergleichen in der Box, wie `titelnamen`
    pub async fn treffernamen(&self) -> Vec<String> {
        self.im_fenster(|w| w.get_search_items().iter().map(|t| t.name.to_string()).collect()).await.unwrap_or_default()
    }

    async fn ereignis(&self, e: WindowEvent) -> bool {
        self.im_fenster(move |w| w.window().dispatch_event_with_result(e).is_ok()).await.unwrap_or(false)
    }

    fn eigen(ms: u64) {
        EIGEN_BIS.fetch_max(jetzt() + ms + NACHLAUF_MS, Ordering::Relaxed);
    }

    /// Drücken, so lange halten, loslassen
    pub async fn halte(&self, x: f32, y: f32, ms: u64) -> bool {
        Self::eigen(ms);
        let position = LogicalPosition::new(x, y);
        let ok = self.ereignis(WindowEvent::PointerPressed { position, button: PointerEventButton::Left }).await;
        tokio::time::sleep(Duration::from_millis(ms)).await;
        let ok = self.ereignis(WindowEvent::PointerReleased { position, button: PointerEventButton::Left }).await && ok;
        self.ereignis(WindowEvent::PointerExited).await && ok
    }

    /// Einen stehen gebliebenen Hinweis schließen, wie mit „OK“ (für die Grundstellung vor jedem Test)
    pub async fn hinweis_schliessen(&self) {
        Self::eigen(200);
        self.im_fenster(|w| {
            if w.get_popup_visible() {
                w.invoke_popup_ok();
            }
        })
        .await;
    }

    pub async fn tippe(&self, x: f32, y: f32) -> bool {
        self.halte(x, y, 90).await
    }

    pub async fn wische(&self, von: (f32, f32), nach: (f32, f32)) -> bool {
        Self::eigen(400);
        let button = PointerEventButton::Left;
        let punkt = |t: f32| LogicalPosition::new(von.0 + (nach.0 - von.0) * t, von.1 + (nach.1 - von.1) * t);
        self.ereignis(WindowEvent::PointerPressed { position: punkt(0.0), button }).await;
        for n in 1..=8 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            self.ereignis(WindowEvent::PointerMoved { position: punkt(n as f32 / 8.0) }).await;
        }
        let ok = self.ereignis(WindowEvent::PointerReleased { position: punkt(1.0), button }).await;
        self.ereignis(WindowEvent::PointerExited).await && ok
    }

    /// Gemerkte Befehle vergessen, danach zählt nur, was neu kommt
    pub fn vergessen(&self) {
        BEFEHLE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Kam innerhalb von zwei Sekunden so ein Befehl an?
    pub async fn kam(&self, wie: impl Fn(&Command) -> bool) -> bool {
        for _ in 0..20 {
            if BEFEHLE.lock().unwrap_or_else(|e| e.into_inner()).iter().any(&wie) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        false
    }

    /// Uhr für `mensch_seit`
    pub fn uhr(&self) -> u64 {
        jetzt()
    }

    /// Hat seit dieser Uhrzeit (`uhr`) ein Mensch die Box bedient?
    pub fn mensch_seit(&self, uhr: u64) -> bool {
        MENSCH_UM.load(Ordering::Relaxed) > uhr
    }

    /// Hat ein Mensch seit dieser Uhrzeit (`uhr`) selbst etwas zum Hören gewählt?
    pub fn waehlt_seit(&self, uhr: u64) -> bool {
        WAHL_UM.load(Ordering::Relaxed) > uhr
    }

    /// Hat in dieser Zeit ein Mensch die Box bedient?
    pub fn mensch_vor(&self, dauer: Duration) -> bool {
        let um = MENSCH_UM.load(Ordering::Relaxed);
        um != 0 && jetzt().saturating_sub(um) < dauer.as_millis() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gefaehrliches_ist_gesperrt() {
        for c in [Command::Power(false), Command::WifiForget("x".into()), Command::BtRemove("x".into()), Command::WifiRow(1), Command::SetupName("x".into()), Command::HaDecide(true)] {
            assert!(gesperrt(&c), "{c:?}");
        }
        for c in [Command::OpenHome(0), Command::TogglePlay, Command::Back, Command::Settings, Command::WifiScan] {
            assert!(!gesperrt(&c), "{c:?}");
        }
    }
}
