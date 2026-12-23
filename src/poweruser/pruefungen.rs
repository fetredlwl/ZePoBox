//! Die Tests des Poweruser-Modus. Jeder prüft das, was ein Kind oder Eltern davon hätten: Es kommt Ton, die Seite geht
//! auf, das Gespeicherte ist noch da. Stimmt etwas nicht, steht im Bericht die Zeile dieser Datei.
//!
//! Neue Tests: hier schreiben, Namen in `Test` (diagnose/ereignis.rs) und in `ALLE` eintragen.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::eltern::Eltern;
use super::finger::{Finger, Lage};
use crate::config::Config;
use crate::diagnose::ereignis::Test;
use crate::remote::{Shared, Snapshot};
use crate::ui::{Command, Screen};

/// Reihenfolge einer Runde: erst das Schnelle, das Laute in der Mitte
pub const ALLE: [Test; 37] = [
    Test::OhneAnmeldung,
    Test::OhneSchutz,
    Test::FalscheEingaben,
    Test::SeitenLesen,
    Test::EinstellungenSpeichern,
    Test::BibliothekAendern,
    Test::BibliothekKonflikt,
    Test::SuchePodcast,
    Test::SucheArd,
    Test::SucheRadio,
    Test::SucheSpotify,
    Test::Folgen,
    Test::Backup,
    Test::DisplayBild,
    Test::Reiter,
    Test::Einstellungen,
    Test::ElternCode,
    Test::SucheTippen,
    Test::PodcastSpielt,
    Test::ArdSpielt,
    Test::RadioSpielt,
    Test::SpotifySpielt,
    Test::PauseWeiter,
    Test::Lautstaerke,
    Test::TitelWechsel,
    Test::Stopp,
    Test::Schlaftimer,
    Test::RuheSofort,
    Test::Durchsage,
    Test::KachelOeffnen,
    Test::PlayerKnoepfe,
    Test::Weiterhoeren,
    Test::SchnellerWechsel,
    Test::BeideZugleich,
    Test::Toben,
    Test::Dauerlauf,
    Test::Speicher,
];

pub enum Aus {
    /// Zeile in dieser Datei
    Fehler(u32),
    /// Hier nicht zu prüfen (kein Internet, kein Spotify)
    GehtNicht,
}

type Erg = Result<(), Aus>;

macro_rules! soll {
    ($x:expr) => {
        if !$x {
            return Err(Aus::Fehler(line!()));
        }
    };
}

pub struct Pruefer {
    config: Config,
    shared: Shared,
    finger: Finger,
    pub eltern: Eltern,
    pub saat: u32,
    zufall: std::sync::atomic::AtomicU32,
}

const PODCAST: &str = "test-podcast";
const ARD: &str = "test-ard";
const RADIO: &str = "test-radio";
const SPOTIFY: &str = "test-spotify";

impl Pruefer {
    pub fn new(config: Config, shared: Shared, finger: Finger, eltern: Eltern, saat: u32) -> Pruefer {
        Pruefer { config, shared, finger, eltern, saat, zufall: (saat | 1).into() }
    }

    pub async fn pruefen(&self, test: Test) -> Erg {
        match test {
            Test::Reiter => self.reiter().await,
            Test::KachelOeffnen => self.kachel_oeffnen().await,
            Test::PlayerKnoepfe => self.player_knoepfe().await,
            Test::Weiterhoeren => self.weiterhoeren().await,
            Test::SucheTippen => self.suche_tippen().await,
            Test::Einstellungen => self.einstellungen().await,
            Test::ElternCode => self.eltern_code().await,
            Test::Toben => self.toben().await,
            Test::PodcastSpielt => self.folge_spielt(PODCAST).await,
            Test::ArdSpielt => self.folge_spielt(ARD).await,
            Test::RadioSpielt => self.spielt(RADIO).await,
            Test::SpotifySpielt => self.spielt(SPOTIFY).await,
            Test::PauseWeiter => self.pause_weiter().await,
            Test::Lautstaerke => self.lautstaerke().await,
            Test::TitelWechsel => self.titel_wechsel().await,
            Test::Stopp => self.stopp().await,
            Test::SchnellerWechsel => self.schneller_wechsel().await,
            Test::BeideZugleich => self.beide_zugleich().await,
            Test::Dauerlauf => self.dauerlauf().await,
            Test::SeitenLesen => self.seiten_lesen().await,
            Test::OhneAnmeldung => self.ohne_anmeldung().await,
            Test::OhneSchutz => self.ohne_schutz().await,
            Test::FalscheEingaben => self.falsche_eingaben().await,
            Test::EinstellungenSpeichern => self.einstellungen_speichern().await,
            Test::BibliothekAendern => self.bibliothek_aendern().await,
            Test::BibliothekKonflikt => self.bibliothek_konflikt().await,
            Test::Folgen => self.folgen().await,
            Test::Schlaftimer => self.schlaftimer().await,
            Test::RuheSofort => self.ruhe_sofort().await,
            Test::Durchsage => self.durchsage().await,
            Test::Backup => self.backup().await,
            Test::DisplayBild => self.display_bild().await,
            Test::SuchePodcast => self.suche("podcast").await,
            Test::SucheArd => self.suche("ard").await,
            Test::SucheRadio => self.suche("radio").await,
            Test::SucheSpotify => self.suche("spotify").await,
            // (macht die Runde selbst, mod.rs)
            Test::Speicher | Test::Neustart => Err(Aus::GehtNicht),
        }
    }

    // ------------------------------------------------------------------------------------------ Werkzeug

    fn snap(&self) -> Snapshot {
        self.shared.read().map(|s| s.clone()).unwrap_or_default()
    }

    async fn warte(ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    /// Wird das in dieser Zeit wahr?
    async fn bis(&self, sekunden: u64, wahr: impl Fn(&Snapshot) -> bool) -> bool {
        let ende = Instant::now() + Duration::from_secs(sekunden);
        loop {
            if wahr(&self.snap()) {
                return true;
            }
            if Instant::now() >= ende {
                return false;
            }
            Self::warte(250).await;
        }
    }

    /// Zeigt das Display das in dieser Zeit?
    async fn zeigt(&self, sekunden: u64, wahr: impl Fn(&Lage) -> bool) -> bool {
        let ende = Instant::now() + Duration::from_secs(sekunden);
        loop {
            if self.finger.lage().await.is_some_and(|l| wahr(&l)) {
                return true;
            }
            if Instant::now() >= ende {
                return false;
            }
            Self::warte(200).await;
        }
    }

    async fn internet(&self) -> bool {
        !self.config.simulate && crate::diagnose::zustand::internet().await
    }

    fn wuerfel(&self, bis: u32) -> u32 {
        let mut x = self.zufall.load(std::sync::atomic::Ordering::Relaxed);
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.zufall.store(x, std::sync::atomic::Ordering::Relaxed);
        x % bis.max(1)
    }

    /// Alles wie am Anfang: nichts läuft, keine Sperre, Startseite offen, Display an
    pub async fn grundstellung(&self) {
        self.eltern.schicke("/api/playtime/action", &json!({ "action": "clear" })).await;
        self.eltern.steuern("sleep", Some(0), None).await;
        self.eltern.steuern("stop", None, None).await;
        self.bis(5, |s| s.state.is_empty() || s.state == "idle").await;
        let _ = self.startseite().await;
        self.finger.vergessen();
    }

    /// Mit dem Finger zur Startseite, wie ein Kind: so lange „Zurück“
    async fn startseite(&self) -> bool {
        for _ in 0..8 {
            let Some(l) = self.finger.lage().await else { return false };
            if l.aus {
                self.finger.tippe(l.breite / 2.0, l.hoehe / 2.0).await;
            } else if l.eltern_code {
                self.finger.tippe(l.breite / 2.0, l.hoehe - 34.0).await;
                Self::warte(300).await;
                if self.finger.lage().await.is_some_and(|l| l.eltern_code) {
                    self.finger.tippe(l.breite - 34.0, 34.0).await;
                }
            } else if l.seite == Screen::Home as i32 {
                return true;
            } else {
                self.finger.tippe(40.0, 36.0).await;
            }
            Self::warte(500).await;
        }
        self.finger.lage().await.is_some_and(|l| l.seite == Screen::Home as i32)
    }

    async fn auf(&self, seite: Screen) -> bool {
        self.zeigt(5, |l| l.seite == seite as i32).await
    }

    /// Steht dieser Test-Eintrag in der Bibliothek?
    async fn da(&self, id: &str) -> bool {
        self.eltern.hole("/api/media").await.1["items"].as_array().is_some_and(|l| l.iter().any(|i| i["id"] == id))
    }

    /// Es muss wirklich spielen: Zustand, die Stelle rückt vor, und (wo messbar) das Tongerät läuft
    async fn laeuft_wirklich(&self, sekunden: u64) -> Erg {
        soll!(self.bis(sekunden, |s| s.state == "playing").await);
        let live = self.snap().live;
        let erst = self.snap().position_ms;
        Self::warte(4_000).await;
        let s = self.snap();
        soll!(s.state == "playing" || (!live && s.state == "loading"));
        if !live {
            soll!(self.bis(8, |s| s.position_ms > erst + 2_000 || s.position_ms < erst).await);
        }
        if !self.config.simulate {
            soll!(crate::diagnose::zustand::messen().await.ton_laeuft != Some(false));
        }
        Ok(())
    }

    /// Irgendein Eintrag, der spielen kann
    async fn irgendeiner(&self) -> Result<&'static str, Aus> {
        for id in [RADIO, SPOTIFY] {
            if self.da(id).await && (id != SPOTIFY || self.snap().spotify == "ready") {
                return Ok(id);
            }
        }
        Err(Aus::GehtNicht)
    }

    // ------------------------------------------------------------------------------------------ Inhalte

    /// Bibliothek für den Test füllen: Die Box sucht sich selbst etwas (öffentliche Kinder-Angebote), wie Eltern es
    /// täten. Am PC die erfundenen Beispiele.
    pub async fn inhalte_holen(&self) {
        let mut liste = Vec::new();
        let mut neu = |id: &str, rubrik: &str, v: &Value| {
            liste.push(json!({ "id": id, "artist": "", "title": v["title"], "category": rubrik, "cover": v["cover"], "source": v["source"] }));
        };
        if self.config.simulate {
            neu(PODCAST, "audiobook", &json!({ "title": "Beispiel-Podcast", "cover": "", "source": { "kind": "podcast", "feed": "fixtures/podcast-beispiel.xml" } }));
            neu(RADIO, "other", &json!({ "title": "Beispiel-Radio", "cover": "", "source": { "kind": "radio", "stream": "https://example.org/radio/stream.mp3" } }));
            neu(SPOTIFY, "music", &json!({ "title": "Beispiel-Album", "cover": "", "source": { "kind": "spotify", "uri": "spotify:album:beispiel000000000000001" } }));
        } else {
            for (art, id, rubrik) in [("podcast", PODCAST, "audiobook"), ("ard", ARD, "audiobook"), ("radio", RADIO, "other")] {
                let (_, v) = self.eltern.schicke("/api/media/search", &json!({ "kind": art, "q": suchwort(art) })).await;
                // (nicht immer derselbe: So trifft der Test über die Wochen viele Anbieter)
                if let Some(h) = v["hits"].as_array().filter(|h| !h.is_empty()) {
                    neu(id, rubrik, &h[self.wuerfel(h.len().min(8) as u32) as usize]);
                }
            }
            let (_, v) = self.eltern.schicke("/api/media/search", &json!({ "kind": "spotify", "q": suchwort("spotify"), "only": "album" })).await;
            if let Some(a) = v["albums"].as_array().filter(|a| !a.is_empty()) {
                let a = &a[self.wuerfel(a.len().min(8) as u32) as usize];
                if let Some(nr) = a["id"].as_str() {
                    neu(SPOTIFY, "music", &json!({ "title": "Test-Album", "cover": a["cover"], "source": { "kind": "spotify", "uri": format!("spotify:album:{nr}") } }));
                }
            }
        }
        let (_, alt) = self.eltern.hole("/api/media").await;
        if !liste.is_empty() {
            // (findet die Suche einen Eintrag diesmal nicht, bleibt der vorige)
            for i in alt["items"].as_array().into_iter().flatten() {
                if !liste.iter().any(|n| n["id"] == i["id"]) && [PODCAST, ARD, RADIO, SPOTIFY].iter().any(|id| i["id"] == *id) {
                    liste.push(i.clone());
                }
            }
            self.eltern.lege("/api/media", &json!({ "items": liste })).await;
            Self::warte(2_000).await;
        }
    }

    pub async fn aufraeumen(&self) {
        self.grundstellung().await;
    }

    // ------------------------------------------------------------------------------------------ Finger am Display

    async fn reiter(&self) -> Erg {
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        soll!(l.seite == Screen::Home as i32);
        soll!(l.kacheln > 0);
        if l.reiter < 2 {
            return Err(Aus::GehtNicht);
        }
        for i in (0..l.reiter).rev() {
            self.finger.vergessen();
            self.finger.tippe(reiter_x(&l, i), 36.0).await;
            soll!(self.finger.kam(|c| matches!(c, Command::Category(n) if *n == i)).await);
            soll!(self.zeigt(3, |l| l.kacheln > 0).await);
        }
        Ok(())
    }

    /// Kachel antippen, bis etwas spielt; dann über „Zurück“ wieder heim und dort Stopp
    async fn kachel_oeffnen(&self) -> Erg {
        self.irgendeiner().await?;
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        // letzter Reiter: „Sonstiges“ bzw. Musik, dort spielt die Kachel sofort
        self.finger.tippe(reiter_x(&l, l.reiter.saturating_sub(1)), 36.0).await;
        Self::warte(800).await;
        self.finger.vergessen();
        self.finger.tippe(l.breite / 2.0, 230.0).await;
        soll!(self.finger.kam(|c| matches!(c, Command::OpenHome(_))).await);
        soll!(self.zeigt(5, |l| l.seite != Screen::Home as i32).await);
        if self.finger.lage().await.is_some_and(|l| l.seite == Screen::List as i32) {
            soll!(self.zeigt(20, |l| l.liste > 0).await);
            Self::warte(500).await;
            self.finger.tippe(l.breite / 2.0, 230.0).await;
        }
        soll!(self.auf(Screen::Player).await);
        self.laeuft_wirklich(30).await?;
        soll!(self.startseite().await);
        soll!(self.zeigt(3, |l| l.spielt).await);
        Self::warte(500).await;
        self.finger.vergessen();
        self.finger.tippe(l.breite - 100.0, 36.0).await;
        soll!(self.finger.kam(|c| matches!(c, Command::Stop)).await);
        soll!(self.bis(5, |s| s.state.is_empty() || s.state == "idle").await);
        Ok(())
    }

    /// Den Player am Display öffnen, während etwas spielt
    async fn player(&self, id: &str) -> Result<f32, Aus> {
        self.eltern.steuern("play", None, Some(id)).await;
        self.laeuft_wirklich(30).await?;
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        if l.seite != Screen::Player as i32 {
            soll!(self.zeigt(3, |l| l.spielt).await);
            Self::warte(400).await;
            self.finger.vergessen();
            self.finger.tippe(l.breite / 2.0 + 40.0, 36.0).await;
            soll!(self.finger.kam(|c| matches!(c, Command::OpenPlayer)).await);
        }
        soll!(self.auf(Screen::Player).await);
        Self::warte(500).await;
        Ok((384.0 + l.breite - 30.0) / 2.0)
    }

    async fn player_knoepfe(&self) -> Erg {
        let id = self.irgendeiner().await?;
        let cx = self.player(id).await?;
        // Pause und weiter
        self.finger.tippe(cx, 246.0).await;
        soll!(self.finger.kam(|c| matches!(c, Command::TogglePlay)).await);
        soll!(self.bis(8, |s| s.state == "paused" || s.state == "idle").await);
        Self::warte(500).await;
        self.finger.tippe(cx, 246.0).await;
        soll!(self.bis(20, |s| s.state == "playing").await);
        // leiser, lauter
        let laut = self.snap().volume;
        self.finger.tippe(cx - 124.0, 244.0).await;
        soll!(self.bis(4, |s| s.volume < laut).await);
        self.finger.tippe(cx + 124.0, 244.0).await;
        soll!(self.bis(4, |s| s.volume >= laut).await);
        // nächster Titel (nur wo es Titel gibt)
        if id == SPOTIFY && !self.snap().live {
            self.finger.vergessen();
            self.finger.tippe(cx + 76.0, 348.0).await;
            soll!(self.finger.kam(|c| matches!(c, Command::Next)).await);
            self.laeuft_wirklich(20).await?;
        }
        // Zurück: Die Musik läuft weiter (Vorgabe ab Werk)
        self.finger.vergessen();
        self.finger.tippe(46.0, 36.0).await;
        soll!(self.finger.kam(|c| matches!(c, Command::Back)).await);
        soll!(self.zeigt(5, |l| l.seite != Screen::Player as i32).await);
        soll!(self.snap().state == "playing");
        Ok(())
    }

    /// Mitten in einer Folge aufhören; über „Weiterhören“ geht es dort weiter
    async fn weiterhoeren(&self) -> Erg {
        let id = if self.da(SPOTIFY).await && self.snap().spotify == "ready" { SPOTIFY } else { PODCAST };
        if !self.da(id).await {
            return Err(Aus::GehtNicht);
        }
        self.starte(id).await?;
        self.laeuft_wirklich(30).await?;
        Self::warte(if self.config.simulate { 3_000 } else { 35_000 }).await;
        let stelle = self.snap().position_ms;
        self.eltern.steuern("stop", None, None).await;
        soll!(self.bis(5, |s| s.state.is_empty() || s.state == "idle").await);
        soll!(self.startseite().await);
        Self::warte(800).await;
        self.finger.vergessen();
        self.finger.tippe(46.0, 36.0).await;
        soll!(self.finger.kam(|c| matches!(c, Command::ResumePage)).await);
        soll!(self.zeigt(4, |l| l.seite == Screen::Resume as i32 && l.weiterhoeren > 0).await);
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        Self::warte(500).await;
        self.finger.tippe(l.breite / 2.0, 230.0).await;
        soll!(self.bis(30, |s| s.state == "playing").await);
        // (ein paar Sekunden davor ist in Ordnung, von vorn nicht)
        if stelle > 25_000 {
            soll!(self.bis(10, |s| s.position_ms + 20_000 > stelle).await);
        }
        Ok(())
    }

    /// Lupe, drei Buchstaben, löschen, zurück
    async fn suche_tippen(&self) -> Erg {
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        if !l.suche_an {
            return Err(Aus::GehtNicht);
        }
        self.finger.vergessen();
        // (die Lupe steht neben „Weiterhören“)
        self.finger.tippe(122.0, 36.0).await;
        soll!(self.finger.kam(|c| matches!(c, Command::Search)).await);
        soll!(self.auf(Screen::Search).await);
        if !self.finger.lage().await.is_some_and(|l| l.tasten) {
            self.finger.tippe(l.breite / 2.0, 36.0).await;
            soll!(self.zeigt(3, |l| l.tasten).await);
        }
        Self::warte(400).await;
        // drei Tasten der oberen Reihe
        for x in [0.3, 0.5, 0.7] {
            self.finger.tippe(l.breite * x, l.hoehe - 199.0).await;
            Self::warte(150).await;
        }
        soll!(self.zeigt(3, |l| l.suchtext >= 2).await);
        soll!(self.startseite().await);
        Ok(())
    }

    async fn einstellungen_auf(&self) -> Result<Lage, Aus> {
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        self.finger.vergessen();
        self.finger.halte(l.breite - 36.0, 36.0, u64::from(self.config.display.settings_hold) * 100 + 700).await;
        soll!(self.finger.kam(|c| matches!(c, Command::Settings)).await);
        soll!(self.auf(Screen::Settings).await);
        Self::warte(400).await;
        Ok(l)
    }

    async fn einstellungen(&self) -> Erg {
        let l = self.einstellungen_auf().await?;
        // kurz angetippt darf sich dort nichts öffnen, was die Box ausschaltet: nur Netzwerk und Bluetooth ansehen
        for (x, seite) in [(0.254, Screen::Wifi), (0.747, Screen::Bluetooth)] {
            self.finger.tippe(l.breite * x, 162.0).await;
            soll!(self.auf(seite).await);
            Self::warte(500).await;
            self.finger.tippe(32.0, 35.0).await;
            soll!(self.auf(Screen::Settings).await);
            Self::warte(300).await;
        }
        self.finger.tippe(32.0, 35.0).await;
        soll!(self.auf(Screen::Home).await);
        Ok(())
    }

    /// QR-Code für die Eltern-Seite zeigen und wieder schließen
    async fn eltern_code(&self) -> Erg {
        let l = self.einstellungen_auf().await?;
        self.finger.tippe(l.breite * 0.747, 336.0).await;
        if !self.zeigt(6, |l| l.eltern_code).await {
            // (ohne WLAN gibt es keinen Code)
            return if self.snap().ip.is_empty() { Err(Aus::GehtNicht) } else { Err(Aus::Fehler(line!())) };
        }
        Self::warte(500).await;
        soll!(self.startseite().await);
        Ok(())
    }

    /// Wild tippen, halten und wischen wie ein Kleinkind. Danach muss alles noch gehen
    async fn toben(&self) -> Erg {
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        for _ in 0..70 {
            let (x, y) = (self.wuerfel(l.breite as u32) as f32, self.wuerfel(l.hoehe as u32) as f32);
            let ok = match self.wuerfel(10) {
                0..=6 => self.finger.tippe(x, y).await,
                7 => self.finger.halte(x, y, 600).await,
                _ => self.finger.wische((x, y), (self.wuerfel(l.breite as u32) as f32, y)).await,
            };
            soll!(ok);
            Self::warte(u64::from(self.wuerfel(250))).await;
        }
        self.eltern.steuern("stop", None, None).await;
        soll!(self.startseite().await);
        // der Kern lebt noch
        self.lautstaerke().await?;
        if let Ok(id) = self.irgendeiner().await {
            self.spielt(id).await?;
        }
        Ok(())
    }

    // ------------------------------------------------------------------------------------------ Wiedergabe

    /// Eintrag starten; bei Sendungen die neueste Folge
    async fn starte(&self, id: &str) -> Erg {
        if [PODCAST, ARD].contains(&id) {
            let (status, v) = self.eltern.hole(&format!("/api/episodes?id={id}")).await;
            soll!(status == 200);
            let Some(folge) = v["episodes"][0]["id"].as_str() else { return Err(Aus::Fehler(line!())) };
            soll!(self.eltern.schicke("/api/episodes", &json!({ "id": id, "episode": folge, "action": "play" })).await.0 == 200);
        } else {
            soll!(self.eltern.steuern("play", None, Some(id)).await);
        }
        Ok(())
    }

    async fn voraussetzung(&self, id: &str) -> Erg {
        if id == SPOTIFY && !self.config.simulate {
            // (ein Soloist, der gerade startet, bekommt eine Minute)
            if !self.bis(60, |s| s.spotify != "starting").await || self.snap().spotify == "broken" {
                return Err(Aus::Fehler(line!()));
            }
            if self.snap().spotify != "ready" {
                return Err(Aus::GehtNicht);
            }
        }
        if !self.config.simulate && !self.internet().await {
            return Err(Aus::GehtNicht);
        }
        if self.da(id).await { Ok(()) } else { Err(Aus::GehtNicht) }
    }

    async fn spielt(&self, id: &str) -> Erg {
        self.voraussetzung(id).await?;
        self.starte(id).await?;
        self.laeuft_wirklich(30).await
    }

    async fn folge_spielt(&self, id: &str) -> Erg {
        self.spielt(id).await
    }

    async fn pause_weiter(&self) -> Erg {
        for id in [PODCAST, SPOTIFY] {
            if self.voraussetzung(id).await.is_err() {
                continue;
            }
            self.spielt(id).await?;
            self.eltern.steuern("toggle", None, None).await;
            soll!(self.bis(6, |s| s.state == "paused").await);
            Self::warte(1_000).await;
            let stelle = self.snap().position_ms;
            Self::warte(3_000).await;
            // angehalten heißt: Die Stelle bleibt stehen
            soll!(self.snap().position_ms.abs_diff(stelle) < 1_500);
            self.eltern.steuern("toggle", None, None).await;
            self.laeuft_wirklich(15).await?;
            soll!(self.snap().position_ms + 5_000 > stelle);
        }
        Ok(())
    }

    async fn lautstaerke(&self) -> Erg {
        let max = self.snap().volume_max;
        let vorher = self.snap().volume;
        for v in [5, 0, 10] {
            self.eltern.steuern("volume", Some(v), None).await;
            soll!(self.bis(4, |s| i64::from(s.volume) == v).await);
        }
        // lauter als das Maximum der Eltern geht nicht
        self.eltern.steuern("volume", Some(100), None).await;
        soll!(self.bis(4, |s| s.volume == max).await);
        self.eltern.steuern("volume", Some(i64::from(vorher)), None).await;
        soll!(self.bis(4, |s| s.volume == vorher).await);
        Ok(())
    }

    async fn titel_wechsel(&self) -> Erg {
        self.spielt(SPOTIFY).await?;
        let erst = self.snap().track;
        self.eltern.steuern("next", None, None).await;
        // (ein Album mit nur einem Titel endet hier)
        if !self.bis(12, |s| s.track != erst || s.state != "playing").await {
            return Err(Aus::Fehler(line!()));
        }
        if self.snap().state.is_empty() || self.snap().state == "idle" {
            return Err(Aus::GehtNicht);
        }
        self.laeuft_wirklich(15).await?;
        self.eltern.steuern("prev", None, None).await;
        self.laeuft_wirklich(15).await
    }

    async fn stopp(&self) -> Erg {
        let id = self.irgendeiner().await?;
        self.spielt(id).await?;
        self.eltern.steuern("stop", None, None).await;
        soll!(self.bis(5, |s| s.state.is_empty() || s.state == "idle").await);
        Self::warte(4_000).await;
        // … und es bleibt still
        soll!(self.snap().state != "playing" && self.snap().state != "loading");
        if !self.config.simulate {
            soll!(crate::diagnose::zustand::messen().await.ton_laeuft != Some(true));
        }
        Ok(())
    }

    /// Ein ungeduldiges Kind: in kurzer Zeit immer etwas anderes. Am Ende spielt das Letzte
    async fn schneller_wechsel(&self) -> Erg {
        let mut da = Vec::new();
        for id in [RADIO, SPOTIFY, PODCAST] {
            if self.voraussetzung(id).await.is_ok() {
                da.push(id);
            }
        }
        if da.len() < 2 {
            return Err(Aus::GehtNicht);
        }
        for n in 0..10 {
            self.starte(da[n % da.len()]).await?;
            Self::warte(300 + u64::from(self.wuerfel(1_200))).await;
        }
        let letztes = da[0];
        self.starte(letztes).await?;
        self.laeuft_wirklich(45).await?;
        soll!(self.snap().item == letztes);
        Ok(())
    }

    /// Das Kind tippt am Display, während die Eltern am Handy steuern und speichern
    async fn beide_zugleich(&self) -> Erg {
        let id = self.irgendeiner().await?;
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        let kind = async {
            for _ in 0..25 {
                let ok = match self.wuerfel(4) {
                    0 => self.finger.tippe(l.breite / 2.0, 230.0).await,
                    1 => self.finger.tippe(40.0, 36.0).await,
                    2 => self.finger.wische((l.breite * 0.75, 230.0), (l.breite * 0.25, 230.0)).await,
                    _ => self.finger.tippe((384.0 + l.breite - 30.0) / 2.0, 246.0).await,
                };
                if !ok {
                    return false;
                }
                Self::warte(250).await;
            }
            true
        };
        let handy = async {
            for n in 0..12 {
                let ok = match n % 4 {
                    0 => self.eltern.steuern("play", None, Some(id)).await,
                    1 => self.eltern.steuern("volume", Some(6 + n), None).await,
                    2 => {
                        let (_, s) = self.eltern.hole("/api/settings").await;
                        self.eltern.lege("/api/settings", &s).await.0 == 200
                    }
                    _ => self.eltern.hole("/api/state").await.0 == 200,
                };
                if !ok {
                    return false;
                }
                Self::warte(400).await;
            }
            true
        };
        let (k, h) = tokio::join!(kind, handy);
        soll!(k);
        soll!(h);
        self.grundstellung().await;
        self.spielt(id).await
    }

    /// Einige Minuten am Stück: Es darf nicht aufhören und nicht stehen bleiben
    async fn dauerlauf(&self) -> Erg {
        let mut gelaufen = false;
        for id in [SPOTIFY, RADIO, PODCAST] {
            if self.voraussetzung(id).await.is_err() {
                continue;
            }
            gelaufen = true;
            self.spielt(id).await?;
            let ende = Instant::now() + Duration::from_secs(if self.config.simulate { 5 } else { 120 });
            while Instant::now() < ende {
                // (kurz puffern ist erlaubt, eine halbe Minute nicht)
                soll!(self.bis(30, |s| s.state == "playing").await);
                Self::warte(2_000).await;
            }
        }
        if gelaufen { Ok(()) } else { Err(Aus::GehtNicht) }
    }

    /// Zum Schluss einer Runde: etwas spielen und die Stelle merken (danach startet das Programm neu)
    pub async fn vor_neustart(&self) -> Option<(String, u64)> {
        self.grundstellung().await;
        self.spielt(SPOTIFY).await.ok()?;
        Self::warte(40_000).await;
        let s = self.snap();
        (s.state == "playing").then_some((SPOTIFY.to_string(), s.position_ms))
    }

    pub async fn nach_neustart(&self, id: &str, stelle: u64) -> Erg {
        self.voraussetzung(id).await?;
        let titel_egal = stelle < 20_000;
        self.starte(id).await?;
        soll!(self.bis(40, |s| s.state == "playing").await);
        soll!(titel_egal || self.bis(15, |s| s.position_ms + 40_000 > stelle).await);
        self.laeuft_wirklich(10).await
    }

    // ------------------------------------------------------------------------------------------ Eltern-Seite

    async fn seiten_lesen(&self) -> Erg {
        for pfad in [
            "/api/session", "/api/state", "/api/media", "/api/setup", "/api/settings", "/api/themes", "/api/playtime", "/api/history", "/api/spotify", "/api/suche", "/api/wifi",
            "/api/bt", "/api/info", "/api/update", "/api/logs", "/api/speech", "/api/bilder", "/api/sessions", "/api/diagnose", "/api/ha", "/api/tls", "/api/offline", "/api/system-update",
        ] {
            let (status, v) = self.eltern.hole(pfad).await;
            if status != 200 || (v.is_null() && pfad != "/api/logs") {
                log::warn!("Poweruser: {pfad} antwortet {status}");
                return Err(Aus::Fehler(line!()));
            }
        }
        // die Seite selbst
        for pfad in ["/", "/app.js", "/suche.js", "/mehr.js", "/bibliothek.js", "/handbuch.js", "/app.css", "/manifest.webmanifest"] {
            soll!(self.eltern.hole(pfad).await.0 == 200);
        }
        Ok(())
    }

    async fn ohne_anmeldung(&self) -> Erg {
        for pfad in ["/api/state", "/api/media", "/api/settings", "/api/wifi", "/api/backup", "/api/diagnose", "/api/display/bild", "/api/logs", "/api/sessions", "/api/poweruser"] {
            soll!(self.eltern.ruf("GET", pfad, false, false, None).await.0 == 401);
        }
        soll!(self.eltern.ruf("POST", "/api/control", false, false, Some(&json!({ "action": "stop" }))).await.0 == 401);
        Ok(())
    }

    /// Angemeldet, aber ohne das Schutzzeichen der Seite: So käme eine fremde Webseite im Browser der Eltern an
    async fn ohne_schutz(&self) -> Erg {
        for (art, pfad, inhalt) in [
            ("POST", "/api/control", json!({ "action": "stop" })),
            ("PUT", "/api/media", json!({ "items": [] })),
            ("POST", "/api/announce", json!({ "text": "x" })),
            ("POST", "/api/playtime/action", json!({ "action": "clear" })),
            ("POST", "/api/poweruser", json!("stopp")),
        ] {
            soll!(self.eltern.ruf(art, pfad, true, false, Some(&inhalt)).await.0 == 403);
        }
        Ok(())
    }

    async fn falsche_eingaben(&self) -> Erg {
        let lang = "x".repeat(5_000);
        for (pfad, inhalt) in [
            ("/api/control", json!({ "action": "gibt-es-nicht" })),
            ("/api/control", json!({ "action": "play", "id": "../auth" })),
            ("/api/control", json!({ "action": "play", "id": lang })),
            ("/api/playtime/action", json!({ "action": "quiet", "minutes": 0 })),
            ("/api/playtime/action", json!({ "action": "quiet", "minutes": 999_999 })),
            ("/api/announce", json!({ "text": "   " })),
            ("/api/announce", json!({ "text": lang })),
            ("/api/media/search", json!({ "kind": "unbekannt", "q": "x" })),
            ("/api/episodes", json!({ "id": "gibt-es-nicht", "episode": "x", "action": "play" })),
            ("/api/control", json!([1, 2, 3])),
            ("/api/control", Value::Null),
        ] {
            let (status, _) = self.eltern.schicke(pfad, &inhalt).await;
            soll!((400..500).contains(&status));
        }
        for quelle in [json!({ "kind": "podcast", "feed": "file:///etc/passwd" }), json!({ "kind": "radio", "stream": "javascript:alert(1)" }), json!({ "kind": "spotify", "uri": "spotify:album:x;y" })] {
            let liste = json!({ "items": [{ "id": "schlecht", "title": "x", "category": "music", "source": quelle }] });
            soll!(self.eltern.lege("/api/media", &liste).await.0 == 400);
        }
        // danach geht alles noch
        soll!(self.eltern.hole("/api/state").await.0 == 200);
        Ok(())
    }

    async fn einstellungen_speichern(&self) -> Erg {
        let (status, alt) = self.eltern.hole("/api/settings").await;
        soll!(status == 200);
        let mut neu = alt.clone();
        neu["display_off_minutes"] = json!(7);
        neu["theme"] = json!("nachthimmel");
        neu["loudness"] = json!("soft");
        soll!(self.eltern.lege("/api/settings", &neu).await.0 == 200);
        let (_, da) = self.eltern.hole("/api/settings").await;
        let stimmt = da["display_off_minutes"] == 7 && da["loudness"] == "soft";
        soll!(self.eltern.lege("/api/settings", &alt).await.0 == 200);
        soll!(stimmt);
        soll!(self.eltern.hole("/api/settings").await.1 == alt);
        Ok(())
    }

    async fn bibliothek_aendern(&self) -> Erg {
        let (status, alt) = self.eltern.hole("/api/media").await;
        soll!(status == 200);
        let vorher = alt["items"].as_array().map_or(0, Vec::len);
        let mut liste = alt["items"].as_array().cloned().unwrap_or_default();
        liste.push(json!({ "id": "test-neu", "artist": "", "title": "Grüße, „Ärger“ & 🎈 <b>", "category": "other", "cover": "", "source": { "kind": "radio", "stream": "https://example.org/x.mp3" } }));
        soll!(self.eltern.lege("/api/media", &json!({ "items": liste, "version": alt["version"] })).await.0 == 200);
        // am Display kommt es auch an
        soll!(self.bis(8, |s| s.items == vorher + 1).await);
        let (_, neu) = self.eltern.hole("/api/media").await;
        soll!(neu["items"].as_array().is_some_and(|l| l.iter().any(|i| i["title"] == "Grüße, „Ärger“ & 🎈 <b>")));
        soll!(self.eltern.lege("/api/media", &json!({ "items": alt["items"], "version": neu["version"] })).await.0 == 200);
        soll!(self.bis(8, |s| s.items == vorher).await);
        Ok(())
    }

    /// Zwei Handys zugleich: Das zweite darf das erste nicht überschreiben
    async fn bibliothek_konflikt(&self) -> Erg {
        let (_, alt) = self.eltern.hole("/api/media").await;
        let mut liste = alt["items"].as_array().cloned().unwrap_or_default();
        liste.push(json!({ "id": "test-konflikt", "title": "Konflikt", "category": "other", "source": { "kind": "radio", "stream": "https://example.org/y.mp3" } }));
        soll!(self.eltern.lege("/api/media", &json!({ "items": liste, "version": alt["version"] })).await.0 == 200);
        let zweites = self.eltern.lege("/api/media", &json!({ "items": alt["items"], "version": alt["version"] })).await.0;
        // (wieder wie vorher, bevor das Ergebnis zählt)
        soll!(self.eltern.lege("/api/media", &json!({ "items": alt["items"] })).await.0 == 200);
        soll!(zweites == 409);
        Ok(())
    }

    async fn folgen(&self) -> Erg {
        let mut gesehen = false;
        for id in [PODCAST, ARD] {
            if self.voraussetzung(id).await.is_err() {
                continue;
            }
            gesehen = true;
            let (status, v) = self.eltern.hole(&format!("/api/episodes?id={id}")).await;
            soll!(status == 200);
            soll!(v["episodes"].as_array().is_some_and(|l| !l.is_empty()));
        }
        if gesehen { Ok(()) } else { Err(Aus::GehtNicht) }
    }

    async fn schlaftimer(&self) -> Erg {
        // (zehn Stunden: Bricht der Test hier ab, geht die Box nicht gleich aus)
        self.eltern.steuern("sleep", Some(600), None).await;
        soll!(self.bis(4, |s| s.sleep_left > 35_000).await);
        self.eltern.steuern("sleep", Some(0), None).await;
        soll!(self.bis(4, |s| s.sleep_left == 0).await);
        Ok(())
    }

    /// „Ruhe sofort“ hält an und sperrt; „Ruhe beenden“ gibt wieder frei
    async fn ruhe_sofort(&self) -> Erg {
        let id = self.irgendeiner().await?;
        self.spielt(id).await?;
        soll!(self.eltern.schicke("/api/playtime/action", &json!({ "action": "quiet", "minutes": 5 })).await.0 == 200);
        soll!(self.bis(60, |s| s.state != "playing" && s.state != "loading").await);
        self.eltern.steuern("play", None, Some(id)).await;
        Self::warte(3_000).await;
        let gesperrt = self.snap().state != "playing";
        soll!(self.eltern.schicke("/api/playtime/action", &json!({ "action": "clear" })).await.0 == 200);
        Self::warte(1_000).await;
        soll!(gesperrt);
        self.spielt(id).await
    }

    async fn durchsage(&self) -> Erg {
        if !self.config.simulate && !self.internet().await {
            return Err(Aus::GehtNicht);
        }
        soll!(self.eltern.schicke("/api/announce", &json!({ "text": "Dies ist ein Test." })).await.0 == 200);
        Self::warte(6_000).await;
        soll!(self.eltern.hole("/api/state").await.0 == 200);
        Ok(())
    }

    async fn backup(&self) -> Erg {
        let (status, v) = self.eltern.hole("/api/backup").await;
        soll!(status == 200 && v.is_object());
        // dasselbe wieder einspielen ändert nichts
        let (_, vorher) = self.eltern.hole("/api/media").await;
        soll!(self.eltern.schicke("/api/restore", &v).await.0 == 200);
        Self::warte(1_500).await;
        soll!(self.eltern.hole("/api/media").await.1["items"] == vorher["items"]);
        Ok(())
    }

    async fn display_bild(&self) -> Erg {
        // (das Bild bleibt in der Box: hier zählt nur, dass es eins gibt)
        let status = self.eltern.hole("/api/display/bild").await.0;
        if self.config.simulate && status != 200 {
            return Err(Aus::GehtNicht);
        }
        soll!(status == 200);
        Ok(())
    }

    // ------------------------------------------------------------------------------------------ Dienste

    async fn suche(&self, art: &str) -> Erg {
        if !self.internet().await {
            return Err(Aus::GehtNicht);
        }
        if art == "spotify" && !self.config.spotify.search_file.exists() {
            return Err(Aus::GehtNicht);
        }
        let (status, v) = self.eltern.schicke("/api/media/search", &json!({ "kind": art, "q": suchwort(art) })).await;
        soll!(status == 200);
        let treffer = if art == "spotify" { &v["albums"] } else { &v["hits"] };
        soll!(treffer.as_array().is_some_and(|l| !l.is_empty()));
        Ok(())
    }
}

/// Mitte eines Reiters auf der Startseite, wenn nichts läuft: Sie stehen mittig im Platz zwischen den Knöpfen links
/// („Weiterhören“, Lupe) und dem WLAN-Zeichen (ui/app.slint, tabwrap)
fn reiter_x(l: &Lage, i: usize) -> f32 {
    let links = if l.suche_an { 166.0 } else { 90.0 };
    (links + l.breite - 70.0) / 2.0 + (i as f32 - (l.reiter as f32 - 1.0) / 2.0) * 96.0
}

/// Wonach die Box sucht: allgemeine Wörter, zu denen es immer etwas für Kinder gibt
fn suchwort(art: &str) -> &'static str {
    match art {
        "podcast" => "Gute Nacht Geschichten",
        "ard" => "Kinder",
        "radio" => "Kinder",
        _ => "Kinderlieder",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jeder_test_steht_einmal_in_der_runde() {
        let mut namen: Vec<String> = ALLE.iter().map(|t| format!("{t:?}")).collect();
        namen.sort();
        namen.dedup();
        assert_eq!(namen.len(), ALLE.len());
        // (Neustart kommt danach von selbst: mod.rs)
        assert!(!ALLE.contains(&Test::Neustart));
    }
}
