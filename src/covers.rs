//! Cover: aus dem Internet geholt, verkleinert, auf der SD-Karte gemerkt und fürs Display ausgepackt.
//!
//! Die Oberfläche wartet nie auf ein Bild. Sie sagt nur, welche sie gerade braucht (`zeigen`: die um die Mitte der
//! offenen Liste, das wichtigste zuerst); das Holen und das Auspacken laufen in eigenen Threads mit wenig Vorrang.
//! Ein fertiges Bild kommt als Bildpunkte zurück und ändert dann nur seine eine Kachel (src/ui.rs).
//!
//! Der Speicher (`cache_dir/cover`) übersteht Neustarts und Updates, wie im Fork: höchstens `MAX_DATEIEN` Bilder,
//! danach gehen die am längsten nicht gezeigten. Gespeichert wird eine verkleinerte Fassung (höchstens `MAX_SIDE`
//! Pixel): Podcast-Bilder sind oft 3000 × 3000 Pixel groß, ausgepackt 36 MB.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use slint::{Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};
use tokio::sync::Notify;

/// Ein ausgepacktes Bild. Ohne durchsichtige Stellen (fast jedes Cover) reichen drei Bytes je Punkt statt vier
#[derive(Debug, Clone)]
pub enum Bildpunkte {
    Rgb(SharedPixelBuffer<Rgb8Pixel>),
    Rgba(SharedPixelBuffer<Rgba8Pixel>),
}

impl From<Bildpunkte> for slint::Image {
    fn from(b: Bildpunkte) -> slint::Image {
        match b {
            Bildpunkte::Rgb(p) => slint::Image::from_rgb8(p),
            Bildpunkte::Rgba(p) => slint::Image::from_rgba8(p),
        }
    }
}

impl From<image::DynamicImage> for Bildpunkte {
    fn from(bild: image::DynamicImage) -> Bildpunkte {
        let (b, h) = (bild.width(), bild.height());
        if bild.color().has_alpha() {
            Bildpunkte::Rgba(SharedPixelBuffer::clone_from_slice(bild.into_rgba8().as_raw(), b, h))
        } else {
            Bildpunkte::Rgb(SharedPixelBuffer::clone_from_slice(bild.into_rgb8().as_raw(), b, h))
        }
    }
}

/// So viele Bilder bleiben auf der Karte (etwa 100 MB); wird es mehr, gehen `WEG_AUF_EINMAL` alte
const MAX_DATEIEN: usize = 2000;
const WEG_AUF_EINMAL: usize = 400;
/// Gleichzeitig höchstens so viele holen. Einer davon holt auch auf Vorrat, die anderen sind frei für das, was
/// gerade zu sehen ist.
const HOLER: usize = 3;
/// Auf Vorrat höchstens so viele je Liste (ein Podcast kann tausend Folgen haben)
const VORRAT: usize = 200;
/// Ging ein Bild nicht, so lange nicht wieder versuchen
const SPERRE: Duration = Duration::from_secs(300);

/// So beginnt die Cover-Angabe eines eigenen Bildes (`eigen:<16 Zeichen>.jpg`)
pub const OWN: &str = "eigen:";

/// Dateiname eines eigenen Bildes; None: keine solche Angabe (oder keine gültige)
pub fn own_name(source: &str) -> Option<&str> {
    let name = source.strip_prefix(OWN)?;
    let (hash, ext) = name.split_once('.')?;
    (hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) && matches!(ext, "jpg" | "png")).then_some(name)
}

#[derive(Default)]
struct Stand {
    /// Auf der Karte: Kennung der Adresse, Endung
    da: HashMap<u64, &'static str>,
    /// Braucht die Oberfläche jetzt, das wichtigste zuerst
    zeigen: Vec<String>,
    /// Auf Vorrat holen (nicht auspacken)
    vorrat: VecDeque<String>,
    holt: HashSet<String>,
    fehler: HashMap<String, Instant>,
}

impl Stand {
    fn gesperrt(&self, source: &str) -> bool {
        self.fehler.get(source).is_some_and(|t| t.elapsed() < SPERRE)
    }

    fn fehlt(&self, source: &str) -> bool {
        im_netz(source) && !self.da.contains_key(&kennung(source)) && !self.holt.contains(source) && !self.gesperrt(source)
    }

    /// Was als Nächstes zu holen ist
    fn naechstes(&mut self, auch_vorrat: bool) -> Option<String> {
        let source = match self.zeigen.iter().find(|s| self.fehlt(s)) {
            Some(s) => s.clone(),
            None if auch_vorrat => loop {
                let s = self.vorrat.pop_front()?;
                if self.fehlt(&s) {
                    break s;
                }
            },
            None => return None,
        };
        self.holt.insert(source.clone());
        Some(source)
    }
}

type Melden = Box<dyn Fn(String, Bildpunkte) + Send + Sync>;

struct Innen {
    dir: PathBuf,
    /// Eigene Bilder der Eltern (dauerhaft)
    own: PathBuf,
    http: reqwest::Client,
    stand: Mutex<Stand>,
    /// Etwas zu holen
    holen: Notify,
    /// Etwas auszupacken
    auspacken: Condvar,
    melden: Melden,
}

#[derive(Clone)]
pub struct Covers(Arc<Innen>);

impl std::fmt::Debug for Covers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Covers")
    }
}

fn im_netz(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

/// Kann der Bilddienst selbst verkleinern: die Adresse der kleinen Fassung. Der BR liefert seine Podcast-Bilder sonst
/// mit bis zu 3000 Pixeln (bis 700 KB statt 30, je Folge eins; Rückmeldung 24.12.2026: Checker Tobi lädt lange)
fn kleine_adresse(source: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(source).ok()?;
    if url.host_str() != Some("img.br.de") {
        return None;
    }
    let rest: Vec<(String, String)> = url.query_pairs().filter(|(k, _)| !matches!(&**k, "w" | "h" | "fm")).map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    url.query_pairs_mut().clear().extend_pairs(rest).append_pair("fm", "jpg").append_pair("w", &MAX_SIDE.to_string());
    Some(url.into())
}

fn kennung(source: &str) -> u64 {
    crate::episodes::fnv1a(source)
}

impl Covers {
    /// `melden`: bekommt jedes fertig ausgepackte Bild
    pub fn new(dir: PathBuf, own: PathBuf, http: reqwest::Client, melden: impl Fn(String, Bildpunkte) + Send + Sync + 'static) -> Covers {
        let mut stand = Stand::default();
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            match name.split_once('.') {
                Some((hash, ext @ ("jpg" | "png"))) if hash.len() == 16 => {
                    if let Ok(k) = u64::from_str_radix(hash, 16) {
                        stand.da.insert(k, if ext == "jpg" { "jpg" } else { "png" });
                    }
                }
                // (angefangen, als der Strom wegging)
                _ if name.ends_with(".neu") => drop(std::fs::remove_file(f.path())),
                _ => {}
            }
        }
        Covers(Arc::new(Innen { dir, own, http, stand: Mutex::new(stand), holen: Notify::new(), auspacken: Condvar::new(), melden: Box::new(melden) }))
    }

    /// Los: Holer in tokio, Auspacken und Verkleinern in je einem eigenen Thread
    pub fn start(&self) {
        let (klein_tx, klein_rx) = std::sync::mpsc::channel::<Klein>();
        std::thread::Builder::new()
            .name("cover-klein".into())
            .spawn(move || {
                vorrang(15);
                for k in klein_rx {
                    let _ = k.fertig.send(shrink(&k.bytes));
                }
            })
            .ok();
        let ich = self.clone();
        std::thread::Builder::new()
            .name("cover-zeigen".into())
            .spawn(move || {
                vorrang(5);
                ich.auspacker();
            })
            .ok();
        for nummer in 0..HOLER {
            tokio::spawn(self.clone().holer(nummer == 0, klein_tx.clone()));
        }
        // (nicht beim Einschalten, da hat die Box genug zu tun)
        let ich = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(120)).await;
            let _ = tokio::task::spawn_blocking(move || ich.aufraeumen(MAX_DATEIEN, WEG_AUF_EINMAL)).await;
        });
    }

    fn stand(&self) -> MutexGuard<'_, Stand> {
        self.0.stand.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Die Oberfläche braucht genau diese Bilder, das wichtigste zuerst (ersetzt den vorigen Wunsch: Was niemand
    /// mehr sieht, hält nichts auf)
    pub fn zeigen(&self, sources: Vec<String>) {
        let mut s = self.stand();
        if s.zeigen == sources {
            return;
        }
        s.zeigen = sources;
        drop(s);
        self.0.holen.notify_waiters();
        self.0.auspacken.notify_one();
    }

    /// Diese Bilder nebenbei auf die Karte holen (die zuletzt genannte Liste zuerst)
    pub fn vorrat<'a>(&self, sources: impl Iterator<Item = &'a str>) {
        let mut s = self.stand();
        let mut neu: Vec<String> = Vec::new();
        for source in sources.take(VORRAT) {
            if s.fehlt(source) && !neu.iter().any(|n| n == source) {
                neu.push(source.to_string());
            }
        }
        if neu.is_empty() {
            return;
        }
        s.vorrat.retain(|v| !neu.contains(v));
        for source in neu.into_iter().rev() {
            s.vorrat.push_front(source);
        }
        s.vorrat.truncate(4 * VORRAT);
        drop(s);
        self.0.holen.notify_waiters();
    }

    /// Die Datei zum Cover, wenn sie schon da ist (lädt nichts)
    pub fn datei(&self, source: &str) -> Option<PathBuf> {
        if source.is_empty() {
            None
        } else if source.starts_with(OWN) {
            Some(self.0.own.join(own_name(source)?)).filter(|p| p.exists())
        } else if im_netz(source) {
            let k = kennung(source);
            let ext = *self.stand().da.get(&k)?;
            Some(self.0.dir.join(format!("{k:016x}.{ext}")))
        } else {
            Some(PathBuf::from(source)).filter(|p| p.exists())
        }
    }

    /// Packt aus, was die Oberfläche braucht und was schon auf der Karte liegt
    fn auspacker(&self) {
        // (Zeitstempel fürs Aufräumen: höchstens einmal je Lauf und Bild auf die Karte schreiben)
        let mut benutzt: HashSet<u64> = HashSet::new();
        loop {
            let mut s = self.stand();
            let source = loop {
                let stelle = s.zeigen.iter().position(|q| (!im_netz(q) || s.da.contains_key(&kennung(q))) && !s.gesperrt(q));
                match stelle {
                    Some(i) => break s.zeigen.remove(i),
                    None => s = self.0.auspacken.wait(s).unwrap_or_else(PoisonError::into_inner),
                }
            };
            drop(s);
            let bild = self.datei(&source).and_then(|p| auspacken(&p).map(|b| (p, b)));
            let mut s = self.stand();
            match bild {
                Some((pfad, bild)) => {
                    s.zeigen.retain(|q| *q != source);
                    drop(s);
                    if im_netz(&source) && benutzt.insert(kennung(&source)) {
                        let _ = std::fs::File::options().write(true).open(&pfad).and_then(|f| f.set_modified(SystemTime::now()));
                    }
                    (self.0.melden)(source, bild);
                }
                // Kaputt (Strom weg beim Schreiben?): neu holen; geht es dann wieder nicht, erst später
                None if im_netz(&source) => {
                    let k = kennung(&source);
                    if let Some(ext) = s.da.remove(&k) {
                        let _ = std::fs::remove_file(self.0.dir.join(format!("{k:016x}.{ext}")));
                    }
                    if !s.zeigen.contains(&source) {
                        s.zeigen.push(source);
                    }
                    drop(s);
                    self.0.holen.notify_waiters();
                }
                None => {
                    s.fehler.insert(source, Instant::now());
                }
            }
        }
    }

    async fn holer(self, auch_vorrat: bool, klein: std::sync::mpsc::Sender<Klein>) {
        loop {
            // (erst anmelden, dann nachsehen: so geht kein Wecken verloren)
            let wecken = self.0.holen.notified();
            tokio::pin!(wecken);
            wecken.as_mut().enable();
            let Some(source) = self.stand().naechstes(auch_vorrat) else {
                // (ab und zu von selbst: abgelaufene Sperren)
                let _ = tokio::time::timeout(SPERRE, wecken).await;
                continue;
            };
            let ergebnis = self.holen(&source, &klein).await;
            let mut s = self.stand();
            s.holt.remove(&source);
            match ergebnis {
                Ok(ext) => {
                    s.da.insert(kennung(&source), ext);
                    s.fehler.remove(&source);
                    drop(s);
                    self.0.auspacken.notify_one();
                }
                Err(e) => {
                    log::info!("Cover nicht geladen: {e:#}");
                    if s.fehler.len() > 500 {
                        s.fehler.retain(|_, t| t.elapsed() < SPERRE);
                    }
                    s.fehler.insert(source, Instant::now());
                }
            }
        }
    }

    async fn holen(&self, url: &str, klein: &std::sync::mpsc::Sender<Klein>) -> anyhow::Result<&'static str> {
        // (gemerkt wird das Bild unter der ursprünglichen Adresse: Was schon auf der Karte liegt, gilt weiter)
        let klein_da = match kleine_adresse(url) {
            Some(k) => self.0.http.get(k).send().await.and_then(reqwest::Response::error_for_status).ok(),
            None => None,
        };
        let response = match klein_da {
            Some(r) => r,
            None => self.0.http.get(url).send().await?.error_for_status()?,
        };
        let bytes = crate::episodes::read_limited(response, 8 * 1024 * 1024).await?;
        // (nicht lesbar oder zu groß ausgepackt: kein Cover, der Platzhalter bleibt)
        let (fertig, warten) = tokio::sync::oneshot::channel();
        klein.send(Klein { bytes, fertig }).map_err(|_| anyhow::anyhow!("Verkleinern läuft nicht"))?;
        let (bytes, ext) = warten.await?.ok_or_else(|| anyhow::anyhow!("Cover nicht lesbar"))?;
        tokio::fs::create_dir_all(&self.0.dir).await?;
        // (erst daneben, dann umbenennen: ein halbes Bild gibt es so nie)
        let k = kennung(url);
        let neu = self.0.dir.join(format!("{k:016x}.neu"));
        tokio::fs::write(&neu, &bytes).await?;
        tokio::fs::rename(&neu, self.0.dir.join(format!("{k:016x}.{ext}"))).await?;
        Ok(ext)
    }

    /// Zu viele Bilder: die am längsten nicht gezeigten weg
    fn aufraeumen(&self, hoechstens: usize, weg: usize) {
        let mut alle: Vec<(SystemTime, PathBuf, u64)> = std::fs::read_dir(&self.0.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| {
                let k = u64::from_str_radix(f.path().file_stem()?.to_str()?, 16).ok()?;
                Some((f.metadata().ok()?.modified().ok()?, f.path(), k))
            })
            .collect();
        if alle.len() <= hoechstens {
            return;
        }
        alle.sort();
        let weg = weg.max(alle.len() - hoechstens);
        for (_, pfad, k) in alle.into_iter().take(weg) {
            self.stand().da.remove(&k);
            let _ = std::fs::remove_file(pfad);
        }
        log::info!("Cover-Speicher: {weg} alte Bilder entfernt");
    }
}

struct Klein {
    bytes: Vec<u8>,
    fertig: tokio::sync::oneshot::Sender<Option<(Vec<u8>, &'static str)>>,
}

/// Vorrang dieses Threads: über 0 hinter Oberfläche und Ton, unter 0 davor (das Recht dazu gibt `LimitNICE` im Dienst)
pub fn vorrang(_stufe: i32) {
    #[cfg(target_os = "linux")]
    if let Err(e) = rustix::process::setpriority_process(None, _stufe) {
        log::info!("Vorrang: {e}");
    }
}

/// Bild von der Karte in Bildpunkte, höchstens `MAX_SIDE` groß
fn auspacken(pfad: &Path) -> Option<Bildpunkte> {
    let bytes = std::fs::read(pfad).ok()?;
    if pfad.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        return svg(&bytes);
    }
    lesen(&bytes).map(Bildpunkte::from)
}

/// (nur die Beispiel-Cover am PC sind SVG)
fn svg(bytes: &[u8]) -> Option<Bildpunkte> {
    use resvg::{tiny_skia, usvg};
    let baum = usvg::Tree::from_data(bytes, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let groesse = baum.size().to_int_size().scale_to(tiny_skia::IntSize::from_wh(MAX_SIDE, MAX_SIDE)?);
    let mut bild = tiny_skia::Pixmap::new(groesse.width(), groesse.height())?;
    let massstab = tiny_skia::Transform::from_scale(groesse.width() as f32 / baum.size().width(), groesse.height() as f32 / baum.size().height());
    resvg::render(&baum, massstab, &mut bild.as_mut());
    let punkte: Vec<u8> = bild.pixels().iter().map(|p| p.demultiply()).flat_map(|c| [c.red(), c.green(), c.blue(), c.alpha()]).collect();
    Some(Bildpunkte::Rgba(SharedPixelBuffer::clone_from_slice(&punkte, groesse.width(), groesse.height())))
}

/// So groß zeigt das Display ein Cover höchstens (Player); Kacheln sind kleiner
pub const MAX_SIDE: u32 = 400;

/// Bild auspacken und auf höchstens `MAX_SIDE` Pixel verkleinern. None: kein Bild, das sich lesen lässt
fn lesen(bytes: &[u8]) -> Option<image::DynamicImage> {
    // Grenzen gegen „Bildbomben“ (kleine Datei, riesige Abmessungen): höchstens 8000 Pixel je Seite, 128 MB
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8000);
    limits.max_image_height = Some(8000);
    limits.max_alloc = Some(128 * 1024 * 1024);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    reader.limits(limits);
    let img = reader.decode().ok()?;
    Some(if img.width() > MAX_SIDE || img.height() > MAX_SIDE { img.thumbnail(MAX_SIDE, MAX_SIDE) } else { img })
}

/// Verkleinert ein Bild auf höchstens `MAX_SIDE` Pixel: JPEG, oder PNG, wenn es durchsichtige Stellen hat.
/// None: kein Bild, das sich lesen lässt
pub fn shrink(bytes: &[u8]) -> Option<(Vec<u8>, &'static str)> {
    let img = lesen(bytes)?;
    let mut out = std::io::Cursor::new(Vec::new());
    if img.color().has_alpha() {
        img.write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some((out.into_inner(), "png"))
    } else {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88).encode_image(&img.to_rgb8()).ok()?;
        Some((out.into_inner(), "jpg"))
    }
}

/// Cover-Adresse zu einem Spotify-Album oder einer Playlist über oEmbed (ohne Anmeldung)
pub async fn spotify_cover(http: &reqwest::Client, uri: &str) -> anyhow::Result<String> {
    let mut parts = uri.split(':');
    let (Some("spotify"), Some(kind), Some(id)) = (parts.next(), parts.next(), parts.next()) else {
        anyhow::bail!("keine Spotify-Adresse: {uri}");
    };
    let page = format!("https://open.spotify.com/{kind}/{id}");
    let answer: serde_json::Value =
        http.get("https://open.spotify.com/oembed").query(&[("url", page.as_str())]).send().await?.error_for_status()?.json().await?;
    answer["thumbnail_url"].as_str().map(str::to_string).ok_or_else(|| anyhow::anyhow!("oEmbed ohne Cover"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_pictures() {
        assert_eq!(own_name("eigen:0123456789abcdef.jpg"), Some("0123456789abcdef.jpg"));
        for bad in ["0123456789abcdef.jpg", "eigen:../../etc/passwd", "eigen:0123456789abcdef.svg", "eigen:0123456789ABCDEF.jpg", "eigen:0123.jpg", "eigen:"] {
            assert_eq!(own_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn bilder_gleich_klein_anfordern() {
        assert_eq!(kleine_adresse("https://img.br.de/ab.jpeg?w=1800").as_deref(), Some("https://img.br.de/ab.jpeg?fm=jpg&w=400"));
        assert_eq!(kleine_adresse("https://img.br.de/ab.jpeg?fm=jpg&q=70").as_deref(), Some("https://img.br.de/ab.jpeg?q=70&fm=jpg&w=400"));
        // andere Dienste bleiben, wie sie sind
        assert_eq!(kleine_adresse("https://beispiel.example/ab.jpeg?w=1800"), None);
        assert_eq!(kleine_adresse("https://img.br.de.example/ab.jpeg?w=1800"), None);
    }

    #[test]
    fn big_covers_get_small() {
        let big = image::RgbImage::from_pixel(1200, 900, image::Rgb([200, 100, 50]));
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(big).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let (small, ext) = shrink(png.get_ref()).unwrap();
        assert_eq!(ext, "jpg");
        let back = image::load_from_memory(&small).unwrap();
        assert_eq!((back.width(), back.height()), (400, 300));
        // mit Durchsichtigem bleibt es PNG, kleine Bilder bleiben so groß
        let logo = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(logo).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let (small, ext) = shrink(png.get_ref()).unwrap();
        assert_eq!(ext, "png");
        assert_eq!(image::load_from_memory(&small).unwrap().width(), 64);
        assert!(shrink(b"<svg/>").is_none());
        // Bildbombe: kleine Datei, riesige Abmessungen – wird nicht ausgepackt
        let wide = image::GrayImage::from_pixel(9000, 1, image::Luma([0]));
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageLuma8(wide).write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert!(png.get_ref().len() < 10_000 && shrink(png.get_ref()).is_none());
    }

    /// Ohne Durchsichtiges drei Bytes je Punkt, sonst vier; die Farben sind dieselben wie zuvor, auch bei ungerader Breite
    #[test]
    fn ohne_durchsichtiges_reicht_rgb() {
        let bunt = image::RgbImage::from_fn(37, 21, |x, y| image::Rgb([(x * 6) as u8, (y * 11) as u8, (x + y) as u8]));
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpg).encode_image(&bunt).unwrap();
        let vorher = lesen(&jpg).unwrap().to_rgba8();
        let Bildpunkte::Rgb(p) = lesen(&jpg).unwrap().into() else { panic!("JPEG: kein RGB") };
        assert_eq!((p.width(), p.height()), (37, 21));
        assert!(p.as_slice().iter().zip(vorher.pixels()).all(|(a, b)| [a.r, a.g, a.b, 255] == b.0));
        let logo = image::RgbaImage::from_fn(37, 21, |x, y| image::Rgba([10, (y * 11) as u8, 30, (x * 6) as u8]));
        let mut png = std::io::Cursor::new(Vec::new());
        logo.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let Bildpunkte::Rgba(p) = lesen(png.get_ref()).unwrap().into() else { panic!("PNG mit Durchsichtigem: kein RGBA") };
        assert!(p.as_slice().iter().zip(logo.pixels()).all(|(a, b)| [a.r, a.g, a.b, a.a] == b.0));
    }

    fn jpeg(farbe: u8) -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::from_pixel(600, 600, image::Rgb([farbe, 90, 40]))).unwrap();
        out
    }

    /// Kleiner Webserver mit Bildern: zählt, wie oft welches geholt wird, und wie viele zugleich
    async fn server(langsam: Duration) -> (String, Arc<Mutex<Vec<String>>>, Arc<Mutex<(usize, usize)>>) {
        let geholt: Arc<Mutex<Vec<String>>> = Default::default();
        let zugleich: Arc<Mutex<(usize, usize)>> = Default::default();
        let (g, z) = (geholt.clone(), zugleich.clone());
        let app = axum::Router::new().route(
            "/{name}",
            axum::routing::get(move |axum::extract::Path(name): axum::extract::Path<String>| {
                let (g, z) = (g.clone(), z.clone());
                async move {
                    {
                        let mut z = z.lock().unwrap();
                        z.0 += 1;
                        z.1 = z.1.max(z.0);
                    }
                    g.lock().unwrap().push(name.clone());
                    tokio::time::sleep(langsam).await;
                    z.lock().unwrap().0 -= 1;
                    if name.starts_with("kaputt") { b"kein Bild".to_vec() } else { jpeg(name.len() as u8) }
                }
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let adresse = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        (adresse, geholt, zugleich)
    }

    type Fertig = tokio::sync::mpsc::UnboundedReceiver<(String, Bildpunkte)>;

    fn neu(dir: &Path) -> (Covers, Fertig) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let c = Covers::new(dir.join("cover"), dir.join("eigen"), crate::episodes::http_client(), move |s, b| drop(tx.send((s, b))));
        c.start();
        (c, rx)
    }

    async fn naechstes(rx: &mut Fertig) -> String {
        tokio::time::timeout(Duration::from_secs(20), rx.recv()).await.expect("kein Bild").unwrap().0
    }

    fn ordner(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zepobox-cover-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// Einmal geholt, bleibt es: Nach einem Neustart kommt es von der Karte. Ein kaputtes wird neu geholt.
    #[tokio::test]
    async fn pictures_survive_a_restart() {
        let dir = ordner("neustart");
        let (server, geholt, _) = server(Duration::ZERO).await;
        let url = format!("{server}/eins");
        let (c, mut rx) = neu(&dir);
        assert!(c.datei(&url).is_none());
        c.zeigen(vec![url.clone()]);
        assert_eq!(naechstes(&mut rx).await, url);
        let datei = c.datei(&url).unwrap();
        assert!(datei.exists());
        // Neustart
        let (c, mut rx) = neu(&dir);
        c.zeigen(vec![url.clone()]);
        assert_eq!(naechstes(&mut rx).await, url);
        assert_eq!(geholt.lock().unwrap().len(), 1, "kommt von der Karte");
        // Strom weg beim Schreiben
        std::fs::write(&datei, b"halb").unwrap();
        c.zeigen(vec![]);
        c.zeigen(vec![url.clone()]);
        assert_eq!(naechstes(&mut rx).await, url);
        assert_eq!(geholt.lock().unwrap().len(), 2, "neu geholt");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Was zu sehen ist, geht vor; nie zu viele zugleich; was nicht geht, hält nichts auf
    #[tokio::test]
    async fn visible_pictures_first() {
        let dir = ordner("vorrang");
        let (server, geholt, zugleich) = server(Duration::from_millis(60)).await;
        let vorrat: Vec<String> = (0..60).map(|i| format!("{server}/vorrat{i}")).collect();
        let (c, mut rx) = neu(&dir);
        c.vorrat(vorrat.iter().map(String::as_str));
        tokio::time::sleep(Duration::from_millis(150)).await;
        let sichtbar: Vec<String> = ["kaputt", "a", "b", "c"].iter().map(|n| format!("{server}/{n}")).collect();
        c.zeigen(sichtbar.clone());
        let mut da = vec![naechstes(&mut rx).await, naechstes(&mut rx).await, naechstes(&mut rx).await];
        da.sort();
        assert_eq!(da, sichtbar[1..], "nur die sichtbaren werden ausgepackt");
        assert!(geholt.lock().unwrap().len() < 40, "nicht erst der ganze Vorrat: {}", geholt.lock().unwrap().len());
        assert!(zugleich.lock().unwrap().1 <= HOLER);
        // (gerade gescheitert: nicht ständig wieder)
        c.zeigen(vec![]);
        c.zeigen(vec![sichtbar[0].clone()]);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(geholt.lock().unwrap().iter().filter(|n| *n == "kaputt").count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn old_pictures_go_first() {
        let dir = ordner("alt");
        std::fs::create_dir_all(dir.join("cover")).unwrap();
        for i in 0..10u64 {
            let f = std::fs::File::create(dir.join(format!("cover/{i:016x}.jpg"))).unwrap();
            f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1000 - i)).unwrap();
        }
        std::fs::write(dir.join("cover/0000000000000001.neu"), b"halb").unwrap();
        let c = Covers::new(dir.join("cover"), dir.join("eigen"), crate::episodes::http_client(), |_, _| ());
        assert_eq!(c.stand().da.len(), 10);
        c.aufraeumen(8, 4);
        let mut da: Vec<u64> = c.stand().da.keys().copied().collect();
        da.sort();
        assert_eq!(da, [0, 1, 2, 3, 4, 5], "die ältesten sind weg");
        assert_eq!(std::fs::read_dir(dir.join("cover")).unwrap().count(), 6);
        let _ = std::fs::remove_dir_all(dir);
    }
}
