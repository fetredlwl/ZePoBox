//! Start-, Wartungs- und Tschüss-Bilder mit dem Namen der Box (wie die „Bootscreens“ der MuPiBox, eigene Szenen).
//!
//! Die Szenen zeichnet `tools/startbilder.py` nach `ui/bilder/`. Beim Hochfahren zeigt `packaging/startbild.sh` ganz
//! früh ein fertiges Bild (es kopiert nur Bytes in den Bildspeicher `/dev/fb0`). Die Box malt es im Lauf davor:
//! nach jedem Start das für das nächste Mal, im Normalfall jedes Mal eine andere Szene. Beim Ausschalten, Neustart
//! und Update steht das passende Bild am Display und im Bildspeicher, damit es auch bleibt, wenn das Programm endet.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use resvg::{tiny_skia, usvg};

pub const ZUFALL: &str = "zufall";
pub const EIGENES: &str = "eigenes";
/// Wartungsbild: dieselbe Szene wie beim Start
pub const GLEICH: &str = "gleich";
const EIGENE_DATEI: &str = "eigenes.jpg";

macro_rules! szenen {
    ($($id:literal),* $(,)?) => { &[$(($id, include_str!(concat!("../ui/bilder/", $id, ".svg")))),*] };
}
/// (Kennung, Inhalt der Datei)
const SZENEN: &[(&str, &str)] = szenen!(
    "bauernhof", "bergsee", "burg", "dino", "disko", "dschungel", "eisenbahn", "feuerwehr", "flugzeug", "fussball", "garten", "geburtstag", "herbst", "mond",
    "nordpol", "pirat", "regen", "spielplatz", "stadt", "strand", "suess", "wueste", "zauberwald", "zirkus",
);

static SCHRIFT: LazyLock<usvg::FontdbResolver> = LazyLock::new(|| {
    usvg::FontdbResolver::new(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_font_data(include_bytes!("../ui/assets/fonts/Fredoka-Variable.ttf").to_vec());
        db.set_sans_serif_family("Fredoka");
        db
    })
});

/// Wann das Bild zu sehen ist
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anlass {
    Start,
    Update,
    Neustart,
    Aus,
}

impl Anlass {
    pub fn aus(text: &str) -> Option<Anlass> {
        Some(match text {
            "start" => Anlass::Start,
            "update" => Anlass::Update,
            "neustart" => Anlass::Neustart,
            "aus" => Anlass::Aus,
            _ => return None,
        })
    }

    /// Welche Fassung der Szene (siehe tools/startbilder.py)
    fn fassung(self) -> &'static str {
        match self {
            Anlass::Start | Anlass::Neustart => "start",
            Anlass::Update => "wartung",
            Anlass::Aus => "tschuess",
        }
    }

    fn texte(self) -> Option<(&'static str, &'static str)> {
        match self {
            Anlass::Start => None,
            Anlass::Update => Some(("Update läuft", "Bitte nicht ausschalten")),
            Anlass::Neustart => Some(("Bis gleich!", "Die Box startet neu")),
            Anlass::Aus => Some(("Tschüss!", "Bis bald")),
        }
    }
}

/// Kopfzeile einer Szene: Name und wo der Text steht
struct Kopf<'a> {
    name: &'a str,
    x: f32,
    y: f32,
    breite: f32,
    farbe: &'a str,
    rand: &'a str,
    grund: &'a str,
}

fn kopf(svg: &str) -> Option<Kopf<'_>> {
    let zeile = svg.strip_prefix("<!--")?.split_once("-->")?.0;
    let f: Vec<&str> = zeile.split('|').collect();
    let [name, x, y, breite, farbe, rand, grund] = f[..] else { return None };
    Some(Kopf { name, x: x.parse().ok()?, y: y.parse().ok()?, breite: breite.parse().ok()?, farbe, rand, grund })
}

/// Alle Szenen: (Kennung, Name)
pub fn liste() -> Vec<(&'static str, &'static str)> {
    SZENEN.iter().filter_map(|(id, svg)| Some((*id, kopf(svg)?.name))).collect()
}

pub fn gibt_es(id: &str) -> bool {
    SZENEN.iter().any(|(s, _)| *s == id)
}

/// Eine Szene ohne Text (für die Auswahl in der Eltern-App)
pub fn szene_svg(id: &str) -> Option<String> {
    let (_, svg) = SZENEN.iter().find(|(s, _)| *s == id)?;
    Some(fassung(svg.split_once('\n')?.1, "start"))
}

/// Nur die Teile der gewünschten Fassung behalten
fn fassung(svg: &str, art: &str) -> String {
    let mut aus = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(start) = ["<!--start-->", "<!--wartung-->", "<!--tschuess-->"].iter().filter_map(|m| rest.find(m)).min() {
        aus.push_str(&rest[..start]);
        let block = &rest[start + 4..];
        let (marke, block) = block.split_once("-->").unwrap_or((block, ""));
        let (inhalt, nach) = block.split_once("<!--/-->").unwrap_or((block, ""));
        if marke == art {
            aus.push_str(inhalt);
        }
        rest = nach;
    }
    aus.push_str(rest);
    aus
}

fn xml(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c => c.to_string(),
        })
        .collect()
}

fn optionen() -> usvg::Options {
    usvg::Options { font_family: "Fredoka".into(), ..Default::default() }
}

/// Die eigene Schrift (Fredoka) für Texte in den Bildern
fn quellen() -> usvg::Resolvers<'static> {
    usvg::Resolvers { font: &*SCHRIFT, ..Default::default() }
}

/// Breite eines Textes bei Schriftgröße 100
fn textbreite(text: &str) -> f32 {
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><text x="0" y="100" font-size="100" font-weight="600">{}</text></svg>"#, xml(text));
    usvg::Tree::from_str(&svg, &optionen(), &quellen()).ok().and_then(|t| t.root().abs_bounding_box()).map(|b| b.width()).unwrap_or(0.0).max(1.0)
}

/// Eine Zeile, mittig bei x, so groß wie gewünscht, aber nie breiter als erlaubt
fn zeile(text: &str, x: f32, y: f32, groesse: f32, breite: f32, farbe: &str, rand: &str) -> String {
    let groesse = groesse.min(breite * 100.0 / textbreite(text));
    let dick = groesse * 0.16;
    let t = xml(text);
    let gemeinsam = format!(r#"x="{x}" y="{y}" text-anchor="middle" font-size="{groesse:.1}" font-weight="600""#);
    format!(r#"<text {gemeinsam} fill="{rand}" stroke="{rand}" stroke-width="{dick:.1}" stroke-linejoin="round">{t}</text><text {gemeinsam} fill="{farbe}">{t}</text>"#)
}

fn beschriftung(k: &Kopf, name: &str, anlass: Anlass) -> String {
    let mut aus = zeile(name, k.x, k.y, 80.0, k.breite, k.farbe, k.rand);
    if let Some((titel, satz)) = anlass.texte() {
        aus += &zeile(titel, k.x, k.y + 56.0, 42.0, k.breite, k.farbe, k.rand);
        let groesse = 21.0f32.min((k.breite - 30.0) * 100.0 / textbreite(satz));
        let (breite, y) = (textbreite(satz) * groesse / 100.0 + 30.0, k.y + 72.0);
        aus += &format!(
            r##"<rect x="{:.1}" y="{y:.1}" width="{breite:.1}" height="32" rx="16" fill="#FFFFFF" fill-opacity=".9"/><text x="{}" y="{:.1}" text-anchor="middle" font-size="{groesse:.1}" font-weight="500" fill="#2B2A3D">{}</text>"##,
            k.x - breite / 2.0,
            k.x,
            y + 23.0,
            xml(satz)
        );
    }
    aus
}

/// Ein fertiges Bild, jeder Bildpunkt vier Bytes (Rot, Grün, Blau, 255)
#[derive(Debug, Clone)]
pub struct Bild {
    pub breite: u32,
    pub hoehe: u32,
    pub rgba: Vec<u8>,
}

/// Malt das Bild. `foto`: eigenes Foto (JPEG) statt einer Szene. None nur bei einem Fehler (dann steht er im Protokoll)
pub fn malen(szene: &str, foto: Option<&[u8]>, name: &str, anlass: Anlass, breite: u32, hoehe: u32) -> Option<Bild> {
    let (svg, grund) = match foto {
        Some(jpeg) => {
            use base64::Engine;
            let daten = base64::engine::general_purpose::STANDARD.encode(jpeg);
            let k = Kopf { name: "", x: 400.0, y: 380.0, breite: 740.0, farbe: "#FFFFFF", rand: "#2B2A3D", grund: "#2B2A3D" };
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 800 480" width="800" height="480"><image x="0" y="0" width="800" height="480" preserveAspectRatio="xMidYMid slice" xlink:href="data:image/jpeg;base64,{daten}"/>{}</svg>"#,
                beschriftung(&k, name, anlass)
            );
            (svg, k.grund.to_string())
        }
        None => {
            let (_, datei) = SZENEN.iter().find(|(s, _)| *s == szene).or(SZENEN.first())?;
            let k = kopf(datei)?;
            (fassung(datei, anlass.fassung()).replace("<!--text-->", &beschriftung(&k, name, anlass)), k.grund.to_string())
        }
    };
    let baum = match usvg::Tree::from_str(&svg, &optionen(), &quellen()) {
        Ok(b) => b,
        Err(e) => {
            log::warn!("Bild {szene}: {e}");
            return None;
        }
    };
    let (b, h) = (breite.clamp(64, 4096), hoehe.clamp(64, 4096));
    let mut bild = tiny_skia::Pixmap::new(b, h)?;
    let farbe = u32::from_str_radix(grund.trim_start_matches('#'), 16).unwrap_or(0);
    bild.fill(tiny_skia::Color::from_rgba8((farbe >> 16) as u8, (farbe >> 8) as u8, farbe as u8, 255));
    // Fast dasselbe Format: ganz ausfüllen (am Rand fehlt etwas). Hochkant oder sehr breit: ganz zeigen
    let (sx, sy) = (b as f32 / 800.0, h as f32 / 480.0);
    let massstab = if sx.max(sy) / sx.min(sy) < 1.2 { sx.max(sy) } else { sx.min(sy) };
    let lage = tiny_skia::Transform::from_scale(massstab, massstab).post_translate((b as f32 - 800.0 * massstab) / 2.0, (h as f32 - 480.0 * massstab) / 2.0);
    resvg::render(&baum, lage, &mut bild.as_mut());
    Some(Bild { breite: b, hoehe: h, rgba: bild.take() })
}

impl Bild {
    pub fn png(&self) -> anyhow::Result<Vec<u8>> {
        let mut aus = Vec::new();
        let mut enc = png::Encoder::new(&mut aus, self.breite, self.hoehe);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        enc.write_header()?.write_image_data(&self.rgba)?;
        Ok(aus)
    }

    fn gedreht(&self, grad: u32) -> Bild {
        let (b, h) = (self.breite as usize, self.hoehe as usize);
        let (nb, nh) = if grad.is_multiple_of(180) { (b, h) } else { (h, b) };
        let mut rgba = vec![0; self.rgba.len()];
        for y in 0..h {
            for x in 0..b {
                let (nx, ny) = match grad {
                    90 => (h - 1 - y, x),
                    180 => (b - 1 - x, h - 1 - y),
                    270 => (y, b - 1 - x),
                    _ => (x, y),
                };
                rgba[(ny * nb + nx) * 4..][..4].copy_from_slice(&self.rgba[(y * b + x) * 4..][..4]);
            }
        }
        Bild { breite: nb as u32, hoehe: nh as u32, rgba }
    }
}

/// Der Bildspeicher `/dev/fb0`: Größe, Bits je Bildpunkt, Bytes je Zeile
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Speicher {
    pub breite: u32,
    pub hoehe: u32,
    pub bits: u32,
    pub zeile: u32,
}

impl Speicher {
    fn lesen(dir: &Path) -> Option<Speicher> {
        let wert = |n: &str| std::fs::read_to_string(dir.join(n)).ok();
        let groesse = wert("virtual_size")?;
        let (b, h) = groesse.trim().split_once(',')?;
        let s = Speicher { breite: b.parse().ok()?, hoehe: h.parse().ok()?, bits: wert("bits_per_pixel")?.trim().parse().ok()?, zeile: wert("stride")?.trim().parse().ok()? };
        s.brauchbar().then_some(s)
    }

    fn brauchbar(&self) -> bool {
        matches!(self.bits, 16 | 32) && (64..=4096).contains(&self.breite) && (64..=4096).contains(&self.hoehe) && self.zeile >= self.breite * self.bits / 8 && self.zeile <= 4 * 8192
    }

    /// Dateiname, den startbild.sh aus denselben Werten bildet: `start-800x480-16-1600.raw`
    fn datei(&self) -> String {
        format!("start-{}x{}-{}-{}.raw", self.breite, self.hoehe, self.bits, self.zeile)
    }

    /// Das Bild so, wie es im Bildspeicher liegt (RGB565 oder Blau, Grün, Rot, 0)
    fn umwandeln(&self, bild: &Bild) -> Vec<u8> {
        let je = self.bits as usize / 8;
        let mut aus = vec![0u8; (self.zeile * self.hoehe) as usize];
        for y in 0..self.hoehe.min(bild.hoehe) as usize {
            let ziel = &mut aus[y * self.zeile as usize..][..self.breite.min(bild.breite) as usize * je];
            let quelle = &bild.rgba[y * bild.breite as usize * 4..];
            for (z, q) in ziel.chunks_exact_mut(je).zip(quelle.as_chunks::<4>().0) {
                if je == 2 {
                    let wert = (u16::from(q[0]) >> 3) << 11 | (u16::from(q[1]) >> 2) << 5 | u16::from(q[2]) >> 3;
                    z.copy_from_slice(&wert.to_le_bytes());
                } else {
                    z.copy_from_slice(&[q[2], q[1], q[0], 0]);
                }
            }
        }
        aus
    }
}

/// Bildspeicher der Box (am PC: keiner)
fn speicher() -> Option<Speicher> {
    if cfg!(target_os = "linux") { Speicher::lesen(Path::new("/sys/class/graphics/fb0")) } else { None }
}

/// Das Display ist gedreht eingebaut (Schalter in zepobox-anzeige.txt)
fn drehung() -> u32 {
    std::env::var("SLINT_KMS_ROTATION").ok().and_then(|v| v.parse().ok()).filter(|g| [90, 180, 270].contains(g)).unwrap_or(0)
}

/// Die Bilder der Box: welche Szene jetzt, welche als nächste
#[derive(Debug, Clone, PartialEq)]
pub struct Bilder {
    dir: PathBuf,
    /// Szene dieses Laufs (sie stand beim Hochfahren am Display)
    pub jetzt: String,
    /// Einstellungen der Eltern
    pub start: String,
    pub wartung: String,
    pub name: String,
    /// Am PC nichts in den Bildspeicher schreiben
    simuliert: bool,
}

impl Bilder {
    pub fn neu(dir: PathBuf, start: &str, wartung: &str, name: &str, simuliert: bool) -> Bilder {
        let jetzt = std::fs::read_to_string(dir.join("naechstes")).ok().map(|s| s.trim().to_string()).filter(|s| s == EIGENES || gibt_es(s));
        let jetzt = jetzt.unwrap_or_else(|| if gibt_es(start) { start.into() } else { zufall(&[]) });
        Bilder { dir, jetzt, start: start.into(), wartung: wartung.into(), name: name.into(), simuliert }
    }

    fn foto(&self, szene: &str) -> Option<Vec<u8>> {
        (szene == EIGENES).then(|| std::fs::read(self.dir.join(EIGENE_DATEI)).ok()).flatten()
    }

    /// Die Szene für einen Anlass in diesem Lauf
    fn szene(&self, anlass: Anlass) -> &str {
        if anlass != Anlass::Start && (self.wartung == EIGENES || gibt_es(&self.wartung)) { &self.wartung } else { &self.jetzt }
    }

    /// Das Bild fürs Display (in dessen Größe) malen und in den Bildspeicher legen, damit es nach dem Ende des
    /// Programms stehen bleibt. Dauert auf der Box bis zu einer Sekunde: nicht im Haupt-Thread aufrufen.
    pub fn zeigen(&self, anlass: Anlass) -> Option<Bild> {
        let sp = speicher().filter(|_| !self.simuliert);
        let szene = self.szene(anlass);
        let grad = drehung();
        let (b, h) = sp.map_or((800, 480), |s| if grad.is_multiple_of(180) { (s.breite, s.hoehe) } else { (s.hoehe, s.breite) });
        let bild = malen(szene, self.foto(szene).as_deref(), &self.name, anlass, b, h)?;
        if let Some(sp) = sp
            && let Err(e) = std::fs::OpenOptions::new().write(true).open("/dev/fb0").and_then(|mut f| std::io::Write::write_all(&mut f, &sp.umwandeln(&bild.gedreht(grad))))
        {
            log::warn!("Bildspeicher: {e}");
        }
        Some(bild)
    }

    /// Das Bild für das nächste Hochfahren vorbereiten
    pub fn vorbereiten(&self) {
        static EINER: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _einer = EINER.lock();
        let sp = match speicher() {
            Some(s) if !self.simuliert => s,
            // (kein Bildspeicher: trotzdem auswählen, damit es am PC genauso läuft)
            _ => Speicher { breite: 800, hoehe: 480, bits: 16, zeile: 1600 },
        };
        if let Err(e) = self.vorbereiten_fuer(&[sp]) {
            log::warn!("Startbild: {e:#}");
        }
    }

    fn vorbereiten_fuer(&self, speicher: &[Speicher]) -> anyhow::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let szene = match self.start.as_str() {
            EIGENES if self.dir.join(EIGENE_DATEI).exists() => EIGENES.to_string(),
            s if gibt_es(s) => s.to_string(),
            _ => {
                // Erst wenn alle dran waren, geht es von vorn los (und nie zweimal dieselbe hintereinander)
                let datei = self.dir.join("gezeigt");
                let mut gezeigt: Vec<String> = std::fs::read_to_string(&datei).unwrap_or_default().split_whitespace().filter(|s| gibt_es(s)).map(str::to_string).collect();
                if gezeigt.len() + 1 >= SZENEN.len() {
                    gezeigt = vec![self.jetzt.clone()];
                }
                if !gezeigt.contains(&self.jetzt) {
                    gezeigt.push(self.jetzt.clone());
                }
                let szene = zufall(&gezeigt);
                gezeigt.push(szene.clone());
                std::fs::write(&datei, gezeigt.join("\n"))?;
                szene
            }
        };
        let foto = self.foto(&szene);
        let grad = drehung();
        for f in std::fs::read_dir(&self.dir)?.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if name.starts_with("start-") && !speicher.iter().any(|s| s.datei() == name) {
                let _ = std::fs::remove_file(f.path());
            }
        }
        for sp in speicher {
            let (b, h) = if grad.is_multiple_of(180) { (sp.breite, sp.hoehe) } else { (sp.hoehe, sp.breite) };
            let bild = malen(&szene, foto.as_deref(), &self.name, Anlass::Start, b, h).ok_or_else(|| anyhow::anyhow!("{szene} lässt sich nicht malen"))?;
            // (erst daneben, dann umbenennen: ein halbes Bild gibt es so nie)
            let neu = self.dir.join("start.neu");
            std::fs::write(&neu, sp.umwandeln(&bild.gedreht(grad)))?;
            std::fs::rename(&neu, self.dir.join(sp.datei()))?;
        }
        std::fs::write(self.dir.join("naechstes"), &szene)?;
        Ok(())
    }
}

/// Eine zufällige Szene, die nicht in `ohne` steht
fn zufall(ohne: &[String]) -> String {
    let frei: Vec<&str> = SZENEN.iter().map(|(s, _)| *s).filter(|s| !ohne.iter().any(|o| o == s)).collect();
    let frei = if frei.is_empty() { SZENEN.iter().map(|(s, _)| *s).collect() } else { frei };
    frei[getrandom::u32().unwrap_or(0) as usize % frei.len()].to_string()
}

/// `zepobox --startbilder ORDNER`: das erste Bild für eine frische Karte (Display 800 × 480, beide üblichen Formate)
pub fn fuer_neue_karte(dir: &Path) -> anyhow::Result<()> {
    let b = Bilder::neu(dir.into(), ZUFALL, GLEICH, "ZePoBox", true);
    b.vorbereiten_fuer(&[Speicher { breite: 800, hoehe: 480, bits: 16, zeile: 1600 }, Speicher { breite: 800, hoehe: 480, bits: 32, zeile: 3200 }])
}

/// Eigenes Foto übernehmen: verkleinern, auf das Format des Displays zuschneiden, als JPEG ablegen
pub fn foto_speichern(dir: &Path, daten: &[u8]) -> anyhow::Result<()> {
    let mut leser = image::ImageReader::new(std::io::Cursor::new(daten)).with_guessed_format()?;
    let mut grenzen = image::Limits::default();
    grenzen.max_image_width = Some(8000);
    grenzen.max_image_height = Some(8000);
    grenzen.max_alloc = Some(200 * 1024 * 1024);
    leser.limits(grenzen);
    let bild = leser.decode()?.resize_to_fill(1000, 600, image::imageops::FilterType::Triangle).to_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88).encode_image(&bild)?;
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("eigenes.neu"), jpeg)?;
    std::fs::rename(dir.join("eigenes.neu"), dir.join(EIGENE_DATEI))?;
    Ok(())
}

pub fn foto_datei(dir: &Path) -> PathBuf {
    dir.join(EIGENE_DATEI)
}

pub fn foto_lesen(dir: &Path) -> Option<Vec<u8>> {
    std::fs::read(foto_datei(dir)).ok()
}

pub fn foto_loeschen(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(EIGENE_DATEI));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordner(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zepobox-bilder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Jede Szene lässt sich in jeder Fassung lesen, und der Text ist wirklich zu sehen
    #[test]
    fn every_scene_reads_in_every_version() {
        assert!(SZENEN.len() >= 20);
        for (id, svg) in SZENEN {
            let k = kopf(svg).unwrap_or_else(|| panic!("{id}: Kopfzeile"));
            assert!(!k.name.is_empty() && svg.contains("<!--text-->"), "{id}");
            assert!(k.x - k.breite / 2.0 >= 300.0 && k.x + k.breite / 2.0 <= 800.0, "{id}: Text ragt hinaus");
            for art in ["start", "wartung", "tschuess"] {
                let s = fassung(svg, art);
                assert!(s.len() < svg.len() && !s.contains("<!--/-->"), "{id} {art}");
                usvg::Tree::from_str(&s, &optionen(), &quellen()).unwrap_or_else(|e| panic!("{id} {art}: {e}"));
            }
        }
        let leer = malen("mond", None, " ", Anlass::Start, 400, 240).unwrap();
        let mit = malen("mond", None, "Lumi", Anlass::Start, 400, 240).unwrap();
        assert!(leer.rgba != mit.rgba);
        assert!(mit.rgba.chunks(4).all(|p| p[3] == 255), "nirgends durchsichtig");
        assert!(leer.png().unwrap().starts_with(b"\x89PNG"));
    }

    #[test]
    fn long_and_odd_names_fit() {
        let breite = |t: &str, g: f32, b: f32| textbreite(t) * g.min(b * 100.0 / textbreite(t)) / 100.0;
        assert!(breite("Wohnzimmerlautsprecherbox 2000", 80.0, 450.0) <= 450.5);
        assert!(breite("Lumi", 80.0, 450.0) < 250.0);
        assert!(malen("zirkus", None, "<Lumi> & \"Tilo\"\u{7}", Anlass::Update, 800, 480).is_some());
    }

    #[test]
    fn random_until_all_were_shown() {
        let dir = ordner("zufall");
        let sp = [Speicher { breite: 80, hoehe: 64, bits: 16, zeile: 160 }];
        let mut b = Bilder::neu(dir.clone(), ZUFALL, GLEICH, "Lumi", true);
        let mut gesehen = vec![b.jetzt.clone()];
        for _ in 1..SZENEN.len() {
            b.vorbereiten_fuer(&sp).unwrap();
            assert_eq!(std::fs::metadata(dir.join("start-80x64-16-160.raw")).unwrap().len(), 160 * 64);
            // Die Box startet neu: das vorbereitete Bild ist das jetzige
            b = Bilder::neu(dir.clone(), ZUFALL, GLEICH, "Lumi", true);
            assert_ne!(gesehen.last(), Some(&b.jetzt), "nie zweimal hintereinander");
            gesehen.push(b.jetzt.clone());
        }
        gesehen.sort();
        gesehen.dedup();
        assert!(gesehen.len() >= SZENEN.len() - 1, "{}", gesehen.len());
        // Fest gewählt, und ein eigenes Foto
        b.start = "mond".into();
        b.vorbereiten_fuer(&sp).unwrap();
        assert_eq!(Bilder::neu(dir.clone(), "mond", GLEICH, "Lumi", true).jetzt, "mond");
        let mut png = Vec::new();
        image::RgbImage::from_pixel(300, 200, image::Rgb([200, 30, 30])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        foto_speichern(&dir, &png).unwrap();
        assert!(foto_speichern(&dir, b"kein Bild").is_err());
        b.start = EIGENES.into();
        b.vorbereiten_fuer(&sp).unwrap();
        let b = Bilder::neu(dir.clone(), EIGENES, "burg", "Lumi", true);
        assert_eq!((b.jetzt.as_str(), b.szene(Anlass::Start), b.szene(Anlass::Aus)), (EIGENES, EIGENES, "burg"));
        let bild = malen(EIGENES, b.foto(EIGENES).as_deref(), "Lumi", Anlass::Start, 160, 96).unwrap();
        assert!(bild.rgba[0] > 150 && bild.rgba[1] < 80, "das Foto ist zu sehen: {:?}", &bild.rgba[..4]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn framebuffer_formats() {
        let bild = Bild { breite: 2, hoehe: 1, rgba: vec![255, 0, 0, 255, 0, 0, 255, 255] };
        let sp = |bits, zeile| Speicher { breite: 2, hoehe: 1, bits, zeile };
        assert_eq!(sp(16, 6).umwandeln(&bild), [0x00, 0xF8, 0x1F, 0x00, 0, 0]);
        assert_eq!(sp(32, 8).umwandeln(&bild), [0, 0, 255, 0, 255, 0, 0, 0]);
        assert_eq!(bild.gedreht(180).rgba, [0, 0, 255, 255, 255, 0, 0, 255]);
        let hoch = bild.gedreht(90);
        assert_eq!((hoch.breite, hoch.hoehe), (1, 2));
        let dir = ordner("fb");
        for (n, w) in [("virtual_size", "800,480\n"), ("bits_per_pixel", "16\n"), ("stride", "1600\n")] {
            std::fs::write(dir.join(n), w).unwrap();
        }
        let s = Speicher::lesen(&dir).unwrap();
        assert_eq!(s.datei(), "start-800x480-16-1600.raw");
        std::fs::write(dir.join("bits_per_pixel"), "24").unwrap();
        assert!(Speicher::lesen(&dir).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
