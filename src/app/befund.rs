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

/// Heute, 10 Uhr: Tests, die eine halbe Stunde durchspielen, sollen nicht über Mitternacht in einen neuen Tag geraten
/// (b05 scheiterte am 23.12.2026 um 23:40, weil das Tageslimit um 0 Uhr richtig von vorn anfing)
fn vormittag() -> chrono::DateTime<chrono::Local> {
    let zehn = chrono::Local::now().date_naive().and_hms_opt(10, 0, 0).expect("10 Uhr");
    zehn.and_local_timezone(chrono::Local).earliest().expect("10 Uhr gibt es an jedem Tag")
}

#[tokio::test]
async fn b05_bonus_nach_nachlauf_gibt_frei() {
    let mut p = play("b05", SearchConfig::default());
    let now = vormittag();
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

/// Ein vorgemerktes System-Update läuft vor dem Selbst-Ausschalten, und wer währenddessen etwas antippt, hört es ganz
/// normal
#[tokio::test]
async fn b40_vorgemerktes_system_update_geht_vor_dem_ausschalten() {
    let mut p = play("b40", SearchConfig::default());
    p.app.config.timers.idle_off_minutes = 5;
    let wunsch = p.app.config.data_dir.join("system-wunsch");
    std::fs::create_dir_all(&p.app.config.data_dir).unwrap();
    std::fs::write(&wunsch, "1").unwrap();
    let lange_her = Instant::now().checked_sub(Duration::from_secs(360)).unwrap();
    (p.app.last_touch, p.app.last_playing) = (lange_her, lange_her);
    p.app.on_tick().await;
    assert!(crate::system_update::laeuft(&p.app.config).await, "nicht gestartet");
    assert!(!p.app.shutting_down && p.app.shutdown_later.is_none() && !wunsch.exists(), "ging aus statt zu aktualisieren");
    p.app.play_item("r1", false, Screen::Home);
    p.app.on_tick().await;
    assert!(!p.app.shutting_down && p.app.shutdown_later.is_none() && p.app.current.is_some(), "spielt nicht normal");
    // Lauf fertig: Danach steht dem Ausschalten nichts mehr im Weg
    let lauf = p.app.config.data_dir.join("sim-system-update");
    std::fs::File::options().write(true).open(&lauf).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
    p.app.system_gefragt = None;
    assert!(!p.app.system_update_zuerst().await, "bleibt nach dem Lauf an");
}

/// Das System-Update startet sofort, während etwas spielt, und die Musik läuft weiter. „Ausschalten“ währenddessen
/// wartet, bis der Lauf fertig ist, dann geht die Box aus
#[tokio::test]
async fn b41_system_update_sofort_und_ausschalten_erst_danach() {
    let mut p = play("b41", SearchConfig::default());
    p.app.play_item("r1", false, Screen::Home);
    let vorher = (p.app.current.as_ref().map(|c| c.engine), p.app.now.status);
    let wunsch = p.app.config.data_dir.join("system-wunsch");
    std::fs::create_dir_all(&p.app.config.data_dir).unwrap();
    std::fs::write(&wunsch, "1").unwrap();
    p.app.on_tick().await;
    assert!(crate::system_update::laeuft(&p.app.config).await && !wunsch.exists(), "nicht sofort gestartet");
    assert_eq!((p.app.current.as_ref().map(|c| c.engine), p.app.now.status), vorher, "beim Start angehalten");
    assert!(vorher.0.is_some());
    std::fs::write(p.app.config.data_dir.join("sim-system-update-richtet"), "").unwrap();
    p.app.on_command(Command::PowerButton).await;
    assert!(!p.app.shutting_down && p.app.shutdown_later.is_some(), "Ausschalten mitten im Einrichten");
    let lauf = p.app.config.data_dir.join("sim-system-update");
    std::fs::File::options().write(true).open(&lauf).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
    let (why, reboot, _) = p.app.shutdown_later.clone().unwrap();
    p.app.shutdown_later = Some((why, reboot, Instant::now() - Duration::from_secs(11)));
    p.app.on_tick().await;
    assert!(p.app.shutdown_later.is_none() && !p.app.aus_nach_update_datei().exists(), "nach dem Lauf nicht ausgeschaltet");
}

/// Das System-Update hält die Box nicht beliebig lange wach: nach der Obergrenze geht sie normal aus, auch mitten im
/// Lauf (den bringt „nachholen“ beim nächsten Start zu Ende)
#[tokio::test]
async fn b42_system_update_haelt_nicht_beliebig_lange_wach() {
    let mut p = play("b42", SearchConfig::default());
    std::fs::create_dir_all(&p.app.config.data_dir).unwrap();
    std::fs::write(p.app.config.data_dir.join("sim-system-update"), "").unwrap();
    assert!(p.app.system_update_zuerst().await, "geht mitten im Lauf aus");
    p.app.system_hoechstens = Duration::ZERO;
    p.app.system_gefragt = None;
    assert!(!p.app.system_update_zuerst().await, "keine Obergrenze");
    p.app.shutdown("nichts lief", false).await;
    assert!(p.app.shutdown_later.is_none(), "wartet trotz Obergrenze auf den Lauf");
}

/// Wird erst gewartet oder geladen, geht „Ausschalten“ sofort; das Update kommt beim nächsten Start wieder dran
#[tokio::test]
async fn b43_ausschalten_waehrend_nur_geladen_wird_geht_sofort() {
    let mut p = play("b43", SearchConfig::default());
    std::fs::create_dir_all(&p.app.config.data_dir).unwrap();
    std::fs::write(p.app.config.data_dir.join("sim-system-update"), "").unwrap();
    p.app.on_command(Command::PowerButton).await;
    assert!(p.app.shutdown_later.is_none(), "wartet, obwohl noch nichts eingerichtet wird");
    assert!(p.app.config.data_dir.join("system-wunsch").exists(), "das Update ist vergessen");
}

/// Auch beim Einrichten wartet „Ausschalten“ nur eine begrenzte Zeit
#[tokio::test]
async fn b44_ausschalten_wartet_nicht_beliebig_lange() {
    let mut p = play("b44", SearchConfig::default());
    std::fs::create_dir_all(&p.app.config.data_dir).unwrap();
    for datei in ["sim-system-update", "sim-system-update-richtet"] {
        std::fs::write(p.app.config.data_dir.join(datei), "").unwrap();
    }
    p.app.system_von_hand = Duration::ZERO;
    p.app.on_command(Command::PowerButton).await;
    assert!(p.app.shutdown_later.is_none(), "keine Obergrenze");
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
    let now = vormittag();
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

// ---------- Bedienschritte am Display: was die Box nach dem Tippen tut ----------
// (dass der Knopf den Befehl schickt, prüft `knoepfe_am_display` in shots.rs)

/// Antworten der Einstellungen (WLAN, Bluetooth) annehmen, bis es so weit ist
async fn bis(p: &mut crate::app::suche::tests::Play, was: &str, fertig: impl Fn(&App) -> bool) {
    let ende = Instant::now() + Duration::from_secs(20);
    while !fertig(&p.app) {
        assert!(Instant::now() < ende, "kommt nicht: {was}");
        if let Ok(Some(Internal::Settings(m))) = tokio::time::timeout(Duration::from_millis(100), p.inbox.internal.recv()).await {
            p.app.on_settings(m).await;
        }
    }
}

/// Statt der Abspieler hört der Test mit
fn abhoeren(app: &mut App) -> (UnboundedReceiver<SpotifyCmd>, UnboundedReceiver<MpvCmd>) {
    let ((s, spotify), (m, mpv)) = (unbounded_channel(), unbounded_channel());
    app.spotify = SpotifyHandle::from_sender(s);
    app.mpv = MpvHandle::from_sender(m);
    (spotify, mpv)
}

fn alles<T: std::fmt::Debug>(rx: &mut UnboundedReceiver<T>) -> Vec<String> {
    std::iter::from_fn(|| rx.try_recv().ok()).map(|c| format!("{c:?}")).collect()
}

#[tokio::test]
async fn spulen_und_zurueck_bei_spotify() {
    let mut p = play("spulen", SearchConfig::default());
    let (mut spotify, mut mpv) = abhoeren(&mut p.app);
    p.app.play_item("a1", false, Screen::Home);
    spielt(&mut p.app, 60_000, 200_000);
    alles(&mut spotify);
    alles(&mut mpv);
    for (befehl, soll) in [
        (Command::Prev, "Prev"),
        (Command::SeekBy(30), "Seek(90000)"),
        (Command::SeekBy(-30), "Seek(30000)"),
        (Command::SeekTo(0.5), "Seek(100000)"),
        (Command::SeekTo(7.0), "Seek(200000)"),
    ] {
        p.app.on_command(befehl).await;
        assert_eq!(alles(&mut spotify), [soll]);
    }
    // am Rand: nicht vor den Anfang, nicht über das Ende hinaus
    p.app.now.position_ms = 10_000;
    p.app.on_command(Command::SeekBy(-30)).await;
    p.app.now.position_ms = 190_000;
    p.app.on_command(Command::SeekBy(30)).await;
    assert_eq!(alles(&mut spotify), ["Seek(0)", "Seek(199000)"]);
    assert!(alles(&mut mpv).is_empty(), "der andere Abspieler bleibt in Ruhe");
}

#[tokio::test]
async fn spulen_bei_folge_und_radio() {
    let mut p = play("spulenf", SearchConfig::default());
    podcast(&mut p.app);
    let (mut spotify, mut mpv) = abhoeren(&mut p.app);
    p.app.play_episode("p1", folge("1"), "Forscherfunk".into(), Screen::List);
    spielt(&mut p.app, 60_000, 1_000_000);
    alles(&mut mpv);
    for (befehl, soll) in [(Command::SeekBy(30), "SeekBy(30000)"), (Command::SeekBy(-30), "SeekBy(-30000)"), (Command::SeekTo(0.25), "SeekTo(250000)")] {
        p.app.on_command(befehl).await;
        assert_eq!(alles(&mut mpv), [soll]);
    }
    // eine Folge hat keinen vorigen Titel, und Radio lässt sich nicht spulen
    p.app.on_command(Command::Prev).await;
    p.app.play_item("r1", false, Screen::Home);
    spielt(&mut p.app, 60_000, 1_000_000);
    alles(&mut mpv);
    alles(&mut spotify);
    for befehl in [Command::SeekBy(30), Command::SeekTo(0.5), Command::Prev] {
        p.app.on_command(befehl).await;
    }
    assert!(alles(&mut mpv).is_empty() && alles(&mut spotify).is_empty(), "Radio spult nicht");
}

#[tokio::test]
async fn zufall_am_display() {
    let mut p = play("zufall", SearchConfig::default());
    let (mut spotify, _mpv) = abhoeren(&mut p.app);
    p.app.play_item("a1", false, Screen::Home);
    alles(&mut spotify);
    for an in [true, false] {
        p.app.on_command(Command::Shuffle).await;
        assert_eq!(alles(&mut spotify), [format!("Shuffle({an})")]);
        assert_eq!(p.app.media.item("a1").unwrap().options.shuffle, an, "für das nächste Mal gemerkt");
    }
    // Radio kennt keinen Zufall
    p.app.play_item("r1", false, Screen::Home);
    alles(&mut spotify);
    p.app.on_command(Command::Shuffle).await;
    assert!(alles(&mut spotify).is_empty() && !p.app.shuffle);
}

#[tokio::test]
async fn weiterhoeren_antippen() {
    let mut p = play("weiter", SearchConfig::default());
    podcast(&mut p.app);
    let (mut spotify, mut mpv) = abhoeren(&mut p.app);
    p.app.state.resume.insert("a2".into(), Resume { track: 3, position_ms: 42_000, updated: 20, ..Resume::default() });
    p.app.state.resume.insert(
        "p1".into(),
        Resume { episode: Some("1".into()), episode_title: "Folge 1".into(), episode_url: "https://feed.example/1.mp3".into(), position_ms: 77_000, duration_ms: 1_000_000, updated: 10, ..Resume::default() },
    );
    p.app.mark_episode("p1", "1", 77_000, 1_000_000, false);
    p.app.on_command(Command::ResumePage).await;
    assert_eq!(p.app.resume_page, ["a2", "p1"], "zuletzt gehört steht vorn");
    alles(&mut spotify);
    p.app.on_command(Command::OpenResume(0)).await;
    let gespielt = alles(&mut spotify).join(" ");
    assert!(gespielt.contains("spotify:album:Eltern2") && gespielt.contains("track: 3") && gespielt.contains("position_ms: 42000"), "{gespielt}");
    assert!(p.app.screen == Screen::Player && p.app.player_back == Screen::Resume, "„Zurück“ führt wieder zu „Weiterhören“");
    // Folge: von der gemerkten Stelle (3 s vorher), auch ohne den Feed
    p.app.shows.clear();
    p.app.resume_page = vec!["p1".into()];
    alles(&mut mpv);
    p.app.on_command(Command::OpenResume(0)).await;
    let gespielt = alles(&mut mpv).join(" ");
    assert!(gespielt.contains("https://feed.example/1.mp3") && gespielt.contains("start_ms: 74000"), "{gespielt}");
    // daneben getippt: nichts passiert
    alles(&mut spotify);
    p.app.on_command(Command::OpenResume(9)).await;
    assert!(alles(&mut mpv).is_empty() && alles(&mut spotify).is_empty());
}

#[tokio::test]
async fn namen_vorlesen_nur_wenn_erlaubt() {
    let mut p = play("vorlesen", SearchConfig::default());
    p.app.config.speech.on = false;
    p.app.on_command(Command::Say("Lumi".into())).await;
    assert!(p.app.speaking_until.is_none(), "Sprache ist aus");
    p.app.config.speech.on = true;
    p.app.on_command(Command::Say("Lumi".into())).await;
    assert!(p.app.speaking_until.is_some());
    // bei gesperrter Box bleibt es still
    p.app.speaking_until = None;
    p.app.playtime_cmd(PlaytimeCmd::Quiet(10)).await.unwrap();
    p.app.on_command(Command::Say("Lumi".into())).await;
    assert!(p.app.speaking_until.is_none(), "Ruhe gilt auch fürs Vorlesen");
}

#[tokio::test]
async fn sortieren_beenden_und_hinweis_zu() {
    let mut p = play("sortende", SearchConfig { sort_start: true, ..SearchConfig::default() });
    p.app.on_command(Command::SortStart(0)).await;
    assert!(p.app.search.sorting);
    p.app.on_command(Command::SortDone).await;
    assert!(!p.app.search.sorting);
    // „OK“ schließt den Hinweis, sonst passiert nichts
    p.app.popup("Erfundener Hinweis");
    p.app.on_command(Command::PopupOk).await;
    assert!(p.app.popups.lock().unwrap().is_empty(), "der Hinweis bleibt stehen");
    assert!(p.app.screen == Screen::Home && p.app.current.is_none());
}

#[tokio::test]
async fn kacheln_der_einstellungen() {
    let mut p = play("kacheln", SearchConfig::default());
    p.app.on_command(Command::SettingsTile(0)).await;
    assert!(p.app.screen == Screen::Wifi);
    bis(&mut p, "Netze", |a| !a.settings.loading && a.settings.networks.len() == 3).await;
    p.app.on_command(Command::SettingsTile(1)).await;
    assert!(p.app.screen == Screen::Bluetooth);
    bis(&mut p, "Bluetooth-Stand", |a| a.settings.bt.paired.len() == 1).await;
    // Eltern-App: Der Code gilt, solange er zu sehen ist
    p.app.settings.net.ip = "192.0.2.7".into();
    p.app.on_command(Command::SettingsTile(3)).await;
    assert_eq!(p.app.auth.magic_code().len(), 6);
    p.app.on_command(Command::ParentsClose).await;
    assert!(p.app.auth.magic_code().is_empty(), "geschlossen, aber der Code gilt noch");
    // ohne WLAN gibt es keinen, dafür einen Hinweis
    p.app.settings.net.ip.clear();
    p.app.on_command(Command::SettingsTile(3)).await;
    assert!(p.app.auth.magic_code().is_empty() && letzter_hinweis(&p.app).contains("nicht mit dem WLAN verbunden"));
}

#[tokio::test]
async fn wlan_hinzufuegen_und_passwort_aendern() {
    let mut p = play("wlanform", SearchConfig::default());
    p.app.on_command(Command::SettingsTile(0)).await;
    bis(&mut p, "Netze", |a| !a.settings.loading && a.settings.networks.len() == 3).await;
    p.app.on_command(Command::WifiAdd).await;
    let form = p.app.settings.form.clone().expect("Formular offen");
    assert!(p.app.screen == Screen::WifiForm && form.ssid.is_none() && form.saved.is_none(), "leeres Formular");
    p.app.on_command(Command::Back).await;
    assert!(p.app.screen == Screen::Wifi && p.app.settings.form.is_none());
    let platz = |a: &App, name: &str| a.settings.networks.iter().position(|n| n.ssid == name).unwrap();
    // ein Passwort ändern geht nur bei einem gespeicherten Netz
    let fremd = platz(&p.app, "Nachbar-WLAN");
    p.app.on_command(Command::WifiChange(fremd)).await;
    assert!(p.app.settings.form.is_none());
    let eigen = platz(&p.app, "Beispiel-WLAN");
    p.app.on_command(Command::WifiChange(eigen)).await;
    let form = p.app.settings.form.clone().expect("Formular offen");
    assert_eq!((form.ssid.as_deref(), form.saved.as_deref()), (Some("Beispiel-WLAN"), Some("Beispiel-WLAN")));
}

/// Das WLAN war weg, die Box zeigte es nicht, und ein Tipp auf das Netz tat nichts
#[tokio::test]
async fn wlan_weg_wird_gezeigt_und_laesst_sich_neu_verbinden() {
    let mut p = play("wlanweg", SearchConfig::default());
    p.app.on_command(Command::SettingsTile(0)).await;
    bis(&mut p, "Netze", |a| !a.settings.loading && a.settings.networks.len() == 3 && a.settings.net.geht()).await;
    let gut = p.app.settings.net.clone();
    let platz = p.app.settings.networks.iter().position(|n| n.ssid == gut.ssid).unwrap();
    p.app.on_command(Command::WifiRow(platz)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(p.app.net.in_arbeit_jetzt(), 0, "läuft: ein Tipp verbindet nicht neu");
    // der Router schweigt: ein Tipp auf dasselbe Netz verbindet neu
    p.app.on_settings(settings::SettingsMsg::Net(crate::net::Status { stumm: true, ..gut.clone() })).await;
    assert!(!p.app.settings.net.geht());
    p.app.on_command(Command::WifiRow(platz)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(p.app.net.in_arbeit_jetzt(), 1);
    // ganz weg: kein Haken mehr in der alten Liste
    p.app.on_settings(settings::SettingsMsg::Net(crate::net::Status::default())).await;
    assert!(p.app.settings.networks.iter().all(|n| !n.current), "Haken an einem Netz, das weg ist");
    bis(&mut p, "wieder verbunden", |a| a.settings.net.geht()).await;
}

#[tokio::test]
async fn wps_verbinden_und_abbrechen() {
    let mut p = play("wps", SearchConfig::default());
    p.app.on_command(Command::WifiWps).await;
    assert!(p.app.settings.wps.is_some());
    p.app.on_command(Command::WpsCancel).await;
    assert!(p.app.settings.wps.is_none());
    // Abgebrochen heißt: keine Meldung, und auch später verbindet sich nichts mehr
    let ende = Instant::now() + Duration::from_millis(4500);
    while Instant::now() < ende {
        if let Ok(Some(Internal::Settings(m))) = tokio::time::timeout(Duration::from_millis(100), p.inbox.internal.recv()).await {
            assert!(!matches!(m, settings::SettingsMsg::WpsGot(_)), "verbindet trotz Abbrechen");
            p.app.on_settings(m).await;
        }
    }
    assert!(p.app.popups.lock().unwrap().is_empty());
    p.app.on_command(Command::WifiWps).await;
    bis(&mut p, "WPS verbindet", |a| a.settings.wps.is_none() && a.settings.net.ssid == "WPS-Beispiel").await;
}

#[tokio::test]
async fn bluetooth_koppeln_und_umschalten() {
    let mut p = play("btweg", SearchConfig::default());
    p.app.on_command(Command::BtPower(false)).await;
    bis(&mut p, "Bluetooth aus", |a| !a.settings.bt.powered).await;
    p.app.on_command(Command::OutputPick(String::new())).await;
    assert!(!p.app.settings.switching, "ohne Bluetooth gibt es nichts umzuschalten");
    p.app.on_command(Command::BtPower(true)).await;
    bis(&mut p, "Bluetooth an", |a| a.settings.bt.powered && a.settings.bt.paired.len() == 1).await;
    // suchen, dann das Gefundene koppeln
    p.app.on_command(Command::BtScan).await;
    assert!(p.app.settings.scanning);
    bis(&mut p, "Suche", |a| !a.settings.scanning).await;
    assert_eq!(p.app.settings.found.len(), 1);
    let neu = p.app.settings.found[0].mac.clone();
    p.app.on_command(Command::BtPair(5)).await;
    assert!(p.app.settings.pairing.is_none(), "daneben getippt");
    p.app.on_command(Command::BtPair(0)).await;
    assert_eq!(p.app.settings.pairing.as_ref(), Some(&neu));
    let verbunden = |a: &App| a.settings.bt.paired.iter().find(|d| d.connected).map(|d| d.mac.clone());
    bis(&mut p, "gekoppelt", |a| a.settings.pairing.is_none() && verbunden(a).as_ref() == Some(&neu)).await;
    assert!(p.app.settings.found.is_empty(), "gekoppelt steht nicht mehr unter „gefunden“");
    // „Hören mit“: Kopfhörer → Lautsprecher → Kopfhörer
    p.app.on_command(Command::OutputPick(String::new())).await;
    bis(&mut p, "Lautsprecher", |a| !a.settings.switching && verbunden(a).is_none()).await;
    p.app.on_command(Command::OutputPick(neu.clone())).await;
    bis(&mut p, "Kopfhörer", |a| !a.settings.switching && verbunden(a).as_ref() == Some(&neu)).await;
}

#[tokio::test]
async fn koppeln_mit_home_assistant_abbrechen() {
    let mut p = play("haab", SearchConfig::default());
    p.app.ha.open_window().unwrap();
    assert!(matches!(p.app.ha.view(), crate::ha::View::Waiting { .. }));
    p.app.on_command(Command::HaCancel).await;
    assert!(matches!(p.app.ha.view(), crate::ha::View::Hidden), "abgebrochen, aber koppeln ginge noch");
}

#[tokio::test]
async fn einrichtung_schritt_fuer_schritt() {
    use crate::app::wizard::UpdateState;
    use crate::setup::{Setup, Step};
    let mut p = play("einrichten", SearchConfig::default());
    p.app.wizard.setup = Setup::default();
    p.app.wizard_start();
    assert!(p.app.setup_active() && p.app.wizard.setup.step == Step::Welcome);
    p.app.on_command(Command::SetupNext).await;
    assert!(p.app.wizard.setup.step == Step::Wifi);
    // ohne WLAN geht es nicht weiter, sondern zur Auswahl (auch mit dem eigenen Knopf dafür)
    for befehl in [Command::SetupNext, Command::SetupWifi] {
        p.app.settings.net.ip.clear();
        p.app.on_command(befehl).await;
        assert!(p.app.screen == Screen::Wifi && p.app.wizard.setup.step == Step::Wifi);
        p.app.on_command(Command::Back).await;
        assert!(p.app.screen == Screen::Setup);
    }
    p.app.settings.net.ip = "192.0.2.7".into();
    p.app.on_command(Command::SetupNext).await;
    assert!(p.app.wizard.setup.step == Step::Name);
    p.app.on_command(Command::SetupNext).await;
    assert!(p.app.wizard.setup.step == Step::Name, "ohne Namen geht es nicht weiter");
    p.app.on_command(Command::SetupName("Mondbox".into())).await;
    assert!(p.app.wizard.setup.step == Step::Update);
    p.app.wizard.update = UpdateState::Running;
    p.app.on_command(Command::SetupNext).await;
    assert!(p.app.wizard.setup.step == Step::Update, "während des Updates geht es nicht weiter");
    p.app.wizard.update = UpdateState::Current;
    p.app.on_command(Command::SetupNext).await;
    assert!(p.app.wizard.setup.step == Step::Phone);
    // neuer QR-Code: nur er gilt noch, und die Seite wartet wieder auf ein Handy
    let alt = p.app.auth.magic_link();
    p.app.wizard.phone = true;
    p.app.on_command(Command::SetupQr).await;
    assert!(!p.app.wizard.phone && p.app.auth.magic_code().len() == 6);
    assert!(p.app.auth.redeem(&alt).is_none(), "der alte Code gilt noch");
    p.app.on_command(Command::SetupQr).await;
    p.app.on_command(Command::SetupNext).await;
    assert!(p.app.wizard.setup.step == Step::Done && !p.app.setup_active());
    assert!(p.app.auth.magic_code().is_empty(), "fertig, aber der Code gilt noch");
    p.app.on_command(Command::SetupNext).await;
    assert!(p.app.screen == Screen::Home);
    // (nach einem Neustart beginnt sie nicht von vorn)
    assert!(Setup::load(&p.app.config).done);
}

/// Soloist meldet nie „zu Ende“: Ein ausgehörtes Album blieb mit der letzten Sekunde unter „Weiterhören“
#[tokio::test]
async fn b30_ausgehoertes_album_beginnt_von_vorn() {
    let mut p = play("b30", SearchConfig::default());
    p.app.spotify_state = SpotifyState::Ready;
    let stand = |status, index, position_ms| NowPlaying {
        status,
        position_ms,
        duration_ms: 180_000,
        track_index: Some(index),
        tracks: vec!["Eins".into(), "Zwei".into(), "Drei".into()],
        ..NowPlaying::default()
    };
    p.app.play_item("a1", false, Screen::Home);
    assert!(p.app.current.is_some());
    // (die Abfrage der ganzen Titelliste ist beantwortet, hier leer; vorher entscheidet die Box nichts)
    p.app.titel.laedt = false;
    // mitten im letzten Titel angehalten: die Stelle bleibt
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand(Status::Playing, 2, 90_000)));
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand(Status::Paused, 2, 90_000)));
    assert_eq!(p.app.state.resume.get("a1").map(|r| (r.track, r.position_ms)), Some((2, 90_000)));
    // das Ende eines Titels mittendrin ist nicht das Ende des Albums
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand(Status::Playing, 1, 179_500)));
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand(Status::Paused, 1, 179_500)));
    assert_eq!(p.app.state.resume.get("a1").map(|r| r.track), Some(1));
    // Soloist kennt erst drei Titel, das Album hat vier
    p.app.titel.alle = vec!["Eins".into(), "Zwei".into(), "Drei".into(), "Vier".into()];
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand(Status::Playing, 2, 179_500)));
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand(Status::Paused, 2, 179_500)));
    assert!(p.app.state.resume.contains_key("a1"), "der vierte Titel fehlt noch");
    p.app.titel.alle.clear();
    // der letzte Titel ist aus: beim nächsten Mal von vorn, auch wenn Soloist danach „angehalten“ meldet
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand(Status::Playing, 2, 179_500)));
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand(Status::Paused, 2, 180_000)));
    p.app.on_command(Command::Back).await;
    assert!(!p.app.state.resume.contains_key("a1"), "„Weiterhören“ spielt nur noch die letzte Sekunde");
}

/// Rückmeldung 24.12.2026: Nach „Zufall“ spielte ein Tipp in der Titelliste einen anderen Titel, die Liste war nicht
/// mehr vollständig, und „Zurück“ führte nicht aus dem Player
#[tokio::test]
async fn b31_zufall_liste_und_zurueck() {
    let mut p = play("b31", SearchConfig::default());
    p.app.spotify_state = SpotifyState::Ready;
    let (mut spotify, _mpv) = abhoeren(&mut p.app);
    p.app.play_item("a1", false, Screen::Home);
    let namen = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    p.app.titel.laedt = false;
    p.app.titel.alle = namen(&["Eins", "Zwei", "Drei", "Vier", "Fünf"]);
    let stand = |title: &str, index, tracks: &[&str]| NowPlaying { status: Status::Playing, title: title.into(), track_index: Some(index), tracks: namen(tracks), ..NowPlaying::default() };
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Zwei", 1, &["Eins", "Zwei", "Drei"])));
    p.app.on_command(Command::Shuffle).await;
    // Soloist kennt nur den laufenden und den nächsten Titel: Die Liste bleibt vollständig
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Zwei", 0, &["Zwei", "Fünf"])));
    let (liste, index) = p.app.titelliste(true);
    assert_eq!((liste.clone(), index), (namen(&["Zwei", "Fünf", "Eins", "Drei", "Vier"]), 0));
    alles(&mut spotify);
    // eingereiht: so viele weiter; noch nicht eingereiht: genau dieser Titel, an seinem Platz im Album
    p.app.on_command(Command::Track(1)).await;
    assert_eq!(alles(&mut spotify), ["Track(1)"]);
    p.app.on_command(Command::Track(3)).await;
    assert_eq!(alles(&mut spotify), ["AlbumTitel(2)"], "Drei");
    // wieder aus: die Reihenfolge des Albums, der laufende Titel an seinem Platz
    p.app.on_command(Command::Shuffle).await;
    p.app.on_event(EngineEvent::Now(EngineKind::Spotify, stand("Fünf", 1, &["Zwei", "Fünf"])));
    assert_eq!(p.app.titelliste(true), (namen(&["Eins", "Zwei", "Drei", "Vier", "Fünf"]), 4));
    // zweimal auf den kleinen Player getippt: „Zurück“ führt trotzdem hinaus
    p.app.on_command(Command::Back).await;
    assert!(p.app.screen == Screen::Home);
    p.app.on_command(Command::OpenPlayer).await;
    p.app.on_command(Command::OpenPlayer).await;
    assert!(p.app.screen == Screen::Player);
    p.app.on_command(Command::Back).await;
    assert!(p.app.screen == Screen::Home, "gefangen im Player");
}

/// Beim Laden zeigte der große Knopf „Abspielen“, hielt aber an: Wer ungeduldig noch einmal tippte, hörte nichts
#[tokio::test]
async fn ungeduldig_tippen_beim_laden() {
    for (id, kind) in [("a1", EngineKind::Spotify), ("r1", EngineKind::Mpv)] {
        let mut p = play(&format!("ungeduld-{id}"), SearchConfig::default());
        let (mut spotify, mut mpv) = abhoeren(&mut p.app);
        let mut befehle = || [alles(&mut spotify), alles(&mut mpv)].concat();
        let stand = |status| EngineEvent::Now(kind, NowPlaying { status, title: "Eins".into(), ..NowPlaying::default() });
        p.app.play_item(id, false, Screen::Home);
        befehle();
        for _ in 0..5 {
            p.app.on_command(Command::TogglePlay).await;
        }
        assert!(befehle().is_empty(), "{id}: hält an, statt zu laden");
        p.app.on_event(stand(Status::Loading));
        p.app.on_command(Command::TogglePlay).await;
        assert!(befehle().is_empty());
        // es spielt: der nächste Tipp hält sofort an
        p.app.on_event(stand(Status::Playing));
        assert_eq!(p.app.now.status, Status::Playing);
        p.app.on_command(Command::TogglePlay).await;
        assert_eq!(befehle(), ["Pause"], "{id}");
        // lädt es mitten im Hören neu, hält ein Tipp an wie immer
        p.app.on_event(stand(Status::Playing));
        p.app.on_event(stand(Status::Loading));
        p.app.on_command(Command::TogglePlay).await;
        assert_eq!(befehle(), ["Pause"], "{id}: Puffern");

        // lädt nach 15 s immer noch: anhalten geht, und danach startet nichts von selbst
        p.app.stop_playing();
        p.app.play_item(id, false, Screen::Home);
        befehle();
        p.app.beginnt = Instant::now().checked_sub(GEDULD);
        p.app.on_command(Command::TogglePlay).await;
        assert_eq!(befehle(), ["Pause"], "{id}: nach 15 s");
        p.app.on_event(stand(Status::Paused));
        assert!(befehle().is_empty());

        // Eltern-App und Home Assistant halten auch beim Laden an, „Zurück“ und die Lautstärke gehen
        p.app.stop_playing();
        p.app.play_item(id, false, Screen::Home);
        befehle();
        p.app.on_command(Command::Back).await;
        assert!(p.app.screen == Screen::Home && befehle().is_empty());
        p.app.on_remote(Remote::TogglePlay).await;
        assert_eq!(befehle(), ["Pause"], "{id}: Eltern-App");
        p.app.stop_playing();
        p.app.play_item(id, false, Screen::Home);
        befehle();
        p.app.ha_control(Control::Pause).await.unwrap();
        assert_eq!(befehle(), ["Pause"], "{id}: Home Assistant");
        p.app.stop_playing();
        p.app.play_item(id, false, Screen::Home);
        befehle();
        p.app.on_command(Command::Stop).await;
        assert!(!befehle().is_empty() && p.app.current.is_none(), "{id}: Stopp");

        // Laden scheitert: Meldung, und der nächste Tipp versucht es neu
        p.app.play_item(id, false, Screen::Home);
        befehle();
        p.app.on_event(EngineEvent::Error(kind, "erfunden".into()));
        assert_eq!(p.app.popups.lock().unwrap().len(), 1);
        p.app.on_command(Command::TogglePlay).await;
        assert!(matches!(befehle().last().map(|b| b.starts_with("Play") || b == "Resume"), Some(true)), "{id}: neu");
    }
    // Während es lädt etwas anderes angetippt: Die 15 s beginnen neu
    let mut p = play("ungeduld-neu", SearchConfig::default());
    let (_spotify, mut mpv) = abhoeren(&mut p.app);
    p.app.play_item("a1", false, Screen::Home);
    p.app.beginnt = Instant::now().checked_sub(GEDULD);
    p.app.play_item("r1", false, Screen::Home);
    alles(&mut mpv);
    p.app.on_command(Command::TogglePlay).await;
    assert!(alles(&mut mpv).is_empty());
}

/// Kurz vor dem Ende der Spielzeit führte die Kachel der laufenden Geschichte nicht mehr zum Player
#[tokio::test]
async fn laufende_kachel_im_nachlauf_oeffnet_den_player() {
    let mut p = play("nachlauf-kachel", SearchConfig::default());
    podcast(&mut p.app);
    let (mut spotify, mut mpv) = abhoeren(&mut p.app);
    let mut befehle = || [alles(&mut spotify), alles(&mut mpv)].concat();
    let mut r = crate::playtime::Rules::default();
    r.limit.enabled = true;
    r.limit.minutes = [1; 7];
    let folgen = [folge("1"), folge("2")];
    let regeln = r.clone();
    let nachlauf = |app: &mut App| {
        app.playtime = Playtime::new(regeln.clone(), crate::playtime::Saved::default());
        let jetzt = chrono::Local::now();
        let aktiv = crate::playtime::Playing { active: true, live: false, episode: true, album: false };
        for _ in 0..61 {
            app.playtime.tick(&jetzt, aktiv);
        }
        assert!(app.playtime_refuses() && !app.playtime.locked(jetzt.timestamp()), "Nachlauf");
    };
    for (id, kind) in [("a1", EngineKind::Spotify), ("p1", EngineKind::Mpv)] {
        p.app.playtime = Playtime::new(crate::playtime::Rules::default(), crate::playtime::Saved::default());
        let antippen = |app: &mut App, from| match id {
            "p1" => app.play_episode("p1", folgen[0].clone(), "Forscherfunk".into(), from),
            _ => app.play_item(id, from == Screen::Resume, from),
        };
        antippen(&mut p.app, Screen::Home);
        for status in [Status::Playing, Status::Paused] {
            p.app.on_event(EngineEvent::Now(kind, NowPlaying { status, title: "Eins".into(), position_ms: 9_000, duration_ms: 90_000, ..NowPlaying::default() }));
            nachlauf(&mut p.app);
            befehle();
            for from in [Screen::Home, Screen::Resume] {
                p.app.go(from);
                antippen(&mut p.app, from);
                assert!(p.app.screen == Screen::Player, "{id}: der Player öffnet sich nicht");
                assert_eq!(p.app.player_back, from);
            }
            assert!(befehle().is_empty(), "{id}: nur zeigen");
            // andere Kacheln und Folgen bleiben zu
            p.app.go(Screen::Home);
            p.app.play_item("r1", false, Screen::Home);
            p.app.play_episode("p1", folgen[1].clone(), "Forscherfunk".into(), Screen::Home);
            assert!(p.app.screen == Screen::Home && befehle().is_empty());
        }
        // angehalten: weiterspielen geht nicht
        p.app.on_command(Command::TogglePlay).await;
        assert!(befehle().is_empty(), "{id}: angehalten bleibt angehalten");
        // hinter dem Sperrbildschirm öffnet sich nichts
        p.app.playtime.block_for(chrono::Local::now().timestamp(), 10);
        antippen(&mut p.app, Screen::Home);
        assert!(p.app.screen == Screen::Home && befehle().is_empty(), "{id}: gesperrt");
        // zu Ende gehört: startet nicht neu
        nachlauf(&mut p.app);
        p.app.now.status = Status::Idle;
        antippen(&mut p.app, Screen::Home);
        assert!(p.app.screen == Screen::Home && befehle().is_empty(), "{id}: zu Ende");
        p.app.stop_playing();
        befehle();
    }
}

/// „Spotify startet noch“: Dafür muss das Kind niemanden holen
#[tokio::test]
async fn spotify_startet_noch_mit_eigenem_satz() {
    let mut p = play("startet", SearchConfig::default());
    p.app.spotify_state = SpotifyState::Starting;
    p.app.screen = Screen::Home;
    p.app.play_item("a1", false, Screen::Home);
    let mut startet = None;
    while let Ok(m) = p.inbox.internal.try_recv() {
        if let Internal::HintShown { startet: s } = m {
            startet = Some(s);
        }
    }
    assert_eq!(startet, Some(true));
    let mut c = crate::config::SpeechConfig { text_hint: "Ruf bitte Oma.".into(), ..Default::default() };
    assert_eq!(c.hinweis(true).unwrap(), "Einen Moment noch. Drück gleich noch mal.");
    assert_eq!(c.hinweis(false).unwrap(), "Ruf bitte Oma.");
    c.hint = false;
    assert_eq!(c.hinweis(true), None);
    // Ansagen aus: nichts zu hören
    p.app.config.speech.on = false;
    p.app.on_internal(Internal::HintShown { startet: true });
    assert_eq!(p.app.speech.pending, 0);
}

/// Diagnose vom 26.12.2026: Nach dem letzten Titel meldet Soloist „lädt“. Der Player bliebe darauf stehen, und „Abspielen“ hielte an
#[tokio::test]
async fn nach_dem_letzten_titel_laedt_es_nicht_ewig() {
    let mut p = play("schluss", SearchConfig::default());
    let (mut spotify, _mpv) = abhoeren(&mut p.app);
    p.app.config.simulate = false;
    let stand = |status, index: u32, position_ms| {
        let tracks = (1..=5).map(|n| format!("Titel {n}")).collect();
        EngineEvent::Now(EngineKind::Spotify, NowPlaying { status, position_ms, duration_ms: 180_000, track_index: Some(index), tracks, ..NowPlaying::default() })
    };
    let warten = |app: &mut App| {
        if let Some(t) = &mut app.am_schluss {
            *t = t.checked_sub(SCHLUSS).unwrap();
        }
        app.schluss_pruefen();
    };
    // (mitten im Titel oder im Album lädt es wirklich)
    for (index, position, zu_ende) in [(4, 60_000, false), (2, 179_500, false), (4, 179_500, true)] {
        p.app.play_item("a1", false, Screen::Home);
        p.app.titel.laedt = false;
        p.app.on_event(stand(Status::Playing, index, position));
        p.app.on_event(stand(Status::Loading, index, position));
        p.app.schluss_pruefen();
        assert_eq!(p.app.now.status, Status::Loading, "nicht sofort");
        warten(&mut p.app);
        assert_eq!(p.app.now.status == Status::Idle, zu_ende, "{index} {position}");
        alles(&mut spotify);
        if zu_ende {
            p.app.on_command(Command::TogglePlay).await;
            assert_eq!(alles(&mut spotify), ["Resume"]);
        }
        p.app.stop_playing();
    }
    // spielt es doch weiter oder beginnt etwas Neues, bleibt es dabei
    p.app.play_item("a1", false, Screen::Home);
    p.app.titel.laedt = false;
    p.app.on_event(stand(Status::Playing, 4, 179_500));
    p.app.on_event(stand(Status::Loading, 4, 179_500));
    p.app.on_event(stand(Status::Playing, 0, 0));
    warten(&mut p.app);
    assert_eq!(p.app.now.status, Status::Playing);
}

/// Was am Display still blieb, steht jetzt mit Stelle und Grund in der Diagnose
#[tokio::test]
async fn stille_absagen_stehen_in_der_diagnose() {
    use crate::diagnose::ereignis::{AbsageGrund as G, AbsageWo as W};
    let mut p = play("stille-absagen", SearchConfig::default());
    let _rx = abhoeren(&mut p.app);
    let holen = || crate::diagnose::ABSAGEN.with(|a| std::mem::take(&mut *a.borrow_mut()));
    p.app.on_command(Command::OpenHome(99)).await;
    p.app.on_command(Command::OpenResume(99)).await;
    p.app.play_item("weg", false, Screen::Home);
    assert_eq!(holen(), [(W::Abspielen, G::GingNicht); 3]);
    p.app.play_item("a1", false, Screen::Home);
    p.app.on_command(Command::TogglePlay).await;
    assert_eq!(holen(), [(W::Abspielen, G::LaedtNoch)]);
    p.app.on_settings(settings::SettingsMsg::Output(Err("weg".into()))).await;
    assert_eq!(holen(), [(W::Kopfhoerer, G::GingNicht)]);
    p.app.playtime.block_for(chrono::Local::now().timestamp(), 10);
    p.app.on_command(Command::Next).await;
    p.app.on_command(Command::Say("Lumi".into())).await;
    assert_eq!(holen(), [(W::Abspielen, G::Spielzeit)], "nur, was das Kind gewollt hat");
    // was richtig so ist, wird nie ein Befund
    assert!(!G::Leer.zaehlt(W::Suche) && !G::LaedtNoch.zaehlt(W::Abspielen) && !G::Update.zaehlt(W::Ausschalten) && G::Leer.zaehlt(W::Folgen));
}

/// Am Ende von Titel 4 angehalten, und die Box kennt erst vier Titel: Die Stelle bleibt gemerkt
#[tokio::test]
async fn angehalten_am_ende_einer_unsicheren_liste() {
    let mut p = play("unsicher", SearchConfig::default());
    let _rx = abhoeren(&mut p.app);
    p.app.config.simulate = false;
    let stand = |status| {
        let tracks = (1..=4).map(|n| format!("Titel {n}")).collect();
        EngineEvent::Now(EngineKind::Spotify, NowPlaying { status, position_ms: 179_500, duration_ms: 180_000, track_index: Some(3), tracks, ..NowPlaying::default() })
    };
    for von_hand in [true, false] {
        p.app.play_item("a1", false, Screen::Home);
        (p.app.titel.laedt, p.app.titel.unklar) = (false, true);
        p.app.on_event(stand(Status::Playing));
        if von_hand {
            p.app.on_command(Command::TogglePlay).await;
        }
        p.app.on_event(stand(Status::Paused));
        // (hält das Album selbst an, ist es zu Ende)
        assert_eq!(p.app.state.resume.contains_key("a1"), von_hand);
        p.app.stop_playing();
    }
}

/// Der Abspieler steht bei PipeWire auf 0, obwohl die Box „spielt“ zeigt: aufdrehen, aber erst beim zweiten Fund hintereinander
/// (28.12.2026: Alles war stumm, und keine Box hat es bemerkt)
#[tokio::test]
async fn stummer_abspieler_wird_aufgedreht() {
    let mut p = play("stummer_abspieler", SearchConfig::default());
    podcast(&mut p.app);
    p.app.play_episode("p1", folge("1"), "Forscherfunk".into(), Screen::List);
    p.app.now.status = Status::Loading;
    assert!(p.app.stumme_abspieler(vec![41]).is_empty() && p.app.stumme_abspieler(vec![41]).is_empty(), "stummes Vorspulen ist Absicht");
    spielt(&mut p.app, 5_000, 1_000_000);
    assert!(p.app.stumme_abspieler(vec![41]).is_empty(), "einmal kann ein Lied sein, das gerade beginnt");
    assert!(p.app.abspieler_ab.is_some_and(|t| t <= Instant::now() + Duration::from_secs(1)), "gleich noch einmal nachsehen");
    assert!(p.app.stumme_abspieler(vec![42]).is_empty(), "ein anderer");
    assert!(p.app.stumme_abspieler(vec![]).is_empty());
    assert!(p.app.stumme_abspieler(vec![42]).is_empty(), "dazwischen war Ton");
    assert_eq!(p.app.stumme_abspieler(vec![42, 43]), [42]);
    // Hilft es nicht, versucht sie es noch zweimal, dann bis zum nächsten Anlass nicht mehr
    for noch_einmal in [true, false] {
        assert!(p.app.abspieler_ab.is_some(), "nachsehen, ob es geholfen hat");
        assert!(p.app.stumme_abspieler(vec![42]).is_empty());
        assert_eq!(p.app.stumme_abspieler(vec![42]), [42]);
        assert_eq!(p.app.abspieler_ab.is_some(), noch_einmal);
    }
    p.app.stop_playing();
}

/// So oft sieht die Box in den nächsten fünf Minuten nach
fn nachgesehen(app: &mut App) -> usize {
    let ab = Instant::now();
    (0..300).filter(|s| app.abspieler_faellig(ab + Duration::from_secs(*s))).count()
}

/// Nach den Abspielern sieht die Box nur, wenn einer stumm geblieben sein kann: Beginn (auch der erste nach dem Einschalten, einem
/// Update oder Neustart), Weiter nach Pause, Sprung, Titelwechsel, Ansage, neuer Ausgang. Sonst nie, auch nicht ab und zu
#[tokio::test]
async fn abspieler_nur_bei_einem_anlass_pruefen() {
    let mut p = play("abspieler_anlass", SearchConfig::default());
    let _rx = abhoeren(&mut p.app);
    let app = &mut p.app;
    let stand = |status, titel| EngineEvent::Now(EngineKind::Spotify, NowPlaying { status, duration_ms: 180_000, track_index: Some(titel), ..NowPlaying::default() });
    assert_eq!(nachgesehen(app), 0, "es spielt nichts");
    app.play_item("a1", false, Screen::Home);
    app.on_event(stand(Status::Loading, 0));
    assert_eq!(nachgesehen(app), 0, "stummes Vorspulen ist Absicht");
    app.on_event(stand(Status::Playing, 0));
    assert_eq!(nachgesehen(app), 2, "Beginn");
    app.on_event(stand(Status::Playing, 0));
    assert_eq!(nachgesehen(app), 0, "mitten im Lied");
    app.on_event(stand(Status::Playing, 1));
    assert_eq!(nachgesehen(app), 2, "Titelwechsel");
    app.on_event(stand(Status::Loading, 7));
    app.on_event(stand(Status::Playing, 7));
    assert_eq!(nachgesehen(app), 2, "Sprung");
    app.on_event(stand(Status::Paused, 7));
    assert_eq!(nachgesehen(app), 0, "Pause");
    app.on_event(stand(Status::Playing, 7));
    assert_eq!(nachgesehen(app), 2, "weiter");
    app.spoken();
    assert_eq!(nachgesehen(app), 2, "Ansage zu Ende");
    app.on_ausgang(crate::system::Ausgang { id: 77, name: "neu".into(), lautstaerke: 20, stumm: false, bluetooth: false }).await;
    assert_eq!(nachgesehen(app), 2, "neuer Ausgang, auch nach einem Neustart des Tonsystems");
    app.stop_playing();
}
