//! Die Tests des Poweruser-Modus. Jeder prüft das, was ein Kind oder Eltern davon hätten: Es kommt Ton, die Seite geht
//! auf, das Gespeicherte ist noch da. Stimmt etwas nicht, steht im Bericht die Zeile dieser Datei.
//!
//! Neue Tests: hier schreiben, Namen in `Test` (diagnose/ereignis.rs) und in `ALLE` eintragen.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::eltern::Eltern;
use super::finger::{Finger, Lage};
use super::hoeren::hoeren;
use super::messung::{self, Urteil};
use crate::config::Config;
use crate::diagnose::ereignis::{Ereignis, MessOffen, MessSchritt, Test, TonErgebnis, TonSchritt};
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
    Test::TitelLang,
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

/// Wie weit `titel_lang` ist
struct Lauf {
    beginn: Instant,
    uri: String,
    /// Was gerade läuft, und wie viele kommende Soloist dazu nennen soll
    jetzt: (String, u32),
    /// Der laufende Eintrag, und der wievielte Start
    id: String,
    nr: u32,
    /// Eine Liste mit rund 40 Liedern, und wie viele es sind
    kurz: Option<(String, u32)>,
    /// Die erste Zeile, an der es nicht stimmte
    fehler: Option<u32>,
    /// So viele Schritte stimmten nicht, waren nur zu spät oder kamen nicht mehr dran
    falsch: u32,
    zu_spaet: u32,
    ausgelassen: u32,
}

impl Default for Lauf {
    fn default() -> Lauf {
        Lauf { beginn: Instant::now(), uri: String::new(), jetzt: (String::new(), 0), id: String::new(), nr: 0, kurz: None, fehler: None, falsch: 0, zu_spaet: 0, ausgelassen: 0 }
    }
}

impl Lauf {
    fn zeit(&self) -> bool {
        self.beginn.elapsed() < LANG_GESAMT
    }
}

/// Was ein Schritt meldet: welches Lied es sein soll (ab 1, 0: ergibt sich erst), und wie lange es bis zum Ton dauerte
struct Da {
    ziel: u32,
    ms: Option<u64>,
    /// Später als die geschätzte Grenze; sonst kann alles gestimmt haben
    zu_spaet: bool,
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
/// Einträge von `titel_lang`. Jeder Start bekommt eine neue Nummer: So beginnt er vorn und nicht beim Weiterhören
const LANG: &str = "test-lang-";
/// Wenn die Suche nichts bringt: lange Playlists von Spotify selbst (ungeprüft: ob es sie noch gibt und wie lang sie sind)
const LANG_FEST: [&str; 2] = ["spotify:playlist:37i9dQZF1DX4UtSsGT1Sbe", "spotify:playlist:37i9dQZF1DX4o1oenSJRJd"];
/// So viele kommende muss Soloist nach dem Start nennen, so lange hat er Zeit
const LANG_KOMMENDE: u32 = 80;
const LANG_START: Duration = Duration::from_secs(35);
/// Länger wartet kein Schritt (Sekunden); im selben Schritt noch später ist es für ein Kind ohnehin kaputt
const LANG_WARTEN: u64 = 45;
/// Danach beginnt kein neuer Schritt mehr
const LANG_GESAMT: Duration = Duration::from_secs(14 * 60);

/// So bald nach dem Tippen in der Titelliste muss etwas zu hören sein. Vorläufig: Der Bericht nennt die gemessenen
/// Zeiten, danach richtet sich der Wert
const TITEL_BIS_TON: Duration = Duration::from_secs(5);
/// … und bei weiten Sprüngen je Lied dazwischen so viel mehr: Soloist springt nur Lied für Lied
const JE_LIED: Duration = Duration::from_millis(250);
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
            Test::TitelLang => self.titel_lang().await,
            Test::Vorspulen => self.vorspulen().await,
            Test::TonMessbar => self.ton_messbar().await,
            Test::Aufwachen => self.aufwachen().await,
            Test::Stopp => self.stopp().await,
            Test::SchnellerWechsel => self.schneller_wechsel().await,
            Test::BeideZugleich => self.beide_zugleich().await,
            Test::Dauerlauf => self.dauerlauf().await,
            Test::SeitenLesen => self.seiten_lesen().await,
            // („Display live“ gibt es nicht mehr; der Name bleibt, damit sich ältere Berichte auswerten lassen)
            Test::DisplayBild => Err(Aus::GehtNicht),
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
                // („Zurück“ der Seite, führt zu den Einstellungen)
                self.finger.tippe(32.0, 35.0).await;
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
        self.player_oeffnen().await
    }

    async fn player_oeffnen(&self) -> Result<f32, Aus> {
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
        self.weiter_antippen(30).await?;
        // (ein paar Sekunden davor ist in Ordnung, von vorn nicht)
        if stelle > 25_000 {
            soll!(self.bis(10, |s| s.position_ms + 20_000 > stelle).await);
        }
        Ok(())
    }

    /// Das Neueste auf der Seite „Weiterhören“ antippen, bis es spielt. Ergebnis: wann getippt wurde
    async fn weiter_antippen(&self, sekunden: u64) -> Result<Instant, Aus> {
        soll!(self.startseite().await);
        Self::warte(800).await;
        self.finger.vergessen();
        self.finger.tippe(46.0, 36.0).await;
        soll!(self.finger.kam(|c| matches!(c, Command::ResumePage)).await);
        soll!(self.zeigt(4, |l| l.seite == Screen::Resume as i32 && l.weiterhoeren > 0).await);
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        Self::warte(500).await;
        self.finger.tippe(l.breite / 2.0, 230.0).await;
        let getippt = Instant::now();
        soll!(self.bis(sekunden, |s| s.state == "playing").await);
        Ok(getippt)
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

    /// QR-Code für die Eltern-App zeigen und wieder schließen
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
            // (die Liste rollt aus; weit weg ist es egal, wo genau sie steht)
            Self::warte(if (-1_000.0..1_600.0).contains(&y) { 900 } else { 250 }).await;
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

    /// Lange Playlists (Rückmeldungen 31.12.2026: Lied 78 führte zu „Lied 21“, Namen verrutschten, lange „Verbinde …“, falscher
    /// Hinweis, ab Lied 100 keine Namen). Jeder Schritt misst zuerst, was Soloist nennt, und prüft dann. Ein Fehler hält nichts
    /// auf: Am Ende stehen alle Zahlen und alle Fehler im Bericht, die erste falsche Zeile beim Test
    async fn titel_lang(&self) -> Erg {
        let befehl = messung::adresse();
        let bereit = self.bis(60, |s| s.spotify != "starting").await && self.snap().spotify == "ready";
        if !bereit || !self.config.simulate && !self.internet().await {
            log::warn!("Poweruser: titel_lang geht nicht, Spotify oder Internet fehlt");
            return Err(Aus::GehtNicht);
        }
        let mut lauf = Lauf::default();
        let r = self.lang_lauf(&mut lauf, befehl).await;
        self.lang_ende().await;
        r?;
        log::info!("Poweruser: titel_lang: {} Schritte falsch, {} nur oder auch zu spät, {} ausgelassen", lauf.falsch, lauf.zu_spaet, lauf.ausgelassen);
        // Nur zu spät: auch rot, aber mit dieser Zeile
        if lauf.fehler.is_none() && lauf.zu_spaet > 0 {
            return Err(Aus::Fehler(line!()));
        }
        lauf.fehler.map_or(Ok(()), |zeile| Err(Aus::Fehler(zeile)))
    }

    async fn lang_ende(&self) {
        messung::beenden();
        // (die Adresse bleibt nicht in der Bibliothek)
        self.lang_eintrag(0, None).await;
    }

    /// `titel_lang` hört mittendrin auf: Der Schritt, der gerade lief, steht trotzdem im Bericht
    pub async fn lang_unterbrochen(&self) {
        if let Some((schritt, ziel)) = messung::unfertig() {
            self.lang_melden(schritt, ziel, Urteil { offen: Some(MessOffen::Unterbrochen), ..Urteil::default() }).await;
        }
        self.lang_ende().await;
    }

    async fn lang_lauf(&self, lauf: &mut Lauf, befehl: Option<String>) -> Erg {
        self.lang_auswahl(lauf, befehl).await?;
        // Zurück auf 5 schon nach 21: Dahinter zählte dev-0.0.24 falsch und kam dort nicht mehr an
        for ziel in [10, 21, 5, 22, 38, 78, 101, 120, 22, 5] {
            self.lang_schritt(lauf, MessSchritt::Sprung, ziel).await;
        }
        for schritt in [
            MessSchritt::Doppelt,
            MessSchritt::AusPause,
            MessSchritt::Weiterhoeren,
            MessSchritt::KleinerPlayer,
            MessSchritt::Weiterdruecken,
            MessSchritt::ZufallAn,
            MessSchritt::ZufallTitel,
            MessSchritt::ZufallAus,
            MessSchritt::NachZufall,
        ] {
            self.lang_schritt(lauf, schritt, 0).await;
        }
        // Dieselbe Playlist von vorn: Zählt Soloist die vorigen neu?
        self.eltern.steuern("stop", None, None).await;
        self.bis(5, |s| s.state.is_empty() || s.state == "idle").await;
        lauf.nr += 1;
        let uri = lauf.uri.clone();
        messung::schritt(MessSchritt::Neustart, 1);
        let ms = self.lang_start(lauf, &uri, LANG_KOMMENDE).await;
        self.lang_melden(MessSchritt::Neustart, 1, Urteil { ms, ..Urteil::default() }).await;
        // Rund 40 Lieder (Rückmeldung 31.12.2026: Lied 38 einer kurzen Liste kam nicht)
        if let Some((uri, lieder)) = lauf.kurz.clone().filter(|_| lauf.zeit()) {
            lauf.nr += 1;
            messung::beginnen(MessSchritt::AuswahlKurz, 1);
            // (ein paar können hier nicht spielbar sein)
            let ms = self.lang_start(lauf, &uri, lieder.saturating_sub(5)).await;
            self.lang_melden(MessSchritt::AuswahlKurz, 1, Urteil { ms, ..Urteil::default() }).await;
            messung::anfang_vorbei();
            for ziel in [22, lieder.min(38), 5] {
                self.lang_schritt(lauf, MessSchritt::KurzeListe, ziel).await;
            }
        } else {
            log::warn!("Poweruser: titel_lang ohne die kurze Liste");
        }
        Ok(())
    }

    /// Eine Playlist, von der Soloist genug kommende Lieder nennt, und eine Liste mit rund 40. Die lange läuft danach
    async fn lang_auswahl(&self, lauf: &mut Lauf, befehl: Option<String>) -> Erg {
        let mut kandidaten: Vec<(MessSchritt, String)> = befehl.into_iter().map(|u| (MessSchritt::AuswahlBefehl, u)).collect();
        let mut fest = LANG_FEST.iter();
        if self.config.simulate {
            if crate::sim::soloist_ersatz().is_none() {
                return Err(Aus::GehtNicht);
            }
            for (uri, zahl) in [("Lang142", 142), ("Lang45", 45)] {
                // Was sonst die öffentliche Seite nennt: die Zahl und die ersten 100 Namen
                let namen = (1..=zahl.min(100)).map(|n| format!("Stück {n}")).collect();
                let lang = crate::titel::Lang { anzahl: zahl, namen, geprueft: crate::state::now_secs(), ..Default::default() };
                crate::titel::lange_merken(&self.config.cache_dir, uri, &lang);
            }
            kandidaten.push((MessSchritt::AuswahlSuche, "spotify:playlist:Lang142".into()));
            lauf.kurz = Some(("spotify:playlist:Lang45".into(), 45));
        } else {
            // Zwei Anfragen, keine Wiederholung. Die Zahl der Lieder sagt Spotify bei Playlists vielleicht nicht: Dann entscheidet
            // der Start
            let suchen = |only: &'static str| async move { self.eltern.schicke("/api/media/search", &json!({ "kind": "spotify", "q": "Kinderlieder Hits", "only": only })).await.1 };
            let v = suchen("playlist").await;
            let mut da: Vec<&Value> = v["playlists"].as_array().into_iter().flatten().filter(|p| p["tracks"].as_u64().is_none_or(|n| n == 0 || (125..=400).contains(&n))).collect();
            da.sort_by_key(|p| p["tracks"].as_u64().unwrap_or(0) == 0);
            log::info!("Poweruser: titel_lang, Suche: {} Playlists, {} kommen in Frage", v["playlists"].as_array().map_or(0, Vec::len), da.len());
            kandidaten.extend(da.iter().filter_map(|p| p["id"].as_str()).take(3).map(|id| (MessSchritt::AuswahlSuche, format!("spotify:playlist:{id}"))));
            let kurz = |v: &Value, art: &str, ab: u64| {
                let l = v[format!("{art}s")].as_array()?.iter().find(|p| p["tracks"].as_u64().is_some_and(|n| (ab..=60).contains(&n)))?;
                Some((format!("spotify:{art}:{}", l["id"].as_str()?), l["tracks"].as_u64()? as u32))
            };
            lauf.kurz = kurz(&v, "playlist", 40);
            if lauf.kurz.is_none() {
                // (ein langes Album tut es auch)
                let v = suchen("album").await;
                lauf.kurz = kurz(&v, "album", 38).or_else(|| kurz(&v, "album", 24));
            }
        }
        while lauf.nr < 6 {
            if kandidaten.is_empty() {
                let Some(uri) = fest.next() else { break };
                kandidaten.push((MessSchritt::AuswahlFest, uri.to_string()));
            }
            let (woher, uri) = kandidaten.remove(0);
            lauf.nr += 1;
            messung::beginnen(woher, lauf.nr);
            let ms = self.lang_start(lauf, &uri, LANG_KOMMENDE).await;
            let genug = messung::kommende() >= LANG_KOMMENDE;
            self.lang_melden(woher, lauf.nr, Urteil { ms, ..Urteil::default() }).await;
            if genug {
                lauf.uri = uri;
                messung::anfang_vorbei();
                return Ok(());
            }
        }
        log::warn!("Poweruser: titel_lang geht nicht, keine von {} Playlists hat genug Lieder", lauf.nr);
        Err(Aus::GehtNicht)
    }

    /// Den Eintrag des Tests anlegen, statt des vorigen (`uri` None: nur wegräumen)
    async fn lang_eintrag(&self, nr: u32, uri: Option<&str>) -> String {
        let (_, v) = self.eltern.hole("/api/media").await;
        let id = format!("{LANG}{:08x}-{nr}", self.saat);
        let mut items: Vec<Value> = v["items"].as_array().into_iter().flatten().filter(|i| !i["id"].as_str().is_some_and(|i| i.starts_with(LANG))).cloned().collect();
        if let Some(uri) = uri {
            items.push(json!({ "id": id, "artist": "", "title": "Test-Playlist", "category": "music", "cover": "", "source": { "kind": "spotify", "uri": uri } }));
        }
        self.eltern.lege("/api/media", &json!({ "items": items })).await;
        Self::warte(1_500).await;
        id
    }

    /// Von vorn starten, warten, bis Soloist so viele kommende nennt, und den Player öffnen. Ergebnis: wie lange es bis „spielt“ dauerte
    async fn lang_start(&self, lauf: &mut Lauf, uri: &str, kommende: u32) -> Option<u64> {
        self.finger.hinweis_schliessen().await;
        lauf.jetzt = (uri.to_string(), kommende);
        lauf.id = self.lang_eintrag(lauf.nr, Some(uri)).await;
        let beginn = Instant::now();
        self.eltern.steuern("play", None, Some(&lauf.id)).await;
        Self::warte(500).await;
        let mut spielt = None;
        while beginn.elapsed() < LANG_START {
            if self.snap().state == "playing" {
                spielt.get_or_insert(beginn.elapsed().as_millis() as u64);
                if messung::ruhig(Duration::from_secs(4)) && messung::kommende() >= kommende {
                    break;
                }
            } else {
                spielt = None;
            }
            Self::warte(250).await;
        }
        if spielt.is_some() && self.player_oeffnen().await.is_err() {
            log::warn!("Poweruser: titel_lang, der Player ging nicht auf");
        }
        spielt
    }

    async fn lang_melden(&self, schritt: MessSchritt, ziel: u32, urteil: Urteil) {
        let l = self.finger.lage().await.unwrap_or_default();
        messung::melden(schritt, ziel, urteil, (l.titel + 1).max(0) as u32, l.hinweis);
    }

    /// Ein Schritt: tun, prüfen, Zahlen und Zeile melden. Danach geht es auf jeden Fall weiter
    async fn lang_schritt(&self, lauf: &mut Lauf, schritt: MessSchritt, ziel: u32) {
        if !lauf.zeit() {
            log::warn!("Poweruser: titel_lang, keine Zeit mehr für {schritt:?} {ziel}");
            // (nicht geprüft ist nicht bestanden)
            lauf.fehler.get_or_insert(line!());
            lauf.ausgelassen += 1;
            messung::schritt(schritt, ziel);
            self.lang_melden(schritt, ziel, Urteil { offen: Some(MessOffen::Ausgelassen), ..Urteil::default() }).await;
            return;
        }
        // Was der Schritt davor hinterließ: Hinweis, Pause, andere Seite
        self.finger.hinweis_schliessen().await;
        if self.snap().state != "playing" {
            self.eltern.steuern("play", None, Some(&lauf.id)).await;
            self.bis(LANG_WARTEN, |s| s.state == "playing").await;
        }
        let _ = self.player_oeffnen().await;
        messung::schritt(schritt, ziel);
        let mut da = Da { ziel, ms: None, zu_spaet: false };
        let r = self.lang_tun(schritt, &mut da).await;
        let zeile = if let Err(Aus::Fehler(z)) = r { Some(z) } else { None };
        if let Some(z) = zeile {
            lauf.fehler.get_or_insert(z);
            lauf.falsch += 1;
        }
        lauf.zu_spaet += u32::from(da.zu_spaet);
        self.lang_melden(schritt, da.ziel, Urteil { zeile, zu_spaet: da.zu_spaet, offen: None, ms: da.ms }).await;
        // Von vorn, damit ein Fehler nicht die nächsten Schritte mitreißt
        if zeile.is_some() && lauf.zeit() {
            lauf.nr += 1;
            let (uri, kommende) = lauf.jetzt.clone();
            self.lang_start(lauf, &uri, kommende).await;
            messung::mischt(self.finger.lage().await.is_some_and(|l| l.zufall));
        }
    }

    async fn lang_tun(&self, schritt: MessSchritt, da: &mut Da) -> Erg {
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        soll!(l.seite == Screen::Player as i32);
        let cx = (384.0 + l.breite - 30.0) / 2.0;
        let bei = l.titel.max(0) as usize;
        let alt = self.finger.titelnamen().await;
        match schritt {
            MessSchritt::Sprung | MessSchritt::KurzeListe => {
                let n = da.ziel as usize - 1;
                let getippt = self.titel_antippen(n).await?;
                let wie = if n < bei { TonSchritt::LangZurueck } else { TonSchritt::LangVor };
                self.lang_angekommen(n, n.abs_diff(bei), getippt, wie, &alt, da).await
            }
            // Zwei Lieder schnell hintereinander: Das zweite zählt
            MessSchritt::Doppelt => {
                self.titel_antippen(37).await?;
                let gezogen = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?.titel_gezogen;
                let n = if wischweg(zeile_y(38, gezogen)).is_none() { 38 } else { 36 };
                da.ziel = n as u32 + 1;
                soll!(wischweg(zeile_y(n, gezogen)).is_none());
                self.finger.tippe(216.0 + (l.breite - 252.0) / 2.0, zeile_y(n, gezogen)).await;
                let getippt = Instant::now();
                soll!(self.finger.kam(|c| matches!(c, Command::Track(i) if *i == n)).await);
                self.lang_angekommen(n, n.abs_diff(bei), getippt, TonSchritt::LangDoppelt, &alt, da).await
            }
            MessSchritt::AusPause => {
                da.ziel = 78;
                self.eltern.steuern("toggle", None, None).await;
                soll!(self.bis(8, |s| s.state == "paused").await);
                Self::warte(2_000).await;
                let getippt = self.titel_antippen(77).await?;
                self.lang_angekommen(77, bei.abs_diff(77), getippt, TonSchritt::LangAusPause, &alt, da).await
            }
            // Hinter Lied 21 aufhören; „Weiterhören“ muss genau dort weitermachen
            MessSchritt::Weiterhoeren => {
                let bei = if bei > 20 {
                    bei
                } else {
                    // (nach einem Fehler davor beginnt es vorn)
                    da.ziel = 38;
                    let getippt = self.titel_antippen(37).await?;
                    self.lang_angekommen(37, bei.abs_diff(37), getippt, TonSchritt::LangVor, &alt, da).await?;
                    37
                };
                da.ziel = bei as u32 + 1;
                let davor = self.snap().track;
                self.eltern.steuern("stop", None, None).await;
                soll!(self.bis(5, |s| s.state.is_empty() || s.state == "idle").await);
                let getippt = self.weiter_antippen(LANG_WARTEN).await?;
                soll!(self.auf(Screen::Player).await);
                self.lang_angekommen(bei, bei, getippt, TonSchritt::LangWeiterhoeren, &alt, da).await?;
                soll!(self.snap().track == davor);
                Ok(())
            }
            // Weit springen und gleich zur Startseite: Oben im kleinen Player steht „Verbinde …“, aber nicht für immer
            MessSchritt::KleinerPlayer => {
                da.ziel = 22;
                let getippt = self.titel_antippen(21).await?;
                soll!(self.startseite().await);
                soll!(self.zeigt(3, |l| l.spielt).await);
                let grenze = (TITEL_BIS_TON + JE_LIED * bei.abs_diff(21) as u32).as_secs() + 2;
                // er bleibt auf „Verbinde …“ oder „Pause“ stehen
                soll!(self.zeigt(grenze, |l| l.zustand == 0).await);
                Self::warte(1_500).await;
                // es spielt, und er sagt etwas anderes, oder er nennt ein anderes Lied
                soll!(self.snap().state == "playing" && self.finger.lage().await.is_some_and(|l| l.zustand == 0));
                soll!(self.finger.spielt_titel().await.trim() == self.snap().track.trim());
                self.player_oeffnen().await?;
                self.lang_angekommen(21, bei.abs_diff(21), getippt, TonSchritt::LangVor, &alt, da).await
            }
            // „Weiter“ ganz oft schnell hintereinander (30.12.2026: Danach reagierte die Box 19 Sekunden nicht)
            MessSchritt::Weiterdruecken => {
                self.liste_schliessen().await?;
                self.finger.vergessen();
                let getippt = Instant::now();
                for _ in 0..12 {
                    self.finger.tippe(cx + 76.0, 348.0).await;
                    Self::warte(200).await;
                }
                soll!(self.finger.kam(|c| matches!(c, Command::Next)).await);
                // Display und Eltern-App antworten weiter
                for _ in 0..10 {
                    let t = Instant::now();
                    soll!(self.finger.lage().await.is_some() && self.eltern.hole("/api/state").await.0 == 200);
                    soll!(t.elapsed() < Duration::from_secs(3));
                    Self::warte(500).await;
                }
                soll!(self.bis(LANG_WARTEN, |s| s.state == "playing").await);
                for _ in 0..40 {
                    if messung::ruhig(Duration::from_secs(3)) {
                        break;
                    }
                    Self::warte(500).await;
                }
                // (wie viele der zwölf zählen, sagt die Messung; die angezeigte Nummer muss stimmen)
                let n = self.finger.lage().await.map_or(0, |l| l.titel.max(0) as usize);
                da.ziel = n as u32 + 1;
                soll!(n > bei);
                let r = self.lang_angekommen(n, 12, getippt, TonSchritt::LangVor, &alt, da).await;
                // (seit dem ersten Tippen verging Zeit mit Tippen und Nachsehen: Das misst keinen Sprung)
                (da.ms, da.zu_spaet) = (None, false);
                r
            }
            // „Zufall“ an: Das Lied läuft weiter
            MessSchritt::ZufallAn => {
                da.ziel = l.titel as u32 + 1;
                let davor = self.snap().track;
                self.zufall_druecken(cx, true).await?;
                self.laeuft_und_klingt(15, TonSchritt::LangZufall).await?;
                soll!(self.snap().track == davor);
                Ok(())
            }
            // … ein Lied aus der gemischten Liste: Es zählt der Name in der Zeile
            MessSchritt::ZufallTitel => {
                if !l.zufall {
                    self.zufall_druecken(cx, true).await?;
                }
                let l = self.liste_oeffnen().await?;
                let namen = self.finger.titelnamen().await;
                let n = (l.titel.max(0) as usize + 4).min(namen.len().saturating_sub(1));
                da.ziel = 0;
                let getippt = self.titel_antippen(n).await?;
                let gewaehlt = namen.get(n).cloned().unwrap_or_default();
                // Das Lied aus der Zeile kam nicht
                soll!(self.bis(LANG_WARTEN, |s| s.state == "playing" && (namenlos(&gewaehlt) || crate::titel::gleicher_name(gewaehlt.trim(), s.track.trim()))).await);
                let (ergebnis, zeit) = self.ton(TonSchritt::LangZufall, Some(getippt)).await;
                da.ms = zeit.map(|z| z.as_millis() as u64);
                soll!(Self::klingt(ergebnis));
                soll!(!self.finger.lage().await.is_some_and(|l| l.hinweis));
                self.laeuft_und_klingt(10, TonSchritt::LangZufall).await
            }
            // … und aus: Das Lied steht wieder an seinem Platz in der Playlist
            MessSchritt::ZufallAus => {
                if !l.zufall {
                    self.zufall_druecken(cx, true).await?;
                }
                let davor = self.snap().track;
                self.zufall_druecken(cx, false).await?;
                self.laeuft_und_klingt(15, TonSchritt::LangZufall).await?;
                soll!(self.snap().track == davor);
                da.ziel = messung::laeuft().unwrap_or(0);
                soll!(da.ziel == 0 || self.finger.lage().await.is_some_and(|l| l.titel + 1 == da.ziel as i32));
                Ok(())
            }
            MessSchritt::NachZufall => {
                da.ziel = 38;
                // (nach einem Fehler davor kann „Zufall“ noch an sein)
                let alt = if l.zufall {
                    self.zufall_druecken(cx, false).await?;
                    self.finger.titelnamen().await
                } else {
                    alt
                };
                let getippt = self.titel_antippen(37).await?;
                self.lang_angekommen(37, bei.abs_diff(37), getippt, TonSchritt::LangZufall, &alt, da).await
            }
            MessSchritt::AuswahlBefehl | MessSchritt::AuswahlSuche | MessSchritt::AuswahlFest | MessSchritt::AuswahlKurz | MessSchritt::Neustart => Ok(()),
        }
    }

    async fn liste_schliessen(&self) -> Erg {
        if self.finger.lage().await.is_some_and(|l| l.titelliste) {
            self.finger.tippe(116.0, 340.0).await;
            soll!(self.zeigt(3, |l| !l.titelliste).await);
            Self::warte(300).await;
        }
        Ok(())
    }

    async fn zufall_druecken(&self, cx: f32, an: bool) -> Erg {
        self.liste_schliessen().await?;
        self.finger.vergessen();
        if an {
            messung::mischt(true);
        }
        self.finger.tippe(cx, 422.0).await;
        soll!(self.finger.kam(|c| matches!(c, Command::Shuffle)).await);
        soll!(self.zeigt(3, |l| l.zufall == an).await);
        // (so lange kann bei Soloist noch der alte Stand gelten)
        Self::warte(4_000).await;
        if !an {
            messung::mischt(false);
        }
        Ok(())
    }

    /// Warten, bis Lied `n` spielt oder die Box am Display etwas sagt. (Gleich nach dem Tippen spielt noch das alte)
    async fn spielt_oder_hinweis(&self, n: usize) -> bool {
        let (beginn, mut schon) = (Instant::now(), false);
        while beginn.elapsed() < Duration::from_secs(LANG_WARTEN) {
            // (die Nummer steht schon beim Vorspulen da: Der Zustand zählt danach, und zweimal)
            let l = self.finger.lage().await;
            let da = l.as_ref().is_some_and(|l| l.titel == n as i32) && self.snap().state == "playing";
            if l.is_some_and(|l| l.hinweis) || da && schon {
                return true;
            }
            schon = da;
            Self::warte(150).await;
        }
        false
    }

    /// Richtiges Lied, richtige Nummer, zu hören, kein Hinweis, die Liste wie davor (`alt`). `weit`: so viele Lieder
    async fn lang_angekommen(&self, n: usize, weit: usize, getippt: Instant, schritt: TonSchritt, alt: &[String], da: &mut Da) -> Erg {
        // Es kam nicht an, und die Box sagt auch nichts
        soll!(self.spielt_oder_hinweis(n).await);
        // Die Box sagt, dass das Lied nicht kam
        soll!(!self.finger.lage().await.is_some_and(|l| l.hinweis));
        let (ergebnis, zeit) = self.ton(schritt, Some(getippt)).await;
        da.ms = zeit.map(|z| z.as_millis() as u64);
        soll!(Self::klingt(ergebnis));
        // (die Warteschlange kommt etwas nach dem Lied)
        Self::warte(2_000).await;
        let l = self.finger.lage().await.ok_or(Aus::Fehler(line!()))?;
        // Es spielt ein anderes Lied als das gewählte: nach der Reihenfolge, in der Soloist die Playlist am Anfang nannte
        soll!(messung::laeuft().is_none_or(|w| w as usize == n + 1));
        // es spielt, aber die Box sagt, dass etwas nicht ging
        soll!(!l.hinweis);
        // falsche Nummer
        soll!(l.titel == n as i32);
        let jetzt = self.finger.titelnamen().await;
        let laeuft = self.snap().track;
        // Der Name in der Zeile war ein anderer als der, der jetzt spielt
        soll!(alt.get(n).filter(|t| !namenlos(t)).is_none_or(|t| crate::titel::gleicher_name(t.trim(), laeuft.trim())));
        // In der Zeile des laufenden Lieds steht ein anderer Name
        soll!(jetzt.get(n).is_some_and(|t| crate::titel::gleicher_name(t.trim(), laeuft.trim())));
        // Die Liste ist kürzer oder länger geworden (nach „Zufall“ kennt Soloist erst wieder wenige: Da darf sie wachsen)
        soll!(jetzt.len() == alt.len() || schritt == TonSchritt::LangZufall && jetzt.len() > alt.len());
        // … oder verdreht
        soll!(liste_haelt(alt, &jetzt[..alt.len()]));
        // Die nächsten Lieder haben noch immer keinen Namen (Rückmeldung 31.12.2026: ab 100)
        soll!(jetzt.iter().skip(n).take(10).all(|t| !namenlos(t)));
        // (eine geschätzte Grenze: Das steht für sich im Bericht und zählt nicht als falsches Lied)
        da.zu_spaet = zeit.is_some_and(|z| z > TITEL_BIS_TON + JE_LIED * weit as u32);
        // Es läuft weiter, auch nach dem ersten Augenblick, und es bleibt dabei
        self.laeuft_und_klingt(10, schritt).await?;
        soll!(self.finger.lage().await.is_some_and(|l| l.titel == n as i32 && !l.hinweis));
        soll!(self.snap().track == laeuft);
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

    // ------------------------------------------------------------------------------------------ Eltern-App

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
        for pfad in ["/api/state", "/api/media", "/api/settings", "/api/wifi", "/api/backup", "/api/diagnose", "/api/logs", "/api/sessions", "/api/poweruser"] {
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

    /// Ein Künstler, der auch Singles hat: Nummer und Name.
    /// Er hat mehr als eine Seite (10), aber nicht so viel, dass Spotify bremst
    async fn kuenstler_mit_singles(&self) -> Result<(String, String), Aus> {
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
            // (Spotify nennt erst die Alben, dann die Singles: Sie stehen auf der letzten Seite)
            let (status, v) = self.eltern.schicke("/api/spotify/artist", &json!({ "id": id, "from": (gesamt - 1) / 10 * 10 })).await;
            soll!(status == 200);
            if v["albums"].as_array().is_some_and(|l| l.iter().any(|a| a["single"] == true)) {
                return Ok((id.into(), name.into()));
            }
        }
        // (Drei Kinderlieder-Künstler ganz ohne Single gibt es kaum: Dann fragt die Box nicht danach)
        Err(if angesehen > 0 { Aus::Fehler(line!()) } else { Aus::GehtNicht })
    }

    async fn kuenstler_am_display(&self) -> Erg {
        let (id, name) = self.kuenstler_mit_singles().await?;
        let frei = json!({ "action": "add", "title": name, "source": { "kind": "spotify", "uri": format!("spotify:artist:{id}") } });
        soll!(self.eltern.schicke("/api/suche/vorrat", &frei).await.0 == 200);
        // Die Box liest seine Alben nebenher, zuerst nur die erste Seite (und beginnt erst eine Weile nach dem Start)
        let ende = Instant::now() + Duration::from_secs(240);
        let zahl = loop {
            let (_, v) = self.eltern.hole("/api/suche").await;
            let da = v["pool"].as_array().into_iter().flatten().find(|p| p["ident"].as_str().is_some_and(|i| i.ends_with(&format!(":{id}"))));
            let zahl = da.and_then(|p| p["albums"].as_u64()).unwrap_or(0) as usize;
            // (Spotify nennt manches doppelt)
            if zahl >= 8 {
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
        soll!(self.finger.kam(|c| matches!(c, Command::SearchTap(..))).await);
        soll!(self.zeigt(5, |l| !l.tasten && l.treffer >= zahl).await);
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

/// Eine Zeile, deren Namen noch niemand genannt hat (src/app.rs, `ohne_namen`)
fn namenlos(name: &str) -> bool {
    name.trim().is_empty() || name.ends_with("(Name kommt noch)")
}

/// Jedes Lied, das schon einen Namen hatte, steht noch an seinem Platz (andere Schreibweise zählt nicht; neue Namen dürfen
/// dazukommen)
fn liste_haelt(alt: &[String], neu: &[String]) -> bool {
    alt.len() == neu.len() && alt.iter().zip(neu).all(|(a, n)| namenlos(a) || crate::titel::gleicher_name(a.trim(), n.trim()))
}

/// Wie viele Namen kommen mehrfach vor
fn doppelte(liste: &[String]) -> usize {
    liste.len() - sortiert(liste).into_iter().collect::<std::collections::BTreeSet<_>>().len()
}

fn sortiert(liste: &[String]) -> Vec<&str> {
    let mut v: Vec<&str> = liste.iter().map(String::as_str).collect();
    v.sort_unstable();
    v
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
    fn lange_liste_haelt_ihre_plaetze() {
        let l = |t: &[&str]| t.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        let alt = l(&["Eins", "Zwei", "Lied 3 (Name kommt noch)"]);
        assert!(liste_haelt(&alt, &alt));
        assert!(liste_haelt(&alt, &l(&["Eins", "Zwei - Remastered", "Drei"])), "neuer Name, andere Schreibweise");
        assert!(!liste_haelt(&alt, &l(&["Zwei", "Eins", "Drei"])), "verdreht");
        assert!(!liste_haelt(&alt, &l(&["Eins", "Lied 2 (Name kommt noch)", "Drei"])), "Name wieder weg");
        assert!(!liste_haelt(&alt, &l(&["Eins", "Zwei"])), "kürzer");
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
