//! Ohne Internet: ein klarer Hinweis nach dem Tipp statt langem Laden.
//!
//! Gefragt wird nur, wenn das Kind etwas angetippt hat und es nach `GEDULD` noch nicht spielt, oder wenn es nicht ging.
//! Nie im Takt, und nie bei etwas, das auf der Karte liegt. Spielt es schon, ist die Frage überflüssig: Ein kurzer
//! Aussetzer stört also nichts.
//!
//! „Kein Internet“ heißt: Weder der Sender oder Podcast, um den es geht, noch Spotify noch GitHub nimmt eine Verbindung
//! an (alle kennt die Box ohnehin, gesendet wird nichts). Antwortet einer, ist das Internet da, und es bleibt bei dem
//! Satz wie bisher: Ein langsamer Sender ist kein Ausfall, auch wenn die anderen beiden im Heimnetz gesperrt sind.

use std::time::Duration;

use super::{App, Internal, Screen};
use crate::diagnose::{self, ereignis::{AbsageGrund, AbsageWo}};
use crate::media::{MediaItem, Source};
use crate::player::Status;

pub(super) const KEIN_INTERNET: &str = "Das geht gerade nicht.\nDie Box hat kein Internet.";
/// So lange darf etwas laden, bevor die Box nachsieht
const GEDULD: Duration = Duration::from_millis(2500);
/// So lange wartet sie auf eine Verbindung (zusammen höchstens etwa 5 Sekunden)
const FRAGE: Duration = Duration::from_secs(2);
const ZIELE: [&str; 2] = ["api.spotify.com:443", "api.github.com:443"];
/// Wer öfter tippt, hört den Satz nicht jedes Mal
const SATZ_PAUSE: Duration = Duration::from_secs(10);

// (Tests: so antwortet das Internet; ohne Angabe wird in der Nachbildung nicht gefragt)
#[cfg(test)]
thread_local!(pub(super) static INTERNET: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) });

#[cfg(test)]
fn vorgabe() -> Option<bool> {
    INTERNET.get()
}
#[cfg(not(test))]
fn vorgabe() -> Option<bool> {
    None
}

/// Nimmt eines der Ziele in dieser Zeit eine Verbindung an?
pub(crate) async fn erreichbar(ziele: Vec<String>, frist: Duration) -> bool {
    let mut offen = tokio::task::JoinSet::new();
    for ziel in ziele {
        offen.spawn(async move {
            let Ok(adressen) = tokio::net::lookup_host(ziel).await else { return false };
            // (ein Werbeblocker im Heimnetz nennt für Gesperrtes 0.0.0.0: Das wäre die Box selbst)
            let adressen: Vec<_> = adressen.filter(|a| !a.ip().is_unspecified() && !a.ip().is_loopback()).collect();
            eine_nimmt_an(adressen).await
        });
    }
    tokio::time::timeout(frist, eines(offen)).await.unwrap_or(false)
}

/// Alle Adressen zugleich: Hängt die erste (gestörtes IPv6), zählt trotzdem die, die antwortet
async fn eine_nimmt_an(adressen: Vec<std::net::SocketAddr>) -> bool {
    let mut offen = tokio::task::JoinSet::new();
    for a in adressen {
        offen.spawn(async move { tokio::net::TcpStream::connect(a).await.is_ok() });
    }
    eines(offen).await
}

async fn eines(mut offen: tokio::task::JoinSet<bool>) -> bool {
    while let Some(r) = offen.join_next().await {
        if matches!(r, Ok(true)) {
            return true;
        }
    }
    false
}

/// Rechner und Anschluss einer Adresse (keine: `spotify:…`, eine Datei)
fn ziel(url: &str) -> Option<String> {
    let url = reqwest::Url::parse(url).ok()?;
    Some(format!("{}:{}", url.host_str()?, url.port_or_known_default()?))
}

fn quelle(i: &MediaItem) -> Option<&str> {
    match &i.source {
        Source::Radio { stream } => Some(stream),
        Source::Podcast { feed } => Some(feed),
        Source::Ard { .. } => Some(crate::episodes::ARD_ENDPOINT),
        _ => None,
    }
}

/// Worum es dem Kind ging
pub(super) enum Dann {
    /// Etwas lädt und soll spielen
    Start,
    /// Eine Liste lädt
    Liste,
    /// Es ging nicht: dieser Satz, wenn das Internet da ist
    Satz(String),
}

#[derive(Default)]
pub(super) struct Netz {
    nr: u64,
    frage: Option<crate::titel::Nachholen>,
    /// Beim letzten Mal fehlte das Internet: beim nächsten Tipp gleich nachsehen
    weg: bool,
    satz_da: String,
    satz_kommt: bool,
    gesagt: Option<(std::time::Instant, bool)>,
}

impl App {
    /// Das Kind wartet: nachsehen, ob es am Internet liegt
    pub(super) fn netz_fragen(&mut self, dann: Dann) {
        self.netz_egal();
        let vorgabe = vorgabe();
        if self.config.simulate && vorgabe.is_none() {
            if let Dann::Satz(text) = dann {
                self.popup(&text);
            }
            return;
        }
        let warten = if self.netz.weg || matches!(dann, Dann::Satz(_)) { Duration::ZERO } else { GEDULD };
        let (nr, tx, ziele) = (self.netz.nr, self.internal.clone(), self.netz_ziele());
        let frage = tokio::spawn(async move {
            tokio::time::sleep(warten).await;
            let da = match vorgabe {
                Some(da) => da,
                None => erreichbar(ziele, FRAGE).await,
            };
            let _ = tx.send(Internal::Netz { nr, dann, da });
        });
        self.netz.frage = Some(crate::titel::Nachholen(frage.abort_handle()));
    }

    fn netz_ziele(&self) -> Vec<String> {
        let mut urls: Vec<&str> = Vec::new();
        if let Some(c) = &self.current {
            urls.extend(c.episode.as_ref().map(|e| e.url.as_str()));
            urls.extend(self.media.item(&c.item).and_then(quelle));
        }
        if self.screen == Screen::List
            && let Some(l) = &self.list
        {
            urls.extend(l.artist.items.iter().filter_map(|id| self.media.item(id)).filter_map(quelle));
        }
        urls.into_iter().filter_map(ziel).take(3).chain(ZIELE.map(String::from)).collect()
    }

    /// Es spielt, oder das Kind wollte etwas anderes: Eine offene Frage gilt nicht mehr
    pub(super) fn netz_egal(&mut self) {
        self.netz.nr += 1;
        self.netz.frage = None;
    }

    /// Es ist etwas zu hören. Zählt einmal je Start (Meldungen über den Stand kommen laufend)
    pub(super) fn netz_spielt(&mut self) {
        if self.beginnt.is_none() {
            return;
        }
        if self.netz.frage.is_some() {
            self.netz_egal();
        }
        if !self.von_der_karte() {
            self.netz.weg = false;
            self.satz_vorab();
        }
    }

    /// Die laufende Folge liegt auf der Karte
    pub(super) fn von_der_karte(&self) -> bool {
        self.current.as_ref().and_then(|c| c.episode.as_ref()).is_some_and(|e| self.suche.offline.datei(&e.url).is_some())
    }

    pub(super) fn netz_antwort(&mut self, nr: u64, dann: Dann, da: bool) {
        if nr != self.netz.nr {
            return;
        }
        self.netz_egal();
        self.netz.weg = !da;
        match dann {
            Dann::Satz(text) if da => return self.popup(&text),
            // (steht schon in der Diagnose)
            Dann::Satz(_) => {}
            _ if da => return,
            Dann::Start => {
                if self.current.is_none() || self.now.status != Status::Loading {
                    return;
                }
                // (auch die Bestellung zurücknehmen: Sonst ginge es irgendwann von selbst los)
                self.stop_playing();
                if self.screen == Screen::Player {
                    self.go(if self.player_back == Screen::Player { Screen::Home } else { self.player_back });
                }
                diagnose::absage(AbsageWo::Abspielen, AbsageGrund::KeinInternet);
            }
            Dann::Liste => {
                if self.screen != Screen::List || self.list.as_ref().is_none_or(|l| !l.entries.is_empty()) {
                    return;
                }
                self.go(self.list_back);
                diagnose::absage(AbsageWo::Folgen, AbsageGrund::KeinInternet);
            }
        }
        self.popup(KEIN_INTERNET);
    }

    /// Satz zu einem Hinweis am Display. Tippt das Kind gleich wieder, steht nur das Bild da
    pub(super) fn hinweis_satz(&mut self, startet: bool) {
        let Some(text) = self.config.speech.hinweis(startet) else { return };
        if self.netz.gesagt.is_some_and(|(t, s)| s == startet && t.elapsed() < SATZ_PAUSE) {
            return;
        }
        self.netz.gesagt = Some((std::time::Instant::now(), startet));
        self.speak(super::ansagen::Kind::Hint, text);
    }

    /// Den Satz einmal holen, solange das Internet da ist: Sonst bliebe die Box gerade dann stumm, wenn er gebraucht wird.
    /// Nach dem Start, nach einer Änderung der Eltern und, falls es da nicht ging, sobald etwas spielt
    pub(super) fn satz_vorab(&mut self) {
        let c = &self.config.speech;
        let text = c.hint_text();
        let nachbildung = self.config.simulate && vorgabe().is_none();
        if !c.on || !c.hint || self.netz.satz_kommt || self.netz.satz_da == text || nachbildung {
            return;
        }
        self.netz.satz_kommt = true;
        let (http, tx, simuliert) = (self.http.clone(), self.internal.clone(), self.config.simulate);
        tokio::spawn(async move {
            let da = crate::sprache::prepare(&http, &text, simuliert).await.is_ok();
            let _ = tx.send(Internal::SatzDa(da.then_some(text)));
        });
    }

    pub(super) fn satz_ist_da(&mut self, text: Option<String>) {
        self.netz.satz_kommt = false;
        if let Some(text) = text {
            self.netz.satz_da = text;
        }
    }
}

#[cfg(test)]
mod tests;
