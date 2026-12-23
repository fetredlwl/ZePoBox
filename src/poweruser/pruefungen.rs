//! Die Tests des Poweruser-Modus. Jeder prüft das, was ein Kind oder Eltern davon hätten: Es kommt Ton, die Seite geht
//! auf, das Gespeicherte ist noch da. Stimmt etwas nicht, steht im Bericht die Zeile dieser Datei.
//!
//! Neue Tests: hier schreiben, Namen in `Test` (diagnose/ereignis.rs) und in `ALLE` eintragen.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::eltern::Eltern;
use super::finger::{Finger, Lage};
use super::hoeren::hoeren;
use crate::config::Config;
use crate::diagnose::ereignis::{Ereignis, Test, TonErgebnis, TonSchritt};
use crate::remote::{Shared, Snapshot};
use crate::ui::{Command, Screen};

/// Reihenfolge einer Runde: erst das Schnelle, das Laute in der Mitte
pub const ALLE: [Test; 43] = [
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
    Test::KuenstlerAlben,
    Test::Folgen,
    Test::Backup,
    Test::DisplayBild,
    Test::Reiter,
    Test::Einstellungen,
    Test::ElternCode,
    Test::SucheTippen,
    Test::TonMessbar,
    Test::PodcastSpielt,
    Test::ArdSpielt,
    Test::RadioSpielt,
    Test::SpotifySpielt,
    Test::PauseWeiter,
    Test::Lautstaerke,
    Test::TitelWechsel,
    Test::TitelListe,
    Test::TitelReihenfolge,
    Test::Vorspulen,
    Test::Aufwachen,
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
/// Ein anderes Album, für den Wechsel mitten im Vorspulen
const SPOTIFY2: &str = "test-spotify-2";

/// So bald nach dem Tippen in der Titelliste muss etwas zu hören sein. Vorläufig: Der Bericht nennt die gemessenen
/// Zeiten, danach richtet sich der Wert
const TITEL_BIS_TON: Duration = Duration::from_secs(5);
/// Leise zu Beginn eines Tests (Prozent)
const LEISE: i64 = 12;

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
            Test::TitelListe => self.titel_liste().await,
            Test::TitelReihenfolge => self.titel_reihenfolge().await,
            Test::Vorspulen => self.vorspulen().await,
            Test::TonMessbar => self.ton_messbar().await,
            Test::Aufwachen => self.aufwachen().await,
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
            Test::KuenstlerAlben => self.kuenstler_alben().await,
            // (macht die Runde selbst, mod.rs)
            Test::Speicher | Test::Neustart | Test::NachHochfahren => Err(Aus::GehtNicht),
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
        // (ein Test davor kann ganz leise gedrückt haben: Dann wäre nichts zu messen)
        self.eltern.steuern("volume", Some(LEISE), None).await;
        let _ = self.startseite().await;
        self.finger.vergessen();
    }

    /// Mit dem Finger zur Startseite, wie ein Kind: so lange „Zurück“
    async fn startseite(&self) -> bool {
        for _ in 0..8 {
            let Some(l) = self.finger.lage().await else { return false };
            if l.hinweis {
                // (Runde 1 auf der Box: ein Hinweis vom Test davor schluckte den ersten Tipp auf einen Reiter)
                self.finger.hinweis_schliessen().await;
            } else if l.aus {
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

    /// Es muss wirklich spielen: Zustand, die Stelle rückt vor, und am Ausgang kommt Ton an
    async fn laeuft_wirklich(&self, sekunden: u64) -> Erg {
        self.laeuft_und_klingt(sekunden, TonSchritt::Spielt).await
    }

    /// Hören, ob Ton kommt, und den Wert melden. `getippt`: Wann das Kind getippt hat (misst die Zeit bis zum Ton)
    async fn ton(&self, schritt: TonSchritt, getippt: Option<Instant>) -> (TonErgebnis, Option<Duration>) {
        // (leise Stellen: lieber länger hinhören, als „still“ zu melden)
        let k = hoeren(self.config.simulate, Duration::from_secs(if self.config.simulate { 10 } else { 20 }), getippt.is_some()).await;
        let zeit = getippt.zip(k.ab).map(|(von, ab)| ab.saturating_duration_since(von));
        let bis_ton_ms = zeit.map(|z| z.as_millis() as u64);
        if k.ergebnis != TonErgebnis::Hoerbar {
            log::warn!("Poweruser: {schritt:?} nicht zu hören: {:?}", k.ergebnis);
        }
        crate::diagnose::ereignis(Ereignis::TestTon { schritt, ergebnis: k.ergebnis, pegel_db: k.pegel_db, bis_ton_ms });
        (k.ergebnis, zeit)
    }

    /// Konnte nicht gemessen werden, zählt es hier nicht als Fehler (das meldet der Test `TonMessbar`)
    fn klingt(e: TonErgebnis) -> bool {
        matches!(e, TonErgebnis::Hoerbar | TonErgebnis::NichtGemessen)
    }

    async fn laeuft_und_klingt(&self, sekunden: u64, schritt: TonSchritt) -> Erg {
        soll!(self.bis(sekunden, |s| s.state == "playing").await);
        let live = self.snap().live;
        let erst = self.snap().position_ms;
        Self::warte(4_000).await;
        let s = self.snap();
        soll!(s.state == "playing" || (!live && s.state == "loading"));
        if !live {
            soll!(self.bis(8, |s| s.position_ms > erst + 2_000 || s.position_ms < erst).await);
        }
        soll!(Self::klingt(self.ton(schritt, None).await.0));
        // (das Hinhören darf nichts verdecken: Es spielt danach noch immer)
        let s = self.snap();
        soll!(s.state == "playing" || (!live && s.state == "loading"));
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
            neu(SPOTIFY2, "music", &json!({ "title": "Zweites Beispiel-Album", "cover": "", "source": { "kind": "spotify", "uri": "spotify:album:beispiel000000000000002" } }));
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
                // (zwei verschiedene, möglichst mit genug Titeln für die Titelliste)
                let lang: Vec<Value> = a.iter().filter(|a| a["tracks"].as_u64() >= Some(6)).cloned().collect();
                let a = if lang.len() > 1 { &lang } else { a };
                let zahl = a.len().min(8);
                let erstes = self.wuerfel(zahl as u32) as usize;
                for (id, n) in [(SPOTIFY, erstes), (SPOTIFY2, (erstes + 1) % zahl)] {
                    if let Some(nr) = a[n]["id"].as_str().filter(|_| id == SPOTIFY || zahl > 1) {
                        neu(id, "music", &json!({ "title": "Test-Album", "cover": a[n]["cover"], "source": { "kind": "spotify", "uri": format!("spotify:album:{nr}") } }));
                    }
                }
            }
        }
        let (_, alt) = self.eltern.hole("/api/media").await;
        if !liste.is_empty() {
            // (findet die Suche einen Eintrag diesmal nicht, bleibt der vorige)
            for i in alt["items"].as_array().into_iter().flatten() {
                if !liste.iter().any(|n| n["id"] == i["id"]) && [PODCAST, ARD, RADIO, SPOTIFY, SPOTIFY2].iter().any(|id| i["id"] == *id) {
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
            if !self.finger.kam(|c| matches!(c, Command::Category(n) if *n == i)).await {
                // Woran es lag, steht in der Zeile: Hinweis davor, Display aus, andere Seite, sonst daneben
                let jetzt = self.finger.lage().await.unwrap_or_default();
                soll!(!jetzt.hinweis);
                soll!(!jetzt.aus);
                soll!(jetzt.seite == Screen::Home as i32);
                return Err(Aus::Fehler(line!()));
            }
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
        self.eltern.steuern("volume", Some(LEISE), None).await;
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
        if [SPOTIFY, SPOTIFY2].contains(&id) && !self.config.simulate {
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
            // (PipeWire hält das Tongerät nach dem letzten Ton noch einige Sekunden offen)
            Self::warte(6_000).await;
            soll!(crate::diagnose::zustand::messen().await.ton_laeuft != Some(true));
        }
        Ok(())
    }

    // ------------------------------------------------------------------------------------------ Titelliste und Ton

    /// Ohne diesen Test sähe ein kaputtes Messwerkzeug aus wie „alles gut“
    async fn ton_messbar(&self) -> Erg {
        let id = self.irgendeiner().await?;
        self.spielt(id).await?;
        soll!(self.ton(TonSchritt::Spielt, None).await.0 != TonErgebnis::NichtGemessen);
        Ok(())
    }

    /// Titelliste am Display frisch öffnen (dann steht der laufende Titel wieder in der Mitte)
    async fn liste_oeffnen(&self) -> Result<Lage, Aus> {
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        soll!(l.seite == Screen::Player as i32);
        if l.titelliste {
            self.finger.tippe(116.0, 340.0).await;
            soll!(self.zeigt(3, |l| !l.titelliste).await);
            Self::warte(300).await;
        }
        soll!(self.zeigt(20, |l| l.titel_anzahl > 0).await);
        self.finger.tippe(192.0, 444.0).await;
        soll!(self.zeigt(3, |l| l.titelliste).await);
        Self::warte(400).await;
        self.finger.lage().await.ok_or(Aus::Fehler(line!()))
    }

    /// Titel `n` (ab 0) in der Liste antippen, notfalls vorher hinwischen. Ergebnis: wann getippt wurde
    async fn titel_antippen(&self, n: usize) -> Result<Instant, Aus> {
        self.titel_druecken(n, 90).await
    }

    /// `ms`: So lange bleibt der Finger liegen (kleine Kinder drücken lange, das muss genauso gelten)
    async fn titel_druecken(&self, n: usize, ms: u64) -> Result<Instant, Aus> {
        let l = self.liste_oeffnen().await?;
        soll!(n < l.titel_anzahl);
        let x = 216.0 + (l.breite - 252.0) / 2.0;
        let mut y = zeile_y(n, l.titel_gezogen);
        for _ in 0..60 {
            let Some(weg) = wischweg(y) else { break };
            let start = if weg < 0.0 { 400.0 } else { 180.0 };
            self.finger.wische((x, start), (x, start + weg)).await;
            // (die Liste rollt aus)
            Self::warte(900).await;
            y = zeile_y(n, self.finger.lage().await.ok_or(Aus::Fehler(line!()))?.titel_gezogen);
        }
        soll!(wischweg(y).is_none());
        self.finger.vergessen();
        self.finger.halte(x, y, ms).await;
        // (gewählt ist beim Loslassen)
        let getippt = Instant::now();
        soll!(self.finger.kam(|c| matches!(c, Command::Track(i) if *i == n)).await);
        Ok(getippt)
    }

    /// … und er muss es dann auch sein, mit Nummer und Name, und zu hören
    async fn titel_waehlen(&self, n: usize, schritt: TonSchritt) -> Erg {
        let namen = self.finger.titelnamen().await;
        let schon = self.finger.lage().await.is_some_and(|l| l.titel == n as i32);
        let getippt = self.titel_druecken(n, if schritt == TonSchritt::Titel3 { 1_300 } else { 90 }).await?;
        soll!(self.zeigt(30, |l| l.titel == n as i32).await);
        // Bis eben kann noch der alte Titel zu hören sein; beim selben Titel noch einmal lässt sich die Zeit nicht messen
        Self::warte(if schon { 1_500 } else { 300 }).await;
        let (ergebnis, zeit) = self.ton(schritt, (!schon).then_some(getippt)).await;
        soll!(Self::klingt(ergebnis));
        soll!(self.bis(10, |s| s.state == "playing").await);
        soll!(self.finger.lage().await.is_some_and(|l| l.titel == n as i32));
        let gewaehlt = namen.get(n).map(|t| t.trim().to_lowercase());
        soll!(self.bis(5, |s| Some(s.track.trim().to_lowercase()) == gewaehlt).await);
        soll!(zeit.is_none_or(|z| z <= TITEL_BIS_TON));
        // Es läuft weiter, auch nach dem ersten Augenblick
        self.laeuft_und_klingt(10, schritt).await
    }

    /// Ein Album von vorn, Player offen. Ergebnis: wie viele Titel es hat
    async fn album_von_vorn(&self, id: &str) -> Result<usize, Aus> {
        self.voraussetzung(id).await?;
        self.player(id).await?;
        soll!(self.zeigt(20, |l| l.titel_anzahl > 0).await);
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        if l.titel != 0 {
            // (die Box macht dort weiter, wo ein Test davor aufhörte)
            self.titel_waehlen(0, TonSchritt::Titel1).await?;
        }
        Ok(l.titel_anzahl)
    }

    /// Titel aus der Liste: vorwärts, weit nach hinten, zurück, denselben noch einmal und aus der Pause heraus
    async fn titel_liste(&self) -> Erg {
        let zahl = self.album_von_vorn(SPOTIFY).await?;
        if zahl < 3 {
            return Err(Aus::GehtNicht);
        }
        self.titel_waehlen(2, TonSchritt::Titel3).await?;
        self.titel_waehlen(zahl.min(6) - 1, TonSchritt::TitelHinten).await?;
        self.titel_waehlen(1, TonSchritt::Titel2).await?;
        self.titel_waehlen(1, TonSchritt::TitelNochmal).await?;
        self.eltern.steuern("toggle", None, None).await;
        soll!(self.bis(8, |s| s.state == "paused").await);
        Self::warte(2_000).await;
        self.titel_waehlen(2, TonSchritt::TitelAusPause).await
    }

    /// Nach jedem Sprung, auch zurück, steht in der Liste noch das Album in seiner Reihenfolge
    async fn titel_reihenfolge(&self) -> Erg {
        let zahl = self.album_von_vorn(SPOTIFY).await?;
        if zahl < 3 {
            return Err(Aus::GehtNicht);
        }
        // (Soloist liefert die Liste in Stücken)
        Self::warte(3_000).await;
        let album = self.finger.titelnamen().await;
        // Wie die Liste abweicht, steht in der Zeile des Berichts (Runde 1 auf der Box meldete nur „anders“):
        // eine leere Zeile im Album
        soll!(album.iter().all(|t| !t.trim().is_empty()));
        for (sprung, n) in [album.len().clamp(1, 6) - 1, 1, 2].into_iter().enumerate() {
            self.titel_antippen(n).await?;
            soll!(self.zeigt(30, |l| l.titel == n as i32).await);
            Self::warte(3_000).await;
            let jetzt = self.finger.titelnamen().await;
            if jetzt != album {
                // (ohne Namen: welcher Sprung, 0 = nach hinten, 1 und 2 = zurück)
                log::warn!("Poweruser: Titelliste nach Sprung {sprung}: {} statt {} Zeilen", jetzt.len(), album.len());
            }
            // kürzer oder länger
            soll!(jetzt.len() == album.len());
            // ein Titel doppelt (der Name des neuen Titels kam zu spät)
            soll!(doppelte(&jetzt) <= doppelte(&album));
            // dieselben Titel, aber verdreht
            soll!(sortiert(&jetzt) == sortiert(&album));
            // sonst anders
            soll!(jetzt == album);
        }
        Ok(())
    }

    /// Spotify spult stumm vor, und das Kind will schon etwas anderes: Das muss dann zu hören sein, so laut wie davor
    async fn vorspulen(&self) -> Erg {
        self.voraussetzung(SPOTIFY2).await?;
        let zahl = self.album_von_vorn(SPOTIFY2).await?;
        let zahl = zahl.min(self.album_von_vorn(SPOTIFY).await?);
        if zahl < 3 {
            return Err(Aus::GehtNicht);
        }
        let laut = self.snap().volume;
        for warten in [300, 1_200] {
            // mitten im Sprung zu einem Titel
            self.player(SPOTIFY).await?;
            self.titel_antippen(2).await?;
            Self::warte(warten).await;
            self.stattdessen(SPOTIFY2, TonSchritt::StattTitel, laut).await?;
            // mitten im Weiterhören; erst muss das Album irgendwo in der Mitte stehen
            self.player(SPOTIFY).await?;
            self.titel_antippen(2).await?;
            soll!(self.zeigt(30, |l| l.titel == 2).await);
            self.laeuft_wirklich(30).await?;
            self.stattdessen(SPOTIFY2, TonSchritt::StattWeiterhoeren, laut).await?;
            self.starte(SPOTIFY).await?;
            Self::warte(warten).await;
            self.stattdessen(SPOTIFY2, TonSchritt::StattWeiterhoeren, laut).await?;
        }
        Ok(())
    }

    async fn stattdessen(&self, id: &str, schritt: TonSchritt, laut: u8) -> Erg {
        self.starte(id).await?;
        soll!(self.bis(30, |s| s.item == id).await);
        self.laeuft_und_klingt(30, schritt).await?;
        let s = self.snap();
        soll!(s.item == id && s.volume == laut);
        Ok(())
    }

    /// Nach einer Weile Stille schläft der Ausgang ein. Jede Quelle muss ihn wecken, egal, was davor lief
    async fn aufwachen(&self) -> Erg {
        let mut da = Vec::new();
        for id in [RADIO, SPOTIFY, PODCAST] {
            if self.voraussetzung(id).await.is_ok() {
                da.push(id);
            }
        }
        if da.is_empty() {
            return Err(Aus::GehtNicht);
        }
        let anfang = self.wuerfel(da.len() as u32) as usize;
        da.rotate_left(anfang);
        self.starte(da[0]).await?;
        self.laeuft_wirklich(45).await?;
        let mut lief = da[0];
        for id in jede_folge(&da) {
            if id == lief {
                // Pause und weiter
                self.eltern.steuern("toggle", None, None).await;
                soll!(self.bis(8, |s| s.state != "playing" && s.state != "loading").await);
                self.stille().await;
                self.eltern.steuern("toggle", None, None).await;
                self.laeuft_und_klingt(45, TonSchritt::NachPause).await?;
            }
            self.eltern.steuern("stop", None, None).await;
            soll!(self.bis(5, |s| s.state.is_empty() || s.state == "idle").await);
            self.stille().await;
            self.starte(id).await?;
            self.laeuft_und_klingt(45, TonSchritt::NachStopp).await?;
            soll!(self.snap().item == id);
            lief = id;
        }
        Ok(())
    }

    async fn stille(&self) {
        Self::warte(if self.config.simulate { 3_000 } else { 16_000 }).await;
    }

    /// Gleich nach dem Hochfahren: Der allererste Ton muss zu hören sein. `ohne_spotify`: Dessen Stelle prüft danach
    /// noch der Neustart-Test
    pub async fn nach_hochfahren(&self, ohne_spotify: bool) -> Erg {
        let mut da = Vec::new();
        for id in [RADIO, SPOTIFY, PODCAST] {
            if !(ohne_spotify && id == SPOTIFY) && self.voraussetzung(id).await.is_ok() {
                da.push(id);
            }
        }
        if da.is_empty() {
            return Err(Aus::GehtNicht);
        }
        let anfang = self.wuerfel(da.len() as u32) as usize;
        da.rotate_left(anfang);
        for id in da {
            self.starte(id).await?;
            self.laeuft_und_klingt(60, TonSchritt::NachHochfahren).await?;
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

    /// Eltern geben einen Künstler für die Suche frei, das Kind tippt seinen Namen: Es sieht alles von ihm, auch
    /// Singles und EPs
    async fn kuenstler_alben(&self) -> Erg {
        if !self.config.spotify.search_file.exists() || !(self.config.simulate || self.internet().await) {
            return Err(Aus::GehtNicht);
        }
        let (status, vorher) = self.eltern.hole("/api/suche").await;
        soll!(status == 200);
        soll!(self.eltern.schicke("/api/suche/settings", &json!({ "display": true, "pool": true })).await.0 == 200);
        let r = self.kuenstler_am_display().await;
        // aufräumen, auch wenn etwas nicht stimmt
        let _ = self.startseite().await;
        for p in self.eltern.hole("/api/suche").await.1["pool"].as_array().into_iter().flatten() {
            if !vorher["pool"].as_array().is_some_and(|l| l.iter().any(|v| v["id"] == p["id"])) {
                self.eltern.schicke("/api/suche/vorrat", &json!({ "action": "remove", "id": p["id"] })).await;
            }
        }
        let alt = json!({ "display": vorher["settings"]["display"], "pool": vorher["settings"]["pool"] });
        soll!(self.eltern.schicke("/api/suche/settings", &alt).await.0 == 200);
        r
    }

    /// Ein Künstler, der auch Singles hat: Nummer, Name, wie viele nur Alben sind, wie viel es insgesamt ist.
    /// Er hat mehr als eine Seite (10), aber nicht so viel, dass Spotify bremst
    async fn kuenstler_mit_singles(&self) -> Result<(String, String, usize, usize), Aus> {
        let (status, v) = self.eltern.schicke("/api/media/search", &json!({ "kind": "spotify", "q": suchwort("spotify"), "only": "artist" })).await;
        soll!(status == 200);
        let alle = v["artists"].as_array().filter(|l| !l.is_empty()).ok_or(Aus::Fehler(line!()))?;
        let ab = self.wuerfel(alle.len() as u32) as usize;
        let mut angesehen = 0;
        for k in alle.iter().cycle().skip(ab).take(alle.len()) {
            let (Some(id), Some(name)) = (k["id"].as_str(), k["name"].as_str()) else { continue };
            if angesehen == 3 || tippbar(name).chars().count() < 3 {
                continue;
            }
            let (status, v) = self.eltern.schicke("/api/spotify/artist", &json!({ "id": id, "from": 0 })).await;
            soll!(status == 200);
            let gesamt = v["total"].as_u64().unwrap_or(0) as usize;
            if !(12..=60).contains(&gesamt) {
                continue;
            }
            angesehen += 1;
            let (status, v) = self.eltern.schicke("/api/spotify/artist", &json!({ "id": id })).await;
            soll!(status == 200);
            let alben = v["albums"].as_array().map_or(0, Vec::len);
            if alben < gesamt {
                return Ok((id.into(), name.into(), alben, gesamt));
            }
        }
        // (Drei Kinderlieder-Künstler ganz ohne Single gibt es kaum: Dann fragt die Box nicht danach)
        Err(if angesehen > 0 { Aus::Fehler(line!()) } else { Aus::GehtNicht })
    }

    async fn kuenstler_am_display(&self) -> Erg {
        let (id, name, nur_alben, gesamt) = self.kuenstler_mit_singles().await?;
        let frei = json!({ "action": "add", "title": name, "source": { "kind": "spotify", "uri": format!("spotify:artist:{id}") } });
        soll!(self.eltern.schicke("/api/suche/vorrat", &frei).await.0 == 200);
        // Die Box liest seine Alben nebenher, je Seite eine Anfrage (und beginnt erst eine Weile nach dem Start)
        let ende = Instant::now() + Duration::from_secs(240);
        let zahl = loop {
            let (_, v) = self.eltern.hole("/api/suche").await;
            let da = v["pool"].as_array().into_iter().flatten().find(|p| p["ident"].as_str().is_some_and(|i| i.ends_with(&format!(":{id}"))));
            let zahl = da.and_then(|p| p["albums"].as_u64()).unwrap_or(0) as usize;
            // (Spotify zählt manches doppelt: vier von fünf genügen)
            if zahl > nur_alben && zahl * 5 >= gesamt * 4 {
                break zahl;
            }
            soll!(Instant::now() < ende);
            Self::warte(2_000).await;
        };
        // Jetzt das Kind: Lupe, Feld, die ersten Buchstaben, sein Bild
        soll!(self.startseite().await);
        soll!(self.zeigt(5, |l| l.suche_an).await);
        Self::warte(500).await;
        self.finger.tippe(122.0, 36.0).await;
        soll!(self.auf(Screen::Search).await);
        Self::warte(400).await;
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        if !l.tasten {
            self.finger.tippe(l.breite / 2.0, 36.0).await;
            soll!(self.zeigt(3, |l| l.tasten).await);
            Self::warte(400).await;
        }
        let text = tippbar(&name);
        for (n, c) in text.chars().enumerate() {
            let (x, y) = taste(&l, c).ok_or(Aus::Fehler(line!()))?;
            self.finger.tippe(x, y).await;
            soll!(self.zeigt(3, |l| l.suchtext == n + 1).await);
        }
        Self::warte(500).await;
        let stelle = self.finger.treffernamen().await.iter().position(|n| *n == name);
        soll!(stelle.is_some());
        // (die Reihe über der Tastatur: ui/app.slint, search-keys)
        let x = 70.0 + 126.0 * stelle.unwrap_or(0) as f32;
        let zu_sehen = x < l.breite - 30.0;
        soll!(zu_sehen);
        self.finger.vergessen();
        self.finger.tippe(x, 138.0).await;
        soll!(self.finger.kam(|c| matches!(c, Command::SearchTap(_))).await);
        soll!(self.zeigt(5, |l| !l.tasten && l.treffer == zahl).await);
        Ok(())
    }
}

/// Buchstaben der Suche am Display (src/ui.rs, search_keyboard)
const TASTEN: [&str; 3] = ["QWERTZUIOPÜ", "ASDFGHJKLÖÄ", "YXCVBNMß"];

/// Der Anfang eines Namens, soweit die Tastatur ihn kann (höchstens fünf Buchstaben)
fn tippbar(name: &str) -> String {
    name.chars().map(|c| if c == 'ß' { c } else { c.to_uppercase().next().unwrap_or(c) }).take_while(|c| TASTEN.iter().any(|r| r.contains(*c))).take(5).collect()
}

/// Mitte einer Taste. Die dritte Reihe hat links und rechts je eine Taste, die anderthalbmal so breit ist
fn taste(l: &Lage, c: char) -> Option<(f32, f32)> {
    let (reihe, n) = TASTEN.iter().enumerate().find_map(|(i, r)| r.chars().position(|t| t == c).map(|n| (i, n)))?;
    let zahl = TASTEN[reihe].chars().count() as f32;
    let (tasten, anteile) = if reihe == 2 { (zahl + 2.0, zahl + 3.0) } else { (zahl, zahl) };
    // (ui/app.slint, Keyboard: Rand 6, Abstand 5, jede Taste mindestens 10, der Rest nach Anteilen)
    let rest = (l.breite - 12.0 - 5.0 * (tasten - 1.0) - 10.0 * tasten) / anteile;
    let vorn = if reihe == 2 { 15.0 + 1.5 * rest } else { 0.0 };
    Some((6.0 + vorn + n as f32 * (15.0 + rest) + (10.0 + rest) / 2.0, l.hoehe - 199.0 + 56.0 * reihe as f32))
}

/// Mitte eines Reiters auf der Startseite, wenn nichts läuft: Sie stehen mittig im Platz zwischen den Knöpfen links
/// („Weiterhören“, Lupe) und dem WLAN-Zeichen (ui/app.slint, tabwrap)
fn reiter_x(l: &Lage, i: usize) -> f32 {
    let links = if l.suche_an { 166.0 } else { 90.0 };
    (links + l.breite - 70.0) / 2.0 + (i as f32 - (l.reiter as f32 - 1.0) / 2.0) * 96.0
}

/// Mitte der Zeile des Titels `n` in der Titelliste, wenn sie so weit gezogen ist (ui/app.slint, rows)
fn zeile_y(n: usize, gezogen: f32) -> f32 {
    184.0 + 66.0 * n as f32 - gezogen
}

/// So weit muss der Finger ziehen, damit eine Zeile bei `y` gut zu treffen ist (None: ist sie schon)
fn wischweg(y: f32) -> Option<f32> {
    match y {
        y if y < 180.0 => Some((250.0 - y).clamp(30.0, 200.0)),
        y if y > 425.0 => Some((350.0 - y).clamp(-200.0, -30.0)),
        _ => None,
    }
}

/// Eine Reihenfolge ab dem ersten, in der jedes einmal nach jedem kommt, auch nach sich selbst
fn jede_folge(da: &[&'static str]) -> Vec<&'static str> {
    let mut offen: Vec<(&str, &'static str)> = da.iter().flat_map(|a| da.iter().map(move |b| (*a, *b))).collect();
    let mut out = Vec::new();
    let mut bei = da[0];
    // (zuerst nach sich selbst, dann reihum, zum ersten zurück erst zuletzt: So bleibt nichts übrig)
    while !offen.is_empty() {
        let rang = |b: &str| if b == bei { 0 } else if b == da[0] { 2 } else { 1 };
        let Some(n) = (0..offen.len()).filter(|n| offen[*n].0 == bei).min_by_key(|n| rang(offen[*n].1)) else { break };
        bei = offen.remove(n).1;
        out.push(bei);
    }
    out
}

/// Wonach die Box sucht: allgemeine Wörter, zu denen es immer etwas für Kinder gibt
/// Wie viele Namen kommen mehrfach vor
fn doppelte(liste: &[String]) -> usize {
    liste.len() - sortiert(liste).into_iter().collect::<std::collections::BTreeSet<_>>().len()
}

fn sortiert(liste: &[String]) -> Vec<&str> {
    let mut v: Vec<&str> = liste.iter().map(String::as_str).collect();
    v.sort_unstable();
    v
}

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

    #[test]
    fn name_auf_der_tastatur() {
        assert_eq!(tippbar("Die Probesinger"), "DIE");
        assert_eq!(tippbar("Grüße"), "GRÜßE");
        assert_eq!(tippbar("Hoppelhase"), "HOPPE");
        assert_eq!(tippbar("3 Freunde"), "");
        let l = Lage { breite: 800.0, hoehe: 480.0, ..Lage::default() };
        let (q, p) = (taste(&l, 'Q').unwrap(), taste(&l, 'Ü').unwrap());
        assert_eq!(q.1, 281.0);
        assert!((q.0 + p.0 - 800.0).abs() < 0.1, "{q:?} {p:?}");
        let (y, s) = (taste(&l, 'Y').unwrap(), taste(&l, 'ß').unwrap());
        assert!((y.0 + s.0 - 800.0).abs() < 0.1 && y.0 > 100.0, "{y:?} {s:?}");
        assert_eq!(taste(&l, '3'), None);
    }

    #[test]
    fn titelliste_wischen() {
        // Titel 3 von 8 läuft: die ersten Zeilen sind zu sehen
        assert_eq!((zeile_y(2, 0.0), wischweg(zeile_y(2, 0.0))), (316.0, None));
        // weiter hinten: nach oben ziehen, bis sie da ist; zurück: nach unten
        assert!(wischweg(zeile_y(7, 0.0)).is_some_and(|w| w < 0.0));
        assert!(wischweg(zeile_y(0, 200.0)).is_some_and(|w| w > 0.0));
        // Es endet immer, auch von ganz unten nach ganz oben
        for (n, mut gezogen) in [(0, 3_000.0), (49, 0.0)] {
            let mut zuege = 0;
            while let Some(w) = wischweg(zeile_y(n, gezogen)) {
                gezogen -= w;
                zuege += 1;
                assert!(zuege < 60);
            }
        }
    }

    #[test]
    fn jede_quelle_nach_jeder() {
        for da in [&["a"][..], &["a", "b"], &["a", "b", "c"]] {
            let folge = jede_folge(da);
            let mut paare = std::collections::HashSet::new();
            let mut bei = da[0];
            for n in &folge {
                paare.insert((bei, *n));
                bei = n;
            }
            assert_eq!((folge.len(), paare.len()), (da.len() * da.len(), da.len() * da.len()), "{folge:?}");
        }
    }
}
