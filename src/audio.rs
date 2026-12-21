//! Sound.
//!
//! The player bar used to be drawing only: `play_track` moved the progress line
//! and flipped `playing`, but nothing was ever handed to the sound card, so
//! pressing play produced silence. This module is the missing half. It owns an
//! operating-system audio output (rodio over cpal — the desktop equivalent of
//! the ExoPlayer the original Android app streams through) and plays the signed
//! `track/getFileUrl` stream the account hands back.
//!
//! Two threads, because neither the signing call nor the download may block the
//! frame loop:
//!
//! * a short-lived **streaming worker** per playback request that asks Qobuz for
//!   a signed URL, fetches the bytes and posts them to the audio thread;
//! * one **audio thread** for the whole run that owns the output stream and the
//!   sink, and decodes whatever arrives.
//!
//! Every request carries a generation number, so a slow track that finishes
//! downloading after the person has already picked another is dropped instead of
//! interrupting what they are now listening to.
//!
//! Getting an output device is not a one-shot thing, and it is not one request
//! either. A build that opens the device once at start-up and hands the whole
//! run back when that fails registers no stream at all: from then on every
//! playback request is fetched and then dropped on the floor, which is exactly
//! "no sound and no reason". So the audio thread lives for the whole run,
//! re-opens the output whenever playback is asked for and periodically while it
//! has none, keeps a track that was requested while there was no output (it
//! starts as soon as one appears), and says which of those it is doing on the
//! status line.
//!
//! Opening the output is also more than a single call. `rodio`'s own
//! `open_default_sink` asks the operating system for its default output and,
//! when that fails, walks the other devices — but it stops at the first device
//! that will not surrender its *default* configuration, which is the wrong test
//! on a machine where the default output is a server that is not up yet (a
//! headless run, a container, a sandbox with no sound socket) while a real card
//! is sitting right there. So `open_output` first makes rodio's attempt and
//! then makes a second pass of its own: every output the operating system
//! offers, every configuration each one supports, so an output that is merely
//! awkward rather than absent is still found. An output that discards the sound
//! is never used — a silent "success" would be a lie.
//!
//! One case is not a device problem at all. Started from a sandbox that mounts
//! neither the sound devices nor a sound server's socket, the app cannot reach
//! audio by any route, and walking the outputs again every few seconds only
//! finds the same ones that refuse and floods ALSA's error log. There the app
//! says so once, in one plain sentence, and defers the walk — while a play
//! request still tries at once, and `--audio-check` still prints the whole
//! device-by-device walk.

use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::cpal::traits::HostTrait;
use rodio::{cpal, DeviceSinkBuilder, DeviceTrait, MixerDeviceSink};

use crate::qobuz::{self, Session};
use crate::stream::{Stream, FIRST_BYTES, WAIT_LIMIT};

/// The formats the app asks Qobuz to sign, in order of preference: hi-res
/// (24/96, `format_id` 7) first — Qobuz answers a plan that cannot serve it with
/// CD quality instead and says so in the reply's `restrictions` — then
/// CD-quality FLAC (16/44.1, `format_id` 6, the original's own streaming
/// default), then MP3 320 (`format_id` 5) so a track still plays when the
/// account's plan has no lossless at all. The order itself is
/// `qobuz::stream_format_ladder`, so the phone makes the same walk.
const STREAM_FORMATS: [u32; 3] = [7, 6, 5];

/// How much of a download is read into the buffer in one go. Small enough that
/// the first chunk lands quickly — that chunk is what starts the sound — and
/// large enough that a hi-res FLAC's few Mbit/s is comfortably kept up with.
/// The original's own streaming path reads through media3's `CacheDataSource`
/// in much the same way.
const STREAM_CHUNK: usize = 64 * 1024;

/// How long the audio thread waits between tries when it has no output device.
/// A device that was busy, missing or taken away can come back; the app must not
/// go permanently deaf because of one failed open.
const OUTPUT_RETRY: Duration = Duration::from_secs(4);

/// The same, inside a sandbox that has neither the sound devices nor a server
/// socket: nothing can appear there while the app runs, so re-walking the
/// outputs every few seconds finds the same ones that refuse and does nothing
/// but flood ALSA's error log. Long enough that a long session stays quiet,
/// short enough that a sandbox which gains sound is still noticed without a
/// restart.
const SANDBOX_OUTPUT_RETRY: Duration = Duration::from_secs(600);

// ── The original's own audio rules ──────────────────────────────────────────
// Read out of the *second* Qobuz-authored native module, `libusbaudio.so`
// (arm64 sha256 1bf041f0…) — the USB-Audio-Class driver the original streams to
// a USB DAC through. Every rule below names the export it came from, so each
// one can be checked again against the module:
//
//   gain          Java_…_UsbAudioJni_nativeSetGain          entry 0x60f4
//                 caps the gain at 1.0, floors it at 0.0 and stores it at
//                 object +0x1bc. Read as instructions, the floor is `movi d1,
//                 #0` @ 0x60f8 followed by `fmaxnm s1, s0, s1` @ 0x6108, and
//                 the cap is `fcmp s0, s2` / `fcsel s0, s2, s1, gt` @ 0x6104
//                 / 0x610c (`checks/deep20/n_disasm_gain.txt`). The Deep
//                 pseudo-C drops the floor, because a NaN gain compares
//                 unordered against 0.0 and Ghidra's lift folds it away; the
//                 instruction listing is what settles it.
//   gain default  Java_…_UsbAudioJni_nativeInit             entry 0x49cc
//                 allocates the pipeline with its gain already 0x3f800000 = 1.0
//   period        Java_…_UsbAudioJni_nativeIsochronousBaseUs entry 0x49a0
//                 answers 125 µs (0x7d) when the USB speed query >= 3
//                 (full/high/super speed), else 1000 µs
//
// The rebuild plays to the default sound card through rodio, not over USB, so
// only the gain rules apply here — but they apply exactly: the slider's floor
// is 0.0, its ceiling is 1.0, and a fresh app starts at the original's own
// default, full gain.
pub const GAIN_MIN: f32 = 0.0;
pub const GAIN_MAX: f32 = 1.0;
/// The gain a pipeline is allocated with (`nativeInit` @ 0x49cc, `0x3f800000`).
pub const GAIN_DEFAULT: f32 = 1.0;

/// The original's gain rule, instruction for instruction: `fmaxnm` against a
/// zeroed register, then `fcsel` against 1.0 (`nativeSetGain`,
/// `libusbaudio.so` @ 0x60f4, bytes 0x60f8–0x6114). That is [`GAIN_MIN`] as a
/// floor and [`GAIN_MAX`] as a ceiling — and, because `fmaxnm` is the
/// *number* max, a NaN gain lands on the floor instead of passing through as
/// `f32::clamp` would leave it.
pub fn gain_rule(v: f32) -> f32 {
    // `f32::max`/`f32::min` are the IEEE-754 maxNum/minNum operations — the
    // same ones the module's `fmaxnm`/`fcsel` pair computes — so this is the
    // original's rule and not a lookalike.
    v.max(GAIN_MIN).min(GAIN_MAX)
}

/// The original's USB isochronous base period, in microseconds: `[125, 1000]`
/// (`nativeIsochronousBaseUs`, `libusbaudio.so` @ 0x49a0).
pub const USB_BASE_PERIOD_US: [u32; 2] = [125, 1000];

/// Which of [`USB_BASE_PERIOD_US`] the original picks for a speed reading —
/// the whole of that one-line function, where `speed` is what
/// `ioctl(fd, 0x551f)` (the USB speed query) returns.
pub fn usb_base_period_us(speed: i32) -> u32 {
    if speed >= 3 {
        USB_BASE_PERIOD_US[0]
    } else {
        USB_BASE_PERIOD_US[1]
    }
}

/// The original's pipeline geometry, all of it read out of `nativeInit`
/// (`libusbaudio.so` @ `0x49cc`) this session. The function computes these in
/// order and prints them in its own banner —
/// `nativeInit: … intervalUs=%d framesPerUrb=%d packetSize=%d sampleRate=%d
/// bytesPerFrame=%d bytesPerSample=%d nominalQ14=0x%06x … ringCapacity=%zu`
/// (`nativeStringsFind` over the module put that string at `.rodata` `0x2899`).
/// They are the module's own arithmetic, so the rebuild carries each one as the
/// module states it rather than re-deriving a lookalike.
///
/// This desktop copy plays through the host's audio output, not over USB, so
/// none of these is a knob it sets — the same role [`PIPELINE_URBS`] and
/// [`USB_BASE_PERIOD_US`] already play. They are here because the module's
/// geometry is a rule the rebuild can state and test, and because the phone copy
/// drives exactly this pipeline through `UsbAudioJni`.
///
/// `intervalUs = base << (bInterval − 1)`, with `bInterval` clamped to
/// `[1, 16]` (`__s[6] = uVar2`; the shift at `0x49cc`).
pub fn usb_interval_us(base_period_us: u32, b_interval: u32) -> u32 {
    let b = b_interval.clamp(USB_BINTERVAL_MIN, USB_BINTERVAL_MAX);
    base_period_us << (b - 1)
}

/// The interval's own frame count: `sampleRate × intervalUs / 1_000_000`
/// (`uVar13 = sampleRate * intervalUs * 0x4000`, then `0x3d0900000` is
/// `0x4000 × 1_000_000`, so the quotient is exactly frames-per-interval).
pub fn usb_frames_per_interval(sample_rate: u32, interval_us: u32) -> u32 {
    ((sample_rate as u64 * interval_us as u64) / 1_000_000) as u32
}

/// The bytes one isochronous interval carries (`packetSize`, `__s[2]`):
/// frames-per-interval × `bytesPerFrame`.
pub fn usb_packet_size(sample_rate: u32, interval_us: u32, bytes_per_frame: u32) -> u32 {
    usb_frames_per_interval(sample_rate, interval_us).saturating_mul(bytes_per_frame)
}

/// Frames per URB (`__s[7]`), the module's own rule: take `8000 / intervalUs`
/// (the `0x1f40` = 8000 µs budget), never below 1, add 2, then round down to a
/// multiple of 3 — `uVar1 = uVar1 + 2; uVar1 = uVar1 − (uVar1 + ((uVar1 & 0xff)
/// / 3) × −3 & 0xff);`. At the 125 µs base period that is **66**; at 1000 µs it
/// is **9**.
pub fn usb_frames_per_urb(interval_us: u32) -> u32 {
    let q = if interval_us == 0 { 0 } else { 8000 / interval_us };
    let q = q.max(1);
    let x = q + 2;
    x - (x % 3)
}

/// The nominal rate the module keeps, as a Q14 fixed-point sample:
/// `nominalQ14 = frames-per-interval << 14` (`__s[0x6c] = uVar13 / 1000000`;
/// `0x4000 = 1 << 14` is one whole frame). At 48 kHz over a 125 µs interval
/// that is 6 frames, so `0x18000`.
pub fn usb_nominal_q14(sample_rate: u32, interval_us: u32) -> u32 {
    usb_frames_per_interval(sample_rate, interval_us) << 14
}

/// The ring the module allocates (`ringCapacity`, `uVar12`):
/// `max(0x10000, sampleRate × bytesPerFrame)` — `uVar12 = sampleRate *
/// bytesPerFrame; if (uVar12 < 0x10001) { uVar12 = 0x10000; }`. So the ring is
/// never smaller than 65 536 bytes and otherwise a whole second of audio.
pub fn usb_ring_capacity(sample_rate: u32, bytes_per_frame: u32) -> u64 {
    (sample_rate as u64 * bytes_per_frame as u64).max(USB_RING_MIN_BYTES)
}

/// The smallest ring the module will allocate (`0x10000`).
pub const USB_RING_MIN_BYTES: u64 = 0x1_0000;

/// The `bInterval` the module clamps to (`uVar1 < 2 → 1`, `0xf < uVar1 → 0x10`).
pub const USB_BINTERVAL_MIN: u32 = 1;
pub const USB_BINTERVAL_MAX: u32 = 16;

// ── The pipeline's own numbers, read out of the same module ─────────────────
// A second pass over `libusbaudio.so` this revision read the audio thread
// itself (`FUN_00105150` @ `0x5150`, 2 968 bytes) rather than only its exports,
// and the three rules below are what it states. Each names the address it came
// from, so it can be checked again against the module (`checks/deep22/`).

/// The original's own pipeline depth: its USB audio thread keeps **four**
/// isochronous URBs in flight at once. The thread logs `"Primed %d/%d data
/// URBs"` with 4 (`libusbaudio.so`, `FUN_00105150` @ `0x5150`) and hands
/// `probeStalledUrbs(fd, urbs, 4)` the same four, on the first prime and on
/// every recovery ("re-primed %d/%d data URBs"). A desktop output opened
/// through rodio has no URB ring to fill, so this is the module's number
/// recorded for comparison rather than a knob the rebuild sets — the app's own
/// queue depth is the decoder's.
pub const PIPELINE_URBS: usize = 4;

/// The original's stall window, in milliseconds: when a URB completion has not
/// arrived for this long, the audio thread re-primes the pipeline. It starts at
/// **120 ms** (`0x78`) and lengthens to **500 ms** once **300** URBs have been
/// reaped in the run — `libusbaudio.so`, `FUN_00105150` @ `0x5150`:
/// `lVar18 = 0x78; if (299 < iVar7) { lVar18 = 500; } if (lVar18 < elapsed_ms) { … re-prime … }`.
pub const STALL_WINDOW_MS: [u32; 2] = [120, 500];

/// The number of reaped URBs after which the original's stall window lengthens
/// (300 — `299 < iVar7` in `FUN_00105150` @ `0x5150`).
pub const STALL_WINDOW_LONG_AFTER: u32 = 300;

/// The original's stall window for a run that has reaped `reaped` completions.
pub fn stall_window_ms(reaped: u32) -> u32 {
    if reaped >= STALL_WINDOW_LONG_AFTER {
        STALL_WINDOW_MS[1]
    } else {
        STALL_WINDOW_MS[0]
    }
}

/// [`stall_window_ms`] as a [`Duration`] — the interval the audio thread uses
/// both as its wake-up tick and as the time a playing track may make no
/// progress before the app calls the output stalled.
pub fn stall_window(reaped: u32) -> Duration {
    Duration::from_millis(stall_window_ms(reaped) as u64)
}

/// The original runs its audio thread above the default priority: the very
/// first thing `FUN_00105150` @ `0x5150` does is
/// `setpriority(PRIO_PROCESS, 0, -0x10)` — nice **−16** — and if the kernel
/// refuses it the thread logs `"setpriority(-16) failed: %s (continuing at
/// default priority)"` and carries on. The desktop asks for the same thing for
/// its own audio thread, best-effort: an unprivileged process may normally only
/// *lower* its niceness, so a refusal is expected and is ignored.
pub const AUDIO_THREAD_NICE: i32 = -16;

/// Ask the operating system to raise this thread's priority the way the
/// original's audio thread does. Failure is not an error: the module continues
/// at the default priority and so does this.
#[cfg(unix)]
fn raise_audio_thread_priority() {
    // Priorities below zero need CAP_SYS_NICE; when they are refused this is a
    // no-op, exactly as the module's own call is.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, AUDIO_THREAD_NICE);
    }
}

/// Windows has no `setpriority`; the audio thread runs at the default priority,
/// which is where the original's own call leaves it when the kernel refuses.
#[cfg(not(unix))]
fn raise_audio_thread_priority() {}

/// The line for a track that had started and then stopped making progress for
/// two of the original's stall windows. The original re-primes its pipeline in
/// the same case; a desktop output cannot be re-primed, so the honest thing is
/// to say so on the status line instead of leaving silence with no reason.
fn stalled_line() -> String {
    "no sound — the audio output stopped making progress; press play to try \
     that track again"
        .to_string()
}


/// One instruction for the audio thread.
enum Cmd {
    /// Decode and play these bytes; `label` is the quality line to report.
    Play {
        gen: u64,
        /// The track's bytes as they arrive, not after they have all arrived.
        stream: Stream,
        label: String,
        /// When the person asked for this track: what "how long until the
        /// first sound" is measured from.
        asked_at: Instant,
    },
    Pause,
    Resume,
    Stop,
    Volume(f32),
    Seek(f32),
    /// Another output was chosen in Settings: let go of the one in use, so the
    /// next track (or the restarted current one) opens the new choice.
    Reopen,
}

/// The bits of state the UI thread and the audio thread share.
struct Shared {
    /// Bumped on every new playback request. A worker whose generation is stale
    /// must not start, so a slow download cannot cut in on a newer track.
    gen: AtomicU64,
    /// True from the moment a track is asked for until its first byte is on the
    /// sound card (or until the ask has failed). The window is the track being
    /// *fetched* — the state the player bar draws as a spinner instead of a play
    /// icon, and the one the original names `isBuffering`
    /// (`tracking_player_issue_player_status_buffering`, res/values strings).
    fetching: AtomicBool,
    /// What the person last asked for. A track that finishes downloading after
    /// they hit pause starts paused instead of blaring.
    wanted_playing: AtomicBool,
    /// The volume as f32 bits, so the slider is remembered before the first
    /// sink exists.
    volume: AtomicU32,
    /// How long the last track took from the ask to its first sound, in
    /// milliseconds. The original's own wait is the person's report ("initial
    /// play on phone does indeed take 5 seconds or so"); this is the number the
    /// rebuild answers it with, and it is measured, not assumed.
    first_sound_ms: AtomicU32,
    /// Where the next track to start should pick up, in milliseconds, or 0 to
    /// start at the top. Set when the output is changed under a playing track,
    /// so the track carries on where it was on the new output.
    resume_at_ms: AtomicU32,
    /// The last thing the audio side has to say: a quality line when it starts,
    /// or why there is no sound.
    msg: Mutex<String>,
}

impl Shared {
    fn set_msg(&self, m: String) {
        if let Ok(mut g) = self.msg.lock() {
            *g = m;
        }
    }

    fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }
}

/// How the audio thread gets an output device. A plain function, so the thread
/// can be exercised on a machine — or in a test — that has no sound card at all.
type OpenOutput = fn() -> Result<MixerDeviceSink, String>;

/// How many configurations of one device the second pass will try before moving
/// on. A device advertises many (one machine here lists 832 for `null` alone);
/// if the first few of its preferred configurations will not open, the ones
/// behind them will not either, and trying them all would keep the audio thread
/// busy for a long time on a machine whose output really is gone.
const CONFIGS_PER_DEVICE: usize = 8;

/// The friendly name of an output, with its driver when the OS names one.
fn device_label(device: &rodio::Device) -> String {
    match device.description() {
        Ok(d) => match d.driver() {
            Some(driver) if !driver.is_empty() => format!("{} [{}]", d.name(), driver),
            _ => d.name().to_string(),
        },
        Err(_) => "an unnamed audio output".to_string(),
    }
}

/// An output that accepts a stream and throws it away — ALSA's `null`, and the
/// rates/upmix plug-ins built on it. It opens happily and makes no sound, so
/// opening one would turn "no sound and a reason" into "no sound, quietly".
fn discards_sound(device: &rodio::Device) -> bool {
    device
        .description()
        .ok()
        .and_then(|d| d.driver().map(|s| s.to_string()))
        .is_some_and(|driver| driver == "null")
}

/// What to tell the person when no output could be opened. `last` is the most
/// recent device failure; the flags say what the walk actually met, so the
/// message can name the situation rather than repeat a driver's error code.
fn no_output_reason(last: &str, saw_real_device: bool, saw_discarding: bool) -> String {
    if !saw_real_device && saw_discarding {
        format!("this computer's only audio output is one that discards the sound ({last})")
    } else if last.is_empty() {
        "this computer listed no audio output at all".to_string()
    } else {
        last.to_string()
    }
}

/// The sound servers, in the order they are tried before anything else: the
/// ALSA plug-in names (`pipewire` from pipewire-alsa / alsa-plugins-pipewire,
/// `pulse` from alsa-plugins-pulseaudio).
///
/// Why first: ALSA's `default` is not always the sound server. On the person's
/// Fedora computer (2026-12-21) it was the bare first card, a USB microphone
/// with a headphone jack, so `--audio-check` said "open" and the music went to
/// a socket nobody listens on, while PipeWire never saw a stream. The sound
/// server is the one place that knows which speakers the person picked, so the
/// app goes through it whenever the computer has one.
const SOUND_SERVERS: [&str; 2] = ["pipewire", "pulse"];

/// The output chosen in Settings (`Settings::audio_output`), empty for the
/// automatic choice. One value for the whole program: `open_output` is a plain
/// function pointer (see `OpenOutput`), and the choice is read every time an
/// output is opened, so a change applies at the next open.
static PREFERRED_OUTPUT: Mutex<String> = Mutex::new(String::new());

/// Choose the output to try first from now on; empty for the automatic choice.
pub fn set_preferred_output(id: &str) {
    if let Ok(mut g) = PREFERRED_OUTPUT.lock() {
        *g = id.to_string();
    }
}

fn preferred_output() -> String {
    PREFERRED_OUTPUT.lock().map(|g| g.clone()).unwrap_or_default()
}

/// One output Settings can offer: the operating system's id for it, which is
/// what is saved, and the name it is shown under.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputChoice {
    pub id: String,
    pub label: String,
}

/// The outputs this computer offers, for the Settings list: every one but
/// those that only discard the sound. Nothing is opened, so this is quick.
/// A `--fixture` run lists an invented set, the same on every computer, so the
/// screenshots do not depend on the sound cards of the machine drawing them.
pub fn list_outputs() -> Vec<OutputChoice> {
    if crate::fixture::is_active() {
        return [
            ("alsa:pipewire", "PipeWire Sound Server [pipewire]"),
            ("alsa:pulse", "PulseAudio Sound Server [pulse]"),
            ("alsa:front:CARD=Generic,DEV=0", "Built-in Audio, Analog [front:CARD=Generic,DEV=0]"),
            ("alsa:hdmi:CARD=HDMI,DEV=0", "HDMI Audio, Monitor [hdmi:CARD=HDMI,DEV=0]"),
        ]
        .iter()
        .map(|(id, label)| OutputChoice { id: id.to_string(), label: label.to_string() })
        .collect();
    }
    let Ok(devices) = cpal::default_host().output_devices() else {
        return Vec::new();
    };
    devices
        .filter(|d| !discards_sound(d))
        .filter_map(|d| {
            let id = d.id().ok()?.to_string();
            Some(OutputChoice { id, label: device_label(&d) })
        })
        .collect()
}

/// The outputs to try before rodio's own walk, as positions in the listed
/// outputs: the one chosen in Settings (`preferred`, matched on `ids`) when it
/// is listed, then the sound servers (`sound_servers_first`), each once.
fn first_tries(ids: &[String], drivers: &[Option<String>], preferred: &str) -> Vec<usize> {
    let mut order = Vec::new();
    if !preferred.is_empty() {
        if let Some(i) = ids.iter().position(|id| id == preferred) {
            order.push(i);
        }
    }
    for i in sound_servers_first(drivers) {
        if !order.contains(&i) {
            order.push(i);
        }
    }
    order
}

/// Open one output: its own default configuration first, as rodio opens any
/// device, then a few of the configurations it lists.
fn open_device(device: &rodio::Device) -> Option<MixerDeviceSink> {
    if let Ok(sink) = DeviceSinkBuilder::from_device(device.clone()).and_then(|b| b.open_stream()) {
        return Some(sink);
    }
    let configs = rodio::stream::supported_output_configs(device).ok()?;
    for cfg in configs.take(CONFIGS_PER_DEVICE) {
        if let Ok(sink) = DeviceSinkBuilder::default()
            .with_device(device.clone())
            .with_supported_config(&cfg)
            .open_stream()
        {
            return Some(sink);
        }
    }
    None
}

/// The positions, in `drivers` (each listed output's ALSA name, as its
/// description reports it), of the sound servers this computer offers, in
/// `SOUND_SERVERS` order. Empty when there is none: the walk below then runs
/// exactly as before.
fn sound_servers_first(drivers: &[Option<String>]) -> Vec<usize> {
    SOUND_SERVERS
        .iter()
        .filter_map(|server| {
            drivers
                .iter()
                .position(|d| d.as_deref() == Some(*server))
        })
        .collect()
}

/// The `--audio-check` line for an output that opened, naming which one.
fn opened_line(label: &str, rate: u32, channels: u16, format: &str) -> String {
    format!("audio output: open — {label}, {rate} Hz, {channels} channel(s), {format}")
}

/// Try the output chosen in Settings, then the sound servers (see
/// `first_tries`). When an output was chosen and could not be used, the name
/// of what opened instead says so.
fn open_first_tries() -> Option<(MixerDeviceSink, String)> {
    let devices: Vec<rodio::Device> = cpal::default_host().output_devices().ok()?.collect();
    let ids: Vec<String> = devices
        .iter()
        .map(|d| d.id().map(|id| id.to_string()).unwrap_or_default())
        .collect();
    let drivers: Vec<Option<String>> = devices
        .iter()
        .map(|d| d.description().ok().and_then(|d| d.driver().map(|s| s.to_string())))
        .collect();
    let preferred = preferred_output();
    for i in first_tries(&ids, &drivers, &preferred) {
        if let Some(sink) = open_device(&devices[i]) {
            let label = device_label(&devices[i]);
            if preferred.is_empty() || ids[i] == preferred {
                return Some((sink, label));
            }
            return Some((sink, chosen_missing(&label, &preferred)));
        }
    }
    None
}

/// The name of an output that opened in place of the one chosen in Settings.
fn chosen_missing(label: &str, preferred: &str) -> String {
    format!("{label} (the output chosen in Settings, {preferred}, could not be opened)")
}

/// Get an output device the app can actually play through.
fn open_output() -> Result<MixerDeviceSink, String> {
    open_output_named().map(|(sink, _)| sink)
}

/// Get an output device the app can actually play through, and its name.
///
/// A sound server comes first, when the computer has one (see
/// `SOUND_SERVERS`). Then
/// rodio's own attempt — the OS default, then its own fallbacks. If that
/// finds nothing, a second pass over every output the OS offers, trying each
/// device's *own* preferred configurations instead of the single default
/// configuration rodio insists on. That is what turns "the default output is a
/// server that is not up yet" from a dead end into a detour past it to a card
/// that is really there. An output that only discards the sound is never used.
fn open_output_named() -> Result<(MixerDeviceSink, String), String> {
    if let Some(found) = open_first_tries() {
        return Ok(found);
    }
    let default_err = match DeviceSinkBuilder::open_default_sink() {
        Ok(sink) => return Ok((sink, "the system's default output [default]".to_string())),
        Err(e) => e.to_string(),
    };

    let host = cpal::default_host();
    let devices = match host.output_devices() {
        Ok(devices) => devices,
        Err(e) => return Err(format!("{default_err}; the outputs could not be listed: {e}")),
    };

    let mut last = String::new();
    let mut saw_real_device = false;
    let mut saw_discarding = false;

    for device in devices {
        let label = device_label(&device);
        if discards_sound(&device) {
            saw_discarding = true;
            last = format!("{label} only discards the sound");
            continue;
        }
        saw_real_device = true;
        let configs = match rodio::stream::supported_output_configs(&device) {
            Ok(configs) => configs,
            Err(e) => {
                last = format!("{label}: {e}");
                continue;
            }
        };
        for cfg in configs.take(CONFIGS_PER_DEVICE) {
            match DeviceSinkBuilder::default()
                .with_device(device.clone())
                .with_supported_config(&cfg)
                .open_stream()
            {
                Ok(sink) => return Ok((sink, label)),
                Err(e) => last = format!("{label}: {e}"),
            }
        }
    }

    if last.is_empty() {
        // Nothing to walk: rodio's own error is the whole story.
        return Err(default_err);
    }
    let reason = no_output_reason(&last, saw_real_device, saw_discarding);
    Err(reason)
}

/// True when the app is running inside a sandbox/container that mounts neither
/// the sound devices nor a sound server's socket — a Flatpak sandbox without
/// `--socket=pulseaudio`, a bare container. Nothing the app can call will make
/// a sound there, so this is checked directly rather than inferred from a
/// driver's error string.
fn sandbox_without_sound() -> bool {
    let sandboxed = std::env::var_os("FLATPAK_ID").is_some()
        || std::env::var_os("container").is_some();
    if !sandboxed {
        return false;
    }
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
    let runtime = std::path::Path::new(&runtime);
    let sound_server = runtime.join("pipewire-0").exists()
        || runtime.join("pulse").join("native").exists();
    sandbox_without_sound_at(true, std::path::Path::new("/dev/snd").exists(), sound_server)
}

/// The decision itself, kept as one line of arithmetic so it can be pinned
/// without a sandbox to stand in.
fn sandbox_without_sound_at(sandboxed: bool, sound_devices: bool, sound_server: bool) -> bool {
    sandboxed && !sound_devices && !sound_server
}

/// The whole "no sound" line the person reads.
///
/// When a sandbox is the reason, the raw driver error is not the story and
/// nothing can change while the app runs, so the line is one plain sentence:
/// what is wrong and the one thing that fixes it. "It will keep trying" is
/// deliberately absent there — it cannot, and promising it is what made the old
/// line read as a contradiction. Outside a sandbox the line names the last
/// device failure and says the output is retried, because a device that was
/// merely busy or absent can still appear. Either way the device-by-device walk
/// stays available in `--audio-check`.
fn no_sound_line(sandboxed: bool, what: &str, last_error: &str, then: &str) -> String {
    if sandboxed {
        "no sound — this copy of the app is running inside a sandbox with no sound \
         device and no sound server, so it cannot play here; open the app outside \
         the sandbox to hear it"
            .to_string()
    } else {
        format!("no sound — {what} ({last_error}) {then}")
    }
}

/// The line for a machine that simply has no output this app can open.
fn no_output_at_startup(sandboxed: bool, last_error: &str) -> String {
    no_sound_line(
        sandboxed,
        "this app cannot open an audio output on this computer",
        last_error,
        "— it will keep trying",
    )
}

/// The line for a track that was asked for while there was no output.
fn no_output_for_track(sandboxed: bool, last_error: &str) -> String {
    no_sound_line(
        sandboxed,
        "no audio output this app can open",
        last_error,
        "— it will play your track as soon as one is available",
    )
}

/// How long to wait before walking the outputs again. In a sandbox with no sound
/// at all there is nothing to find, so the walk is deferred instead of repeated
/// every few seconds; a play request still tries immediately.
fn output_retry_interval(sandboxed: bool) -> Duration {
    if sandboxed {
        SANDBOX_OUTPUT_RETRY
    } else {
        OUTPUT_RETRY
    }
}

/// A one-block report of the audio outputs this computer offers and whether the
/// app can open one — the same walk the audio thread makes, run once for
/// `--audio-check`, so the state can be read on the command line instead of
/// only guessed at from inside the window.
pub fn check_outputs() -> String {
    let mut out = String::new();
    if sandbox_without_sound() {
        out.push_str(
            "this app is running inside a sandbox with no sound device (/dev/snd) \
             and no sound server socket — nothing can be heard from here\n",
        );
    }
    let host = cpal::default_host();
    match host.output_devices() {
        Ok(devices) => {
            let mut listed = 0;
            for device in devices {
                listed += 1;
                let label = device_label(&device);
                let note = if discards_sound(&device) {
                    "discards the sound — the app will not use it".to_string()
                } else {
                    match rodio::stream::supported_output_configs(&device) {
                        Ok(_) => "can be opened".to_string(),
                        Err(e) => format!("refused its configurations ({e})"),
                    }
                };
                out.push_str(&format!("  {label} — {note}\n"));
            }
            if listed == 0 {
                out.push_str("  the computer lists no audio output at all\n");
            }
        }
        Err(e) => out.push_str(&format!("  the outputs could not be listed: {e}\n")),
    }
    match open_output_named() {
        Ok((mut sink, label)) => {
            sink.log_on_drop(false);
            let c = sink.config();
            out.push_str(&opened_line(
                &label,
                c.sample_rate().get(),
                c.channel_count().get(),
                &format!("{:?}", c.sample_format()),
            ));
            out.push('\n');
        }
        Err(e) => out.push_str(&format!("audio output: none this app can use — {e}\n")),
    }
    // The original's own audio rules, read out of libusbaudio.so, quoted here
    // with the module and the export they came from. The gain rule is not just
    // quoted: it is the rule this app applies to every volume it sets.
    out.push_str(&format!(
        "the original's gain rule (libusbaudio.so, nativeSetGain @ 0x60f4): \
         volume is kept within {}..={} — a fresh app starts at {}\n",
        GAIN_MIN, GAIN_MAX, GAIN_DEFAULT
    ));
    out.push_str(&format!(
        "the original's USB isochronous base period (nativeIsochronousBaseUs @ 0x49a0): \
         {} µs at full/high/super speed, {} µs at low speed — this app plays to the \
         default sound card instead of a USB DAC\n",
        usb_base_period_us(3),
        usb_base_period_us(0)
    ));
    // The pipeline's geometry, from `nativeInit` @ 0x49cc: the module's own
    // arithmetic, quoted with a worked example and computed by the `usb_*`
    // helpers rather than restated, so the numbers on this line cannot drift
    // from the rule the tests pin.
    let interval = usb_interval_us(usb_base_period_us(3), USB_BINTERVAL_MIN);
    out.push_str(&format!(
        "the original's USB pipeline geometry (nativeInit @ 0x49cc), worked at 48000 Hz, \
         4 bytes per frame, bInterval {}..={} and a {} µs interval: packetSize {} B, \
         framesPerUrb {} (the 8000 µs budget rounded down to a multiple of 3), \
         nominalQ14 0x{:06x}, ringCapacity {} B (never below {}) — a desktop output is \
         opened and sized by the operating system, so these are the module's own numbers \
         quoted for comparison\n",
        USB_BINTERVAL_MIN,
        USB_BINTERVAL_MAX,
        interval,
        usb_packet_size(48_000, interval, 4),
        usb_frames_per_urb(interval),
        usb_nominal_q14(48_000, interval),
        usb_ring_capacity(48_000, 4),
        USB_RING_MIN_BYTES,
    ));
    out.push_str(&format!(
        "the original's audio thread (libusbaudio.so, FUN_00105150 @ 0x5150): \
         {} buffers in flight, a {} ms stall window that becomes {} ms after {} \
         completions, and a thread that asks for nice {} — a desktop output is \
         opened by the operating system and has no buffer ring of its own to size\n",
        PIPELINE_URBS, STALL_WINDOW_MS[0], STALL_WINDOW_MS[1], STALL_WINDOW_LONG_AFTER, AUDIO_THREAD_NICE
    ));
    out
}

/// A handle to the audio output. Cheap to clone; every clone talks to the same
/// sink, so the app can hold one and a worker another.
#[derive(Clone)]
pub struct AudioEngine {
    tx: Sender<Cmd>,
    shared: Arc<Shared>,
}

impl AudioEngine {
    pub fn new(volume: f32) -> Self {
        Self::with_output(volume, open_output, sandbox_without_sound())
    }

    /// An engine with no sound card behind it, for a `--fixture` run: every
    /// command goes nowhere and it never reports anything, so the status line
    /// reads the same on every computer the screenshots are drawn on.
    pub fn silent(volume: f32) -> Self {
        let (tx, _nowhere) = channel();
        let shared = Arc::new(Shared {
            gen: AtomicU64::new(0),
            fetching: AtomicBool::new(false),
            wanted_playing: AtomicBool::new(false),
            volume: AtomicU32::new(gain_rule(volume).to_bits()),
            first_sound_ms: AtomicU32::new(0),
            resume_at_ms: AtomicU32::new(0),
            msg: Mutex::new(String::new()),
        });
        AudioEngine { tx, shared }
    }

    fn with_output(volume: f32, open: OpenOutput, sandboxed: bool) -> Self {
        let (tx, rx) = channel();
        let shared = Arc::new(Shared {
            gen: AtomicU64::new(0),
            fetching: AtomicBool::new(false),
            wanted_playing: AtomicBool::new(false),
            volume: AtomicU32::new(gain_rule(volume).to_bits()),
            first_sound_ms: AtomicU32::new(0),
            resume_at_ms: AtomicU32::new(0),
            msg: Mutex::new(String::new()),
        });
        let audio_shared = shared.clone();
        let _ = std::thread::Builder::new()
            .name("resonance-audio".into())
            .spawn(move || audio_thread(rx, audio_shared, open, sandboxed));
        AudioEngine { tx, shared }
    }

    /// How long the last track took from the ask to its first sound, in
    /// milliseconds; 0 before anything has played. The person's own report of
    /// the original is 5 s ("initial play on phone does indeed take 5 seconds or
    /// so"), and this is the rebuild's measured answer to it.
    pub fn first_sound_ms(&self) -> u32 {
        self.shared.first_sound_ms.load(Ordering::Relaxed)
    }

    /// Take whatever the audio side last reported (a quality line, or an error),
    /// leaving nothing behind. Empty when there is nothing new to say.
    pub fn take_status(&self) -> String {
        match self.shared.msg.lock() {
            Ok(mut g) => std::mem::take(&mut *g),
            Err(_) => String::new(),
        }
    }

    pub fn set_volume(&self, v: f32) {
        let v = gain_rule(v);
        self.shared.volume.store(v.to_bits(), Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Volume(v));
    }

    pub fn pause(&self) {
        self.shared.wanted_playing.store(false, Ordering::SeqCst);
        let _ = self.tx.send(Cmd::Pause);
    }

    pub fn resume(&self) {
        self.shared.wanted_playing.store(true, Ordering::SeqCst);
        let _ = self.tx.send(Cmd::Resume);
    }

    pub fn stop(&self) {
        self.shared.wanted_playing.store(false, Ordering::SeqCst);
        let _ = self.tx.send(Cmd::Stop);
    }

    pub fn seek(&self, secs: f32) {
        let _ = self.tx.send(Cmd::Seek(secs));
    }

    /// Play through another output from now on (`id` from `list_outputs`, or
    /// empty for the automatic choice). The output in use is let go at once;
    /// the next track opens the new one. To move a playing track over, start it
    /// again with `resume_at` set to where it was.
    pub fn set_output(&self, id: &str) {
        set_preferred_output(id);
        let _ = self.tx.send(Cmd::Reopen);
    }

    /// Start the next track at `secs` rather than at the top: a track moved to
    /// another output carries on where it was.
    pub fn resume_at(&self, secs: f32) {
        let ms = (secs.max(0.0) * 1000.0) as u32;
        self.shared.resume_at_ms.store(ms, Ordering::SeqCst);
    }

    /// True while the track that was asked for is still being fetched — the
    /// spinner, rather than the play icon, is the honest thing to draw then.
    /// The original names the same state `isBuffering`.
    pub fn is_buffering(&self) -> bool {
        self.shared.fetching.load(Ordering::Relaxed)
    }

    /// Sign the track and hand it to the audio thread **as it arrives**. The
    /// signing call and the download both run on a worker, so the window keeps
    /// drawing while a track is being resolved — and, since this pass, the
    /// decoder starts on the first bytes instead of on the last ones. That was
    /// the person's own report about the original phone app ("initial play on
    /// phone does indeed take 5 seconds or so") and the reason for it: waiting
    /// for the whole file. The original streams through media3 with a
    /// `CacheDataSource` (see `checks/deep30/`), so it starts on part of the
    /// file; `src/stream.rs` is the desktop half of the same behaviour.
    ///
    /// Two things keep the Qobuz API out of the loop once a track has been
    /// played once. A track that is already on disk is played straight out of
    /// the song cache — no `track/getFileUrl` call and no download at all — and
    /// a track that has just been downloaded is written there for next time.
    /// The state while that is happening is `is_buffering()`.
    pub fn play(&self, session: Session, track_id: String, title: String) {
        let gen = self.shared.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let asked_at = Instant::now();
        self.shared.wanted_playing.store(true, Ordering::SeqCst);
        self.shared.fetching.store(true, Ordering::SeqCst);
        let tx = self.tx.clone();
        let shared = self.shared.clone();
        let spawned = std::thread::Builder::new()
            .name("resonance-stream".into())
            .spawn(move || {
                let api = session.api();
                let mut why = String::from("Qobuz returned no stream URL for this track");
                for fmt in STREAM_FORMATS {
                    // Played before? Then it is on disk, and playing it again
                    // costs the API nothing.
                    if let Some(bytes) = crate::cache::read_song(&track_id, fmt) {
                        let label = format!(
                            "playing \"{title}\" · {} · from the cache",
                            crate::cache::cached_quality_label(fmt)
                        );
                        let play = Cmd::Play {
                            gen,
                            stream: Stream::from_bytes(bytes),
                            label,
                            asked_at,
                        };
                        if tx.send(play).is_err() {
                            shared.set_msg(format!("no sound — {title}: the audio output is gone"));
                        }
                        return;
                    }
                    match api.track_file_url(&track_id, fmt, "stream") {
                        Ok(f) if f.url.is_empty() => continue,
                        Ok(f) => {
                            // What Qobuz actually served, and — when the plan
                            // would not serve the quality that was asked for —
                            // the reply's own reason for it
                            // (`FormatRestrictedByFormatAvailability`).
                            let quality = match f.restriction_note(fmt) {
                                Some(note) => format!("{} · {note}", f.quality_label()),
                                None => f.quality_label(),
                            };
                            match stream_track(StreamTask {
                                url: &f.url,
                                tx: &tx,
                                shared: &shared,
                                gen,
                                asked_at,
                                title: &title,
                                quality: &quality,
                                track_id: &track_id,
                                format: fmt,
                            }) {
                                Ok(()) => return,
                                Err(e) => why = format!("could not fetch the stream: {e}"),
                            }
                        }
                        Err(e) => why = e,
                    }
                }
                if shared.gen.load(Ordering::SeqCst) == gen {
                    shared.fetching.store(false, Ordering::SeqCst);
                    shared.set_msg(format!("no sound — {title}: {why}"));
                }
            });
        if spawned.is_err() {
            self.shared.fetching.store(false, Ordering::SeqCst);
            self.shared
                .set_msg("no sound — could not start the streaming worker".into());
        }
    }
}

/// One streaming download, as a plain struct rather than nine arguments.
struct StreamTask<'a> {
    /// The signed URL Qobuz handed back.
    url: &'a str,
    /// The audio thread's queue, to hand the track over on.
    tx: &'a Sender<Cmd>,
    shared: &'a Shared,
    gen: u64,
    asked_at: Instant,
    title: &'a str,
    /// The quality line Qobuz's reply justified.
    quality: &'a str,
    track_id: &'a str,
    format: u32,
}

/// Fetch a signed track and play it **as it arrives**.
///
/// The first chunk that lands is handed to the audio thread at once (its own
/// `start_track` waits for [`FIRST_BYTES`] before decoding, so the sound starts
/// on a small head start rather than on the whole file); this thread keeps
/// reading the rest into the same buffer, which is what the decoder reads from
/// behind it. When the last byte has arrived the whole track is written to the
/// song cache, so the next play of it costs nothing.
///
/// A failure *before* the hand-over is returned as an error, so the caller can
/// try the next quality in the ladder; a failure after it is reported on the
/// status line, because by then the person is listening to this track.
///
/// The URL is already signed, so no token is sent with it — exactly as the
/// original's player does.
fn stream_track(task: StreamTask<'_>) -> Result<(), String> {
    let resp = qobuz::agent()
        .get(task.url)
        .call()
        .map_err(|e| e.to_string())?;
    // The CDN's own statement of how long the track is: known before the first
    // byte of audio is decoded, so a decoder asking for the length does not
    // have to wait for the whole download.
    let total = resp
        .header("Content-Length")
        .and_then(|v| v.trim().parse::<u64>().ok());
    let (stream, feeder) = Stream::live();
    feeder.promise_total(total);

    // A track is tens of megabytes at most; the cap only guards a runaway body.
    let mut body = resp.into_reader().take(512 * 1024 * 1024);
    let mut buf = vec![0u8; STREAM_CHUNK];
    let mut handed = false;
    let mut failure: Option<String> = None;

    loop {
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                failure = Some(e.to_string());
                break;
            }
        };
        feeder.push(&buf[..n]);
        if !handed {
            // The first bytes are here: start on them, and keep downloading.
            handed = true;
            let play = Cmd::Play {
                gen: task.gen,
                stream: stream.clone(),
                label: format!("playing \"{}\" · {}", task.title, task.quality),
                asked_at: task.asked_at,
            };
            if task.tx.send(play).is_err() {
                // The audio thread is only gone when the app is: say so rather
                // than leave the person in unexplained silence.
                task.shared
                    .set_msg(format!("no sound — {}: the audio output is gone", task.title));
                feeder.abandon();
                return Ok(());
            }
        }
        if task.shared.gen.load(Ordering::SeqCst) != task.gen {
            // The person has picked another track: stop reading this one and
            // leave the half file out of the cache.
            feeder.abandon();
            return Ok(());
        }
    }

    match failure {
        None => {
            feeder.finish();
            // Keep it: the next play of this track needs no signing call and no
            // download at all.
            crate::cache::write_song(task.track_id, task.format, &feeder.snapshot());
            Ok(())
        }
        Some(why) if handed => {
            feeder.fail(&format!("the download stopped: {why}"));
            task.shared.set_msg(format!(
                "playing \"{}\" · the download stopped: {why}",
                task.title
            ));
            Ok(())
        }
        Some(why) => {
            feeder.fail(&why);
            Err(why)
        }
    }
}

/// Try to get an output device, recording why there is none. The next try is
/// deferred by `retry_in`, so a machine with no sound card is not spun on and a
/// sandbox with no sound at all is not re-walked every few seconds.
fn try_open(
    open: OpenOutput,
    retry_in: Duration,
    last_error: &mut String,
    try_open_at: &mut Instant,
) -> Option<MixerDeviceSink> {
    match open() {
        Ok(output) => {
            last_error.clear();
            Some(output)
        }
        Err(e) => {
            *last_error = e;
            *try_open_at = Instant::now() + retry_in;
            None
        }
    }
}

/// Put one track on the sound card: wait for it to have arrived far enough to
/// decode, then start the sink on it while the rest of it is still arriving.
///
/// The waiting is the state the person actually notices, so it is the one that
/// gets measured: `asked_at` is when they pressed play, and the line the player
/// bar shows says how long the first sound took. Nothing waits for the whole
/// file — that was the original's own 5-second wait, and the rebuild's before
/// this pass.
fn start_track(
    output: &MixerDeviceSink,
    shared: &Shared,
    player: &mut Option<rodio::Player>,
    stream: Stream,
    label: String,
    asked_at: Instant,
) {
    // Far enough to decode: a FLAC STREAMINFO block, a few frames, and an ID3
    // tag or two live in the first few hundred kilobytes.
    if let Err(why) = stream.wait_ready(FIRST_BYTES, WAIT_LIMIT) {
        shared.fetching.store(false, Ordering::SeqCst);
        shared.set_msg(format!("no sound — {label}: {why}"));
        return;
    }
    let arrived = stream.arrived();
    // The track asked for has arrived far enough: whatever happens next, it is
    // no longer being waited on, so the player bar stops drawing its buffering
    // icon.
    shared.fetching.store(false, Ordering::SeqCst);
    if let Some(old) = player.take() {
        old.stop();
    }
    // The length this source reports is the CDN's own `Content-Length` when it
    // sent one — the decoder's length probe must not have to wait for the last
    // byte of the track (see `src/stream.rs`).
    let builder = rodio::decoder::DecoderBuilder::new().with_data(stream.clone());
    let builder = match stream.length() {
        Some(len) => builder.with_byte_len(len),
        None => builder,
    };
    match builder.build() {
        Ok(decoder) => {
            let mixer = output.mixer().clone();
            let p = rodio::Player::connect_new(&mixer);
            p.set_volume(shared.volume());
            p.append(decoder);
            let resume_ms = shared.resume_at_ms.swap(0, Ordering::SeqCst);
            if resume_ms > 0 {
                let _ = p.try_seek(Duration::from_millis(resume_ms as u64));
            }
            if !shared.wanted_playing.load(Ordering::SeqCst) {
                p.pause();
            }
            let waited = asked_at.elapsed();
            shared
                .first_sound_ms
                .store(waited.as_millis() as u32, Ordering::Relaxed);
            shared.set_msg(format!(
                "{label} · started {:.1} s after you pressed play, on the first {:.0} kB{}",
                waited.as_secs_f32(),
                arrived as f32 / 1024.0,
                if stream.length().is_some() {
                    " · the rest is streaming in"
                } else {
                    ""
                }
            ));
            *player = Some(p);
        }
        Err(e) => shared.set_msg(format!("no sound — could not decode the stream: {e}")),
    }
}

/// The one audio thread: it owns the output device and the player, and does what
/// the UI asks. Keeping the output here (not in the app struct) is also what
/// keeps the OS audio stream off the frame loop's thread. It runs for the whole
/// app and never returns just because the output could not be opened.
///
/// `sandboxed` says the app is boxed away from both the sound devices and the
/// sound server's socket, so no output can appear while it runs: the walk is
/// then deferred instead of repeated every few seconds. It is passed in rather
/// than read here so a test can pin both behaviours without a sandbox to stand
/// in.
fn audio_thread(rx: Receiver<Cmd>, shared: Arc<Shared>, open: OpenOutput, sandboxed: bool) {
    // The original's audio thread asks for nice −16 before it does anything
    // else (`FUN_00105150` @ 0x5150); so does this one, best-effort.
    raise_audio_thread_priority();

    let mut output: Option<MixerDeviceSink> = None;
    let mut player: Option<rodio::Player> = None;
    // A track requested while there was no output: it starts the moment one
    // appears, instead of being thrown away. It waits as the stream it came
    // from, so the download that feeds it keeps running while it waits.
    let mut held: Option<(u64, Stream, String, Instant)> = None;
    let mut last_error = String::new();
    let mut try_open_at = Instant::now();
    let retry_in = output_retry_interval(sandboxed);
    // Tracks that have finished in this run — the original's own count, which
    // lengthens its stall window once it passes 300 (`FUN_00105150` @ 0x5150).
    let mut reaped: u32 = 0;
    // Where the current track was last seen, and when. A track that has
    // started and then made no progress for two stall windows is stalled.
    let mut last_pos = Duration::ZERO;
    let mut last_move = Instant::now();

    loop {
        // No output yet? Keep looking — it may have been busy at start-up.
        if output.is_none() && Instant::now() >= try_open_at {
            output = try_open(open, retry_in, &mut last_error, &mut try_open_at);
            if output.is_none() {
                shared.set_msg(no_output_at_startup(sandboxed, &last_error));
            }
        }

        // The thread wakes at the original's own stall window rather than at a
        // constant: 120 ms until 300 tracks have finished in this run, 500 ms
        // after that (`FUN_00105150` @ 0x5150).
        match rx.recv_timeout(stall_window(reaped)) {
            Ok(Cmd::Play {
                gen,
                stream,
                label,
                asked_at,
            }) => {
                if gen != shared.gen.load(Ordering::SeqCst) {
                    continue; // superseded while it downloaded
                }
                if output.is_none() {
                    output = try_open(open, retry_in, &mut last_error, &mut try_open_at);
                }
                match output.as_ref() {
                    Some(out) => {
                        start_track(out, &shared, &mut player, stream, label, asked_at);
                        last_pos = Duration::ZERO;
                        last_move = Instant::now();
                        held = None;
                    }
                    None => {
                        shared.set_msg(no_output_for_track(sandboxed, &last_error));
                        // Nothing is being buffered: the track is waiting on a
                        // device, which the status line has just said.
                        shared.fetching.store(false, Ordering::SeqCst);
                        held = Some((gen, stream, label, asked_at));
                    }
                }
            }
            Ok(Cmd::Pause) => {
                if let Some(p) = &player {
                    p.pause();
                }
            }
            Ok(Cmd::Resume) => {
                if let Some(p) = &player {
                    p.play();
                }
            }
            Ok(Cmd::Stop) => {
                held = None;
                shared.fetching.store(false, Ordering::SeqCst);
                if let Some(p) = player.take() {
                    p.stop();
                }
            }
            Ok(Cmd::Volume(v)) => {
                if let Some(p) = &player {
                    p.set_volume(gain_rule(v));
                }
            }
            Ok(Cmd::Reopen) => {
                held = None;
                if let Some(p) = player.take() {
                    p.stop();
                }
                if let Some(mut out) = output.take() {
                    out.log_on_drop(false);
                }
                try_open_at = Instant::now();
            }
            Ok(Cmd::Seek(secs)) => {
                if let Some(p) = &player {
                    let _ = p.try_seek(Duration::from_secs_f32(secs.max(0.0)));
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                // An output has appeared since: play what was waiting for one.
                if output.is_some() {
                    if let Some((gen, stream, label, asked_at)) = held.take() {
                        if gen == shared.gen.load(Ordering::SeqCst) {
                            if let Some(out) = output.as_ref() {
                                start_track(out, &shared, &mut player, stream, label, asked_at);
                                last_pos = Duration::ZERO;
                                last_move = Instant::now();
                            }
                        }
                    }
                }
                // The player empties by itself when the track reaches its end.
                if player.as_ref().is_some_and(|p| p.empty()) {
                    player = None;
                    reaped = reaped.saturating_add(1);
                } else {
                    // The original's stall guard, on the desktop. The module
                    // re-primes the pipeline when a completion has not arrived
                    // for its stall window; a desktop output cannot be
                    // re-primed, so a track that *had* started and has then
                    // made no progress for two windows is called stalled and
                    // said so, instead of leaving silence with no reason. A
                    // track that has not started yet is buffering, not stalled.
                    let stalled = match player.as_ref() {
                        Some(p) if !p.is_paused() => {
                            let pos = p.get_pos();
                            if pos != last_pos {
                                last_pos = pos;
                                last_move = Instant::now();
                                false
                            } else {
                                pos > Duration::ZERO
                                    && last_move.elapsed() >= stall_window(reaped) * 2
                            }
                        }
                        _ => false,
                    };
                    if stalled {
                        shared.set_msg(stalled_line());
                        if let Some(p) = player.take() {
                            p.stop();
                        }
                        last_pos = Duration::ZERO;
                        last_move = Instant::now();
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine with no sound card must not kill the engine. The regression
    /// this pins: the audio thread used to return on the first failed open, so
    /// no stream was ever registered again, every later play request was
    /// fetched and then dropped, and the person got silence with no reason.
    #[test]
    fn the_engine_survives_having_no_output_device() {
        fn no_output() -> Result<MixerDeviceSink, String> {
            Err("no audio output on this computer (test)".to_string())
        }
        let (tx, rx) = channel();
        let shared = Arc::new(Shared {
            gen: AtomicU64::new(1),
            fetching: AtomicBool::new(false),
            wanted_playing: AtomicBool::new(true),
            volume: AtomicU32::new(0.5f32.to_bits()),
            first_sound_ms: AtomicU32::new(0),
            resume_at_ms: AtomicU32::new(0),
            msg: Mutex::new(String::new()),
        });
        let thread_shared = shared.clone();
        std::thread::spawn(move || audio_thread(rx, thread_shared, no_output, false));

        let take = |s: &Shared| s.msg.lock().map(|g| g.clone()).unwrap_or_default();

        // It comes up: with no output it says so instead of going quiet.
        std::thread::sleep(Duration::from_millis(400));
        let first = take(&shared);
        assert!(
            first.contains("cannot open an audio output"),
            "the engine did not report the missing output: {first:?}"
        );

        // A play request with no output is answered — not swallowed, and the
        // thread is still alive to answer it.
        tx.send(Cmd::Play {
            gen: 1,
            stream: Stream::from_bytes(Vec::new()),
            label: "a track".into(),
            asked_at: Instant::now(),
        })
        .expect("the audio thread must still be reading commands");
        std::thread::sleep(Duration::from_millis(400));
        let second = take(&shared);
        assert!(
            second.contains("no audio output this app can open"),
            "a play with no output must be reported, not swallowed: {second:?}"
        );
    }

    /// The reason the person reads must name the situation, not a driver's
    /// error code: an output that throws the sound away is not an output, and
    /// a machine that lists nothing at all should say so.
    #[test]
    fn the_no_sound_reason_names_what_was_actually_found() {
        let only_null = no_output_reason("null [null] only discards the sound", false, true);
        assert!(
            only_null.contains("discards the sound"),
            "a discarding-only machine must be named as such: {only_null:?}"
        );

        let refused = no_output_reason("PipeWire Sound Server [pipewire]: host is down", true, false);
        assert_eq!(refused, "PipeWire Sound Server [pipewire]: host is down");

        let nothing = no_output_reason("", true, false);
        assert!(
            nothing.contains("listed no audio output"),
            "an empty device list must be named as such: {nothing:?}"
        );
    }

    /// The sandbox note appears only when the app really is boxed away from
    /// both the sound devices and the sound server's socket.
    #[test]
    fn the_sandbox_note_needs_a_sandbox() {
        assert!(!sandbox_without_sound_at(false, false, false), "not sandboxed");
        assert!(sandbox_without_sound_at(true, false, false), "boxed with no sound at all");
        assert!(!sandbox_without_sound_at(true, true, false), "boxed but the devices are there");
        assert!(!sandbox_without_sound_at(true, false, true), "boxed but the server socket is there");
    }

    /// Inside a sandbox with no sound at all the line must be one sentence: the
    /// raw ALSA/cpal error is not something the person can act on, and "it will
    /// keep trying" is a promise that sandbox cannot keep — the two things that
    /// made the reported line read as a contradiction. The one instruction that
    /// does work has to survive, and a track asked for while boxed reads the
    /// same.
    #[test]
    fn the_sandbox_line_drops_the_driver_error_and_the_promise() {
        let line = no_output_at_startup(true, "vdownmix: Could not list supported configs");
        assert!(line.contains("inside a sandbox"), "{line:?}");
        assert!(line.contains("open the app outside the sandbox"), "{line:?}");
        assert!(!line.contains("keep trying"), "{line:?}");
        assert!(!line.contains("vdownmix"), "{line:?}");
        assert_eq!(line.matches("no sound —").count(), 1, "{line:?}");
        assert_eq!(no_output_for_track(true, "pulse: host is down"), line);

        // Outside a sandbox the driver's own error is still the story.
        let plain = no_output_at_startup(false, "pulse: host is down");
        assert_eq!(
            plain,
            "no sound — this app cannot open an audio output on this computer \
             (pulse: host is down) — it will keep trying"
        );
    }

    /// A sandbox that mounts no sound cannot gain one while the app runs, so the
    /// outputs are not re-walked every few seconds; the retry that stays is only
    /// for a machine whose device is merely busy or absent.
    #[test]
    fn a_sandbox_defers_the_output_walk() {
        assert_eq!(output_retry_interval(false), OUTPUT_RETRY);
        assert!(output_retry_interval(true) > Duration::from_secs(60));
    }

    /// Every copy asks Qobuz for the same qualities in the same order, so a
    /// track the phone can play cannot be one the desktop refuses (and the other
    /// way round). The order itself lives in `qobuz::stream_format_ladder`.
    /// The person's report of 2026-12-21: no sound on Linux, while
    /// `--audio-check` said "audio output: open — 44100 Hz". ALSA's `default`
    /// there was the bare first card (a USB microphone), not the sound server,
    /// and no stream reached PipeWire (`pw-dump` showed none). The sound server
    /// is where the person's chosen speakers are, so it is tried first:
    /// PipeWire, then PulseAudio, in the order the OS lists them otherwise.
    #[test]
    fn the_sound_server_is_tried_before_the_default_card() {
        let listed = |names: &[&str]| -> Vec<Option<String>> {
            names.iter().map(|n| Some(n.to_string())).collect()
        };
        assert_eq!(
            sound_servers_first(&listed(&["null", "default", "sysdefault", "pulse", "pipewire", "hw:CARD=0,DEV=0"])),
            vec![4, 3]
        );
        assert_eq!(sound_servers_first(&listed(&["default", "pulse"])), vec![1]);
        // No server on this computer: nothing is put ahead of rodio's own walk.
        assert!(sound_servers_first(&listed(&["null", "default", "hw:CARD=0,DEV=0"])).is_empty());
        assert!(sound_servers_first(&[None, None]).is_empty());
    }

    /// The person's ask of 2026-12-21: "this should just be settable in the
    /// settings". An output chosen in Settings is tried before anything else;
    /// the sound servers follow it, and an output tried once is not tried again.
    /// A chosen output that is not there now (a USB card unplugged) leaves the
    /// automatic order exactly as it was.
    #[test]
    fn a_chosen_output_is_tried_first() {
        let ids: Vec<String> = ["alsa:default", "alsa:pulse", "alsa:pipewire", "alsa:hw:CARD=2,DEV=0"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let drivers: Vec<Option<String>> = ["default", "pulse", "pipewire", "hw:CARD=2,DEV=0"]
            .iter()
            .map(|s| Some(s.to_string()))
            .collect();
        assert_eq!(first_tries(&ids, &drivers, "alsa:hw:CARD=2,DEV=0"), vec![3, 2, 1]);
        assert_eq!(first_tries(&ids, &drivers, "alsa:pulse"), vec![1, 2]);
        assert_eq!(first_tries(&ids, &drivers, ""), vec![2, 1]);
        assert_eq!(first_tries(&ids, &drivers, "alsa:hw:CARD=9,DEV=0"), vec![2, 1]);
    }

    /// `--audio-check` names the output the app actually opened, so "open"
    /// can no longer hide which card the sound goes to.
    #[test]
    fn the_audio_check_names_the_output_it_opened() {
        assert_eq!(
            opened_line("PipeWire Sound Server [pipewire]", 48_000, 2, "F32"),
            "audio output: open — PipeWire Sound Server [pipewire], 48000 Hz, 2 channel(s), F32"
        );
    }

    #[test]
    fn the_stream_walk_is_the_shared_ladder() {
        // The phone makes the same walk; the two copies must not drift.
        assert_eq!(
            STREAM_FORMATS.to_vec(),
            crate::qobuz::stream_format_ladder(STREAM_FORMATS[0])
        );
        assert_eq!(STREAM_FORMATS, [7, 6, 5]);
    }

    /// The original's own gain rule, pinned to the module it was read from:
    /// `libusbaudio.so`, `nativeSetGain` @ `0x60f4` — floor 0.0, ceiling 1.0,
    /// and a pipeline allocated at gain 1.0 (`nativeInit` @ `0x49cc`).
    #[test]
    fn the_gain_rule_is_the_originals() {
        assert_eq!(GAIN_MIN, 0.0);
        assert_eq!(GAIN_MAX, 1.0);
        assert_eq!(GAIN_DEFAULT, 1.0);
        // below the floor, and above the ceiling, are both clamped.
        assert_eq!(gain_rule(-5.0), GAIN_MIN);
        assert_eq!(gain_rule(0.25), 0.25);
        assert_eq!(gain_rule(2.0), GAIN_MAX);
        // The floor is `fmaxnm` against a register zeroed by `movi d1, #0`, so
        // a NaN gain is 0.0 and never reaches the sink; `f32::clamp` would
        // hand the NaN straight through.
        assert_eq!(gain_rule(f32::NAN), GAIN_MIN);
        assert_eq!(gain_rule(f32::INFINITY), GAIN_MAX);
        assert_eq!(gain_rule(f32::NEG_INFINITY), GAIN_MIN);
    }

    /// The original's USB isochronous base period, from `nativeIsochronousBaseUs`
    /// @ `0x49a0`: `0x7d` = 125 µs once the speed query answers >= 3
    /// (full/high/super speed), else `0x3e8` = 1000 µs.
    #[test]
    fn the_isochronous_base_period_is_the_originals() {
        assert_eq!(USB_BASE_PERIOD_US, [125, 1000]);
        assert_eq!(usb_base_period_us(0), 1000);
        assert_eq!(usb_base_period_us(2), 1000);
        assert_eq!(usb_base_period_us(3), 125);
        assert_eq!(usb_base_period_us(6), 125);
    }

    /// The pipeline's geometry, read off `nativeInit` (`libusbaudio.so` @
    /// `0x49cc`) this session and pinned at the values its own arithmetic gives.
    /// The 8000 µs budget is the `0x1f40` literal the earlier pass found; the
    /// multiple-of-three rule is `uVar1 + 2` rounded down by the `… & 0xff`
    /// sequence; `0x18000` is 6 frames in Q14 at 48 kHz over a 125 µs interval.
    #[test]
    fn the_pipeline_geometry_is_the_originals() {
        // intervalUs = base << (bInterval - 1), bInterval clamped to [1, 16]
        assert_eq!(USB_BINTERVAL_MIN, 1);
        assert_eq!(USB_BINTERVAL_MAX, 16);
        assert_eq!(usb_interval_us(125, 0), 125); // clamped up to 1
        assert_eq!(usb_interval_us(125, 1), 125);
        assert_eq!(usb_interval_us(125, 2), 250);
        assert_eq!(usb_interval_us(1000, 1), 1000);
        assert_eq!(usb_interval_us(1000, 4), 8000);
        // frames per interval, packet size, nominal rate
        assert_eq!(usb_frames_per_interval(48_000, 125), 6);
        assert_eq!(usb_frames_per_interval(48_000, 1000), 48);
        assert_eq!(usb_packet_size(48_000, 125, 4), 24);
        assert_eq!(usb_nominal_q14(48_000, 125), 0x1_8000); // 6 << 14
        // frames per URB: (8000/interval, >=1) + 2, rounded down to a ×3
        assert_eq!(usb_frames_per_urb(125), 66);
        assert_eq!(usb_frames_per_urb(1000), 9);
        assert_eq!(usb_frames_per_urb(0), 3); // the guard: 8000/0 is not taken
        assert_eq!(usb_frames_per_urb(4000), 3); // 8000/4000 = 2, +2 = 4 -> 3
        // the ring: max(0x10000, sampleRate × bytesPerFrame)
        assert_eq!(USB_RING_MIN_BYTES, 65_536);
        assert_eq!(usb_ring_capacity(48_000, 4), 192_000); // a whole second
        assert_eq!(usb_ring_capacity(8_000, 4), 65_536); // raised to the floor
    }

    /// The original's own stall window and pipeline depth, read off the audio
    /// thread itself (`libusbaudio.so`, `FUN_00105150` @ `0x5150`): four data
    /// URBs in flight, a 120 ms window that becomes 500 ms once 300 URBs have
    /// been reaped, and a thread that asks for nice −16 before it starts.
    #[test]
    fn the_stall_window_and_pipeline_depth_are_the_originals() {
        assert_eq!(PIPELINE_URBS, 4);
        assert_eq!(AUDIO_THREAD_NICE, -16);
        assert_eq!(STALL_WINDOW_MS, [120, 500]);
        assert_eq!(STALL_WINDOW_LONG_AFTER, 300);
        assert_eq!(stall_window_ms(0), 120);
        assert_eq!(stall_window_ms(299), 120);
        assert_eq!(stall_window_ms(300), 500);
        assert_eq!(stall_window_ms(u32::MAX), 500);
        assert_eq!(stall_window(0), Duration::from_millis(120));
        assert_eq!(stall_window(300), Duration::from_millis(500));
    }

    /// A track that had started and then stopped making progress is reported in
    /// the same shape as every other audio line: one plain sentence, starting
    /// with the app's own "no sound —", and no promise it can keep (the player
    /// is gone, so nothing plays on its own).
    #[test]
    fn the_stalled_line_says_what_happened() {
        let line = stalled_line();
        assert!(line.starts_with("no sound —"), "{line:?}");
        assert!(line.contains("stopped making progress"), "{line:?}");
        assert!(line.contains("press play"), "{line:?}");
        assert_eq!(line.matches("no sound —").count(), 1, "{line:?}");
        assert!(!line.contains("keep trying"), "{line:?}");
    }

    /// The streaming path against a real server on this computer: the whole
    /// point of this pass is that the player is given the track **before** the
    /// download has finished, and this measures exactly that. A WAV is served
    /// in two halves with a gap in between; the play request has to arrive
    /// during the gap, and the bytes that follow have to reach the decoder
    /// too.
    #[test]
    fn a_track_is_handed_to_the_player_before_it_has_finished_downloading() {
        use std::io::{Read, Write};
        use std::net::{Ipv4Addr, TcpListener};

        // A real WAV: 44-byte header, then silence.
        let audio: Vec<u8> = {
            let samples: Vec<u8> = vec![0u8; 8000];
            let mut wav = Vec::new();
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(36 + samples.len() as u32).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
            wav.extend_from_slice(&1u16.to_le_bytes()); // mono
            wav.extend_from_slice(&8000u32.to_le_bytes()); // 8 kHz
            wav.extend_from_slice(&8000u32.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes());
            wav.extend_from_slice(&8u16.to_le_bytes());
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&(samples.len() as u32).to_le_bytes());
            wav.extend_from_slice(&samples);
            wav
        };
        let half = audio.len() / 2;

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let served = audio.clone();
        let (second_half_tx, second_half_rx) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("a request");
            let mut req = [0u8; 1024];
            let _ = sock.read(&mut req);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                served.len()
            );
            sock.write_all(head.as_bytes()).expect("the headers");
            sock.write_all(&served[..half]).expect("the first half");
            sock.flush().expect("flushed");
            // The gap: long enough that "handed over during the gap" cannot be
            // confused with "handed over after everything".
            std::thread::sleep(Duration::from_millis(600));
            let _ = second_half_tx.send(());
            let _ = sock.write_all(&served[half..]);
            let _ = sock.flush();
        });

        let (tx, rx) = channel();
        let shared = Arc::new(Shared {
            gen: AtomicU64::new(1),
            fetching: AtomicBool::new(true),
            wanted_playing: AtomicBool::new(true),
            volume: AtomicU32::new(1.0f32.to_bits()),
            first_sound_ms: AtomicU32::new(0),
            resume_at_ms: AtomicU32::new(0),
            msg: Mutex::new(String::new()),
        });
        let asked_at = Instant::now();
        let track_id = "resonance-stream-test";

        let worker = {
            let shared = shared.clone();
            std::thread::spawn(move || {
                let url = format!("http://127.0.0.1:{port}/track.wav");
                stream_track(StreamTask {
                    url: &url,
                    tx: &tx,
                    shared: &shared,
                    gen: 1,
                    asked_at,
                    title: "a test track",
                    quality: "WAV",
                    track_id,
                    format: 6,
                })
            })
        };

        // The hand-over, while the server is still holding the second half.
        let (stream, label) = match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Cmd::Play { stream, label, .. }) => (stream, label),
            Ok(_) => panic!("the audio thread was sent something other than a track"),
            Err(e) => panic!("the track was not handed over in time: {e}"),
        };
        assert!(
            second_half_rx.try_recv().is_err(),
            "the play request waited for the whole download"
        );
        assert!(label.contains("a test track"), "{label}");
        // The CDN's own Content-Length is what the decoder is told, so its
        // length probe is answered before the last byte arrives.
        assert_eq!(stream.length(), Some(audio.len() as u64));

        let mut reader = stream.clone();
        let arrived_early = stream.arrived();
        assert!(
            arrived_early > 0 && arrived_early < audio.len(),
            "expected part of the track, got {arrived_early} of {}",
            audio.len()
        );

        // And the rest reaches the decoder as it arrives.
        let mut decoded = Vec::new();
        reader.read_to_end(&mut decoded).expect("the whole track reads");
        assert_eq!(decoded, audio);
        worker
            .join()
            .expect("the download thread ends")
            .expect("the download succeeded");
        server.join().expect("the server ends");

        // The whole track went to the song cache, so the next play of it needs
        // no signing call and no download.
        let cached = crate::cache::song_path_in(
            &crate::cache::songs_dir(),
            track_id,
            6,
        );
        assert!(cached.exists(), "{} was not written", cached.display());
        let _ = std::fs::remove_file(&cached);
    }
}
