//! Nachstell-Tests der Tester: jeder beschreibt das ERWARTETE Verhalten; schlägt er fehl, ist der Fehler bestätigt.
use super::suche::tests::play;
use super::*;
use crate::config::SearchConfig;
use crate::episodes::Show;

fn folge(id: &str) -> Episode {
    Episode { id: id.into(), title: format!("Folge {id}"), url: format!("https://feed.example/{id}.mp3"), duration: 1000, date: String::new(), published: 0, image: String::new(), ..Default::default() }
}

fn podcast(app: &mut App) {
    app.media.items.push(MediaItem {
        id: "p1".into(), artist: String::new(), title: "Forscherfunk".into(), category: "other".into(), cover: String::new(),
        source: Source::Podcast { feed: "https://feed.example/rss".into() }, sync: String::new(), kid: None, options: Default::default(),
    });
    app.shows.insert("p1".into(), Some(Show { title: "Forscherfunk".into(), image: String::new(), episodes: vec![folge("1"), folge("2")], ..Default::default() }));
}

fn spielt(app: &mut App, pos: u64, dur: u64) {
    app.now.status = Status::Playing;
    app.now.position_ms = pos;
    app.now.duration_ms = dur;
}

#[tokio::test]
async fn b01_taster_bei_dunklem_display_schaltet_aus() {
    let mut p = play("b01", SearchConfig::default());
    p.app.play_item("r1", false, Screen::Home);
    p.app.set_display(false);
    p.app.on_command(Command::PowerButton).await;
    // (am PC läuft die Box nach dem Ausschalten weiter, die Wiedergabe ist dann aber weg)
    assert!(p.app.current.is_none(), "Taster bei dunklem Display: Box bleibt an");
}

#[tokio::test]
async fn b01_gegenprobe_taster_bei_hellem_display() {
    let mut p = play("b01g", SearchConfig::default());
    p.app.play_item("r1", false, Screen::Home);
    p.app.on_command(Command::PowerButton).await;
    assert!(p.app.current.is_none());
}

#[tokio::test]
async fn b02_schlaftimer_wartet_auf_update() {
    let mut p = play("b02", SearchConfig::default());
    p.app.play_item("r1", false, Screen::Home);
    p.app.update_started();
    assert!(p.app.wizard.updating);
    p.app.now.status = Status::Idle;
    p.app.set_sleep(1);
    p.app.sleep.as_mut().unwrap().until = Instant::now() - Duration::from_secs(1);
    p.app.on_tick().await;
    // (die Wiedergabe stoppt, ausgeschaltet wird erst nach dem Update)
    assert!(!p.app.shutting_down && p.app.shutdown_later.is_some(), "Schlaftimer schaltet mitten im Update aus");
}

#[tokio::test]
async fn b02_taster_wartet_auf_update() {
    let mut p = play("b02b", SearchConfig::default());
    p.app.play_item("r1", false, Screen::Home);
    p.app.update_started();
    p.app.on_command(Command::PowerButton).await;
    assert!(!p.app.shutting_down && p.app.shutdown_later.is_some(), "Taster schaltet mitten im Update aus");
}

#[tokio::test]
async fn b03_zurueck_merkt_die_stelle() {
    let mut p = play("b03", SearchConfig::default());
    podcast(&mut p.app);
    p.app.play_episode("p1", folge("1"), "Forscherfunk".into(), Screen::List);
    spielt(&mut p.app, 400_000, 1_000_000);
    p.app.on_command(Command::Back).await;
    let pos = p.app.state.resume.get("p1").map_or(0, |r| r.position_ms);
    assert!(pos >= 390_000, "Liste zeigt nach „Zurück“ einen alten Stand: {pos}");
}

#[tokio::test]
async fn b05_bonus_nach_nachlauf_gibt_frei() {
    let mut p = play("b05", SearchConfig::default());
    let now = chrono::Local::now();
    let mut r = crate::playtime::Rules::default();
    r.limit.enabled = true;
    r.limit.minutes = [1; 7];
    p.app.playtime.set_rules(r);
    let aktiv = crate::playtime::Playing { active: true, live: false, episode: true, album: false };
    // 1 Minute Limit, 20 Minuten Nachlauf
    for i in 0..60 * 21 { p.app.playtime.tick(&(now + chrono::Duration::seconds(i)), aktiv); }
    let da = now + chrono::Duration::seconds(60 * 21);
    println!("benutzt: {} s", p.app.playtime.status(&da).used_seconds);
    p.app.playtime.add_bonus(&da, 15);
    p.app.playtime.evaluate(&da, crate::playtime::Playing::default());
    assert!(!p.app.playtime.locked(da.timestamp()), "+15 Minuten geben nicht frei");
}

#[tokio::test]
async fn b06_bonus_im_ausblenden_haelt_die_musik() {
    let mut p = play("b06", SearchConfig::default());
    p.app.play_item("r1", false, Screen::Home);
    spielt(&mut p.app, 0, 0);
    p.app.playtime_cmd(PlaytimeCmd::Quiet(10)).await.unwrap();
    assert!(p.app.pt_fade.is_some(), "Ausblenden läuft");
    p.app.playtime_cmd(PlaytimeCmd::Clear).await.unwrap();
    assert!(p.app.pt_fade.is_none(), "„Ruhe beenden“ bricht das Ausblenden nicht ab: gleich stoppt die Musik trotzdem");
}

#[tokio::test]
async fn b13_abspielen_vom_handy_fuer_podcast() {
    let mut p = play("b13", SearchConfig::default());
    podcast(&mut p.app);
    p.app.on_remote(Remote::PlayAnswer("p1".into(), tokio::sync::oneshot::channel().0)).await;
    assert!(p.app.current.is_some(), "„Abspielen“ tut bei einem Podcast nichts");
}

#[test]
fn b10_feed_alte_zuerst() {
    let item = |n: u32, d: &str| format!("<item><title>F{n}</title><guid>{n}</guid><pubDate>{d}</pubDate><enclosure url=\"https://f.example/{n}.mp3\" type=\"audio/mpeg\" length=\"1\"/></item>");
    let xml = format!("<rss version=\"2.0\"><channel><title>T</title><link>https://f.example</link><description>d</description>{}{}{}</channel></rss>",
        item(1, "Mon, 05 Jan 2026 04:00:00 GMT"), item(2, "Mon, 12 Jan 2026 04:00:00 GMT"), item(3, "Mon, 19 Jan 2026 04:00:00 GMT"));
    let show = crate::episodes::parse_rss(xml.as_bytes()).unwrap();
    assert_eq!(show.episodes[0].title, "F3", "älteste zuerst geliefert: „Neueste zuerst“ stimmt nicht");
}

#[tokio::test]
async fn b21_radio_zeigt_was_laeuft() {
    let mut p = play("b21", SearchConfig::default());
    p.app.play_item("r1", false, Screen::Home);
    let now = NowPlaying { status: Status::Playing, title: "Beispielfunk".into(), subtitle: "Lied vom Mond".into(), ..NowPlaying::default() };
    p.app.on_event(EngineEvent::Now(EngineKind::Mpv, now));
    // was push_now an die Oberfläche gibt: Titelzeile
    let titel = p.app.track_name(&p.app.current.clone().unwrap());
    assert!(titel.contains("Lied vom Mond"), "die Oberfläche bekommt nur „{titel}“");
}


#[tokio::test]
async fn b09_absturz_von_mpv_behaelt_die_stelle() {
    let mut p = play("b09", SearchConfig::default());
    podcast(&mut p.app);
    p.app.play_episode("p1", folge("1"), "Forscherfunk".into(), Screen::List);
    let laeuft = NowPlaying { status: Status::Playing, position_ms: 400_000, duration_ms: 1_000_000, ..NowPlaying::default() };
    p.app.on_event(EngineEvent::Now(EngineKind::Mpv, laeuft));
    // mpv ist abgestürzt: der Wächter meldet „nichts läuft“
    p.app.on_event(EngineEvent::Now(EngineKind::Mpv, NowPlaying::default()));
    let pos = p.app.state.resume.get("p1").map_or(0, |r| r.position_ms);
    assert!(pos >= 400_000, "nach dem Absturz ist die Stelle weg: {pos}");
}

#[tokio::test]
async fn b02_ausschalten_nach_dem_update_wird_nachgeholt() {
    let mut p = play("b02c", SearchConfig::default());
    p.app.play_item("r1", false, Screen::Home);
    p.app.update_started();
    p.app.on_command(Command::PowerButton).await;
    assert!(p.app.aus_nach_update_datei().exists(), "Wunsch ist nicht gemerkt");
    // das Programm startet nach dem Update neu
    p.app.shutdown_later = None;
    p.app.wizard.updating = false;
    p.app.aus_nach_update_nachholen();
    assert!(p.app.shutdown_later.is_some(), "nach dem Neustart wird das Ausschalten nicht nachgeholt");
    assert!(!p.app.aus_nach_update_datei().exists());
}

/// BUG-39: Nach dem Neustart in die neue Version prüft zepobox-update.service noch, ob sie läuft. Das nachgeholte
/// Ausschalten wartet so lange und schaltet erst danach aus
#[tokio::test]
async fn b39_nachgeholtes_ausschalten_wartet_auf_die_pruefung() {
    let mut p = play("b39", SearchConfig::default());
    std::fs::write(p.app.aus_nach_update_datei(), "aus").unwrap();
    let dienst = p.app.config.runtime_dir.join("sim-update-dienst-laeuft");
    std::fs::create_dir_all(&p.app.config.runtime_dir).unwrap();
    std::fs::write(&dienst, "").unwrap();
    p.app.aus_nach_update_nachholen();
    p.app.on_tick().await;
    assert!(!p.app.shutting_down && p.app.shutdown_later.is_some(), "schaltet aus, während die neue Version geprüft wird");
    // Prüfung fertig: beim nächsten Nachsehen (alle 10 s) geht sie aus
    std::fs::remove_file(&dienst).unwrap();
    let (why, reboot, _) = p.app.shutdown_later.clone().unwrap();
    p.app.shutdown_later = Some((why, reboot, Instant::now() - Duration::from_secs(11)));
    p.app.on_tick().await;
    // (im Ersatz geht die Box nach dem Ausschalten von selbst wieder an: Es lief, wenn nichts mehr wartet)
    assert!(p.app.shutdown_later.is_none() && !p.app.aus_nach_update_datei().exists(), "nach der Prüfung nicht ausgeschaltet");
}

/// BUG-13: Ohne Tageslimit lehnt die Box „+15 min“ ab, statt Erfolg zu melden und nichts zu ändern
#[tokio::test]
async fn b13_bonus_ohne_tageslimit_abgelehnt() {
    let mut p = play("b13b", SearchConfig::default());
    p.app.playtime.rules.limit.enabled = false;
    assert!(p.app.playtime_cmd(PlaytimeCmd::Bonus(15)).await.is_err(), "Bonus ohne Tageslimit gilt als Erfolg");
    assert_eq!(p.app.playtime.saved.bonus_minutes, 0);
    p.app.playtime.rules.limit.enabled = true;
    assert!(p.app.playtime_cmd(PlaytimeCmd::Bonus(15)).await.is_ok());
    assert_eq!(p.app.playtime.saved.bonus_minutes, 15);
}

/// BUG-31: Protokolle lassen sich herunterladen und weitergeben. Kein Aufruf von log:: darf den Namen eines WLANs
/// oder ein Passwort einsetzen (Wache über den ganzen Quelltext)
#[test]
fn b31_kein_wlan_name_und_kein_passwort_im_protokoll() {
    fn dateien(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                dateien(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let mut alle = vec![];
    dateien(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut alle);
    assert!(alle.len() > 20);
    let mut funde = vec![];
    for datei in alle {
        let text = std::fs::read_to_string(&datei).unwrap();
        let mut rest = text.as_str();
        while let Some(i) = rest.find("log::") {
            rest = &rest[i..];
            let ende = rest.find(");").unwrap_or(rest.len());
            let aufruf = rest[..ende].to_lowercase();
            if ["ssid", "psk", "password", "passwort_text"].iter().any(|w| aufruf.contains(w)) {
                funde.push(format!("{}: {}", datei.display(), &rest[..ende.min(120)]));
            }
            rest = &rest[5..];
        }
    }
    assert!(funde.is_empty(), "WLAN-Name oder Passwort im Protokoll: {funde:#?}");
}

#[test]
fn b10_langer_feed_behaelt_die_neueste() {
    let item = |n: u32| format!("<item><title>F{n}</title><guid>{n}</guid><pubDate>{}</pubDate><enclosure url=\"https://f.example/{n}.mp3\" type=\"audio/mpeg\" length=\"1\"/></item>",
        (chrono::DateTime::from_timestamp(1_700_000_000 + i64::from(n) * 86_400, 0).unwrap()).to_rfc2822());
    let items: String = (1..=crate::episodes::MAX_EPISODES as u32 + 1).map(item).collect();
    let xml = format!("<rss version=\"2.0\"><channel><title>T</title><link>https://f.example</link><description>d</description>{items}</channel></rss>");
    let show = crate::episodes::parse_rss(xml.as_bytes()).unwrap();
    assert_eq!(show.episodes.len(), crate::episodes::MAX_EPISODES);
    assert_eq!(show.episodes[0].title, format!("F{}", crate::episodes::MAX_EPISODES + 1), "die neueste Folge fehlt");
}

#[test]
fn b05_bonus_gibt_genau_die_minuten_frei() {
    let now = chrono::Local::now();
    let mut pt = crate::playtime::Playtime::new(crate::playtime::Rules::default(), crate::playtime::Saved::default());
    let mut r = crate::playtime::Rules::default();
    r.limit.enabled = true;
    r.limit.minutes = [1; 7];
    pt.set_rules(r);
    let aktiv = crate::playtime::Playing { active: true, live: false, episode: true, album: false };
    // vor dem Limit: Bonus zählt unverändert
    pt.tick(&now, aktiv);
    pt.add_bonus(&now, 15);
    assert_eq!(pt.saved.bonus_minutes, 15);
    // 1 + 15 Minuten Limit, 20 Minuten Nachlauf darüber: weitere 15 Minuten müssen ab jetzt frei sein
    for i in 1..60 * 36 {
        pt.tick(&(now + chrono::Duration::seconds(i)), aktiv);
    }
    let da = now + chrono::Duration::seconds(60 * 36);
    pt.add_bonus(&da, 15);
    let st = pt.status(&da);
    let (datum, tag) = crate::playtime::logical_day(&da, pt.rules.limit.reset_hour);
    let frei = u64::from(pt.limit_minutes(tag, &datum)) * 60 - st.used_seconds;
    assert!((15 * 60..16 * 60).contains(&frei), "nach dem Bonus sind {frei} s frei statt 15 Minuten");
}

fn letzter_hinweis(app: &App) -> String {
    app.popups.lock().unwrap().last().cloned().unwrap_or_default()
}

#[tokio::test]
async fn b22_gekoppelt_aber_nicht_verbunden() {
    let mut p = play("b22k", SearchConfig::default());
    p.app.settings.pairing = Some("00:11:22:33:44:55".into());
    p.app.on_settings(settings::SettingsMsg::Paired { result: Ok(false) }).await;
    let text = letzter_hinweis(&p.app);
    assert!(text.starts_with("Gekoppelt, aber noch nicht verbunden"), "Meldung: „{text}“");
    p.app.on_settings(settings::SettingsMsg::Paired { result: Err("Zeit abgelaufen".into()) }).await;
    assert!(letzter_hinweis(&p.app).starts_with("Koppeln hat nicht geklappt"));
}

#[tokio::test]
async fn b23_fehler_bei_bluetooth_und_wlan_kommen_ans_display() {
    let mut p = play("b23", SearchConfig::default());
    let status = p.app.settings.bt.clone();
    p.app.on_settings(settings::SettingsMsg::BtFehler(status, "Das Gerät ließ sich nicht entfernen.")).await;
    assert_eq!(letzter_hinweis(&p.app), "Das Gerät ließ sich nicht entfernen.");
    p.app.on_settings(settings::SettingsMsg::Forgot(Err("nmcli: Fehler".into()))).await;
    assert_eq!(letzter_hinweis(&p.app), "Das WLAN ließ sich nicht löschen.");
    p.app.on_settings(settings::SettingsMsg::Found(Err("bluetoothctl: Fehler".into()))).await;
    assert_eq!(letzter_hinweis(&p.app), "Die Suche hat nicht geklappt.");
    // Gegenprobe: gelungenes Vergessen bleibt still
    let vorher = p.app.popups.lock().unwrap().len();
    p.app.on_settings(settings::SettingsMsg::Forgot(Ok(()))).await;
    assert_eq!(p.app.popups.lock().unwrap().len(), vorher);
}

#[tokio::test]
async fn b14_abspielen_bei_sperre_meldet_den_grund() {
    let mut p = play("b14", SearchConfig::default());
    p.app.playtime_cmd(PlaytimeCmd::Quiet(10)).await.unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    p.app.on_remote(Remote::PlayAnswer("r1".into(), tx)).await;
    let antwort = rx.await.unwrap();
    assert!(antwort.is_err(), "gesperrt, aber die Seite bekäme „Läuft auf der Box“");
    assert!(p.app.current.is_none());
    // Gegenprobe: ohne Sperre läuft es und die Antwort ist Ok
    p.app.playtime_cmd(PlaytimeCmd::Clear).await.unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    p.app.on_remote(Remote::PlayAnswer("r1".into(), tx)).await;
    assert!(rx.await.unwrap().is_ok());
    assert!(p.app.current.is_some());
}

#[tokio::test]
async fn b28_leerer_podcast_ist_kein_wlan_problem() {
    let mut p = play("b28", SearchConfig::default());
    podcast(&mut p.app);
    p.app.shows.insert("p1".into(), Some(Show { title: "Forscherfunk".into(), ..Default::default() }));
    let artist = crate::media::Artist { name: "Forscherfunk".into(), items: vec!["p1".into()], standalone: false };
    p.app.open_list(artist, Screen::Home);
    p.app.list_arrived("p1");
    assert_eq!(letzter_hinweis(&p.app), "Hier gibt es gerade keine Folgen.");
}

#[tokio::test]
async fn b33_fast_fertige_folge_beginnt_von_vorn() {
    let mut p = play("b33", SearchConfig::default());
    podcast(&mut p.app);
    // 10 s vor Schluss aufgehört: gilt als gehört, beginnt von vorn
    p.app.mark_episode("p1", "1", 990_000, 1_000_000, false);
    assert_eq!(p.app.episode_start("p1", "1"), 0);
    // kaum angehört: von vorn
    p.app.mark_episode("p1", "2", 8_000, 1_000_000, false);
    assert_eq!(p.app.episode_start("p1", "2"), 0);
    // mittendrin: 3 s vor der Stelle
    p.app.mark_episode("p1", "2", 400_000, 1_000_000, false);
    assert_eq!(p.app.episode_start("p1", "2"), 397_000);
}
