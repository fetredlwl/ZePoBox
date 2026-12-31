//! Die Einstellungen am Display (lange auf das WLAN-Zeichen drücken), wie im MuPiBox-Fork: Netzwerk, Bluetooth,
//! Neustart / Ausschalten, Eltern-WebApp. Dazu „Hören mit“ im Player (Lautsprecher ↔ Kopfhörer).
//!
//! Alles, was dauert (Netze suchen, verbinden, koppeln), läuft nebenher; das Ergebnis kommt als `SettingsMsg`.

use std::time::{Duration, Instant};

use super::{App, Internal};
use crate::bt::{BtStatus, Device};
use crate::diagnose::{self, ereignis::{AbsageGrund, AbsageWo}};
use crate::net::{self, Network, Status};
use crate::ui::{BtData, NetData, Screen, UiMsg, WifiData};

#[derive(Debug)]
pub enum SettingsMsg {
    Net(Status),
    Networks(Result<Vec<Network>, String>),
    Connected { ssid: String, secured: bool, result: Result<(), String> },
    /// „WLAN vergessen“ ist fertig (Err: es ging nicht)
    Forgot(Result<(), String>),
    /// Bluetooth an/aus oder Entfernen ging nicht: neuer Stand und was das Display sagt
    BtFehler(BtStatus, &'static str),
    Bt(BtStatus),
    /// Ein Versuch, von selbst zu verbinden, ist zu Ende. Hat er geklappt? (None: jemand sucht, koppelt, schaltet oder verbindet gerade selbst)
    BtAuto(BtStatus, Option<bool>),
    Found(Result<Vec<Device>, String>),
    /// Ok(false): gekoppelt, aber nicht verbunden
    Paired { result: Result<bool, String> },
    Output(Result<bool, String>),
    /// WPS: der Router hat geantwortet (jetzt wird verbunden) bzw. es ging nicht
    WpsGot(String),
    WpsFailed(crate::wps::WpsError),
}

/// Das offene WLAN-Formular
#[derive(Debug, Clone)]
pub struct WifiForm {
    pub ssid: Option<String>,
    pub secured: bool,
    pub saved: Option<String>,
}

#[derive(Default)]
pub struct SettingsState {
    pub net: Status,
    /// Schon einmal nachgesehen (vorher heißt „keine Adresse“ nichts)
    pub net_known: bool,
    pub networks: Vec<Network>,
    pub loading: bool,
    /// Warum die Suche nichts gebracht hat (für das Display)
    pub scan_hint: String,
    pub form: Option<WifiForm>,
    pub bt: BtStatus,
    pub found: Vec<Device>,
    pub scanning: bool,
    pub pairing: Option<String>,
    /// „Hören mit“ wechselt gerade
    pub switching: bool,
    /// … zu diesem Kopfhörer (leer: zum Lautsprecher der Box)
    pub switching_mac: String,
    /// Dieser Kopfhörer hat sich beim letzten Versuch nicht gemeldet (leer: keiner)
    pub missing_mac: String,
    pub last_net_check: Option<Instant>,
    pub last_bt_check: Option<Instant>,
    /// Bluetooth von selbst verbinden: letzter Versuch, und ob einer läuft
    pub last_bt_auto: Option<Instant>,
    pub bt_auto_runs: bool,
    /// So oft hintereinander war es vergeblich: Danach richtet sich der Abstand
    pub bt_vergeblich: u32,
    /// WPS läuft: seit wann, und wie man es abbricht
    pub wps: Option<(Instant, tokio::sync::oneshot::Sender<()>)>,
}

/// Signal in Prozent → Striche (0…4)
pub fn bars(signal: Option<u8>) -> i32 {
    match signal {
        None => -1,
        Some(s) if s >= 75 => 4,
        Some(s) if s >= 50 => 3,
        Some(s) if s >= 25 => 2,
        Some(s) if s > 0 => 1,
        Some(_) => 0,
    }
}

impl App {
    fn spawn_settings<F>(&self, f: F)
    where
        F: std::future::Future<Output = SettingsMsg> + Send + 'static,
    {
        let tx = self.internal.clone();
        tokio::spawn(async move {
            let _ = tx.send(Internal::Settings(f.await));
        });
    }

    pub(super) fn refresh_net(&mut self) {
        self.settings.last_net_check = Some(Instant::now());
        let net = self.net.clone();
        self.spawn_settings(async move { SettingsMsg::Net(net.status().await) });
    }

    pub(super) fn refresh_bt(&mut self) {
        self.settings.last_bt_check = Some(Instant::now());
        let bt = self.bt.clone();
        self.spawn_settings(async move { SettingsMsg::Bt(bt.status().await) });
    }

    fn load_networks(&mut self, rescan: bool) {
        self.settings.loading = true;
        self.ui.send(UiMsg::WifiLoading(true));
        let net = self.net.clone();
        self.spawn_settings(async move { SettingsMsg::Networks(net.networks(rescan).await.map_err(|e| format!("{e:#}"))) });
    }

    /// Lange auf das WLAN-Zeichen gedrückt
    pub(super) fn open_settings(&mut self) {
        self.refresh_net();
        self.refresh_bt();
        self.push_settings_title();
        self.go(Screen::Settings);
    }

    fn push_settings_title(&self) {
        let n = &self.settings.net;
        // (die Überschrift heißt immer „Einstellungen“; Name und Adresse stehen klein unten)
        let title = if n.ip.is_empty() { String::new() } else { format!("{} · {}", n.host, n.ip) };
        self.ui.send(UiMsg::SettingsTitle(title));
    }

    /// Adresse der Eltern-App (ohne Anmeldung)
    pub(super) fn parents_base(&self) -> Option<String> {
        let ip = &self.settings.net.ip;
        if ip.is_empty() {
            return None;
        }
        Some(self.https.base(ip))
    }

    /// Neuer Einmal-Link für das Handy (ohne WLAN: keiner)
    pub(super) fn login_link(&self) -> Option<crate::ui::LoginLink> {
        let base = self.parents_base()?;
        let token = self.auth.magic_link();
        let code = self.auth.magic_code();
        Some(crate::ui::LoginLink {
            url: format!("{base}/#login={token}"),
            address: base.trim_start_matches("http://").trim_start_matches("https://").to_string(),
            code: format!("{} {}", &code[..3], &code[3..]),
        })
    }

    pub(super) fn settings_tile(&mut self, tile: usize) {
        match tile {
            0 => {
                self.push_wifi();
                self.go(Screen::Wifi);
                self.refresh_net();
                self.load_networks(true);
            }
            1 => {
                self.push_bt();
                self.go(Screen::Bluetooth);
                self.refresh_bt();
            }
            3 => match self.login_link() {
                Some(link) => self.ui.send(UiMsg::Parents(Some(link))),
                None => self.popup("Die Box ist nicht mit dem WLAN verbunden.\nErst unter „WLAN“ ein Netz wählen."),
            },
            _ => {}
        }
    }

    pub(super) fn close_parents(&mut self) {
        self.auth.close_magic_link();
        self.ui.send(UiMsg::Parents(None));
    }

    // ---------- WLAN ----------

    fn push_wifi(&self) {
        let s = &self.settings;
        let rows = s
            .networks
            .iter()
            .map(|n| NetData {
                ssid: n.ssid.clone(),
                bars: bars(n.signal),
                secured: n.secured,
                current: n.current,
                saved: n.saved.is_some(),
                detail: match n.signal {
                    Some(sig) => format!("Signal {sig} %"),
                    None => "Nicht in Reichweite".into(),
                },
            })
            .collect();
        let detail = match s.net.signal.or_else(|| s.networks.iter().find(|n| n.current).and_then(|n| n.signal)) {
            _ if s.net.stumm => "Der Router antwortet nicht. Die Box versucht es weiter.".into(),
            _ if !s.net.ssid.is_empty() && s.net.ip.is_empty() => "verbunden, aber ohne Adresse vom Router".into(),
            Some(sig) if !s.net.ssid.is_empty() => format!("verbunden · Signal {sig} %"),
            _ if !s.net.ssid.is_empty() => "verbunden".into(),
            _ => "Die Box ist mit keinem WLAN verbunden.".into(),
        };
        self.ui.send(UiMsg::Wifi(WifiData {
            name: s.net.ssid.clone(),
            detail,
            ip: s.net.ip.clone(),
            gateway: s.net.gateway.clone(),
            rows,
            hint: s.scan_hint.clone(),
        }));
    }

    pub(super) fn wifi_scan(&mut self) {
        if !self.settings.loading {
            self.load_networks(true);
        }
    }

    pub(super) fn wifi_row(&mut self, i: usize) {
        let Some(n) = self.settings.networks.get(i).cloned() else { return };
        // (hängt das WLAN, verbindet ein Tipp darauf neu)
        if n.current && self.settings.net.geht() {
            return;
        }
        if n.saved.is_some() || !n.secured {
            // gespeichert oder offen: gleich verbinden
            self.wifi_connect(n.ssid.clone(), String::new(), false, n.saved.clone());
            return;
        }
        self.open_form(format!("Verbinden: {}", n.ssid), WifiForm { ssid: Some(n.ssid), secured: n.secured, saved: None });
    }

    pub(super) fn wifi_add(&mut self) {
        self.open_form("WLAN hinzufügen".into(), WifiForm { ssid: None, secured: true, saved: None });
    }

    pub(super) fn wifi_change(&mut self, i: usize) {
        let Some(n) = self.settings.networks.get(i).cloned() else { return };
        let Some(saved) = n.saved.clone() else { return };
        self.open_form(format!("Passwort ändern: {}", n.ssid), WifiForm { ssid: Some(n.ssid), secured: true, saved: Some(saved) });
    }

    fn open_form(&mut self, title: String, form: WifiForm) {
        self.ui.send(UiMsg::WifiForm {
            title,
            ssid: form.ssid.clone().unwrap_or_default(),
            ask_ssid: form.ssid.is_none(),
            secured: form.secured,
        });
        self.settings.form = Some(form);
        self.go(Screen::WifiForm);
    }

    pub(super) fn wifi_submit(&mut self, ssid: String, password: String) {
        let Some(form) = self.settings.form.clone() else { return };
        let ssid = form.ssid.clone().unwrap_or(ssid);
        if !net::valid_ssid(&ssid) {
            self.popup("Dieser WLAN-Name geht nicht.");
            return;
        }
        if let Some(warum) = net::password_problem(&password, form.secured) {
            self.popup(warum);
            return;
        }
        // Ein neues offenes Netz aus „hinzufügen“: ohne Passwort verbinden
        let secured = form.secured && !(form.ssid.is_none() && password.is_empty());
        self.wifi_connect(ssid, password, secured, form.saved);
    }

    /// Verbinden; `secured` = false: ohne (neues) Passwort (offenes Netz oder gespeichertes)
    fn wifi_connect(&mut self, ssid: String, password: String, secured: bool, saved: Option<String>) {
        self.ui.send(UiMsg::Busy(format!("Verbinde mit „{ssid}“ …")));
        let net = self.net.clone();
        self.spawn_settings(async move {
            let result = net.connect(&ssid, &password, secured, saved.as_deref()).await;
            SettingsMsg::Connected { ssid, secured, result: result.map_err(|e| format!("{e:#}")) }
        });
    }

    /// WPS-Taste am Router: die Box wartet 2 Minuten, holt WLAN-Name und Passwort und verbindet sich
    pub(super) fn wifi_wps(&mut self) {
        if self.settings.wps.is_some() {
            return;
        }
        let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
        self.settings.wps = Some((Instant::now(), cancel_tx));
        self.ui.send(UiMsg::Wps(crate::wps::WAIT.as_secs() as u32));
        let (net, tx, simulated) = (self.net.clone(), self.internal.clone(), self.config.simulate);
        tokio::spawn(async move {
            let _in_arbeit = net.in_arbeit();
            // (alle Empfänger, der beste zuerst; der erste, den wpa_supplicant kennt, wartet auf den Router)
            let ifaces: Vec<String> = if simulated {
                vec!["wlan0".to_string()]
            } else {
                net.radio_on().await;
                net::Net::wifi_devices().await.into_iter().filter(net::Device::usable).map(|d| d.name).collect()
            };
            let msg = |m| Internal::Settings(m);
            let wps = crate::wps::push_button(&ifaces, simulated, cancel_rx).await;
            {
                use crate::diagnose::ereignis::{Ereignis, WpsErgebnis as W};
                use crate::wps::WpsError as E;
                let ergebnis = match &wps {
                    Ok(_) => W::Ok,
                    Err(E::Timeout) => W::Zeit,
                    Err(E::Cancelled) => W::Abgebrochen,
                    Err(E::Overlap) => W::MehrereRouter,
                    Err(E::NoDevice) => W::KeinEmpfaenger,
                    Err(E::Failed(_)) => W::Fehler,
                };
                crate::diagnose::ereignis(Ereignis::Wps { ergebnis });
            }
            match wps {
                Ok(c) => {
                    let _ = tx.send(msg(SettingsMsg::WpsGot(c.ssid.clone())));
                    let secured = !c.key.is_empty();
                    let result = net.connect(&c.ssid, &c.key, secured, None).await;
                    let _ = tx.send(msg(SettingsMsg::Connected { ssid: c.ssid, secured, result: result.map_err(|e| format!("{e:#}")) }));
                }
                Err(e) => {
                    let _ = tx.send(msg(SettingsMsg::WpsFailed(e)));
                }
            }
        });
    }

    pub(super) fn wps_cancel(&mut self) {
        if let Some((_, cancel)) = self.settings.wps.take() {
            let _ = cancel.send(());
        }
        self.ui.send(UiMsg::Wps(0));
    }

    /// „Vergessen“ aus der Nachfrage: das Netz mit diesem Namen (nicht gefunden: nichts tun)
    pub(super) fn wifi_forget(&mut self, ssid: &str) {
        let Some(name) = self.settings.networks.iter().find(|n| n.ssid == ssid).and_then(|n| n.saved.clone()) else { return };
        let net = self.net.clone();
        self.spawn_settings(async move { SettingsMsg::Forgot(net.forget(&name).await.map_err(|e| format!("{e:#}"))) });
    }

    // ---------- Bluetooth ----------

    fn push_bt(&self) {
        let s = &self.settings;
        let paired = s.bt.paired.iter().map(|d| BtData { name: d.name.clone(), mac: d.mac.clone(), connected: d.connected, busy: s.switching && s.switching_mac == d.mac, ..BtData::default() }).collect();
        let found = s
            .found
            .iter()
            .map(|d| BtData { name: d.name.clone(), mac: d.mac.clone(), connected: false, busy: s.pairing.as_deref() == Some(d.mac.as_str()), ..BtData::default() })
            .collect();
        self.ui.send(UiMsg::Bt { powered: s.bt.powered, paired, found, scanning: s.scanning });
    }

    /// „Hören mit“: das Feld erscheint, sobald ein Kopfhörer gekoppelt ist
    pub(super) fn push_output(&self) {
        let s = &self.settings;
        let choosable = self.config.display.output_picker && s.bt.powered && !s.bt.paired.is_empty();
        let playing = s.bt.paired.iter().find(|d| d.connected);
        let state = if s.switching {
            2
        } else if playing.is_some() {
            1
        } else if !s.missing_mac.is_empty() {
            3
        } else {
            0
        };
        // (dürfen die Kinder nicht wechseln, zeigt das Feld nur noch, dass über Kopfhörer gespielt wird)
        let battery = playing.and_then(|d| d.battery).filter(|_| state == 1);
        // Fenster „Hören mit“ wie im Fork: eine Kachel für die Box (ohne Adresse), dann eine je Gerät
        let devices = if choosable {
            let busy = |mac: &str| s.switching && s.switching_mac == mac;
            let own = BtData { name: "Box".into(), connected: playing.is_none(), busy: busy(""), ..BtData::default() };
            let paired = s.bt.paired.iter().map(|d| BtData {
                name: d.name.clone(),
                mac: d.mac.clone(),
                connected: d.connected,
                busy: busy(&d.mac),
                battery: d.battery.filter(|_| d.connected),
                missing: s.missing_mac == d.mac,
            });
            std::iter::once(own).chain(paired).collect()
        } else {
            Vec::new()
        };
        self.ui.send(UiMsg::Output { field: choosable || playing.is_some(), state, choosable, battery, devices });
    }

    pub(super) fn bt_power(&mut self, on: bool) {
        let bt = self.bt.clone();
        self.spawn_settings(async move {
            if let Err(e) = bt.set_power(on).await {
                log::warn!("Bluetooth {}: {e:#}", if on { "an" } else { "aus" });
                let text = if on { "Bluetooth lässt sich gerade nicht einschalten." } else { "Bluetooth lässt sich gerade nicht ausschalten." };
                return SettingsMsg::BtFehler(bt.status().await, text);
            }
            SettingsMsg::Bt(bt.status().await)
        });
    }

    pub(super) fn bt_scan(&mut self) {
        if self.settings.scanning {
            return;
        }
        self.settings.scanning = true;
        self.push_bt();
        let bt = self.bt.clone();
        self.spawn_settings(async move { SettingsMsg::Found(bt.scan().await.map_err(|e| format!("{e:#}"))) });
    }

    pub(super) fn bt_pair(&mut self, i: usize) {
        let Some(d) = self.settings.found.get(i).cloned() else { return };
        if self.settings.pairing.is_some() {
            return;
        }
        self.settings.pairing = Some(d.mac.clone());
        self.push_bt();
        let bt = self.bt.clone();
        self.spawn_settings(async move { SettingsMsg::Paired { result: bt.pair(&d.mac).await.map_err(|e| format!("{e:#}")) } });
    }

    /// „Entfernen“ aus der Nachfrage: das Gerät mit dieser Adresse (nicht mehr gekoppelt: nichts tun)
    pub(super) fn bt_remove(&mut self, mac: &str) {
        let Some(d) = self.settings.bt.paired.iter().find(|d| d.mac == mac).cloned() else { return };
        let bt = self.bt.clone();
        self.spawn_settings(async move {
            if let Err(e) = bt.remove(&d.mac).await {
                log::warn!("Bluetooth entfernen: {e:#}");
                return SettingsMsg::BtFehler(bt.status().await, "Das Gerät ließ sich nicht entfernen.");
            }
            SettingsMsg::Bt(bt.status().await)
        });
    }

    /// Über diesen Kopfhörer hören (ein anderer verbundener trennt sich vorher); ist er schon verbunden oder
    /// `mac` leer: über den Lautsprecher der Box. `kind`: aus „Hören mit“ im Player (nur, wenn die Kinder wechseln dürfen).
    pub(super) fn bt_choose(&mut self, mac: &str, kind: bool) {
        let s = &self.settings;
        if s.switching || !s.bt.powered || (kind && !self.config.display.output_picker) {
            return;
        }
        let target = s.bt.paired.iter().find(|d| d.mac == mac).cloned();
        if !mac.is_empty() && target.is_none() {
            return;
        }
        let connected = s.bt.paired.iter().find(|d| d.connected).cloned();
        // (im Player heißt ein Tipp auf das schon gewählte Gerät: dabei bleiben)
        if kind && connected.as_ref().map(|d| d.mac.as_str()).unwrap_or("") == mac {
            return;
        }
        let bt = self.bt.clone();
        self.settings.switching = true;
        self.settings.switching_mac = mac.to_string();
        self.settings.missing_mac.clear();
        self.push_output();
        self.push_bt();
        self.spawn_settings(async move {
            let result = async {
                if let Some(d) = &connected {
                    bt.disconnect(&d.mac).await?;
                    if target.as_ref().is_some_and(|t| t.mac == d.mac) {
                        return Ok(false);
                    }
                }
                match &target {
                    Some(t) => bt.connect(&t.mac).await.map(|_| true),
                    None => Ok(false),
                }
            }
            .await;
            SettingsMsg::Output(result.map_err(|e: anyhow::Error| format!("{e:#}")))
        });
    }

    /// Das Fenster „Hören mit“ geht auf: frischer Zustand, und eine alte Meldung „nicht gefunden“ ist weg
    pub(super) fn output_open(&mut self) {
        if self.settings.switching {
            return;
        }
        self.bt_bald();
        self.settings.missing_mac.clear();
        self.push_output();
        let bt = self.bt.clone();
        self.spawn_settings(async move { SettingsMsg::Bt(bt.status().await) });
    }

    // ---------- Ergebnisse ----------

    pub(super) async fn on_settings(&mut self, msg: SettingsMsg) {
        if let SettingsMsg::BtFehler(_, text) = &msg {
            self.popup(text);
        }
        if let SettingsMsg::BtAuto(_, geklappt) = &msg {
            self.settings.bt_auto_runs = false;
            self.settings.bt_vergeblich = if *geklappt == Some(false) { self.settings.bt_vergeblich.saturating_add(1) } else { 0 };
        }
        match msg {
            SettingsMsg::Net(status) => {
                let on = status.geht();
                // Die Liste ist oft älter: Der Haken steht immer nur am Netz, mit dem die Box jetzt verbunden ist
                for n in &mut self.settings.networks {
                    n.current = !status.ssid.is_empty() && n.ssid == status.ssid;
                }
                self.settings.net = status;
                self.settings.net_known = true;
                self.ui.send(UiMsg::WifiOn(on));
                self.push_settings_title();
                self.push_wifi();
                self.publish();
            }
            SettingsMsg::Networks(result) => {
                self.settings.loading = false;
                self.ui.send(UiMsg::WifiLoading(false));
                match result {
                    Ok(list) => {
                        self.settings.scan_hint.clear();
                        self.settings.networks = list;
                    }
                    Err(e) => {
                        log::warn!("WLAN-Liste: {e}");
                        self.settings.scan_hint = [net::NO_DEVICE, net::BLOCKED]
                            .into_iter()
                            .find(|own| e.contains(own))
                            .unwrap_or("Die Suche hat nicht geklappt. „Suchen“ tippen.")
                            .to_string();
                    }
                }
                self.push_wifi();
            }
            SettingsMsg::Connected { ssid, secured, result } => {
                self.ui.send(UiMsg::Busy(String::new()));
                match result {
                    Ok(()) => {
                        log::info!("WLAN verbunden");
                        self.settings.form = None;
                        if self.screen == Screen::WifiForm {
                            self.go(Screen::Wifi);
                        }
                        self.refresh_net();
                        self.load_networks(false);
                        self.setup_wifi_connected();
                    }
                    Err(e) => {
                        log::warn!("WLAN verbinden: {e}");
                        self.popup(&net::connect_error_text(&e, &ssid, secured));
                        self.refresh_net();
                        self.load_networks(false);
                    }
                }
            }
            SettingsMsg::WpsGot(ssid) => {
                self.settings.wps = None;
                self.ui.send(UiMsg::Wps(0));
                self.ui.send(UiMsg::Busy(format!("Verbinde mit „{ssid}“ …")));
            }
            SettingsMsg::WpsFailed(e) => {
                self.settings.wps = None;
                self.ui.send(UiMsg::Wps(0));
                if let Some(text) = e.text() {
                    self.popup(text);
                }
            }
            SettingsMsg::Forgot(result) => {
                if let Err(e) = result {
                    log::warn!("WLAN vergessen: {e}");
                    self.popup("Das WLAN ließ sich nicht löschen.");
                }
                self.refresh_net();
                self.load_networks(false);
            }
            SettingsMsg::Bt(status) | SettingsMsg::BtAuto(status, _) | SettingsMsg::BtFehler(status, _) => {
                let (was_connected, connected) = (self.settings.bt.verbunden(), status.verbunden());
                if status.von_allein(&self.settings.bt) {
                    log::info!("Bluetooth: Der Kopfhörer hat sich selbst gemeldet");
                    diagnose::zaehle(|z| z.bt_von_allein += 1);
                }
                // (gerade getrennt oder eingeschaltet: gleich wieder versuchen)
                if connected != was_connected || (status.powered && !self.settings.bt.powered) {
                    self.bt_bald();
                }
                self.settings.bt = status;
                if connected {
                    self.settings.missing_mac.clear();
                }
                if connected != was_connected {
                    // Neuer Ausgang: Lautstärke dort setzen (Hörschutz gilt auch für Kopfhörer)
                    self.apply_volume().await;
                    self.ausgang_pruefen();
                }
                self.push_bt();
                self.push_output();
            }
            SettingsMsg::Found(result) => {
                self.settings.scanning = false;
                match result {
                    Ok(list) => self.settings.found = list,
                    Err(e) => {
                        log::warn!("Bluetooth suchen: {e}");
                        self.popup("Die Suche hat nicht geklappt.");
                    }
                }
                self.push_bt();
            }
            SettingsMsg::Paired { result } => {
                let mac = self.settings.pairing.take();
                match result {
                    Ok(verbunden) => {
                        self.settings.found.retain(|d| Some(&d.mac) != mac.as_ref());
                        if !verbunden {
                            self.popup("Gekoppelt, aber noch nicht verbunden.\nIst der Kopfhörer an und in der Nähe?");
                        }
                    }
                    Err(e) => {
                        log::warn!("Bluetooth koppeln: {e}");
                        self.popup("Koppeln hat nicht geklappt.\nBlinkt der Kopfhörer?");
                    }
                }
                self.refresh_bt();
                self.push_bt();
            }
            SettingsMsg::Output(result) => {
                self.settings.switching = false;
                let mac = std::mem::take(&mut self.settings.switching_mac);
                if result.is_ok() {
                    self.ui.send(UiMsg::OutputWindow(false));
                }
                if let Err(e) = result {
                    log::info!("Hören mit: {e}");
                    diagnose::absage(AbsageWo::Kopfhoerer, AbsageGrund::GingNicht);
                    // (das Fenster bleibt offen und sagt es auf der Kachel)
                    self.settings.missing_mac = mac;
                    if self.screen == Screen::Bluetooth {
                        self.popup("Der Kopfhörer hat sich nicht verbunden.\nIst er an und in der Nähe?");
                    }
                }
                // kurz warten, bis PipeWire den Ausgang gewechselt hat
                let bt = self.bt.clone();
                let tx = self.internal.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(800)).await;
                    let _ = tx.send(Internal::Settings(SettingsMsg::Bt(bt.status().await)));
                });
                self.push_output();
            }
        }
    }

    /// Ist es Zeit, von selbst einen Kopfhörer zu rufen?
    pub(super) fn bt_faellig(&self) -> bool {
        let s = &self.settings;
        let busy = s.switching || s.scanning || s.pairing.is_some() || s.bt_auto_runs || self.bt.parted();
        if !self.config.bt_auto || busy || !s.bt.antwort || !s.bt.powered || s.bt.paired.is_empty() || s.bt.verbunden() {
            return false;
        }
        // (spielt etwas, hört das Kind vielleicht über den Lautsprecher und schaltet nur den Kopfhörer ein)
        let spielt = matches!(self.now.status, crate::player::Status::Playing | crate::player::Status::Loading);
        let abstand = match s.bt_vergeblich {
            0 | 1 => 30,
            _ if spielt => 60,
            2 => 60,
            3 => 120,
            _ => 300,
        };
        s.last_bt_auto.is_none_or(|t| t.elapsed() >= Duration::from_secs(abstand))
    }

    /// Jemand bedient die Box, oder der Kopfhörer ging gerade aus: nicht erst nach Minuten wieder rufen (der letzte Versuch
    /// muss trotzdem 30 s her sein)
    pub(super) fn bt_bald(&mut self) {
        self.settings.bt_vergeblich = 0;
    }

    /// „Automatisch verbinden“: ist kein Gerät verbunden, die gekoppelten der Reihe nach versuchen. Ist keines an, werden
    /// die Abstände größer (30 s, 1, 2, dann 5 Minuten; solange etwas spielt, höchstens 1 Minute).
    /// Ein Kopfhörer, der angeht, kann sich auch selbst melden
    pub(super) fn bt_auto(&mut self) {
        if self.bt.gleich() || !self.config.bt_auto {
            self.bt_bald();
        }
        if !self.bt_faellig() {
            return;
        }
        self.settings.last_bt_auto = Some(Instant::now());
        self.settings.bt_auto_runs = true;
        let (bt, paired) = (self.bt.clone(), self.settings.bt.paired.clone());
        self.spawn_settings(async move {
            // (das zuletzt gekoppelte zuerst; ist keins an, ist das kein Fehler)
            let mut geklappt = None;
            for d in paired.iter().rev() {
                geklappt = bt.von_selbst(&d.mac).await;
                let Some(ok) = geklappt else { break };
                diagnose::zaehle(|z| {
                    z.bt_versucht += 1;
                    if ok { z.bt_verbunden += 1 } else { z.bt_vergeblich += 1 }
                });
                if ok {
                    log::info!("Bluetooth von selbst verbunden");
                    break;
                }
            }
            SettingsMsg::BtAuto(bt.status().await, geklappt)
        });
    }

    /// Ab und zu nachsehen: WLAN (für das Zeichen oben) und Bluetooth (Kopfhörer an oder aus?)
    pub(super) fn settings_tick(&mut self) {
        self.bt_auto();
        if let Some((since, _)) = &self.settings.wps {
            let left = crate::wps::WAIT.saturating_sub(since.elapsed()).as_secs().max(1);
            self.ui.send(UiMsg::Wps(left as u32));
        }
        let due = |t: Option<Instant>, every: u64| t.is_none_or(|t| t.elapsed() >= Duration::from_secs(every));
        // (auf der WLAN-Seite oder wenn es weg ist, öfter)
        let every = if self.screen == Screen::Wifi || !self.settings.net.geht() { 10 } else { 30 };
        if due(self.settings.last_net_check, every) {
            self.refresh_net();
        }
        if !self.settings.switching && self.settings.pairing.is_none() && due(self.settings.last_bt_check, 15) {
            self.refresh_bt();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_bars() {
        assert_eq!(bars(None), -1);
        assert_eq!(bars(Some(0)), 0);
        assert_eq!(bars(Some(10)), 1);
        assert_eq!(bars(Some(49)), 2);
        assert_eq!(bars(Some(50)), 3);
        assert_eq!(bars(Some(100)), 4);
    }
}
