//! Für die Eltern-App: Ampel je Baustein und die Befunde der letzten 7 Tage im Klartext, jeweils mit einem
//! Satz, der weiterhilft.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::ereignis::{Befund, Ereignis, Inhalt, SignalStufe, SpotifyZ, Ursache, Zustand};
use crate::config::Config;

/// Titel und Hilfe-Satz eines Befunds
pub fn befund_text(b: Befund) -> (&'static str, &'static str) {
    match b {
        // (nur für den Bericht: stehen nicht in der Liste für die Eltern)
        Befund::LiedFalsch => ("Falsches Lied", "Die Box hat ein anderes Lied gespielt als angetippt."),
        Befund::AnzeigeAnders => ("Anzeige passte nicht", "Die Box zeigte etwas anderes, als lief."),
        Befund::StoppUnerwartet => ("Wiedergabe hörte von selbst auf", "Niemand hat gedrückt, und der Inhalt war nicht zu Ende."),
        Befund::StartOhneTon => ("Wiedergabe startete nicht", "Eine Kachel wurde angetippt, aber nach 15 Sekunden lief nichts."),
        Befund::WiedergabeFehler => ("Inhalt ließ sich nicht abspielen", "Der Abspieler hat einen Fehler gemeldet."),
        Befund::TonStumm => ("Spielt, aber ohne Ton", "Die Wiedergabe lief, das Tongerät war aber still."),
        Befund::SpotifyStartetNicht => ("Spotify-Player startete nicht", "Soloist hat sich beim Start gleich wieder beendet."),
        Befund::SpotifyAbsturz => ("Spotify-Player abgestürzt", "Soloist hat sich unerwartet beendet und wurde neu gestartet."),
        Befund::SpotifyWsAbbruch => ("Verbindung zum Spotify-Player abgerissen", "Die Box hat sich neu verbunden."),
        Befund::SpotifyNichtAngemeldet => ("Spotify nicht mehr verbunden", "In der Spotify-App die Box als Gerät wählen, damit sie sich wieder anmeldet."),
        Befund::SpotifyBefehlOhneAntwort => ("Spotify reagierte nicht", "Ein Abspiel-Befehl blieb ohne Antwort; die Box hat es erneut versucht."),
        Befund::SpotifyAbgelaufen => ("Spotify-Player abgelaufen", "Die Box lädt von selbst einen neuen Spotify-Player."),
        Befund::SpotifyErneuernFehler => ("Spotify-Player ließ sich nicht erneuern", "Die Box versucht es später noch einmal."),
        Befund::SpotifyHaengt => ("Spotify hing", "Die Box hat den Spotify-Player neu gestartet und an derselben Stelle weitergespielt."),
        Befund::SpotifyWeiterhoerenHing => ("Weiterhören bei Spotify hing", "Die Box hat ab der aktuellen Stelle weitergespielt."),
        Befund::MpvAbsturz => ("Podcast-/Radio-Player abgestürzt", "Er wurde neu gestartet."),
        Befund::Panik => ("Programmfehler", "Ein Teil der ZePoBox ist auf einen Fehler gelaufen. Die Stelle ist im Bericht vermerkt."),
        Befund::UnsauberBeendet => ("Box wurde nicht sauber beendet", "Absturz, zu wenig Speicher oder Strom weg (z. B. Stecker gezogen)."),
        Befund::UiHaengt => ("Display reagierte kurz nicht", "Die Oberfläche hing länger als eine Sekunde."),
        Befund::KernHaengt => ("Die Box reagierte nicht", "Der Kern der ZePoBox stand länger als 15 Sekunden: Tippen und Taster wirkten nicht."),
        Befund::SdFehler => ("Speicherkarte: Schreiben ging nicht", "Bitte die SD-Karte prüfen oder ersetzen."),
        Befund::AnzeigeFehler => ("Fehler am Display", "Das System meldet Fehler mit dem Display. Flackert oder verwischt das Bild? Dann bitte melden."),
        Befund::WlanVerbindenFehler => ("WLAN: Verbinden ging nicht", "Am Display noch einmal versuchen (lange auf das WLAN-Zeichen drücken)."),
        Befund::DienstGestoert => ("Ein Dienst im Internet antwortete nicht", "Suche, Ansagen oder Folgenlisten gingen zeitweise nicht. Oft hilft Abwarten."),
        Befund::AnsageStumm => ("Ansage war nicht zu hören", "Die Box konnte eine Ansage nicht abspielen."),
        Befund::SeiteFehler => ("Fehler in der Eltern-App", "Ein Teil der App ist auf einen Programmfehler gelaufen. Die Stelle ist im Bericht vermerkt."),
        Befund::KindKommtNichtWeiter => ("Am Display ging mehrmals etwas nicht", "Ein Kind hat etwas mehrmals versucht, und die Box musste jedes Mal absagen."),
        Befund::UpdateFehler => ("Update hat nicht geklappt", "Die Box läuft mit der vorigen Version weiter. Später noch einmal versuchen."),
    }
}

/// Ursache im Klartext, mit Tipp
pub fn ursache_text(u: Ursache) -> &'static str {
    match u {
        Ursache::Speicher => "Zu wenig Arbeitsspeicher.",
        Ursache::KeinInternet => "Die Box war nicht im Internet. Router und WLAN prüfen.",
        Ursache::WlanWeg => "Das WLAN war weg.",
        Ursache::WlanSchwach => "Schwaches WLAN. Die Box näher an den Router stellen oder einen Repeater nutzen.",
        Ursache::Unterspannung => "Zu wenig Strom. Ein stärkeres Netzteil verwenden (mindestens 2,5 A).",
        Ursache::Hitze => "Die Box war sehr warm. Nicht abdecken, Lüftungsschlitze frei halten.",
        Ursache::Abgelaufen => "Der Spotify-Player war abgelaufen (passiert alle 90 Tage, die Box erneuert ihn).",
        Ursache::Schluessel => "Spotify hat den Schlüssel nicht angenommen. Unter Einstellungen › Spotify neu eintragen.",
        Ursache::NichtGekoppelt => "Spotify ist mit keinem Konto verbunden.",
        Ursache::AnderesGeraet => "Spotify wurde auf einem anderen Gerät weitergespielt.",
        Ursache::SoloistFehler => "Fehler im Spotify-Player.",
        Ursache::SoloistHaengt => "Der Spotify-Player hing.",
        Ursache::StreamFehler => "Der Sender oder die Folge war nicht erreichbar.",
        Ursache::TonAusgang => "Tonausgabe gestört.",
        Ursache::SdKarte => "Problem mit der Speicherkarte.",
        Ursache::Programmfehler => "Fehler im Programm der ZePoBox.",
        Ursache::FalschesPasswort => "Das WLAN-Passwort stimmte nicht.",
        Ursache::NichtGefunden => "Das WLAN war nicht zu finden (zu weit weg oder ausgeschaltet).",
        Ursache::KeinEmpfaenger => "Kein WLAN-Empfänger bereit. Steckt der WLAN-Stick fest?",
        Ursache::Gegenstelle => "Der Dienst hat Fehler geschickt.",
        Ursache::AnzeigeTreiber => "Der Treiber des Displays meldet Fehler.",
        Ursache::StromWeg => "Die Box ging aus, ohne herunterzufahren (Stecker gezogen oder Akku leer).",
        Ursache::SpotifyPause => "Spotify nahm eine Weile keine Anfragen an. Was auf der Box ist, spielt weiter.",
        Ursache::Unklar => "Ursache noch unbekannt.",
    }
}

/// Befunde und Ereignisse eines Tages aus seiner Datei
struct Tag {
    befunde: Vec<(Befund, Ursache)>,
    ereignisse: Vec<Ereignis>,
}

fn tag_lesen(text: &str) -> Tag {
    let mut t = Tag { befunde: Vec::new(), ereignisse: Vec::new() };
    for z in super::datei::zeilen(text) {
        match z.inhalt {
            Inhalt::Befund(b) => t.befunde.push((b.b, b.ursache)),
            Inhalt::Ereignis(e) => t.ereignisse.push(e),
            _ => {}
        }
    }
    t
}

fn ampel(bereich: &str, stufe: &str, text: &str) -> Value {
    json!({ "bereich": bereich, "stufe": stufe, "text": text })
}

pub fn uebersicht(z: Option<&Zustand>, tage: &[String], config: &Config, zuletzt: Option<String>) -> Value {
    let tage: Vec<Tag> = tage.iter().map(|t| tag_lesen(t)).collect();
    let heute = tage.first();
    let zaehle = |f: &dyn Fn(Befund) -> bool| heute.map(|t| t.befunde.iter().filter(|(b, _)| f(*b)).count()).unwrap_or(0);
    let ereignisse = |f: &dyn Fn(&Ereignis) -> bool| heute.map(|t| t.ereignisse.iter().filter(|e| f(e)).count()).unwrap_or(0);
    let stufe = |n: usize, rot: usize| if n == 0 { "gruen" } else if n >= rot { "rot" } else { "gelb" };
    let mal = |n: usize| if n == 1 { "einmal".to_string() } else { format!("{n}-mal") };

    let mut liste = Vec::new();
    if let Some(z) = z {
        // Spotify
        let n = zaehle(&|b| format!("{b:?}").starts_with("Spotify"));
        liste.push(match z.spotify.zustand {
            SpotifyZ::Aus | SpotifyZ::KeinSchluessel => ampel("Spotify", "grau", "Nicht eingerichtet."),
            SpotifyZ::Defekt => ampel("Spotify", "rot", "Der Spotify-Player geht gerade nicht."),
            _ if n > 0 => ampel("Spotify", stufe(n, 3), &format!("Heute {} ein Problem.", mal(n))),
            SpotifyZ::NichtGekoppelt => ampel("Spotify", "gelb", "Läuft, aber mit keinem Konto verbunden."),
            _ => ampel("Spotify", "gruen", "Keine Probleme heute."),
        });
        // Wiedergabe
        let n = zaehle(&|b| matches!(b, Befund::StoppUnerwartet | Befund::StartOhneTon | Befund::WiedergabeFehler | Befund::TonStumm | Befund::MpvAbsturz));
        liste.push(ampel("Wiedergabe", stufe(n, 3), &if n == 0 { "Keine Probleme heute.".into() } else { format!("Heute {} gehakt.", mal(n)) }));
        // Display
        let n = zaehle(&|b| b == Befund::AnzeigeFehler);
        liste.push(if n == 0 { ampel("Display", "gruen", "Keine Fehler gemeldet.") } else { ampel("Display", "gelb", "Das System meldet Fehler mit dem Display.") });
        // Netz
        let weg = ereignisse(&|e| matches!(e, Ereignis::WlanWeg | Ereignis::InternetWeg));
        liste.push(if !z.netz.wlan {
            ampel("Internet & WLAN", "rot", "Kein WLAN.")
        } else if z.netz.internet == Some(false) {
            ampel("Internet & WLAN", "rot", "WLAN da, aber kein Internet.")
        } else if z.netz.signal == Some(SignalStufe::Schwach) {
            ampel("Internet & WLAN", "gelb", "Schwaches WLAN. Die Box näher an den Router stellen.")
        } else if weg > 0 {
            ampel("Internet & WLAN", stufe(weg, 3), &format!("Heute {} unterbrochen.", mal(weg)))
        } else {
            ampel("Internet & WLAN", "gruen", "Verbunden.")
        });
        // Strom
        let unter = ereignisse(&|e| matches!(e, Ereignis::Unterspannung));
        liste.push(match (z.system.unterspannung, z.system.unterspannung_seit_start) {
            (None, _) => ampel("Stromversorgung", "grau", "Nicht messbar."),
            (Some(true), _) => ampel("Stromversorgung", "rot", "Zu wenig Strom. Ein stärkeres Netzteil verwenden (mindestens 2,5 A)."),
            (_, Some(true)) => ampel("Stromversorgung", "gelb", &format!("Seit dem Start {}zu wenig Strom. Netzteil prüfen.", if unter > 0 { format!("{} ", mal(unter)) } else { String::new() })),
            _ => ampel("Stromversorgung", "gruen", "In Ordnung."),
        });
        // Temperatur
        liste.push(match z.system.temp_c {
            None => ampel("Temperatur", "grau", "Nicht messbar."),
            Some(c) if c >= 80 => ampel("Temperatur", "rot", &format!("Sehr warm ({c} °C). Nicht abdecken.")),
            Some(c) if c >= 70 => ampel("Temperatur", "gelb", &format!("Warm ({c} °C).")),
            Some(c) => ampel("Temperatur", "gruen", &format!("{c} °C")),
        });
        // Speicher
        let oom = ereignisse(&|e| matches!(e, Ereignis::OomKill { .. }));
        liste.push(match z.system.ram_frei_mb {
            _ if oom > 0 => ampel("Arbeitsspeicher", "rot", &format!("Heute {} voll gelaufen.", mal(oom))),
            None => ampel("Arbeitsspeicher", "grau", "Nicht messbar."),
            Some(m) if m <= 50 => ampel("Arbeitsspeicher", "gelb", &format!("Fast voll ({m} MB frei).")),
            Some(m) => ampel("Arbeitsspeicher", "gruen", &format!("{m} MB frei")),
        });
        // Programm
        let n = zaehle(&|b| matches!(b, Befund::Panik | Befund::UnsauberBeendet | Befund::UiHaengt | Befund::KernHaengt | Befund::SdFehler | Befund::SeiteFehler | Befund::UpdateFehler));
        liste.push(ampel("Programm & Speicherkarte", stufe(n, 2), &if n == 0 { "Keine Probleme heute.".into() } else { format!("Heute {} ein Problem.", mal(n)) }));
    }

    // Befunde der letzten 7 Tage, zusammengefasst
    let mut befunde = Vec::new();
    for (n, tag) in tage.iter().enumerate() {
        let mut gezaehlt: BTreeMap<(Befund, String), (Ursache, usize)> = BTreeMap::new();
        for (b, u) in tag.befunde.iter().filter(|(b, _)| !matches!(b, Befund::LiedFalsch | Befund::AnzeigeAnders)) {
            gezaehlt.entry((*b, format!("{u:?}"))).or_insert((*u, 0)).1 += 1;
        }
        for ((b, _), (u, anzahl)) in gezaehlt {
            let (titel, hilfe) = befund_text(b);
            befunde.push(json!({
                "tag": n,
                "titel": titel,
                "hilfe": hilfe,
                "ursache": ursache_text(u),
                "unklar": u == Ursache::Unklar,
                "anzahl": anzahl,
            }));
        }
    }

    json!({
        "ampel": liste,
        "befunde": befunde,
        "senden": config.diagnose.senden,
        "gefragt": config.diagnose.gefragt,
        "empfang": super::senden::bereit(),
        "zuletzt": zuletzt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnose::ereignis::{BefundZeile, Netz, Quelle, Sicher, Zeile};

    #[test]
    fn befunde_werden_zusammengefasst() {
        let b = |t| {
            serde_json::to_string(&Zeile {
                lauf: 1,
                t,
                inhalt: Inhalt::Befund(BefundZeile {
                    b: Befund::StoppUnerwartet,
                    ursache: Ursache::WlanSchwach,
                    sicher: Sicher::Mittel,
                    quelle: Some(Quelle::SpotifyAlbum),
                    vorher_ab_t: 0,
                    zustand: Zustand::default(),
                }),
            })
            .unwrap()
        };
        let heute = format!("{}\n{}\n", b(1), b(2));
        let z = Zustand { netz: Netz { wlan: true, internet: Some(true), signal: Some(SignalStufe::Gut) }, ..Zustand::default() };
        let v = uebersicht(Some(&z), &[heute, String::new()], &Config::default(), None);
        assert_eq!(v["befunde"][0]["anzahl"], 2);
        assert_eq!(v["befunde"][0]["tag"], 0);
        let wg = v["ampel"].as_array().unwrap().iter().find(|a| a["bereich"] == "Wiedergabe").unwrap();
        assert_eq!(wg["stufe"], "gelb");
        assert_eq!(wg["text"], "Heute 2-mal gehakt.");
    }
}
