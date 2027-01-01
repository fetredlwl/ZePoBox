//! Ohne Internet startet Soloist nicht: Er meldete sich dann als abgemeldet und blieb es, auch als das Internet kam.
//! NetworkManager sagt, wenn sich am Netz etwas ändert. Nachgesehen wird außerdem, aber nur solange das Internet fehlt, und
//! selten: Kommt es erst hinter dem Router wieder, meldet das niemand.

use std::time::Duration;

/// Das Netz steht, und nur Spotify antwortet so lange nicht: Dann startet Soloist trotzdem, vielleicht irrt sich die Prüfung. Ganz ohne
/// Netz nie
const SPAETESTENS: Duration = Duration::from_secs(600);
/// Ein solcher Start ging schon einmal gut: beim nächsten Mal nicht wieder so lange warten
const SPAETESTENS_DANACH: Duration = Duration::from_secs(30);
/// Ohne Meldung vom Netz: so viele Sekunden bis zum nächsten Nachsehen (der letzte gilt weiter)
const ABSTAND: [u64; 5] = [5, 10, 20, 30, 60];
/// Trotz Internet abgemeldet: so lange wartet die Box vor jedem Neustart. Danach ist Schluss bis zum nächsten Einschalten
const WARTEN: [Duration; 4] = [Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(600), Duration::from_secs(3600)];

pub(super) struct Internet {
    pub(super) spaetestens: Duration,
    pub(super) warten: [Duration; 4],
    #[cfg(test)]
    pub(super) probe: std::sync::Arc<Probe>,
}

/// Im Test: statt im Internet nachzusehen
#[cfg(test)]
pub(super) struct Probe {
    pub(super) da: std::sync::atomic::AtomicBool,
    pub(super) netz: std::sync::atomic::AtomicBool,
    pub(super) gefragt: std::sync::atomic::AtomicUsize,
    pub(super) meldung: tokio::sync::Notify,
    /// So oft stand „bleibt abgemeldet“ in der Diagnose
    pub(super) aufgegeben: std::sync::atomic::AtomicUsize,
}

impl Internet {
    pub(super) fn neu() -> Internet {
        Internet {
            spaetestens: SPAETESTENS,
            warten: WARTEN,
            #[cfg(test)]
            probe: std::sync::Arc::new(Probe { da: true.into(), netz: true.into(), gefragt: 0.into(), meldung: tokio::sync::Notify::new(), aufgegeben: 0.into() }),
        }
    }

    pub(super) fn spaetestens(&self, ging_schon: bool) -> Duration {
        if ging_schon { self.spaetestens.min(SPAETESTENS_DANACH) } else { self.spaetestens }
    }

    pub(super) async fn da(&self) -> bool {
        #[cfg(test)]
        {
            use std::sync::atomic::Ordering::SeqCst;
            self.probe.gefragt.fetch_add(1, SeqCst);
            self.probe.da.load(SeqCst)
        }
        #[cfg(not(test))]
        super::spotify_erreichbar().await
    }

    /// Steht überhaupt ein Netz? (ohne Anfrage nach außen)
    fn netz(&self) -> bool {
        #[cfg(test)]
        return self.probe.netz.load(std::sync::atomic::Ordering::SeqCst);
        #[cfg(not(test))]
        standardroute()
    }

    /// Wartet, bis das Internet da ist. false: Seit `hoechstens` steht ein Netz, und Spotify antwortet trotzdem nicht
    pub(super) async fn bis_da(&self, hoechstens: Option<Duration>) -> bool {
        let mut netz = self.meldungen().await;
        let (mut n, mut netz_seit) = (0, None);
        while !self.da().await {
            let mut pause = Duration::from_secs(ABSTAND[n.min(ABSTAND.len() - 1)]);
            if !self.netz() {
                netz_seit = None;
            } else if let Some(max) = hoechstens {
                let rest = max.saturating_sub(netz_seit.get_or_insert_with(tokio::time::Instant::now).elapsed());
                if rest.is_zero() {
                    return false;
                }
                pause = pause.min(rest);
            }
            tokio::select! {
                _ = tokio::time::sleep(pause) => n += 1,
                _ = naechste(&mut netz) => {
                    // (der Name von Spotify lässt sich oft erst einen Moment später auflösen)
                    n = 0;
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
        true
    }

    #[cfg(test)]
    async fn meldungen(&self) -> Option<Meldungen> {
        let probe = self.probe.clone();
        Some(Box::pin(futures_util::stream::unfold(probe, |p| async move {
            p.meldung.notified().await;
            Some(((), p))
        })))
    }

    #[cfg(not(test))]
    async fn meldungen(&self) -> Option<Meldungen> {
        match tokio::time::timeout(Duration::from_secs(5), vom_netz()).await {
            Ok(Ok(m)) => Some(m),
            _ => {
                log::info!("Keine Meldungen von NetworkManager, die Box sieht selbst nach dem Internet");
                None
            }
        }
    }
}

/// Führt ein Weg aus dem Heimnetz hinaus? (lässt es sich nicht lesen: ja)
#[cfg(not(test))]
fn standardroute() -> bool {
    match (std::fs::read_to_string("/proc/net/route"), std::fs::read_to_string("/proc/net/ipv6_route")) {
        (Err(_), _) => true,
        (Ok(v4), v6) => hat_standardroute(&v4, &v6.unwrap_or_default()),
    }
}

/// IPv4: Ziel und Maske 0. IPv6: Ziel mit Länge 0, aber nicht die Sperre auf `lo`, die immer dasteht
fn hat_standardroute(v4: &str, v6: &str) -> bool {
    let feld = |z: &str, n: usize| z.split_whitespace().nth(n).unwrap_or_default().to_string();
    v4.lines().any(|z| feld(z, 1) == "00000000" && feld(z, 7) == "00000000")
        || v6.lines().any(|z| feld(z, 0) == "0".repeat(32) && feld(z, 1) == "00" && !["lo", ""].contains(&feld(z, 9).as_str()))
}

type Meldungen = std::pin::Pin<Box<dyn futures_util::Stream<Item = ()> + Send>>;

async fn naechste(netz: &mut Option<Meldungen>) {
    use futures_util::StreamExt;
    if let Some(m) = netz
        && m.next().await.is_some()
    {
        return;
    }
    *netz = None;
    std::future::pending().await
}

/// „StateChanged“ von NetworkManager: ab 60 steht eine Verbindung, die ins Internet führen kann (70: führt hin)
#[cfg(not(test))]
async fn vom_netz() -> zbus::Result<Meldungen> {
    use futures_util::StreamExt;
    const NAME: &str = "org.freedesktop.NetworkManager";
    let conn = zbus::Connection::system().await?;
    let nm = zbus::Proxy::new(&conn, NAME, "/org/freedesktop/NetworkManager", NAME).await?;
    let signale = nm.receive_signal("StateChanged").await?;
    Ok(Box::pin(signale.filter_map(move |m| {
        // (die Verbindung lebt so lange wie der Strom)
        let _ = &conn;
        std::future::ready(m.body().deserialize::<u32>().ok().filter(|s| *s >= 60).map(|_| ()))
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering::SeqCst;

    /// Das Internet kommt nach 5 s, nach 10 Minuten und gar nicht: Die Box merkt es bald und sieht selten nach. Meldet sich das
    /// Netz, geht es gleich
    #[tokio::test(start_paused = true)]
    async fn wartet_auf_das_internet() {
        for (kommt_s, meldet, hoechstens_s, fragen) in [(5, false, 15, 4), (600, false, 661, 16), (600, true, 602, 16)] {
            let i = Internet::neu();
            i.probe.da.store(false, SeqCst);
            let p = i.probe.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(kommt_s)).await;
                p.da.store(true, SeqCst);
                if meldet {
                    p.meldung.notify_one();
                }
            });
            let start = tokio::time::Instant::now();
            assert!(i.bis_da(None).await);
            let (s, n) = (start.elapsed().as_secs(), i.probe.gefragt.load(SeqCst));
            assert!(s >= kommt_s && s <= hoechstens_s && n <= fragen, "nach {kommt_s} s, gemerkt nach {s} s, {n} Mal nachgesehen");
        }
        let i = Internet::neu();
        i.probe.da.store(false, SeqCst);
        assert!(tokio::time::timeout(Duration::from_secs(86_400), i.bis_da(None)).await.is_err());
        assert!(i.probe.gefragt.load(SeqCst) <= 1_445, "höchstens einmal in der Minute");
    }

    /// Zwei Stunden ganz ohne Netz (im Auto): Soloist startet nicht. Dann steht das Netz: Antwortet Spotify, geht es gleich los, sonst
    /// zählen die zehn Minuten erst ab da
    #[tokio::test(start_paused = true)]
    async fn ganz_ohne_netz_nie_blind() {
        for spotify_da in [true, false] {
            let i = Internet::neu();
            i.probe.da.store(false, SeqCst);
            i.probe.netz.store(false, SeqCst);
            let p = i.probe.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(7_200)).await;
                p.netz.store(true, SeqCst);
                p.da.store(spotify_da, SeqCst);
                p.meldung.notify_one();
            });
            let start = tokio::time::Instant::now();
            assert_eq!(i.bis_da(Some(i.spaetestens(false))).await, spotify_da);
            let s = start.elapsed().as_secs() - 7_200;
            assert!(if spotify_da { s <= 2 } else { (600..=602).contains(&s) }, "{s} s, nachdem das Netz da war");
        }
    }

    #[test]
    fn standardroute_erkennen() {
        let kopf = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n";
        let heim = "wlan0\t0000A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n";
        let hinaus = "wlan0\t00000000\t0100A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n";
        let null = "0".repeat(32);
        let sechs = |geraet: &str| format!("{null} 00 {null} 00 {null} 00000400 00000001 00000000 00000003    {geraet}\n");
        assert!(!hat_standardroute(kopf, "") && !hat_standardroute(&format!("{kopf}{heim}"), &sechs("lo")));
        assert!(hat_standardroute(&format!("{kopf}{heim}{hinaus}"), "") && hat_standardroute(kopf, &sechs("wlan0")));
    }
}
