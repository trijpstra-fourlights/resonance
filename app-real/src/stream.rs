//! A track's bytes as they arrive, instead of after they have all arrived.
//!
//! The rebuild used to ask Qobuz for a signed URL, download the *whole* file
//! into memory and only then hand it to the decoder — so the person waited for
//! the signing call **and** the whole track before hearing anything. The
//! original Android app does not work that way: it streams through
//! `androidx.media3` (ExoPlayer) with a `CacheDataSource` on top of a
//! `SimpleCache`, and a media3 player starts playing as soon as its load
//! control has enough buffered — the rest of the file keeps arriving while the
//! first seconds play. This module is the desktop half of that: a growing
//! buffer a decoder can read from, which blocks a read that has caught up with
//! the download instead of reporting the end of the track.
//!
//! Shapes matter here, and each one is a rule from the format, not a taste:
//!
//! * A read that has caught up with what has arrived **waits** (up to
//!   [`WAIT_LIMIT`]) for more, and reports the end of the track only when the
//!   download really has ended. Reporting the end early would make a decoder
//!   stop a track in the middle.
//! * A seek forward past what has arrived also waits; a seek is what a decoder
//!   does for its own bookkeeping (symphonia asks a FLAC source for its length,
//!   for one), so a seek that refused would take the whole track down with it.
//! * The source's length comes from the HTTP reply's own `Content-Length` when
//!   the CDN sends one ([`Feeder::promise_total`]), because that is known
//!   before the download finishes and a length of "only what has arrived" is a
//!   wrong answer that decoders act on.
//! * A download that fails mid-way is reported as the reason, once, instead of
//!   a silent half-track.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How much of a track has to have arrived before the decoder is handed it.
/// Small enough that the wait is a fraction of the original's own first-play
/// time, large enough that a FLAC frame header, a few frames and an ID3 or
/// STREAMINFO block are in memory before any of it is decoded.
pub const FIRST_BYTES: usize = 256 * 1024;

/// How long one read or seek waits for bytes that have not arrived yet. A
/// stalled download must not hold a sound card's thread forever; when the wait
/// runs out the read fails with the reason, which is what the person sees.
pub const WAIT_LIMIT: Duration = Duration::from_secs(10);

/// What the downloader and the decoder share: the bytes so far, the length the
/// CDN promised, and how the download ended.
#[derive(Default)]
struct Buffer {
    data: Vec<u8>,
    total: Option<u64>,
    done: bool,
    failed: Option<String>,
}

struct Shared {
    buf: Mutex<Buffer>,
    /// Raised every time bytes, the promised length or the end changes.
    cv: Condvar,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Buffer> {
        self.buf.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The downloading half: one of these belongs to the thread that reads the
/// signed URL's body, and appends what it gets.
#[derive(Clone)]
pub struct Feeder {
    shared: Arc<Shared>,
}

/// The reading half: what the decoder is given. Cloning makes another reader at
/// the start of the track (a fresh cursor, the same bytes).
pub struct Stream {
    shared: Arc<Shared>,
    pos: u64,
}

impl Clone for Stream {
    fn clone(&self) -> Stream {
        Stream {
            shared: self.shared.clone(),
            pos: 0,
        }
    }
}

impl Stream {
    /// A pair: the reader to decode from and the feeder to write into it.
    pub fn live() -> (Stream, Feeder) {
        let shared = Arc::new(Shared {
            buf: Mutex::new(Buffer::default()),
            cv: Condvar::new(),
        });
        (
            Stream {
                shared: shared.clone(),
                pos: 0,
            },
            Feeder { shared },
        )
    }

    /// A track that is already whole — a cache hit, or a test's stand-in.
    pub fn from_bytes(bytes: Vec<u8>) -> Stream {
        let (stream, feeder) = Stream::live();
        feeder.push(&bytes);
        feeder.finish();
        stream
    }

    /// How many bytes have arrived.
    pub fn arrived(&self) -> usize {
        self.shared.lock().data.len()
    }

    /// The length the download will have, when it is known: the CDN's
    /// `Content-Length` while it is still arriving, otherwise what has arrived
    /// once the download has ended.
    pub fn length(&self) -> Option<u64> {
        let g = self.shared.lock();
        g.total.or(if g.done {
            Some(g.data.len() as u64)
        } else {
            None
        })
    }

    /// Wait until at least `need` bytes have arrived, the download has ended or
    /// `limit` has passed. `Ok(n)` is how many bytes are there; `Err` is why not
    /// — the download's own failure, or that it did not get far enough in time.
    pub fn wait_ready(&self, need: usize, limit: Duration) -> Result<usize, String> {
        let deadline = Instant::now() + limit;
        let mut g = self.shared.lock();
        loop {
            let arrived = g.data.len();
            // Enough to start on: what a failed download got through before it
            // broke is still playable, and the failure surfaces at its end.
            if arrived >= need || (g.done && g.failed.is_none()) {
                return Ok(arrived);
            }
            // Not enough, and not coming: say why, rather than hand a decoder a
            // fragment and let it fail with something less true.
            if let Some(why) = &g.failed {
                return Err(why.clone());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(format!(
                    "the track did not arrive fast enough — {} of {} bytes after {}s",
                    arrived,
                    need,
                    limit.as_secs()
                ));
            }
            let (next, _) = self
                .shared
                .cv
                .wait_timeout(g, left)
                .unwrap_or_else(|e| e.into_inner());
            g = next;
        }
    }

    /// Wait until the byte at `pos` has arrived, or the download has ended.
    /// Returns `Ok(true)` when that byte is there, `Ok(false)` when the track is
    /// simply shorter, and `Err` when the download failed or stalled.
    fn await_byte(&self, pos: u64, limit: Duration) -> io::Result<bool> {
        let deadline = Instant::now() + limit;
        let mut g = self.shared.lock();
        loop {
            if pos < g.data.len() as u64 {
                return Ok(true);
            }
            // Past the end: a download that failed says why (before the plain
            // end of the track is reported, since a failed one is not a track
            // that ended), and a download that ended normally is the real end.
            if let Some(why) = &g.failed {
                return Err(io::Error::other(why.clone()));
            }
            if g.done {
                return Ok(false);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("the stream stalled at {} bytes", g.data.len()),
                ));
            }
            let (next, _) = self
                .shared
                .cv
                .wait_timeout(g, left)
                .unwrap_or_else(|e| e.into_inner());
            g = next;
        }
    }
}

impl Read for Stream {
    /// Read what has arrived; **wait** rather than report the end of the track
    /// when the read has merely caught up with the download.
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if !self.await_byte(self.pos, WAIT_LIMIT)? {
            return Ok(0); // the download ended before this byte: the real end
        }
        let g = self.shared.lock();
        let available = g.data.len() as u64;
        let n = std::cmp::min(out.len() as u64, available - self.pos) as usize;
        out[..n].copy_from_slice(&g.data[self.pos as usize..self.pos as usize + n]);
        drop(g);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Stream {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        match from {
            SeekFrom::Start(p) => {
                // A decoder's own bookkeeping seeks (a length probe, a jump back
                // to re-read a header) must not fail just because the bytes are
                // still on their way, so a forward seek waits for them.
                self.await_byte(p, WAIT_LIMIT)?;
                self.pos = p;
                Ok(p)
            }
            SeekFrom::Current(delta) => {
                let target = (self.pos as i64 + delta).max(0) as u64;
                self.seek(SeekFrom::Start(target))
            }
            SeekFrom::End(delta) => {
                // "How long is this track?" — answered from the CDN's own
                // promise when it made one, so a decoder asking for the length
                // is not made to wait for the whole file.
                let len = match self.length() {
                    Some(l) => l,
                    None => match self.wait_ready(usize::MAX / 2, WAIT_LIMIT) {
                        Ok(n) => n as u64,
                        Err(why) => return Err(io::Error::other(why)),
                    },
                };
                let target = (len as i64 + delta).max(0) as u64;
                self.pos = target;
                Ok(target)
            }
        }
    }
}

impl Feeder {
    /// More of the track has arrived.
    pub fn push(&self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        let mut g = self.shared.lock();
        g.data.extend_from_slice(chunk);
        drop(g);
        self.shared.cv.notify_all();
    }

    /// The length the CDN said this track would be (`Content-Length`). Known
    /// before the first byte of audio is decoded, so it is the answer a decoder
    /// gets when it asks how long the track is.
    pub fn promise_total(&self, total: Option<u64>) {
        let mut g = self.shared.lock();
        g.total = total;
        drop(g);
        self.shared.cv.notify_all();
    }

    /// The download ended on its own: whatever is there is the whole track.
    pub fn finish(&self) {
        let mut g = self.shared.lock();
        g.done = true;
        if g.total.is_none() {
            g.total = Some(g.data.len() as u64);
        }
        drop(g);
        self.shared.cv.notify_all();
    }

    /// The download failed. A reader that has already read what arrived keeps
    /// what it has; the next read past the end gets this reason.
    pub fn fail(&self, why: &str) {
        let mut g = self.shared.lock();
        g.failed = Some(why.to_string());
        g.done = true;
        drop(g);
        self.shared.cv.notify_all();
    }

    /// Give up without keeping anything: the person has picked another track
    /// while this one was still arriving.
    pub fn abandon(&self) {
        let mut g = self.shared.lock();
        g.failed = Some("superseded by another track".to_string());
        g.done = true;
        drop(g);
        self.shared.cv.notify_all();
    }

    /// Everything that arrived — what the song cache is written from once the
    /// download has ended.
    pub fn snapshot(&self) -> Vec<u8> {
        self.shared.lock().data.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole point of the module: a decoder starts reading *while* the
    /// track is still arriving. The feeder here takes longer to finish than the
    /// reader takes to start, and the first read returns before the download
    /// has ended.
    #[test]
    fn a_track_is_playable_from_its_first_bytes() {
        let (mut stream, feeder) = Stream::live();
        feeder.promise_total(Some(4 * FIRST_BYTES as u64));

        let writer = {
            let feeder = feeder.clone();
            std::thread::spawn(move || {
                for i in 0..4 {
                    feeder.push(&vec![i as u8; FIRST_BYTES]);
                    std::thread::sleep(Duration::from_millis(60));
                }
                feeder.finish();
            })
        };

        let started = Instant::now();
        stream
            .wait_ready(FIRST_BYTES, Duration::from_secs(5))
            .expect("the first bytes arrive");
        let first_read_took = started.elapsed();

        let mut out = vec![0u8; FIRST_BYTES];
        stream.read_exact(&mut out).expect("the first chunk reads");
        assert_eq!(out[0], 0);
        assert!(
            first_read_took < Duration::from_millis(200),
            "reading started before the download ended ({first_read_took:?})"
        );
        assert!(
            !stream.shared.lock().done,
            "the download is still running while the first bytes are decoded"
        );

        // And the rest of the track is there when the decoder asks for it.
        let mut rest = Vec::new();
        stream.read_to_end(&mut rest).expect("the rest reads");
        assert_eq!(rest.len(), 3 * FIRST_BYTES);
        assert_eq!(stream.arrived(), 4 * FIRST_BYTES);
        writer.join().expect("the feeder thread ends");
    }

    /// A read that has caught up with the download waits for the next bytes
    /// instead of reporting the end of the track. Reporting the end early is
    /// what stops a track in the middle.
    #[test]
    fn a_read_that_has_caught_up_waits_for_more() {
        let (mut stream, feeder) = Stream::live();
        feeder.push(b"1234");
        let mut out = [0u8; 8];
        assert_eq!(stream.read(&mut out).expect("the first bytes read"), 4);

        let writer = {
            let feeder = feeder.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(80));
                feeder.push(b"5678");
                feeder.finish();
            })
        };
        let started = Instant::now();
        let n = stream.read(&mut out[4..]).expect("the rest reads");
        assert_eq!(n, 4);
        assert_eq!(&out, b"12345678");
        assert!(started.elapsed() >= Duration::from_millis(50));
        writer.join().expect("the feeder thread ends");

        // Only now, with the download over, does a read say the track is done.
        assert_eq!(stream.read(&mut out).expect("the end reads"), 0);
    }

    /// The length a decoder is told comes from the CDN's own promise, so a
    /// length probe does not have to wait for the whole track.
    #[test]
    fn the_length_is_the_one_the_cdn_promised() {
        let (mut stream, feeder) = Stream::live();
        feeder.push(b"aaaa");
        feeder.promise_total(Some(1_000_000));
        assert_eq!(stream.length(), Some(1_000_000));
        assert_eq!(
            stream.seek(SeekFrom::End(0)).expect("a length probe answers"),
            1_000_000
        );
        // A seek back to the start is where a decoder re-reads a header.
        assert_eq!(stream.seek(SeekFrom::Start(0)).expect("rewind"), 0);
        let mut out = [0u8; 4];
        stream.read_exact(&mut out).expect("the first bytes read again");
        assert_eq!(&out, b"aaaa");
    }

    /// A forward seek waits for the bytes it lands on, and a seek to the very
    /// start never waits at all.
    #[test]
    fn a_forward_seek_waits_for_the_bytes_it_lands_on() {
        let (mut stream, feeder) = Stream::live();
        feeder.push(&vec![7u8; 1000]);
        let writer = {
            let feeder = feeder.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                let mut more = vec![0u8; 1000];
                more[0] = 9;
                feeder.push(&more);
                feeder.finish();
            })
        };
        assert_eq!(stream.seek(SeekFrom::Start(1000)).expect("seek"), 1000);
        let mut one = [0u8; 1];
        stream.read_exact(&mut one).expect("the byte there reads");
        assert_eq!(one[0], 9);
        writer.join().expect("the feeder thread ends");
    }

    /// A download that fails says why, and the bytes that did arrive stay
    /// readable.
    #[test]
    fn a_failed_download_reports_its_reason() {
        let (mut stream, feeder) = Stream::live();
        feeder.push(b"half");
        let writer = {
            let feeder = feeder.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                feeder.fail("HTTP 404 from the CDN");
            })
        };
        let mut out = [0u8; 8];
        assert_eq!(stream.read(&mut out).expect("what arrived reads"), 4);
        let err = stream.read(&mut out).expect_err("the failure is reported");
        assert!(err.to_string().contains("HTTP 404"), "{err}");
        // A wait for bytes that will never come says the same thing.
        let why = stream
            .wait_ready(FIRST_BYTES, Duration::from_secs(5))
            .expect_err("a failed download cannot be waited on");
        assert!(why.contains("HTTP 404"), "{why}");
        writer.join().expect("the feeder thread ends");
    }

    /// `abandon` is what a superseded track gets: nothing keeps reading it, and
    /// the cache is not written from a half track.
    #[test]
    fn an_abandoned_download_is_not_a_track() {
        let (mut stream, feeder) = Stream::live();
        feeder.push(b"part of a track");
        feeder.abandon();
        let mut out = [0u8; 32];
        assert_eq!(stream.read(&mut out).expect("what arrived reads"), 15);
        assert!(stream.read(&mut out).is_err());
        assert!(!feeder.snapshot().is_empty());
    }

    /// A cache hit is a whole track from the first byte: no waiting, no
    /// failure, and the length is its own.
    #[test]
    fn a_whole_track_reads_at_once() {
        let (mut stream, feeder) = Stream::live();
        let bytes: Vec<u8> = (0..FIRST_BYTES + 7).map(|i| (i % 251) as u8).collect();
        feeder.push(&bytes);
        feeder.finish();
        assert_eq!(stream.length(), Some((FIRST_BYTES + 7) as u64));

        let mut got = Vec::new();
        stream.read_to_end(&mut got).expect("the whole track reads");
        assert_eq!(got, bytes);
    }

    /// A download that stops making progress is not a hang: the read that is
    /// waiting on it gives up with a reason.
    #[test]
    fn a_stalled_download_does_not_hold_a_read_forever() {
        let (stream, feeder) = Stream::live();
        feeder.push(b"start");
        let err = stream
            .wait_ready(usize::MAX / 2, Duration::from_millis(60))
            .expect_err("a stalled download times out");
        assert!(err.contains("did not arrive fast enough"), "{err}");
    }

    /// The waiting reader is woken by the notification, not by a poll: a chunk
    /// that arrives mid-read is handed over immediately.
    #[test]
    fn a_waiting_reader_is_woken_by_the_next_chunk() {
        let (mut stream, feeder) = Stream::live();
        let writer = {
            let feeder = feeder.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(40));
                feeder.push(b"woken");
                feeder.finish();
            })
        };
        let started = Instant::now();
        let mut out = [0u8; 5];
        stream.read_exact(&mut out).expect("the chunk wakes the read");
        assert_eq!(&out, b"woken");
        assert!(started.elapsed() >= Duration::from_millis(30));
        writer.join().expect("the feeder thread ends");
    }
}
