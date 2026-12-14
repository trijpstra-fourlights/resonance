//! Album art and covers: fetched once, cached on disk, and cached again as GPU
//! textures.
//!
//! The original app never keeps a cover twice: it streams each image from the
//! Qobuz CDN and lets its image loader (Coil) hold it in a bounded memory
//! cache, with an HTTP disk cache behind that. This rebuild does the same two
//! layers explicitly, for the covers it actually shows:
//!
//!   * **disk** — a downloaded cover is written once to
//!     `$XDG_CACHE_HOME/resonance/covers/<md5(url)>` and read back after that,
//!     so a cover is fetched from the network exactly once, ever;
//!   * **memory** — a decoded cover becomes one GPU texture, kept under a
//!     least-recently-drawn cap so a long session cannot grow without bound.
//!
//! Nothing here runs on the UI thread. A cover that is not ready returns
//! `None` and the caller draws its placeholder; the download and the decode
//! happen on a worker thread, and `pump` (called once a frame) uploads
//! whatever arrived. The disk cache is pruned to `DISK_CAP` entries.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

use crate::qobuz;

/// GPU textures kept in memory at once. The least recently drawn are dropped.
const TEXTURE_CAP: usize = 192;
/// Cover files kept on disk before the oldest are pruned.
const DISK_CAP: usize = 512;
/// Refuse anything bigger than this before decoding it.
const MAX_BYTES: usize = 8 * 1024 * 1024;

enum Msg {
    Ready {
        key: String,
        image: egui::ColorImage,
        from_disk: bool,
    },
    Failed {
        key: String,
        error: String,
    },
}

#[derive(Default)]
struct Inner {
    textures: HashMap<String, egui::TextureHandle>,
    /// Texture keys, oldest first.
    lru: VecDeque<String>,
    /// Kept as a set so a pending key is a cheap contains().
    pending: HashSet<String>,
    errors: HashMap<String, String>,
    hits: u64,
    misses: u64,
    disk_hits: u64,
    disk_writes: u64,
}

impl Inner {
    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.lru.iter().position(|k| k == key) {
            let k = self.lru.remove(pos).unwrap();
            self.lru.push_back(k);
        }
    }

    fn insert(&mut self, key: String, tex: egui::TextureHandle) {
        if self.textures.insert(key.clone(), tex).is_none() {
            self.lru.push_back(key);
        } else {
            self.touch(&key);
        }
        while self.textures.len() > TEXTURE_CAP {
            if let Some(old) = self.lru.pop_front() {
                self.textures.remove(&old);
            } else {
                break;
            }
        }
    }
}

/// A snapshot of what the cache is holding, for the screens that show it.
#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    pub memory: usize,
    pub pending: usize,
    pub disk_files: usize,
    pub hits: u64,
    pub misses: u64,
    pub disk_hits: u64,
    pub disk_writes: u64,
    pub errors: usize,
}

/// The cover cache. Cheap to share: every method takes `&self`.
pub struct ArtworkCache {
    dir: PathBuf,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    inner: RefCell<Inner>,
    agent: ureq::Agent,
}

impl ArtworkCache {
    pub fn new() -> Self {
        Self::with_dir(cache_dir())
    }

    /// A cache rooted at a specific directory — used by the tests, and handy
    /// if a caller ever wants to keep covers somewhere else.
    pub fn with_dir(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        prune(&dir, DISK_CAP);
        let (tx, rx) = channel();
        ArtworkCache {
            dir,
            tx,
            rx,
            inner: RefCell::new(Inner::default()),
            agent: qobuz::agent(),
        }
    }

    /// Where covers live on disk, so a screen can point at it.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The texture for a cover that is ready, or `None` — in which case the
    /// fetch has just been started (or has already failed).
    pub fn remote(&self, url: &str) -> Option<egui::TextureHandle> {
        let key = url.to_owned();
        {
            let mut inner = self.inner.borrow_mut();
            if let Some(tex) = inner.textures.get(&key).cloned() {
                inner.touch(&key);
                inner.hits += 1;
                return Some(tex);
            }
            if inner.pending.contains(&key) || inner.errors.contains_key(&key) {
                return None;
            }
            inner.pending.insert(key.clone());
            inner.misses += 1;
        }
        self.spawn(key, url.to_owned());
        None
    }

    /// Has this cover already failed? Screens can say so instead of spinning.
    pub fn error(&self, url: &str) -> Option<String> {
        self.inner.borrow().errors.get(url).cloned()
    }

    fn path_for(&self, url: &str) -> PathBuf {
        self.dir.join(qobuz::md5_hex(url))
    }

    fn spawn(&self, key: String, url: String) {
        let tx = self.tx.clone();
        let path = self.path_for(&url);
        let agent = self.agent.clone();
        let job = move || {
            let from_disk = path.exists();
            let bytes = if from_disk {
                std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
            } else if let Some(drawn) = crate::fixture::cover_png(&url) {
                // A sample library cover (`--fixture`): drawn here, never fetched.
                Ok(drawn)
            } else {
                match download(&agent, &url) {
                    Ok(b) => Ok(b),
                    Err(e) => Err(e),
                }
            };
            let bytes = match bytes {
                Ok(b) => b,
                Err(error) => {
                    let _ = tx.send(Msg::Failed { key, error });
                    return;
                }
            };
            let image = match decode(&bytes) {
                Ok(i) => i,
                Err(error) => {
                    let _ = tx.send(Msg::Failed { key, error });
                    return;
                }
            };
            if !from_disk {
                // Only keep what decoded cleanly.
                let _ = std::fs::write(&path, &bytes);
            }
            let _ = tx.send(Msg::Ready { key, image, from_disk });
        };
        // A `--fixture` run draws its covers in the frame that asks for them,
        // so they are on screen one frame later on every run, however busy the
        // computer is; everywhere else a cover is a worker of its own.
        if crate::fixture::is_active() {
            job();
        } else {
            std::thread::spawn(job);
        }
    }

    /// Upload whatever the workers finished since the last frame.
    pub fn pump(&self, ctx: &egui::Context) {
        let mut arrived = 0usize;
        loop {
            let msg = self.rx.try_recv();
            let msg = match msg {
                Ok(m) => m,
                Err(_) => break,
            };
            arrived += 1;
            let mut inner = self.inner.borrow_mut();
            match msg {
                Msg::Ready { key, image, from_disk } => {
                    inner.pending.remove(&key);
                    inner.errors.remove(&key);
                    if from_disk {
                        inner.disk_hits += 1;
                    } else {
                        inner.disk_writes += 1;
                    }
                    let tex = ctx.load_texture(&key, image, egui::TextureOptions::LINEAR);
                    inner.insert(key, tex);
                }
                Msg::Failed { key, error } => {
                    inner.pending.remove(&key);
                    inner.errors.insert(key, error);
                }
            }
        }
        if arrived > 0 {
            ctx.request_repaint();
        }
    }

    /// How many covers are still being fetched or decoded, so a caller can ask
    /// for another frame while something is on its way. Reading this does not
    /// touch the disk (unlike `stats`, which counts the cache directory).
    pub fn pending(&self) -> usize {
        self.inner.borrow().pending.len()
    }

    pub fn stats(&self) -> Stats {
        let inner = self.inner.borrow();
        Stats {
            memory: inner.textures.len(),
            pending: inner.pending.len(),
            disk_files: count_files(&self.dir),
            hits: inner.hits,
            misses: inner.misses,
            disk_hits: inner.disk_hits,
            disk_writes: inner.disk_writes,
            errors: inner.errors.len(),
        }
    }
}

impl Default for ArtworkCache {
    fn default() -> Self {
        Self::new()
    }
}

fn download(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("cover download: {e}"))?;
    if let Some(len) = resp.header("Content-Length").and_then(|s| s.parse::<usize>().ok()) {
        if len > MAX_BYTES {
            return Err(format!("cover is {len} bytes — too big to cache"));
        }
    }
    let mut buf = Vec::new();
    resp.into_reader()
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("cover download: {e}"))?;
    if buf.is_empty() {
        return Err("cover download was empty".to_owned());
    }
    Ok(buf)
}

fn decode(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("cover decode: {e}"))?
        .to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        size,
        img.as_raw(),
    ))
}

/// `$XDG_CACHE_HOME/resonance/covers` (falling back to `~/.cache/…`), or the
/// Windows cache folder of the same name — see `paths`.
pub fn cache_dir() -> PathBuf {
    crate::paths::cache_dir().join("covers")
}

fn count_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().filter(|e| e.path().is_file()).count())
        .unwrap_or(0)
}

/// Keep the newest `cap` files, drop the rest. Cheap enough to run at start-up.
fn prune(dir: &Path, cap: usize) {
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .flatten()
            .filter(|e| e.path().is_file())
            .filter_map(|e| {
                let t = e.metadata().ok()?.modified().ok()?;
                Some((t, e.path()))
            })
            .collect(),
        Err(_) => return,
    };
    if files.len() <= cap {
        return;
    }
    files.sort_by_key(|(t, _)| *t);
    let drop = files.len() - cap;
    for (_, path) in files.into_iter().take(drop) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// A real 2×2 PNG, encoded with the same `image` build the app uses.
    fn tiny_png() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 30, 40, 255]));
        let mut buf = Vec::new();
        let mut cursor = std::io::Cursor::new(&mut buf);
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .expect("encode png");
        buf
    }

    #[test]
    fn a_cover_is_fetched_once_then_served_from_disk() {
        let png = tiny_png();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut s = match stream {
                    Ok(s) => s,
                    Err(_) => break,
                };
                counter.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = std::io::Read::read(&mut s, &mut buf);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    png.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&png);
                let _ = s.flush();
            }
        });

        let dir = std::env::temp_dir().join(format!("resonance-covers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let url = format!("http://127.0.0.1:{port}/cover.png");
        let ctx = egui::Context::default();

        let cache = ArtworkCache::with_dir(dir.clone());
        assert!(cache.remote(&url).is_none(), "the first draw is a placeholder");

        let mut ready = false;
        for _ in 0..300 {
            cache.pump(&ctx);
            if cache.remote(&url).is_some() {
                ready = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(ready, "the cover should be ready once the worker finished");
        assert_eq!(count_files(&dir), 1, "the cover is written to the disk cache");
        assert_eq!(requests.load(Ordering::SeqCst), 1, "exactly one network fetch");
        let stats = cache.stats();
        assert_eq!(stats.memory, 1);
        assert_eq!(stats.disk_writes, 1);

        // A fresh cache over the same directory must read the file back, not
        // go to the network again.
        let cache2 = ArtworkCache::with_dir(dir.clone());
        let mut ready2 = false;
        for _ in 0..300 {
            cache2.pump(&ctx);
            if cache2.remote(&url).is_some() {
                ready2 = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(ready2, "the second cache reads the same cover from disk");
        assert_eq!(requests.load(Ordering::SeqCst), 1, "still exactly one network fetch");
        assert_eq!(cache2.stats().disk_hits, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cover_that_is_not_an_image_is_recorded_as_failed() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut s = match stream {
                    Ok(s) => s,
                    Err(_) => break,
                };
                let body = b"not an image at all";
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(body);
                let _ = s.flush();
            }
        });

        let dir = std::env::temp_dir().join(format!("resonance-bad-cover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let url = format!("http://127.0.0.1:{port}/nope");
        let ctx = egui::Context::default();
        let cache = ArtworkCache::with_dir(dir.clone());
        assert!(cache.remote(&url).is_none());

        let mut failed = false;
        for _ in 0..300 {
            cache.pump(&ctx);
            if cache.error(&url).is_some() {
                failed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(failed, "a body that is not an image is recorded as an error");
        assert_eq!(count_files(&dir), 0, "nothing undecodable is kept on disk");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
