//! Befund-Regeln: erkennen aus dem Ablauf, dass etwas hakt, und vermuten die Ursache.
//!
//! Reine Logik ohne Uhr und ohne Dateien (die Zeit kommt als Zahl herein), damit sie sich testen lässt.

use std::collections::VecDeque;

use super::ereignis::{AbsageGrund, AnmeldungWie, Befund, Dienst, DienstFehlerArt, Ereignis, Geraet, Grund, Massnahme, Quelle, Sicher, SoloistStatus, SpotifyZ, UpdateErgebnis, Ursache, WlanErgebnis, Zustand};

/// Ein Stopp innerhalb dieser Zeit nach einer Bedienung oder einem bekannten Grund ist erwartet
const ERWARTET_MS: u64 = 5_000;
/// Kürzere Stille mitten im Titel bemerkt niemand; gleich nach einer Bedienung (Vorspulen, anderer Titel) lädt es immer kurz
const STOCKT_MS: u64 = 500;
const STOCKT_BEDIENT_MS: u64 = 3_000;
/// Eine Bedienung, die länger her ist, hat mit der Stille nichts zu tun
const DAVOR_MS: u64 = 10 * 60_000;
/// So viele je Stunde kommen in die Datei (bei schlechtem Netz stockt es sonst ohne Ende)
const STOCKT_JE_STUNDE: usize = 60;
/// So lange wartet die Regel auf einen nachträglich gemeldeten Grund
const STOPP_PRUEFEN_MS: u64 = 3_000;
/// Wiedergabe angefordert, aber nach so langer Zeit läuft nichts
const START_MAX_MS: u64 = 15_000;
/// Tongerät still, obwohl die Wiedergabe läuft
const STUMM_MS: u64 = 12_000;
/// Selbstheilung gilt als gescheitert, wenn nach so langer Zeit nichts läuft
const HEILUNG_MAX_MS: u64 = 60_000;
/// So viele Ereignisse bleiben für die Ursachensuche im Speicher
const MERKEN: usize = 200;
/// So oft muss ein Dienst in dieser Zeit versagen, damit es ein Befund ist (einmal kann immer etwas haken)
const DIENST_ANZAHL: usize = 3;
const DIENST_ZEIT_MS: u64 = 30 * 60_000;
/// So oft muss ein Kind in dieser Zeit aus demselben Grund nicht weiterkommen, damit es ein Befund ist. Schnelles
/// Tippen hintereinander ist ein Versuch
pub const ABSAGE_ANZAHL: usize = 3;
pub const ABSAGE_ZEIT_MS: u64 = 60 * 60_000;
pub const ABSAGE_VERSUCH_MS: u64 = 10_000;
/// So lange nach dem Vermerk „beendet“ gehört das Ende von mpv und Soloist zum Ausschalten
const AUSSCHALTEN_MS: u64 = 60_000;
/// Damit beendet das System Programme beim Ausschalten (ein Absturz hat ein anderes Signal)
const SIGTERM: i32 = 15;
/// Gleicher Befund innerhalb dieser Zeit: nur zählen
pub const WIEDERHOLT_MS: u64 = 60_000;

/// Was die Regeln brauchen, aber nicht in die Datei kommt
#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    /// Der Abspieler meldet einen neuen Status
    Status { laeuft: bool, quelle: Option<Quelle> },
    /// Bedient (Display, Eltern-App, Home Assistant) oder ein bekannter Grund (Schlaftimer, Spielzeit, …)
    Bedient(Grund),
    /// Soloist hat auf einen Befehl geantwortet
    SpotifyAntwort,
    SpotifyZustand(SpotifyZ),
    StartAbgebrochen,
}

/// Mitten im Titel ist es still
#[derive(Debug, Clone, Copy)]
struct Stille {
    ab: u64,
    quelle: Quelle,
    /// Bedienung davor (Zeit, Grund)
    bedient: Option<(u64, Grund)>,
    ohne_netz: bool,
    ausgang_neu: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Neu {
    pub b: Befund,
    pub ursache: Ursache,
    pub sicher: Sicher,
    pub quelle: Option<Quelle>,
    pub vorher_ab_t: u64,
}

#[derive(Debug, Default)]
pub struct Beobachter {
    /// Die letzten Ereignisse (Zeit, Ereignis)
    letzte: VecDeque<(u64, Ereignis)>,
    angefordert: Option<(u64, Quelle)>,
    laeuft: Option<(u64, Quelle)>,
    /// Zuletzt bedient oder bekannter Grund (Zeit, Grund)
    bedient: Option<(u64, Grund)>,
    stopp_kandidat: Option<(u64, Quelle)>,
    stille: Option<Stille>,
    /// Gleich nach einer Bedienung verstummt: Stockt es, oder war es so gewollt?
    stille_bedient: Option<Stille>,
    stockungen: VecDeque<u64>,
    /// Spotify hielt am Ende des letzten Titels an (seit)
    am_schluss: Option<u64>,
    ausgang_seit: Option<u64>,
    ws_kandidat: Option<u64>,
    stumm_seit: Option<u64>,
    stumm_gemeldet: bool,
    /// Soloist: läuft seit, WebSocket-Adresse schon da
    soloist_start: Option<u64>,
    soloist_adresse: bool,
    neustart_gewollt: Option<u64>,
    /// Die Box schaltet aus oder startet neu (seit)
    beendet: Option<u64>,
    spotify: SpotifyZ,
    /// Selbstheilung, deren Erfolg noch offen ist
    heilung: Option<(u64, Befund, Massnahme)>,
    dienste: Vec<(u64, Dienst)>,
    absagen: Vec<(u64, AbsageGrund)>,
    anzeige_gemeldet: bool,
    /// Der Stillstand der Oberfläche ist schon gemeldet, während er andauerte
    ui_steht: bool,
    /// Der Lauf davor endete im Stillstand
    stand_beim_ende: bool,
    /// Der Zustand wurde schon einmal gemessen (vorher sagt „kein WLAN“ nichts)
    pub gemessen: bool,
}

/// Was die Regeln zurückgeben: neue Befunde und Ereignisse, die sie selbst schreiben
#[derive(Debug, Default, PartialEq)]
pub struct Ergebnis {
    pub befunde: Vec<Neu>,
    pub ereignisse: Vec<Ereignis>,
}

impl Beobachter {
    pub fn spotify(&self) -> SpotifyZ {
        self.spotify
    }

    pub fn wiedergabe(&self) -> Option<Quelle> {
        self.laeuft.map(|(_, q)| q)
    }

    /// Ein Ereignis wurde aufgezeichnet
    pub fn ereignis(&mut self, t: u64, e: &Ereignis, z: &Zustand) -> Ergebnis {
        self.letzte.push_back((t, e.clone()));
        while self.letzte.len() > MERKEN {
            self.letzte.pop_front();
        }
        let mut r = Ergebnis::default();
        match e {
            Ereignis::WiedergabeAngefordert { quelle } => {
                self.angefordert = Some((t, *quelle));
                self.stopp_kandidat = None;
                (self.stille, self.stille_bedient, self.am_schluss) = (None, None, None);
            }
            Ereignis::WiedergabeFehler { quelle, .. } => {
                self.angefordert = None;
                self.melde(&mut r, Befund::WiedergabeFehler, Some(*quelle), t, z);
            }
            Ereignis::LiedFalsch { .. } => self.melde(&mut r, Befund::LiedFalsch, None, t, z),
            Ereignis::AnzeigeAnders { .. } => self.melde(&mut r, Befund::AnzeigeAnders, None, t, z),
            Ereignis::SoloistStart => {
                self.soloist_start = Some(t);
                self.soloist_adresse = false;
            }
            Ereignis::SoloistStopp { status, letzter_titel, am_ende } => {
                // („angehalten“ ohne Befehl der Box war wohl jemand am Handy: kein Befund; wie lange es still war, steht
                // als `Stockung` da. Soloist sagt nicht, wer angehalten hat)
                if *status == SoloistStatus::Angehalten && self.stopp_kandidat.is_some_and(|(t0, q)| q.spotify() && t.abs_diff(t0) <= 1_000) {
                    self.stopp_kandidat = None;
                }
                if *am_ende {
                    // (zwischen zwei Titeln ist kurz Pause)
                    (self.stille, self.stille_bedient) = (None, None);
                    self.am_schluss = letzter_titel.then_some(t);
                } else if let Some(s) = self.stille_bedient.take().filter(|_| *status == SoloistStatus::Puffert) {
                    self.stille = Some(s);
                }
            }
            Ereignis::Ausgang { .. } => {
                self.ausgang_seit = Some(t);
                if let Some(s) = &mut self.stille {
                    s.ausgang_neu = true;
                }
            }
            Ereignis::SoloistWsAdresse { .. } => self.soloist_adresse = true,
            Ereignis::SoloistKeineWsAdresse => self.melde(&mut r, Befund::SpotifyStartetNicht, None, t, z),
            Ereignis::SoloistNeustart { .. } => self.neustart_gewollt = Some(t),
            Ereignis::AppEnde { .. } => {
                self.beendet = Some(t);
                self.ws_kandidat = None;
            }
            Ereignis::SoloistWsGetrennt { .. } if self.schaltet_aus(t) => {}
            Ereignis::SoloistWsGetrennt { .. } => self.ws_kandidat = Some(t),
            Ereignis::SoloistEnde { code, signal, .. } => {
                self.ws_kandidat = None;
                let gewollt = self.neustart_gewollt.take().is_some_and(|g| t.saturating_sub(g) < 10_000);
                let adresse = std::mem::take(&mut self.soloist_adresse);
                if *code == Some(crate::soloist::EXIT_EXPIRED) {
                    self.melde(&mut r, Befund::SpotifyAbgelaufen, None, t, z);
                } else if gewollt || *code == Some(0) || *signal == Some(SIGTERM) || self.schaltet_aus(t) {
                    // (Neustart von uns gewollt, sauber beendet oder die Box schaltet aus)
                } else if !adresse {
                    self.melde(&mut r, Befund::SpotifyStartetNicht, None, t, z);
                } else {
                    self.melde(&mut r, Befund::SpotifyAbsturz, self.laeuft.map(|(_, q)| q).filter(|q| q.spotify()), t, z);
                    self.heile(&mut r, t, Befund::SpotifyAbsturz, Massnahme::SoloistNeustart);
                }
            }
            Ereignis::SoloistAnmeldung { angemeldet } => {
                if *angemeldet {
                    self.heilung_geklappt(&mut r, t, |b| matches!(b, Befund::SpotifyAbsturz | Befund::SpotifyWsAbbruch | Befund::SpotifyHaengt));
                }
            }
            // (abgemeldet allein ist kein Befund: Ob das Internet fehlt und ob die Box sich noch selbst hilft, weiß nur `soloist`)
            Ereignis::SoloistWiederDa { wie: AnmeldungWie::Nicht, .. } => self.melde(&mut r, Befund::SpotifyNichtAngemeldet, None, t, z),
            Ereignis::SoloistAnderesGeraet => self.bedient = Some((t, Grund::AnderesGeraet)),
            Ereignis::SoloistKeineAntwort { versuch } => {
                if *versuch == 1 {
                    let q = self.angefordert.map(|(_, q)| q);
                    self.melde(&mut r, Befund::SpotifyBefehlOhneAntwort, q, t, z);
                    self.heile(&mut r, t, Befund::SpotifyBefehlOhneAntwort, Massnahme::BefehlWiederholt);
                } else {
                    // Wiederholen hat nicht gereicht: Soloist wird neu gestartet
                    self.heilung_ergebnis(&mut r, t, false);
                    self.heile(&mut r, t, Befund::SpotifyBefehlOhneAntwort, Massnahme::SoloistNeustart);
                }
            }
            Ereignis::SoloistHaengt { .. } => {
                let q = self.laeuft.map(|(_, q)| q).filter(|q| q.spotify());
                self.melde(&mut r, Befund::SpotifyHaengt, q, t, z);
                self.heile(&mut r, t, Befund::SpotifyHaengt, Massnahme::SoloistNeustart);
            }
            Ereignis::AbspielerStumm { .. } => {
                self.melde_als(&mut r, Befund::TonStumm, Ursache::TonAusgang, t);
                self.heile(&mut r, t, Befund::TonStumm, Massnahme::Aufgedreht);
            }
            Ereignis::SoloistWeiterhoerenHing => self.melde(&mut r, Befund::SpotifyWeiterhoerenHing, None, t, z),
            Ereignis::SoloistLaden { ergebnis } if *ergebnis != super::ereignis::Laden::Ok => {
                self.melde(&mut r, Befund::SpotifyErneuernFehler, None, t, z)
            }
            Ereignis::SoloistZurueck { .. } => self.melde(&mut r, Befund::SpotifyErneuernFehler, None, t, z),
            // (beim Ausschalten beendet das System alle Programme: kein Absturz)
            Ereignis::MpvEnde { signal, .. } if *signal == Some(SIGTERM) || self.schaltet_aus(t) => {}
            Ereignis::MpvEnde { .. } => {
                let q = self.laeuft.map(|(_, q)| q).filter(|q| !q.spotify());
                self.melde(&mut r, Befund::MpvAbsturz, q, t, z);
            }
            Ereignis::Panik { .. } => self.melde(&mut r, Befund::Panik, None, t, z),
            Ereignis::AppStart { vorher: super::ereignis::Vorher::Unsauber, hochgefahren } => {
                self.melde(&mut r, Befund::UnsauberBeendet, None, t, z);
                // (lief das System durch, war nur das Programm weg: Absturz oder vom System beendet)
                if let (Some(neu), Some(b)) = (hochgefahren, r.befunde.last_mut()) {
                    (b.ursache, b.sicher) = (if *neu && !self.stand_beim_ende { Ursache::StromWeg } else { Ursache::Programmfehler }, Sicher::Mittel);
                }
            }
            Ereignis::ImStillstandAus { .. } => self.stand_beim_ende = true,
            Ereignis::UiSteht { .. } => {
                self.ui_steht = true;
                self.melde(&mut r, Befund::UiHaengt, None, t, z);
            }
            // (derselbe Stillstand, jetzt mit seiner Dauer: kein zweiter Befund)
            Ereignis::UiHaengt { .. } if std::mem::take(&mut self.ui_steht) => {}
            Ereignis::UiHaengt { .. } => self.melde(&mut r, Befund::UiHaengt, None, t, z),
            Ereignis::KernSteht => self.melde(&mut r, Befund::KernHaengt, None, t, z),
            Ereignis::SdFehler { .. } => self.melde(&mut r, Befund::SdFehler, None, t, z),
            Ereignis::WlanVerbinden { ergebnis, .. } => {
                let u = match ergebnis {
                    WlanErgebnis::Ok => return r,
                    WlanErgebnis::Passwort => Ursache::FalschesPasswort,
                    WlanErgebnis::NichtGefunden => Ursache::NichtGefunden,
                    WlanErgebnis::KeinEmpfaenger | WlanErgebnis::Gesperrt => Ursache::KeinEmpfaenger,
                    WlanErgebnis::Adresse | WlanErgebnis::Zeit | WlanErgebnis::Sonstiges => Ursache::Unklar,
                };
                self.melde_als(&mut r, Befund::WlanVerbindenFehler, u, t);
            }
            // (ohne Internet versagt jeder Dienst: das steht schon als INTERNET_WEG da)
            Ereignis::DienstFehler { dienst, was, .. } if z.netz.internet == Some(true) && *was != DienstFehlerArt::KeinNetz => {
                self.dienste.retain(|(t0, _)| t.saturating_sub(*t0) < DIENST_ZEIT_MS);
                self.dienste.push((t, *dienst));
                if self.dienste.iter().filter(|(_, d)| d == dienst).count() >= DIENST_ANZAHL {
                    self.dienste.retain(|(_, d)| d != dienst);
                    self.melde_als(&mut r, Befund::DienstGestoert, Ursache::Gegenstelle, t);
                }
            }
            Ereignis::Absage { wo, grund } if grund.zaehlt(*wo) => {
                self.absagen.retain(|(t0, _)| t.saturating_sub(*t0) < ABSAGE_ZEIT_MS);
                if self.absagen.iter().any(|(t0, g)| g == grund && t.saturating_sub(*t0) < ABSAGE_VERSUCH_MS) {
                    return r;
                }
                self.absagen.push((t, *grund));
                if self.absagen.iter().filter(|(_, g)| g == grund).count() >= ABSAGE_ANZAHL {
                    self.absagen.retain(|(_, g)| g != grund);
                    match grund {
                        AbsageGrund::SpotifyPause => self.melde_als(&mut r, Befund::KindKommtNichtWeiter, Ursache::SpotifyPause, t),
                        AbsageGrund::KeinKonto => self.melde_als(&mut r, Befund::KindKommtNichtWeiter, Ursache::NichtGekoppelt, t),
                        AbsageGrund::NochNichtDa | AbsageGrund::NichtEingerichtet | AbsageGrund::Leer => self.melde_als(&mut r, Befund::KindKommtNichtWeiter, Ursache::Unklar, t),
                        _ => self.melde(&mut r, Befund::KindKommtNichtWeiter, None, t, z),
                    }
                }
            }
            Ereignis::AnsageStumm => self.melde_als(&mut r, Befund::AnsageStumm, Ursache::TonAusgang, t),
            // (beim Ausschalten antwortet der Kern der Eltern-App nicht mehr: kein Programmfehler)
            Ereignis::SeiteFehler { stelle: super::ereignis::Stelle::Server, .. } if self.schaltet_aus(t) => {}
            Ereignis::SeiteFehler { .. } => self.melde_als(&mut r, Befund::SeiteFehler, Ursache::Programmfehler, t),
            Ereignis::UpdateErgebnis { ergebnis } => match ergebnis {
                UpdateErgebnis::Ok => {}
                UpdateErgebnis::Laden => self.melde_als(&mut r, Befund::UpdateFehler, Ursache::KeinInternet, t),
                UpdateErgebnis::Einspielen | UpdateErgebnis::Zurueck => self.melde_als(&mut r, Befund::UpdateFehler, Ursache::Programmfehler, t),
            },
            _ => {}
        }
        r
    }

    /// Eine Beobachtung, die nicht in die Datei kommt
    pub fn signal(&mut self, t: u64, s: Signal, z: &Zustand) -> Ergebnis {
        let mut r = Ergebnis::default();
        match s {
            Signal::Status { laeuft: true, quelle } => {
                if let Some((t0, q)) = self.angefordert.take() {
                    r.ereignisse.push(Ereignis::WiedergabeLaeuft { quelle: q, ms: t.saturating_sub(t0) });
                }
                if self.laeuft.is_none() {
                    let q = quelle.or(self.laeuft.map(|(_, q)| q));
                    if let Some(q) = q {
                        self.laeuft = Some((t, q));
                    }
                }
                self.stopp_kandidat = None;
                (self.stille_bedient, self.am_schluss) = (None, None);
                self.stille_vorbei(&mut r, t, true, z);
                self.heilung_geklappt(&mut r, t, |_| true);
            }
            Signal::Status { laeuft: false, .. } => {
                if let Some((_, q)) = self.laeuft.take() {
                    self.stumm_seit = None;
                    self.stumm_gemeldet = false;
                    let grund = self.grund(t);
                    let stille = Stille {
                        ab: t,
                        quelle: q,
                        bedient: self.bedient.filter(|(tb, _)| t.saturating_sub(*tb) <= DAVOR_MS),
                        ohne_netz: self.ohne_netz(z),
                        ausgang_neu: self.ausgang_seit.is_some_and(|ta| t.saturating_sub(ta) <= ERWARTET_MS),
                    };
                    match grund {
                        None => self.stille = Some(stille),
                        Some(Grund::Display | Grund::ElternSeite | Grund::HomeAssistant) if q.spotify() => self.stille_bedient = Some(stille),
                        Some(_) => {}
                    }
                    match grund {
                        Some(g) => r.ereignisse.push(Ereignis::WiedergabeEnde { quelle: q, grund: g }),
                        None => self.stopp_kandidat = Some((t, q)),
                    }
                }
            }
            Signal::Bedient(g) => {
                // (ein Start, der noch aussteht, bleibt beobachtet: erneutes Tippen ist oft „es passiert nichts“)
                self.bedient = Some((t, g));
                self.stille_vorbei(&mut r, t, false, z);
                if let Some((t0, q)) = self.stopp_kandidat
                    && t.saturating_sub(t0) <= ERWARTET_MS
                {
                    self.stopp_kandidat = None;
                    r.ereignisse.push(Ereignis::WiedergabeEnde { quelle: q, grund: g });
                }
            }
            Signal::SpotifyAntwort => self.heilung_geklappt(&mut r, t, |b| b == Befund::SpotifyBefehlOhneAntwort),
            Signal::SpotifyZustand(s) => self.spotify = s,
            Signal::StartAbgebrochen => self.angefordert = None,
        }
        r
    }

    /// Regelmäßig (jede Sekunde): Fristen prüfen
    pub fn tick(&mut self, t: u64, z: &Zustand) -> Ergebnis {
        let mut r = Ergebnis::default();
        let ohne_netz = self.ohne_netz(z);
        if let Some(s) = &mut self.stille {
            s.ohne_netz |= ohne_netz;
        }
        if let Some((t0, q)) = self.stopp_kandidat
            && t.saturating_sub(t0) >= STOPP_PRUEFEN_MS
        {
            self.stopp_kandidat = None;
            // (Soloist meldet nach dem letzten Titel „lädt“ statt „fertig“: Kommt nichts mehr, ist es zu Ende)
            let schluss = self.am_schluss.take().filter(|ts| ts.abs_diff(t0) <= 1_000).map(|_| Grund::Ende);
            match self.grund(t0).or(schluss) {
                Some(g) => r.ereignisse.push(Ereignis::WiedergabeEnde { quelle: q, grund: g }),
                None => self.melde(&mut r, Befund::StoppUnerwartet, Some(q), t0, z),
            }
        }
        if let Some((t0, q)) = self.angefordert
            && t.saturating_sub(t0) >= START_MAX_MS
        {
            self.angefordert = None;
            self.melde(&mut r, Befund::StartOhneTon, Some(q), t, z);
        }
        if let Some(t0) = self.ws_kandidat
            && t.saturating_sub(t0) >= 2_000
        {
            self.ws_kandidat = None;
            self.melde(&mut r, Befund::SpotifyWsAbbruch, self.laeuft.map(|(_, q)| q).filter(|q| q.spotify()), t0, z);
            self.heile(&mut r, t0, Befund::SpotifyWsAbbruch, Massnahme::Neuverbinden);
        }
        // Läuft, aber das Tongerät ist still
        match (self.laeuft, z.ton.laeuft) {
            (Some((seit, q)), Some(false)) if t.saturating_sub(seit) > STUMM_MS => {
                let s = *self.stumm_seit.get_or_insert(t);
                if !self.stumm_gemeldet && t.saturating_sub(s) >= STUMM_MS {
                    self.stumm_gemeldet = true;
                    self.melde(&mut r, Befund::TonStumm, Some(q), s, z);
                }
            }
            _ => self.stumm_seit = None,
        }
        if let Some((t0, _, _)) = self.heilung
            && t.saturating_sub(t0) >= HEILUNG_MAX_MS
        {
            self.heilung_ergebnis(&mut r, t, false);
        }
        r
    }

    fn schaltet_aus(&self, t: u64) -> bool {
        self.beendet.is_some_and(|t0| t.saturating_sub(t0) < AUSSCHALTEN_MS)
    }

    /// Gab es kurz vor `t` einen bekannten Grund für einen Stopp?
    fn ohne_netz(&self, z: &Zustand) -> bool {
        self.gemessen && !z.netz.wlan || z.netz.internet == Some(false)
    }

    /// Es spielt wieder, oder jemand greift ein
    fn stille_vorbei(&mut self, r: &mut Ergebnis, t: u64, weiter: bool, z: &Zustand) {
        let Some(s) = self.stille.take() else { return };
        let ms = t.saturating_sub(s.ab);
        let davor = s.bedient.map(|(tb, _)| s.ab.saturating_sub(tb));
        let ab = if davor.is_some_and(|d| d <= ERWARTET_MS) { STOCKT_BEDIENT_MS } else { STOCKT_MS };
        self.stockungen.retain(|t0| t.saturating_sub(*t0) < 60 * 60_000);
        if ms < ab || self.stockungen.len() >= STOCKT_JE_STUNDE {
            return;
        }
        self.stockungen.push_back(t);
        let ohne_netz = s.ohne_netz || self.ohne_netz(z);
        r.ereignisse.push(Ereignis::Stockung { quelle: s.quelle, ms, bedient: s.bedient.map(|(_, g)| g), davor_s: davor.map(|d| d / 1000), ohne_netz, ausgang_neu: s.ausgang_neu, weiter });
    }

    fn grund(&self, t: u64) -> Option<Grund> {
        self.bedient.filter(|(tb, _)| t.saturating_sub(*tb) <= ERWARTET_MS || *tb > t).map(|(_, g)| g)
    }

    /// Neuer Stand des Geräts: meldet der Kernel Fehler am Display (einmal je Programmstart)?
    /// (`grafik_fehler` nicht: Dazu zählen auch harmlose Meldungen, z. B. über den leeren HDMI-Anschluss)
    pub fn geraet(&mut self, t: u64, g: &Geraet) -> Ergebnis {
        let mut r = Ergebnis::default();
        if !self.anzeige_gemeldet && g.dsi_fehler.is_some_and(|n| n > 0) {
            self.anzeige_gemeldet = true;
            self.melde_als(&mut r, Befund::AnzeigeFehler, Ursache::AnzeigeTreiber, t);
        }
        r
    }

    /// Befund, dessen Ursache schon feststeht
    fn melde_als(&mut self, r: &mut Ergebnis, b: Befund, ursache: Ursache, t: u64) {
        let sicher = if ursache == Ursache::Unklar { Sicher::Unklar } else { Sicher::Hoch };
        r.befunde.push(Neu { b, ursache, sicher, quelle: None, vorher_ab_t: t.saturating_sub(60_000) });
    }

    fn melde(&mut self, r: &mut Ergebnis, b: Befund, quelle: Option<Quelle>, t: u64, z: &Zustand) {
        let (ursache, sicher) = ursache(b, t, &self.letzte, z, self.spotify, self.gemessen);
        r.befunde.push(Neu { b, ursache, sicher, quelle, vorher_ab_t: t.saturating_sub(60_000) });
    }

    fn heile(&mut self, r: &mut Ergebnis, t: u64, fuer: Befund, massnahme: Massnahme) {
        self.heilung = Some((t, fuer, massnahme));
        r.ereignisse.push(Ereignis::Heilung { fuer, massnahme });
    }

    fn heilung_geklappt(&mut self, r: &mut Ergebnis, t: u64, passt: impl Fn(Befund) -> bool) {
        if self.heilung.is_some_and(|(_, b, _)| passt(b)) {
            self.heilung_ergebnis(r, t, true);
        }
    }

    fn heilung_ergebnis(&mut self, r: &mut Ergebnis, t: u64, geholfen: bool) {
        if let Some((t0, fuer, massnahme)) = self.heilung.take() {
            r.ereignisse.push(Ereignis::HeilungErgebnis { fuer, massnahme, geholfen, ms: t.saturating_sub(t0) });
        }
    }
}

/// Die vermutliche Ursache eines Befunds: aus den Ereignissen der letzten Minute und dem Zustand
pub fn ursache(b: Befund, t: u64, letzte: &VecDeque<(u64, Ereignis)>, z: &Zustand, spotify: SpotifyZ, gemessen: bool) -> (Ursache, Sicher) {
    let kurz_davor = |ms: u64| letzte.iter().filter(move |(te, _)| t.saturating_sub(*te) <= ms && *te <= t + 2_000).map(|(_, e)| e);
    let gab = |ms: u64, f: &dyn Fn(&Ereignis) -> bool| kurz_davor(ms).any(f);

    // Eindeutige Fälle zuerst
    match b {
        Befund::SpotifyAbgelaufen => return (Ursache::Abgelaufen, Sicher::Hoch),
        Befund::Panik => return (Ursache::Programmfehler, Sicher::Hoch),
        Befund::SdFehler => return (Ursache::SdKarte, Sicher::Hoch),
        Befund::LiedFalsch | Befund::AnzeigeAnders => return (Ursache::Programmfehler, Sicher::Mittel),
        Befund::SpotifyNichtAngemeldet => return (Ursache::NichtGekoppelt, Sicher::Hoch),
        // (geschah im letzten Lauf: der Zustand jetzt sagt darüber nichts; Hinweise stehen im Ablauf des Vortags)
        Befund::UnsauberBeendet => return (Ursache::Unklar, Sicher::Unklar),
        _ => {}
    }
    if gab(90_000, &|e| matches!(e, Ereignis::OomKill { .. })) || gab(5_000, &|e| matches!(e, Ereignis::SoloistEnde { signal: Some(9), .. })) && z.system.ram_frei_mb.is_some_and(|m| m <= 50) {
        return (Ursache::Speicher, Sicher::Hoch);
    }
    if gab(10_000, &|e| matches!(e, Ereignis::SoloistAnderesGeraet)) {
        return (Ursache::AnderesGeraet, Sicher::Hoch);
    }
    if gab(120_000, &|e| matches!(e, Ereignis::Meldung { muster: super::ereignis::Muster::Schluessel, .. })) {
        return (Ursache::Schluessel, Sicher::Hoch);
    }
    if gab(120_000, &|e| matches!(e, Ereignis::Meldung { muster: super::ereignis::Muster::Abgelaufen, .. })) {
        return (Ursache::Abgelaufen, Sicher::Mittel);
    }
    if gemessen && !z.netz.wlan || gab(60_000, &|e| matches!(e, Ereignis::WlanWeg)) {
        return (Ursache::WlanWeg, Sicher::Hoch);
    }
    if z.netz.internet == Some(false) || gab(60_000, &|e| matches!(e, Ereignis::InternetWeg)) {
        return (Ursache::KeinInternet, Sicher::Hoch);
    }
    if gab(60_000, &|e| matches!(e, Ereignis::Meldung { muster: super::ereignis::Muster::Dns | super::ereignis::Muster::Netz | super::ereignis::Muster::Zeitueberschreitung, .. })) {
        return (Ursache::KeinInternet, Sicher::Mittel);
    }
    if z.system.unterspannung == Some(true) || gab(60_000, &|e| matches!(e, Ereignis::Unterspannung)) {
        return (Ursache::Unterspannung, Sicher::Mittel);
    }
    if z.system.temp_c.is_some_and(|c| c >= 80) || gab(60_000, &|e| matches!(e, Ereignis::Drosselung)) {
        return (Ursache::Hitze, Sicher::Mittel);
    }
    if z.system.ram_frei_mb.is_some_and(|m| m <= 25) {
        return (Ursache::Speicher, Sicher::Mittel);
    }
    match b {
        Befund::TonStumm => return (Ursache::TonAusgang, Sicher::Mittel),
        Befund::SpotifyBefehlOhneAntwort | Befund::SpotifyHaengt => return (Ursache::SoloistHaengt, Sicher::Mittel),
        Befund::StoppUnerwartet | Befund::StartOhneTon if gab(60_000, &|e| matches!(e, Ereignis::SoloistEnde { .. } | Ereignis::SoloistWsGetrennt { .. })) => {
            return (Ursache::SoloistFehler, Sicher::Mittel);
        }
        Befund::StoppUnerwartet | Befund::StartOhneTon if spotify == SpotifyZ::NichtGekoppelt => return (Ursache::NichtGekoppelt, Sicher::Mittel),
        Befund::StoppUnerwartet | Befund::StartOhneTon | Befund::WiedergabeFehler
            if gab(60_000, &|e| matches!(e, Ereignis::WiedergabeFehler { .. } | Ereignis::StreamPuffert { .. } | Ereignis::MpvEnde { .. })) =>
        {
            return (Ursache::StreamFehler, Sicher::Mittel);
        }
        Befund::SpotifyAbsturz | Befund::SpotifyStartetNicht | Befund::SpotifyWsAbbruch => return (Ursache::SoloistFehler, Sicher::Mittel),
        _ => {}
    }
    if z.netz.signal == Some(super::ereignis::SignalStufe::Schwach) {
        return (Ursache::WlanSchwach, Sicher::Mittel);
    }
    (Ursache::Unklar, Sicher::Unklar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnose::ereignis::{Netz, System};

    fn z() -> Zustand {
        Zustand { netz: Netz { wlan: true, internet: Some(true), ..Netz::default() }, ..Zustand::default() }
    }

    fn befunde(r: &Ergebnis) -> Vec<Befund> {
        r.befunde.iter().map(|b| b.b).collect()
    }

    #[test]
    fn stopp_ohne_grund_wird_befund() {
        let mut b = Beobachter::default();
        let z = z();
        b.ereignis(0, &Ereignis::WiedergabeAngefordert { quelle: Quelle::SpotifyAlbum }, &z);
        let r = b.signal(1500, Signal::Status { laeuft: true, quelle: Some(Quelle::SpotifyAlbum) }, &z);
        assert_eq!(r.ereignisse, vec![Ereignis::WiedergabeLaeuft { quelle: Quelle::SpotifyAlbum, ms: 1500 }]);
        assert!(b.signal(600_000, Signal::Status { laeuft: false, quelle: None }, &z).befunde.is_empty());
        assert!(b.tick(601_000, &z).befunde.is_empty());
        let r = b.tick(603_100, &z);
        assert_eq!(befunde(&r), vec![Befund::StoppUnerwartet]);
        assert_eq!(r.befunde[0].ursache, Ursache::Unklar);
    }

    #[test]
    fn haengender_player_wird_befund_und_heilung() {
        use crate::diagnose::ereignis::Haengt;
        let (mut b, z) = (Beobachter::default(), z());
        let r = b.ereignis(50_000, &Ereignis::SoloistHaengt { wie: Haengt::Stumm }, &z);
        assert_eq!((r.befunde[0].b, r.befunde[0].ursache), (Befund::SpotifyHaengt, Ursache::SoloistHaengt));
        assert_eq!(r.ereignisse, vec![Ereignis::Heilung { fuer: Befund::SpotifyHaengt, massnahme: Massnahme::SoloistNeustart }]);
        let r = b.ereignis(58_000, &Ereignis::SoloistAnmeldung { angemeldet: true }, &z);
        assert!(matches!(r.ereignisse[..], [Ereignis::HeilungErgebnis { geholfen: true, .. }]));
    }

    #[test]
    fn kind_kommt_dreimal_nicht_weiter() {
        use crate::diagnose::ereignis::AbsageWo;
        let (mut b, z) = (Beobachter::default(), z());
        let mut absage = |t: u64, grund| {
            let r = b.ereignis(t * 1000, &Ereignis::Absage { wo: AbsageWo::Suche, grund }, &z);
            r.befunde.first().map(|b| (b.b, b.ursache))
        };
        use AbsageGrund::*;
        // schnell hintereinander getippt: ein Versuch
        for t in [0, 2, 4, 9] {
            assert_eq!(absage(t, SpotifyPause), None);
        }
        assert_eq!((absage(60, SpotifyPause), absage(70, GingNicht)), (None, None));
        assert_eq!(absage(120, SpotifyPause), Some((Befund::KindKommtNichtWeiter, Ursache::SpotifyPause)));
        // danach zählt es neu, und über eine Stunde verteilt ist es keiner
        assert_eq!((absage(200, SpotifyPause), absage(1800, SpotifyPause), absage(3900, SpotifyPause)), (None, None, None));
        // die Regeln der Eltern sind kein Fehler
        for t in 0..6 {
            assert_eq!(absage(5000 + t * 60, Spielzeit), None);
        }
    }

    #[test]
    fn dienste_wlan_update_und_anzeige() {
        use crate::diagnose::ereignis::Stelle;
        let mut b = Beobachter::default();
        let z = z();
        let kaputt = Ereignis::DienstFehler { dienst: Dienst::GoogleStimme, was: DienstFehlerArt::Status, status: Some(403) };
        // einmal oder zweimal ist noch nichts, dreimal in einer halben Stunde schon; danach zählt es neu
        assert!(b.ereignis(0, &kaputt, &z).befunde.is_empty());
        assert!(b.ereignis(1_000, &kaputt, &z).befunde.is_empty());
        assert_eq!(befunde(&b.ereignis(2_000, &kaputt, &z)), [Befund::DienstGestoert]);
        assert!(b.ereignis(3_000, &kaputt, &z).befunde.is_empty());
        // ohne Internet versagt alles: kein Befund über den Dienst
        let ohne = Zustand { netz: Netz { wlan: true, internet: Some(false), ..Netz::default() }, ..Zustand::default() };
        for t in 0..5 {
            assert!(b.ereignis(10_000 + t, &kaputt, &ohne).befunde.is_empty());
        }
        let r = b.ereignis(20_000, &Ereignis::WlanVerbinden { ergebnis: WlanErgebnis::Passwort, ms: 9_000 }, &z);
        assert_eq!((r.befunde[0].b, r.befunde[0].ursache), (Befund::WlanVerbindenFehler, Ursache::FalschesPasswort));
        assert!(b.ereignis(20_000, &Ereignis::WlanVerbinden { ergebnis: WlanErgebnis::Ok, ms: 9_000 }, &z).befunde.is_empty());
        assert!(b.ereignis(21_000, &Ereignis::UpdateErgebnis { ergebnis: UpdateErgebnis::Ok }, &z).befunde.is_empty());
        assert_eq!(befunde(&b.ereignis(21_000, &Ereignis::UpdateErgebnis { ergebnis: UpdateErgebnis::Zurueck }, &z)), [Befund::UpdateFehler]);
        assert_eq!(befunde(&b.ereignis(22_000, &Ereignis::SeiteFehler { stelle: Stelle::App, zeile: Some(12) }, &z)), [Befund::SeiteFehler]);
        // Anzeige: nur einmal je Programmstart
        assert!(b.geraet(23_000, &Geraet { dsi_fehler: Some(0), ..Geraet::default() }).befunde.is_empty());
        assert_eq!(befunde(&b.geraet(24_000, &Geraet { dsi_fehler: Some(1), ..Geraet::default() })), [Befund::AnzeigeFehler]);
        assert!(b.geraet(25_000, &Geraet { dsi_fehler: Some(2), ..Geraet::default() }).befunde.is_empty());
    }

    /// Diagnose vom 26.12.2026: Alle fünf „hörte von selbst auf“ waren das Ende eines Albums, Soloist meldete „lädt“
    #[test]
    fn laedt_nach_dem_letzten_titel_ist_das_ende() {
        for (letzter_titel, am_ende, befund) in [(true, true, false), (false, false, true), (true, false, true), (false, true, true)] {
            let (mut b, z) = (Beobachter::default(), z());
            b.signal(0, Signal::Status { laeuft: true, quelle: Some(Quelle::SpotifyAlbum) }, &z);
            b.signal(600_000, Signal::Status { laeuft: false, quelle: None }, &z);
            b.ereignis(600_000, &Ereignis::SoloistStopp { status: SoloistStatus::Puffert, letzter_titel, am_ende }, &z);
            let r = b.tick(603_100, &z);
            assert_eq!(!r.befunde.is_empty(), befund, "{letzter_titel} {am_ende}");
            if !befund {
                assert_eq!(r.ereignisse, [Ereignis::WiedergabeEnde { quelle: Quelle::SpotifyAlbum, grund: Grund::Ende }]);
            }
        }
    }

    #[test]
    fn stocken_von_allein_und_nach_einer_bedienung() {
        let q = Quelle::SpotifyAlbum;
        let puffert = |am_ende| Ereignis::SoloistStopp { status: SoloistStatus::Puffert, letzter_titel: false, am_ende };
        let an = || Signal::Status { laeuft: true, quelle: Some(Quelle::SpotifyAlbum) };
        let aus = || Signal::Status { laeuft: false, quelle: None };
        let (mut b, mut z) = (Beobachter::default(), z());
        let stockung = |r: Ergebnis| r.ereignisse.into_iter().find(|e| matches!(e, Ereignis::Stockung { .. }));
        // von allein, 40 s nach der letzten Bedienung, das Internet war dabei weg
        b.signal(0, an(), &z);
        b.signal(20_000, Signal::Bedient(Grund::Display), &z);
        b.signal(60_000, aus(), &z);
        b.ereignis(60_000, &puffert(false), &z);
        z.netz.internet = Some(false);
        b.tick(61_000, &z);
        z.netz.internet = Some(true);
        assert_eq!(stockung(b.signal(62_000, an(), &z)), Some(Ereignis::Stockung { quelle: q, ms: 2_000, bedient: Some(Grund::Display), davor_s: Some(40), ohne_netz: true, ausgang_neu: false, weiter: true }));
        // zu kurz, zwischen zwei Titeln: nichts
        b.signal(1_000_000, aus(), &z);
        assert_eq!(stockung(b.signal(1_000_300, an(), &z)), None);
        b.signal(1_100_000, aus(), &z);
        b.ereignis(1_100_000, &puffert(true), &z);
        assert_eq!(stockung(b.signal(1_102_000, an(), &z)), None);
        // ohne Bedienung davor; das Kind tippt in die Stille; dabei sprang der Ton um
        b.signal(1_200_000, aus(), &z);
        b.ereignis(1_200_500, &Ereignis::Ausgang { ausgang: crate::diagnose::ereignis::Ausgang::Lautsprecher }, &z);
        assert_eq!(stockung(b.signal(1_204_000, Signal::Bedient(Grund::Display), &z)), Some(Ereignis::Stockung { quelle: q, ms: 4_000, bedient: None, davor_s: None, ohne_netz: false, ausgang_neu: true, weiter: false }));
        assert_eq!(stockung(b.signal(1_206_000, an(), &z)), None);
        // nach dem Vorspulen lädt es kurz (nichts) oder lange (steht da); angehalten ist kein Stocken
        for (dauer, status, steht_da) in [(1_500, SoloistStatus::Puffert, false), (5_000, SoloistStatus::Puffert, true), (5_000, SoloistStatus::Angehalten, false)] {
            b.signal(2_000_000, Signal::Bedient(Grund::Display), &z);
            b.signal(2_001_000, aus(), &z);
            b.ereignis(2_001_000, &Ereignis::SoloistStopp { status, letzter_titel: false, am_ende: false }, &z);
            assert_eq!(stockung(b.signal(2_001_000 + dauer, an(), &z)).is_some(), steht_da, "{dauer} {status:?}");
        }
    }

    #[test]
    fn angehalten_ohne_befehl_der_box_ist_kein_befund() {
        for (status, gemeldet) in [(SoloistStatus::Angehalten, 0), (SoloistStatus::Puffert, 1)] {
            let (mut b, z) = (Beobachter::default(), z());
            b.signal(0, Signal::Status { laeuft: true, quelle: Some(Quelle::SpotifyAlbum) }, &z);
            b.signal(600_000, Signal::Status { laeuft: false, quelle: None }, &z);
            b.ereignis(600_000, &Ereignis::SoloistStopp { status, letzter_titel: false, am_ende: false }, &z);
            assert_eq!(b.tick(610_000, &z).befunde.len(), gemeldet, "{status:?}");
            let r = b.signal(640_000, Signal::Status { laeuft: true, quelle: Some(Quelle::SpotifyAlbum) }, &z);
            assert!(r.ereignisse.iter().any(|e| matches!(e, Ereignis::Stockung { ms: 40_000, weiter: true, .. })), "{status:?}");
        }
    }

    #[test]
    fn angehalten_vor_dem_ersten_ton_ist_kein_befund() {
        let (mut b, z) = (Beobachter::default(), z());
        b.ereignis(0, &Ereignis::WiedergabeAngefordert { quelle: Quelle::Podcast }, &z);
        b.signal(2_000, Signal::StartAbgebrochen, &z);
        assert!(b.tick(60_000, &z).befunde.is_empty());
    }

    #[test]
    fn pause_vom_kind_ist_kein_befund() {
        let mut b = Beobachter::default();
        let z = z();
        b.signal(0, Signal::Status { laeuft: true, quelle: Some(Quelle::Podcast) }, &z);
        b.signal(10_000, Signal::Bedient(Grund::Display), &z);
        let r = b.signal(10_300, Signal::Status { laeuft: false, quelle: None }, &z);
        assert_eq!(r.ereignisse, vec![Ereignis::WiedergabeEnde { quelle: Quelle::Podcast, grund: Grund::Display }]);
        assert!(b.tick(20_000, &z).befunde.is_empty());
        // Grund kommt kurz nach dem Stopp (Ende der Folge)
        b.signal(30_000, Signal::Status { laeuft: true, quelle: Some(Quelle::Podcast) }, &z);
        b.signal(90_000, Signal::Status { laeuft: false, quelle: None }, &z);
        let r = b.signal(90_200, Signal::Bedient(Grund::Ende), &z);
        assert_eq!(r.ereignisse, vec![Ereignis::WiedergabeEnde { quelle: Quelle::Podcast, grund: Grund::Ende }]);
        assert!(b.tick(95_000, &z).befunde.is_empty());
    }

    #[test]
    fn pause_fuer_eine_ansage_ist_kein_befund() {
        let (mut b, z) = (Beobachter::default(), z());
        b.signal(0, Signal::Status { laeuft: true, quelle: Some(Quelle::SpotifyAlbum) }, &z);
        b.signal(60_000, Signal::Bedient(Grund::Ansage), &z);
        let r = b.signal(60_200, Signal::Status { laeuft: false, quelle: None }, &z);
        assert_eq!(r.ereignisse, vec![Ereignis::WiedergabeEnde { quelle: Quelle::SpotifyAlbum, grund: Grund::Ansage }]);
        assert!(b.tick(70_000, &z).befunde.is_empty());
    }

    #[test]
    fn unsauber_beendet_strom_oder_programm() {
        use crate::diagnose::ereignis::Vorher;
        let start = |hochgefahren| {
            let r = Beobachter::default().ereignis(0, &Ereignis::AppStart { vorher: Vorher::Unsauber, hochgefahren }, &z());
            assert_eq!(befunde(&r), [Befund::UnsauberBeendet]);
            r.befunde[0].ursache
        };
        assert_eq!(start(Some(true)), Ursache::StromWeg);
        assert_eq!(start(Some(false)), Ursache::Programmfehler);
        assert_eq!(start(None), Ursache::Unklar);
        let r = Beobachter::default().ereignis(0, &Ereignis::AppStart { vorher: Vorher::Sauber, hochgefahren: None }, &z());
        assert!(r.befunde.is_empty());
    }

    #[test]
    fn stillstand_ist_ein_befund_und_kein_strom_weg() {
        let (mut b, z) = (Beobachter::default(), z());
        let ende = Ereignis::UiHaengt { ms: 70_000, bei: None, bei_ms: None, stelle: None, faden: None, nachgeladen: None, system_ms: None };
        assert_eq!(befunde(&b.ereignis(10_000, &Ereignis::UiSteht { stelle: None, faden: None }, &z)), [Befund::UiHaengt]);
        assert!(befunde(&b.ereignis(70_000, &ende, &z)).is_empty(), "derselbe Stillstand zählt nur einmal");
        assert_eq!(befunde(&b.ereignis(200_000, &ende, &z)), [Befund::UiHaengt], "der nächste zählt wieder");
        assert_eq!(befunde(&b.ereignis(300_000, &Ereignis::KernSteht, &z)), [Befund::KernHaengt]);
        assert!(befunde(&b.ereignis(320_000, &Ereignis::KernHaengt { ms: 20_000 }, &z)).is_empty());

        let start = Ereignis::AppStart { vorher: super::super::ereignis::Vorher::Unsauber, hochgefahren: Some(true) };
        let mut b = Beobachter::default();
        b.ereignis(0, &Ereignis::ImStillstandAus { was: super::super::ereignis::Stillstand::Display }, &z);
        let r = b.ereignis(0, &start, &z);
        assert_eq!((r.befunde[0].b, r.befunde[0].ursache), (Befund::UnsauberBeendet, Ursache::Programmfehler));
    }

    #[test]
    fn spotify_absturz_wegen_speicher() {
        let mut b = Beobachter::default();
        let mut z = z();
        z.system = System { ram_frei_mb: Some(25), ..System::default() };
        b.ereignis(0, &Ereignis::SoloistStart, &z);
        b.ereignis(1700, &Ereignis::SoloistWsAdresse { ms: 1700 }, &z);
        b.signal(5_000, Signal::Status { laeuft: true, quelle: Some(Quelle::SpotifyAlbum) }, &z);
        b.ereignis(900_000, &Ereignis::SoloistWsGetrennt { wie: crate::diagnose::ereignis::WsEnde::Ende }, &z);
        b.ereignis(900_050, &Ereignis::OomKill { anzahl: 1 }, &z);
        let r = b.ereignis(900_060, &Ereignis::SoloistEnde { code: None, signal: Some(9), laufzeit_s: 900 }, &z);
        assert_eq!(befunde(&r), vec![Befund::SpotifyAbsturz]);
        assert_eq!((r.befunde[0].ursache, r.befunde[0].sicher), (Ursache::Speicher, Sicher::Hoch));
        assert!(matches!(r.ereignisse[0], Ereignis::Heilung { fuer: Befund::SpotifyAbsturz, .. }));
        // kein zusätzlicher WebSocket-Befund
        assert!(b.tick(903_000, &z).befunde.iter().all(|x| x.b != Befund::SpotifyWsAbbruch));
        // Neustart klappt
        let r = b.ereignis(910_000, &Ereignis::SoloistAnmeldung { angemeldet: true }, &z);
        assert!(matches!(r.ereignisse[0], Ereignis::HeilungErgebnis { geholfen: true, .. }));
    }

    #[test]
    fn kurz_abgemeldet_nach_neustart_ist_kein_befund() {
        let mut b = Beobachter::default();
        let z = z();
        let an = |angemeldet| Ereignis::SoloistAnmeldung { angemeldet };
        b.ereignis(0, &an(true), &z);
        assert!(b.ereignis(10_000, &an(false), &z).befunde.is_empty());
        b.ereignis(10_600, &an(true), &z);
        assert!(b.tick(60_000, &z).befunde.is_empty(), "gleich wieder da");
        b.ereignis(70_000, &an(false), &z);
        assert!(b.tick(100_000, &z).befunde.is_empty(), "die Box hilft sich noch selbst");
        assert_eq!(befunde(&b.ereignis(150_000, &Ereignis::SoloistWiederDa { wie: AnmeldungWie::Nicht, blind: false }, &z)), [Befund::SpotifyNichtAngemeldet], "wirklich abgemeldet");
        assert!(b.tick(200_000, &z).befunde.is_empty(), "nur einmal");
    }

    /// Ohne Internet eingeschaltet und danach nie angemeldet: Auch das ist ein Befund, aber nur, wenn kein Neustart half
    #[test]
    fn nach_dem_start_ohne_internet_nie_angemeldet() {
        for (wie, soll) in [(AnmeldungWie::Nicht, vec![Befund::SpotifyNichtAngemeldet]), (AnmeldungWie::VonSelbst, vec![]), (AnmeldungWie::Neustart, vec![])] {
            let mut b = Beobachter::default();
            b.ereignis(0, &Ereignis::SoloistOhneInternet, &z());
            b.ereignis(1_000, &Ereignis::SoloistAnmeldung { angemeldet: false }, &z());
            assert_eq!(befunde(&b.ereignis(900_000, &Ereignis::SoloistWiederDa { wie, blind: false }, &z())), soll);
        }
    }

    #[test]
    fn gewollter_neustart_ist_kein_absturz() {
        let mut b = Beobachter::default();
        let z = z();
        b.ereignis(0, &Ereignis::SoloistStart, &z);
        b.ereignis(100, &Ereignis::SoloistWsAdresse { ms: 100 }, &z);
        b.ereignis(5_000, &Ereignis::SoloistNeustart { grund: crate::diagnose::ereignis::Neustart::NeuerSchluessel }, &z);
        assert!(b.ereignis(5_100, &Ereignis::SoloistEnde { code: None, signal: Some(9), laufzeit_s: 5 }, &z).befunde.is_empty());
    }

    #[test]
    fn ausschalten_ist_kein_absturz() {
        use crate::diagnose::ereignis::WsEnde;
        // Beim Ausschalten beendet das System alle Programme: mpv und Soloist sind dann nicht abgestürzt
        let z = z();
        let mut b = Beobachter::default();
        b.ereignis(0, &Ereignis::SoloistStart, &z);
        b.ereignis(100, &Ereignis::SoloistWsAdresse { ms: 100 }, &z);
        b.ereignis(5_000, &Ereignis::AppEnde { grund: Grund::Ausschalten }, &z);
        b.ereignis(7_200, &Ereignis::SoloistWsGetrennt { wie: WsEnde::Fehler }, &z);
        assert!(b.ereignis(7_300, &Ereignis::MpvEnde { code: None, signal: Some(15) }, &z).befunde.is_empty());
        let r = b.ereignis(7_300, &Ereignis::SoloistEnde { code: None, signal: Some(9), laufzeit_s: 7 }, &z);
        assert!(r.befunde.is_empty() && r.ereignisse.is_empty());
        // Das System war schneller als unser eigener Vermerk: SIGTERM ist nie ein Absturz
        let mut b = Beobachter::default();
        assert!(b.ereignis(0, &Ereignis::MpvEnde { code: None, signal: Some(15) }, &z).befunde.is_empty());
        // Ein echter Absturz bleibt einer, auch wenn das Ausschalten nicht geklappt hat und die Box weiterläuft
        assert_eq!(befunde(&b.ereignis(0, &Ereignis::MpvEnde { code: None, signal: Some(11) }, &z)), [Befund::MpvAbsturz]);
        let mut b = Beobachter::default();
        b.ereignis(0, &Ereignis::AppEnde { grund: Grund::Ausschalten }, &z);
        assert_eq!(befunde(&b.ereignis(120_000, &Ereignis::MpvEnde { code: Some(1), signal: None }, &z)), [Befund::MpvAbsturz]);
    }

    /// Bericht vom 24.12.2026: Ein Befehl der Eltern-App kam an, als sich die Box gerade ausschaltete
    #[test]
    fn eltern_seite_beim_ausschalten_ist_kein_programmfehler() {
        use crate::diagnose::ereignis::Stelle;
        let z = z();
        let mut b = Beobachter::default();
        let server = Ereignis::SeiteFehler { stelle: Stelle::Server, zeile: None };
        assert_eq!(befunde(&b.ereignis(0, &server, &z)), [Befund::SeiteFehler], "im Betrieb schon");
        b.ereignis(5_000, &Ereignis::AppEnde { grund: Grund::Ausschalten }, &z);
        assert!(b.ereignis(9_800, &server, &z).befunde.is_empty());
        // Ein Fehler im Skript der Seite hat mit dem Ausschalten nichts zu tun
        assert_eq!(befunde(&b.ereignis(9_900, &Ereignis::SeiteFehler { stelle: Stelle::App, zeile: Some(12) }, &z)), [Befund::SeiteFehler]);
    }

    #[test]
    fn start_ohne_ton_und_kein_internet() {
        let mut b = Beobachter::default();
        let mut z = z();
        z.netz.internet = Some(false);
        b.ereignis(0, &Ereignis::WiedergabeAngefordert { quelle: Quelle::Radio }, &z);
        let r = b.tick(15_000, &z);
        assert_eq!(befunde(&r), vec![Befund::StartOhneTon]);
        assert_eq!(r.befunde[0].ursache, Ursache::KeinInternet);
    }

    #[test]
    fn stumm() {
        let mut b = Beobachter::default();
        let mut z = z();
        b.signal(0, Signal::Status { laeuft: true, quelle: Some(Quelle::SpotifyPlaylist) }, &z);
        z.ton.laeuft = Some(false);
        assert!(b.tick(13_000, &z).befunde.is_empty());
        let r = b.tick(25_500, &z);
        assert_eq!(befunde(&r), vec![Befund::TonStumm]);
        assert!(b.tick(40_000, &z).befunde.is_empty(), "nur einmal je Wiedergabe");
    }
}
