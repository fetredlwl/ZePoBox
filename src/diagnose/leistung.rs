//! Leistung im Alltag: Wie viel Arbeitsspeicher und Prozessor braucht die Box wirklich? (Reicht ein Pi Zero 2 W?)
//!
//! Nur mitlesen, was das System ohnehin zählt (`/proc`): kein Ton, kein Neustart, keine Last, keine Bremse. Alle 10 s
//! ein paar Zahlen, alle 5 Minuten der Verbrauch je Programm; jede Viertelstunde eine Zeile mit den Höchst- und
//! Tiefstwerten. Am PC (Windows) gibt es die Quellen nicht: dann kommt keine Zeile.

use super::ereignis::Leistung;

/// So viele Messungen (alle 10 s) ergeben eine Zeile
const MESSUNGEN: u32 = 90;
/// Weniger sagen nichts aus (kurz vor dem Ausschalten angefangen)
const MINDESTENS: u32 = 6;

/// Eine Messung; Prozessor als laufende Zähler (gesamt, untätig)
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probe {
    pub ram_gesamt_mb: u32,
    pub ram_frei_mb: u32,
    pub swap_gesamt_mb: u32,
    pub ausgelagert_mb: u32,
    /// Auslagern in den gepackten Arbeitsspeicher (zram) statt auf die SD-Karte
    pub zram: bool,
    pub takte: Option<(u64, u64)>,
    pub last100: Option<u32>,
    pub temp_c: Option<u32>,
}

/// Verbrauch je Programm in MB (gemeinsam genutzte Seiten anteilig)
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Programme {
    pub zepobox: Option<u32>,
    pub spotify: Option<u32>,
    pub mpv: Option<u32>,
}

/// Sammelt eine Viertelstunde
#[derive(Default)]
pub struct Sammler {
    n: u32,
    frei_summe: u64,
    cpu_summe: u64,
    cpu_n: u32,
    takte: Option<(u64, u64)>,
    l: Leistung,
}

impl Sammler {
    /// Eine Messung dazu. Ergebnis: die fertige Zeile, wenn die Viertelstunde voll ist
    pub fn dazu(&mut self, p: &Probe, wiedergabe: bool) -> Option<Leistung> {
        let l = &mut self.l;
        l.ram_gesamt_mb = p.ram_gesamt_mb;
        l.ram_frei_min_mb = if self.n == 0 { p.ram_frei_mb } else { l.ram_frei_min_mb.min(p.ram_frei_mb) };
        l.swap_gesamt_mb = p.swap_gesamt_mb;
        l.ausgelagert_max_mb = l.ausgelagert_max_mb.max(p.ausgelagert_mb);
        l.zram = p.zram;
        l.last100_max = l.last100_max.max(p.last100);
        l.temp_max_c = l.temp_max_c.max(p.temp_c);
        l.wiedergabe |= wiedergabe;
        if let (Some((gesamt, leer)), Some((gesamt0, leer0))) = (p.takte, self.takte)
            && gesamt > gesamt0
        {
            let alle = gesamt - gesamt0;
            let cpu = (100 * (alle - leer.saturating_sub(leer0).min(alle)) / alle) as u32;
            l.cpu_max = l.cpu_max.max(Some(cpu));
            self.cpu_summe += u64::from(cpu);
            self.cpu_n += 1;
        }
        self.takte = p.takte;
        self.frei_summe += u64::from(p.ram_frei_mb);
        self.n += 1;
        if self.n >= MESSUNGEN { self.abschliessen() } else { None }
    }

    pub fn programme(&mut self, p: Programme) {
        let l = &mut self.l;
        l.zepobox_max_mb = l.zepobox_max_mb.max(p.zepobox);
        l.spotify_max_mb = l.spotify_max_mb.max(p.spotify);
        l.mpv_max_mb = l.mpv_max_mb.max(p.mpv);
    }

    /// Was bis jetzt da ist (auch vor dem Ausschalten); danach beginnt eine neue Viertelstunde
    pub fn abschliessen(&mut self) -> Option<Leistung> {
        let takte = self.takte;
        let alt = std::mem::replace(self, Sammler { takte, ..Sammler::default() });
        if alt.n < MINDESTENS {
            return None;
        }
        let mut l = alt.l;
        l.messungen = alt.n;
        l.ram_frei_mittel_mb = (alt.frei_summe / u64::from(alt.n)) as u32;
        l.cpu_mittel = (alt.cpu_n > 0).then(|| (alt.cpu_summe / u64::from(alt.cpu_n)) as u32);
        Some(l)
    }
}

fn lesen(pfad: &str) -> Option<String> {
    std::fs::read_to_string(pfad).ok()
}

pub fn messen() -> Option<Probe> {
    let mut p = speicher(&lesen("/proc/meminfo")?)?;
    p.zram = lesen("/proc/swaps").is_some_and(|s| s.contains("/dev/zram"));
    p.takte = lesen("/proc/stat").and_then(|s| takte(&s));
    p.last100 = lesen("/proc/loadavg").and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok()).map(|l| (l * 100.0).round() as u32);
    p.temp_c = lesen("/sys/class/thermal/thermal_zone0/temp").and_then(|s| s.trim().parse::<u32>().ok()).map(|m| m / 1000);
    Some(p)
}

fn feld_mb(text: &str, name: &str) -> Option<u32> {
    let kb = text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?.split_whitespace().next()?.parse::<u64>().ok()?;
    Some((kb / 1024) as u32)
}

fn speicher(meminfo: &str) -> Option<Probe> {
    let swap = feld_mb(meminfo, "SwapTotal").unwrap_or(0);
    Some(Probe {
        ram_gesamt_mb: feld_mb(meminfo, "MemTotal")?,
        ram_frei_mb: feld_mb(meminfo, "MemAvailable")?,
        swap_gesamt_mb: swap,
        ausgelagert_mb: swap.saturating_sub(feld_mb(meminfo, "SwapFree").unwrap_or(swap)),
        ..Probe::default()
    })
}

/// Erste Zeile von `/proc/stat`: (alle Takte, untätige einschließlich Warten auf die Karte)
fn takte(stat: &str) -> Option<(u64, u64)> {
    // (die Spalten 9 und 10, Gäste, stecken schon in den ersten beiden)
    let w: Vec<u64> = stat.lines().next()?.strip_prefix("cpu ")?.split_whitespace().take(8).filter_map(|x| x.parse().ok()).collect();
    (w.len() >= 5).then(|| (w.iter().sum(), w[3] + w[4]))
}

/// Verbrauch der eigenen Programme (nur diese drei Namen; andere Programme werden nicht vermerkt)
pub fn programme() -> Programme {
    let mut p = Programme { zepobox: verbrauch("self"), ..Programme::default() };
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let pid = e.file_name().to_string_lossy().to_string();
        if !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let ziel = match lesen(&format!("/proc/{pid}/comm")).as_deref().map(str::trim) {
            Some("soloist") => &mut p.spotify,
            Some("mpv") => &mut p.mpv,
            _ => continue,
        };
        if let Some(mb) = verbrauch(&pid) {
            *ziel = Some(ziel.unwrap_or(0) + mb);
        }
    }
    p
}

fn verbrauch(pid: &str) -> Option<u32> {
    lesen(&format!("/proc/{pid}/smaps_rollup")).and_then(|t| feld_mb(&t, "Pss")).or_else(|| feld_mb(&lesen(&format!("/proc/{pid}/status"))?, "VmRSS"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leistung_aus_proc_lesen() {
        let p = speicher("MemTotal:         931840 kB\nMemFree:          100000 kB\nMemAvailable:     563200 kB\nSwapTotal:        204800 kB\nSwapFree:         184320 kB\n").unwrap();
        assert_eq!((p.ram_gesamt_mb, p.ram_frei_mb, p.swap_gesamt_mb, p.ausgelagert_mb), (910, 550, 200, 20));
        assert!(speicher("").is_none());
        assert_eq!(takte("cpu  100 0 50 800 50 0 0 0 7 0\ncpu0 1 2 3\n"), Some((1000, 850)));
        assert_eq!(takte("cpu0 1 2 3"), None);
        assert_eq!(feld_mb("Rss:   40960 kB\nPss:   30720 kB\nPss_Anon:  1024 kB\n", "Pss"), Some(30));
    }

    /// (läuft beim Bau auf GitHub, am Windows-PC gibt es `/proc` nicht)
    #[cfg(target_os = "linux")]
    #[test]
    fn leistung_auf_echtem_linux() {
        let p = messen().expect("/proc/meminfo lesbar");
        assert!(p.ram_gesamt_mb >= p.ram_frei_mb && p.ram_frei_mb > 0 && p.takte.is_some() && p.last100.is_some());
        assert!(programme().zepobox.is_some_and(|mb| mb > 0));
    }

    #[test]
    fn leistung_hoechst_und_tiefstwerte() {
        let mut s = Sammler::default();
        let mut fertig = None;
        for n in 0..MESSUNGEN {
            assert!(fertig.is_none());
            let p = Probe {
                ram_gesamt_mb: 900,
                ram_frei_mb: if n == 40 { 400 } else { 600 },
                swap_gesamt_mb: 200,
                ausgelagert_mb: if n == 41 { 12 } else { 0 },
                // (10 % beschäftigt, einmal 90 %)
                takte: Some((u64::from(n) * 1000, u64::from(n) * 900 - if n >= 50 { 800 } else { 0 })),
                last100: Some(30 + n),
                temp_c: Some(50),
                zram: false,
            };
            if n == 30 {
                s.programme(Programme { zepobox: Some(80), spotify: Some(60), mpv: None });
                s.programme(Programme { zepobox: Some(70), spotify: Some(65), mpv: None });
            }
            fertig = s.dazu(&p, n == 3);
        }
        let l = fertig.expect("nach einer Viertelstunde kommt eine Zeile");
        assert_eq!((l.messungen, l.ram_frei_min_mb, l.ram_frei_mittel_mb, l.ausgelagert_max_mb), (MESSUNGEN, 400, 597, 12));
        assert_eq!((l.cpu_mittel, l.cpu_max, l.last100_max), (Some(10), Some(90), Some(119)));
        assert_eq!((l.zepobox_max_mb, l.spotify_max_mb, l.mpv_max_mb, l.wiedergabe), (Some(80), Some(65), None, true));
        // Danach von vorn; ein paar Sekunden vor dem Ausschalten ergeben keine Zeile
        assert!(s.dazu(&Probe { ram_frei_mb: 700, ..Probe::default() }, false).is_none());
        assert!(s.abschliessen().is_none());
        for _ in 0..MINDESTENS {
            s.dazu(&Probe { ram_frei_mb: 700, ..Probe::default() }, false);
        }
        assert_eq!(s.abschliessen().map(|l| (l.ram_frei_min_mb, l.wiedergabe)), Some((700, false)));
    }
}
