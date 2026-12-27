//! Beschädigte Dateien der Box (SD-Karte): Bibliothek, Spotify-Abos, Hörstände, Spielzeit, Einstellungen, Anmeldung.
//!
//! Lässt sich eine davon beim Start nicht lesen, nimmt die Box ihre Kopie (`kopien.rs`); gibt es keine, beginnt sie damit
//! neu. Die alte kommt zur Seite (`…-unlesbar.json`), sonst überschriebe das nächste Speichern, was sich vielleicht noch
//! retten lässt. Und die Eltern erfahren es: Ohne die Spielzeit-Regeln gilt keine Begrenzung mehr. Der Hinweis bleibt, bis
//! sie ihn angetippt haben. Gültige Daten ersetzt eine Kopie nie.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::de::DeserializeOwned;

use crate::config::Config;
use crate::history::History;
use crate::kopien::{self, Was};
use crate::media::MediaList;
use crate::playtime::Saved;
use crate::spotify_sync::{MARK, SyncSettings, uri_of};
use crate::state::State;

/// Nur einer zur Zeit ändert die Liste
static LISTE: Mutex<()> = Mutex::new(());

fn liste(config: &Config) -> PathBuf {
    config.data_dir.join("schaden.json")
}

/// Was beschädigt war und die Eltern noch nicht gesehen haben („spielzeit“, „hoerstaende“ …; „…-kopie“: Die Box nimmt
/// die Kopie)
pub fn offen(config: &Config) -> Vec<String> {
    std::fs::read(liste(config)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn merken(config: &Config, was: &[String]) -> std::io::Result<()> {
    if was.is_empty() {
        return match std::fs::remove_file(liste(config)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    crate::state::write_atomic(&liste(config), &serde_json::to_vec(was).map_err(std::io::Error::other)?)
}

/// Die Eltern haben den Hinweis angetippt
pub fn gesehen(config: &Config, was: &str) -> std::io::Result<()> {
    let _einer = LISTE.lock().unwrap_or_else(|e| e.into_inner());
    let mut alle = offen(config);
    let vorher = alle.len();
    alle.retain(|x| x != was);
    if alle.len() == vorher { Ok(()) } else { merken(config, &alle) }
}

/// Beim Start, bevor jemand die Dateien liest oder schreibt
pub fn pruefen(config: &Config) {
    let _einer = LISTE.lock().unwrap_or_else(|e| e.into_inner());
    let mut alle = offen(config);
    let mut neu = false;
    let mut bibliothek_aelter = false;
    for was in Was::ALLE {
        let hinweis = mit_kopie(config, was, bibliothek_aelter);
        bibliothek_aelter |= was == Was::Bibliothek && hinweis.is_some();
        if let Some(hinweis) = hinweis
            && !alle.contains(&hinweis)
        {
            // (es gilt, was zuletzt geschah: „verloren“ und „aus der Kopie“ zugleich verwirrte nur)
            alle.retain(|x| x.trim_end_matches("-kopie") != was.name());
            alle.push(hinweis);
            neu = true;
        }
    }
    for (was, datei, grund) in [
        ("zaehler", config.playtime_state_file(), kaputt::<Saved>(&config.playtime_state_file(), |_| Ok(()))),
        ("anmeldung", config.auth_file(), kaputt::<crate::auth::Stored>(&config.auth_file(), |_| Ok(()))),
        ("verlauf", config.history_file(), kaputt::<History>(&config.history_file(), |_| Ok(()))),
        ("hoerstaende", config.state_file(), kaputt::<State>(&config.state_file(), |_| Ok(()))),
    ] {
        let Some(grund) = grund else { continue };
        log::error!("{} unlesbar ({grund}), beginne neu", datei.display());
        beiseite(&datei);
        // (der Hör-Verlauf ist kein Verlust, den die Eltern beheben könnten: Protokoll genügt)
        if was != "verlauf" && !alle.iter().any(|x| x == was) {
            alle.push(was.into());
            neu = true;
        }
    }
    if neu
        && let Err(e) = merken(config, &alle)
    {
        log::warn!("Hinweis auf beschädigte Dateien nicht gemerkt: {e}");
    }
}

/// Fehlt eine Datei oder ist sie unlesbar: durch ihre Kopie ersetzen. Gibt den Hinweis für die Eltern zurück
/// (`bibliothek_aelter`: Auch die Bibliothek ist gerade ersetzt, vielleicht durch einen anderen Stand als die Abos)
fn mit_kopie(config: &Config, was: Was, bibliothek_aelter: bool) -> Option<String> {
    let datei = was.datei(config);
    let grund = was.kaputt(&datei);
    let kopie = kopien::holen(config, was);
    match &grund {
        Some(g) => log::error!("{} unlesbar ({g})", datei.display()),
        None if datei.exists() || kopie.is_none() => return None,
        None => log::error!("{} fehlt", datei.display()),
    }
    let da = |b: &[u8]| crate::state::write_atomic(&datei, b).map_err(|e| log::error!("Kopie nicht übernommen: {e}")).is_ok();
    let genommen = match was {
        // (vor der Bibliothek: Bricht es hier ab, ist beim nächsten Start noch alles da, um es zu wiederholen)
        Was::Bibliothek => {
            let list = kopie.as_deref().and_then(|b| serde_json::from_slice::<MediaList>(b).ok()).unwrap_or_default();
            abos_an_bibliothek(config, &list);
            grund.iter().for_each(|_| beiseite(&datei));
            kopie.is_some_and(|b| da(&b))
        }
        Was::Abos => {
            let list = MediaList::load(&config.media_file()).unwrap_or_default();
            let passt = |b: &[u8]| serde_json::from_slice::<SyncSettings>(b).is_ok_and(|s| kennt_alle(&s, &list));
            // (kennt die Kopie nicht alles, gehört ab jetzt alles den Eltern; dann nimmt auch sie nichts weg)
            if !kopie.as_deref().is_some_and(passt) && !eigene_eintraege(config, list.clone()) {
                // (lieber beim nächsten Start noch einmal: Solange die Datei unlesbar ist, ruht der Abgleich)
                return grund.map(|_| was.name().into());
            }
            grund.iter().for_each(|_| beiseite(&datei));
            let genommen = kopie.is_some_and(|b| da(&b));
            if genommen && bibliothek_aelter {
                abos_an_bibliothek(config, &list);
            }
            genommen
        }
        _ => {
            grund.iter().for_each(|_| beiseite(&datei));
            kopie.is_some_and(|b| da(&b))
        }
    };
    if genommen {
        log::warn!("… es gilt die Kopie");
        if matches!(was, Was::Bibliothek | Was::Abos) {
            crate::diagnose::startseite::kopie_eingesprungen(config);
        }
    }
    Some(if genommen { format!("{}-kopie", was.name()) } else { was.name().into() })
}

/// Die Bibliothek ist älter als die Abos: Was in ihr fehlt, haben nicht die Eltern gelöscht. Der Abgleich darf es wieder
/// anlegen
fn abos_an_bibliothek(config: &Config, list: &MediaList) {
    let datei = &config.spotify.sync_file;
    let Ok(mut sync) = SyncSettings::lesen(datei) else { return };
    let vorher = sync.known.len();
    sync.known.retain(|u| list.items.iter().any(|i| uri_of(i) == Some(u)));
    if sync.known.len() != vorher
        && let Err(e) = sync.save(datei)
    {
        log::warn!("Abos nicht angepasst: {e}");
    }
}

/// Kennen diese Abos jeden abgeglichenen Eintrag? Sonst nähme der nächste Abgleich weg, was seit der Kopie dazukam
fn kennt_alle(sync: &SyncSettings, list: &MediaList) -> bool {
    list.items.iter().filter(|i| i.sync == MARK).all(|i| uri_of(i).is_some_and(|u| sync.known.iter().any(|k| k == u)))
}

/// Die Abos sind verloren: Was sie angelegt haben, gehört ab jetzt den Eltern. So bleibt alles auf der Box
fn eigene_eintraege(config: &Config, mut list: MediaList) -> bool {
    if !list.items.iter().any(|i| i.sync == MARK) {
        return true;
    }
    for i in list.items.iter_mut().filter(|i| i.sync == MARK) {
        i.sync.clear();
    }
    let geschrieben = serde_json::to_vec_pretty(&list).map_err(std::io::Error::other).and_then(|b| crate::state::write_atomic(&config.media_file(), &b));
    geschrieben.map_err(|e| log::error!("Bibliothek nicht geschrieben: {e}")).is_ok()
}

/// Eine unlesbare Datei zur Seite legen (immer unter demselben Namen: Es sammelt sich nichts an)
pub fn beiseite(datei: &Path) {
    let ziel = datei.with_file_name(format!("{}-unlesbar.json", datei.file_stem().unwrap_or_default().to_string_lossy()));
    match std::fs::rename(datei, &ziel) {
        Ok(()) => log::warn!("… die alte liegt als {}", ziel.display()),
        Err(e) => log::warn!("… nicht zur Seite gelegt: {e}"),
    }
}

/// Warum sich die Datei nicht lesen lässt (None: in Ordnung oder nicht da)
pub fn kaputt<T: DeserializeOwned>(datei: &Path, gilt: impl Fn(T) -> Result<(), String>) -> Option<String> {
    let lesen = || std::fs::read(datei);
    // (ein einzelner Lesefehler der Karte ist noch kein Schaden)
    let inhalt = match lesen().or_else(|_| lesen()) {
        Ok(b) => b,
        Err(e) => return (e.kind() != std::io::ErrorKind::NotFound).then(|| e.to_string()),
    };
    gueltig(&inhalt, gilt).err()
}

pub fn gueltig<T: DeserializeOwned>(inhalt: &[u8], gilt: impl Fn(T) -> Result<(), String>) -> Result<(), String> {
    serde_json::from_slice::<T>(inhalt).map_err(|e| e.to_string()).and_then(gilt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playtime::Rules;

    /// Abgeschnitten, falsche Art, leer, kein Text: Die Box beginnt neu, die alte Datei bleibt erhalten, auch wenn danach
    /// gespeichert wird, und die Eltern erfahren es genau einmal
    #[test]
    fn beschaedigte_dateien_kommen_zur_seite() {
        let dir = std::env::temp_dir().join(format!("zepobox-schaden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = Config { data_dir: dir.clone(), media_file: None, ..Config::default() };
        pruefen(&config);
        assert!(offen(&config).is_empty(), "neue Box: kein Schaden");
        let dateien = [("spielzeit", config.playtime_file()), ("einstellungen", config.parent_settings_file()), ("hoerstaende", config.state_file()), ("verlauf", config.history_file()), ("zaehler", config.playtime_state_file()), ("anmeldung", config.auth_file())];
        for inhalt in [&br#"{"resume":{"k1":{"tra"#[..], b"[1,2", b"\"viel\"", b"", b"\xff\xfe"] {
            for (_, datei) in &dateien {
                std::fs::write(datei, inhalt).unwrap();
            }
            pruefen(&config);
            assert_eq!(offen(&config), ["spielzeit", "einstellungen", "zaehler", "anmeldung", "hoerstaende"]);
            for (was, datei) in &dateien {
                assert!(!datei.exists(), "{was}");
                let beiseite = datei.with_file_name(format!("{}-unlesbar.json", datei.file_stem().unwrap().to_str().unwrap()));
                std::fs::write(datei, "{}").unwrap();
                assert_eq!(std::fs::read(beiseite).unwrap(), inhalt, "{was}");
            }
        }
        // (bleibt über das Ausschalten hinaus, bis es gesehen ist)
        pruefen(&config);
        assert_eq!(offen(&config).len(), 5);
        gesehen(&config, "zaehler").unwrap();
        gesehen(&config, "anmeldung").unwrap();
        gesehen(&config, "spielzeit").unwrap();
        gesehen(&config, "gibt es nicht").unwrap();
        assert_eq!(offen(&config), ["einstellungen", "hoerstaende"]);
        gesehen(&config, "einstellungen").unwrap();
        gesehen(&config, "hoerstaende").unwrap();
        assert!(offen(&config).is_empty() && !liste(&config).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn eintrag(id: &str, sync: &str) -> String {
        format!(r#"{{"id":"{id}","artist":"","title":"{id}","category":"music","cover":"","sync":"{sync}","source":{{"kind":"spotify","uri":"{}"}}}}"#, uri(id))
    }

    fn uri(id: &str) -> String {
        format!("spotify:album:{id:0<22}")
    }

    fn bibliothek(eintraege: &[(&str, &str)]) -> String {
        format!(r#"{{"items":[{}]}}"#, eintraege.iter().map(|(i, s)| eintrag(i, s)).collect::<Vec<_>>().join(","))
    }

    fn abos(known: &[&str]) -> String {
        serde_json::json!({ "enabled": false, "known": known.iter().map(|k| uri(k)).collect::<Vec<_>>() }).to_string()
    }

    fn leere_box(name: &str) -> Config {
        let dir = std::env::temp_dir().join(format!("zepobox-schaden-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = Config { data_dir: dir.clone(), media_file: None, ..Config::default() };
        c.spotify.sync_file = dir.join("spotify-sync.json");
        c
    }

    /// Beschädigt oder verschwunden: Die Kopie gilt, und die Eltern erfahren es. Ohne Kopie wie bisher
    #[test]
    fn kopie_springt_ein() {
        for weg in [false, true] {
            let c = leere_box("kopie");
            let mut regeln = crate::playtime::Rules::default();
            regeln.limit.minutes[2] = 45;
            std::fs::write(c.media_file(), bibliothek(&[("a", "")])).unwrap();
            std::fs::write(c.playtime_file(), serde_json::to_vec(&regeln).unwrap()).unwrap();
            std::fs::write(c.parent_settings_file(), r#"{"volume_max":33}"#).unwrap();
            std::fs::write(&c.spotify.sync_file, abos(&["a"])).unwrap();
            let dateien = Was::ALLE.map(|w| w.datei(&c));
            let vorher = dateien.each_ref().map(|d| std::fs::read(d).unwrap());
            pruefen(&c);
            assert!(offen(&c).is_empty());
            kopien::auffrischen(&c);
            for d in &dateien {
                if weg { std::fs::remove_file(d).unwrap() } else { std::fs::write(d, "{\"it").unwrap() }
            }
            pruefen(&c);
            assert_eq!(offen(&c), ["bibliothek-kopie", "abos-kopie", "spielzeit-kopie", "einstellungen-kopie"]);
            assert_eq!(dateien.each_ref().map(|d| std::fs::read(d).unwrap()), vorher);
            // auch die Kopien weg: neu beginnen, ein Hinweis je Datei
            for w in Was::ALLE {
                kopien::weg(&c, w).unwrap();
                std::fs::write(w.datei(&c), "").unwrap();
            }
            pruefen(&c);
            assert_eq!(offen(&c), ["bibliothek", "abos", "spielzeit", "einstellungen"]);
            assert!(dateien.iter().all(|d| !d.exists()));
            let _ = std::fs::remove_dir_all(&c.data_dir);
        }
    }

    /// Gültige Daten ersetzt eine Kopie nie, auch nicht eine leere Bibliothek
    #[test]
    fn kopie_ersetzt_nichts_gueltiges() {
        let c = leere_box("gueltig");
        std::fs::write(c.media_file(), bibliothek(&[("a", "")])).unwrap();
        std::fs::write(c.parent_settings_file(), r#"{"volume_max":33}"#).unwrap();
        kopien::auffrischen(&c);
        std::fs::write(c.media_file(), r#"{"items":[]}"#).unwrap();
        std::fs::write(c.parent_settings_file(), "{}").unwrap();
        pruefen(&c);
        assert!(offen(&c).is_empty());
        assert_eq!(std::fs::read_to_string(c.media_file()).unwrap(), r#"{"items":[]}"#);
        assert_eq!(std::fs::read_to_string(c.parent_settings_file()).unwrap(), "{}");
        let _ = std::fs::remove_dir_all(&c.data_dir);
    }

    /// Springt die Bibliothek auf ihre Kopie zurück, sagt die Diagnose, woher der Eintrag kommt
    #[test]
    fn kopie_ist_als_ausloeser_genannt() {
        use crate::diagnose::startseite;
        let c = leere_box("ausloeser");
        std::fs::write(c.media_file(), bibliothek(&[("a", "")])).unwrap();
        kopien::auffrischen(&c);
        startseite::beim_start(&c, "a");
        std::fs::write(c.media_file(), bibliothek(&[])).unwrap();
        startseite::pruefen(&c);
        std::fs::write(c.media_file(), "{").unwrap();
        pruefen(&c);
        startseite::beim_start(&c, "a");
        assert_eq!(startseite::tests::zuletzt(), Some(crate::diagnose::ereignis::Ausloeser::Kopie));
        let _ = std::fs::remove_dir_all(&c.data_dir);
    }

    /// Abos beschädigt: Kein Eintrag geht verloren, auch keiner, den die Kopie noch nicht kennt
    #[test]
    fn beschaedigte_abos_nehmen_nichts_weg() {
        // die Kopie kennt alles: Sie gilt
        let c = leere_box("abos");
        std::fs::write(c.media_file(), bibliothek(&[("a", MARK)])).unwrap();
        std::fs::write(&c.spotify.sync_file, abos(&["a"])).unwrap();
        kopien::auffrischen(&c);
        std::fs::write(&c.spotify.sync_file, "{").unwrap();
        pruefen(&c);
        assert_eq!(offen(&c), ["abos-kopie"]);
        assert_eq!(SyncSettings::lesen(&c.spotify.sync_file).unwrap().known, [uri("a")]);
        gesehen(&c, "abos-kopie").unwrap();
        // seitdem kam etwas dazu: Alles bleibt, als eigene Einträge, und die Abos der Kopie gelten
        std::fs::write(c.media_file(), bibliothek(&[("a", MARK), ("n", MARK)])).unwrap();
        std::fs::write(&c.spotify.sync_file, "{").unwrap();
        pruefen(&c);
        assert_eq!(offen(&c), ["abos-kopie"]);
        let mut list = MediaList::load(&c.media_file()).unwrap();
        assert_eq!(list.items.iter().map(|i| (i.id.as_str(), i.sync.as_str())).collect::<Vec<_>>(), [("a", ""), ("n", "")]);
        // (beim nächsten Start bleibt es dabei, und der nächste Abgleich nimmt nichts weg, auch nichts doppelt dazu)
        let vorher = std::fs::read(&c.spotify.sync_file).unwrap();
        pruefen(&c);
        assert_eq!((offen(&c), std::fs::read(&c.spotify.sync_file).unwrap()), (vec!["abos-kopie".into()], vorher));
        let mut sync = SyncSettings::lesen(&c.spotify.sync_file).unwrap();
        for ids in [&["a", "n"][..], &[]] {
            let wanted: Vec<_> = ids.iter().map(|i| crate::spotify_sync::Wanted { uri: uri(i), title: (*i).into(), artist: String::new(), cover: String::new(), category: "music".into() }).collect();
            crate::spotify_sync::apply(&mut list, &wanted, &Default::default(), &mut sync, true, 100);
            assert!(list.items.len() == 2 && sync.hidden.is_empty());
        }
        // die Karte nimmt nichts an: Die Datei bleibt unlesbar liegen, und niemand gleicht damit ab
        std::fs::write(c.media_file(), bibliothek(&[("n", MARK)])).unwrap();
        std::fs::write(&c.spotify.sync_file, "{").unwrap();
        let sperre = c.media_file().with_extension("neu");
        std::fs::create_dir_all(sperre.join("x")).unwrap();
        pruefen(&c);
        assert!(SyncSettings::lesen(&c.spotify.sync_file).is_err());
        let _ = std::fs::remove_dir_all(&c.data_dir);
    }

    /// Bibliothek aus der Kopie: Was seitdem dazukam, gilt nicht als von den Eltern gelöscht
    #[test]
    fn bibliothek_aus_der_kopie_versteckt_nichts() {
        let c = leere_box("bib");
        std::fs::write(c.media_file(), bibliothek(&[("a", MARK)])).unwrap();
        kopien::auffrischen(&c);
        std::fs::write(&c.spotify.sync_file, abos(&["a", "n"])).unwrap();
        std::fs::write(c.media_file(), "").unwrap();
        pruefen(&c);
        assert_eq!(offen(&c), ["bibliothek-kopie"]);
        let mut list = MediaList::load(&c.media_file()).unwrap();
        let mut sync = SyncSettings::lesen(&c.spotify.sync_file).unwrap();
        let wanted = ["a", "n"].map(|i| crate::spotify_sync::Wanted { uri: uri(i), title: i.into(), artist: String::new(), cover: String::new(), category: "music".into() });
        crate::spotify_sync::apply(&mut list, &wanted, &Default::default(), &mut sync, true, 100);
        assert_eq!(list.items.len(), 2, "kommt mit dem nächsten Abgleich wieder");
        assert!(sync.hidden.is_empty());
        let _ = std::fs::remove_dir_all(&c.data_dir);
    }

    /// Jede Datei, die das Programm kennt, ist hier eingeordnet. Eine neue lässt den Test scheitern, bis jemand entschieden
    /// hat, was bei einem Schaden gilt
    #[test]
    fn jede_datei_ist_eingeordnet() {
        // mit Kopie · beiseite und gemeldet (Verlauf: nur Protokoll)
        const GEPRUEFT: &[&str] = &["media", "spotify-sync", "playtime", "settings", "playtime-state", "auth", "state", "history"];
        // eigene Regel an der Ladestelle (Suche und Wünsche, Folgen, Home Assistant, Spotify-Zugang)
        const EIGENE_REGEL: &[&str] = &[
            "suche-vorrat", "suche-ereignisse", "suche-playlists", "wuensche", "wuensche-archiv", "startreihenfolge", "index", "geschuetzt", "clients", "device", "tls", "spotify-konto", "spotify-suche",
            "mupibox-rest", "mupibox-vorlage",
        ];
        // holt oder bildet sich die Box neu
        const VERZICHTBAR: &[&str] = &[
            "absturz", "schaden", "suche-seiten", "startseite-stand", "spotify-abgleich", "playlists-abgleich", "spotify-anfragen", "spotify-sperre", "teil", "stand", "setup", "poweruser-freigabe", "poweruser-stand", "settings-vorher", "starts",
        ];
        // im Backup der MuPiBox, nicht auf der Karte der Box
        const FREMD: &[&str] = &["data", "mupiboxconfig", "search-playlists", "search-pool", "start-order", "wishes", "wishes-archive"];
        fn lesen(ordner: &Path, neu: &mut std::collections::BTreeSet<String>) {
            for e in std::fs::read_dir(ordner).unwrap().map(|e| e.unwrap().path()) {
                if e.is_dir() {
                    lesen(&e, neu);
                } else if e.extension().is_some_and(|x| x == "rs") && e.file_name().is_some_and(|n| n != "tests.rs") {
                    let text = std::fs::read_to_string(&e).unwrap();
                    let text = text.split("\nmod tests {").next().unwrap();
                    for (i, _) in text.match_indices(".json\"") {
                        let name = text[..i].rsplit('"').next().unwrap();
                        let bekannt = [GEPRUEFT, EIGENE_REGEL, VERZICHTBAR, FREMD].iter().any(|l| l.contains(&name));
                        if !bekannt && !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '-') && !name.ends_with("-unlesbar") {
                            neu.insert(format!("{name}.json ({})", e.display()));
                        }
                    }
                }
            }
        }
        let mut neu = Default::default();
        lesen(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut neu);
        assert!(neu.is_empty(), "nicht eingeordnet: {neu:?}");
    }

    /// Beide beschädigt, die neuere Kopie der Bibliothek auch: Die ältere gilt, und was nur die Abos kennen, gilt nicht als
    /// von den Eltern gelöscht
    #[test]
    fn bibliothek_und_abos_aus_verschiedenen_staenden() {
        let c = leere_box("beide");
        let kopie = |n: &str| c.data_dir.join("kopien").join(n);
        std::fs::create_dir_all(kopie("")).unwrap();
        std::fs::write(kopie("bibliothek-woche.json"), bibliothek(&[("a", MARK)])).unwrap();
        std::fs::write(kopie("bibliothek-gestern.json"), "{").unwrap();
        std::fs::write(kopie("abos-gestern.json"), abos(&["a", "n"])).unwrap();
        std::fs::write(c.media_file(), "{").unwrap();
        std::fs::write(&c.spotify.sync_file, "{").unwrap();
        pruefen(&c);
        assert_eq!(offen(&c), ["bibliothek-kopie", "abos-kopie"]);
        assert_eq!(MediaList::load(&c.media_file()).unwrap().items.len(), 1);
        assert_eq!(SyncSettings::lesen(&c.spotify.sync_file).unwrap().known, [uri("a")]);
        let _ = std::fs::remove_dir_all(&c.data_dir);
    }

    /// Gute Dateien bleiben, wo sie sind, und gelten weiter
    #[test]
    fn gute_dateien_bleiben() {
        let dir = std::env::temp_dir().join(format!("zepobox-schaden-gut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = Config { data_dir: dir.clone(), media_file: None, ..Config::default() };
        let mut regeln = Rules::default();
        regeln.limit.minutes[2] = 45;
        std::fs::write(config.playtime_file(), serde_json::to_vec(&regeln).unwrap()).unwrap();
        std::fs::write(config.parent_settings_file(), r#"{"volume_max":33}"#).unwrap();
        std::fs::write(config.state_file(), r#"{"volume":12}"#).unwrap();
        pruefen(&config);
        assert!(offen(&config).is_empty());
        assert_eq!(Rules::load(&config.playtime_file()).limit.minutes[2], 45);
        assert_eq!(State::load(&config.state_file()).volume, Some(12));
        let mut c = config.clone();
        c.apply_parent_settings();
        assert_eq!(c.volume.max, 33);
        let _ = std::fs::remove_dir_all(dir);
    }
}
