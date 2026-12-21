//! The sample library: an invented Qobuz account that lives in a file, so every
//! screen of the window can be drawn — and photographed — on a computer with no
//! Qobuz account, no network and no sound card.
//!
//! The app keeps no catalogue of its own: with nobody signed in it draws only
//! the sign-in gate, so `--screenshot` alone can only ever show that gate (and
//! About and Settings, which are drawn before it). `--fixture <dir>` stands an
//! account in for the real one. It reads `<dir>/world.json` — a small, made-up
//! catalogue: artists, records, a saved library, playlists, a play history and
//! the frozen clock they are told against — and then:
//!
//! * builds a fresh working folder, `<temp>/resonance-fixture`, holding the
//!   saved sign-in (`qobuz.json`), the play log and the version record that
//!   file describes, and points `paths::config_dir`, `cache_dir` and `data_dir`
//!   at it, so the person's own sign-in, library, history and settings are
//!   never read or written;
//! * answers every Qobuz call from the same file (`FixtureUpstream`, the same
//!   `qobuz::Upstream` seam the unit tests' `StubUpstream` uses), in the shapes
//!   the live API answers with, so the window runs its real code paths — the
//!   library read, the upstream pull, the live search, the album and artist
//!   pages — end to end;
//! * draws the covers here instead of downloading them (`cover_png`);
//! * freezes the clock at the file's `now` (`now_unix`, `local_hour`), so a
//!   play's age, the time-of-day signal and every "saved 3 hours ago" read the
//!   same on every run;
//! * keeps the sound card and the sign-in hand-off port closed, and points the
//!   HTTP agent at a closed local port (`qobuz::agent`), so nothing that slips
//!   past the stand-in can reach the network.
//!
//! On top of that a *scene* (`--scene`) puts the window in one state worth a
//! picture: a view, an album page, a search with results, an open row menu.
//! With `--screenshot` the scene is set up once the sample account has finished
//! loading, the window's clock is pinned to one frame = 1/60 s and stray pointer
//! events are dropped (`pin_input`), and the picture is taken only once nothing
//! is in flight any more — so the same build draws the same pixels every time
//! (`scripts/desktop-shots.sh` relies on that).
//!
//! Nothing in this module runs unless `--fixture` is given; a normal start never
//! touches it.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::{MenuTarget, ResonanceApp, View};
use crate::qobuz::Upstream;

/// The host every sample cover is served from. `.invalid` is reserved (RFC
/// 2606), so a sample URL can never reach a real server even if it leaked.
pub const COVER_HOST: &str = "covers.sample.invalid";

/// The working folder's name under the system's temporary folder.
pub const WORK_DIR: &str = "resonance-fixture";

/// How many frames the window is drawn, after everything has settled, before
/// the picture is asked for. At the pinned 1/60 s per frame that is half a
/// second, longer than any egui animation.
pub const SETTLE_FRAMES: u64 = 30;

/// How long (wall clock) a picture waits for the sample account to settle
/// before it is taken anyway, so a run can never hang.
pub const SETTLE_TIMEOUT_S: f64 = 60.0;

/// The base of every sample track id: album n (1-based, in file order), track
/// k is `TRACK_ID_BASE + n * 100 + k`. Qobuz track ids are numbers; these are
/// in a range of their own so they read as invented.
pub const TRACK_ID_BASE: u64 = 92_000_000;

// ---------------------------------------------------------------------------
// The world file
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
pub struct World {
    /// The frozen clock, Unix seconds.
    pub now: u64,
    pub user: User,
    #[serde(default)]
    pub versions: Versions,
    pub artists: Vec<Artist>,
    pub albums: Vec<Album>,
    #[serde(default)]
    pub saved_tracks: Vec<String>,
    #[serde(default)]
    pub followed_artists: Vec<String>,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub stories: Vec<Story>,
    #[serde(default)]
    pub plays: Vec<Play>,
    #[serde(default)]
    pub recent_searches: Vec<String>,
    pub scene: SceneData,
}

#[derive(Clone, Debug, Deserialize)]
pub struct User {
    pub id: String,
    pub display_name: String,
    pub plan: String,
}

/// The version record (`versions.json`) the sample copy starts with.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Versions {
    #[serde(default)]
    pub last_version: String,
    #[serde(default)]
    pub acknowledged: String,
    #[serde(default)]
    pub first_ms: u64,
    #[serde(default)]
    pub last_ms: u64,
    #[serde(default)]
    pub opens: u64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Artist {
    pub id: String,
    pub name: String,
    pub genre: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Album {
    pub id: String,
    pub title: String,
    /// The artist's id.
    pub artist: String,
    pub genre: String,
    pub label: String,
    /// `release_date_original`, `YYYY-MM-DD`.
    pub date: String,
    #[serde(default)]
    pub hires: bool,
    #[serde(default = "default_release_type")]
    pub release_type: String,
    #[serde(default = "default_product_type")]
    pub product_type: String,
    /// On the account's saved albums.
    #[serde(default)]
    pub saved: bool,
    /// On the `discover/index` shelves.
    #[serde(default)]
    pub discover: bool,
    /// Offered by `album/suggest` and `radio/artist`. False keeps a record out
    /// of the upstream pull, so it stays a record the catalogue does not hold
    /// (the remote album and artist pages need one).
    #[serde(default = "yes")]
    pub upstream: bool,
    /// `[title, seconds]`, in track order.
    pub tracks: Vec<(String, u32)>,
}

fn default_release_type() -> String {
    "album".to_string()
}
fn default_product_type() -> String {
    "album".to_string()
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub tracks: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Story {
    pub id: String,
    pub title: String,
    pub description: String,
    pub rubric: String,
    pub author: String,
    pub date: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Play {
    pub track: String,
    pub hours_ago: f64,
    pub source: String,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub listened_s: u32,
    #[serde(default)]
    pub hour: Option<u8>,
}

/// What the scenes point at, by the world's own ids and track refs.
#[derive(Clone, Debug, Deserialize)]
pub struct SceneData {
    pub now_playing: String,
    pub position_s: f32,
    pub queue: Vec<String>,
    #[serde(default)]
    pub queue_suggested: Vec<String>,
    #[serde(default)]
    pub queue_played: Vec<String>,
    pub search_query: String,
    pub album: String,
    pub artist: String,
    pub remote_album: String,
    pub remote_artist: String,
    pub menu_track: String,
    pub menu_at: [f32; 2],
}

/// One track, resolved: where it sits in the world and its Qobuz-style id.
#[derive(Clone, Debug)]
pub struct TrackRef<'a> {
    pub album: &'a Album,
    pub number: usize,
    pub id: u64,
    pub title: &'a str,
    pub duration_s: u32,
}

impl World {
    pub fn parse(text: &str) -> Result<World, String> {
        let world: World =
            serde_json::from_str(text).map_err(|e| format!("world.json: {e}"))?;
        world.check()?;
        Ok(world)
    }

    pub fn load(dir: &Path) -> Result<World, String> {
        let path = dir.join("world.json");
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        World::parse(&text)
    }

    /// Every reference in the file names something that exists, so a typo is
    /// an error at start rather than a quietly empty screen.
    fn check(&self) -> Result<(), String> {
        for a in &self.albums {
            if self.artist(&a.artist).is_none() {
                return Err(format!("world.json: album {} names unknown artist {}", a.id, a.artist));
            }
        }
        let mut refs: Vec<&str> = Vec::new();
        refs.extend(self.saved_tracks.iter().map(String::as_str));
        refs.extend(self.playlists.iter().flat_map(|p| p.tracks.iter().map(String::as_str)));
        refs.extend(self.plays.iter().map(|p| p.track.as_str()));
        refs.push(&self.scene.now_playing);
        refs.push(&self.scene.menu_track);
        refs.extend(self.scene.queue.iter().map(String::as_str));
        refs.extend(self.scene.queue_suggested.iter().map(String::as_str));
        refs.extend(self.scene.queue_played.iter().map(String::as_str));
        for r in refs {
            if self.track(r).is_none() {
                return Err(format!("world.json: no track {r}"));
            }
        }
        for id in self.followed_artists.iter().chain([&self.scene.artist, &self.scene.remote_artist]) {
            if self.artist(id).is_none() {
                return Err(format!("world.json: no artist {id}"));
            }
        }
        for id in [&self.scene.album, &self.scene.remote_album] {
            if self.album(id).is_none() {
                return Err(format!("world.json: no album {id}"));
            }
        }
        Ok(())
    }

    pub fn artist(&self, id: &str) -> Option<&Artist> {
        self.artists.iter().find(|a| a.id == id)
    }

    pub fn album(&self, id: &str) -> Option<&Album> {
        self.albums.iter().find(|a| a.id == id)
    }

    /// A track by its ref, `"<album id>#<track number>"` (1-based).
    pub fn track(&self, r: &str) -> Option<TrackRef<'_>> {
        let (album_id, number) = r.split_once('#')?;
        let number: usize = number.parse().ok()?;
        let album_index = self.albums.iter().position(|a| a.id == album_id)?;
        let album = &self.albums[album_index];
        let (title, duration_s) = album.tracks.get(number.checked_sub(1)?)?;
        Some(TrackRef {
            album,
            number,
            id: TRACK_ID_BASE + (album_index as u64 + 1) * 100 + number as u64,
            title,
            duration_s: *duration_s,
        })
    }

    /// A track by its Qobuz-style id.
    pub fn track_by_id(&self, id: &str) -> Option<TrackRef<'_>> {
        let id: u64 = id.parse().ok()?;
        let rest = id.checked_sub(TRACK_ID_BASE)?;
        let album_index = (rest / 100).checked_sub(1)? as usize;
        let album = self.albums.get(album_index)?;
        self.track(&format!("{}#{}", album.id, rest % 100))
    }

    fn tracks_of<'a>(&'a self, album: &'a Album) -> impl Iterator<Item = TrackRef<'a>> + 'a {
        (1..=album.tracks.len()).filter_map(move |n| self.track(&format!("{}#{n}", album.id)))
    }

    // -- the reply shapes ----------------------------------------------------

    fn image(kind: &str, id: &str) -> Value {
        let url = cover_url(kind, id);
        json!({ "thumbnail": url, "small": url, "large": url })
    }

    fn artist_json(&self, id: &str) -> Value {
        let a = self.artist(id);
        json!({
            "id": num(id),
            "name": a.map(|a| a.name.as_str()).unwrap_or(""),
            "albums_count": self.albums.iter().filter(|al| al.artist == id).count(),
            "image": World::image("artist", id),
            "genre": { "name": a.map(|a| a.genre.as_str()).unwrap_or("") },
        })
    }

    /// An album object as `album/get`, `favorite/getUserFavorites` and
    /// `catalog/search` carry it.
    fn album_json(&self, a: &Album) -> Value {
        json!({
            "id": a.id,
            "title": a.title,
            "artist": { "id": num(&a.artist), "name": self.artist(&a.artist).map(|x| x.name.as_str()).unwrap_or("") },
            "genre": { "name": a.genre },
            "label": { "name": a.label },
            "release_date_original": a.date,
            "tracks_count": a.tracks.len(),
            "hires": a.hires,
            "hires_streamable": a.hires,
            "streamable": true,
            "release_type": a.release_type,
            "product_type": a.product_type,
            "image": World::image("cover", &a.id),
            "duration": a.tracks.iter().map(|t| t.1).sum::<u32>(),
        })
    }

    /// A track object; `with_album` nests the album, as every endpoint but
    /// `album/get` does.
    fn track_json(&self, t: &TrackRef<'_>, with_album: bool) -> Value {
        let artist = &t.album.artist;
        let mut v = json!({
            "id": t.id,
            "title": t.title,
            "duration": t.duration_s,
            "track_number": t.number,
            "hires": t.album.hires,
            "streamable": true,
            "performer": { "id": num(artist), "name": self.artist(artist).map(|x| x.name.as_str()).unwrap_or("") },
            "release_date_original": t.album.date,
        });
        if with_album {
            v["album"] = self.album_json(t.album);
        }
        v
    }

    fn playlist_json(&self, p: &Playlist) -> Value {
        json!({
            "id": num(&p.id),
            "name": p.name,
            "tracks_count": p.tracks.len(),
            "owner": { "name": p.owner },
            "image": World::image("playlist", &p.id),
        })
    }

    /// `{ key: { offset, limit, total, items } }`, the list shape every Qobuz
    /// list endpoint answers with.
    fn page(key: &str, items: Vec<Value>) -> Value {
        let total = items.len();
        let mut v = serde_json::Map::new();
        v.insert(
            key.to_string(),
            json!({ "offset": 0, "limit": total.max(1), "total": total, "items": items }),
        );
        Value::Object(v)
    }

    /// The reply Qobuz would give to `path` with `params`, or the error it
    /// would raise. Pure, so every endpoint is unit-tested without a window.
    pub fn reply(&self, path: &str, params: &[(String, String)]) -> Result<Value, String> {
        let p = |k: &str| {
            params
                .iter()
                .find(|(kk, _)| kk == k)
                .map(|(_, v)| v.as_str())
                .unwrap_or("")
        };
        match path {
            "user/get" => Ok(json!({
                "id": self.user.id,
                "login": self.user.id,
                "display_name": self.user.display_name,
                "credential": { "label": self.user.plan },
            })),
            "favorite/getUserFavorites" => match p("type") {
                "tracks" => Ok(World::page(
                    "tracks",
                    self.saved_tracks
                        .iter()
                        .filter_map(|r| self.track(r))
                        .map(|t| self.track_json(&t, true))
                        .collect(),
                )),
                "albums" => Ok(World::page(
                    "albums",
                    self.albums.iter().filter(|a| a.saved).map(|a| self.album_json(a)).collect(),
                )),
                "artists" => Ok(World::page(
                    "artists",
                    self.followed_artists.iter().map(|id| self.artist_json(id)).collect(),
                )),
                other => Err(format!("400 — unknown favourite type {other:?}")),
            },
            "playlist/getUserPlaylists" => Ok(World::page(
                "playlists",
                self.playlists.iter().map(|p| self.playlist_json(p)).collect(),
            )),
            "playlist/get" => {
                let id = p("playlist_id");
                let pl = self
                    .playlists
                    .iter()
                    .find(|pl| pl.id == id)
                    .ok_or_else(|| format!("404 — no playlist {id}"))?;
                let mut v = self.playlist_json(pl);
                v["tracks"] = World::page(
                    "tracks",
                    pl.tracks
                        .iter()
                        .filter_map(|r| self.track(r))
                        .map(|t| self.track_json(&t, true))
                        .collect(),
                )["tracks"]
                    .clone();
                Ok(v)
            }
            "album/get" => {
                let id = p("album_id");
                let a = self.album(id).ok_or_else(|| format!("404 — no album {id}"))?;
                let mut v = self.album_json(a);
                v["tracks"] = World::page(
                    "tracks",
                    self.tracks_of(a).map(|t| self.track_json(&t, false)).collect(),
                )["tracks"]
                    .clone();
                Ok(v)
            }
            // Same genre, not the seed, offered upstream: Qobuz's "more like this".
            "album/suggest" => {
                let id = p("album_id");
                let seed = self.album(id).ok_or_else(|| format!("404 — no album {id}"))?;
                Ok(World::page(
                    "albums",
                    self.albums
                        .iter()
                        .filter(|a| a.id != seed.id && a.upstream && a.genre == seed.genre)
                        .map(|a| {
                            let mut v = self.album_json(a);
                            // `album/suggest` names its artist in a list.
                            v["artists"] = json!([v["artist"].clone()]);
                            v
                        })
                        .collect(),
                ))
            }
            // The station: the other artists of the seed's genre, one track each.
            "radio/artist" => {
                let id = p("artist_id");
                let seed = self.artist(id).ok_or_else(|| format!("404 — no artist {id}"))?;
                let items: Vec<Value> = self
                    .albums
                    .iter()
                    .filter(|a| a.upstream && a.genre == seed.genre && a.artist != seed.id)
                    .filter_map(|a| self.track(&format!("{}#1", a.id)))
                    .map(|t| self.track_json(&t, true))
                    .collect();
                Ok(json!({
                    "title": format!("{} radio", seed.name),
                    "images": { "large": cover_url("artist", id) },
                    "tracks": { "limit": items.len(), "items": items },
                }))
            }
            "discover/index" => Ok(json!({
                "containers": {
                    "new_releases": {
                        "id": "new_releases",
                        "data": { "items": self.albums.iter().filter(|a| a.discover && a.upstream).map(|a| self.album_json(a)).collect::<Vec<_>>() }
                    }
                }
            })),
            "artist/get" => {
                let id = p("artist_id");
                if self.artist(id).is_none() {
                    return Err(format!("404 — no artist {id}"));
                }
                let mut v = self.artist_json(id);
                v["albums"] = World::page(
                    "albums",
                    self.albums.iter().filter(|a| a.artist == id).map(|a| self.album_json(a)).collect(),
                )["albums"]
                    .clone();
                Ok(v)
            }
            "track/get" => {
                let id = p("track_id");
                let t = self.track_by_id(id).ok_or_else(|| format!("404 — no track {id}"))?;
                Ok(self.track_json(&t, true))
            }
            "catalog/search" => Ok(self.search(p("query"))),
            "favorite/create" | "favorite/delete" => Ok(json!({ "status": "success" })),
            // The sample library has no audio to sign.
            other => Err(format!(
                "the sample library has no reply for {other} (nothing leaves this computer in a --fixture run)"
            )),
        }
    }

    /// `catalog/search` over the whole sample catalogue: every record whose
    /// title (or artist name) contains the query, case ignored.
    fn search(&self, query: &str) -> Value {
        let q = query.trim().to_lowercase();
        let hit = |s: &str| !q.is_empty() && s.to_lowercase().contains(&q);
        let artists: Vec<&Artist> = self.artists.iter().filter(|a| hit(&a.name)).collect();
        let albums: Vec<&Album> = self
            .albums
            .iter()
            .filter(|a| hit(&a.title) || self.artist(&a.artist).map(|x| hit(&x.name)).unwrap_or(false))
            .collect();
        let tracks: Vec<TrackRef<'_>> = self
            .albums
            .iter()
            .flat_map(|a| self.tracks_of(a))
            .filter(|t| hit(t.title))
            .take(20)
            .collect();
        let playlists: Vec<&Playlist> = self.playlists.iter().filter(|p| hit(&p.name)).collect();
        let stories: Vec<&Story> = self
            .stories
            .iter()
            .filter(|s| hit(&s.title) || hit(&s.description))
            .collect();
        let mut most_popular: Vec<Value> = Vec::new();
        if let Some(a) = albums.first() {
            most_popular.push(json!({ "type": "albums", "content": self.album_json(a) }));
        }
        if let Some(t) = tracks.first() {
            most_popular.push(json!({ "type": "tracks", "content": self.track_json(t, true) }));
        }
        if let Some(a) = artists.first() {
            most_popular.push(json!({ "type": "artists", "content": self.artist_json(&a.id) }));
        }
        let mut v = json!({ "query": query });
        for (key, items) in [
            ("artists", artists.iter().map(|a| self.artist_json(&a.id)).collect::<Vec<_>>()),
            ("albums", albums.iter().map(|a| self.album_json(a)).collect()),
            ("tracks", tracks.iter().map(|t| self.track_json(t, true)).collect()),
            ("playlists", playlists.iter().map(|p| self.playlist_json(p)).collect()),
            (
                "stories",
                stories
                    .iter()
                    .map(|s| {
                        json!({
                            "id": s.id,
                            "title": s.title,
                            "description_short": s.description,
                            "section_slugs": [s.rubric],
                            "authors": [{ "name": s.author }],
                            "display_date": s.date,
                        })
                    })
                    .collect(),
            ),
            ("most_popular", most_popular),
        ] {
            v[key] = World::page(key, items)[key].clone();
        }
        v
    }

    // -- the files a signed-in copy keeps ------------------------------------

    /// `qobuz.json`: the saved sign-in, in the shape `Session::save` writes.
    /// The token is not a token; nothing would accept it.
    pub fn session_json(&self) -> Value {
        json!({
            "app_id": "000000000",
            "app_secret": "",
            "signing_secret": "",
            "user_auth_token": "sample-token-not-a-real-sign-in",
            "user_id": self.user.id,
            "display_name": self.user.display_name,
            "plan": self.user.plan,
        })
    }

    /// The play log, in the lines `plays::start_line` and `outcome_line` write.
    pub fn plays_jsonl(&self) -> String {
        let mut out = String::new();
        for p in &self.plays {
            let Some(t) = self.track(&p.track) else { continue };
            let at = self.now.saturating_sub((p.hours_ago * 3600.0).round() as u64);
            let id = t.id.to_string();
            out.push_str(&crate::plays::start_line(&id, at, &p.source, p.hour));
            if let Some(o) = p
                .outcome
                .as_deref()
                .and_then(resonance_taste::ListenOutcome::from_key)
            {
                out.push_str(&crate::plays::outcome_line(&id, at, o, p.listened_s, p.hour));
            }
        }
        out
    }

    /// `versions.json`, so the version section and What's new read the same
    /// on every run.
    pub fn versions_json(&self) -> Value {
        let v = &self.versions;
        json!({
            "schema": 1,
            "first_ms": v.first_ms,
            "last_ms": v.last_ms,
            "opens": v.opens,
            "last_version": v.last_version,
            "acknowledged": v.acknowledged,
            "runs": if v.last_version.is_empty() { json!([]) } else {
                json!([{ "version": v.last_version, "first_ms": v.first_ms, "opens": v.opens }])
            },
        })
    }
}

/// A numeric id as a JSON number when it is one (Qobuz sends numbers for
/// artists, tracks and playlists), as a string otherwise.
fn num(id: &str) -> Value {
    match id.parse::<u64>() {
        Ok(n) => json!(n),
        Err(_) => json!(id),
    }
}

/// The URL a sample cover is served at.
pub fn cover_url(kind: &str, id: &str) -> String {
    format!("https://{COVER_HOST}/{kind}/{id}.png")
}

// ---------------------------------------------------------------------------
// The upstream stand-in
// ---------------------------------------------------------------------------

/// The Qobuz the window talks to in a `--fixture` run: `World::reply` behind
/// the app's own `Upstream` seam. It never opens a socket.
pub struct FixtureUpstream {
    world: &'static World,
}

impl Upstream for FixtureUpstream {
    fn get(&self, url: &str, _headers: &[(&str, &str)]) -> Result<String, String> {
        let (path, params) = split_url(url);
        let v = self.world.reply(&path, &params)?;
        serde_json::to_string(&v).map_err(|e| e.to_string())
    }
}

/// `https://…/api.json/0.2/album/get?app_id=…&album_id=sa01` →
/// (`album/get`, `[("app_id", …), ("album_id", "sa01")]`).
pub fn split_url(url: &str) -> (String, Vec<(String, String)>) {
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let segments: Vec<&str> = base.trim_end_matches('/').rsplit('/').take(2).collect();
    let path = match segments.as_slice() {
        [method, object] => format!("{object}/{method}"),
        [only] => only.to_string(),
        _ => String::new(),
    };
    let params = query
        .split('&')
        .filter(|kv| !kv.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (url_decode(k), url_decode(v))
        })
        .collect();
    (path, params)
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------
// Covers
// ---------------------------------------------------------------------------

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A sample cover: a PNG drawn from the URL alone (two colours, a band and a
/// disc), so every record has artwork of its own and the same record always
/// has the same one. `None` for any URL that is not a sample cover.
pub fn cover_png(url: &str) -> Option<Vec<u8>> {
    let rest = url.strip_prefix(&format!("https://{COVER_HOST}/"))?;
    let h = fnv(rest);
    let side = 240u32;
    let hue = (h % 360) as f32;
    let hue2 = (hue + 50.0 + ((h >> 12) % 120) as f32) % 360.0;
    let a = hsv(hue, 0.55, 0.78);
    let b = hsv(hue2, 0.65, 0.32);
    let band_y = 60 + ((h >> 20) % 120) as u32;
    let (cx, cy) = (
        60.0 + ((h >> 28) % 120) as f32,
        60.0 + ((h >> 36) % 120) as f32,
    );
    let r = 28.0 + ((h >> 44) % 40) as f32;
    let round = rest.starts_with("artist/");
    let mut img = image::RgbaImage::new(side, side);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let t = (x + y) as f32 / (2 * side) as f32;
        let mut c = [
            lerp(a[0], b[0], t),
            lerp(a[1], b[1], t),
            lerp(a[2], b[2], t),
        ];
        if y >= band_y && y < band_y + 14 {
            c = [c[0] / 2 + 120, c[1] / 2 + 120, c[2] / 2 + 120];
        }
        let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
        if d < r {
            c = [255 - c[0] / 3, 255 - c[1] / 3, 255 - c[2] / 3];
        }
        let mut alpha = 255u8;
        if round {
            let m = side as f32 / 2.0;
            if ((x as f32 - m).powi(2) + (y as f32 - m).powi(2)).sqrt() > m {
                alpha = 0;
            }
        }
        *px = image::Rgba([c[0], c[1], c[2], alpha]);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .ok()?;
    Some(out.into_inner())
}

fn lerp(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t).round() as u8
}

fn hsv(h: f32, s: f32, v: f32) -> [u8; 3] {
    let c = v * s;
    let hh = (h / 60.0) % 6.0;
    let x = c * (1.0 - ((hh % 2.0) - 1.0).abs());
    let (r, g, b) = match hh as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    ]
}

// ---------------------------------------------------------------------------
// Scenes
// ---------------------------------------------------------------------------

/// One state of the window worth a picture. Every signed-in scene has a track
/// loaded (paused) in the player bar and a queue behind it, except
/// `DiscoverIdle`, which shows the player with nothing in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// One of the ten views, as `--view` opens it.
    View(View),
    DiscoverIdle,
    /// Search with a query typed and its results back (library + Qobuz).
    SearchResults,
    /// A library album page, opened from Library.
    Album,
    /// A library artist page, opened from Library.
    Artist,
    /// A record the library does not hold, opened from the search results.
    RemoteAlbum,
    /// An artist the library does not hold, opened from the search results.
    RemoteArtist,
    /// A track row's menu (right-click / long press), open over Library.
    RowMenu,
    /// No account signed in: the sign-in gate.
    SignedOut,
    /// The queue page after "Clear play queue": the queue's empty state.
    QueueEmpty,
    /// The queue page with "Clear play queue" pressed: its "Clear queue?"
    /// question open over the full queue.
    QueueClearConfirm,
    /// Settings with a template's "Delete" pressed: its "Delete template …?"
    /// question open over the screen (the first starter template not in use).
    TemplateDeleteConfirm,
    /// The queue page with its last item playing: nothing upcoming, and the
    /// original's "Nothing else is queued up" line.
    QueueEnd,
    /// Search with a query nothing in the library or the catalogue matches.
    SearchNoResults,
    /// The `search-results` query with the kind filter on Artists, a group the
    /// query has no rows in.
    SearchFilteredOut,
    /// An artist page whose `artist/get` failed (an id the sample does not
    /// hold, so the sample upstream answers 404).
    RemoteArtistError,
    /// A record page whose `album/get` failed (an id the sample does not hold).
    RemoteAlbumError,
}

/// The query of the `search-no-results` scene: matches nothing in the sample.
pub const NO_RESULTS_QUERY: &str = "xqzv";

/// The artist id of the `remote-artist-error` scene: not in the sample.
pub const MISSING_ARTIST_ID: &str = "999999";

/// The album id of the `remote-album-error` scene: not in the sample.
pub const MISSING_ALBUM_ID: &str = "sa999";

/// Every scene name `--scene` takes, in the order the screenshot script
/// records them.
pub const SCENE_NAMES: [&str; 26] = [
    "discover",
    "discover-idle",
    "search",
    "search-results",
    "for-you",
    "quick-pick",
    "queue",
    "library",
    "album",
    "artist",
    "remote-album",
    "remote-artist",
    "row-menu",
    "playlists",
    "account",
    "settings",
    "about",
    "signed-out",
    "queue-empty",
    "queue-end",
    "search-no-results",
    "search-filtered-out",
    "remote-artist-error",
    "remote-album-error",
    "queue-clear-confirm",
    "template-delete-confirm",
];

impl Scene {
    pub fn parse(name: &str) -> Option<Scene> {
        Some(match name {
            "discover" => Scene::View(View::Discover),
            "search" => Scene::View(View::Search),
            "for-you" => Scene::View(View::ForYou),
            "quick-pick" => Scene::View(View::QuickPick),
            "queue" => Scene::View(View::Queue),
            "library" => Scene::View(View::Library),
            "playlists" => Scene::View(View::Playlists),
            "account" => Scene::View(View::Account),
            "settings" => Scene::View(View::Settings),
            "about" => Scene::View(View::About),
            "discover-idle" => Scene::DiscoverIdle,
            "search-results" => Scene::SearchResults,
            "album" => Scene::Album,
            "artist" => Scene::Artist,
            "remote-album" => Scene::RemoteAlbum,
            "remote-artist" => Scene::RemoteArtist,
            "row-menu" => Scene::RowMenu,
            "signed-out" => Scene::SignedOut,
            "queue-empty" => Scene::QueueEmpty,
            "queue-end" => Scene::QueueEnd,
            "search-no-results" => Scene::SearchNoResults,
            "search-filtered-out" => Scene::SearchFilteredOut,
            "remote-artist-error" => Scene::RemoteArtistError,
            "remote-album-error" => Scene::RemoteAlbumError,
            "queue-clear-confirm" => Scene::QueueClearConfirm,
            "template-delete-confirm" => Scene::TemplateDeleteConfirm,
            _ => return None,
        })
    }

    /// Whether the sample account is signed in for this scene.
    pub fn signed_in(self) -> bool {
        self != Scene::SignedOut
    }
}

/// Where a scene is in a run: waiting for the sample account to load, set up,
/// and how many quiet frames have been drawn since.
#[derive(Clone, Debug, Default)]
pub struct SceneRun {
    pub scene: Option<Scene>,
    pub applied: bool,
    pub quiet_frames: u64,
    pub warned: bool,
}

impl SceneRun {
    pub fn new(scene: Option<Scene>) -> SceneRun {
        SceneRun {
            scene,
            ..SceneRun::default()
        }
    }
}

// ---------------------------------------------------------------------------
// The active fixture
// ---------------------------------------------------------------------------

pub struct Fixture {
    /// The working folder: `config/`, `cache/` and `data/` under it.
    pub root: PathBuf,
    pub world: World,
    pub scene: Scene,
}

static ACTIVE: OnceLock<Fixture> = OnceLock::new();

/// The active sample library, if this run was started with `--fixture`.
pub fn active() -> Option<&'static Fixture> {
    ACTIVE.get()
}

pub fn is_active() -> bool {
    ACTIVE.get().is_some()
}

/// The folder a fixture run keeps its files in: `<temp>/resonance-fixture`.
pub fn work_dir() -> PathBuf {
    std::env::temp_dir().join(WORK_DIR)
}

/// Read `<source>/world.json`, build a fresh working folder from it and make it
/// the app's config, cache and data folders for the rest of the run. Called
/// once, from `main`, before anything reads a folder.
pub fn activate(source: &Path, scene: Scene) -> Result<&'static Fixture, String> {
    let world = World::load(source)?;
    let root = work_dir();
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    }
    write_state(&world, &root, scene)?;
    ACTIVE
        .set(Fixture { root, world, scene })
        .map_err(|_| "the sample library was already started".to_string())?;
    Ok(ACTIVE.get().expect("just set"))
}

/// The files a signed-in copy keeps, written under `root`.
pub fn write_state(world: &World, root: &Path, scene: Scene) -> Result<(), String> {
    let write = |rel: &str, text: String| -> Result<(), String> {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
    };
    for dir in ["config", "cache", "data"] {
        std::fs::create_dir_all(root.join(dir)).map_err(|e| format!("{}: {e}", root.display()))?;
    }
    if scene.signed_in() {
        write(
            "config/qobuz.json",
            serde_json::to_string_pretty(&world.session_json()).unwrap_or_default(),
        )?;
    }
    let uid: String = world
        .user
        .id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    write(&format!("data/plays-{uid}.jsonl"), world.plays_jsonl())?;
    write(
        "data/versions.json",
        serde_json::to_string_pretty(&world.versions_json()).unwrap_or_default(),
    )?;
    Ok(())
}

/// The fixture's config / cache / data folder, when a fixture run is active.
pub fn config_dir() -> Option<PathBuf> {
    active().map(|f| f.root.join("config"))
}
pub fn cache_dir() -> Option<PathBuf> {
    active().map(|f| f.root.join("cache"))
}
pub fn data_dir() -> Option<PathBuf> {
    active().map(|f| f.root.join("data"))
}

/// The frozen clock of a fixture run.
pub fn now_unix() -> Option<u64> {
    active().map(|f| f.world.now)
}

/// The hour of day in a fixture run: UTC, so the time-of-day signal does not
/// depend on the zone of the computer drawing the picture.
pub fn local_hour(unix_s: u64) -> Option<Option<u8>> {
    active().map(|_| Some(((unix_s % 86_400) / 3_600) as u8))
}

/// The Qobuz a fixture run talks to.
pub fn upstream() -> Option<Box<dyn Upstream>> {
    active().map(|f| Box::new(FixtureUpstream { world: &f.world }) as Box<dyn Upstream>)
}

// ---------------------------------------------------------------------------
// Driving the window
// ---------------------------------------------------------------------------

/// In a fixture *screenshot* run, pin the window's clock to the frame count
/// (1/60 s a frame) and drop pointer and keyboard events, so animations, the
/// search debounce and hover states come out the same on every run however
/// fast the frames are drawn and wherever the virtual display's pointer sits.
pub fn pin_input(frame: u64, raw: &mut egui::RawInput) {
    const DT: f32 = 1.0 / 60.0;
    raw.time = Some(frame as f64 / 60.0);
    raw.predicted_dt = DT;
    raw.events.retain(|e| {
        !matches!(
            e,
            egui::Event::PointerMoved(_)
                | egui::Event::MouseMoved(_)
                | egui::Event::PointerButton { .. }
                | egui::Event::PointerGone
                | egui::Event::MouseWheel { .. }
                | egui::Event::Key { .. }
                | egui::Event::Text(_)
                | egui::Event::Zoom(_)
        )
    });
    raw.hovered_files.clear();
    raw.dropped_files.clear();
}

/// Called once a frame, before anything is drawn. While the sample account is
/// still loading, draws an empty window and returns true (the frame is done);
/// once it has settled, sets the scene up (once) and returns false so the frame
/// is drawn as usual. Outside a fixture run it does nothing.
pub fn hold(app: &mut ResonanceApp, ctx: &egui::Context) -> bool {
    let Some(fixture) = active() else {
        return false;
    };
    if app.scene_run.applied || app.scene_run.scene.is_none() {
        return false;
    }
    // The library read is started by the drawing code once the gate is passed;
    // the hold comes first, so it starts it here.
    if app.qobuz.is_some() && app.lib_state == crate::app::LibState::Idle {
        app.start_library_load();
    }
    let loaded = app.qobuz.is_none() || app.lib_state == crate::app::LibState::Ready;
    if !loaded || app.workers_busy() {
        egui::CentralPanel::default().show(ctx, |_ui| {});
        ctx.request_repaint();
        return true;
    }
    let scene = app.scene_run.scene.expect("checked above");
    apply_scene(app, ctx, &fixture.world, scene);
    app.scene_run.applied = true;
    false
}

/// The capture condition of a fixture screenshot run: the scene is set up,
/// nothing is in flight, and `SETTLE_FRAMES` quiet frames have been drawn
/// since. `None` outside a fixture run.
pub fn capture_ready(app: &mut ResonanceApp) -> Option<bool> {
    active()?;
    if !app.scene_run.applied {
        return Some(false);
    }
    if app.workers_busy() {
        app.scene_run.quiet_frames = 0;
    } else {
        app.scene_run.quiet_frames += 1;
    }
    if app.scene_run.quiet_frames >= SETTLE_FRAMES {
        return Some(true);
    }
    // Never hang: past the timeout the picture is taken as it stands, and
    // the run says so.
    let waited = app.scene_started.elapsed().as_secs_f64();
    if waited >= SETTLE_TIMEOUT_S {
        if !app.scene_run.warned {
            eprintln!(
                "sample library: still busy after {SETTLE_TIMEOUT_S:.0}s — taking the picture anyway"
            );
            app.scene_run.warned = true;
        }
        return Some(true);
    }
    Some(false)
}

/// The catalogue index of a world track, once the library has been read.
fn cat_track(app: &ResonanceApp, world: &World, r: &str) -> Option<usize> {
    let id = world.track(r)?.id.to_string();
    app.cat.tracks.iter().position(|t| t.qobuz_id == id)
}

fn load_player(app: &mut ResonanceApp, world: &World) {
    let s = &world.scene;
    let ids: Vec<usize> = s.queue.iter().filter_map(|r| cat_track(app, world, r)).collect();
    let suggested: Vec<bool> = s
        .queue
        .iter()
        .filter(|r| cat_track(app, world, r).is_some())
        .map(|r| s.queue_suggested.contains(r))
        .collect();
    app.set_queue(ids, suggested);
    app.queue_played = s
        .queue_played
        .iter()
        .filter_map(|r| cat_track(app, world, r))
        .collect();
    app.now_playing = cat_track(app, world, &s.now_playing);
    app.position_s = s.position_s;
    app.playing = false;
    app.last_started_from = "library";
}

/// Put the window in `scene`'s state, through the same calls a click makes.
fn apply_scene(app: &mut ResonanceApp, ctx: &egui::Context, world: &World, scene: Scene) {
    let s = &world.scene;
    if scene.signed_in() && scene != Scene::DiscoverIdle && app.qobuz.is_some() {
        load_player(app, world);
    }
    // Earlier searches, as if they had been typed (oldest first).
    for q in &world.recent_searches {
        app.remember_search(q, "query", "", "search", 0);
    }
    let now_ms = (ctx.input(|i| i.time) * 1000.0) as u64;
    match scene {
        Scene::View(v) => app.view = v,
        Scene::DiscoverIdle | Scene::SignedOut => app.view = View::Discover,
        Scene::SearchResults => {
            app.view = View::Search;
            app.query = s.search_query.clone();
            // Enter in the search box: sent at once, no debounce.
            app.search_throttle.submit(now_ms, &s.search_query);
        }
        Scene::Album => {
            app.view = View::Library;
            if let Some(i) = app.cat.albums.iter().position(|a| a.qobuz_id == s.album) {
                app.open_album_page(i);
            }
        }
        Scene::Artist => {
            app.view = View::Library;
            if let Some(i) = app.cat.artists.iter().position(|a| a.qobuz_id == s.artist) {
                app.open_artist_page(i);
            }
        }
        Scene::RemoteAlbum | Scene::RemoteArtist => {
            app.view = View::Search;
            app.query = s.search_query.clone();
            app.search_throttle.submit(now_ms, &s.search_query);
            if scene == Scene::RemoteAlbum {
                app.open_album_qid(&s.remote_album, None);
            } else {
                app.open_artist_qid(&s.remote_artist, None);
            }
        }
        Scene::QueueEmpty => {
            app.view = View::Queue;
            // The same call "Clear play queue" makes once its "Clear queue?"
            // is answered "Clear queue".
            app.queue_clear();
        }
        Scene::QueueClearConfirm => {
            app.view = View::Queue;
            // What a press of "Clear play queue" does: ask, clear nothing.
            app.ask_queue_clear();
        }
        Scene::TemplateDeleteConfirm => {
            app.view = View::Settings;
            // What a press of a template's "Delete" does: ask, remove nothing.
            let name = app
                .settings
                .templates
                .iter()
                .find(|t| t.name != app.settings.active)
                .map(|t| t.name.clone());
            if let Some(name) = name {
                app.ask_template_delete(&name);
            }
        }
        Scene::QueueEnd => {
            app.view = View::Queue;
            if let Some(last) = app.queue.last().copied() {
                app.now_playing = Some(last);
                app.position_s = 0.0;
            }
        }
        Scene::SearchNoResults => {
            app.view = View::Search;
            app.query = NO_RESULTS_QUERY.to_string();
            app.search_throttle.submit(now_ms, NO_RESULTS_QUERY);
        }
        Scene::SearchFilteredOut => {
            app.view = View::Search;
            app.query = s.search_query.clone();
            app.kind_filter = Some(crate::search::Kind::Artist);
            app.search_throttle.submit(now_ms, &s.search_query);
        }
        Scene::RemoteArtistError => {
            app.view = View::Search;
            app.query = s.search_query.clone();
            app.search_throttle.submit(now_ms, &s.search_query);
            app.open_artist_qid(MISSING_ARTIST_ID, None);
        }
        Scene::RemoteAlbumError => {
            app.view = View::Search;
            app.query = s.search_query.clone();
            app.search_throttle.submit(now_ms, &s.search_query);
            app.open_album_qid(MISSING_ALBUM_ID, None);
        }
        Scene::RowMenu => {
            app.view = View::Library;
            if let Some(id) = cat_track(app, world, &s.menu_track) {
                let title = app.cat.tracks[id].title.clone();
                app.open_menu(
                    MenuTarget::Track { id },
                    title,
                    egui::pos2(s.menu_at[0], s.menu_at[1]),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> World {
        World::parse(include_str!("../tests/fixtures/desktop-sample/world.json"))
            .expect("the checked-in sample world parses")
    }

    fn reply(w: &World, path: &str, params: &[(&str, &str)]) -> Value {
        let params: Vec<(String, String)> =
            params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        w.reply(path, &params).expect("a sample reply")
    }

    #[test]
    fn every_scene_name_parses_and_names_one_scene() {
        let mut seen = Vec::new();
        for name in SCENE_NAMES {
            let s = Scene::parse(name).unwrap_or_else(|| panic!("{name} does not parse"));
            assert!(!seen.contains(&s), "{name} names a scene twice");
            seen.push(s);
        }
        assert_eq!(Scene::parse("nope"), None);
    }

    /// The scenes a quoted shell list in `scripts/desktop-shots.sh` names, e.g.
    /// `WIDE="discover search …"`.
    fn shot_list(script: &str, var: &str) -> Vec<String> {
        let prefix = format!("{var}=\"");
        let line = script
            .lines()
            .find(|l| l.starts_with(&prefix))
            .unwrap_or_else(|| panic!("scripts/desktop-shots.sh has no {var}=\"…\" line"));
        let rest = &line[prefix.len()..];
        let end = rest.find('"').unwrap_or_else(|| panic!("{var}=\"…\" is not closed on its line"));
        rest[..end].split_whitespace().map(str::to_string).collect()
    }

    /// `scripts/desktop-shots.sh` keeps its own list of shots. Every scene the
    /// fixture can open is drawn at the window's default size, so a new scene
    /// cannot be added here and silently left out of the screenshot baseline;
    /// and the script names no scene the fixture does not know.
    #[test]
    fn the_desktop_shots_script_draws_every_scene() {
        let script = include_str!("../scripts/desktop-shots.sh");
        let wide = shot_list(script, "WIDE");
        let narrow = shot_list(script, "NARROW");
        let missing: Vec<&str> = SCENE_NAMES
            .iter()
            .copied()
            .filter(|s| !wide.iter().any(|w| w == s))
            .collect();
        assert!(
            missing.is_empty(),
            "scripts/desktop-shots.sh does not draw these scenes at 1440x900 (add them to WIDE): {missing:?}"
        );
        for s in wide.iter().chain(narrow.iter()) {
            assert!(Scene::parse(s).is_some(), "scripts/desktop-shots.sh names an unknown scene: {s}");
        }
        let mut unique = wide.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), wide.len(), "WIDE names a scene twice: {wide:?}");
    }

    #[test]
    fn track_refs_and_ids_round_trip() {
        let w = sample();
        let t = w.track("sa01#3").expect("sa01#3");
        assert_eq!(t.title, "Copper Wire Lullaby");
        assert_eq!(t.id, TRACK_ID_BASE + 100 + 3);
        let back = w.track_by_id(&t.id.to_string()).expect("by id");
        assert_eq!(back.title, t.title);
        assert!(w.track("sa01#0").is_none());
        assert!(w.track("sa01#99").is_none());
        assert!(w.track("nope#1").is_none());
    }

    #[test]
    fn a_broken_reference_is_refused_at_start() {
        let text = include_str!("../tests/fixtures/desktop-sample/world.json")
            .replace("\"sa01#3\", \"sa01#6\"", "\"sa01#3\", \"sa99#6\"");
        let err = World::parse(&text).expect_err("a missing track is an error");
        assert!(err.contains("sa99#6"), "{err}");
    }

    /// The library read runs the app's own parsers over the sample replies and
    /// gets the saved music, the followed artists and the playlists back.
    #[test]
    fn the_sample_account_reads_through_the_real_library_code() {
        let w = sample();
        let api = crate::qobuz::Api::with_upstream(
            "000000000",
            Some("sample"),
            Box::new(FixtureUpstream {
                world: Box::leak(Box::new(w.clone())),
            }),
        );
        let lib = crate::qobuz::QobuzLibrary::load(&api);
        assert!(lib.notes.is_empty(), "notes: {:?}", lib.notes);
        assert_eq!(lib.tracks.len(), w.saved_tracks.len());
        assert_eq!(lib.albums.len(), w.albums.iter().filter(|a| a.saved).count());
        assert_eq!(lib.artists.len(), w.followed_artists.len());
        assert_eq!(lib.playlists.len(), w.playlists.len());
        assert_eq!(lib.playlist_tracks.len(), w.playlists.len());
        let t = &lib.tracks[0];
        assert!(!t.artist.is_empty() && !t.album.is_empty() && !t.genre.is_empty());
        assert!(t.cover.as_deref().unwrap_or("").contains(COVER_HOST));
        assert!(t.year >= 1900);
    }

    /// The upstream pull finds records outside the library, and keeps out the
    /// ones marked `upstream: false` (the remote pages need them unheld).
    #[test]
    fn the_upstream_pull_offers_records_the_library_does_not_hold() {
        let w = sample();
        let leaked: &'static World = Box::leak(Box::new(w.clone()));
        let api = crate::qobuz::Api::with_upstream(
            "000000000",
            Some("sample"),
            Box::new(FixtureUpstream { world: leaked }),
        );
        let (tracks, notes) = crate::qobuz::upstream_tracks(
            &api,
            &["sa01".to_string(), "sa03".to_string()],
            &["910001".to_string(), "910005".to_string()],
        );
        assert!(!tracks.is_empty(), "notes: {notes:?}");
        for t in &tracks {
            let a = w.album(&t.album_id).expect("an album of the world");
            assert!(a.upstream, "{} came back though it is kept out", a.id);
        }
        assert!(tracks.iter().any(|t| !w.album(&t.album_id).unwrap().saved));
    }

    #[test]
    fn the_search_reply_has_every_group_the_screen_reads() {
        let w = sample();
        let v = reply(&w, "catalog/search", &[("query", "Lantern")]);
        let r = crate::qobuz::SearchResults::from_json("Lantern", &v);
        assert!(!r.albums.is_empty() && !r.tracks.is_empty());
        assert!(!r.stories.is_empty() && !r.most_popular.is_empty());
        assert!(r.albums.iter().any(|a| a.title == "Copper Lantern EP"));
        let none = reply(&w, "catalog/search", &[("query", "zzzz")]);
        assert!(crate::qobuz::SearchResults::from_json("zzzz", &none).tracks.is_empty());
    }

    #[test]
    fn album_and_artist_pages_answer_like_the_live_api() {
        let w = sample();
        let album = reply(&w, "album/get", &[("album_id", "sa15")]);
        let tracks = crate::qobuz::album_tracks_from_reply(&album);
        assert_eq!(tracks.len(), 4);
        assert!(tracks.iter().all(|t| t.album_id == "sa15" && t.genre == "Electronic"));
        let artist = reply(&w, "artist/get", &[("artist_id", "910012"), ("extra", "albums")]);
        assert_eq!(crate::qobuz::as_string(&artist, "name").as_deref(), Some("Halcyon Bureau"));
        assert_eq!(crate::qobuz::albums_in(&artist, "albums").len(), 1);
    }

    #[test]
    fn anything_else_is_an_error_not_a_network_call() {
        let w = sample();
        let err = w.reply("track/getFileUrl", &[]).expect_err("no audio");
        assert!(err.contains("sample library"), "{err}");
    }

    #[test]
    fn a_url_splits_into_its_endpoint_and_decoded_params() {
        let (path, params) = split_url(
            "https://www.qobuz.com/api.json/0.2/catalog/search?app_id=1&query=night%20bus&limit=20",
        );
        assert_eq!(path, "catalog/search");
        assert!(params.contains(&("query".to_string(), "night bus".to_string())));
        let (path, params) = split_url("https://x/api.json/0.2/user/get?app_id=1");
        assert_eq!(path, "user/get");
        assert_eq!(params.len(), 1);
        assert_eq!(url_decode("a+b%2Fc%"), "a b/c%");
    }

    #[test]
    fn the_play_log_is_written_in_the_apps_own_lines_and_reads_back() {
        let w = sample();
        let rows = crate::plays::parse_rows(&w.plays_jsonl());
        assert_eq!(rows.len(), w.plays.len());
        let newest = &rows[0];
        assert_eq!(newest.at, w.now - 2 * 3600);
        assert!(newest.completed);
        assert!(rows.iter().any(|r| r.skipped));
    }

    #[test]
    fn a_sample_cover_is_a_png_of_its_own_and_only_for_sample_urls() {
        let a = cover_png(&cover_url("cover", "sa01")).expect("a cover");
        let b = cover_png(&cover_url("cover", "sa02")).expect("a cover");
        assert_eq!(&a[1..4], b"PNG");
        assert_ne!(a, b);
        assert_eq!(a, cover_png(&cover_url("cover", "sa01")).unwrap());
        assert!(cover_png("https://static.qobuz.com/images/covers/x.jpg").is_none());
    }

    #[test]
    fn the_working_folder_holds_the_sign_in_the_log_and_the_version_record() {
        let w = sample();
        let root = std::env::temp_dir().join(format!("resonance-fixture-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        write_state(&w, &root, Scene::View(View::Discover)).expect("written");
        let session: Value = serde_json::from_str(
            &std::fs::read_to_string(root.join("config/qobuz.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(session["user_id"], "sample-listener");
        assert!(root.join("data/plays-sample-listener.jsonl").is_file());
        let log: crate::version::CopyLog = serde_json::from_str(
            &std::fs::read_to_string(root.join("data/versions.json")).unwrap(),
        )
        .expect("the version record reads back");
        assert_eq!(log.opens, 42);
        let _ = std::fs::remove_dir_all(&root);
        write_state(&w, &root, Scene::SignedOut).expect("written");
        assert!(!root.join("config/qobuz.json").exists(), "signed out keeps no sign-in");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pinned_input_runs_on_frames_and_ignores_the_pointer() {
        let mut raw = egui::RawInput {
            time: Some(123.0),
            ..Default::default()
        };
        raw.events.push(egui::Event::PointerMoved(egui::pos2(1.0, 2.0)));
        raw.events.push(egui::Event::WindowFocused(true));
        pin_input(30, &mut raw);
        assert_eq!(raw.time, Some(0.5));
        assert_eq!(raw.events, vec![egui::Event::WindowFocused(true)]);
    }
}
