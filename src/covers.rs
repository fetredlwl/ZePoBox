//! Cover: aus dem Internet in den Arbeitsspeicher-Ordner (`runtime_dir/cover`) geladen, damit die Oberfläche
//! sie als Datei öffnen kann. Nach dem Ausschalten sind sie weg (Cover von Spotify dürfen nur kurz bleiben).
//!
//! Gespeichert wird eine verkleinerte Fassung (höchstens `MAX_SIDE` Pixel): Podcast-Bilder sind oft
//! 3000 × 3000 Pixel groß. Die Oberfläche müsste sie sonst selbst auspacken – auf dem Pi 3 je eine Sekunde, in
//! der sich nichts bedienen lässt, und 36 MB Speicher pro Bild.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use tokio::sync::mpsc::UnboundedSender;

/// So beginnt die Cover-Angabe eines eigenen Bildes (`eigen:<16 Zeichen>.jpg`)
pub const OWN: &str = "eigen:";

/// Dateiname eines eigenen Bildes; None: keine solche Angabe (oder keine gültige)
pub fn own_name(source: &str) -> Option<&str> {
    let name = source.strip_prefix(OWN)?;
    let (hash, ext) = name.split_once('.')?;
    (hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) && matches!(ext, "jpg" | "png")).then_some(name)
}

pub struct Covers {
    dir: PathBuf,
    /// Eigene Bilder der Eltern (dauerhaft)
    own: PathBuf,
    http: reqwest::Client,
    ready: HashMap<String, PathBuf>,
    loading: HashSet<String>,
    done: UnboundedSender<(String, Option<PathBuf>)>,
}

impl Covers {
    pub fn new(dir: PathBuf, own: PathBuf, http: reqwest::Client, done: UnboundedSender<(String, Option<PathBuf>)>) -> Covers {
        Covers { dir, own, http, ready: HashMap::new(), loading: HashSet::new(), done }
    }

    /// Die Datei zum Cover, wenn sie schon da ist; sonst wird sie geladen und später gemeldet
    pub fn get(&mut self, source: &str) -> Option<PathBuf> {
        if source.is_empty() {
            return None;
        }
        if source.starts_with(OWN) {
            let path = self.own.join(own_name(source)?);
            return path.exists().then_some(path);
        }
        if !source.starts_with("http://") && !source.starts_with("https://") {
            let path = Path::new(source);
            return path.exists().then(|| path.to_path_buf());
        }
        if let Some(path) = self.ready.get(source) {
            return Some(path.clone());
        }
        if self.loading.insert(source.to_string()) {
            let (http, dir, url, done) = (self.http.clone(), self.dir.clone(), source.to_string(), self.done.clone());
            tokio::spawn(async move {
                let result = fetch(&http, &dir, &url).await;
                if let Err(e) = &result {
                    log::info!("Cover nicht geladen: {e:#}");
                }
                let _ = done.send((url, result.ok()));
            });
        }
        None
    }

    /// Die Datei, wenn sie schon da ist (lädt nichts)
    pub fn ready(&self, source: &str) -> Option<PathBuf> {
        match own_name(source) {
            Some(name) => Some(self.own.join(name)).filter(|p| p.exists()),
            None => self.ready.get(source).cloned(),
        }
    }

    /// Ein Laden ist fertig. true = neues Cover da
    pub fn finished(&mut self, source: String, path: Option<PathBuf>) -> bool {
        self.loading.remove(&source);
        match path {
            Some(p) => {
                self.ready.insert(source, p);
                true
            }
            None => false,
        }
    }
}

async fn fetch(http: &reqwest::Client, dir: &Path, url: &str) -> anyhow::Result<PathBuf> {
    let response = http.get(url).send().await?.error_for_status()?;
    let bytes = crate::episodes::read_limited(response, 8 * 1024 * 1024).await?;
    // (verkleinern braucht Rechenzeit: nebenher und immer nur eins zugleich, damit für die Oberfläche
    // genug vom Pi übrig bleibt, auch wenn eine Liste mit fünfzig Folgenbildern auf einmal lädt)
    static ONE_AT_A_TIME: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _turn = ONE_AT_A_TIME.acquire().await?;
    // (nicht lesbar oder zu groß ausgepackt: kein Cover, der Platzhalter bleibt – nie das Original an die
    // Oberfläche, die es sonst selbst ganz auspacken würde)
    let (bytes, ext) = tokio::task::spawn_blocking(move || shrink(&bytes)).await?.ok_or_else(|| anyhow::anyhow!("Cover nicht lesbar"))?;
    tokio::fs::create_dir_all(dir).await?;
    let path = dir.join(format!("{:016x}.{ext}", crate::episodes::fnv1a(url)));
    tokio::fs::write(&path, &bytes).await?;
    Ok(path)
}

/// So groß zeigt das Display ein Cover höchstens (Player); Kacheln sind kleiner
pub const MAX_SIDE: u32 = 400;

/// Verkleinert ein Bild auf höchstens `MAX_SIDE` Pixel: JPEG, oder PNG, wenn es durchsichtige Stellen hat.
/// None: kein Bild, das sich lesen lässt
pub fn shrink(bytes: &[u8]) -> Option<(Vec<u8>, &'static str)> {
    // Grenzen gegen „Bildbomben“ (kleine Datei, riesige Abmessungen): höchstens 8000 Pixel je Seite, 128 MB
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8000);
    limits.max_image_height = Some(8000);
    limits.max_alloc = Some(128 * 1024 * 1024);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let img = if img.width() > MAX_SIDE || img.height() > MAX_SIDE { img.thumbnail(MAX_SIDE, MAX_SIDE) } else { img };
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
}
