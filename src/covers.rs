//! Cover: aus dem Internet in den Arbeitsspeicher-Ordner (`runtime_dir/cover`) geladen, damit die Oberfläche
//! sie als Datei öffnen kann. Nach dem Ausschalten sind sie weg (Cover von Spotify dürfen nur kurz bleiben).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use tokio::sync::mpsc::UnboundedSender;

pub struct Covers {
    dir: PathBuf,
    http: reqwest::Client,
    ready: HashMap<String, PathBuf>,
    loading: HashSet<String>,
    done: UnboundedSender<(String, Option<PathBuf>)>,
}

impl Covers {
    pub fn new(dir: PathBuf, http: reqwest::Client, done: UnboundedSender<(String, Option<PathBuf>)>) -> Covers {
        Covers { dir, http, ready: HashMap::new(), loading: HashSet::new(), done }
    }

    /// Die Datei zum Cover, wenn sie schon da ist; sonst wird sie geladen und später gemeldet
    pub fn get(&mut self, source: &str) -> Option<PathBuf> {
        if source.is_empty() {
            return None;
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
    let ext = match response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()) {
        Some(t) if t.contains("png") => "png",
        Some(t) if t.contains("webp") => "webp",
        _ => "jpg",
    };
    let bytes = response.bytes().await?;
    anyhow::ensure!(bytes.len() < 4 * 1024 * 1024, "Cover zu groß");
    tokio::fs::create_dir_all(dir).await?;
    let path = dir.join(format!("{:016x}.{ext}", crate::episodes::fnv1a(url)));
    tokio::fs::write(&path, &bytes).await?;
    Ok(path)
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
