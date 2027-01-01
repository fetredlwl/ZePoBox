//! Der Einrichtungsassistent am Display (siehe `setup.rs`): Willkommen → WLAN → Name → Update → Handy → Fertig.
//!
//! Solange die Box nicht eingerichtet ist, schaltet sie sich nicht von selbst aus und das Display bleibt an.
//! Nach einem Neustart (Update, neuer Name) geht es beim gespeicherten Schritt weiter.

use std::time::{Duration, Instant};

use super::{App, Internal};
use crate::player::SpotifyState;
use crate::setup::{self, Setup, Step};
use crate::ui::{Screen, SetupData, UiMsg};

/// Der Einmal-Link gilt 60 s: kurz vorher einen neuen zeigen
/// (der Einmal-Link gilt 3 Minuten: lang genug, um Adresse und Code abzutippen)
const QR_EVERY: Duration = Duration::from_secs(170);
/// So lange darf ein Update dauern, bevor der Assistent „ging nicht“ zeigt
const UPDATE_MAX: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateState {
    #[default]
    Checking,
    Current,
    Running,
    Failed,
}

#[derive(Default)]
pub struct Wizard {
    pub setup: Setup,
    pub update: UpdateState,
    update_since: Option<Instant>,
    /// Der gezeigte Einmal-Link und wann er kam
    qr: Option<(crate::ui::LoginLink, Instant)>,
    /// Ein Handy hat sich mit dem QR-Code angemeldet
    pub phone: bool,
    /// Der Name hat sich geändert: wird erst nach einem Neustart überall übernommen
    renamed: bool,
    /// Der Update-Dienst läuft (Display: „Update läuft“)
    pub updating: bool,
}

impl Wizard {
    pub fn new(setup: Setup) -> Wizard {
        Wizard { setup, ..Wizard::default() }
    }

    /// Für die Eltern-App: leer, wenn eingerichtet
    pub fn step_name(&self) -> String {
        if self.setup.done {
            return String::new();
        }
        serde_json::to_value(self.setup.step).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
    }
}

impl App {
    pub(super) fn setup_active(&self) -> bool {
        !self.wizard.setup.done
    }

    /// Beim Start: eine neue Box beginnt (oder macht weiter) mit dem Assistenten
    pub(super) fn wizard_start(&mut self) {
        if !self.setup_active() {
            return;
        }
        log::info!("Neue Box: Einrichtung, Schritt {:?}", self.wizard.setup.step);
        {
            let _schreibt = crate::diagnose::startseite::Schreibt::neu(&self.config, crate::diagnose::ereignis::Ausloeser::Zuruecksetzen);
            setup::drop_examples(&self.config.media_file());
        }
        if let Ok(media) = crate::media::MediaList::load(&self.config.media_file()) {
            self.media = media;
            self.build_home();
            self.push_categories();
            self.push_home(true);
        }
        let step = self.wizard.setup.step;
        self.enter(step);
    }

    fn enter(&mut self, step: Step) {
        self.wizard.setup.step = step;
        if step == Step::Done {
            // Eingerichtet; die Seite „Fertig“ zeigt nur noch, wo es weitergeht
            self.wizard.setup.done = true;
            self.auth.close_magic_link();
            log::info!("Einrichtung fertig");
        }
        self.wizard.setup.save(&self.config);
        match step {
            Step::Wifi => self.refresh_net(),
            Step::Name => self.ui.send(UiMsg::SetupName(self.config.device_name.clone())),
            Step::Update => self.check_update(),
            Step::Phone => {
                self.wizard.qr = None;
                self.refresh_qr();
            }
            Step::Welcome | Step::Done => {}
        }
        self.push_setup();
        self.go(Screen::Setup);
        self.publish();
    }

    pub(super) fn push_setup(&self) {
        let w = &self.wizard;
        let (spotify_ok, spotify_text) = match &self.spotify_state {
            SpotifyState::Ready => (true, "verbunden".to_string()),
            SpotifyState::Off => (true, "ausgeschaltet".to_string()),
            SpotifyState::NoKey => (false, "noch nicht eingerichtet".to_string()),
            SpotifyState::NotPaired => (false, format!("in der Spotify-App „{}“ wählen", self.config.device_name)),
            SpotifyState::Starting => (false, "startet …".to_string()),
            SpotifyState::OhneInternet => (false, "wartet auf das Internet".to_string()),
            SpotifyState::Broken(_) => (false, "geht gerade nicht".to_string()),
        };
        let update_text = match w.update {
            UpdateState::Checking => "Suche nach einer neuen Version …".to_string(),
            UpdateState::Current => "Die Box ist auf dem neuesten Stand.".to_string(),
            UpdateState::Running => "Neue Version wird geladen.\nDie Box startet danach von selbst neu (5–15 Minuten).".to_string(),
            UpdateState::Failed => "Gerade keine neue Version zu bekommen.\nDas geht später auch in der Eltern-App.".to_string(),
        };
        let link = match &w.qr {
            Some((link, _)) if w.setup.step == Step::Phone && !w.phone => link.clone(),
            _ => crate::ui::LoginLink::default(),
        };
        self.ui.send(UiMsg::Setup(SetupData {
            step: w.setup.step.index(),
            wifi: if self.settings.net.ip.is_empty() { String::new() } else { self.settings.net.ssid.clone() },
            update: w.update as i32,
            update_text,
            url: link.url,
            address: link.address,
            code: link.code,
            phone: w.phone,
            spotify_ok,
            spotify_text,
            items: self.media.items.len(),
        }));
    }

    /// Neuer Einmal-Link für den QR-Code (ohne WLAN: keiner)
    fn refresh_qr(&mut self) {
        self.wizard.qr = self.login_link().map(|link| (link, Instant::now()));
    }

    // ---------- Knöpfe ----------

    pub(super) async fn setup_next(&mut self) {
        let step = self.wizard.setup.step;
        match step {
            Step::Welcome => self.enter(Step::Wifi),
            Step::Wifi if self.settings.net.ip.is_empty() => self.setup_wifi(),
            Step::Wifi => self.enter(Step::Name),
            // (der Name kommt mit `setup_name`)
            Step::Name => {}
            Step::Update if self.wizard.update == UpdateState::Running => {}
            Step::Update => {
                if self.wizard.renamed && !self.config.simulate {
                    // Den neuen Namen übernehmen alle Teile (Spotify, Home Assistant, Eltern-App) beim Start
                    self.wizard.setup.step = Step::Phone;
                    self.wizard.setup.save(&self.config);
                    self.restart_for_name().await;
                } else {
                    self.enter(Step::Phone);
                }
            }
            Step::Phone => self.enter(Step::Done),
            Step::Done => self.setup_finish(),
        }
    }

    /// Pfeil oben links: einen Schritt zurück, z. B. um den Namen oder das WLAN zu ändern. Nicht während ein
    /// Update lädt, und nicht auf „Fertig“ (dann ist die Box schon eingerichtet).
    pub(super) fn setup_prev(&mut self) {
        let prev = match self.wizard.setup.step {
            Step::Wifi => Step::Welcome,
            Step::Name => Step::Wifi,
            Step::Update if self.wizard.update == UpdateState::Running => return,
            Step::Update => Step::Name,
            Step::Phone => Step::Update,
            Step::Welcome | Step::Done => return,
        };
        if !self.setup_active() {
            return;
        }
        self.enter(prev);
    }

    pub(super) fn setup_wifi(&mut self) {
        self.settings_tile(0);
    }

    pub(super) fn setup_name(&mut self, name: String) {
        let Some(name) = setup::clean_name(&name) else {
            self.popup("Der Name braucht 1 bis 30 Zeichen.");
            return;
        };
        match self.set_box_name(name) {
            Ok(changed) => self.wizard.renamed |= changed,
            Err(()) => return,
        }
        self.enter(Step::Update);
    }

    /// Name der Box speichern (`name.txt`); Ok(true): hat sich geändert
    fn set_box_name(&mut self, name: String) -> Result<bool, ()> {
        if name == self.config.device_name {
            return Ok(false);
        }
        if let Err(e) = crate::state::write_atomic(&self.config.name_file(), name.as_bytes()) {
            log::warn!("name.txt: {e}");
            self.popup("Der Name ließ sich nicht speichern.");
            return Err(());
        }
        log::info!("Neuer Name der Box");
        self.config.device_name = name;
        self.ui.send(UiMsg::BoxName(self.config.device_name.clone()));
        // (der Name steht auch im Startbild)
        self.pictures.name = self.config.device_name.clone();
        self.prepare_picture(Duration::ZERO);
        Ok(true)
    }

    /// Neuer Name von der Eltern-App: gilt nach einem Neustart überall (Spotify, Home Assistant)
    pub(super) async fn rename(&mut self, name: String) {
        let Some(name) = setup::clean_name(&name) else { return };
        if self.set_box_name(name) == Ok(true) {
            self.publish();
            if !self.config.simulate {
                self.restart_for_name().await;
            }
        }
    }

    /// Das Update läuft als eigener Dienst: am Display „Update läuft“, bis die Box neu startet oder der Dienst aufgibt
    pub(super) fn update_started(&mut self) {
        if self.wizard.updating {
            return;
        }
        self.wizard.updating = true;
        self.ui.send(UiMsg::Popup(None));
        self.ui.send(UiMsg::Updating(true));
        self.set_display(true);
        // (steht auch im Bildspeicher: Während das neue Programm startet, bleibt es am Display)
        let (pictures, ui) = (self.pictures.clone(), self.ui.clone());
        tokio::task::spawn_blocking(move || ui.send(UiMsg::Picture(pictures.zeigen(crate::bilder::Anlass::Update))));
        let (tx, simulated) = (self.internal.clone(), self.config.simulate);
        tokio::spawn(async move {
            let failed = watch_update(simulated).await;
            let _ = tx.send(Internal::UpdateEnded(failed));
        });
    }

    /// Der Update-Dienst ist fertig und die Box läuft noch: es gab nichts Neues, oder es ging schief
    pub(super) fn update_ended(&mut self, failed: bool) {
        if !self.wizard.updating {
            return;
        }
        self.wizard.updating = false;
        self.ui.send(UiMsg::Updating(false));
        self.ui.send(UiMsg::Picture(None));
        if self.setup_active() && self.wizard.setup.step == Step::Update && self.wizard.update == UpdateState::Running {
            self.wizard.update = if failed { UpdateState::Failed } else { UpdateState::Current };
            self.push_setup();
        } else if failed {
            self.popup("Das Update hat nicht geklappt.\nDie Box läuft mit der bisherigen Version weiter.");
        }
    }

    pub(super) fn setup_qr(&mut self) {
        if self.wizard.setup.step == Step::Phone {
            self.wizard.phone = false;
            self.refresh_qr();
            self.push_setup();
        }
    }

    /// „Los geht's“ auf der Seite „Fertig“: ab jetzt die normale Startseite
    fn setup_finish(&mut self) {
        self.last_touch = Instant::now();
        self.last_playing = Instant::now();
        self.go(Screen::Home);
        self.publish();
    }

    /// Zurück-Knopf der WLAN-Seite während der Einrichtung
    pub(super) fn setup_back(&mut self) -> bool {
        if self.setup_active() && matches!(self.screen, Screen::Wifi | Screen::Settings) {
            self.push_setup();
            self.go(Screen::Setup);
            return true;
        }
        false
    }

    // ---------- Ereignisse ----------

    /// Der QR-Code wurde benutzt
    pub(super) fn setup_link_used(&mut self) {
        if self.setup_active() && self.wizard.setup.step == Step::Phone {
            self.wizard.phone = true;
            self.wizard.qr = None;
            self.push_setup();
        }
    }

    /// Die Eltern haben auf dem Handy „Einrichtung abschließen“ getippt
    pub(super) fn setup_done_remote(&mut self) {
        if self.setup_active() {
            self.enter(Step::Done);
        }
    }

    /// WLAN verbunden: weiter im Assistenten
    pub(super) fn setup_wifi_connected(&mut self) {
        if self.setup_active() && self.wizard.setup.step == Step::Wifi {
            self.push_setup();
            self.go(Screen::Setup);
        }
    }

    pub(super) fn setup_update_result(&mut self, newer: Option<Option<crate::kanal::Version>>) {
        if self.wizard.setup.step != Step::Update || self.wizard.update != UpdateState::Checking {
            return;
        }
        match newer {
            Some(Some(version)) => self.start_update(version.wahl()),
            Some(None) => self.wizard.update = UpdateState::Current,
            None => self.wizard.update = UpdateState::Failed,
        }
        self.push_setup();
    }

    /// Jede Sekunde während der Einrichtung
    pub(super) fn setup_tick(&mut self) {
        if !self.setup_active() || self.screen != Screen::Setup {
            return;
        }
        match self.wizard.setup.step {
            Step::Phone if !self.wizard.phone => {
                if self.wizard.qr.as_ref().is_none_or(|(_, at)| at.elapsed() >= QR_EVERY) {
                    self.refresh_qr();
                }
                self.push_setup();
            }
            Step::Phone | Step::Wifi => self.push_setup(),
            Step::Update if self.wizard.update == UpdateState::Running && self.wizard.update_since.is_some_and(|t| t.elapsed() >= UPDATE_MAX) => {
                log::warn!("Update während der Einrichtung: kein Neustart nach {} min", UPDATE_MAX.as_secs() / 60);
                self.wizard.update = UpdateState::Failed;
                self.wizard.setup.step = Step::Update;
                self.wizard.setup.save(&self.config);
                self.push_setup();
            }
            _ => {}
        }
    }

    // ---------- Update ----------

    fn check_update(&mut self) {
        self.wizard.update = UpdateState::Checking;
        let (http, tx, simulate) = (self.http.clone(), self.internal.clone(), self.config.simulate);
        tokio::spawn(async move {
            let newer = if simulate {
                tokio::time::sleep(Duration::from_secs(2)).await;
                Some(None)
            } else {
                // (im Kanal dieser Box; noch nichts veröffentlicht: nichts zu holen; GitHub nicht erreichbar: None)
                crate::kanal::neuer(&http).await
            };
            let _ = tx.send(Internal::Update(newer));
        });
    }

    fn start_update(&mut self, wahl: crate::kanal::Wahl) {
        // Nach dem Neustart geht es mit dem Handy weiter
        self.wizard.setup.step = Step::Phone;
        self.wizard.setup.save(&self.config);
        self.wizard.update = UpdateState::Running;
        self.wizard.update_since = Some(Instant::now());
        log::info!("Einrichtung: neue Version wird geladen");
        let wunsch = self.config.update_wish_file();
        tokio::spawn(async move {
            if let Err(e) = crate::kanal::starten(&wunsch, &wahl).await {
                log::warn!("Update starten: {e:#}");
            }
        });
        // (der Schritt bleibt am Display „Update“, bis die Box neu startet)
        self.wizard.setup.step = Step::Update;
        self.update_started();
    }

    /// Neuer Name: die Box startet einmal neu (systemd startet den Dienst sofort wieder)
    async fn restart_for_name(&mut self) {
        self.restart_app("Die Box übernimmt den neuen Namen …").await;
    }

    /// Nur das Programm neu starten (Eltern-App › Neu starten & Ausschalten)
    pub(super) async fn restart_app(&mut self, text: &str) {
        if self.config.simulate {
            log::warn!("Programm würde jetzt neu starten (Ersatz)");
            return;
        }
        self.show_picture(crate::bilder::Anlass::Neustart).await;
        self.ui.send(UiMsg::Goodbye(true, true));
        self.ui.send(UiMsg::Busy(text.into()));
        self.save_progress(true);
        tokio::time::sleep(Duration::from_secs(1)).await;
        self.schreiber.warten(crate::schreiber::FRIST);
        log::info!("Programm startet neu");
        crate::diagnose::beenden(crate::diagnose::ereignis::Grund::Neustart);
        std::process::exit(0);
    }
}

/// Wartet, bis der Update-Dienst fertig ist (true: mit Fehler). Klappt das Update, startet `install.sh` die Box
/// vorher neu, und diese Funktion kommt nie zurück.
/// Läuft update.sh gerade (Paket einspielen oder die neue Version prüfen)? Auch nach dem Neustart des Programms, wenn
/// `wizard.updating` schon nicht mehr gilt
pub(super) async fn update_dienst_laeuft(config: &crate::config::Config) -> bool {
    // (Ersatz: Die Datei steht für den laufenden Dienst, damit die Tests den Fall nachstellen können)
    if config.simulate {
        return config.runtime_dir.join("sim-update-dienst-laeuft").exists();
    }
    let frage = tokio::process::Command::new("systemctl").args(["is-active", "zepobox-update.service"]).kill_on_drop(true).output();
    static SCHWEIGEN: std::sync::Mutex<Schweigen> = std::sync::Mutex::new(Schweigen { seit: None, zuletzt: None });
    let antwort = tokio::time::timeout(Duration::from_secs(3), frage).await;
    let mut schweigen = SCHWEIGEN.lock().unwrap_or_else(|e| e.into_inner());
    match antwort {
        Ok(o) => {
            *schweigen = Schweigen::default();
            o.is_ok_and(|o| matches!(String::from_utf8_lossy(&o.stdout).trim(), "active" | "activating" | "reloading"))
        }
        Err(_) => schweigen.ohne_antwort(Instant::now()),
    }
}

/// So lange gilt ein Update als „läuft“, wenn systemd nicht antwortet: Sonst ginge die Box nie mehr aus
const SCHWEIGEN_MAX: Duration = Duration::from_secs(120);
/// Liegt die letzte unbeantwortete Frage länger zurück, beginnt die Frist neu (die Box fragt sonst alle 5 bis 10 s)
const SCHWEIGEN_NEU: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Schweigen {
    seit: Option<Instant>,
    zuletzt: Option<Instant>,
}

impl Schweigen {
    /// Wieder keine Antwort. true: Lieber noch nicht ausschalten
    fn ohne_antwort(&mut self, jetzt: Instant) -> bool {
        if self.zuletzt.is_none_or(|z| jetzt.saturating_duration_since(z) > SCHWEIGEN_NEU) {
            self.seit = Some(jetzt);
        }
        self.zuletzt = Some(jetzt);
        let laeuft = self.seit.is_some_and(|s| jetzt.saturating_duration_since(s) < SCHWEIGEN_MAX);
        if !laeuft {
            log::warn!("systemd antwortet seit 2 Minuten nicht: Das Ausschalten wartet nicht länger");
        }
        laeuft
    }
}

async fn watch_update(simulated: bool) -> bool {
    if simulated {
        tokio::time::sleep(Duration::from_secs(6)).await;
        return false;
    }
    let start = Instant::now();
    let mut seen = false;
    while start.elapsed() < UPDATE_MAX {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let state = match tokio::process::Command::new("systemctl").args(["is-active", "zepobox-update.service"]).output().await {
            Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_string(),
            Err(_) => continue,
        };
        match state.as_str() {
            "active" | "activating" | "reloading" => seen = true,
            "failed" => return true,
            // (nie gesehen: gar nicht erst gestartet oder schon vorbei, weil nichts Neues da war)
            _ if seen || start.elapsed() >= Duration::from_secs(30) => return false,
            _ => {}
        }
    }
    true
}

#[cfg(test)]
mod schweigen_tests {
    use super::*;

    #[test]
    fn schweigt_systemd_wird_nach_zwei_minuten_ausgeschaltet() {
        let (mut s, t) = (Schweigen::default(), Instant::now());
        let nach = |sek| t + Duration::from_secs(sek);
        assert!((0..120).step_by(13).all(|sek| s.ohne_antwort(nach(sek))));
        assert!(!s.ohne_antwort(nach(130)) && !s.ohne_antwort(nach(143)), "dauerhaft stumm");
        // Stunden später ein neues Ausschalten: wieder von vorn
        assert!(s.ohne_antwort(nach(9000)));
    }
}
