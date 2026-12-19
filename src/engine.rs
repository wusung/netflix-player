//! Playback engine: download, CDM thread, audio decode, frame queue, audio clock, seek,
//! audio track switch. No GUI dependency.
//!
//! Threads:
//! - download x2 (video, audio): seek index (sidx, or for an HLS media playlist the
//!   `EXTINF` times; one HLS segment is one fragment, D1-HLS) + HTTP Range from one fragment ->
//!   moof+mdat fragments -> `sync_channel(FRAG_CHAN)` each. On a network error: 3 retries
//!   (1, 2, 4 s), reconnecting with Range at the byte reached; then the recoverable
//!   network error state (`View::net_error`). A dropped connection (early end, reset)
//!   first reconnects at once. The count starts again after each complete fragment.
//! - CDM: the only `Cdm` (one license). Video goes through `DecryptAndDecodeFrame`, audio
//!   through `Decrypt`. Audio goes first while the PCM queue holds less than 0.5 s.
//!   Frames -> `sync_channel(FRAME_CHAN)` -> `View`. Decrypted AAC -> audio decode thread.
//!   It stays up at the end of the streams (a seek can start them again) and leaves only
//!   on `stop` or a fatal error.
//! - audio decode: AAC -> playback speed (`atempo::Stretch`, UX-SPEED; nothing at 1x) ->
//!   `Pcm::push_at` (blocks at 1 s of PCM: back-pressure).
//!
//! Generations: a seek raises the video and the audio generation, an audio track switch
//! only the audio one (`Shared::req`). Every message (fragment, AU, frame, PCM) carries its
//! generation; the next stage drops the ones of an older generation. So a seek never waits
//! for old data, and of several quick seeks only the last one takes effect.
//!
//! The GUI owns the `View` and calls `View::tick` on each repaint. The audio clock is the
//! master clock, in media time (pts seconds); without audio, after the audio ends, or
//! when cpal stops calling back for 500 ms, the system monotonic clock goes on from the
//! current value. `View::pause` stops the clock. At the end of both streams `View::ended`
//! is true and the last frame stays; `tick` keeps returning a wait (the program does not end).
//! `Engine::finish` stops every thread and joins the CDM thread after it dropped the `Cdm`
//! (DEF-EXIT-SEGV). Call it before main returns.
//!
//! Seek, plan A (G6-SEEK-FIX2, lead decision 64): when the title has a lower-resolution
//! video file (`Source::video_alternates`, the height nearest 480p), the first video
//! fragment after a seek comes from it (fewer bytes before the first frame), then the main
//! file goes on at the next fragment. Both files go through the same CDM path
//! (`DecryptAndDecodeFrame`); a clear file for an encrypted title is never used (decision
//! 54). Without a usable key for it in the license: `seek lowres=off reason=nokey`, seeks
//! use the main file. Each seek logs `seek lowres=on|off`, the switch back logs its time.
//! Seek while paused with plan A (G6-SEEK-NFLOW): once the low-resolution frame is shown,
//! the View starts one more video generation at the same target that uses only the main
//! file (`Req::main_only_g`, `reason=refine`); its first frame replaces the shown one
//! (`seek refine generation N`). The audio generation stays, so its PCM is kept.
//! Plan C: a seek interrupts the old generation's request while it waits for the response
//! headers (`open_interruptible`), not only between reads.
//!
//! Clear titles (UX-TRAILER-BTN, lead decisions 59 supplements 3, 4, 119, 126): when the source's
//! `LicenseProvider::clear_manifest` is true, its PSSH is empty and the init segments of the video
//! and the first audio track have no `tenc`, `pssh`, `encv` or `enca` (`trailer::decide`), the
//! decode thread uses libav (`Libav`) instead of the CDM: no CDM, no license, no release. Frames
//! and PCM stay in this process. An encrypted init segment met later stops the play (no other
//! path). Any signal: the CDM path as above. Other sources (`clear_manifest` false) are not
//! checked and print no new line.
//!
//! `NFVIEW_SEEK_TRACE=1`: one `[seek-trace]` line on stderr per seek, the time of each step
//! from the call (`SeekTrace`, TD-SEEK-LATENCY). Unset: no output, no time taken.

use crate::atempo::{Stretch, RESPEED_KEEP_FRAMES};
use crate::audio::{AacDecoder, AudioOut, Pcm, Respeed, OUT_RATE};
use crate::netinject::{self, Scope};
use crate::hls;
use crate::seek_index::{self, Fragment, SegIndex};
use crate::nfsource::{LicenseProvider, Source, Track};
use crate::testcontent;
use crate::{cdm, mp4};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Decoded frames in the channel. The CDM thread holds one more (`pending`) and the `View`
/// one more (`next`), so at most 8 decoded frames exist (REQ-PLAY-103).
const FRAME_CHAN: usize = 6;
/// Downloaded fragments waiting for the CDM thread, per stream.
const FRAG_CHAN: usize = 2;
/// Decrypted AAC access units waiting for the audio decoder (about 0.3 s).
const AU_CHAN: usize = 16;
/// The CDM thread serves audio first while less than this much PCM is queued.
const AUDIO_LOW_FRAMES: usize = OUT_RATE as usize / 2;
/// After a seek the clock starts once this much PCM is queued (or the audio has ended).
const SEEK_AUDIO_FRAMES: usize = OUT_RATE as usize / 4;
/// Wait this long after the first frame before the clock starts, so the queues fill.
const PREBUFFER: Duration = Duration::from_millis(500);
/// Start anyway after this long, even if the PCM queue is not full enough.
const PREBUFFER_MAX: Duration = Duration::from_secs(3);
/// Errors in the first second of play (after the start or a seek) are kept out of the
/// sync statistics.
const STARTUP_US: i64 = 1_000_000;
/// A sync check point is printed every 5 s of play, from 5 s.
const CHECKPOINT_US: i64 = 5_000_000;
/// Stop after this many video fragments in a row fail to decode (REQ-PLAY-083).
const FAIL_LIMIT: u32 = 3;
const UNSET: i64 = i64::MIN;
/// Repaint wait returned by `View::tick` while paused or ended: nothing changes until input.
const PAUSED_WAIT: Duration = Duration::from_secs(3600);
/// Download retries after a network error, and the wait before each (REQ-PLAY-081).
const RETRY_WAITS: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)];
/// Largest fragment size taken from a sidx; a larger one is corrupt data (no allocation).
const MAX_FRAG_BYTES: usize = 64 << 20;
/// No cpal callback for this long while playing: go on with the monotonic clock.
const NO_CALLBACK: Duration = Duration::from_millis(500);
/// A seek or track switch report collects the sync errors of this much play.
const EVENT_SYNC_US: i64 = 2_000_000;
/// A track switch asks the new track from this far after the clock (the expected time to
/// get it ready), but not after the end of the old PCM (TD-AUDIO-SWITCH-GAP).
const SWITCH_LEAD_US: i64 = 1_000_000;
/// The next frame is this late (clock past the last shown frame) and not decoded yet: stop
/// the clock until frames are there again (rebuffering), instead of playing audio ahead
/// of the picture. Happens after a seek when the network is slower than needed.
const LATE_US: i64 = 80_000;
/// Rebuffering ends when this many decoded frames are queued (or the video has ended).
const REBUFFER_FRAMES: i64 = 4;
/// The seek target is kept this far before the end (REQ-PLAY-022).
const END_MARGIN_S: f64 = 0.5;
/// Plan A: the alternate video file nearest this height is used for the first fragment
/// after a seek (lead decision 64).
const LOWRES_HEIGHT: u32 = 480;
/// `Msg::Init` track of the video stream: the main file, or the low-resolution one.
const V_MAIN: usize = 0;
const V_LOW: usize = 1;
/// How often a download thread waiting for response headers checks for a new request
/// (plan C).
const OPEN_POLL: Duration = Duration::from_millis(5);
/// After a seek to less than this before the end of its fragment, the request for the next
/// fragment goes out at once, beside the first one: its response time (TTFB 0.2-0.8 s) is
/// not added when the next fragment is needed early. At 716 s the audio fragment ends
/// 11 ms after the target (G6-SEEK-FIX2).
const PREOPEN_US: i64 = 1_000_000;

/// A fragment body being read.
type Body = Box<dyn Read + Send>;
/// Result of a request on its helper thread (`spawn_open`).
type Opening = Receiver<Result<Body>>;

pub struct Options {
    /// Stop after this many seconds of play.
    pub limit_secs: f64,
    /// Do not play audio; use the monotonic clock (REQ-PLAY-124).
    pub no_audio: bool,
    /// 1-based video fragment numbers whose first sample fails as a decode error.
    pub inject_decode_err: Vec<u32>,
    /// What to play and its license (`testcontent::Content::source`, `nfsource::Source::from_title`).
    pub content: Source,
}

/// Per stream index into the per-stream arrays.
const VIDEO: usize = 0;
const AUDIO: usize = 1;
const STREAM: [&str; 2] = ["video", "audio"];

/// Download thread -> CDM thread. `u64` = generation.
enum Msg {
    /// moov box of the stream; `usize` = audio track index (video: `V_MAIN`, `V_LOW`);
    /// `u32` = 1-based number of the next fragment (for the log). Also sent in the middle of
    /// a generation when an HLS segment has another init segment (DEF-DSN-MULTIMAP).
    Init(u64, Vec<u8>, usize, u32),
    Frag(u64, Frag),
    /// The last fragment of the stream was sent.
    End(u64),
}

struct Frag {
    /// 1-based fragment number in the stream.
    seq: u32,
    /// moof followed by mdat, still being downloaded when sent. An HLS segment with more
    /// than one moof sends one `Frag` per moof; they share the segment's buffer
    /// (DEF-DSN-MULTIMOOF).
    buf: Arc<FragBuf>,
    /// The moof at `buf[moof_start..moof_end]`.
    moof_start: usize,
    moof_end: usize,
    /// µs added to the presentation time of its samples: the time line of an HLS
    /// discontinuity region whose tfdt does not follow the `EXTINF` times (DEF-DSN-MULTIMAP).
    shift: i64,
}

/// Bytes of one fragment from its moof on. The download thread sends the fragment as soon
/// as the moof is in and fills the rest while the CDM thread decodes the samples already
/// there, so a seek does not wait for the whole fragment (a 4 s 1080p fragment is 2-6 MB).
struct FragBuf {
    /// Full length, zero after `have`.
    data: Mutex<Vec<u8>>,
    have: AtomicUsize,
}

impl FragBuf {
    fn new(head: &[u8], len: usize) -> Result<Self> {
        if len > MAX_FRAG_BYTES {
            bail!("fragment size {len} over the limit {MAX_FRAG_BYTES}");
        }
        if head.len() > len {
            bail!("fragment data longer than its sidx size");
        }
        let mut data = vec![0u8; len];
        data[..head.len()].copy_from_slice(head);
        Ok(FragBuf { data: Mutex::new(data), have: AtomicUsize::new(head.len()) })
    }
    fn append(&self, b: &[u8]) -> Result<()> {
        let mut d = self.data.lock().unwrap();
        let h = self.have.load(Ordering::Acquire);
        let end = h + b.len();
        if end > d.len() {
            bail!("fragment data longer than its sidx size");
        }
        d[h..end].copy_from_slice(b);
        self.have.store(end, Ordering::Release);
        Ok(())
    }
    /// Bytes `off..off+size` once they have arrived.
    fn get(&self, off: usize, size: usize) -> Option<Vec<u8>> {
        let end = off.checked_add(size)?;
        (end <= self.have.load(Ordering::Acquire)).then(|| self.data.lock().unwrap()[off..end].to_vec())
    }
    /// Bytes up to `end` have arrived.
    fn arrived(&self, end: usize) -> bool {
        end <= self.have.load(Ordering::Acquire)
    }
    fn len(&self) -> usize {
        self.data.lock().unwrap().len()
    }
}

impl Frag {
    /// Samples of this moof; their offsets are in `buf`. The trun data offsets count from
    /// the start of this moof (DEF-DSN-MULTIMOOF).
    fn samples(&self, crypto: Option<&mp4::TrackCrypto>, trex: u32) -> Result<Vec<mp4::FragSample>> {
        let d = self.buf.data.lock().unwrap();
        let mut v = mp4::fragment_samples_with(&d[self.moof_start..], self.moof_end - self.moof_start, crypto, trex)?;
        for s in &mut v {
            s.off += self.moof_start;
        }
        Ok(v)
    }
    /// The moof box (it has arrived when the `Frag` is sent).
    fn moof(&self) -> Option<Vec<u8>> {
        self.buf.get(self.moof_start, self.moof_end - self.moof_start)
    }
}

/// CDM thread -> audio decode thread.
enum AuMsg {
    /// First message of a generation: decoder config, track language, and the media time
    /// in µs before which PCM is dropped (UNSET: keep all).
    Start { g: u64, asc: Vec<u8>, lang: Arc<str>, target: i64 },
    /// AAC access unit and its pts in µs.
    Au { g: u64, au: Vec<u8>, pts: i64 },
    End(u64),
}

/// CDM thread -> View.
enum VOut {
    Frame(u64, cdm::VideoFrame),
    /// The last frame of this generation was sent.
    End(u64),
}

#[derive(Default)]
struct GuiStats {
    shown: u64,
    dropped: u64,
    first: Option<Instant>,
    last: Option<Instant>,
    /// `frame pts - clock` in ms for each shown frame after start-up.
    errs: Vec<f64>,
    startup_max: f64,
    checkpoints: u32,
    checkpoint_max: f64,
    /// Monotonic mode: largest |play time - wall time| at the check points, in s.
    mono_diff_max: f64,
}

/// What the streams should play now. Written by the View, read by the download and CDM
/// threads.
struct Req {
    /// Generation per stream (VIDEO, AUDIO).
    g: [u64; 2],
    /// Media time in µs to start from, per stream; UNSET = from the first fragment, keep all.
    target: [i64; 2],
    /// Audio track index into `Source::audio`.
    track: usize,
    /// When the last seek was asked (the plan A switch-back log).
    seek_at: Option<Instant>,
    /// Video generation that must not use plan A (the main-file frame of a seek while
    /// paused, `View::refine`). 0: none (generation 0 never seeks).
    main_only_g: u64,
}

/// Plan A state (`Shared::lowres`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lowres {
    /// Until the CDM thread has checked the keys of the license.
    Wait,
    On,
    /// Not used; the reason is logged with each seek.
    Off(&'static str),
}

struct Shared {
    stop: AtomicBool,
    /// Ctrl-C / SIGTERM (`Stopper::stop`): the View ends playback so the window closes.
    interrupted: AtomicBool,
    /// The license request runs on the CDM thread (`licensed`).
    licensing: AtomicBool,
    /// The View found no frame; the CDM thread wakes it on the next send.
    starved: AtomicBool,
    waker: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// Fatal error: playback stopped.
    error: Mutex<Option<String>>,
    /// Recoverable network error: the downloads wait for a new request (`View::pause(false)`).
    net_error: Mutex<Option<String>>,
    req: Mutex<Req>,
    /// Wakes download threads waiting for a new request (and `stop`).
    req_cv: Condvar,
    audio_origin_us: AtomicI64,
    /// Audio generation whose last PCM has been pushed (u64::MAX: none).
    audio_end_gen: AtomicU64,
    /// Movie duration in µs (mvhd, or mehd for fragmented files; else the sidx sum).
    duration_us: AtomicI64,
    /// Decoded frames alive: CDM `pending` + channel + View `next`.
    frames_q: AtomicI64,
    frames_q_max: AtomicI64,
    /// Messages in each download channel. The CDM thread receives under this lock,
    /// so the count never exceeds the channel's real length.
    frag_q: [Mutex<i64>; 2],
    frag_q_max: [AtomicI64; 2],
    nonmono: AtomicU64,
    decode_errors: AtomicU64,
    gui: Mutex<GuiStats>,
    /// `NFVIEW_SEEK_TRACE=1` only; None: no time is taken.
    trace: Option<SeekTrace>,
    lowres: Mutex<Lowres>,
    /// Last video generation whose first fragment came from the low-resolution file
    /// (u64::MAX: none). Set by the download thread before it sends that fragment.
    lowres_g: AtomicU64,
    /// Per stream: end in µs (presentation time) of the last fragment that the download
    /// thread has received in full and sent on, packed with its generation like a
    /// `SeekTrace` slot (`buffer_pack`). u64::MAX: none. PLAY-BUFFER-BAR.
    buffered: [AtomicU64; 2],
}

/// `Shared::buffered` value: generation `g` in the high 24 bits, `end_us` (0 or more, at
/// most `TR_LOW`) in the low 40 bits.
/// Only the low 24 bits of the generation are kept, so generation `g + 2^24` reads the value
/// of `g` (known and accepted, `buffered_pack_generation_wraps`). It does not show an old
/// position in practice: each stream has one download thread, which runs the jobs in
/// generation order, so a value lives only until the next complete fragment. To be read
/// after a wrap, a value must stay through 16,777,216 generation changes in a row without
/// any fragment completed in between.
fn buffer_pack(g: u64, end_us: i64) -> u64 {
    (g & (u64::MAX >> TR_GEN_SHIFT)) << TR_GEN_SHIFT | (end_us.max(0) as u64).min(TR_LOW)
}

/// The end in µs of a `buffer_pack` value when it is of generation `g`.
fn buffer_unpack(v: u64, g: u64) -> Option<i64> {
    (v != u64::MAX && v >> TR_GEN_SHIFT == g & (u64::MAX >> TR_GEN_SHIFT)).then_some((v & TR_LOW) as i64)
}

/// Buffered-to time in µs (PLAY-BUFFER-BAR, lead decision 1): the smaller of the video and
/// the audio end. `audio` None: no audio stream, the video end only. None while a stream has
/// no data of its current generation.
fn buffered_min(video: Option<i64>, audio: Option<Option<i64>>) -> Option<i64> {
    let v = video?;
    match audio {
        None => Some(v),
        Some(a) => Some(v.min(a?)),
    }
}

/// Rows of `SeekTrace` (VIDEO and AUDIO are the download, CDM and decode steps).
const TR_VIEW: usize = 2;
/// Steps of the VIDEO and AUDIO rows, in the order a seek goes through them.
const TR_LOCATE: usize = 0;
const TR_REQ: usize = 1;
const TR_TTFB: usize = 2;
const TR_MOOF: usize = 3;
const TR_CDM: usize = 4;
const TR_FRAG: usize = 5;
/// Video: first frame at the target decoded. Audio: first PCM pushed.
const TR_OUT: usize = 6;
/// Value, not a time: size in bytes of the first fragment.
const TR_BYTES: usize = 7;
/// Value: video samples given to the decoder in this generation when the first frame at the
/// target came out (the decoder's output delay, in samples).
const TR_FED: usize = 8;
/// Video: the decode call of the sample that gave the first frame at the target started.
const TR_DEC: usize = 9;
/// Steps of the TR_VIEW row.
const TR_SHOWN: usize = 0;
const TR_READY: usize = 1;
const TR_START: usize = 2;
const TR_GEN_SHIFT: u32 = 40;
const TR_LOW: u64 = (1 << TR_GEN_SHIFT) - 1;

/// Seek timing trace (TD-SEEK-LATENCY, `docs/perf/seek.md`). Each slot holds one value per
/// generation: the generation in the high 24 bits and the value (µs since `epoch`, or a
/// byte count) in the low 40 bits. The first write of a generation wins; a late write of an
/// old generation never passes for the current one. No lock.
struct SeekTrace {
    epoch: Instant,
    slots: [[AtomicU64; 10]; 3],
}

impl SeekTrace {
    fn from_env() -> Option<Self> {
        std::env::var("NFVIEW_SEEK_TRACE").is_ok_and(|v| v == "1").then(|| SeekTrace {
            epoch: Instant::now(),
            slots: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU64::new(u64::MAX))),
        })
    }
    fn put(&self, row: usize, step: usize, g: u64, v: u64) {
        let tag = g & (u64::MAX >> TR_GEN_SHIFT);
        let new = tag << TR_GEN_SHIFT | v.min(TR_LOW);
        let _ = self.slots[row][step].try_update(Ordering::Relaxed, Ordering::Relaxed, |old| (old >> TR_GEN_SHIFT != tag).then_some(new));
    }
    fn us(&self, at: Instant) -> u64 {
        at.saturating_duration_since(self.epoch).as_micros() as u64
    }
    fn mark(&self, row: usize, step: usize, g: u64) {
        self.put(row, step, g, self.us(Instant::now()));
    }
    fn get(&self, row: usize, step: usize, g: u64) -> Option<u64> {
        let v = self.slots[row][step].load(Ordering::Relaxed);
        (v >> TR_GEN_SHIFT == g & (u64::MAX >> TR_GEN_SHIFT)).then_some(v & TR_LOW)
    }
    /// One `[seek-trace]` line: each step in ms from the seek call (`-`: not reached).
    fn line(&self, ev: &Event, end: &str) -> String {
        let t0 = self.us(ev.called);
        let ms = |row: usize, step: usize, g: u64| match self.get(row, step, g) {
            Some(us) => format!("{:.1}", us.saturating_sub(t0) as f64 / 1000.0),
            None => "-".into(),
        };
        let mut s = format!("[seek-trace] target={:.3}", ev.r.clamped);
        for (row, p) in [(VIDEO, "v"), (AUDIO, "a")] {
            let g = ev.g[row];
            for (step, name) in [(TR_LOCATE, "locate"), (TR_REQ, "req"), (TR_TTFB, "ttfb"), (TR_MOOF, "moof"), (TR_CDM, "cdm"), (TR_FRAG, "frag")] {
                s += &format!(" {p}_{name}={}", ms(row, step, g));
            }
            if row == VIDEO {
                s += &format!(" v_dec={}", ms(row, TR_DEC, g));
            }
            s += &format!(" {p}_{}={}", if row == VIDEO { "frame" } else { "pcm" }, ms(row, TR_OUT, g));
            s += &format!(" {p}_bytes={}", self.get(row, TR_BYTES, g).map_or("-".into(), |b| b.to_string()));
            if row == VIDEO {
                s += &format!(" v_fed={}", self.get(row, TR_FED, g).map_or("-".into(), |b| b.to_string()));
            }
        }
        let g = ev.g[VIDEO];
        s += &format!(" shown={} ready={} start={}", ms(TR_VIEW, TR_SHOWN, g), ms(TR_VIEW, TR_READY, g), ms(TR_VIEW, TR_START, g));
        s += &format!(" resume={}{end}", ev.r.resume_ms.map_or("-".into(), |m| format!("{m:.1}")));
        s
    }
}

impl Shared {
    /// Trace mark (`SeekTrace::mark`); nothing without `NFVIEW_SEEK_TRACE=1`.
    fn trace(&self, row: usize, step: usize, g: u64) {
        if let Some(t) = &self.trace {
            t.mark(row, step, g);
        }
    }

    fn new(duration_us: i64) -> Self {
        Shared {
            stop: AtomicBool::new(false),
            interrupted: AtomicBool::new(false),
            licensing: AtomicBool::new(false),
            starved: AtomicBool::new(false),
            waker: Mutex::new(None),
            error: Mutex::new(None),
            net_error: Mutex::new(None),
            req: Mutex::new(Req { g: [0, 0], target: [UNSET, UNSET], track: 0, seek_at: None, main_only_g: 0 }),
            req_cv: Condvar::new(),
            audio_origin_us: AtomicI64::new(UNSET),
            audio_end_gen: AtomicU64::new(u64::MAX),
            duration_us: AtomicI64::new(duration_us),
            frames_q: AtomicI64::new(0),
            frames_q_max: AtomicI64::new(0),
            frag_q: [Mutex::new(0), Mutex::new(0)],
            frag_q_max: [AtomicI64::new(0), AtomicI64::new(0)],
            nonmono: AtomicU64::new(0),
            decode_errors: AtomicU64::new(0),
            gui: Mutex::new(GuiStats::default()),
            trace: None,
            lowres: Mutex::new(Lowres::Off("notrack")),
            lowres_g: AtomicU64::new(u64::MAX),
            buffered: [AtomicU64::new(u64::MAX), AtomicU64::new(u64::MAX)],
        }
    }
    fn wake(&self) {
        if let Some(w) = &*self.waker.lock().unwrap() {
            w();
        }
    }
    /// Record the first error (in Chinese, shown to the user) and wake the GUI.
    /// Errors after `stop` are side effects of the shutdown and are ignored.
    fn fail(&self, msg: String) {
        if self.stop.load(Ordering::SeqCst) {
            return;
        }
        eprintln!("[engine] {msg}");
        self.error.lock().unwrap().get_or_insert(msg);
        self.wake();
    }
    fn failed(&self) -> bool {
        self.error.lock().unwrap().is_some()
    }
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
    /// (generation, target µs) of stream `i`, and the audio track.
    fn request(&self, i: usize) -> (u64, i64, usize) {
        let r = self.req.lock().unwrap();
        (r.g[i], r.target[i], r.track)
    }
    fn current_gen(&self, i: usize) -> u64 {
        self.req.lock().unwrap().g[i]
    }
    /// Wait until the generation of stream `i` is no longer `g`, `stop`, or `timeout`.
    /// True when the generation changed or `stop` is set.
    fn wait_change(&self, i: usize, g: u64, timeout: Option<Duration>) -> bool {
        let end = timeout.map(|t| Instant::now() + t);
        let mut r = self.req.lock().unwrap();
        loop {
            if r.g[i] != g || self.stopped() {
                return true;
            }
            let left = match end {
                Some(e) => match e.checked_duration_since(Instant::now()) {
                    Some(d) if !d.is_zero() => d,
                    _ => return false,
                },
                None => Duration::from_millis(100),
            };
            r = self.req_cv.wait_timeout(r, left.min(Duration::from_millis(100))).unwrap().0;
        }
    }
    /// A decoded frame came out of the decoder (it is in `pending` now).
    fn frame_decoded(&self) {
        let n = self.frames_q.fetch_add(1, Ordering::SeqCst) + 1;
        self.frames_q_max.fetch_max(n, Ordering::Relaxed);
    }
    fn frame_sent(&self) {
        if self.starved.swap(false, Ordering::SeqCst) {
            self.wake();
        }
    }
    /// Stream `i` has every sample up to `end_us` of generation `g` (`View::buffered_end`).
    /// Wakes the GUI, so the progress bar shows it also while paused.
    fn set_buffered(&self, i: usize, g: u64, end_us: i64) {
        self.buffered[i].store(buffer_pack(g, end_us), Ordering::Release);
        self.wake();
    }
    fn buffered_us(&self, i: usize, g: u64) -> Option<i64> {
        buffer_unpack(self.buffered[i].load(Ordering::Acquire), g)
    }
    fn frag_sent(&self, i: usize) {
        let mut n = self.frag_q[i].lock().unwrap();
        *n += 1;
        self.frag_q_max[i].fetch_max(*n, Ordering::Relaxed);
    }
    fn frag_recv(&self, i: usize, rx: &Receiver<Msg>) -> Result<Msg, TryRecvError> {
        let mut n = self.frag_q[i].lock().unwrap();
        let r = rx.try_recv();
        if r.is_ok() {
            *n -= 1;
        }
        r
    }
}

/// Init segment (moov box only) and seek index of one stream: a file with a sidx, or an HLS
/// media playlist (third field). A fragment `size` of 0 means an HLS segment without a byte
/// range: its size comes from the response (`open_frag`).
type Indexed = Arc<(Vec<u8>, SegIndex, Option<HlsSegs>)>;

/// The segments of an HLS media playlist: fragment `i` of the index is segment `i`.
struct HlsSegs {
    segs: Vec<hls::Segment>,
    /// The init segments: `Segment::map` is the index (DEF-DSN-MULTIMAP).
    maps: Vec<HlsMap>,
}

/// One `EXT-X-MAP` init segment of an HLS media playlist.
struct HlsMap {
    /// Its moov box.
    moov: Vec<u8>,
    /// Media timescale of the track (mdhd), for the tfdt of its segments.
    timescale: u32,
    /// Edit list origin in µs (`mp4::EditList::origin_us`).
    origin: i64,
}

impl HlsMap {
    fn new(moov: Vec<u8>) -> Self {
        let timescale = match mp4::video_info(&moov) {
            Ok(v) => v.timescale,
            Err(_) => mp4::audio_info(&moov).map_or(0, |a| a.timescale),
        };
        let origin = mp4::edit_list(&moov).ok().flatten().map_or(0, |e| e.origin_us);
        HlsMap { moov, timescale, origin }
    }
}

impl HlsSegs {
    /// Index into `maps` of segment `i` (every segment has one, `load_hls`).
    fn map_of(&self, i: usize) -> usize {
        self.segs.get(i).and_then(|s| s.map).unwrap_or(0)
    }
    /// Discontinuity region of segment `i`: the number of `EXT-X-DISCONTINUITY` tags up to it.
    fn region(&self, i: usize) -> usize {
        self.segs.iter().take(i + 1).filter(|s| s.discontinuity).count()
    }
}

/// Largest init segment read (bytes).
const MAX_INIT_BYTES: u64 = 4 << 20;
/// Most `EXT-X-MAP` init segments read for one HLS media playlist.
const MAX_INITS: usize = 16;
/// A discontinuity region whose time differs from the `EXTINF` times by less than this
/// keeps its sample times (rounding of `EXTINF`, DEF-DSN-MULTIMAP).
const SHIFT_MIN_US: i64 = 500_000;

/// The track is an HLS media playlist (the URL path ends in `.m3u8`). The path as it is,
/// not the masked one for the log (PR #211 review 2).
fn is_hls(url: &str) -> bool {
    seek_index::url_path(url).to_ascii_lowercase().ends_with(".m3u8")
}

/// Read the init segment and sidx of `url` (two Range requests at most), or for an HLS media
/// playlist the playlist and its init segment (`load_hls`).
/// The libav path for `content` (`trailer::decide`): only when its license provider says the
/// manifest has no encryption signal, its PSSH is empty, and the init segments of the video
/// (`video`) and the first audio track (`audio`) have none either. A provider that says clear
/// with a signal in an init segment: the CDM path, one log line (lead decision 126).
fn clear_path(content: &Source, video: &[u8], audio: &[u8]) -> bool {
    if !content.license.clear_manifest() {
        return false;
    }
    let (path, sig) = crate::trailer::decide(content.pssh.is_empty(), &[video, audio]);
    match path {
        crate::trailer::Path::Clear => eprintln!("[engine] {}: no encryption signal in the manifest and the init segments: video through libav, no license", content.name),
        crate::trailer::Path::Encrypted => eprintln!(
            "[engine] {}: the manifest has no encryption signal but {}: CDM path",
            content.name,
            if sig.init() { format!("the init segment has {}", sig.init_names()) } else { "a PSSH was given".into() }
        ),
    }
    path == crate::trailer::Path::Clear
}

fn load_index(t: &Track) -> Result<Indexed> {
    let url = t.url.as_str();
    netinject::check(Scope::Media)?;
    if is_hls(url) {
        return load_hls(url);
    }
    let (init, index) = seek_index::load(&testcontent::agent(), url, t.sidx)?;
    Ok(Arc::new((moov_of(&init, url)?, index, None)))
}

/// The moov box of the init segment `init` of `url`.
fn moov_of(init: &[u8], url: &str) -> Result<Vec<u8>> {
    let top = boxes(init, 0, init.len())?;
    let &(_, s, e) = top.iter().find(|(t, _, _)| t == b"moov").ok_or_else(|| anyhow!("{}: no moov in the init segment", seek_index::url_for_log(url)))?;
    Ok(init[s..e].to_vec())
}

/// HLS (D1-HLS, REQ-DSN-023): read the media playlist at `url` and its `EXT-X-MAP` init
/// segments (one or more: a title made of parts, each with its own init segment after an
/// `EXT-X-DISCONTINUITY`, DEF-DSN-MULTIMAP). The seek index comes from the `EXTINF` times
/// (`hls_fragments`), so a seek starts at a segment start. A key set this player does not
/// support, or key sets of both cenc and cbcs, is an error (REQ-DSN-022). `Indexed.0` is the
/// moov of the first segment.
fn load_hls(url: &str) -> Result<Indexed> {
    load_hls_with(&testcontent::agent(), url)
}

fn load_hls_with(agent: &ureq::Agent, url: &str) -> Result<Indexed> {
    let p = hls::parse_media(&hls::fetch_text(agent, url)?, url).with_context(|| format!("media playlist {}", seek_index::url_for_log(url)))?;
    if let hls::Protection::Unsupported(r) = hls::combine(p.key_sets.iter().map(|s| hls::key_set_protection(s))) {
        bail!("這部片的加密方式不支援（{r}），已停止播放。");
    }
    if p.maps.is_empty() {
        bail!("這部片的分段格式不支援（沒有 EXT-X-MAP，只支援 fMP4 分段），已停止播放。");
    }
    if let Some(i) = p.first_unmapped() {
        bail!("這部片的分段格式不支援（分段 {} 沒有 EXT-X-MAP，TS 分段不支援），已停止播放。", i + 1);
    }
    if p.maps.len() > MAX_INITS {
        bail!("這部片的分段格式不支援（{} 個 EXT-X-MAP，上限 {MAX_INITS}），已停止播放。", p.maps.len());
    }
    let mut maps = Vec::with_capacity(p.maps.len());
    let mut bytes = 0;
    for map in &p.maps {
        let init = read_init(agent, map)?;
        bytes += init.len();
        maps.push(HlsMap::new(moov_of(&init, &map.uri)?));
    }
    let first = &maps[p.segments[0].map.unwrap_or(0)];
    let fragments = hls_fragments(&p, first.origin)?;
    let ranged = p.segments.iter().filter(|s| s.range.is_some()).count();
    let stream = if mp4::video_info(&first.moov).is_ok() { "video" } else { "audio" };
    eprintln!(
        "[engine] hls {}: {} segments ({} with EXT-X-BYTERANGE, {} after EXT-X-DISCONTINUITY), {:.3}s, {} init segments {} bytes",
        seek_index::url_for_log(url).rsplit('/').next().unwrap_or(""),
        p.segments.len(),
        ranged,
        p.segments.iter().filter(|s| s.discontinuity).count(),
        p.duration(),
        maps.len(),
        bytes
    );
    // Structure of the parts, without URL, key id or PSSH (triage 4.6).
    for l in p.map_summary() {
        eprintln!("[engine] hls {stream} {l}");
    }
    let moov = first.moov.clone();
    Ok(Arc::new((moov, SegIndex { timescale: 1_000_000, fragments }, Some(HlsSegs { segs: p.segments, maps }))))
}

/// The bytes of one `EXT-X-MAP` init segment (at most `MAX_INIT_BYTES`).
fn read_init(agent: &ureq::Agent, map: &hls::ByteRef) -> Result<Vec<u8>> {
    let size = map.range.map_or(0, |r| r.len);
    if size > MAX_INIT_BYTES {
        bail!("{}: init segment of {size} bytes", seek_index::url_for_log(&map.uri));
    }
    let mut body: Body = match map.range {
        Some(r) => Box::new(open_range(agent, &map.uri, r.offset, r.len, 0)?),
        None => open_whole(agent, &map.uri)?.0,
    };
    let mut v = Vec::new();
    body.by_ref().take(MAX_INIT_BYTES + 1).read_to_end(&mut v).map_err(|e| anyhow!("{} (init segment)", seek_index::read_error(&e)))?;
    if v.len() as u64 > MAX_INIT_BYTES {
        bail!("{}: init segment larger than {MAX_INIT_BYTES} bytes", seek_index::url_for_log(&map.uri));
    }
    Ok(v)
}

/// Seek index of an HLS media playlist, in µs of media time: segment `k` starts at the sum
/// of the `EXTINF` durations before it plus the edit list origin `origin` (so the time line
/// goes on across `EXT-X-DISCONTINUITY`). Offset and size are the `EXT-X-BYTERANGE`, else 0
/// (size from the response).
fn hls_fragments(p: &hls::MediaPlaylist, origin: i64) -> Result<Vec<Fragment>> {
    let us = |t: f64| (t * 1e6).round() as i64;
    p.segments
        .iter()
        .map(|s| {
            let size = match s.range {
                Some(r) => u32::try_from(r.len).map_err(|_| anyhow!("segment byte range of {} bytes", r.len))?,
                None => 0,
            };
            let start = us(s.start);
            Ok(Fragment { start: start + origin, dur: us(s.start + s.duration) - start, offset: s.range.map_or(0, |r| r.offset), size })
        })
        .collect()
}

/// `size` bytes from `offset` of `url`, from byte `from` of that range (one Range request).
fn open_range(agent: &ureq::Agent, url: &str, offset: u64, size: u64, from: u64) -> Result<impl Read + Send + use<>> {
    let size = u32::try_from(size).map_err(|_| anyhow!("range of {size} bytes"))?;
    let one = SegIndex { timescale: 1, fragments: vec![Fragment { start: 0, dur: 0, offset, size }] };
    seek_index::open_fragment(agent, url, &one, 0, from)
}

/// GET a whole file (an HLS segment without a byte range): its body and Content-Length.
fn open_whole(agent: &ureq::Agent, url: &str) -> Result<(Body, usize)> {
    let r = agent.get(url).call().map_err(|e| seek_index::http_error(e).context(format!("GET {}", seek_index::url_for_log(url))))?;
    let len = r.header("Content-Length").and_then(|l| l.trim().parse::<usize>().ok()).filter(|l| *l > 0);
    let len = len.ok_or_else(|| anyhow!("GET {}: no Content-Length", seek_index::url_for_log(url)))?;
    Ok((Box::new(r.into_reader()), len))
}

/// Open fragment `i` of `ix` (the stream at `url`) from byte `pos`. `size`: its byte size;
/// 0 only for an HLS segment without a byte range at `pos` 0, then the size comes from the
/// response. Returns the body and the size. HLS segment requests are logged.
fn open_frag(agent: &ureq::Agent, url: &str, ix: &Indexed, i: usize, pos: u64, size: usize, idx: usize) -> Result<(Body, usize)> {
    let f = ix.1.fragments.get(i).ok_or_else(|| anyhow!("fragment {i} out of range ({})", ix.1.fragments.len()))?;
    let furl = match &ix.2 {
        Some(h) => h.segs.get(i).ok_or_else(|| anyhow!("segment {i} out of range"))?.uri.as_str(),
        None => url,
    };
    if ix.2.is_some() {
        let start = (f.start - ix.1.fragments[0].start) as f64 / 1e6;
        let how = if size == 0 { "GET whole file".to_string() } else { format!("Range bytes={}-{}", f.offset + pos, f.offset + size as u64 - 1) };
        eprintln!("[engine] hls {} segment {} start {start:.3}s: {how}", STREAM[idx], i + 1);
    }
    if size == 0 {
        if pos != 0 {
            bail!("segment {}: size unknown at byte {pos}", i + 1);
        }
        return open_whole(agent, furl);
    }
    Ok((Box::new(open_range(agent, furl, f.offset, size as u64, pos)?), size))
}

/// Plan A, the index of the alternate video in `heights` for the first fragment after a
/// seek: the height nearest `LOWRES_HEIGHT` below `main` (the lower one on a tie). None: no
/// lower alternate, plan A is off.
fn pick_lowres(main: u32, heights: &[u32]) -> Option<usize> {
    heights.iter().enumerate().filter(|(_, h)| **h < main).min_by_key(|(_, h)| (h.abs_diff(LOWRES_HEIGHT), **h)).map(|(i, _)| i)
}

/// Plan A: the low-resolution file may stand in for the main one only when it is lower and
/// encrypted the same way (an encrypted title never uses a clear file, decision 54).
/// `Err(reason)` for the `seek lowres=off` log.
fn lowres_check(main: &mp4::VideoInfo, low: &mp4::VideoInfo) -> Result<(), &'static str> {
    if low.height >= main.height {
        return Err("notlower");
    }
    match (&main.crypto, &low.crypto) {
        (Some(m), Some(l)) if m.scheme == l.scheme => Ok(()),
        (None, None) => Ok(()),
        (Some(_), None) => Err("clear"),
        _ => Err("scheme"),
    }
}

/// Plan A at the start: the low-resolution file, its index and key id (None: clear), or
/// why plan A is off. Logs the result.
fn lowres_start(main_moov: &[u8], low: Option<(Track, Result<Indexed>)>) -> Result<(Track, Indexed, Option<[u8; 16]>), &'static str> {
    let r = (|| {
        let Some((t, ix)) = low else { return Err("notrack") };
        let ix = ix.map_err(|e| {
            eprintln!("[engine] seek lowres: index of the alternate file failed: {e:#}");
            "index"
        })?;
        let (main, lo) = match (mp4::video_info(main_moov), mp4::video_info(&ix.0)) {
            (Ok(m), Ok(l)) => (m, l),
            _ => return Err("info"),
        };
        lowres_check(&main, &lo)?;
        eprintln!("[engine] seek lowres: {}x{} file for the first fragment after a seek (main {}x{}); key check after the license", lo.width, lo.height, main.width, main.height);
        Ok((t, ix, lo.crypto.map(|c| c.kid)))
    })();
    if let Err(reason) = r {
        eprintln!("[engine] seek lowres=off reason={reason}");
    }
    r
}

/// Plan A after the license: on when the low-resolution file is clear (only for a clear
/// title, `lowres_check`) or the CDM reports its key usable; else off, `nokey`.
fn lowres_after_license(keys: &[(Vec<u8>, u32)], kid: Option<[u8; 16]>) -> Lowres {
    match kid {
        None => Lowres::On,
        Some(k) if keys.iter().any(|(id, st)| id[..] == k[..] && *st == cdm::KEY_USABLE) => Lowres::On,
        Some(_) => Lowres::Off("nokey"),
    }
}

/// Owner of the playback threads. Keep it in main; give the `View` to the GUI.
pub struct Engine {
    sh: Arc<Shared>,
    /// CDM thread first: it is joined first.
    threads: Vec<(&'static str, JoinHandle<()>)>,
    audio: Option<AudioOut>,
}

impl Engine {
    pub fn start(opts: Options) -> Result<(Engine, View)> {
        let content = opts.content;
        // Plan A: the alternate video file nearest 480p (its height is checked below).
        let heights: Vec<u32> = content.video_alternates.iter().map(|a| a.0).collect();
        let alt = pick_lowres(u32::MAX, &heights).map(|i| content.video_alternates[i].1.clone());
        // Seek indexes of the video, the first audio track and the alternate, in parallel.
        let (vidx, aidx, lidx) = std::thread::scope(|s| {
            let join = |h: std::thread::ScopedJoinHandle<'_, Result<Indexed>>| h.join().unwrap_or_else(|_| Err(anyhow!("index thread panicked")));
            let a = s.spawn(|| load_index(&content.audio[0].track));
            let l = alt.as_ref().map(|t| s.spawn(move || load_index(t)));
            let v = load_index(&content.video);
            (v, join(a), l.map(join))
        });
        let (vidx, aidx) = (vidx?, aidx?);
        let clear = clear_path(&content, &vidx.0, &aidx.0);
        let low = lowres_start(&vidx.0, alt.zip(lidx));
        // Display size (DEF-SEEK-SHRINK): the main file's size, so a low-resolution picture
        // after a seek is drawn in the same rectangle. Only with plan A: without an alternate
        // file every picture has the main size already (HLS titles keep the size of each
        // picture, their first part may differ, DEF-DSN-MULTIMAP).
        let display = low.as_ref().ok().and_then(|_| mp4::video_info(&vidx.0).ok()).map(|v| (v.width, v.height));
        // HLS: the playlist's length (the first part's mvhd may be an intro, DEF-DSN-MULTIMAP).
        let index_us = (vidx.1.duration_secs() * 1e6) as i64;
        let duration = if vidx.2.is_some() { index_us } else { movie_duration_us(&vidx.0).unwrap_or(index_us) };
        eprintln!(
            "[engine] {}: video {} fragments, audio {} tracks ({}), duration {:.3}s",
            content.name,
            vidx.1.fragments.len(),
            content.audio.len(),
            content.audio.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(","),
            duration as f64 / 1e6
        );
        let mut shared = Shared::new(duration);
        shared.trace = SeekTrace::from_env();
        if let Err(r) = low {
            *shared.lowres.get_mut().unwrap() = Lowres::Off(r);
        } else {
            *shared.lowres.get_mut().unwrap() = Lowres::Wait;
        }
        let sh = Arc::new(shared);
        let audio = if opts.no_audio {
            eprintln!("[engine] audio off (NFVIEW_NO_AUDIO); using the monotonic clock");
            None
        } else {
            match AudioOut::open() {
                Ok(a) => {
                    // Silent until the View starts the clock.
                    a.pcm.paused.store(true, Ordering::SeqCst);
                    Some(a)
                }
                Err(e) => {
                    eprintln!("[engine] audio output unavailable ({e:#}); using the monotonic clock");
                    None
                }
            }
        };
        let pcm = audio.as_ref().map(|a| a.pcm.clone());
        let langs: Vec<Arc<str>> = content.audio.iter().map(|t| Arc::from(t.name.as_str())).collect();

        let (ftx, frx) = mpsc::sync_channel(FRAME_CHAN);
        let (vtx, vrx) = mpsc::sync_channel(FRAG_CHAN);
        let mut threads = Vec::new();
        let mut vcache = HashMap::from([(content.video.url.clone(), vidx)]);
        let mut vurls = vec![content.video.clone()];
        // Some(key id of the low-resolution file, None when it is clear): the CDM thread
        // checks it after the license.
        let low_kid = match low {
            Ok((t, ix, kid)) => {
                vcache.insert(t.url.clone(), ix);
                vurls.push(t);
                Some(kid)
            }
            Err(_) => None,
        };
        let mut downloads = vec![spawn_download("download-video", vurls, vcache, vtx, sh.clone(), VIDEO)?];
        let (arx, autx) = match &pcm {
            Some(p) => {
                let (atx, arx) = mpsc::sync_channel(FRAG_CHAN);
                let urls = content.audio.iter().map(|t| t.track.clone()).collect();
                let acache = HashMap::from([(content.audio[0].track.url.clone(), aidx)]);
                downloads.push(spawn_download("download-audio", urls, acache, atx, sh.clone(), AUDIO)?);
                let (autx, aurx) = mpsc::sync_channel(AU_CHAN);
                let (p, s) = (p.clone(), sh.clone());
                let h = std::thread::Builder::new().name("audio-decode".into()).spawn(move || {
                    if let Err(e) = audio_decode(aurx, &p, &s) {
                        s.fail(format!("音訊解碼失敗，已停止播放（{e:#}）。請關閉視窗後重新播放。"));
                    }
                })?;
                downloads.push(("audio-decode", h));
                (Some(arx), Some(autx))
            }
            None => (None, None),
        };
        let langs_view = content.audio.iter().map(|t| t.name.clone()).collect();
        let (s, p, inject, l) = (sh.clone(), pcm.clone(), opts.inject_decode_err, langs.clone());
        let (pssh, license) = (content.pssh, content.license);
        let cdm = std::thread::Builder::new().name("cdm".into()).spawn(move || cdm_main(&s, vrx, ftx, arx, autx, p, inject, &pssh, license, l, low_kid, clear))?;
        threads.push(("cdm", cdm));
        threads.extend(downloads);

        let mut view = View::new(sh.clone(), frx, pcm, opts.limit_secs, langs_view);
        view.display = display;
        view.clear = clear;
        Ok((Engine { sh, threads, audio }, view))
    }

    /// A handle that ends playback from another thread (Ctrl-C handler).
    pub fn stopper(&self) -> Stopper {
        Stopper(self.sh.clone())
    }

    /// Stop all threads and join them. The CDM thread is joined first, after it has
    /// dropped the `Cdm`; only then may main return (DEF-EXIT-SEGV).
    pub fn finish(mut self) -> Report {
        self.shutdown();
        let sh = &self.sh;
        let g = sh.gui.lock().unwrap();
        let span = match (g.first, g.last) {
            (Some(a), Some(b)) => (b - a).as_secs_f64(),
            _ => 0.0,
        };
        let pcm = self.audio.as_ref().map(|a| &a.pcm);
        Report {
            shown: g.shown,
            dropped: g.dropped,
            span,
            sync_n: g.errs.len(),
            sync_mean: if g.errs.is_empty() { 0.0 } else { g.errs.iter().sum::<f64>() / g.errs.len() as f64 },
            sync_p95: p95_abs(&g.errs),
            sync_max: g.errs.iter().fold(0.0, |m: f64, e| m.max(e.abs())),
            startup_max: g.startup_max,
            checkpoints: g.checkpoints,
            checkpoint_max: g.checkpoint_max,
            mono_diff_max: g.mono_diff_max,
            audio: pcm.map(|p| {
                let (lat, src) = p.latency();
                AudioReport { latency_ms: lat * 1000.0, from_cpal: src == Some(true), peak: p.peak(), pcm_max_s: p.queued_max_frames() as f64 / OUT_RATE as f64 }
            }),
            frames_q_max: sh.frames_q_max.load(Ordering::Relaxed),
            frag_q_max: [sh.frag_q_max[VIDEO].load(Ordering::Relaxed), sh.frag_q_max[AUDIO].load(Ordering::Relaxed)],
            nonmono: sh.nonmono.load(Ordering::Relaxed),
            decode_errors: sh.decode_errors.load(Ordering::Relaxed),
            error: sh.error.lock().unwrap().clone(),
        }
    }

    fn shutdown(&mut self) {
        self.sh.stop.store(true, Ordering::SeqCst);
        if !self.threads.is_empty() && self.sh.licensing.load(Ordering::SeqCst) {
            // The join below waits for it (MSL timeouts: up to 20 s per request; G7-PLAY review S2).
            eprintln!("[nfview] waiting for the license request to finish");
        }
        {
            let _r = self.sh.req.lock().unwrap();
            self.sh.req_cv.notify_all();
        }
        if let Some(a) = &self.audio {
            a.pcm.stop();
        }
        for (name, h) in self.threads.drain(..) {
            if h.join().is_err() {
                self.sh.error.lock().unwrap().get_or_insert(format!("{name} 執行緒異常結束"));
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Ends playback from any thread: the next `View::tick` returns no wait, so the window
/// closes; the caller then runs `Engine::finish`, which releases the license.
#[derive(Clone)]
pub struct Stopper(Arc<Shared>);

impl Stopper {
    pub fn stop(&self) {
        self.0.interrupted.store(true, Ordering::SeqCst);
        self.0.wake();
    }
}

/// 95th percentile of |e|; 0 for no values.
fn p95_abs(errs: &[f64]) -> f64 {
    let mut abs: Vec<f64> = errs.iter().map(|e| e.abs()).collect();
    abs.sort_by(f64::total_cmp);
    if abs.is_empty() { 0.0 } else { abs[((abs.len() as f64 * 0.95).ceil() as usize).clamp(1, abs.len()) - 1] }
}

pub struct AudioReport {
    pub latency_ms: f64,
    pub from_cpal: bool,
    pub peak: f32,
    pub pcm_max_s: f64,
}

pub struct Report {
    pub shown: u64,
    pub dropped: u64,
    pub span: f64,
    pub sync_n: usize,
    pub sync_mean: f64,
    pub sync_p95: f64,
    pub sync_max: f64,
    pub startup_max: f64,
    pub checkpoints: u32,
    pub checkpoint_max: f64,
    pub mono_diff_max: f64,
    /// None = monotonic clock.
    pub audio: Option<AudioReport>,
    pub frames_q_max: i64,
    pub frag_q_max: [i64; 2],
    pub nonmono: u64,
    pub decode_errors: u64,
    /// Message shown to the user when playback stopped on an error.
    pub error: Option<String>,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let fps = if self.span > 0.0 { (self.shown.saturating_sub(1)) as f64 / self.span } else { 0.0 };
        let total = self.shown + self.dropped;
        let pct = if total > 0 { self.dropped as f64 * 100.0 / total as f64 } else { 0.0 };
        writeln!(f, "frames: shown={} dropped={} ({pct:.2}%) span={:.2}s avg_fps={fps:.2}", self.shown, self.dropped, self.span)?;
        writeln!(
            f,
            "sync (pts - clock, after 1 s): n={} mean={:+.1}ms p95|err|={:.1}ms max|err|={:.1}ms; startup max|err|={:.1}ms; checkpoints={} max|err|={:.1}ms",
            self.sync_n, self.sync_mean, self.sync_p95, self.sync_max, self.startup_max, self.checkpoints, self.checkpoint_max
        )?;
        match &self.audio {
            Some(a) => {
                let how = if a.from_cpal { "cpal timestamp" } else { "not available, 0" };
                writeln!(f, "clock: audio; output latency={:.1}ms ({how})", a.latency_ms)?;
                writeln!(f, "audio: peak sent to device={:.3} (limited to 1.0)", a.peak)?;
            }
            None => writeln!(f, "clock: monotonic (no audio); max|play - wall| at checkpoints={:.3}s", self.mono_diff_max)?,
        }
        let pcm = self.audio.as_ref().map_or("n/a".into(), |a| format!("{:.3}s", a.pcm_max_s));
        writeln!(
            f,
            "queues max: frames={}/8 video_frag={}/2 audio_frag={}/2 pcm={pcm}/1s",
            self.frames_q_max, self.frag_q_max[VIDEO], self.frag_q_max[AUDIO]
        )?;
        writeln!(f, "cdm: nonmono={} decode_errors={}", self.nonmono, self.decode_errors)
    }
}

/// What the GUI does after a tick.
pub struct Tick {
    /// Upload this frame.
    pub frame: Option<cdm::VideoFrame>,
    /// Repaint after this delay. `None`: playback is over (play limit, or a fatal error).
    /// At the end of the streams it stays `Some` (`View::ended`).
    pub wait: Option<Duration>,
}

/// A seek or an audio track switch, as measured by the View (for `test-seek`).
#[derive(Clone, Debug)]
pub struct EventReport {
    /// None = seek; Some(lang) = audio track switch.
    pub track: Option<String>,
    /// Requested target (seek) or the clock at the switch, in s.
    pub target: f64,
    /// Target after clamping to [0, duration - 0.5 s] (seek), or = `target`.
    pub clamped: f64,
    /// Position before the event, in s: `View::position` at the call. Before the clock
    /// starts it is the current start point: the start of playback (0) if there was no seek
    /// yet, else the target (`clamped`) of the seek still buffering.
    pub from: f64,
    /// pts of the first frame shown after the seek, in s.
    pub first_pts: Option<f64>,
    /// From the call to the first frame at the target handed out (`Tick::frame`), in ms.
    /// Measured also while paused (`resume_ms` then includes the pause). The CDM thread
    /// drops frames before the target, so the first frame of the seek's generation is at
    /// the target. None for a track switch.
    pub frame_ms: Option<f64>,
    /// Seek: from the call to the clock moving on from `clamped`, in ms. Track switch: from
    /// the call to the first sample of the new track heard (output latency included).
    pub resume_ms: Option<f64>,
    /// Track switch: how long the clock stood still (the old PCM ran out before the new
    /// track was ready), in ms; 0 normally. None for a seek.
    pub gap_ms: Option<f64>,
    /// p95 of |pts - clock| over the first 2 s of play after `resume_ms`, in ms.
    pub sync_p95_2s: Option<f64>,
    /// A later event came before this one was complete.
    pub superseded: bool,
}

struct Event {
    r: EventReport,
    /// Generations (VIDEO, AUDIO) the event asked for (`SeekTrace`).
    g: [u64; 2],
    clamped_us: i64,
    called: Instant,
    /// Clock value when it started to move (track switch: when the new track was heard).
    resume_clock: Option<i64>,
    /// Track switch without a stop: complete when `Pcm::switch_done` reports it.
    switch: bool,
    errs: Vec<f64>,
}

impl Event {
    fn finish(mut self, superseded: bool) -> EventReport {
        self.r.superseded = superseded;
        if self.resume_clock.is_some() && !self.errs.is_empty() {
            self.r.sync_p95_2s = Some(p95_abs(&self.errs));
        }
        self.r
    }
}

/// Monotonic clock: `c0` µs at `t0`, the paused time left out, times the playback speed.
struct Mono {
    t0: Instant,
    c0: i64,
    paused_at: Option<Instant>,
    speed: f64,
}

impl Mono {
    fn new(now: Instant, c0: i64, paused: bool, speed: f64) -> Self {
        Mono { t0: now, c0, paused_at: paused.then_some(now), speed }
    }
    fn value(&self, now: Instant) -> i64 {
        let us = self.paused_at.unwrap_or(now).saturating_duration_since(self.t0).as_micros() as f64;
        self.c0 + (us * self.speed).round() as i64
    }
    /// From `now` on at `speed`; the value does not jump.
    fn set_speed(&mut self, speed: f64, now: Instant) {
        let c = self.value(now);
        let paused = self.paused_at.is_some();
        *self = Mono::new(now, c, paused, speed);
    }
    fn pause(&mut self, on: bool, now: Instant) {
        if on {
            self.paused_at.get_or_insert(now);
        } else if let Some(at) = self.paused_at.take() {
            self.t0 += now.saturating_duration_since(at);
        }
    }
}

enum Phase {
    /// After the start or a seek: show the first frame, wait for enough audio.
    Buffering {
        /// When the first frame came, and its pts.
        since: Option<Instant>,
        first_ts: Option<i64>,
        first_shown: bool,
        /// The start of playback (prebuffer 500 ms, clock origin = first audio sample).
        initial: bool,
        /// Seek target in µs (UNSET at the start).
        target: i64,
    },
    /// The clock runs (or is paused). `resume_clock`: clock value when play (re)started;
    /// `resume_play`: `View::play_us` then.
    Playing { resume_clock: i64, resume_play: i64 },
}

/// GUI side: picks the frame for the clock. Holds only the next frame.
pub struct View {
    sh: Arc<Shared>,
    rx: Receiver<VOut>,
    next: Option<cdm::VideoFrame>,
    /// The CDM thread sent the last frame of the current video generation.
    vend: bool,
    /// The CDM thread has left (stop or fatal error).
    disconnected: bool,
    /// None = monotonic clock.
    pcm: Option<Arc<Pcm>>,
    limit_us: i64,
    /// Current generation per stream (VIDEO, AUDIO).
    g: [u64; 2],
    phase: Phase,
    /// Paused by the user (`View::pause`) or by a network error.
    paused: bool,
    /// Last clock value from `tick`, in µs on the pts scale (the seek target while buffering).
    last_clock: Option<i64>,
    /// Monotonic clock: always without audio; with audio after the audio ended or stalled.
    mono: Option<Mono>,
    /// Play time in µs: wall time while the clock runs (pauses, buffering, rebuffering and
    /// seeks left out). The play limit and the check points count it.
    play_us: i64,
    /// Since then the play time runs (not yet in `play_us`). None: it does not run.
    play_mark: Option<Instant>,
    clock_started: bool,
    next_cp: i64,
    ended: bool,
    langs: Vec<String>,
    track: usize,
    ev: Option<Event>,
    events: VecDeque<EventReport>,
    /// (cpal callback count, when it last changed).
    cb_seen: (u64, Instant),
    /// Rebuffering since then: the clock is stopped until frames are decoded again.
    stall: Option<Instant>,
    /// pts of the last frame shown.
    last_shown: Option<i64>,
    /// A refine generation (`View::refine`) waits for its first frame.
    refining: bool,
    /// Playback speed (UX-SPEED, REQ-UX-025): 1 at every start.
    speed: f64,
    /// `display_size`.
    display: Option<(u32, u32)>,
    /// `clear`.
    clear: bool,
}

impl View {
    fn new(sh: Arc<Shared>, rx: Receiver<VOut>, pcm: Option<Arc<Pcm>>, limit_secs: f64, langs: Vec<String>) -> Self {
        View {
            sh,
            rx,
            next: None,
            vend: false,
            disconnected: false,
            pcm,
            limit_us: (limit_secs * 1e6) as i64,
            speed: 1.0,
            g: [0, 0],
            phase: Phase::Buffering { since: None, first_ts: None, first_shown: false, initial: true, target: UNSET },
            paused: false,
            last_clock: None,
            mono: None,
            play_us: 0,
            play_mark: None,
            clock_started: false,
            next_cp: CHECKPOINT_US,
            ended: false,
            langs,
            track: 0,
            ev: None,
            events: VecDeque::new(),
            cb_seen: (0, Instant::now()),
            stall: None,
            last_shown: None,
            refining: false,
            display: None,
            clear: false,
        }
    }

    /// The title decodes with libav, without a license (no encryption signal, `clear_path`).
    pub fn clear(&self) -> bool {
        self.clear
    }

    /// Display size of the title: width and height of the main video file, set when the
    /// first fragment after a seek can come from a low-resolution file (plan A). The GUI
    /// draws every picture in the rectangle of this size (`VideoOut::set_display`,
    /// DEF-SEEK-SHRINK). None: draw each picture at its own size.
    pub fn display_size(&self) -> Option<(u32, u32)> {
        self.display
    }

    /// Called (from any thread) when a frame arrives after the View found none.
    pub fn set_waker(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.sh.waker.lock().unwrap() = Some(Box::new(f));
    }

    /// Message for the user: a fatal error (playback stopped), or the network error
    /// (paused; `net_error` tells them apart).
    /// `None` after `Stopper::stop`, so the window closes also from the error screen.
    pub fn error(&self) -> Option<String> {
        if self.sh.interrupted.load(Ordering::SeqCst) {
            return None;
        }
        self.sh.error.lock().unwrap().clone().or_else(|| self.net_error())
    }

    /// Recoverable network error: the downloads failed 3 retries and playback is paused.
    /// `pause(false)` reconnects with Range at the current position.
    pub fn net_error(&self) -> Option<String> {
        self.sh.net_error.lock().unwrap().clone()
    }

    /// Both streams were played to the end; the last frame stays shown (REQ-PLAY-014).
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// Pause or resume. Audio: the callback outputs silence and `played` stops, so the
    /// clock stops. Monotonic clock: the paused time is left out. Takes effect at once;
    /// the next `tick` shows no newer frame while paused. Resume after a network error
    /// reconnects at the current position (a seek to it).
    pub fn pause(&mut self, on: bool) {
        self.pause_at(on, Instant::now());
    }

    fn pause_at(&mut self, on: bool, now: Instant) {
        if on == self.paused {
            return;
        }
        self.paused = on;
        self.out_pause(on || self.stall.is_some(), now);
        if on {
            self.play_stop(now);
        } else {
            self.cb_seen.1 = now;
            if self.sh.net_error.lock().unwrap().is_some() {
                let pos = self.position().unwrap_or(0.0);
                eprintln!("[engine] resume after the network error: reconnecting at {pos:.3}s");
                self.seek_at(pos, now);
            } else if let Phase::Playing { .. } = self.phase
                && self.stall.is_none()
                && !self.ended
            {
                self.play_mark = Some(now);
            }
        }
    }

    /// Add the play time up to `now`; it goes on running.
    fn play_add(&mut self, now: Instant) {
        if let Some(m) = self.play_mark {
            self.play_us += now.saturating_duration_since(m).as_micros() as i64;
            self.play_mark = Some(now);
        }
    }

    /// Add the play time up to `now`; it stops.
    fn play_stop(&mut self, now: Instant) {
        self.play_add(now);
        self.play_mark = None;
    }

    /// Stop or restart the clock source (audio output or monotonic clock) while playing.
    fn out_pause(&mut self, on: bool, now: Instant) {
        if let Phase::Playing { .. } = self.phase
            && let Some(p) = &self.pcm
        {
            p.paused.store(on, Ordering::SeqCst);
        }
        if let Some(m) = &mut self.mono {
            m.pause(on, now);
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Output volume, 0.0 to 1.0. Only scales the samples; the clock does not change.
    pub fn set_volume(&self, v: f32) {
        if let Some(p) = &self.pcm {
            *p.volume.lock().unwrap() = v.clamp(0.0, 1.0);
        }
    }

    /// Playback speed (UX-SPEED, REQ-UX-025), from the next audio the decode thread pushes
    /// (the queued audio is pushed again at the new speed, `Pcm::respeed`). The clock stays
    /// in media time and does not jump; the video follows it. Without audio: the monotonic
    /// clock runs at `speed`. Logs `[player] speed=<speed> pos=<s> play=<s>` (`play`: the
    /// wall play time).
    pub fn set_speed(&mut self, speed: f64) {
        self.set_speed_at(speed, Instant::now());
    }

    fn set_speed_at(&mut self, speed: f64, now: Instant) {
        if !speed.is_finite() || speed <= 0.0 || speed == self.speed {
            return;
        }
        self.speed = speed;
        self.play_add(now);
        if let Some(p) = &self.pcm {
            p.set_target_speed(speed);
        }
        if let Some(m) = &mut self.mono {
            m.set_speed(speed, now);
            // The mono check line compares the media time played with the wall time from here.
            if let Phase::Playing { .. } = self.phase {
                self.phase = Phase::Playing { resume_clock: m.value(now), resume_play: self.play_us };
            }
        }
        let pos = self.position().map_or("-".into(), |p| format!("{p:.3}"));
        eprintln!("[player] speed={} pos={pos} play={:.3}", crate::atempo::speed_s(speed), self.play_us as f64 / 1e6);
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Whether audio is played (false: monotonic clock, no audio).
    pub fn has_audio(&self) -> bool {
        self.pcm.is_some()
    }

    /// Current media time in seconds (pts scale, the same scale as subtitle cue times).
    /// None before the clock starts at the start of playback (the start point is then 0;
    /// `EventReport::from` uses it). While a seek buffers (also before the clock first
    /// starts): the seek target.
    pub fn position(&self) -> Option<f64> {
        self.last_clock.map(|c| c as f64 / 1e6)
    }

    /// Buffered to, in seconds on the `position` scale (PLAY-BUFFER-BAR, REQ-STY-008): the
    /// end of the last fragment downloaded in full and sent on, the smaller of video and
    /// audio (video only without audio), current generation only, at most the duration.
    /// None until both streams have such a fragment, so after a seek or a track switch the
    /// old position is not shown.
    pub fn buffered_end(&self) -> Option<f64> {
        let v = self.sh.buffered_us(VIDEO, self.g[VIDEO]);
        let a = self.has_audio().then(|| self.sh.buffered_us(AUDIO, self.g[AUDIO]));
        let end = buffered_min(v, a)?;
        let d = self.sh.duration_us.load(Ordering::Relaxed);
        Some((if d > 0 { end.min(d) } else { end }) as f64 / 1e6)
    }

    /// Movie duration in seconds.
    pub fn duration(&self) -> Option<f64> {
        let d = self.sh.duration_us.load(Ordering::Relaxed);
        (d != UNSET).then(|| d as f64 / 1e6)
    }

    /// Audio track languages, in manifest order.
    pub fn audio_tracks(&self) -> Vec<String> {
        self.langs.clone()
    }

    /// Index of the selected audio track.
    pub fn audio_track(&self) -> usize {
        self.track
    }

    /// Seek, step 1 to 4 of the spec "跳轉": the target is clamped to [0, duration - 0.5 s]
    /// (REQ-PLAY-022); both streams restart with Range at the fragment that holds it; frames
    /// and audio before it are dropped. The first frame at the target is shown at once,
    /// also while paused (REQ-PLAY-023); the clock starts when enough audio is queued.
    pub fn seek(&mut self, t_secs: f64) {
        self.seek_at(t_secs, Instant::now());
    }

    fn seek_at(&mut self, t_secs: f64, now: Instant) {
        self.play_stop(now);
        let max = self.duration().map_or(f64::MAX, |d| (d - END_MARGIN_S).max(0.0));
        let clamped = if t_secs.is_nan() { 0.0 } else { t_secs.clamp(0.0, max) };
        let us = (clamped * 1e6).round() as i64;
        let from = self.position().unwrap_or(0.0);
        self.g[VIDEO] += 1;
        self.g[AUDIO] += 1;
        {
            let mut r = self.sh.req.lock().unwrap();
            r.g = self.g;
            r.target = [us, us];
            r.seek_at = Some(now);
            self.sh.req_cv.notify_all();
        }
        self.sh.net_error.lock().unwrap().take();
        if let Some(p) = &self.pcm {
            p.paused.store(true, Ordering::SeqCst);
            p.reset(self.g[AUDIO], clamped);
        }
        self.take_next(); // dropped at once; not a late frame
        self.vend = false;
        self.ended = false;
        self.mono = None;
        self.stall = None;
        self.last_shown = None;
        self.refining = false;
        self.last_clock = Some(us);
        self.phase = Phase::Buffering { since: None, first_ts: None, first_shown: false, initial: false, target: us };
        let r = EventReport { track: None, target: t_secs, clamped, from, first_pts: None, frame_ms: None, resume_ms: None, gap_ms: None, sync_p95_2s: None, superseded: false };
        self.new_event(r, us, now);
        eprintln!("[engine] seek to {clamped:.3}s (asked {t_secs:.3}s, generation {})", self.g[VIDEO]);
    }

    /// Switch the audio track (REQ-PLAY-060, 061). The video does not move. The audio
    /// restarts from the other track at the fragment that holds the clock plus
    /// `SWITCH_LEAD_US` (at most the end of the old PCM). While the clock runs, the old PCM
    /// plays on until the new PCM is ready, then the callback switches at the new track's
    /// first sample and the clock goes on (`Pcm::begin_switch`, TD-AUDIO-SWITCH-GAP). Else
    /// (buffering, audio ended or stalled) the old PCM is dropped and the clock waits for the
    /// new one. `[audio] stats track=` changes when the new PCM is played.
    pub fn set_audio_track(&mut self, i: usize) {
        self.set_audio_track_at(i, Instant::now());
    }

    fn set_audio_track_at(&mut self, i: usize, now: Instant) {
        let Some(p) = self.pcm.clone() else { return };
        if i >= self.langs.len() {
            return;
        }
        let c = self.last_clock.unwrap_or(0).max(0);
        self.track = i;
        self.g[AUDIO] += 1;
        let seamless = matches!(self.phase, Phase::Playing { .. }) && self.mono.is_none() && !self.ended;
        let target = if seamless { switch_target(c, p.begin_switch(self.g[AUDIO])) } else { c };
        {
            let mut r = self.sh.req.lock().unwrap();
            r.g[AUDIO] = self.g[AUDIO];
            r.target[AUDIO] = target;
            r.track = i;
            self.sh.req_cv.notify_all();
        }
        if !seamless {
            p.reset(self.g[AUDIO], c as f64 / 1e6);
            if let Phase::Playing { .. } = self.phase {
                // Back to the audio clock if it had ended or stalled.
                if self.mono.take().is_some() {
                    p.paused.store(self.paused, Ordering::SeqCst);
                }
            }
            self.cb_seen.1 = now;
            self.ended = false;
        }
        let secs = c as f64 / 1e6;
        let lang = self.langs[i].clone();
        let how = if seamless { format!("old track plays on, new from {:.3}s", target as f64 / 1e6) } else { "old PCM dropped".into() };
        eprintln!("[engine] audio track {i} ({lang}) at {secs:.3}s (generation {}; {how})", self.g[AUDIO]);
        let r = EventReport { track: Some(lang), target: secs, clamped: secs, from: secs, first_pts: None, frame_ms: None, resume_ms: None, gap_ms: None, sync_p95_2s: None, superseded: false };
        self.new_event(r, c, now);
        if let Some(ev) = &mut self.ev {
            ev.switch = seamless;
        }
    }

    fn new_event(&mut self, r: EventReport, clamped_us: i64, now: Instant) {
        if let Some(old) = self.ev.take() {
            self.trace_print(&old, " superseded=1");
            self.events.push_back(old.finish(true));
        }
        self.ev = Some(Event { r, g: self.g, clamped_us, called: now, resume_clock: None, switch: false, errs: Vec::new() });
    }

    /// Print the `[seek-trace]` line of a seek (`NFVIEW_SEEK_TRACE=1` only).
    fn trace_print(&self, ev: &Event, end: &str) {
        if let Some(t) = &self.sh.trace
            && ev.r.track.is_none()
        {
            eprintln!("{}", t.line(ev, end));
        }
    }

    /// Next finished seek or track switch report (for test output).
    pub fn take_event(&mut self) -> Option<EventReport> {
        self.events.pop_front()
    }

    /// The seek or track switch not complete yet, as far as measured (for test output at
    /// the end). After it, the View reports no event until the next one.
    pub fn take_pending_event(&mut self) -> Option<EventReport> {
        let ev = self.ev.take()?;
        self.trace_print(&ev, " pending=1");
        Some(ev.finish(false))
    }

    /// Take frames from the channel until one of the current generation is in `next`.
    fn refill(&mut self) {
        while self.next.is_none() {
            match self.rx.try_recv() {
                Ok(VOut::Frame(g, f)) => {
                    if g == self.g[VIDEO] {
                        self.next = Some(f);
                    } else {
                        self.sh.frames_q.fetch_sub(1, Ordering::SeqCst);
                    }
                }
                Ok(VOut::End(g)) => self.vend |= g == self.g[VIDEO],
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.disconnected = true;
                    break;
                }
            }
        }
    }

    fn take_next(&mut self) -> Option<cdm::VideoFrame> {
        let f = self.next.take();
        if f.is_some() {
            self.sh.frames_q.fetch_sub(1, Ordering::SeqCst);
        }
        f
    }

    /// No frame queued: ask the CDM thread to wake us on its next send, then re-check
    /// so a frame sent in between is not missed. 100 ms fallback.
    fn starve(&mut self) -> Duration {
        self.sh.starved.store(true, Ordering::SeqCst);
        self.refill();
        if self.next.is_some() || self.vend {
            self.sh.starved.store(false, Ordering::SeqCst);
            Duration::ZERO
        } else {
            Duration::from_millis(100)
        }
    }

    /// The audio of the current generation has been played to the end.
    fn audio_done(&self, p: &Pcm) -> bool {
        self.sh.audio_end_gen.load(Ordering::SeqCst) == self.g[AUDIO] && p.queued_frames() == 0
    }

    /// Clock in µs on the pts scale. None while the audio output has not started (since
    /// the start, a seek or a track switch).
    fn clock(&mut self, now: Instant) -> Option<i64> {
        if let Some(m) = &self.mono {
            return Some(m.value(now));
        }
        let p = self.pcm.clone()?;
        let cb = p.callbacks();
        if cb != self.cb_seen.0 {
            self.cb_seen = (cb, now);
        }
        let done = self.audio_done(&p);
        let stalled = !self.paused && now.saturating_duration_since(self.cb_seen.1) >= NO_CALLBACK;
        if done || stalled {
            let c = ((p.clock() * 1e6) as i64).max(self.last_clock.unwrap_or(UNSET));
            let why = if done { "audio ended" } else { "no cpal callback for 500 ms" };
            eprintln!("[engine] {why} at {:.3}s; the monotonic clock goes on from there", c as f64 / 1e6);
            self.mono = Some(Mono::new(now, c, self.paused, self.speed));
            return Some(c);
        }
        if p.played_frames() == 0 {
            return None;
        }
        if !self.clock_started {
            self.clock_started = true;
            let (lat, src) = p.latency();
            match src {
                Some(true) => eprintln!("[engine] output latency {:.1} ms (cpal timestamp)", lat * 1000.0),
                _ => eprintln!("[engine] WARNING: cpal timestamp not available; output latency taken as 0"),
            }
        }
        Some((p.clock() * 1e6) as i64)
    }

    pub fn tick(&mut self) -> Tick {
        self.tick_at(Instant::now())
    }

    fn tick_at(&mut self, now: Instant) -> Tick {
        if self.sh.failed() || self.sh.interrupted.load(Ordering::SeqCst) {
            if let Some(p) = &self.pcm {
                p.paused.store(true, Ordering::SeqCst);
            }
            return Tick { frame: None, wait: None };
        }
        if !self.paused && let Some(msg) = self.net_error() {
            eprintln!("[engine] paused: {msg}");
            self.pause_at(true, now);
        }
        self.refill();
        match self.phase {
            Phase::Buffering { .. } => self.tick_buffering(now),
            Phase::Playing { resume_clock, resume_play } => self.tick_playing(now, resume_clock, resume_play),
        }
    }

    fn tick_buffering(&mut self, now: Instant) -> Tick {
        let Phase::Buffering { since, first_ts, first_shown, initial, target } = self.phase else { unreachable!() };
        let video_over = self.vend || self.disconnected;
        let mut frame = None;
        if !first_shown {
            if self.next.is_none() {
                if !video_over {
                    return Tick { frame: None, wait: Some(self.starve()) };
                }
            } else {
                frame = self.take_next();
                let f = frame.as_ref().unwrap();
                self.last_shown = Some(f.ts);
                let mut g = self.sh.gui.lock().unwrap();
                g.shown += 1;
                g.first.get_or_insert(now);
                g.last = Some(now);
                drop(g);
                // The refine frame replaces the shown one; the seek event keeps its frame_ms.
                if std::mem::take(&mut self.refining) {
                    let after = self.sh.req.lock().unwrap().seek_at.map_or("-".into(), |t| format!("{:.1}", now.saturating_duration_since(t).as_secs_f64() * 1000.0));
                    eprintln!("[engine] seek refine generation {}: {}x{} at pts={:.3}s after {after} ms", self.g[VIDEO], f.width, f.height, f.ts as f64 / 1e6);
                } else if let Some(ev) = &mut self.ev
                    && ev.r.track.is_none()
                {
                    let ms = now.duration_since(ev.called).as_secs_f64() * 1000.0;
                    ev.r.first_pts = Some(f.ts as f64 / 1e6);
                    ev.r.frame_ms = Some(ms);
                    eprintln!("[engine] seek first frame pts={:.3}s (target {:.3}s) after {ms:.0} ms", f.ts as f64 / 1e6, target as f64 / 1e6);
                    self.sh.trace(TR_VIEW, TR_SHOWN, self.g[VIDEO]);
                    // Seek while paused: complete once its frame is shown (no resume to wait for).
                    if self.paused {
                        let ev = self.ev.take().unwrap();
                        self.trace_print(&ev, " paused=1");
                        self.events.push_back(ev.finish(false));
                    }
                }
            }
            let ts = frame.as_ref().map(|f| f.ts);
            self.phase = Phase::Buffering { since: Some(now), first_ts: ts, first_shown: true, initial, target };
        }
        if self.paused && !initial && self.last_shown.is_some() && self.sh.lowres_g.load(Ordering::SeqCst) == self.g[VIDEO] {
            self.refine(target);
            return Tick { frame, wait: Some(PAUSED_WAIT) };
        }
        let waited = now.saturating_duration_since(since.unwrap_or(now));
        let need = if initial { AUDIO_LOW_FRAMES } else { SEEK_AUDIO_FRAMES };
        let audio_ready = self.pcm.as_ref().is_none_or(|p| p.queued_frames() >= need || self.audio_done_gen());
        let min_wait = if initial { PREBUFFER } else { Duration::ZERO };
        let ready = waited >= min_wait && (audio_ready || waited >= PREBUFFER_MAX);
        if audio_ready {
            self.sh.trace(TR_VIEW, TR_READY, self.g[VIDEO]);
        }
        if self.paused {
            return Tick { frame, wait: Some(PAUSED_WAIT) };
        }
        if !ready {
            return Tick { frame, wait: Some(Duration::from_millis(10)) };
        }
        // Start the clock. Play time 0 is the first audio sample (decision 3); the first
        // frame without audio. After a seek: the target (the PCM clock is already there).
        let c0 = if initial {
            let origin = self.sh.audio_origin_us.load(Ordering::SeqCst);
            match (&self.pcm, origin) {
                (Some(_), o) if o != UNSET => o,
                _ => first_ts.unwrap_or(0),
            }
        } else {
            target
        };
        match &self.pcm {
            Some(p) => {
                if initial {
                    p.set_clock(c0 as f64 / 1e6);
                }
                p.paused.store(false, Ordering::SeqCst);
                self.cb_seen = (p.callbacks(), now);
            }
            None => self.mono = Some(Mono::new(now, c0, false, self.speed)),
        }
        self.sh.trace(TR_VIEW, TR_START, self.g[VIDEO]);
        self.last_clock = Some(c0);
        self.phase = Phase::Playing { resume_clock: c0, resume_play: self.play_us };
        self.play_mark = Some(now);
        Tick { frame, wait: Some(Duration::ZERO) }
    }

    /// Seek while paused, plan A (G6-SEEK-NFLOW): the shown frame came from the
    /// low-resolution file. Start one more video generation at the same target that uses
    /// only the main file; its first frame replaces the shown one. The audio generation
    /// stays, so the PCM already decoded is kept. Resume before that frame: the usual
    /// buffering (first frame and audio).
    fn refine(&mut self, target: i64) {
        self.g[VIDEO] += 1;
        {
            let mut r = self.sh.req.lock().unwrap();
            r.g[VIDEO] = self.g[VIDEO];
            r.target[VIDEO] = target;
            r.main_only_g = self.g[VIDEO];
            self.sh.req_cv.notify_all();
        }
        self.take_next();
        self.vend = false;
        self.refining = true;
        self.phase = Phase::Buffering { since: None, first_ts: None, first_shown: false, initial: false, target };
        eprintln!("[engine] seek refine: paused on the low-resolution frame, main file at {:.3}s (generation {})", target as f64 / 1e6, self.g[VIDEO]);
    }

    /// The audio decoder pushed the last PCM of the current generation.
    fn audio_done_gen(&self) -> bool {
        self.sh.audio_end_gen.load(Ordering::SeqCst) == self.g[AUDIO]
    }

    fn tick_playing(&mut self, now: Instant, resume_clock: i64, resume_play: i64) -> Tick {
        if self.ended {
            // The clock stays at the end until a seek (REQ-PLAY-014).
            return Tick { frame: None, wait: Some(PAUSED_WAIT) };
        }
        if let Some(since) = self.stall {
            let over = self.vend || self.disconnected;
            if self.next.is_some() && self.sh.frames_q.load(Ordering::SeqCst) >= REBUFFER_FRAMES || over {
                self.stall = None;
                self.out_pause(self.paused, now);
                eprintln!("[engine] rebuffered in {:.0} ms", now.duration_since(since).as_secs_f64() * 1000.0);
            } else {
                let wait = if self.paused { PAUSED_WAIT } else { Duration::from_millis(10) };
                return Tick { frame: None, wait: Some(wait) };
            }
        }
        let Some(clock) = self.clock(now) else {
            // Audio output has not started (start, seek, track switch): wait. The play time
            // up to now counts (G6-SEEK-FIX review suggestion 2).
            self.play_stop(now);
            let wait = if self.paused { PAUSED_WAIT } else { Duration::from_millis(5) };
            return Tick { frame: None, wait: Some(wait) };
        };
        if self.paused {
            self.play_mark = None;
        } else if self.play_mark.is_some() {
            self.play_add(now);
        } else {
            self.play_mark = Some(now);
        }
        if let Some(ev) = &mut self.ev
            && ev.resume_clock.is_none()
        {
            if ev.switch {
                if let Some(p) = &self.pcm
                    && let Some(d) = p.switch_done(self.g[AUDIO])
                {
                    let heard = d.at + Duration::from_secs_f64(p.latency().0);
                    let ms = heard.saturating_duration_since(ev.called).as_secs_f64() * 1000.0;
                    let gap = d.gap.as_secs_f64() * 1000.0;
                    ev.resume_clock = Some(clock);
                    ev.r.resume_ms = Some(ms);
                    ev.r.gap_ms = Some(gap);
                    if d.gap > Duration::ZERO {
                        eprintln!("[engine] audio switch gap {gap:.0} ms: the old track's PCM ran out before the new track was ready");
                    }
                    if d.at_end {
                        eprintln!("[engine] audio switch done at {:.3}s at end: the new track has no audio after the switch point; done {ms:.0} ms after the call", clock as f64 / 1e6);
                    } else {
                        eprintln!("[engine] audio switch done at {:.3}s: new track heard {ms:.0} ms after the call", clock as f64 / 1e6);
                    }
                }
            } else if clock > ev.clamped_us {
                let ms = now.duration_since(ev.called).as_secs_f64() * 1000.0;
                ev.resume_clock = Some(clock);
                ev.r.resume_ms = Some(ms);
                if ev.r.track.is_some() {
                    // The clock waited for the new track from the call on.
                    ev.r.gap_ms = Some(ms);
                }
            }
        }

        // Newest due frame; older due frames are dropped.
        let mut show: Option<cdm::VideoFrame> = None;
        loop {
            self.refill();
            match &self.next {
                Some(f) if f.ts <= clock => {
                    let f = self.take_next();
                    if show.replace(f.unwrap()).is_some() {
                        self.sh.gui.lock().unwrap().dropped += 1;
                    }
                }
                _ => break,
            }
        }
        self.last_clock = Some(clock);
        if let Some(f) = &show {
            self.last_shown = Some(f.ts);
            self.record(f.ts, clock, resume_clock, resume_play, now);
        }
        if let Some(ev) = &self.ev
            && ev.resume_clock.is_some_and(|r| clock - r >= EVENT_SYNC_US)
        {
            let ev = self.ev.take().unwrap();
            self.trace_print(&ev, "");
            self.events.push_back(ev.finish(false));
        }

        let play = self.play_us;
        if play >= self.limit_us {
            return Tick { frame: show, wait: None };
        }
        let video_over = (self.vend || self.disconnected) && self.next.is_none();
        let audio_over = self.pcm.is_none() || self.mono.is_some();
        if video_over && audio_over {
            if !self.ended {
                self.ended = true;
                self.play_mark = None;
                self.out_pause(true, now);
                eprintln!("[engine] end of stream at {:.3}s; the last frame stays", clock as f64 / 1e6);
                // A track switch: no 2 s of play left to measure, it is reported now. Not
                // complete yet (the switch dropped the old PCM and the new track has no
                // audio after the switch point): it completes at the end (TD-SWITCH-END).
                if let Some(mut ev) = self.ev.take_if(|e| e.r.track.is_some()) {
                    if ev.resume_clock.is_none() {
                        let ms = now.saturating_duration_since(ev.called).as_secs_f64() * 1000.0;
                        ev.resume_clock = Some(clock);
                        ev.r.resume_ms = Some(ms);
                        if !ev.switch {
                            ev.r.gap_ms = Some(ms);
                        }
                        eprintln!("[engine] audio switch done at {:.3}s at end: the new track has no audio after the switch point; done {ms:.0} ms after the call", clock as f64 / 1e6);
                    }
                    self.events.push_back(ev.finish(false));
                }
            }
            return Tick { frame: show, wait: Some(PAUSED_WAIT) };
        }
        if self.paused {
            return Tick { frame: show, wait: Some(PAUSED_WAIT) };
        }
        if self.next.is_none()
            && !(self.vend || self.disconnected)
            && self.last_shown.is_some_and(|ts| clock - ts > LATE_US)
        {
            eprintln!("[engine] video late at {:.3}s: clock stopped until frames are decoded (rebuffering)", clock as f64 / 1e6);
            self.stall = Some(now);
            self.play_mark = None;
            self.out_pause(true, now);
            return Tick { frame: show, wait: Some(Duration::from_millis(10)) };
        }
        let wait = match &self.next {
            Some(f) => Duration::from_micros(((f.ts - clock).max(0) as u64).min((self.limit_us - play) as u64)),
            None if video_over => Duration::from_millis(20),
            None => self.starve(),
        };
        Tick { frame: show, wait: Some(wait) }
    }

    fn record(&mut self, ts: i64, clock: i64, resume_clock: i64, resume_play: i64, now: Instant) {
        let mut g = self.sh.gui.lock().unwrap();
        g.shown += 1;
        g.first.get_or_insert(now);
        g.last = Some(now);
        let err = (ts - clock) as f64 / 1000.0;
        if let Some(ev) = &mut self.ev
            && ev.resume_clock.is_some()
        {
            ev.errs.push(err);
        }
        if clock - resume_clock < STARTUP_US {
            g.startup_max = g.startup_max.max(err.abs());
        } else {
            g.errs.push(err);
        }
        let play = self.play_us;
        if play >= self.next_cp {
            while play >= self.next_cp {
                self.next_cp += CHECKPOINT_US;
            }
            g.checkpoints += 1;
            g.checkpoint_max = g.checkpoint_max.max(err.abs());
            let t = play as f64 / 1e6;
            if self.pcm.is_some() {
                println!("sync t={t:.1}s pts-clock={err:+.1}ms");
            } else {
                // Monotonic clock: media time played since the start (by the shown frame)
                // = wall time without the pauses and seeks.
                let (shown_play, wall) = ((resume_play as f64 + (ts - resume_clock) as f64 / self.speed) / 1e6, t);
                let diff = shown_play - wall;
                g.mono_diff_max = g.mono_diff_max.max(diff.abs());
                println!("mono t={t:.1}s play={shown_play:.3}s wall={wall:.3}s diff={diff:+.3}s pts-clock={err:+.1}ms");
            }
        }
    }
}

fn spawn_download(
    name: &'static str,
    urls: Vec<Track>,
    cache: HashMap<String, Indexed>,
    tx: SyncSender<Msg>,
    sh: Arc<Shared>,
    idx: usize,
) -> Result<(&'static str, JoinHandle<()>)> {
    let h = std::thread::Builder::new().name(name.into()).spawn(move || download_main(&urls, cache, &tx, &sh, idx))?;
    Ok((name, h))
}

/// How one download job ended.
enum JobEnd {
    /// The last fragment was sent.
    Done,
    /// A new request (seek, track switch) or `stop` came first.
    Superseded,
    /// The CDM thread has left.
    Closed,
    /// Bad data: the fatal error is recorded (`Shared::fail`).
    Failed,
}

/// The connection broke while the body was read (early end, reset by the peer; also the
/// server closing it during a long pause). The first reconnect after it goes at once.
#[derive(Debug)]
struct Dropped(String);

impl fmt::Display for Dropped {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Dropped {}

/// Read error kinds that mean the connection broke (not that it could not be made).
fn is_drop(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(e.kind(), ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof)
}

/// Retry state of one download job.
struct Retries {
    /// Wait before each counted retry (`RETRY_WAITS`).
    waits: &'static [Duration],
    /// Counted failures in a row; a fragment read in full starts the count again.
    fails: usize,
    /// The reconnect at once after a dropped connection was used (once per count).
    quick_used: bool,
}

impl Retries {
    fn new(waits: &'static [Duration]) -> Self {
        Retries { waits, fails: 0, quick_used: false }
    }
    fn reset(&mut self) {
        self.fails = 0;
        self.quick_used = false;
    }
}

/// Download thread: one job per request generation. After the end of the stream, or after
/// the retries failed (network error state), wait for the next request.
fn download_main(urls: &[Track], mut cache: HashMap<String, Indexed>, tx: &SyncSender<Msg>, sh: &Shared, idx: usize) {
    let agent = testcontent::agent();
    loop {
        if sh.stopped() {
            return;
        }
        let (g, target, track) = sh.request(idx);
        // Video: urls[0] is the main file, urls[1] the plan A low-resolution one.
        let ti = if idx == AUDIO { track.min(urls.len() - 1) } else { V_MAIN };
        let low = if idx == VIDEO { urls.get(V_LOW) } else { None };
        match download_job(&agent, &urls[ti], ti, low, &mut cache, tx, sh, idx, g, target) {
            Ok(JobEnd::Done) => {
                if !send(tx, sh, idx, Msg::End(g)) {
                    return;
                }
                sh.wait_change(idx, g, None);
            }
            Ok(JobEnd::Superseded) => {}
            Ok(JobEnd::Closed) => return,
            Ok(JobEnd::Failed) => {
                sh.wait_change(idx, g, None);
            }
            Err(e) => {
                if sh.current_gen(idx) != g || sh.stopped() {
                    continue;
                }
                eprintln!("[engine] download {} failed after {} retries: {e:#}; paused (network error)", STREAM[idx], RETRY_WAITS.len());
                sh.net_error.lock().unwrap().get_or_insert_with(|| "網路中斷，已暫停播放。請檢查網路後按播放繼續。".into());
                sh.wake();
                sh.wait_change(idx, g, None);
            }
        }
    }
}

/// Network step with retries: on an error, wait 1, 2, 4 s (`Ok(None)` when a new request or
/// `stop` comes meanwhile) and try again; after the third retry fails, the error. The first
/// failure of a count that is a dropped connection (`Dropped`) reconnects at once, not
/// counted; a failure to connect waits from the first retry on.
fn retrying<T>(sh: &Shared, idx: usize, g: u64, r: &mut Retries, mut f: impl FnMut() -> Result<T>) -> Result<Option<T>> {
    loop {
        match f() {
            Ok(v) => return Ok(Some(v)),
            Err(e) => {
                if sh.current_gen(idx) != g || sh.stopped() {
                    return Ok(None);
                }
                if r.fails == 0 && !r.quick_used && e.downcast_ref::<Dropped>().is_some() {
                    r.quick_used = true;
                    eprintln!("[engine] download {} reconnect at once: {e:#}", STREAM[idx]);
                    continue;
                }
                let n = r.fails;
                let Some(&wait) = r.waits.get(n) else { return Err(e) };
                r.fails = n + 1;
                eprintln!("[engine] download {} retry {}/{}: {e:#}", STREAM[idx], n + 1, r.waits.len());
                if sh.wait_change(idx, g, Some(wait)) {
                    return Ok(None);
                }
            }
        }
    }
}

/// Send `msg`, blocking while the channel is full. The CDM thread drops old-generation
/// messages after a seek, so a blocked send returns soon.
fn send(tx: &SyncSender<Msg>, sh: &Shared, idx: usize, msg: Msg) -> bool {
    if tx.send(msg).is_err() {
        return false;
    }
    sh.frag_sent(idx);
    true
}

/// Stream `url` from the fragment that holds `target` (UNSET: the first). Reconnects with
/// Range at the next fragment after a network error (also when the server closed the
/// connection during a long pause: an early end of the body). Video after a seek with
/// `low` (plan A): that fragment comes from `low`, the rest from `url`.
#[allow(clippy::too_many_arguments)]
fn download_job(
    agent: &ureq::Agent,
    t: &Track,
    track: usize,
    low: Option<&Track>,
    cache: &mut HashMap<String, Indexed>,
    tx: &SyncSender<Msg>,
    sh: &Shared,
    idx: usize,
    g: u64,
    target: i64,
) -> Result<JobEnd> {
    let mut retries = Retries::new(&RETRY_WAITS);
    let url = t.url.as_str();
    let ix = match cache.get(url) {
        Some(ix) => ix.clone(),
        None => match retrying(sh, idx, g, &mut retries, || load_index(t))? {
            Some(ix) => {
                cache.insert(url.to_string(), ix.clone());
                ix
            }
            None => return Ok(JobEnd::Superseded),
        },
    };
    let (moov, index) = (&ix.0, &ix.1);
    let n = index.fragments.len();
    // The target is a presentation time; the sidx times are media times (G7-AV).
    let origin = mp4::edit_list(moov).ok().flatten().map_or(0, |e| e.origin_us);
    let mut next = if target == UNSET { 0 } else { index.locate(target.saturating_add(origin) as f64 / 1e6) };
    if ix.2.is_some() && target != UNSET {
        let start = index.bounds_us(next).map_or(0, |(a, _)| a - index.fragments[0].start);
        eprintln!("[engine] hls {} seek generation {g}: target {:.3}s, segment {} starts at {:.3}s", STREAM[idx], target as f64 / 1e6, next + 1, start as f64 / 1e6);
    }
    // Plan A: the low-resolution file and its fragment for `next`.
    let lowres = if idx == VIDEO && target != UNSET {
        let state = *sh.lowres.lock().unwrap();
        let refine = sh.req.lock().unwrap().main_only_g == g;
        let plan = match (state, low.and_then(|l| cache.get(&l.url).map(|ix| (l, ix.clone())))) {
            (Lowres::On, _) if refine => Err("refine"),
            (Lowres::On, Some((l, lix))) => lowres_fragment(index, origin, next, &lix, target).map(|i| (l, lix, i)),
            (Lowres::On, None) => Err("notrack"),
            (Lowres::Wait, _) => Err("nolicense"),
            (Lowres::Off(r), _) => Err(r),
        };
        match &plan {
            Ok((_, lix, _)) => {
                let h = mp4::video_info(&lix.0).map_or(0, |v| v.height);
                eprintln!("[engine] seek lowres=on generation {g}: fragment {} from the {h}p file, then the main file", next + 1);
            }
            Err(r) => eprintln!("[engine] seek lowres=off reason={r} generation {g}"),
        }
        plan.ok()
    } else {
        None
    };
    if let Some(tr) = &sh.trace {
        tr.mark(idx, TR_LOCATE, g);
        let bytes = match &lowres {
            Some((_, lix, i)) => lix.1.fragments.get(*i).map(|f| f.size),
            None => index.fragments.get(next).map(|f| f.size),
        };
        if let Some(b) = bytes {
            tr.put(idx, TR_BYTES, g, b as u64);
        }
    }
    // Seek close to the end of the first fragment: request the next one of the main file now.
    let mut pre: Option<(usize, Opening)> = None;
    if target != UNSET
        && let Some((_, end)) = index.bounds_us(next)
        && end - origin - target < PREOPEN_US
        && next + 1 < n
        && index.fragments[next + 1].size > 0
    {
        let (a, u, x, i) = (agent.clone(), url.to_string(), ix.clone(), next + 1);
        let size = index.fragments[i].size as usize;
        match spawn_open(idx, move || open_frag(&a, &u, &x, i, 0, size, idx).map(|(b, _)| b)) {
            Ok(rx) => {
                eprintln!("[engine] seek {} generation {g}: target {:.3}s before the end of its fragment, fragment {} requested now", STREAM[idx], (end - origin - target) as f64 / 1e6, i + 1);
                pre = Some((i, rx));
            }
            Err(e) => eprintln!("[engine] seek {}: early request not started: {e:#}", STREAM[idx]),
        }
    }
    // HLS: time shift of each discontinuity region in this generation (`region_shift`).
    let mut shifts: HashMap<usize, i64> = HashMap::new();
    // One fragment: `Ok(None)` when it is complete, `Ok(Some(end))` when the job ends.
    let mut fetch = |furl: &str, fix: &Indexed, i: usize, seq: u32| -> Result<Option<JobEnd>> {
        let mut total = fix.1.fragments[i].size as usize;
        let mut early = match pre.take() {
            Some((pi, rx)) if pi == i && furl == url => Some(rx),
            other => {
                pre = other;
                None
            }
        };
        if total == 0 {
            // HLS segment without a byte range: the first response gives the size; its body
            // is read below as the early request.
            let (a, u, x) = (agent.clone(), furl.to_string(), fix.clone());
            let r = retrying(sh, idx, g, &mut retries, || {
                netinject::check(Scope::Media)?;
                sh.trace(idx, TR_REQ, g);
                let (a, u, x) = (a.clone(), u.clone(), x.clone());
                open_interruptible(sh, idx, g, move || open_frag(&a, &u, &x, i, 0, 0, idx))
            })?;
            let Some(Some((body, len))) = r else { return Ok(Some(JobEnd::Superseded)) };
            total = len;
            let (btx, brx) = mpsc::sync_channel(1);
            let _ = btx.send(Ok(body));
            early = Some(brx);
        }
        if total > MAX_FRAG_BYTES {
            sh.fail(format!("影片資料損壞，已停止播放（{} fragment {seq} 大小 {total} bytes，超過上限 {MAX_FRAG_BYTES}）。請關閉視窗後重新播放。", STREAM[idx]));
            return Ok(Some(JobEnd::Failed));
        }
        let mut rx = FragRx::new(seq, total, fix.2.is_some());
        let open = |pos: u64| -> Result<Option<Body>> {
            netinject::check(Scope::Media)?;
            sh.trace(idx, TR_REQ, g);
            let r = match early.take() {
                // The early request reads from the start; a reconnect makes a new one.
                Some(rx) if pos == 0 => wait_open(sh, idx, g, &rx)?,
                _ => {
                    let (a, u, x) = (agent.clone(), furl.to_string(), fix.clone());
                    open_interruptible(sh, idx, g, move || open_frag(&a, &u, &x, i, pos, total, idx).map(|(b, _)| b))?
                }
            };
            if r.is_some() {
                sh.trace(idx, TR_TTFB, g);
            }
            Ok(r)
        };
        // The shift of the segment, from its first moof; its other moofs use the same.
        let mut seg_shift: Option<i64> = None;
        let deliver = |mut frag: Frag| {
            if frag.moof_start == 0 {
                sh.trace(idx, TR_MOOF, g);
            }
            if let Some(h) = &fix.2 {
                // The time line must go on across the discontinuity (REQ-DSN-023).
                frag.shift = *seg_shift.get_or_insert_with(|| {
                    let tfdt = frag.moof().and_then(|m| mp4::moof_tfdt(&m).ok());
                    region_shift(h, i, tfdt, &mut shifts, idx)
                });
            }
            send(tx, sh, idx, Msg::Frag(g, frag))
        };
        match fetch_fragment(sh, idx, g, &mut retries, &mut rx, open, deliver)? {
            None => Ok(Some(JobEnd::Superseded)),
            Some(Some(end)) => Ok(Some(end)),
            Some(None) => {
                sh.trace(idx, TR_FRAG, g);
                if fix.2.is_some() {
                    eprintln!("[engine] hls {} segment {seq}: moofs={}", STREAM[idx], rx.moofs);
                }
                Ok(None)
            }
        }
    };
    // Fragment `i` of the main file is complete and sent: its end, as a presentation time
    // (an HLS index holds the `EXTINF` times plus the same origin).
    let buffered_to = |i: usize| {
        if let Some((_, end)) = index.bounds_us(i) {
            sh.set_buffered(idx, g, end - origin);
        }
    };
    if let Some((l, lix, i)) = &lowres {
        sh.lowres_g.store(g, Ordering::SeqCst);
        if !send(tx, sh, idx, Msg::Init(g, lix.0.clone(), V_LOW, next as u32 + 1)) {
            return Ok(JobEnd::Closed);
        }
        if let Some(end) = fetch(&l.url, lix, *i, next as u32 + 1)? {
            return Ok(end);
        }
        // It covers the same times as fragment `next` of the main file (`lowres_fragment`).
        buffered_to(next);
        next += 1;
        if sh.current_gen(idx) != g || sh.stopped() {
            return Ok(JobEnd::Superseded);
        }
    }
    // The init segment of fragment `i`: an HLS segment's `EXT-X-MAP` (its index), else the
    // file's moov.
    let init_of = |i: usize| -> (Option<usize>, &Vec<u8>) {
        match &ix.2 {
            Some(h) => {
                let m = h.map_of(i);
                (Some(m), &h.maps[m].moov)
            }
            None => (None, moov),
        }
    };
    let (mut sent, first) = init_of(next.min(n.saturating_sub(1)));
    if !send(tx, sh, idx, Msg::Init(g, first.clone(), track, next as u32 + 1)) {
        return Ok(JobEnd::Closed);
    }
    // One Range request per fragment: the connection stays in the agent's pool between
    // fragments, so a seek starts on a warm connection. A broken connection (network
    // error, or closed by the server during a long pause) reconnects at the byte reached.
    while next < n {
        if sh.current_gen(idx) != g || sh.stopped() {
            return Ok(JobEnd::Superseded);
        }
        // HLS: a segment with another init segment than the last one sent (DEF-DSN-MULTIMAP).
        let (m, mv) = init_of(next);
        if m != sent {
            if let (Some(k), Some(h)) = (m, &ix.2) {
                eprintln!("[engine] hls {} segment {}: init segment {}/{}", STREAM[idx], next + 1, k + 1, h.maps.len());
            }
            if !send(tx, sh, idx, Msg::Init(g, mv.clone(), track, next as u32 + 1)) {
                return Ok(JobEnd::Closed);
            }
            sent = m;
        }
        if let Some(end) = fetch(url, &ix, next, next as u32 + 1)? {
            return Ok(end);
        }
        buffered_to(next);
        next += 1;
    }
    Ok(JobEnd::Done)
}

/// Time shift in µs of HLS segment `i` (`Frag::shift`, DEF-DSN-MULTIMAP). One per
/// discontinuity region and generation, from the first segment of the region that arrives
/// (`shifts`): 0 for the region of the first segment; else the `EXTINF` start minus the
/// sample time of its tfdt (`shift_us`). Logs the segments after a discontinuity and the
/// first one of a region.
fn region_shift(h: &HlsSegs, i: usize, tfdt: Option<u64>, shifts: &mut HashMap<usize, i64>, idx: usize) -> i64 {
    let (r, r0) = (h.region(i), h.region(0));
    let Some(seg) = h.segs.get(i) else { return 0 };
    let map = &h.maps[h.map_of(i)];
    let known = shifts.get(&r).copied();
    let shift = known.unwrap_or_else(|| {
        // No tfdt or no timescale (moov not read): the sample times as they are.
        let s = match tfdt {
            Some(t) if r != r0 && map.timescale > 0 => shift_us(seg.start, t, map.timescale, map.origin),
            _ => 0,
        };
        shifts.insert(r, s);
        s
    });
    if seg.discontinuity || (known.is_none() && r != r0) {
        let t = tfdt.map_or("?".into(), |t| format!("{:.3}s", t as f64 / map.timescale.max(1) as f64));
        let at = if seg.discontinuity { "after EXT-X-DISCONTINUITY".to_string() } else { format!("first of region {r}") };
        eprintln!("[engine] hls {} segment {} {at}: EXTINF start {:.3}s, tfdt {t}, shift {:.3}s", STREAM[idx], i + 1, seg.start, shift as f64 / 1e6);
    }
    shift
}

/// Shift in µs that puts a sample at media time `tfdt` (track `timescale`, edit list origin
/// `origin` µs) at the `EXTINF` start `start` s. 0 when less than `SHIFT_MIN_US`.
fn shift_us(start: f64, tfdt: u64, timescale: u32, origin: i64) -> i64 {
    let sample = presentation_us(tfdt, 0, timescale, origin);
    let d = ((start * 1e6).round() as i64).saturating_sub(sample);
    if d.abs() < SHIFT_MIN_US { 0 } else { d }
}

/// Plan A: the fragment of the low-resolution file `lix` that stands in for fragment `next`
/// of the main file (`main`, edit list origin `origin` µs) at a seek to `target` µs. It must
/// cover the same presentation times, so the main file goes on at `next + 1` without a gap
/// or an overlap (frames never go back). `Err("unaligned")` when it does not.
fn lowres_fragment(main: &SegIndex, origin: i64, next: usize, lix: &Indexed, target: i64) -> Result<usize, &'static str> {
    let lorigin = mp4::edit_list(&lix.0).ok().flatten().map_or(0, |e| e.origin_us);
    let i = lix.1.locate(target.saturating_add(lorigin) as f64 / 1e6);
    let m = main.bounds_us(next).map(|(a, b)| (a - origin, b - origin));
    let l = lix.1.bounds_us(i).map(|(a, b)| (a - lorigin, b - lorigin));
    match (m, l) {
        (Some(m), Some(l)) if m == l => Ok(i),
        _ => Err("unaligned"),
    }
}

/// Plan C: run `open` (connect, request, response headers) on a helper thread and wait for
/// it, a new request (seek, track switch) or `stop`. `Ok(None)` for the last two: the
/// helper ends on its own and drops its response, so that connection closes and does not go
/// back to the agent's pool (a reused connection was not faster, `docs/perf/seek.md`).
fn open_interruptible<R: Send + 'static>(sh: &Shared, idx: usize, g: u64, open: impl FnOnce() -> Result<R> + Send + 'static) -> Result<Option<R>> {
    wait_open(sh, idx, g, &spawn_open(idx, open)?)
}

/// Start `open` on a helper thread (`open_interruptible`).
fn spawn_open<R: Send + 'static>(idx: usize, open: impl FnOnce() -> Result<R> + Send + 'static) -> Result<Receiver<Result<R>>> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new().name(format!("open-{}", STREAM[idx])).spawn(move || {
        let _ = tx.send(open());
    })?;
    Ok(rx)
}

/// Wait for a request started by `spawn_open` (`open_interruptible`).
fn wait_open<R>(sh: &Shared, idx: usize, g: u64, rx: &Receiver<Result<R>>) -> Result<Option<R>> {
    loop {
        match rx.recv_timeout(OPEN_POLL) {
            Ok(r) => return r.map(Some),
            Err(RecvTimeoutError::Timeout) => {
                if sh.current_gen(idx) != g || sh.stopped() {
                    return Ok(None);
                }
            }
            Err(RecvTimeoutError::Disconnected) => bail!("{} request thread ended without a result", STREAM[idx]),
        }
    }
}

/// Read the fragment of `rx` with retries. `open(pos)` opens its body from byte `pos` (a
/// reconnect goes on at the byte reached; `None`: a new request came first); `deliver` takes the fragment once its moof is in
/// (false: the CDM thread left). `Ok(None)`: a new request came during a retry wait;
/// `Ok(Some(None))`: the fragment is complete (the retry count starts again);
/// `Ok(Some(Some(end)))`: the job ends.
fn fetch_fragment<R: Read>(
    sh: &Shared,
    idx: usize,
    g: u64,
    retries: &mut Retries,
    rx: &mut FragRx,
    mut open: impl FnMut(u64) -> Result<Option<R>>,
    mut deliver: impl FnMut(Frag) -> bool,
) -> Result<Option<Option<JobEnd>>> {
    let total = rx.total;
    let r = retrying(sh, idx, g, retries, || {
        let Some(mut rd) = open(rx.pos as u64)? else { return Ok(Some(JobEnd::Superseded)) };
        let mut chunk = vec![0u8; 64 << 10];
        while rx.pos < total {
            if sh.current_gen(idx) != g || sh.stopped() {
                return Ok(Some(JobEnd::Superseded));
            }
            netinject::check(Scope::Media)?;
            let k = match rd.read(&mut chunk) {
                Ok(0) => return Err(Dropped(format!("connection closed at byte {} of {total} in fragment {}", rx.pos, rx.seq)).into()),
                Ok(k) => k,
                Err(e) if is_drop(&e) => {
                    return Err(Dropped(format!("{} at byte {} of {total} in fragment {}", seek_index::read_error(&e), rx.pos, rx.seq)).into());
                }
                Err(e) => return Err(anyhow!("{} in fragment {}", seek_index::read_error(&e), rx.seq)),
            };
            for frag in rx.feed(&chunk[..k])? {
                if !deliver(frag) {
                    return Ok(Some(JobEnd::Closed));
                }
            }
        }
        if rx.buf.is_none() {
            bail!("fragment {}: no complete moof in {total} bytes", rx.seq);
        }
        // Read to the end of the body so the connection goes back to the pool. The
        // fragment is complete; an error here only loses the connection.
        if rd.read(&mut chunk[..1]).is_ok_and(|k| k != 0) {
            eprintln!("[engine] download {}: fragment {} body longer than its sidx size {total}", STREAM[idx], rx.seq);
        }
        Ok(None)
    })?;
    if matches!(r, Some(None)) {
        retries.reset();
    }
    Ok(r)
}

/// Receive state of one fragment: bytes before the moof is complete go to `head`; then a
/// `FragBuf` holds the moof and everything after it.
struct FragRx {
    seq: u32,
    /// Fragment size from the sidx.
    total: usize,
    /// Bytes of the fragment received (the Range start of a reconnect).
    pos: usize,
    head: Vec<u8>,
    buf: Option<Arc<FragBuf>>,
    /// HLS segment: look for more moofs after the first (DEF-DSN-MULTIMOOF). DASH: one
    /// moof per sidx fragment, the rest is not read.
    multi: bool,
    /// Offset in `buf` of the next box to read when `multi`.
    scan: usize,
    /// moofs sent so far.
    moofs: u32,
}

impl FragRx {
    fn new(seq: u32, total: usize, multi: bool) -> Self {
        FragRx { seq, total, pos: 0, head: Vec::new(), buf: None, multi, scan: 0, moofs: 0 }
    }

    /// Take the next bytes. Returns a fragment for each moof that became complete: the
    /// first moof (boxes before it, such as styp and free, are skipped), and with `multi`
    /// each further moof of the segment, in order, sharing the buffer of the first.
    fn feed(&mut self, b: &[u8]) -> Result<Vec<Frag>> {
        self.pos += b.len();
        let mut out = Vec::new();
        if let Some(fb) = &self.buf {
            fb.append(b)?;
        } else {
            self.head.extend_from_slice(b);
            let Some((o, size)) = self.first_moof()? else { return Ok(out) };
            let fb = Arc::new(FragBuf::new(&self.head[o..], self.total - o)?);
            self.buf = Some(fb.clone());
            self.head = Vec::new();
            self.moofs = 1;
            self.scan = size;
            out.push(Frag { seq: self.seq, buf: fb, moof_start: 0, moof_end: size, shift: 0 });
        }
        if self.multi {
            self.more_moofs(&mut out)?;
        }
        Ok(out)
    }

    /// Offset in `head` and size of the first moof once it is complete.
    fn first_moof(&self) -> Result<Option<(usize, usize)>> {
        let h = &self.head;
        let mut o = 0usize;
        while h.len() >= o + 16 || (h.len() >= o + 8 && h[o..o + 4] != [0, 0, 0, 1]) {
            let (size, typ) = box_head(&h[o..], self.seq, o)?;
            if &typ != b"moof" {
                match o.checked_add(size) {
                    Some(e) if e <= h.len() => o = e,
                    _ => return Ok(None), // skipped box not complete yet
                }
                continue;
            }
            return Ok((h.len() >= o + size).then_some((o, size)));
        }
        Ok(None)
    }

    /// The moofs after `scan` that have arrived (the boxes between them, mdat, are skipped
    /// by their size). A box size of 0 (to the end) or past the end of the segment ends the
    /// search: no moof can follow.
    fn more_moofs(&mut self, out: &mut Vec<Frag>) -> Result<()> {
        let Some(fb) = self.buf.clone() else { return Ok(()) };
        let len = fb.len();
        while self.scan + 8 <= len {
            let Some(h) = fb.get(self.scan, (len - self.scan).min(16)) else { return Ok(()) };
            if h.len() < 16 && h[..4] == [0, 0, 0, 1] {
                self.scan = len; // 64-bit size without room for it
                break;
            }
            if h[..4] == [0, 0, 0, 0] {
                self.scan = len;
                break;
            }
            let (size, typ) = box_head(&h, self.seq, self.scan)?;
            let Some(end) = self.scan.checked_add(size).filter(|&e| e <= len) else {
                self.scan = len;
                break;
            };
            if &typ == b"moof" {
                if !fb.arrived(end) {
                    return Ok(());
                }
                self.moofs += 1;
                out.push(Frag { seq: self.seq, buf: fb.clone(), moof_start: self.scan, moof_end: end, shift: 0 });
            }
            self.scan = end;
        }
        Ok(())
    }
}

/// Size and type of the box at the start of `h` (at least 8 bytes; 16 for a 64-bit size).
/// `o`: its offset in fragment `seq`, for the error.
fn box_head(h: &[u8], seq: u32, o: usize) -> Result<(usize, [u8; 4])> {
    let mut size = u32::from_be_bytes(h[..4].try_into().unwrap()) as u64;
    if size == 1 {
        size = u64::from_be_bytes(h[8..16].try_into().unwrap());
    }
    if size < 8 {
        bail!("fragment {seq}: bad box size {size} at byte {o}");
    }
    let size = usize::try_from(size).map_err(|_| anyhow!("fragment {seq}: box too large"))?;
    Ok((size, h[4..8].try_into().unwrap()))
}

/// How often the audio decode thread checks for a speed change while it waits for AUs.
const SPEED_POLL: Duration = Duration::from_millis(20);

/// Apply the speed the View asked for (`Pcm::target_speed`) to `st`: the queued PCM of the
/// current generation after `RESPEED_KEEP_FRAMES` is dropped and pushed again at the new
/// speed. Waits while a track switch is in progress (`Respeed::Later`).
fn audio_speed(pcm: &Pcm, st: &mut Stretch, cur: Option<&(u64, Arc<str>, i64)>, out: &mut Vec<f32>) -> Result<()> {
    let want = pcm.target_speed();
    if want == st.speed() {
        return Ok(());
    }
    let g = cur.map_or(u64::MAX, |c| c.0);
    let from = match pcm.respeed(g, RESPEED_KEEP_FRAMES, want) {
        Respeed::Later => return Ok(()),
        Respeed::Set => None,
        Respeed::Cut(us) => Some(us),
    };
    let (at, covered) = st.set_speed(want, from, out)?;
    if !covered {
        eprintln!("[audio] speed change: the kept PCM does not reach back to {:.3}s", from.unwrap_or(0) as f64 / 1e6);
    }
    if let (Some(at), Some((g, lang, _))) = (at, cur) {
        // In parts, so the queue stays within its 1 s (REQ-PLAY-103): one push of more than
        // the cap waits until the queue is empty.
        let part = RESPEED_KEEP_FRAMES * crate::audio::OUT_CH;
        for (k, s) in out.chunks(part).enumerate() {
            let media = (k * RESPEED_KEEP_FRAMES) as f64 * want * 1e6 / OUT_RATE as f64;
            if !pcm.push_at(*g, Some(at + media.round() as i64), s, Some(lang)) {
                break;
            }
        }
    }
    Ok(())
}

fn audio_decode(rx: Receiver<AuMsg>, pcm: &Pcm, sh: &Shared) -> Result<()> {
    let mut dec: Option<(AacDecoder, Vec<u8>)> = None;
    let mut cur: Option<(u64, Arc<str>, i64)> = None;
    // Presentation time in µs right after the last decoded AU: where the decoder's flush
    // output at the end goes.
    let mut tail_at: Option<i64> = None;
    let mut out = Vec::new();
    // Playback speed (UX-SPEED): `out` through it into `sped`.
    let mut st = Stretch::new();
    let mut sped = Vec::new();
    loop {
        let m = match rx.recv_timeout(SPEED_POLL) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if sh.stopped() {
            return Ok(());
        }
        audio_speed(pcm, &mut st, cur.as_ref(), &mut sped)?;
        let Some(m) = m else { continue };
        match m {
            AuMsg::Start { g, asc, lang, target } => {
                match &mut dec {
                    Some((d, a)) if *a == asc => d.flush(),
                    _ => dec = Some((AacDecoder::new(&asc)?, asc)),
                }
                cur = Some((g, lang, target));
                tail_at = None;
                st.restart();
            }
            AuMsg::Au { g, au, pts } => {
                let Some((cg, lang, target)) = &cur else { continue };
                if *cg != g || pcm.generation() != g {
                    continue; // old generation: not decoded
                }
                out.clear();
                dec.as_mut().ok_or_else(|| anyhow!("audio sample before moov"))?.0.decode(Some(&au), &mut out)?;
                // Cut the samples before the target (seek, track switch), and at the start
                // the priming before presentation time 0 (G7-AV).
                let frames = out.len() / crate::audio::OUT_CH;
                let skip = cut_frames(pts, *target, frames);
                let at = pts + skip as i64 * 1_000_000 / OUT_RATE as i64;
                tail_at = Some(pts + frames as i64 * 1_000_000 / OUT_RATE as i64);
                let at = st.feed(at, &out[skip * crate::audio::OUT_CH..], &mut sped)?;
                pcm.push_at(g, Some(at), &sped, Some(lang));
                if skip < frames {
                    sh.trace(AUDIO, TR_OUT, g);
                }
            }
            AuMsg::End(g) => {
                let Some((cg, lang, target)) = &cur else { continue };
                if *cg != g {
                    continue;
                }
                if let Some((d, _)) = dec.as_mut() {
                    out.clear();
                    d.decode(None, &mut out)?;
                    // The flush output follows the last AU: cut it before the target too, so
                    // a switch target after the end of the stream gets no sample (TD-SWITCH-END).
                    match tail_at {
                        Some(t) => {
                            let skip = cut_frames(t, *target, out.len() / crate::audio::OUT_CH);
                            let at = t + skip as i64 * 1_000_000 / OUT_RATE as i64;
                            let at = st.feed(at, &out[skip * crate::audio::OUT_CH..], &mut sped)?;
                            pcm.push_at(g, Some(at), &sped, Some(lang))
                        }
                        None => pcm.push_gen(g, &out, Some(lang)),
                    };
                }
                // The rest in the speed filter (none at 1x).
                if let Some(at) = st.finish(&mut sped)? {
                    pcm.push_at(g, Some(at), &sped, Some(lang));
                }
                pcm.end_gen(g);
                sh.audio_end_gen.store(g, Ordering::SeqCst);
                sh.wake();
            }
        }
    }
    Ok(())
}

/// CDM thread. The whole CDM lives here (CDM objects do not cross threads).
#[allow(clippy::too_many_arguments)]
fn cdm_main(
    sh: &Shared,
    vrx: Receiver<Msg>,
    ftx: SyncSender<VOut>,
    arx: Option<Receiver<Msg>>,
    autx: Option<SyncSender<AuMsg>>,
    pcm: Option<Arc<Pcm>>,
    inject: Vec<u32>,
    pssh: &[u8],
    mut license: Box<dyn LicenseProvider>,
    langs: Vec<Arc<str>>,
    low_kid: Option<Option<[u8; 16]>>,
    clear: bool,
) {
    let mut v = new_video_track(vrx, ftx, inject);
    let mut a = new_audio_track(arx, autx, langs);
    if clear {
        // No CDM, no license, no release (decision 59 supplements 3, 4).
        let mut d = Libav::default();
        if low_kid.is_some() {
            *sh.lowres.lock().unwrap() = lowres_after_license(&[], low_kid.flatten());
        }
        if let Err(e) = cdm_loop(&mut d, sh, &mut v, &mut a, pcm.as_deref()) {
            sh.fail(format!("解碼失敗，已停止播放（{e:#}）。請關閉視窗後重新播放。"));
        }
        drop(v);
        drop(a);
        sh.wake();
        return;
    }
    let mut c = match cdm::Cdm::load(crate::DEFAULT_CDM, &crate::storage_dir()) {
        Ok(c) => c,
        Err(e) => return sh.fail(format!("無法載入 CDM，已停止播放（{e:#}）。請確認已安裝 Chrome。")),
    };
    licensed(
        sh,
        &mut c,
        &mut *license,
        |l, c| l.license(c, pssh),
        |c| {
            if let Some(kid) = low_kid {
                let l = lowres_after_license(&c.keys(), kid);
                match l {
                    Lowres::Off(r) => eprintln!("[engine] seek lowres=off reason={r}"),
                    _ => eprintln!("[engine] seek lowres: key of the low-resolution file usable"),
                }
                *sh.lowres.lock().unwrap() = l;
            }
            cdm_loop(c, sh, &mut v, &mut a, pcm.as_deref())
        },
        |l| {
            l.release();
        },
    );
    // Close the channels first so the GUI and the audio decoder see the end.
    drop(v);
    drop(a);
    sh.wake();
    drop(c);
}

fn new_video_track(vrx: Receiver<Msg>, ftx: SyncSender<VOut>, inject: Vec<u32>) -> VideoTrack {
    VideoTrack {
        rx: vrx,
        tx: Some(ftx),
        g: 0,
        target: UNSET,
        info: None,
        cur: None,
        pending: None,
        flushing: false,
        done: false,
        inject,
        fails_in_row: 0,
        last_ts: None,
        fed: 0,
        dec_at: None,
        track: V_MAIN,
        fed_since_init: false,
        switch_to: None,
        moov: Vec::new(),
        log_back: false,
    }
}

fn new_audio_track(arx: Option<Receiver<Msg>>, autx: Option<SyncSender<AuMsg>>, langs: Vec<Arc<str>>) -> Option<AudioTrack> {
    match (arx, autx) {
        (Some(rx), Some(tx)) => Some(AudioTrack {
            rx,
            tx: Some(tx),
            g: 0,
            target: UNSET,
            langs,
            timescale: 0,
            trex_dur: 0,
            origin: 0,
            logged: None,
            crypto: None,
            moov: Vec::new(),
            cur: None,
            pending: None,
            done: false,
            plain: Vec::new(),
        }),
        _ => None,
    }
}

/// License lifecycle on the CDM thread. `get` (the license) runs once, unless playback was
/// stopped before. When it fails, its error is shown as is and `release` is not called (no
/// license). Else `run` (the decode loop) runs, and then `release` runs exactly once, however
/// `run` ended: stop (window closed, `Q`, end of play, Ctrl-C) or an error.
/// Errors are reported before `release`, so the cause is on stderr first.
fn licensed<C, L: ?Sized>(
    sh: &Shared,
    c: &mut C,
    lic: &mut L,
    get: impl FnOnce(&mut L, &mut C) -> Result<()>,
    run: impl FnOnce(&mut C) -> Result<()>,
    release: impl FnOnce(&mut L),
) {
    // Set before the stop check: a `shutdown` that runs between the check and the request
    // still sees it and prints the wait message (G7-PLAY review N2).
    sh.licensing.store(true, Ordering::SeqCst);
    if sh.stopped() {
        sh.licensing.store(false, Ordering::SeqCst);
        return;
    }
    let got = get(lic, c);
    sh.licensing.store(false, Ordering::SeqCst);
    if let Err(e) = got {
        return sh.fail(format!("{e:#}"));
    }
    if let Err(e) = run(c) {
        sh.fail(format!("解密或解碼失敗，已停止播放（{e:#}）。請關閉視窗後重新播放。"));
    }
    release(lic);
}

fn cdm_loop<D: Dec>(c: &mut D, sh: &Shared, v: &mut VideoTrack, a: &mut Option<AudioTrack>, pcm: Option<&Pcm>) -> Result<()> {
    loop {
        if sh.stopped() || sh.failed() {
            return Ok(());
        }
        let (vg, vt, ag, at) = {
            let r = sh.req.lock().unwrap();
            (r.g[VIDEO], r.target[VIDEO], r.g[AUDIO], r.target[AUDIO])
        };
        if vg != v.g {
            v.restart(c, sh, vg, vt);
        }
        if let Some(a) = a.as_mut()
            && ag != a.g
        {
            a.restart(ag, at);
        }
        // During a track switch: the new track's PCM (the old one is not refilled).
        let audio_low = pcm.is_some_and(|p| p.fill_frames() < AUDIO_LOW_FRAMES);
        let mut progressed = false;
        for audio in [audio_low, !audio_low] {
            progressed = if audio { audio_step(a, c, sh)? } else { v.step(c, sh)? };
            if progressed {
                break;
            }
        }
        if !progressed {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

fn audio_step<D: Dec>(a: &mut Option<AudioTrack>, c: &mut D, sh: &Shared) -> Result<bool> {
    match a {
        Some(a) => a.step(c, sh),
        None => Ok(false),
    }
}

struct Cur {
    frag: Frag,
    samples: Vec<mp4::FragSample>,
    next: usize,
}

struct VideoTrack {
    rx: Receiver<Msg>,
    /// None once the View has gone.
    tx: Option<SyncSender<VOut>>,
    /// Generation being decoded, and the pts in µs before which frames are dropped.
    g: u64,
    target: i64,
    /// Track info, Annex B parameter sets, trex default sample duration, edit list origin
    /// in µs (`mp4::EditList::origin_us`).
    info: Option<(mp4::VideoInfo, Vec<u8>, u32, i64)>,
    cur: Option<Cur>,
    /// Decoded frame (or the end mark) waiting for room in the frame channel.
    pending: Option<VOut>,
    flushing: bool,
    /// The end of this generation was sent; idle until the next one.
    done: bool,
    inject: Vec<u32>,
    fails_in_row: u32,
    last_ts: Option<i64>,
    /// Samples given to the decoder in this generation, and when the last decode call
    /// started (only for `SeekTrace`).
    fed: u64,
    dec_at: Option<Instant>,
    /// File the decoder is configured for (`V_MAIN`, `V_LOW`; plan A).
    track: usize,
    /// A sample went to the decoder since it was configured or reset.
    fed_since_init: bool,
    /// Plan A switch, or another HLS init segment, in the middle of a generation: (moov,
    /// track, fragment number) to configure once the decoder has given out the frames of
    /// the old one (flush).
    switch_to: Option<(Vec<u8>, usize, u32)>,
    /// moov the decoder is configured for.
    moov: Vec<u8>,
    /// Log the first frame after the switch back to the main file.
    log_back: bool,
}

impl VideoTrack {
    /// New generation (seek): drop the work in progress and reset the CDM decoder. Old
    /// messages still in the channel are dropped as they come.
    fn restart<D: Dec>(&mut self, c: &mut D, sh: &Shared, g: u64, target: i64) {
        if let Some(VOut::Frame(..)) = self.pending.take() {
            sh.frames_q.fetch_sub(1, Ordering::SeqCst);
        }
        self.g = g;
        self.target = target;
        self.cur = None;
        self.flushing = false;
        self.done = false;
        self.fails_in_row = 0;
        self.last_ts = None;
        self.fed = 0;
        self.switch_to = None;
        self.log_back = false;
        if self.info.is_some() {
            c.reset_video();
        }
        self.fed_since_init = false;
    }

    /// Configure the decoder for the file of `moov` (`track`: `V_MAIN` or `V_LOW`) from
    /// fragment `seq` on.
    fn configure<D: Dec>(&mut self, c: &mut D, moov: &[u8], track: usize, seq: u32) -> Result<()> {
        let vi = mp4::video_info(moov)?;
        let first = self.info.is_none();
        let t0 = Instant::now();
        if !first {
            c.deinit_video();
        }
        c.init_video(&vi)?;
        if first {
            eprintln!("video {}x{} timescale {}", vi.width, vi.height, vi.timescale);
        }
        // Decision 54: every video sample, clear parts included, goes through the CDM. One
        // line per init segment (DEF-DSN-MULTIMAP).
        let scheme = vi.crypto.as_ref().map_or("clear", |c| if &c.scheme == b"cbcs" { "cbcs" } else { "cenc" });
        eprintln!("[video] path={} scheme={scheme} segment={seq} {}x{}", c.path(), vi.width, vi.height);
        if !first {
            let which = if track == V_LOW { "low-resolution" } else { "main" };
            eprintln!("[engine] video decoder {}x{} ({which} file, generation {}) in {:.1} ms", vi.width, vi.height, self.g, t0.elapsed().as_secs_f64() * 1000.0);
        }
        let (ps, len_size) = mp4::avcc_annexb(&vi.avcc);
        if len_size != 4 {
            bail!("NAL length size {len_size} not supported");
        }
        let trex = mp4::trex_default_duration(moov).unwrap_or(0);
        let origin = if first { edit_origin("video", moov)? } else { mp4::edit_list(moov)?.map_or(0, |e| e.origin_us) };
        self.info = Some((vi, ps, trex, origin));
        self.track = track;
        self.moov = moov.to_vec();
        self.fed_since_init = false;
        Ok(())
    }

    /// Do one unit of work. Returns false when blocked or idle.
    fn step<D: Dec>(&mut self, c: &mut D, sh: &Shared) -> Result<bool> {
        let Some(tx) = &self.tx else { return Ok(false) };
        if let Some(m) = self.pending.take() {
            match tx.try_send(m) {
                Ok(()) => sh.frame_sent(),
                Err(TrySendError::Full(m)) => {
                    self.pending = Some(m);
                    return Ok(false);
                }
                Err(TrySendError::Disconnected(m)) => {
                    if let VOut::Frame(..) = m {
                        sh.frames_q.fetch_sub(1, Ordering::SeqCst);
                    }
                    self.tx = None;
                }
            }
            return Ok(true);
        }
        if self.done {
            return Ok(false);
        }
        if self.switch_to.is_some() {
            // Plan A: the last frames of the other file first, then the new configuration.
            match c.decode(None, 0)? {
                Some(f) => self.emit(f, sh),
                None => {
                    let (moov, t, seq) = self.switch_to.take().unwrap();
                    self.configure(c, &moov, t, seq)?;
                    self.log_back = t == V_MAIN;
                }
            }
            return Ok(true);
        }
        if self.flushing {
            match c.decode(None, 0)? {
                Some(f) => self.emit(f, sh),
                None => {
                    self.flushing = false;
                    self.done = true;
                    self.pending = Some(VOut::End(self.g));
                }
            }
            return Ok(true);
        }
        if let Some(cur) = &self.cur {
            if cur.next < cur.samples.len() {
                return Ok(self.decode_next(c, sh));
            } else {
                // Whole fragment decoded.
                self.fails_in_row = 0;
                self.cur = None;
            }
            return Ok(true);
        }
        match sh.frag_recv(VIDEO, &self.rx) {
            Ok(Msg::Init(g, moov, t, seq)) if g == self.g => {
                let action = init_action(self.info.is_some(), self.fed_since_init, (self.track, &self.moov), (t, &moov));
                // Another init segment of the same file (HLS part): its key must be in the
                // license; no new license is asked (DEF-DSN-MULTIMAP, decision 54).
                if action != InitAction::Keep
                    && self.info.is_some()
                    && t == self.track
                    && let Err(m) = key_licensed(&c.keys(), mp4::video_info(&moov)?.crypto.as_ref(), seq)
                {
                    sh.fail(m);
                    self.done = true;
                    return Ok(false);
                }
                match action {
                    InitAction::Configure => self.configure(c, &moov, t, seq)?,
                    InitAction::Drain => self.switch_to = Some((moov, t, seq)),
                    InitAction::Keep => {}
                }
            }
            Ok(Msg::Frag(g, frag)) if g == self.g => {
                sh.trace(VIDEO, TR_CDM, g);
                let (vi, _, trex, _) = self.info.as_ref().ok_or_else(|| anyhow!("video moof before moov"))?;
                let samples = frag.samples(vi.crypto.as_ref(), *trex)?;
                self.cur = Some(Cur { frag, samples, next: 0 });
            }
            Ok(Msg::End(g)) if g == self.g => self.flushing = true,
            Ok(_) => {} // older generation: dropped
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => {
                // Download thread gone (stop): nothing more will come.
                self.done = true;
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Decode one sample. A decode error skips the rest of the fragment and resets the
    /// decoder (REQ-PLAY-083). False when the sample's bytes have not arrived yet.
    fn decode_next<D: Dec>(&mut self, c: &mut D, sh: &Shared) -> bool {
        let (vi, ps, _, origin) = self.info.as_ref().unwrap();
        let cur = self.cur.as_mut().unwrap();
        let first = cur.next == 0;
        let s = &mut cur.samples[cur.next];
        let Some(data) = cur.frag.buf.get(s.off, s.size) else { return false };
        cur.next += 1;
        self.fed_since_init = true;
        if sh.trace.is_some() {
            self.fed += 1;
            self.dec_at = Some(Instant::now());
        }
        let seq = cur.frag.seq;
        let r = if first && cur.frag.moof_start == 0 && self.inject.contains(&seq) {
            Err(anyhow!("injected decode error (NFVIEW_INJECT_DECODE_ERR)"))
        } else {
            decode_sample(c, vi, ps, *origin - cur.frag.shift, data, s)
        };
        match r {
            Ok(Some(f)) => self.emit(f, sh),
            Ok(None) => {}
            Err(e) => {
                let n = sh.decode_errors.fetch_add(1, Ordering::SeqCst) + 1;
                self.fails_in_row += 1;
                self.cur = None;
                c.reset_video();
                eprintln!("[engine] video fragment {seq}: {e:#}; fragment skipped, decoder reset (decode errors={n}, in a row={})", self.fails_in_row);
                if self.fails_in_row >= FAIL_LIMIT {
                    sh.fail(format!("影片連續 {FAIL_LIMIT} 個片段解碼失敗，已停止播放。請關閉視窗後重新播放；如果一直發生，請回報問題。"));
                }
            }
        }
        true
    }

    fn emit(&mut self, f: cdm::VideoFrame, sh: &Shared) {
        // After a seek, frames before the target are dropped (pts, not dts).
        if self.target != UNSET && f.ts < self.target {
            return;
        }
        // CDM outputs in display order (G3-VIDEO); no reorder buffer. Count violations.
        if self.last_ts.is_some_and(|l| f.ts <= l) {
            sh.nonmono.fetch_add(1, Ordering::Relaxed);
        }
        self.last_ts = Some(f.ts);
        if self.log_back {
            self.log_back = false;
            let after = sh.req.lock().unwrap().seek_at.map_or("-".into(), |t| format!("{:.1}", t.elapsed().as_secs_f64() * 1000.0));
            eprintln!("[engine] seek lowres end generation {}: back to {}x{} at pts={:.3}s, {after} ms after the seek", self.g, f.width, f.height, f.ts as f64 / 1e6);
        }
        sh.trace(VIDEO, TR_OUT, self.g);
        if let Some(t) = &sh.trace {
            t.put(VIDEO, TR_FED, self.g, self.fed);
            if let Some(at) = self.dec_at {
                t.put(VIDEO, TR_DEC, self.g, t.us(at));
            }
        }
        sh.frame_decoded();
        self.pending = Some(VOut::Frame(self.g, f));
    }
}

/// The decoder of the decode thread: the CDM (`DecryptAndDecodeFrame`, `Decrypt`), or libav for
/// a clear title (`Libav`). The CDM calls are the same as before.
trait Dec {
    /// `[video] path=` word.
    fn path(&self) -> &'static str;
    /// Keys of the license (none for libav).
    fn keys(&self) -> Vec<(Vec<u8>, u32)>;
    fn init_video(&mut self, vi: &mp4::VideoInfo) -> Result<()>;
    fn deinit_video(&mut self);
    fn reset_video(&mut self);
    /// One sample (Annex B, SPS/PPS before every IDR), or `None` to drain. At most one frame.
    fn decode(&mut self, s: Option<&cdm::Sample>, ts: i64) -> Result<Option<cdm::VideoFrame>>;
    fn decrypt(&mut self, s: &cdm::Sample, ts: i64, out: &mut Vec<u8>) -> Result<()>;
}

impl Dec for cdm::Cdm {
    fn path(&self) -> &'static str {
        "cdm"
    }
    fn keys(&self) -> Vec<(Vec<u8>, u32)> {
        cdm::Cdm::keys(self)
    }
    fn init_video(&mut self, vi: &mp4::VideoInfo) -> Result<()> {
        let cbcs = vi.crypto.as_ref().is_some_and(|c| &c.scheme == b"cbcs");
        self.init_video_h264(vi.width, vi.height, &[], cbcs)
    }
    fn deinit_video(&mut self) {
        cdm::Cdm::deinit_video(self)
    }
    fn reset_video(&mut self) {
        self.reset_decoder(cdm::StreamType::Video)
    }
    fn decode(&mut self, s: Option<&cdm::Sample>, ts: i64) -> Result<Option<cdm::VideoFrame>> {
        cdm::Cdm::decode(self, s, ts)
    }
    fn decrypt(&mut self, s: &cdm::Sample, ts: i64, out: &mut Vec<u8>) -> Result<()> {
        cdm::Cdm::decrypt(self, s, ts, out)
    }
}

/// libav H.264 for a clear title (`clear_path`). Annex B input with the parameter sets in band
/// (no avcC). The pictures it gives out wait in `out`; one goes back per call, as the CDM does.
#[derive(Default)]
struct Libav {
    dec: Option<crate::ffdec::H264>,
    out: VecDeque<cdm::VideoFrame>,
    /// `None` was sent since the decoder was made: no more input until a reset.
    drained: bool,
}

impl Libav {
    fn open(&mut self) -> Result<()> {
        self.dec = None;
        self.out.clear();
        self.drained = false;
        self.dec = Some(crate::ffdec::H264::new(&[], 0)?);
        Ok(())
    }
}

impl Dec for Libav {
    fn path(&self) -> &'static str {
        "libav"
    }
    fn keys(&self) -> Vec<(Vec<u8>, u32)> {
        Vec::new()
    }
    fn init_video(&mut self, vi: &mp4::VideoInfo) -> Result<()> {
        if vi.crypto.is_some() {
            bail!("encrypted video init segment on the libav path");
        }
        self.open()
    }
    fn deinit_video(&mut self) {
        self.dec = None;
        self.out.clear();
    }
    fn reset_video(&mut self) {
        if self.dec.is_some()
            && let Err(e) = self.open()
        {
            eprintln!("[engine] libav decoder reset failed: {e:#}");
        }
    }
    fn decode(&mut self, s: Option<&cdm::Sample>, ts: i64) -> Result<Option<cdm::VideoFrame>> {
        let dec = self.dec.as_mut().ok_or_else(|| anyhow!("libav decoder not open"))?;
        match s {
            Some(s) => {
                if !s.key_id.is_empty() || !s.iv.is_empty() {
                    bail!("encrypted video sample on the libav path");
                }
                let mut v = Vec::new();
                dec.decode(Some(s.data), ts, &mut v)?;
                self.out.extend(v);
            }
            None if !self.drained => {
                self.drained = true;
                let mut v = Vec::new();
                dec.decode(None, 0, &mut v)?;
                self.out.extend(v);
            }
            None => {}
        }
        Ok(self.out.pop_front())
    }
    fn decrypt(&mut self, _s: &cdm::Sample, _ts: i64, _out: &mut Vec<u8>) -> Result<()> {
        bail!("encrypted audio sample on the libav path")
    }
}

/// What the video decoder does with a `Msg::Init`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InitAction {
    /// Same file and moov: nothing.
    Keep,
    /// Configure now (first moov, or no sample given to the decoder since the last one).
    Configure,
    /// Give out the frames of the old moov first (`VideoTrack::switch_to`), then configure.
    Drain,
}

/// `InitAction` for a new (track, moov) when the decoder is configured (`configured`) for
/// `cur` and has had samples since (`fed`). Another moov of the same track is a change too:
/// an HLS part with its own init segment (DEF-DSN-MULTIMAP).
fn init_action(configured: bool, fed: bool, cur: (usize, &[u8]), new: (usize, &[u8])) -> InitAction {
    if !configured {
        InitAction::Configure
    } else if cur == new {
        InitAction::Keep
    } else if fed {
        InitAction::Drain
    } else {
        InitAction::Configure
    }
}

/// Error message when the key of an init segment from fragment `seq` (`crypto`, None: clear)
/// is not a usable key of the license (`cdm::Cdm::keys`).
fn key_licensed(keys: &[(Vec<u8>, u32)], crypto: Option<&mp4::TrackCrypto>, seq: u32) -> Result<(), String> {
    match crypto {
        Some(cr) if !keys.iter().any(|(id, st)| id[..] == cr.kid[..] && *st == cdm::KEY_USABLE) => {
            eprintln!("[engine] init segment from fragment {seq}: key not in the license");
            Err("這部片有一部分的金鑰不在授權中，已停止播放。".into())
        }
        _ => Ok(()),
    }
}

/// Decrypt and decode one video sample inside the CDM (DecryptAndDecodeFrame only).
/// `data`: the sample's bytes. `origin`: edit list origin in µs.
fn decode_sample<D: Dec>(c: &mut D, vi: &mp4::VideoInfo, ps: &[u8], origin: i64, mut data: Vec<u8>, s: &mut mp4::FragSample) -> Result<Option<cdm::VideoFrame>> {
    let pts_us = presentation_us(s.dts, s.cto, vi.timescale, origin);
    // Annex B like Chrome feeds the CDM; SPS/PPS before every IDR.
    if mp4::avc_to_annexb(&mut data)? {
        let mut v = ps.to_vec();
        v.extend_from_slice(&data);
        data = v;
        if !s.subs.is_empty() {
            s.subs[0] += ps.len() as u32;
        } else if s.encrypted {
            s.subs = vec![ps.len() as u32, s.size as u32];
        }
    }
    c.decode(Some(&cdm_sample(vi, &data, s)), pts_us)
}

/// The CDM sample of video sample `s` (bytes `data`) of the track `vi`. A clear moov (an
/// HLS part without key, the clear lead) gives no key id and no IV: the CDM decodes it all
/// the same (decision 54).
fn cdm_sample<'a>(vi: &'a mp4::VideoInfo, data: &'a [u8], s: &'a mp4::FragSample) -> cdm::Sample<'a> {
    let (kid, scheme): (&[u8], _) = match &vi.crypto {
        Some(cr) if &cr.scheme == b"cbcs" => (&cr.kid, cdm::Scheme::Cbcs { crypt: cr.crypt, skip: cr.skip }),
        Some(cr) => (&cr.kid, cdm::Scheme::Cenc),
        None => (&[], cdm::Scheme::Cenc),
    };
    let iv: &[u8] = if s.encrypted { &s.iv } else { &[] };
    cdm::Sample { data, key_id: kid, iv, subsamples: &s.subs, scheme }
}

struct AudioTrack {
    rx: Receiver<Msg>,
    tx: Option<SyncSender<AuMsg>>,
    /// Generation being decrypted, and the media time in µs before which PCM is cut.
    g: u64,
    target: i64,
    langs: Vec<Arc<str>>,
    timescale: u32,
    trex_dur: u32,
    /// Edit list origin in µs of the current track (`mp4::EditList::origin_us`).
    origin: i64,
    /// Track whose edit list line was printed last.
    logged: Option<usize>,
    crypto: Option<mp4::TrackCrypto>,
    /// moov of the last `Msg::Init` (DEF-DSN-MULTIMAP: an HLS part with another one).
    moov: Vec<u8>,
    cur: Option<Cur>,
    pending: Option<AuMsg>,
    /// The end of this generation was sent; idle until the next one.
    done: bool,
    plain: Vec<u8>,
}

impl AudioTrack {
    /// New generation (seek, track switch): drop the work in progress.
    fn restart(&mut self, g: u64, target: i64) {
        self.g = g;
        self.target = target;
        self.cur = None;
        self.pending = None;
        self.done = false;
        self.timescale = 0;
    }

    fn step<D: Dec>(&mut self, c: &mut D, sh: &Shared) -> Result<bool> {
        let Some(tx) = &self.tx else { return Ok(false) };
        if let Some(m) = self.pending.take() {
            match tx.try_send(m) {
                Ok(()) => {}
                Err(TrySendError::Full(m)) => {
                    self.pending = Some(m);
                    return Ok(false);
                }
                Err(TrySendError::Disconnected(_)) => self.tx = None,
            }
            return Ok(true);
        }
        if self.done {
            return Ok(false);
        }
        if let Some(cur) = &mut self.cur {
            if cur.next >= cur.samples.len() {
                self.cur = None;
                return Ok(true);
            }
            let s = &cur.samples[cur.next];
            let Some(data) = cur.frag.buf.get(s.off, s.size) else { return Ok(false) };
            cur.next += 1;
            let pts = presentation_us(s.dts, s.cto, self.timescale, self.origin - cur.frag.shift);
            if self.target == UNSET && sh.audio_origin_us.load(Ordering::SeqCst) == UNSET {
                // The priming before 0 is cut (`cut_frames`): the first sample heard is at 0.
                sh.audio_origin_us.store(pts.max(0), Ordering::SeqCst);
            }
            let au = match (&self.crypto, s.encrypted) {
                (Some(tc), true) => {
                    let scheme = match &tc.scheme {
                        b"cbcs" => cdm::Scheme::Cbcs { crypt: tc.crypt, skip: tc.skip },
                        _ => cdm::Scheme::Cenc,
                    };
                    let smp = cdm::Sample { data: &data, key_id: &tc.kid, iv: &s.iv, subsamples: &s.subs, scheme };
                    c.decrypt(&smp, s.dts as i64, &mut self.plain)?;
                    self.plain.clone()
                }
                _ => data,
            };
            self.pending = Some(AuMsg::Au { g: self.g, au, pts });
            return Ok(true);
        }
        match sh.frag_recv(AUDIO, &self.rx) {
            Ok(Msg::Init(g, moov, track, seq)) if g == self.g => {
                let ai = mp4::audio_info(&moov)?;
                // The libav path: an encrypted track stops the play (no other path, decision 54).
                if ai.crypto.is_some() && c.path() == "libav" {
                    eprintln!("[engine] audio init segment from fragment {seq} is encrypted on the libav path: stopped");
                    sh.fail("這段影片有加密的部分，已停止播放。".into());
                    self.done = true;
                    return Ok(false);
                }
                // Another init segment of the same track (HLS part): its key must be in the
                // license (DEF-DSN-MULTIMAP). The decode thread only flushes for the same
                // AudioSpecificConfig; the clock and the PCM queue go on.
                if self.logged == Some(track)
                    && moov != self.moov
                    && let Err(m) = key_licensed(&c.keys(), ai.crypto.as_ref(), seq)
                {
                    sh.fail(m);
                    self.done = true;
                    return Ok(false);
                }
                self.moov = moov.clone();
                self.timescale = ai.timescale;
                self.crypto = ai.crypto;
                self.trex_dur = mp4::trex_default_duration(&moov).unwrap_or(0);
                self.origin = match self.logged {
                    Some(t) if t == track => mp4::edit_list(&moov)?.map_or(0, |e| e.origin_us),
                    _ => edit_origin("audio", &moov)?,
                };
                self.logged = Some(track);
                let lang = self.langs.get(track).cloned().unwrap_or_else(|| Arc::from("-"));
                self.pending = Some(AuMsg::Start { g, asc: ai.asc, lang, target: self.target });
            }
            Ok(Msg::Frag(g, frag)) if g == self.g => {
                sh.trace(AUDIO, TR_CDM, g);
                if self.timescale == 0 {
                    bail!("audio moof before moov");
                }
                let samples = frag.samples(self.crypto.as_ref(), self.trex_dur)?;
                self.cur = Some(Cur { frag, samples, next: 0 });
            }
            Ok(Msg::End(g)) if g == self.g => {
                self.done = true;
                self.pending = Some(AuMsg::End(g));
            }
            Ok(_) => {} // older generation: dropped
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => {
                self.done = true;
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Presentation time in µs of a sample: media pts (dts + cto) in `timescale` units minus
/// the edit list origin (`mp4::EditList::origin_us`). Saturates instead of overflowing.
fn presentation_us(dts: u64, cto: i64, timescale: u32, origin: i64) -> i64 {
    let us = (dts as i128 + cto as i128) * 1_000_000 / timescale.max(1) as i128 - origin as i128;
    us.clamp(i64::MIN as i128 + 1, i64::MAX as i128) as i64
}

/// Target in µs of the new track for a switch at clock `c` while the old PCM ends at
/// `old_end`: `SWITCH_LEAD_US` after the clock, but not after the old PCM's end (no hole
/// between them), and not before the clock.
fn switch_target(c: i64, old_end: i64) -> i64 {
    (c + SWITCH_LEAD_US).min(old_end).max(c)
}

/// Output frames to drop at the front of an AU of `frames` frames at presentation time
/// `pts` µs: the part before the seek target, or before 0 at the start (`target` UNSET:
/// the AAC priming, G7-AV).
fn cut_frames(pts: i64, target: i64, frames: usize) -> usize {
    let cut = if target == UNSET { 0 } else { target };
    if pts >= cut {
        return 0;
    }
    ((cut.saturating_sub(pts) as f64 * OUT_RATE as f64 / 1e6).round() as usize).min(frames)
}

/// Edit list origin in µs of the track in `moov`, and its log line (G7-AV).
fn edit_origin(stream: &str, moov: &[u8]) -> Result<i64> {
    Ok(match mp4::edit_list(moov)? {
        Some(e) => {
            eprintln!("[engine] edit list {stream} media_time={:.6} empty={:.6}", e.media_time_secs(), e.empty_secs());
            e.origin_us
        }
        None => {
            eprintln!("[engine] edit list {stream} none");
            0
        }
    })
}

/// Box list `(type, start, end)` in `b[from..to]`. A size that overflows, is smaller than
/// its header, or runs past `to` stops the parse with an error.
fn boxes(b: &[u8], from: usize, to: usize) -> Result<Vec<([u8; 4], usize, usize)>> {
    if to > b.len() {
        bail!("box range end {to} past the buffer ({})", b.len());
    }
    let mut v = Vec::new();
    let mut o = from;
    while o.checked_add(8).is_some_and(|h| h <= to) {
        let mut hl = 8;
        let mut size = u32::from_be_bytes(b[o..o + 4].try_into().unwrap()) as u64;
        if size == 1 {
            if o + 16 > to {
                bail!("box at {o}: truncated 64-bit size");
            }
            size = u64::from_be_bytes(b[o + 8..o + 16].try_into().unwrap());
            hl = 16;
        } else if size == 0 {
            size = (to - o) as u64;
        }
        match usize::try_from(size).ok().and_then(|n| o.checked_add(n)) {
            Some(e) if size >= hl && e <= to => {
                v.push((b[o + 4..o + 8].try_into().unwrap(), o, e));
                o = e;
            }
            _ => bail!("box at {o}: bad size {size} (header {hl}, range end {to})"),
        }
    }
    Ok(v)
}

/// Movie duration in µs from `mvhd`, or from `mvex/mehd` when `mvhd` says 0 (fragmented files).
fn movie_duration_us(moov: &[u8]) -> Option<i64> {
    let be = |o: usize, n: usize| -> Option<u64> {
        let s = moov.get(o..o + n)?;
        Some(s.iter().fold(0u64, |a, &x| (a << 8) | x as u64))
    };
    let top = boxes(moov, 8, moov.len()).ok()?;
    let &(_, ms, _) = top.iter().find(|(t, _, _)| t == b"mvhd")?;
    let (timescale, mut dur) = if be(ms + 8, 1)? == 1 { (be(ms + 28, 4)?, be(ms + 32, 8)?) } else { (be(ms + 20, 4)?, be(ms + 24, 4)?) };
    if dur == 0 {
        let &(_, xs, xe) = top.iter().find(|(t, _, _)| t == b"mvex")?;
        let inner = boxes(moov, xs + 8, xe).ok()?;
        let &(_, hs, _) = inner.iter().find(|(t, _, _)| t == b"mehd")?;
        dur = if be(hs + 8, 1)? == 1 { be(hs + 12, 8)? } else { be(hs + 12, 4)? };
    }
    if timescale == 0 || dur == 0 {
        return None;
    }
    Some((dur as u128 * 1_000_000 / timescale as u128) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fake license provider: counts `license` and `release` calls.
    #[derive(Default)]
    struct FakeLicense {
        fail: bool,
        licensed: u32,
        released: u32,
    }

    /// One CDM thread run with `FakeLicense`: (provider, decode loop runs, error shown).
    fn run_licensed(sh: &Shared, fail: bool, end: impl FnOnce(&Shared) -> Result<()>) -> (FakeLicense, u32, Option<String>) {
        let mut l = FakeLicense { fail, ..Default::default() };
        let mut runs = 0;
        licensed(
            sh,
            &mut (),
            &mut l,
            |l, _| {
                l.licensed += 1;
                if l.fail { Err(anyhow!("無法取得播放授權（測試）")) } else { Ok(()) }
            },
            |_| {
                runs += 1;
                end(sh)
            },
            |l| l.released += 1,
        );
        (l, runs, sh.error.lock().unwrap().clone())
    }

    #[test]
    fn license_once_release_once_on_every_end() {
        // Window closed, `Q`, end of play (play limit): the ui closes and `Engine::finish`
        // sets `stop`; the decode loop returns Ok. Ctrl-C: `Stopper::stop`, then the same.
        for how in ["window closed", "Q", "end of play", "Ctrl-C"] {
            let sh = Shared::new(0);
            let (l, runs, err) = run_licensed(&sh, false, |sh| {
                if how == "Ctrl-C" {
                    sh.interrupted.store(true, Ordering::SeqCst);
                }
                sh.stop.store(true, Ordering::SeqCst);
                Ok(())
            });
            assert_eq!((l.licensed, runs, l.released, err), (1, 1, 1, None), "{how}");
        }
        // Error: the decode loop fails; the error is shown, then the license is released.
        let sh = Shared::new(0);
        let (l, runs, err) = run_licensed(&sh, false, |_| Err(anyhow!("decode failed")));
        assert_eq!((l.licensed, runs, l.released), (1, 1, 1));
        assert!(err.unwrap().contains("decode failed"));
    }

    #[test]
    fn license_error_is_shown_without_release() {
        let sh = Shared::new(0);
        let (l, runs, err) = run_licensed(&sh, true, |_| panic!("decode loop must not run"));
        assert_eq!((l.licensed, runs, l.released), (1, 0, 0));
        // The provider's message is shown as is.
        assert_eq!(err.as_deref(), Some("無法取得播放授權（測試）"));
    }

    #[test]
    fn licensing_flag_only_during_the_request() {
        let sh = Shared::new(0);
        let mut seen = false;
        licensed(
            &sh,
            &mut (),
            &mut (),
            |_, _| {
                seen = sh.licensing.load(Ordering::SeqCst);
                Ok(())
            },
            |_| Ok(()),
            |_| {},
        );
        assert!(seen && !sh.licensing.load(Ordering::SeqCst));
    }

    /// G7-PLAY review F1: a failed index download names no URL query (token).
    #[test]
    fn download_error_hides_url_query() {
        for sidx in [None, Some((10, 20))] {
            let e = format!("{:#}", load_index(&Track { url: "http://127.0.0.1:9/x?t=SECRET".into(), sidx }).err().unwrap());
            assert!(!e.contains("SECRET"), "{e}");
        }
    }

    #[test]
    fn stopped_before_license_asks_none() {
        let sh = Shared::new(0);
        sh.stop.store(true, Ordering::SeqCst);
        let (l, runs, err) = run_licensed(&sh, false, |_| Ok(()));
        assert_eq!((l.licensed, runs, l.released, err), (0, 0, 0, None));
        assert!(!sh.licensing.load(Ordering::SeqCst), "flag cleared when no request is sent (N2)");
    }

    fn bx(t: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(t);
        v.extend_from_slice(body);
        v
    }

    fn mvhd_v0(timescale: u32, dur: u32) -> Vec<u8> {
        let mut b = vec![0u8; 4 + 8];
        b.extend_from_slice(&timescale.to_be_bytes());
        b.extend_from_slice(&dur.to_be_bytes());
        b.resize(100, 0);
        bx(b"mvhd", &b)
    }

    #[test]
    fn duration_from_mvhd() {
        let moov = bx(b"moov", &mvhd_v0(1000, 90_500));
        assert_eq!(movie_duration_us(&moov), Some(90_500_000));
    }

    #[test]
    fn duration_from_mehd_when_mvhd_is_zero() {
        // Sintel 1080p: mvhd timescale 12288, duration 0; mehd 0x00a68000.
        let mut body = mvhd_v0(12288, 0);
        let mut mehd = vec![0u8; 4];
        mehd.extend_from_slice(&0x00a6_8000u32.to_be_bytes());
        body.extend(bx(b"mvex", &bx(b"mehd", &mehd)));
        let moov = bx(b"moov", &body);
        assert_eq!(movie_duration_us(&moov), Some(888_000_000));
    }

    #[test]
    fn boxes_bad_sizes() {
        // 64-bit size u64::MAX: overflow, error (no panic, no endless loop).
        let mut b = 1u32.to_be_bytes().to_vec();
        b.extend_from_slice(b"free");
        b.extend_from_slice(&u64::MAX.to_be_bytes());
        assert!(boxes(&b, 0, b.len()).is_err());
        // 64-bit size smaller than its 16-byte header.
        b[8..16].copy_from_slice(&8u64.to_be_bytes());
        assert!(boxes(&b, 0, b.len()).is_err());
        // 32-bit size smaller than the 8-byte header, and size past the end.
        let mut s = bx(b"free", &[]);
        s[0..4].copy_from_slice(&4u32.to_be_bytes());
        assert!(boxes(&s, 0, s.len()).is_err());
        s[0..4].copy_from_slice(&9u32.to_be_bytes());
        assert!(boxes(&s, 0, s.len()).is_err());
        // Size 0: the box runs to the end of the range.
        let mut z = bx(b"free", &[0; 4]);
        z.extend(bx(b"skip", &[0; 4]));
        z[0..4].copy_from_slice(&0u32.to_be_bytes());
        assert_eq!(boxes(&z, 0, z.len()).unwrap(), vec![(*b"free", 0, z.len())]);
        // Range end past the buffer.
        assert!(boxes(&z, 0, z.len() + 1).is_err());
        // A bad child box in moov: no duration, no panic.
        let mut m = bx(b"moov", &bx(b"mvhd", &[]));
        m[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(movie_duration_us(&m), None);
    }

    fn frame(ts: i64) -> cdm::VideoFrame {
        cdm::VideoFrame { ts, width: 2, height: 2, data: vec![0; 6] }
    }

    /// PLAY-BUFFER-BAR: the smaller of video and audio; video only without audio; none while
    /// a stream has no data.
    #[test]
    fn buffered_min_cases() {
        assert_eq!(buffered_min(Some(8_000_000), Some(Some(6_000_000))), Some(6_000_000));
        assert_eq!(buffered_min(Some(4_000_000), Some(Some(6_000_000))), Some(4_000_000));
        assert_eq!(buffered_min(Some(8_000_000), None), Some(8_000_000), "no audio: video only");
        assert_eq!(buffered_min(Some(8_000_000), Some(None)), None, "audio has no data yet");
        assert_eq!(buffered_min(None, Some(Some(6_000_000))), None);
        assert_eq!(buffered_min(None, None), None);
    }

    /// PLAY-BUFFER-BAR: only the current generation counts; the value is kept within 40 bits.
    #[test]
    fn buffered_pack_generation() {
        assert_eq!(buffer_unpack(buffer_pack(3, 12_345_678), 3), Some(12_345_678));
        assert_eq!(buffer_unpack(buffer_pack(3, 12_345_678), 4), None, "other generation");
        assert_eq!(buffer_unpack(u64::MAX, 0), None, "none yet");
        assert_eq!(buffer_unpack(buffer_pack(0, -5), 0), Some(0), "negative end saturates at 0");
        assert_eq!(buffer_unpack(buffer_pack(1, i64::MAX), 1), Some(TR_LOW as i64));
    }

    /// PLAY-BUFFER-BAR: known and accepted behaviour (see `buffer_pack`): only 24 bits of the
    /// generation are kept, so a value is read again 2^24 generations later. That needs
    /// 16,777,216 generation changes in a row with no fragment completed in between.
    #[test]
    fn buffered_pack_generation_wraps() {
        let x = 12_345_678;
        assert_eq!(buffer_unpack(buffer_pack(3, x), 3 + (1 << 24)), Some(x));
        assert_eq!(buffer_unpack(buffer_pack(3, x), 4 + (1 << 24)), None);
    }

    #[test]
    fn view_buffered_end() {
        // With audio: the smaller of the 2 streams.
        let sh = Arc::new(Shared::new(10_000_000));
        let (_tx, rx) = mpsc::sync_channel(FRAME_CHAN);
        let pcm = Arc::new(Pcm::new(OUT_RATE as usize * 3, false));
        let mut v = View::new(sh.clone(), rx, Some(pcm), f64::INFINITY, vec!["en".into(), "es".into()]);
        assert_eq!(v.buffered_end(), None, "nothing downloaded");
        sh.set_buffered(VIDEO, 0, 4_000_000);
        assert_eq!(v.buffered_end(), None, "audio has no data yet");
        sh.set_buffered(AUDIO, 0, 3_000_000);
        assert_eq!(v.buffered_end(), Some(3.0));
        sh.set_buffered(AUDIO, 0, 6_000_000);
        assert_eq!(v.buffered_end(), Some(4.0));
        // At most the duration.
        sh.set_buffered(VIDEO, 0, 12_000_000);
        sh.set_buffered(AUDIO, 0, 12_000_000);
        assert_eq!(v.buffered_end(), Some(10.0));
        // Seek: the old position is not shown; a late write of the old generation neither.
        v.seek(7.0);
        assert_eq!(v.buffered_end(), None);
        sh.set_buffered(VIDEO, 0, 9_000_000);
        assert_eq!(v.buffered_end(), None, "old generation");
        sh.set_buffered(VIDEO, 1, 8_000_000);
        sh.set_buffered(AUDIO, 1, 9_000_000);
        assert_eq!(v.buffered_end(), Some(8.0), "from the new position");
        // Audio track switch: a new audio generation only; none until its data comes.
        v.set_audio_track(1);
        assert_eq!(v.g, [1, 2]);
        assert_eq!(v.buffered_end(), None);
        sh.set_buffered(AUDIO, 2, 8_500_000);
        assert_eq!(v.buffered_end(), Some(8.0));

        // Without audio: the video only.
        let sh = Arc::new(Shared::new(10_000_000));
        let (_tx, rx) = mpsc::sync_channel(FRAME_CHAN);
        let mut v = View::new(sh.clone(), rx, None, f64::INFINITY, vec!["en".into()]);
        sh.set_buffered(VIDEO, 0, 4_000_000);
        assert_eq!(v.buffered_end(), Some(4.0));
        v.seek(2.0);
        assert_eq!(v.buffered_end(), None);
        sh.set_buffered(VIDEO, 1, 6_000_000);
        assert_eq!(v.buffered_end(), Some(6.0));
    }

    #[test]
    fn view_drops_old_generation() {
        let sh = Arc::new(Shared::new(10_000_000));
        let (tx, rx) = mpsc::sync_channel(FRAME_CHAN);
        let mut v = View::new(sh.clone(), rx, None, f64::INFINITY, vec!["en".into()]);
        // Seek: generation 1. Frames and the end mark of generation 0 are still queued.
        v.seek(5.0);
        assert_eq!(v.g, [1, 1]);
        assert_eq!(sh.req.lock().unwrap().g, [1, 1]);
        assert_eq!(sh.req.lock().unwrap().target, [5_000_000, 5_000_000]);
        sh.frames_q.store(3, Ordering::SeqCst);
        tx.send(VOut::Frame(0, frame(1_000_000))).unwrap();
        tx.send(VOut::End(0)).unwrap();
        tx.send(VOut::Frame(0, frame(1_040_000))).unwrap();
        tx.send(VOut::Frame(1, frame(5_000_000))).unwrap();
        v.refill();
        assert_eq!(v.next.as_ref().map(|f| f.ts), Some(5_000_000));
        assert!(!v.vend, "end mark of the old generation ignored");
        assert_eq!(sh.frames_q.load(Ordering::SeqCst), 1, "old frames are counted out");
        // The end mark of the current generation counts.
        v.take_next();
        tx.send(VOut::End(1)).unwrap();
        v.refill();
        assert!(v.vend && v.next.is_none());
        assert_eq!(sh.frames_q.load(Ordering::SeqCst), 0);
        // Clamp: past the end goes to duration - 0.5 s, before 0 to 0; only the last request holds.
        v.seek(99.0);
        v.seek(-3.0);
        v.seek(f64::NAN);
        v.seek(42.0);
        assert_eq!(sh.req.lock().unwrap().target, [9_500_000, 9_500_000]);
        assert_eq!(sh.req.lock().unwrap().g, [5, 5]);
        assert_eq!(v.position(), Some(9.5));
        let ev: Vec<_> = std::iter::from_fn(|| v.take_event()).collect();
        assert_eq!(ev.len(), 4);
        assert!(ev.iter().all(|e| e.superseded));
        assert_eq!((ev[1].clamped, ev[2].clamped, ev[3].clamped), (9.5, 0.0, 0.0));
    }

    /// moof (with `n` bytes of payload) + mdat (`m` bytes).
    fn moof_mdat(n: usize, m: usize) -> Vec<u8> {
        let mut v = bx(b"moof", &vec![1; n]);
        v.extend(bx(b"mdat", &vec![2; m]));
        v
    }

    #[test]
    fn fragment_arrives_in_parts() {
        let mut body = bx(b"styp", b"msdh");
        let frag = moof_mdat(20, 100);
        body.extend(&frag);
        let mut rx = FragRx::new(7, body.len(), false);
        let mut got = None;
        for c in body.chunks(5) {
            for f in rx.feed(c).unwrap() {
                assert!(got.is_none(), "the fragment is sent once");
                // Sent as soon as the moof is complete, before the mdat.
                assert!(rx.pos < body.len());
                got = Some(f);
            }
        }
        let f = got.unwrap();
        assert_eq!((f.seq, f.moof_end), (7, 28));
        assert_eq!(rx.pos, body.len());
        assert_eq!(f.buf.get(0, frag.len()).unwrap(), frag);
        assert!(f.buf.get(0, frag.len() + 1).is_none());
        // Bytes not yet arrived are not handed out.
        let fb = FragBuf::new(&frag[..30], frag.len()).unwrap();
        assert!(fb.get(28, 10).is_none());
        fb.append(&frag[30..40]).unwrap();
        assert_eq!(fb.get(28, 10).unwrap(), frag[28..38].to_vec());
        // More bytes than the sidx size is an error.
        assert!(fb.append(&vec![0; frag.len()]).is_err());
        // A bad box size is an error.
        let mut rx = FragRx::new(1, 100, false);
        assert!(rx.feed(&[0, 0, 0, 4, b'f', b'r', b'e', b'e']).is_err());
    }

    #[test]
    fn fragment_size_over_limit() {
        // No allocation: the size is checked first (64 MiB + 1 would allocate otherwise).
        let e = FragBuf::new(&[], MAX_FRAG_BYTES + 1).err().unwrap();
        assert!(e.to_string().contains("over the limit"), "{e}");
        assert!(FragBuf::new(&[], usize::MAX).is_err());
        assert!(FragBuf::new(&[0; 8], 8).is_ok());
    }

    /// Body reader: `data`, then `end` (None: a clean end of the body).
    struct Part {
        data: Vec<u8>,
        pos: usize,
        end: Option<std::io::ErrorKind>,
    }

    impl Read for Part {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            if self.pos < self.data.len() {
                let k = b.len().min(self.data.len() - self.pos);
                b[..k].copy_from_slice(&self.data[self.pos..self.pos + k]);
                self.pos += k;
                return Ok(k);
            }
            match self.end {
                Some(kind) => Err(kind.into()),
                None => Ok(0),
            }
        }
    }

    fn part(body: &[u8], from: u64, n: usize, end: Option<std::io::ErrorKind>) -> Part {
        let from = from as usize;
        Part { data: body[from..from.saturating_add(n).min(body.len())].to_vec(), pos: 0, end }
    }

    static SHORT_WAITS: [Duration; 3] = [Duration::from_millis(10), Duration::from_millis(20), Duration::from_millis(40)];

    #[test]
    fn partial_reads_still_reach_net_error() {
        // Every connection brings 50 bytes, then breaks (early end or reset). The old code
        // started the count again on each chunk and never gave up.
        let sh = Shared::new(10_000_000);
        let mut body = bx(b"styp", b"msdh");
        body.extend(moof_mdat(20, 2000));
        let mut rx = FragRx::new(1, body.len(), false);
        let mut r = Retries::new(&SHORT_WAITS);
        let mut opens = 0;
        let mut sent = 0;
        let res = fetch_fragment(
            &sh,
            VIDEO,
            0,
            &mut r,
            &mut rx,
            |pos| {
                opens += 1;
                let end = if opens % 2 == 0 { Some(std::io::ErrorKind::ConnectionReset) } else { None };
                Ok(Some(part(&body, pos, 50, end)))
            },
            |_| {
                sent += 1;
                true
            },
        );
        let e = res.err().expect("network error after the retries");
        assert!(e.downcast_ref::<Dropped>().is_some(), "{e:#}");
        // First attempt, the reconnect at once, then the 3 counted retries.
        assert_eq!(opens, 5);
        assert_eq!(r.fails, 3);
        assert_eq!(rx.pos, 250);
        assert_eq!(sent, 1, "the moof came in the first bytes");
        assert!(rx.pos < body.len());
    }

    #[test]
    fn dropped_connection_reconnects_at_once_then_waits_1s() {
        let sh = Shared::new(10_000_000);
        let body = moof_mdat(20, 1000);
        let mut rx = FragRx::new(3, body.len(), false);
        let mut r = Retries::new(&RETRY_WAITS);
        let mut at = Vec::new();
        let res = fetch_fragment(
            &sh,
            VIDEO,
            0,
            &mut r,
            &mut rx,
            |pos| {
                at.push(Instant::now());
                Ok(Some(match at.len() {
                    1 => part(&body, pos, 100, None),                                    // early end of the body
                    2 => part(&body, pos, 100, Some(std::io::ErrorKind::ConnectionReset)), // reset
                    _ => part(&body, pos, usize::MAX, None),
                }))
            },
            |_| true,
        );
        assert!(matches!(res, Ok(Some(None))), "fragment complete");
        assert_eq!(at.len(), 3);
        let first = at[1] - at[0];
        let second = at[2] - at[1];
        assert!(first < Duration::from_millis(200), "first reconnect at once: {first:?}");
        assert!(second >= Duration::from_millis(900), "second after 1 s: {second:?}");
        assert_eq!(rx.pos, body.len());
        // A complete fragment starts the count again (and allows a quick reconnect again).
        assert_eq!((r.fails, r.quick_used), (0, false));
    }

    #[test]
    fn connect_failure_waits_from_the_first_retry() {
        let sh = Shared::new(10_000_000);
        let body = moof_mdat(20, 100);
        let mut rx = FragRx::new(1, body.len(), false);
        let mut r = Retries::new(&SHORT_WAITS);
        let mut at = Vec::new();
        let res = fetch_fragment(
            &sh,
            VIDEO,
            0,
            &mut r,
            &mut rx,
            |pos| {
                at.push(Instant::now());
                if at.len() == 1 {
                    bail!("connect: connection refused");
                }
                Ok(Some(part(&body, pos, usize::MAX, None)))
            },
            |_| true,
        );
        assert!(matches!(res, Ok(Some(None))));
        assert!(at[1] - at[0] >= SHORT_WAITS[0], "{:?}", at[1] - at[0]);
        // A failure to connect never gets the quick reconnect: all retries are counted.
        let mut rx = FragRx::new(1, body.len(), false);
        let mut opens = 0;
        let res = fetch_fragment(
            &sh,
            VIDEO,
            0,
            &mut r,
            &mut rx,
            |_| -> Result<Option<Part>> {
                opens += 1;
                bail!("HTTP 503")
            },
            |_| true,
        );
        assert!(res.is_err());
        assert_eq!(opens, 4);
    }

    /// Drive a View without audio with simulated time (10 ms ticks); frames come at 25 fps,
    /// always 200 ms ahead of the clock. `script(play_s, view, now)` runs before each tick.
    /// Returns the simulated time when the play limit ended playback.
    fn run_view(v: &mut View, sh: &Shared, tx: &SyncSender<VOut>, mut script: impl FnMut(f64, &mut View, Instant)) -> Duration {
        let t0 = Instant::now();
        let mut t = t0;
        let mut fed = (u64::MAX, 0i64);
        loop {
            script(v.play_us as f64 / 1e6, v, t);
            let g = v.g[VIDEO];
            if fed.0 != g {
                fed = (g, v.last_clock.unwrap_or(0));
            }
            while fed.1 <= v.last_clock.unwrap_or(0) + 200_000 {
                tx.send(VOut::Frame(g, frame(fed.1))).unwrap();
                sh.frames_q.fetch_add(1, Ordering::SeqCst);
                fed.1 += 40_000;
            }
            if v.tick_at(t).wait.is_none() {
                return t - t0;
            }
            t += Duration::from_millis(10);
            assert!(t - t0 < Duration::from_secs(60), "the play limit never ended playback");
        }
    }

    #[test]
    fn play_limit_counts_wall_play_time() {
        let sh = Arc::new(Shared::new(888_000_000));
        let (tx, rx) = mpsc::sync_channel(100_000);
        let mut v = View::new(sh.clone(), rx, None, 10.0, vec!["en".into()]);
        let (mut seeked, mut paused_at) = (false, None);
        let total = run_view(&mut v, &sh, &tx, |play, v, now| {
            // At 3 s of play, 300 s forward; at 6 s, a 5 s pause.
            if play >= 3.0 && !seeked {
                seeked = true;
                let p = v.position().unwrap();
                v.seek_at(p + 300.0, now);
            }
            match paused_at {
                None if play >= 6.0 => {
                    v.pause_at(true, now);
                    paused_at = Some(now);
                }
                Some(p) if v.is_paused() && now - p >= Duration::from_secs(5) => v.pause_at(false, now),
                _ => {}
            }
        });
        let play = v.play_us as f64 / 1e6;
        assert!((play - 10.0).abs() <= 0.5, "play time {play}");
        // The clock is past 300 s: the seek did not end playback early.
        assert!(v.position().unwrap() > 300.0, "{:?}", v.position());
        // Wall time: 0.5 s prebuffer + 10 s of play + 5 s paused.
        let total = total.as_secs_f64();
        assert!((total - 15.5).abs() <= 0.5, "total {total}");
        // Check points by play time (5 s), and the monotonic clock agrees with it.
        let g = sh.gui.lock().unwrap();
        assert!(g.checkpoints >= 1, "{}", g.checkpoints);
        assert!(g.mono_diff_max < 0.1, "{}", g.mono_diff_max);
    }

    #[test]
    fn frame_ms_while_paused_and_playing() {
        let sh = Arc::new(Shared::new(888_000_000));
        let (tx, rx) = mpsc::sync_channel(100);
        let mut v = View::new(sh.clone(), rx, None, f64::INFINITY, vec!["en".into()]);
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        // Seek while paused: one frame at the target, the event is complete without resume.
        v.pause_at(true, t0);
        v.seek_at(300.0, t0);
        sh.frames_q.fetch_add(2, Ordering::SeqCst);
        tx.send(VOut::Frame(1, frame(300_000_000))).unwrap();
        tx.send(VOut::Frame(1, frame(300_040_000))).unwrap();
        let t = v.tick_at(t0 + ms(300));
        assert_eq!(t.frame.map(|f| f.ts), Some(300_000_000));
        let e = v.take_event().expect("complete while paused");
        assert_eq!((e.first_pts, e.frame_ms, e.resume_ms, e.superseded), (Some(300.0), Some(300.0), None, false));
        // Still paused: no newer frame.
        assert!(v.tick_at(t0 + ms(400)).frame.is_none());
        assert!(v.take_pending_event().is_none());
        // Seek while playing: frame_ms <= resume_ms.
        v.pause_at(false, t0 + ms(500));
        let t1 = t0 + ms(1000);
        v.seek_at(584.0, t1);
        let mut ts = 584_000_000;
        let mut t = t1;
        for _ in 0..400 {
            t += ms(10);
            if t >= t1 + ms(200) {
                while ts <= v.last_clock.unwrap_or(0) + 200_000 {
                    sh.frames_q.fetch_add(1, Ordering::SeqCst);
                    tx.send(VOut::Frame(2, frame(ts))).unwrap();
                    ts += 40_000;
                }
            }
            v.tick_at(t);
        }
        let e = v.take_event().expect("complete after 2 s of play");
        assert_eq!(e.frame_ms, Some(200.0));
        assert!(e.frame_ms.unwrap() <= e.resume_ms.unwrap(), "{e:?}");
        // A track switch has none.
        assert!(EventReport { track: Some("de".into()), target: 0.0, clamped: 0.0, from: 0.0, first_pts: None, frame_ms: None, resume_ms: None, gap_ms: None, sync_p95_2s: None, superseded: false }.frame_ms.is_none());
    }

    #[test]
    fn refine_after_a_paused_lowres_seek() {
        let sh = Arc::new(Shared::new(888_000_000));
        let (tx, rx) = mpsc::sync_channel(100);
        let mut v = View::new(sh.clone(), rx, None, f64::INFINITY, vec!["en".into()]);
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let send = |g: u64, ts: i64| {
            sh.frames_q.fetch_add(1, Ordering::SeqCst);
            tx.send(VOut::Frame(g, frame(ts))).unwrap();
        };
        let req = |sh: &Shared| {
            let r = sh.req.lock().unwrap();
            (r.g, r.target, r.main_only_g)
        };
        // Seek while paused; generation 1 used plan A: one more video generation at the same
        // target, main file only; the audio generation stays.
        v.pause_at(true, t0);
        v.seek_at(300.0, t0);
        sh.lowres_g.store(1, Ordering::SeqCst);
        send(1, 300_000_000);
        let t = v.tick_at(t0 + ms(300));
        assert_eq!(t.frame.map(|f| f.ts), Some(300_000_000));
        assert_eq!(v.g, [2, 1]);
        assert_eq!(req(&sh), ([2, 1], [300_000_000, 300_000_000], 2));
        let e = v.take_event().expect("complete while paused");
        assert_eq!(e.frame_ms, Some(300.0));
        // A late low-resolution frame is dropped; the main-file frame replaces the shown one.
        send(1, 300_040_000);
        assert!(v.tick_at(t0 + ms(350)).frame.is_none());
        send(2, 300_000_000);
        let t = v.tick_at(t0 + ms(900));
        assert_eq!(t.frame.map(|f| f.ts), Some(300_000_000));
        assert!(!v.refining);
        // Once only, and no second seek event.
        assert!(v.tick_at(t0 + ms(1000)).frame.is_none());
        assert_eq!(v.g, [2, 1]);
        assert!(v.take_event().is_none() && v.take_pending_event().is_none());

        // Seek while playing with plan A: no refine generation.
        v.pause_at(false, t0 + ms(1100));
        v.seek_at(584.0, t0 + ms(1200));
        assert_eq!(v.g, [3, 2]);
        sh.lowres_g.store(3, Ordering::SeqCst);
        send(3, 584_000_000);
        v.tick_at(t0 + ms(1300));
        assert_eq!(v.g, [3, 2]);
        assert_eq!(req(&sh).2, 2);

        // Seek while paused without plan A: no refine generation.
        v.pause_at(true, t0 + ms(1400));
        v.seek_at(100.0, t0 + ms(1400));
        send(4, 100_000_000);
        assert!(v.tick_at(t0 + ms(1500)).frame.is_some());
        assert_eq!(v.g, [4, 3]);
        assert_eq!(req(&sh).2, 2);
    }

    #[test]
    fn seek_from_before_the_clock_starts() {
        // DEF-SEEK-FROM: no clock yet; the first seek is from the start (0), a seek while
        // the previous one buffers is from that one's clamped target.
        let sh = Arc::new(Shared::new(888_000_000));
        let (_tx, rx) = mpsc::sync_channel(FRAME_CHAN);
        let mut v = View::new(sh, rx, None, f64::INFINITY, vec!["en".into()]);
        let t0 = Instant::now();
        assert_eq!(v.position(), None);
        v.seek_at(300.0, t0);
        v.seek_at(1000.0, t0 + Duration::from_millis(100));
        let first = v.take_event().expect("superseded by the second seek");
        assert_eq!((first.from, first.clamped, first.superseded), (0.0, 300.0, true));
        let second = v.take_pending_event().unwrap();
        assert_eq!((second.from, second.clamped), (300.0, 887.5));
    }

    #[test]
    fn pending_event_taken_once() {
        let sh = Arc::new(Shared::new(10_000_000));
        let (_tx, rx) = mpsc::sync_channel(FRAME_CHAN);
        let mut v = View::new(sh, rx, None, f64::INFINITY, vec!["en".into()]);
        assert!(v.take_pending_event().is_none());
        v.seek(4.0);
        assert!(v.take_event().is_none(), "not complete yet");
        let e = v.take_pending_event().unwrap();
        assert_eq!((e.clamped, e.superseded, e.track.is_none()), (4.0, false, true));
        assert!(v.take_pending_event().is_none());
    }

    #[test]
    fn switch_after_the_end_completes() {
        // TD-SWITCH-END: a switch 0.5 s before the end of a 2 s stream; its target (the end
        // of the old PCM, 2.0 s) is at the end, so the new track gets no sample.
        let sh = Arc::new(Shared::new(2_000_000));
        let (tx, rx) = mpsc::sync_channel(100);
        let pcm = Arc::new(Pcm::new(OUT_RATE as usize * 3, false));
        let mut v = View::new(sh.clone(), rx, Some(pcm.clone()), f64::INFINITY, vec!["en".into(), "es".into()]);
        let (en, es): (Arc<str>, Arc<str>) = ("en".into(), "es".into());
        pcm.reset(0, 0.0);
        pcm.paused.store(true, Ordering::SeqCst); // until the clock starts
        assert!(pcm.push_gen(0, &vec![0.1; OUT_RATE as usize * 2 * crate::audio::OUT_CH], Some(&en)));
        pcm.end_gen(0);
        sh.audio_end_gen.store(0, Ordering::SeqCst);
        for ts in (0..2_000_000).step_by(40_000) {
            sh.frames_q.fetch_add(1, Ordering::SeqCst);
            tx.send(VOut::Frame(0, frame(ts))).unwrap();
        }
        tx.send(VOut::End(0)).unwrap();
        let lat = Duration::from_millis(20);
        let mut out = vec![0f32; OUT_RATE as usize / 100 * crate::audio::OUT_CH];
        let t0 = Instant::now();
        let (mut t, mut called) = (t0, None);
        while !v.ended() {
            v.tick_at(t);
            if called.is_none() && v.position().is_some_and(|p| p >= 1.5) {
                v.set_audio_track_at(1, t);
                called = Some(t);
                assert!(v.ev.as_ref().unwrap().switch, "seamless switch");
                // The decoder: every sample cut before the target, then the end.
                assert!(pcm.push_at(1, Some(2_000_000), &[], Some(&es)));
                pcm.end_gen(1);
                sh.audio_end_gen.store(1, Ordering::SeqCst);
            }
            pcm.fill_at(&mut out, Some(lat), t);
            t += Duration::from_millis(10);
            assert!(t - t0 < Duration::from_secs(10), "never ended");
        }
        let e = v.take_event().expect("switch reported at the end");
        assert_eq!((e.track.as_deref(), e.superseded, e.gap_ms), (Some("es"), false, Some(0.0)), "{e:?}");
        // From the call to the end of the old PCM (2.0 s) heard: the PCM written at the call
        // is one output latency ahead of the clock, which the latency after it makes up.
        let want = (2.0 - e.clamped) * 1000.0;
        assert!((e.resume_ms.unwrap() - want).abs() <= 10.0, "{e:?} want {want}");
        assert!(called.is_some() && pcm.switch_done(1).unwrap().at_end);
        assert_eq!(pcm.track().as_deref(), Some("es"));
        assert!(v.ended() && (v.position().unwrap() - 2.0).abs() < 0.05, "{:?}", v.position());
        // A switch after the end drops the old PCM (no clock to keep); the new track has no
        // audio there either: the switch completes at the end again.
        let t1 = t;
        v.set_audio_track_at(0, t1);
        assert!(!v.ev.as_ref().unwrap().switch && !v.ended());
        assert!(pcm.push_at(2, Some(2_000_000), &[], Some(&en)));
        pcm.end_gen(2);
        sh.audio_end_gen.store(2, Ordering::SeqCst);
        while !v.ended() {
            t += Duration::from_millis(10);
            v.tick_at(t);
            pcm.fill_at(&mut out, Some(lat), t);
            assert!(t - t1 < Duration::from_secs(5), "never ended");
        }
        let e = v.take_event().expect("switch reported at the end");
        assert_eq!((e.track.as_deref(), e.superseded), (Some("en"), false), "{e:?}");
        assert!(e.resume_ms.is_some() && e.gap_ms == e.resume_ms, "{e:?}");
        assert_eq!(pcm.queued_frames(), 0);
    }

    #[test]
    fn switch_target_between_clock_and_old_end() {
        // Enough old PCM: the lead after the clock.
        assert_eq!(switch_target(10_000_000, 10_900_000), 10_900_000);
        assert_eq!(switch_target(10_000_000, 12_000_000), 11_000_000);
        // Not after the old PCM's end, not before the clock.
        assert_eq!(switch_target(10_000_000, 10_400_000), 10_400_000);
        assert_eq!(switch_target(10_000_000, 9_990_000), 10_000_000);
    }

    #[test]
    fn origin_aligns_video_and_audio() {
        // Video: no priming (media_time 0 at 12800). Audio: elst media_time 1024 at 48 kHz.
        let v = presentation_us(0, 0, 12800, 0);
        let origin = 1024i64 * 1_000_000 / 48000; // as mp4::EditList::origin_us
        let a0 = presentation_us(0, 0, 48000, origin); // first AU: all priming
        let a1 = presentation_us(1024, 0, 48000, origin); // first audible sample
        assert_eq!((v, a0, a1), (0, -21333, 0));
        assert_eq!(v - a1, 0, "time 0 of both streams");
        // The priming AU is cut at the start; after a seek the target cuts instead.
        assert_eq!(cut_frames(a0, UNSET, 1024), 1024);
        assert_eq!(cut_frames(a1, UNSET, 1024), 0);
        assert_eq!(cut_frames(-10_000, UNSET, 1024), 480);
        assert_eq!(cut_frames(4_000_000, 4_010_000, 1024), 480);
        assert_eq!(cut_frames(4_020_000, 4_010_000, 1024), 0);
        // An empty edit delays the start; cto and huge values do not panic.
        assert_eq!(presentation_us(0, 0, 1000, -500_000), 500_000);
        assert_eq!(presentation_us(10, 2, 1000, 0), 12_000);
        assert_eq!(presentation_us(u64::MAX, i64::MAX, 1, i64::MIN), i64::MAX);
    }

    /// First presentation time of the video and first audible audio sample of the test
    /// titles, from the first fragment of each stream, with and without the edit list
    /// (G7-AV). Network: `cargo test --release --lib av_origin -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn av_origin_test_content() {
        fn first_frag(t: &Track) -> (Vec<u8>, Vec<mp4::FragSample>) {
            let ix = load_index(t).unwrap();
            let mut buf = Vec::new();
            seek_index::open_fragment(&testcontent::agent(), &t.url, &ix.1, 0, 0).unwrap().read_to_end(&mut buf).unwrap();
            let moof_end = u32::from_be_bytes(buf[..4].try_into().unwrap()) as usize;
            let trex = mp4::trex_default_duration(&ix.0).unwrap_or(0);
            let samples = mp4::fragment_samples_with(&buf, moof_end, None, trex).unwrap();
            (ix.0.clone(), samples)
        }
        for c in [testcontent::sintel(), testcontent::angel().unwrap()] {
            let src = c.source();
            let name = src.name.clone();
            let (vm, vs) = first_frag(&src.video);
            let (am, as_) = first_frag(&src.audio[0].track);
            let (vts, ats) = (mp4::video_info(&vm).unwrap().timescale, mp4::audio_info(&am).unwrap().timescale);
            assert_eq!(ats, OUT_RATE, "AU frames below assume 48 kHz");
            let (vo, ao) = (edit_origin("video", &vm).unwrap(), edit_origin("audio", &am).unwrap());
            let mut diffs = Vec::new();
            // The first audible sample is the one the edit list starts at (media_time).
            let mv = mp4::edit_list(&am).unwrap().map_or(0, |e| e.media_time) as u64;
            for (vo, ao, cut) in [(0, 0, false), (vo, ao, true)] {
                let v = vs.iter().map(|s| presentation_us(s.dts, s.cto, vts, vo)).min().unwrap();
                // Clock time of the first sample played, left after the cut as `audio_decode`
                // does it (1024 frames per AU), and of the first audible sample.
                let played = as_
                    .iter()
                    .map(|s| presentation_us(s.dts, s.cto, ats, ao))
                    .find_map(|p| {
                        let skip = if cut { cut_frames(p, UNSET, 1024) } else { 0 };
                        (skip < 1024).then(|| p + skip as i64 * 1_000_000 / OUT_RATE as i64)
                    })
                    .unwrap();
                let a = presentation_us(mv, 0, ats, ao);
                println!(
                    "av-origin {} ({}) elst={}: video first pts={:.6}s audio first played={:.6}s first audible={:.6}s priming played={:.1}ms diff={:+.1}ms",
                    name,
                    src.audio[0].name,
                    if cut { "on" } else { "off" },
                    v as f64 / 1e6,
                    played as f64 / 1e6,
                    a as f64 / 1e6,
                    (a - played) as f64 / 1000.0,
                    (a - v) as f64 / 1000.0
                );
                if cut {
                    assert_eq!(played, a, "{name}: priming played");
                }
                diffs.push((a - v).abs());
            }
            assert!(diffs[1] <= 1_000_000 * 1024 / OUT_RATE as i64, "{}: |diff| {} µs > 1 audio frame", name, diffs[1]);
        }
    }

    #[test]
    fn lowres_pick_nearest_480_below_main() {
        assert_eq!(pick_lowres(1080, &[720, 480, 360]), Some(1));
        // Nearest wins, not the next lower one.
        assert_eq!(pick_lowres(1080, &[720, 360]), Some(1));
        // A tie goes to the lower height.
        assert_eq!(pick_lowres(1080, &[600, 360]), Some(1));
        // Only heights below the main one.
        assert_eq!(pick_lowres(480, &[480, 1080]), None);
        assert_eq!(pick_lowres(720, &[1080, 480]), Some(1));
        assert_eq!(pick_lowres(1080, &[]), None);
        assert_eq!(pick_lowres(u32::MAX, &[480]), Some(0));
    }

    fn vinfo(height: u32, scheme: Option<&[u8; 4]>) -> mp4::VideoInfo {
        let crypto = scheme.map(|s| mp4::TrackCrypto { scheme: *s, kid: [7; 16], iv_size: 8, const_iv: Vec::new(), crypt: 0, skip: 0 });
        mp4::VideoInfo { width: height * 16 / 9, height, timescale: 90000, avcc: Vec::new(), crypto }
    }

    /// UX-TRAILER-BTN (lead decision 126): the libav path only with a clear manifest (the
    /// provider), no PSSH and clear init segments; a provider that says clear with a `tenc` in an
    /// init segment, or with a PSSH: the CDM path. Other providers: never checked.
    #[test]
    fn clear_path_rule() {
        use crate::trailer::TrailerLicense;
        fn bx(t: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            v.extend_from_slice(t);
            v.extend_from_slice(body);
            v
        }
        let src = |clear: bool, pssh: Vec<u8>| Source {
            name: "t".into(),
            video: Track { url: String::new(), sidx: None },
            video_alternates: Vec::new(),
            audio: Vec::new(),
            pssh,
            license: Box::new(TrailerLicense { clear_manifest: clear, inner: None }),
        };
        let clear = bx(b"moov", &bx(b"mvhd", &[0; 100]));
        let tenc = bx(b"moov", &bx(b"trak", &bx(b"mdia", &bx(b"minf", &bx(b"stbl", &bx(b"sinf", &bx(b"schi", &bx(b"tenc", &[0; 24]))))))));
        assert!(clear_path(&src(true, Vec::new()), &clear, &clear));
        assert!(!clear_path(&src(true, Vec::new()), &tenc, &clear), "init signal: CDM");
        assert!(!clear_path(&src(true, Vec::new()), &clear, &tenc), "audio init signal: CDM");
        assert!(!clear_path(&src(true, vec![1]), &clear, &clear), "PSSH: CDM");
        assert!(!clear_path(&src(false, Vec::new()), &clear, &clear), "manifest signal: CDM");
        let mut s = src(false, Vec::new());
        s.license = Box::new(testcontent::ProxyLicense);
        assert!(!clear_path(&s, &clear, &clear), "other providers: CDM");
    }

    /// The libav decoder refuses encrypted input (no other path, decision 54) and has no keys.
    #[test]
    fn libav_refuses_encrypted() {
        let mut d = Libav::default();
        assert_eq!((d.path(), d.keys().len()), ("libav", 0));
        assert!(d.init_video(&vinfo(480, Some(b"cenc"))).is_err());
        assert!(d.decrypt(&cdm::Sample { data: &[1], key_id: &[7; 16], iv: &[0; 8], subsamples: &[], scheme: cdm::Scheme::Cenc }, 0, &mut Vec::new()).is_err());
        assert!(d.decode(None, 0).is_err(), "not open");
        #[cfg(not(windows))]
        {
            d.init_video(&vinfo(480, None)).unwrap();
            let s = cdm::Sample { data: &[0, 0, 0, 1, 0x65], key_id: &[7; 16], iv: &[], subsamples: &[], scheme: cdm::Scheme::Cenc };
            assert!(d.decode(Some(&s), 0).is_err(), "a key id on the libav path");
            // Drain twice: the second gives nothing, no error.
            assert!(d.decode(None, 0).unwrap().is_none());
            assert!(d.decode(None, 0).unwrap().is_none());
        }
    }

    #[test]
    fn lowres_check_same_protection_only() {
        assert_eq!(lowres_check(&vinfo(1080, Some(b"cenc")), &vinfo(480, Some(b"cenc"))), Ok(()));
        // Decision 54: never a clear file for an encrypted title.
        assert_eq!(lowres_check(&vinfo(1080, Some(b"cenc")), &vinfo(480, None)), Err("clear"));
        assert_eq!(lowres_check(&vinfo(1080, Some(b"cenc")), &vinfo(480, Some(b"cbcs"))), Err("scheme"));
        assert_eq!(lowres_check(&vinfo(1080, None), &vinfo(480, Some(b"cenc"))), Err("scheme"));
        assert_eq!(lowres_check(&vinfo(1080, None), &vinfo(480, None)), Ok(()));
        assert_eq!(lowres_check(&vinfo(480, Some(b"cenc")), &vinfo(480, Some(b"cenc"))), Err("notlower"));
    }

    #[test]
    fn lowres_off_without_a_usable_key() {
        let kid = [7u8; 16];
        let other = vec![1u8; 16];
        // The license has no key for the low-resolution file: off, seeks use the main file.
        assert_eq!(lowres_after_license(&[(other.clone(), cdm::KEY_USABLE)], Some(kid)), Lowres::Off("nokey"));
        assert_eq!(lowres_after_license(&[], Some(kid)), Lowres::Off("nokey"));
        // Its key is there but not usable (for example output restricted).
        assert_eq!(lowres_after_license(&[(kid.to_vec(), 3)], Some(kid)), Lowres::Off("nokey"));
        assert_eq!(lowres_after_license(&[(other, cdm::KEY_USABLE), (kid.to_vec(), cdm::KEY_USABLE)], Some(kid)), Lowres::On);
        assert_eq!(lowres_after_license(&[], None), Lowres::On);
        // Off before the key check: the download thread logs the reason and uses the main file.
        let sh = Shared::new(10_000_000);
        assert_eq!(*sh.lowres.lock().unwrap(), Lowres::Off("notrack"));
    }

    #[test]
    fn lowres_fragment_must_cover_the_same_times() {
        let f = |start: i64, dur: i64| seek_index::Fragment { start, dur, offset: 0, size: 1 };
        let main = SegIndex { timescale: 1000, fragments: vec![f(0, 4000), f(4000, 4000), f(8000, 4000)] };
        let same: Indexed = Arc::new((Vec::new(), SegIndex { timescale: 90000, fragments: vec![f(0, 360000), f(360000, 360000), f(720000, 360000)] }, None));
        assert_eq!(lowres_fragment(&main, 0, 1, &same, 4_000_000), Ok(1));
        assert_eq!(lowres_fragment(&main, 0, 1, &same, 5_500_000), Ok(1));
        // Other boundaries: the main file could not go on at the next fragment.
        let other: Indexed = Arc::new((Vec::new(), SegIndex { timescale: 1000, fragments: vec![f(0, 2000), f(2000, 4000), f(6000, 6000)] }, None));
        assert_eq!(lowres_fragment(&main, 0, 1, &other, 4_000_000), Err("unaligned"));
        assert_eq!(lowres_fragment(&main, 0, 3, &same, 4_000_000), Err("unaligned"));
    }

    #[test]
    fn open_interrupted_by_a_new_request() {
        let sh = Shared::new(10_000_000);
        // The response comes: returned.
        assert_eq!(open_interruptible(&sh, VIDEO, 0, || Ok(5)).unwrap(), Some(5));
        assert!(open_interruptible(&sh, VIDEO, 0, || -> Result<u8> { bail!("HTTP 503") }).is_err());
        // A seek while the response headers are awaited: back at once, not after them.
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let t0 = Instant::now();
        let r = std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(30));
                sh.req.lock().unwrap().g[VIDEO] = 1;
            });
            open_interruptible(&sh, VIDEO, 0, move || {
                let _ = go_rx.recv_timeout(Duration::from_secs(5));
                Ok(1)
            })
        });
        assert_eq!(r.unwrap(), None);
        assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
        drop(go_tx);
    }

    #[test]
    fn seek_trace_keeps_the_first_write_of_a_generation() {
        let t = SeekTrace { epoch: Instant::now(), slots: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU64::new(u64::MAX))) };
        assert_eq!(t.get(VIDEO, TR_BYTES, 0), None);
        t.put(VIDEO, TR_BYTES, 3, 100);
        t.put(VIDEO, TR_BYTES, 3, 200);
        assert_eq!(t.get(VIDEO, TR_BYTES, 3), Some(100), "first write of generation 3 wins");
        assert_eq!(t.get(VIDEO, TR_BYTES, 2), None, "other generation not reported");
        t.put(VIDEO, TR_BYTES, 4, 300);
        assert_eq!(t.get(VIDEO, TR_BYTES, 4), Some(300));
        assert_eq!(t.get(VIDEO, TR_BYTES, 3), None, "old generation replaced");
        t.put(VIDEO, TR_BYTES, 5, u64::MAX);
        assert_eq!(t.get(VIDEO, TR_BYTES, 5), Some(TR_LOW), "value saturates, generation kept");
    }

    /// REQ-DSN-023: the HLS seek index from EXTINF goes up across EXT-X-DISCONTINUITY,
    /// shifted by the edit list origin; byte ranges become offset and size.
    #[test]
    fn hls_index_from_extinf() {
        let p = hls::parse_media(include_str!("../tests/fixtures/hls/angel-video.m3u8"), "https://example.invalid/v.m3u8").unwrap();
        let f = hls_fragments(&p, 21_333).unwrap();
        assert_eq!(f.len(), 15);
        assert_eq!((f[0].start, f[0].dur, f[0].offset, f[0].size), (21_333, 4_000_000, 0, 0));
        assert!(p.segments[2].discontinuity);
        assert_eq!(f[2].start, 8_021_333);
        for w in f.windows(2) {
            assert_eq!(w[1].start, w[0].start + w[0].dur);
        }
        let ix = SegIndex { timescale: 1_000_000, fragments: f };
        // A seek to 8 s (presentation) starts at segment 3, to 7.9 s at segment 2.
        assert_eq!(ix.locate((8_000_000 + 21_333) as f64 / 1e6), 2);
        assert_eq!(ix.locate((7_900_000 + 21_333) as f64 / 1e6), 1);
        let p = hls::parse_media(include_str!("../tests/fixtures/hls/axinom-video.m3u8"), "https://example.invalid/v.m3u8").unwrap();
        let f = hls_fragments(&p, 0).unwrap();
        assert_eq!((f[0].offset, f[0].size), (3042, 61192));
        assert_eq!((f[1].start, f[1].offset, f[1].size), (6_000_000, 64234, 1656263));
    }

    #[test]
    fn hls_url_detection() {
        assert!(is_hls("https://h.invalid/a/v.m3u8"));
        assert!(is_hls("https://h.invalid/a/V.M3U8?token=x"));
        assert!(!is_hls("https://h.invalid/a/v.mp4"));
        assert!(!is_hls("https://h.invalid/a/v.mp4?x=.m3u8"));
        // PR #211 review 2: `~` or `=` in the file name or the path, case, query, fragment.
        assert!(is_hls("https://h.invalid/video~main.m3u8"));
        assert!(is_hls("https://h.invalid/a=1~hmac=x/v=2.M3u8?t=1#frag"));
        assert!(is_hls("https://h.invalid/a/video~main.m3u8#x.mp4"));
        assert!(!is_hls("https://h.invalid/a~b/v=1.mp4?u=x.m3u8"));
        assert!(!is_hls("https://h.invalid/a/v.mp4#x.m3u8"));
        assert!(!is_hls("https://h.invalid/a/v.m3u8.mp4"));
    }

    #[test]
    fn duration_missing() {
        assert_eq!(movie_duration_us(&bx(b"moov", &mvhd_v0(1000, 0))), None);
        assert_eq!(movie_duration_us(&bx(b"moov", &[])), None);
    }

    // DEF-DSN-MULTIMAP: HLS playlists with more than one EXT-X-MAP (triage cases 4-11).

    /// A local HTTP server for the tests: `files` by path, 404 for the rest. Base URL.
    fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let mut r = BufReader::new(c.try_clone().unwrap());
                let mut line = String::new();
                if r.read_line(&mut line).is_err() {
                    continue;
                }
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).map_or(true, |n| n == 0) || h == "\r\n" {
                        break;
                    }
                }
                let path = line.split(" ").nth(1).unwrap_or("/").split("?").next().unwrap_or("").trim_start_matches("/").to_string();
                let _ = match files.iter().find(|(p, _)| *p == path) {
                    Some((_, b)) => c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len()).as_bytes()).and_then(|_| c.write_all(b)),
                    None => c.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
                };
            }
        });
        base
    }

    /// A moov told apart by `tag` (mvhd timescale 1000, no trak).
    fn tagged_moov(tag: u8) -> Vec<u8> {
        let mut m = mvhd_v0(1000, 0);
        m.extend(bx(b"free", &[tag; 4]));
        bx(b"moov", &m)
    }

    /// moof with a tfdt (version 0) of `tfdt`, then an mdat.
    fn moof_tfdt(tfdt: u32) -> Vec<u8> {
        let mut t = vec![0u8; 4];
        t.extend(tfdt.to_be_bytes());
        let mut v = bx(b"moof", &bx(b"traf", &bx(b"tfdt", &t)));
        v.extend(bx(b"mdat", &[9; 16]));
        v
    }

    /// Playlist: segment 1 with init A, then a discontinuity and segments 2-3 with init B
    /// (4 s each). Segment 2 starts its media time at 0 (another encoding); timescale 1000.
    fn multimap_server(extra: &str) -> (String, Vec<u8>, Vec<u8>) {
        let (a, b) = (tagged_moov(1), tagged_moov(2));
        let pl = format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:4.0,\ns1.m4s\n#EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"b.mp4\"\n#EXTINF:4.0,\ns2.m4s\n#EXTINF:4.0,\ns3.m4s\n{extra}#EXT-X-ENDLIST\n"
        );
        let files = vec![
            ("v.m3u8", pl.into_bytes()),
            ("a.mp4", [bx(b"ftyp", b"iso6"), a.clone()].concat()),
            ("b.mp4", [bx(b"ftyp", b"iso6"), b.clone()].concat()),
            ("s1.m4s", moof_tfdt(0)),
            ("s2.m4s", moof_tfdt(0)),
            ("s3.m4s", moof_tfdt(4000)),
        ];
        (format!("{}v.m3u8", serve(files)), a, b)
    }

    /// Case 4: two init segments are read; `Indexed.0` is the moov of the first segment.
    #[test]
    fn hls_reads_every_init_segment() {
        let (url, a, b) = multimap_server("");
        let ix = load_hls_with(&ureq::agent(), &url).unwrap();
        let h = ix.2.as_ref().unwrap();
        assert_eq!(h.maps.iter().map(|m| m.moov.clone()).collect::<Vec<_>>(), [a.clone(), b]);
        assert_eq!(ix.0, a);
        assert_eq!(h.maps[1].timescale, 0); // no trak in the test moov
        // Length from the playlist, not from the first part's mvhd.
        assert_eq!(ix.1.duration_secs(), 12.0);
    }

    /// Case 5: a segment without EXT-X-MAP (TS) stops with its number; no request for it.
    #[test]
    fn hls_segment_without_map_is_an_error() {
        let pl = "#EXTM3U\n#EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:4.0,\ns1.m4s\n".to_string();
        let ts = "#EXTM3U\n#EXTINF:4.0,\ns0.ts\n#EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:4.0,\ns1.m4s\n".to_string();
        let base = serve(vec![("ok.m3u8", pl.into_bytes()), ("ts.m3u8", ts.into_bytes()), ("none.m3u8", b"#EXTM3U\n#EXTINF:4.0,\ns0.ts\n".to_vec())]);
        let e = format!("{:#}", load_hls_with(&ureq::agent(), &format!("{base}ts.m3u8")).err().unwrap());
        assert!(e.contains("分段 1") && e.contains("TS 分段不支援") && e.starts_with("這部片"), "{e}");
        let e = format!("{:#}", load_hls_with(&ureq::agent(), &format!("{base}none.m3u8")).err().unwrap());
        assert!(e.contains("沒有 EXT-X-MAP") && e.starts_with("這部片"), "{e}");
        // The ok playlist fails only on the missing init segment (404), not on its structure.
        let e = format!("{:#}", load_hls_with(&ureq::agent(), &format!("{base}ok.m3u8")).err().unwrap());
        assert!(e.contains("HTTP 404"), "{e}");
    }

    /// Mixed cenc and cbcs parts stop the play (decision 54, triage 5).
    #[test]
    fn hls_mixed_schemes_is_an_error() {
        let k = |m: &str| format!("#EXT-X-KEY:METHOD={m},URI=\"data:text/plain;base64,AA==\",KEYFORMAT=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"\n");
        let pl = format!("#EXTM3U\n{}#EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:4.0,\ns1.m4s\n#EXT-X-DISCONTINUITY\n{}#EXT-X-MAP:URI=\"b.mp4\"\n#EXTINF:4.0,\ns2.m4s\n", k("SAMPLE-AES-CTR"), k("SAMPLE-AES"));
        let base = serve(vec![("m.m3u8", pl.into_bytes())]);
        let e = format!("{:#}", load_hls_with(&ureq::agent(), &format!("{base}m.m3u8")).err().unwrap());
        assert!(e.contains("both cenc and cbcs") && e.starts_with("這部片"), "{e}");
    }

    /// REQ-MSV-061 (DEF-DSN-MULTIMAP): a signature in the path of the playlist and segment
    /// URLs is not in the errors. Its log lines (stderr, `--nocapture`) are checked with
    /// `rg 'hmac=|psid=|aid=|did='` in the PR.
    #[test]
    fn signed_path_not_in_errors() {
        let d = "p/a=1~hmac=SECRET~psid=2~aid=3~did=4";
        let pl = "#EXTM3U\n#EXT-X-MAP:URI=\"i.mp4\"\n#EXTINF:4.0,\ns1.m4s\n#EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"j.mp4\"\n#EXTINF:4.0,\ns2.m4s\n";
        let files: Vec<(&'static str, Vec<u8>)> = vec![
            (Box::leak(format!("{d}/v.m3u8").into_boxed_str()), pl.as_bytes().to_vec()),
            (Box::leak(format!("{d}/i.mp4").into_boxed_str()), tagged_moov(1)),
            (Box::leak(format!("{d}/ts.m3u8").into_boxed_str()), b"#EXTM3U\n#EXTINF:4,\ns.ts\n".to_vec()),
        ];
        let base = serve(files);
        for f in ["v.m3u8", "ts.m3u8", "missing.m3u8"] {
            let e = format!("{:#}", load_hls_with(&ureq::agent(), &format!("{base}{d}/{f}?t=Q")).err().unwrap());
            assert!(!e.contains("hmac=") && !e.contains("psid=") && !e.contains("SECRET") && !e.contains("t=Q"), "{e}");
            eprintln!("[test] error: {e}");
        }
    }

    /// The messages of one `download_job` run on the playlist of `multimap_server`:
    /// "Init(<tag>)@<seq>" or "Frag(<seq>, shift <µs>)".
    fn job_messages(url: &str, target: i64) -> Vec<String> {
        job_run(url, target, AUDIO)
            .into_iter()
            .map(|m| match m {
                Msg::Init(_, moov, _, seq) => format!("Init({})@{seq}", moov[moov.len() - 1]),
                Msg::Frag(_, f) => format!("Frag({}, shift {})", f.seq, f.shift),
                Msg::End(_) => "End".into(),
            })
            .collect()
    }

    /// The messages of one `download_job` run of stream `idx` (timescale 1000).
    fn job_run(url: &str, target: i64, idx: usize) -> Vec<Msg> {
        let agent = ureq::agent();
        let ix = load_hls_with(&agent, url).unwrap();
        // The test moovs have no trak: timescale 1000 as for the tfdt of `multimap_server`.
        let (moov, index, mut h) = Arc::try_unwrap(ix).ok().unwrap();
        h.as_mut().unwrap().maps.iter_mut().for_each(|m| m.timescale = 1000);
        let ix = Arc::new((moov, index, h));
        let sh = Shared::new(0);
        let g = sh.current_gen(idx);
        let (tx, rx) = mpsc::sync_channel(64);
        let mut cache = HashMap::from([(url.to_string(), ix)]);
        let t = Track { url: url.to_string(), sidx: None };
        let end = download_job(&agent, &t, 0, None, &mut cache, &tx, &sh, idx, g, target).unwrap();
        assert!(matches!(end, JobEnd::Done));
        drop(tx);
        rx.iter().collect()
    }

    /// Cases 6 and 9: from segment 1, a new Init before the first segment of part B. Part B
    /// starts its media time at 0 at EXTINF 4 s: its samples move 4 s later (both segments).
    #[test]
    fn fetcher_sends_init_at_each_part() {
        let (url, _, _) = multimap_server("");
        assert_eq!(job_messages(&url, UNSET), ["Init(1)@1", "Frag(1, shift 0)", "Init(2)@2", "Frag(2, shift 4000000)", "Frag(3, shift 4000000)"]);
    }

    /// Case 7: a seek into part B starts with B's Init (and its shift).
    #[test]
    fn fetcher_seek_into_second_part() {
        let (url, _, _) = multimap_server("");
        assert_eq!(job_messages(&url, 9_000_000), ["Init(2)@3", "Frag(3, shift 4000000)"]);
    }

    /// The same init segment again (A, B, A) gives a new Init for each change.
    #[test]
    fn fetcher_init_back_to_the_first_part() {
        let (url, _, _) = multimap_server("#EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:4.0,\ns1.m4s\n");
        let m = job_messages(&url, UNSET);
        assert_eq!(m[5..], ["Init(1)@4", "Frag(4, shift 12000000)"]);
    }

    /// Cases 9 and 10: the shift of a region, from the tfdt of its first segment.
    #[test]
    fn region_shift_cases() {
        let p = hls::parse_media("#EXTM3U\n#EXT-X-MAP:URI=\"a\"\n#EXTINF:8.0,\n1\n#EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"b\"\n#EXTINF:4.0,\n2\n#EXTINF:4.0,\n3\n", "http://h/v.m3u8").unwrap();
        let m = |timescale, origin| HlsMap { moov: Vec::new(), timescale, origin };
        let h = HlsSegs { segs: p.segments, maps: vec![m(1000, 0), m(90000, 0)] };
        assert_eq!((h.region(0), h.region(1), h.region(2)), (0, 1, 1));
        // Case 9: tfdt 0 at EXTINF 8 s; the next segment of the region keeps the shift.
        let mut sh = HashMap::new();
        assert_eq!(region_shift(&h, 0, Some(123), &mut sh, VIDEO), 0);
        assert_eq!(region_shift(&h, 1, Some(0), &mut sh, VIDEO), 8_000_000);
        assert_eq!(region_shift(&h, 2, Some(360_000), &mut sh, VIDEO), 8_000_000);
        // Sample times from 8 s on, going up.
        let pts: Vec<i64> = [0u64, 3000, 6000, 360_000].iter().map(|&d| presentation_us(d, 0, 90000, -8_000_000)).collect();
        assert_eq!(pts, [8_000_000, 8_033_333, 8_066_666, 12_000_000]);
        // Case 10: 0.1 s off (EXTINF rounding): no shift. 0.5 s or more: shifted.
        assert_eq!(shift_us(8.0, 7900, 1000, 0), 0);
        assert_eq!(shift_us(8.0, 8100, 1000, 0), 0);
        assert_eq!(shift_us(8.0, 7500, 1000, 0), 500_000);
        // The edit list origin of the part counts: media 8.2 s with origin 0.2 s is 8 s.
        assert_eq!(shift_us(8.0, 8200 + 600, 1000, 800_000), 0);
        // Seek into region 1 (no earlier segment of it in this generation).
        let mut sh = HashMap::new();
        assert_eq!(region_shift(&h, 2, Some(360_000), &mut sh, VIDEO), 8_000_000);
        // No tfdt, or no timescale: no shift.
        let mut sh = HashMap::new();
        assert_eq!(region_shift(&h, 1, None, &mut sh, VIDEO), 0);
        let h0 = HlsSegs { segs: h.segs.clone(), maps: vec![m(0, 0), m(0, 0)] };
        assert_eq!(region_shift(&h0, 1, Some(0), &mut HashMap::new(), VIDEO), 0);
    }

    /// Case 8: another moov of the same track drains the decoder first, then configures; the
    /// same moov keeps the decoder. Plan A behaves as before.
    #[test]
    fn init_action_on_moov_change() {
        let (a, b) = (tagged_moov(1), tagged_moov(2));
        assert_eq!(init_action(false, false, (V_MAIN, &[]), (V_MAIN, &a)), InitAction::Configure);
        assert_eq!(init_action(true, true, (V_MAIN, &a), (V_MAIN, &a)), InitAction::Keep);
        assert_eq!(init_action(true, false, (V_MAIN, &a), (V_MAIN, &a)), InitAction::Keep);
        assert_eq!(init_action(true, true, (V_MAIN, &a), (V_MAIN, &b)), InitAction::Drain);
        // Seek into another part: nothing fed in the new generation yet.
        assert_eq!(init_action(true, false, (V_MAIN, &a), (V_MAIN, &b)), InitAction::Configure);
        assert_eq!(init_action(true, true, (V_LOW, &b), (V_MAIN, &a)), InitAction::Drain);
        assert_eq!(init_action(true, false, (V_MAIN, &a), (V_LOW, &b)), InitAction::Configure);
    }

    /// Case 11: a clear part, then an encrypted part: both give a CDM sample (the decode
    /// path is `DecryptAndDecodeFrame` for both); the clear one has no key id and no IV.
    /// A key not in the license stops the play; a clear part needs none.
    #[test]
    fn clear_and_encrypted_parts_both_to_the_cdm() {
        let s = mp4::FragSample { off: 0, size: 4, iv: [5; 16], subs: vec![1, 3], dts: 0, dur: 0, cto: 0, encrypted: false };
        let clear = vinfo(480, None);
        let c = cdm_sample(&clear, &[1, 2, 3, 4], &s);
        assert!(c.key_id.is_empty() && c.iv.is_empty());
        let enc = vinfo(576, Some(b"cenc"));
        let s = mp4::FragSample { encrypted: true, ..s };
        let e = cdm_sample(&enc, &[1, 2, 3, 4], &s);
        assert_eq!((e.key_id, e.iv), (&[7u8; 16][..], &[5u8; 16][..]));
        let keys = [(vec![7u8; 16], cdm::KEY_USABLE)];
        assert_eq!(key_licensed(&keys, clear.crypto.as_ref(), 3), Ok(()));
        assert_eq!(key_licensed(&keys, enc.crypto.as_ref(), 3), Ok(()));
        assert!(key_licensed(&[(vec![1u8; 16], cdm::KEY_USABLE)], enc.crypto.as_ref(), 3).unwrap_err().contains("金鑰不在授權中"));
        assert!(key_licensed(&[(vec![7u8; 16], 3)], enc.crypto.as_ref(), 3).is_err());
    }

    // DEF-DSN-MULTIMOOF: HLS segments with more than one moof + mdat (triage
    // DEF-DSN-STUTTER 11.5).

    /// moof with one traf (tfhd default-base-is-moof, tfdt `tfdt`, trun with data offset
    /// and sample sizes `sizes`), then its mdat: sample `j` is `sizes[j]` bytes of `tag + j`.
    fn moof_group(tfdt: u32, tag: u8, sizes: &[u32]) -> Vec<u8> {
        let moof = |off: u32| {
            let tfhd = bx(b"tfhd", &[[0, 2, 0, 0], 1u32.to_be_bytes()].concat());
            let tfdt = bx(b"tfdt", &[[0u8; 4], tfdt.to_be_bytes()].concat());
            let mut trun = vec![0, 0, 2, 1];
            trun.extend((sizes.len() as u32).to_be_bytes());
            trun.extend(off.to_be_bytes());
            sizes.iter().for_each(|z| trun.extend(z.to_be_bytes()));
            bx(b"moof", &bx(b"traf", &[tfhd, tfdt, bx(b"trun", &trun)].concat()))
        };
        let len = moof(0).len() as u32;
        let mdat: Vec<u8> = sizes.iter().enumerate().flat_map(|(j, &z)| vec![tag + j as u8; z as usize]).collect();
        [moof(len + 8), bx(b"mdat", &mdat)].concat()
    }

    /// styp, then 3 moof + mdat groups of 4, 3 and 5 samples (tfdt 0, 4, 7; duration 1).
    fn three_groups() -> Vec<u8> {
        [bx(b"styp", b"msdh"), moof_group(0, 0x10, &[5, 6, 7, 8]), moof_group(4, 0x20, &[9, 10, 11]), moof_group(7, 0x30, &[3, 4, 5, 6, 7])].concat()
    }

    /// The fragments of `body` fed in chunks of `chunk` bytes, with `multi`.
    fn feed_all(body: &[u8], chunk: usize, multi: bool) -> (FragRx, Vec<Frag>) {
        let mut rx = FragRx::new(2, body.len(), multi);
        let mut out = Vec::new();
        for c in body.chunks(chunk) {
            out.extend(rx.feed(c).unwrap());
        }
        (rx, out)
    }

    /// (moof start, sample count, first dts, sample bytes) of each fragment.
    fn frag_summary(f: &[Frag]) -> Vec<(usize, usize, u64, Vec<Vec<u8>>)> {
        f.iter()
            .map(|f| {
                let s = f.samples(None, 1).unwrap();
                let bytes = s.iter().map(|s| f.buf.get(s.off, s.size).unwrap()).collect();
                (f.moof_start, s.len(), s[0].dts, bytes)
            })
            .collect()
    }

    /// Cases 1 and 3: styp + 3 groups gives 3 fragments in order, each with the samples of
    /// its own trun; the data offsets count from each moof, so the bytes are right.
    #[test]
    fn multimoof_one_frag_per_moof() {
        let body = three_groups();
        let (rx, f) = feed_all(&body, body.len(), true);
        assert_eq!(rx.moofs, 3);
        assert!(f.iter().all(|x| x.seq == 2 && Arc::ptr_eq(&x.buf, &f[0].buf)), "same segment, same buffer");
        let s = frag_summary(&f);
        assert_eq!(s.iter().map(|s| (s.1, s.2)).collect::<Vec<_>>(), [(4, 0), (3, 4), (5, 7)]);
        let g1 = moof_group(0, 0x10, &[5, 6, 7, 8]).len();
        assert_eq!((s[0].0, s[1].0), (0, g1));
        // Case 3: group 2 sample bytes come from group 2's mdat.
        assert_eq!(s[1].3, [vec![0x20; 9], vec![0x21; 10], vec![0x22; 11]]);
        assert_eq!(s[2].3[4], vec![0x34; 7]);
        assert_eq!(f[1].moof().unwrap()[4..8], *b"moof");
    }

    /// Case 2: the same segment in 7-byte chunks gives the same fragments; each is sent once
    /// its moof is in, before its mdat.
    #[test]
    fn multimoof_in_small_chunks() {
        let body = three_groups();
        let whole = frag_summary(&feed_all(&body, body.len(), true).1);
        let mut rx = FragRx::new(2, body.len(), true);
        let mut f = Vec::new();
        for c in body.chunks(7) {
            for x in rx.feed(c).unwrap() {
                assert!(!x.buf.arrived(x.moof_end + 9), "sent before its mdat is in");
                f.push(x);
            }
        }
        assert_eq!(rx.pos, body.len());
        assert_eq!(frag_summary(&f), whole);
        // A 64-bit size mdat between the moofs is read the same way.
        let g = moof_group(0, 0x40, &[2]);
        let mut big = g[..u32::from_be_bytes(g[..4].try_into().unwrap()) as usize].to_vec();
        let p = big.windows(4).position(|w| w == b"trun").unwrap() + 12;
        let d = u32::from_be_bytes(big[p..p + 4].try_into().unwrap()) + 8;
        big[p..p + 4].copy_from_slice(&d.to_be_bytes());
        big.extend([0, 0, 0, 1]);
        big.extend(b"mdat");
        big.extend(18u64.to_be_bytes());
        big.extend([0x40; 2]);
        let body = [big, moof_group(1, 0x50, &[3])].concat();
        let f = feed_all(&body, 7, true).1;
        assert_eq!(frag_summary(&f).iter().map(|s| s.3.clone()).collect::<Vec<_>>(), [vec![vec![0x40; 2]], vec![vec![0x50; 3]]]);
    }

    /// Case 4: a segment with one group (Angel One) gives one fragment as before; DASH
    /// (`multi` false) reads only the first moof as before; a bad box after the first group
    /// is an error, a box size 0 ends the search.
    #[test]
    fn multimoof_single_group_and_dash_unchanged() {
        let one = [bx(b"styp", b"msdh"), moof_group(0, 0x10, &[5, 6])].concat();
        for multi in [true, false] {
            let (rx, f) = feed_all(&one, 5, multi);
            assert_eq!((f.len(), f[0].moof_start, rx.moofs), (1, 0, 1));
        }
        let (rx, f) = feed_all(&three_groups(), 7, false);
        assert_eq!((f.len(), rx.moofs), (1, 1));
        let mut bad = moof_group(0, 0x10, &[5]);
        bad.extend([0, 0, 0, 4, b'f', b'r', b'e', b'e']);
        let mut rx = FragRx::new(1, bad.len(), true);
        assert!(rx.feed(&bad).is_err());
        let mut tail = moof_group(0, 0x10, &[5]);
        tail.extend([0, 0, 0, 0, b'm', b'd', b'a', b't', 9, 9]);
        tail.extend(moof_group(1, 0x20, &[1]));
        assert_eq!(feed_all(&tail, 3, true).1.len(), 1);
    }

    /// Playlist of 2 segments (timescale 1000): segment 1 = 1 group, then a discontinuity
    /// and segment 2 = `seg2` (media time from 0 at EXTINF 4 s).
    fn multimoof_server(seg2: Vec<u8>) -> String {
        let pl = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:4.0,\ns1.m4s\n#EXT-X-DISCONTINUITY\n#EXTINF:12.0,\ns2.m4s\n#EXT-X-ENDLIST\n";
        let files = vec![
            ("v.m3u8", pl.as_bytes().to_vec()),
            ("a.mp4", [bx(b"ftyp", b"iso6"), tagged_moov(1)].concat()),
            ("s1.m4s", moof_group(0, 1, &[4; 4])),
            ("s2.m4s", seg2),
        ];
        format!("{}v.m3u8", serve(files))
    }

    /// Case 5: the download job sends each group of a segment as a `Msg::Frag` of that
    /// segment, in order, with the segment's shift; the decoder gets 3 x 4 samples.
    #[test]
    fn multimoof_job_sends_every_group() {
        let seg2 = [bx(b"styp", b"msdh"), moof_group(0, 0x10, &[5; 4]), moof_group(4, 0x20, &[6; 4]), moof_group(8, 0x30, &[7; 4])].concat();
        let msgs = job_run(&multimoof_server(seg2), UNSET, VIDEO);
        let frags: Vec<&Frag> = msgs.iter().filter_map(|m| if let Msg::Frag(_, f) = m { Some(f) } else { None }).collect();
        assert_eq!(frags.iter().map(|f| (f.seq, f.shift)).collect::<Vec<_>>(), [(1, 0), (2, 4_000_000), (2, 4_000_000), (2, 4_000_000)]);
        let samples: Vec<Vec<mp4::FragSample>> = frags[1..].iter().map(|f| f.samples(None, 1).unwrap()).collect();
        assert_eq!(samples.iter().map(Vec::len).sum::<usize>(), 12);
        assert_eq!(samples.iter().map(|s| s[0].dts).collect::<Vec<_>>(), [0, 4, 8]);
        // All bytes arrived: every sample is read from the mdat of its own group.
        for ((f, s), tag) in frags[1..].iter().zip(&samples).zip([0x10u8, 0x20, 0x30]) {
            assert!(s.iter().enumerate().all(|(j, x)| f.buf.get(x.off, x.size).unwrap() == vec![tag + j as u8; x.size]));
        }
    }

    /// Case 6: an audio segment of 2 groups: the samples (the PCM after decoding) cover
    /// both groups, 2 x 1024 ticks.
    #[test]
    fn multimoof_audio_two_groups() {
        let g = |tfdt: u32, tag: u8| {
            let mut v = moof_group(tfdt, tag, &[3; 2]);
            // Sample duration 512 from the tfhd default (flag 0x08).
            let p = v.windows(4).position(|w| w == b"tfhd").unwrap();
            v[p + 4..p + 8].copy_from_slice(&[0, 2, 0, 8]);
            v.splice(p + 12..p + 12, 512u32.to_be_bytes());
            fix_sizes(v)
        };
        let seg2 = [g(0, 0x10), g(1024, 0x20)].concat();
        let msgs = job_run(&multimoof_server(seg2), UNSET, AUDIO);
        let frags: Vec<&Frag> = msgs.iter().filter_map(|m| if let Msg::Frag(_, f) = m { Some(f) } else { None }).collect();
        assert_eq!(frags.len(), 3);
        let s: Vec<mp4::FragSample> = frags[1..].iter().flat_map(|f| f.samples(None, 0).unwrap()).collect();
        assert_eq!(s.len(), 4);
        assert_eq!(s.iter().map(|x| x.dur as u64).sum::<u64>(), 2048);
        assert_eq!(s.iter().map(|x| x.dts).collect::<Vec<_>>(), [0, 512, 1024, 1536]);
    }

    /// `moof_group` output after a 4-byte insert in its tfhd: fix the tfhd, traf and moof
    /// sizes and the trun data offset.
    fn fix_sizes(mut v: Vec<u8>) -> Vec<u8> {
        let add = |v: &mut Vec<u8>, at: usize, d: u32| {
            let x = u32::from_be_bytes(v[at..at + 4].try_into().unwrap()) + d;
            v[at..at + 4].copy_from_slice(&x.to_be_bytes());
        };
        let tf = v.windows(4).position(|w| w == b"tfhd").unwrap() - 4;
        add(&mut v, tf, 4);
        add(&mut v, 8, 4); // traf
        add(&mut v, 0, 4); // moof
        let tr = v.windows(4).position(|w| w == b"trun").unwrap();
        add(&mut v, tr + 12, 4);
        v
    }

    /// HLS playlist made of parts of 2 playlists `a` and `b` (text, URL) of the same title:
    /// segments 1-2 of `a`, then `b` from segment 3 to 8, then `a` from 9 on, each part after
    /// `EXT-X-DISCONTINUITY` with its own `EXT-X-MAP` and the `EXT-X-KEY` of its playlist
    /// (DEF-DSN-MULTIMAP integration test).
    fn spliced_playlist(a: (&str, &str), b: (&str, &str)) -> String {
        let pa = hls::parse_media(a.0, a.1).unwrap();
        let pb = hls::parse_media(b.0, b.1).unwrap();
        let key = |t: &str| t.lines().find(|l| l.starts_with("#EXT-X-KEY:") && !l.contains("METHOD=NONE")).map(|l| format!("{l}\n")).unwrap_or_default();
        let part = |p: &hls::MediaPlaylist, r: std::ops::Range<usize>| {
            r.map(|i| format!("#EXTINF:{:.3},\n{}\n", p.segments[i].duration, p.segments[i].uri)).collect::<String>()
        };
        let n = pa.segments.len().min(pb.segments.len());
        format!(
            "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:5\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-MAP:URI=\"{}\"\n{}#EXT-X-DISCONTINUITY\n{}#EXT-X-MAP:URI=\"{}\"\n{}#EXT-X-DISCONTINUITY\n{}#EXT-X-MAP:URI=\"{}\"\n{}#EXT-X-ENDLIST\n",
            pa.maps[0].uri,
            part(&pa, 0..2),
            key(b.0),
            pb.maps[0].uri,
            part(&pb, 2..8),
            key(a.0),
            pa.maps[0].uri,
            part(&pa, 8..n),
        )
    }

    /// DEF-DSN-MULTIMAP integration test on public content (Shaka Angel One HLS, its public
    /// Widevine test license): video 480p / 576p / 480p and audio en / fr / en parts, each
    /// with its own init segment, from a local HTTP server. Plays 0-12 s (part 1 to 2), seeks
    /// to 30 s, plays to the end (part 2 to 3). Network, CDM and audio output: run with
    /// `tools/headless.sh cargo test --release -- --ignored multimap_angel_hls --nocapture`.
    #[test]
    #[ignore]
    fn multimap_angel_hls() {
        let t = &testcontent::HLS_CENC;
        let agent = testcontent::agent();
        let master = hls::parse_master(&hls::fetch_text(&agent, t.master).unwrap(), t.master).unwrap();
        let var = |h: u32| master.variants.iter().find(|v| v.resolution.map(|r| r.1) == Some(h)).unwrap().uri.clone();
        let aud = |l: &str| master.media.iter().find(|r| r.kind == hls::MediaType::Audio && r.lang.as_deref() == Some(l) && r.channels == Some(2)).unwrap().uri.clone().unwrap();
        let text = |u: &str| hls::fetch_text(&agent, u).unwrap();
        let (v480, v576, en, fr) = (var(480), var(576), aud("en"), aud("fr"));
        let video = spliced_playlist((&text(&v480), &v480), (&text(&v576), &v576));
        let audio = spliced_playlist((&text(&en), &en), (&text(&fr), &fr));
        let base = serve(vec![("video.m3u8", video.into_bytes()), ("audio.m3u8", audio.into_bytes())]);
        let title = hls::open(&agent, t.master, (1920, 1080)).unwrap();
        let content = Source {
            name: "angel-multimap".into(),
            video: Track { url: format!("{base}video.m3u8"), sidx: None },
            video_alternates: Vec::new(),
            audio: vec![crate::nfsource::AudioSource { name: "en".into(), lang: "en".into(), track: Track { url: format!("{base}audio.m3u8"), sidx: None } }],
            pssh: title.pssh,
            license: Box::new(testcontent::HlsLicense { test: t, raw_cert: false }),
        };
        let (engine, mut view) = Engine::start(Options { limit_secs: f64::INFINITY, no_audio: false, inject_decode_err: Vec::new(), content }).unwrap();
        let t0 = Instant::now();
        let (mut sought, mut last, mut back) = (false, -1.0f64, 0);
        loop {
            let tick = view.tick();
            let Some(wait) = tick.wait else { break };
            if view.ended() || t0.elapsed() > Duration::from_secs(120) {
                break;
            }
            if let Some(p) = view.position() {
                if p + 0.05 < last {
                    back += 1;
                    eprintln!("[multimap] position back from {last:.3}s to {p:.3}s");
                }
                last = p;
                if !sought && p >= 12.0 {
                    eprintln!("[multimap] seek to 30 s at {p:.3}s");
                    view.seek(30.0);
                    (sought, last) = (true, -1.0);
                }
            }
            std::thread::sleep(wait.min(Duration::from_micros(41_667)));
        }
        let (ended, played, dur) = (view.ended(), view.position(), view.duration());
        let report = engine.finish();
        print!("{report}");
        println!("ended={ended} played={played:?} duration={dur:?} back={back}");
        assert_eq!(report.error, None);
        assert!(ended && sought, "ended={ended} sought={sought}");
        assert_eq!((report.decode_errors, report.nonmono, back), (0, 0, 0));
        assert!(report.sync_p95 < 50.0, "sync p95 {}", report.sync_p95);
        assert!(report.shown > 24 * 40, "shown {}", report.shown);
    }

    /// Files of a test HTTP server (`serve`).
    type Files = Vec<(&'static str, Vec<u8>)>;

    /// Offset and size of the first moof in `b`.
    fn first_moof_at(b: &[u8]) -> (usize, usize) {
        let mut o = 0;
        loop {
            let size = u32::from_be_bytes(b[o..o + 4].try_into().unwrap()) as usize;
            if &b[o + 4..o + 8] == b"moof" {
                return (o, size);
            }
            o += size;
        }
    }

    /// One media playlist of Angel One (`text` from `url`) served from `base`: its segments
    /// 3-5 joined into 1 segment `m.mp4` of 3 moof + mdat groups (the styp of segments 4-5
    /// dropped), the other segments as `s<k>.mp4`. Returns the playlist, the files, the
    /// sample count of the whole playlist, and of each joined group.
    fn multimoof_playlist(agent: &ureq::Agent, text: &str, url: &str) -> (String, Files, usize, Vec<usize>) {
        let p = hls::parse_media(text, url).unwrap();
        let get = |u: &str| {
            let mut b = Vec::new();
            agent.get(u).call().unwrap().into_reader().read_to_end(&mut b).unwrap();
            b
        };
        let (mut files, mut total, mut groups, mut merged) = (Vec::new(), 0, Vec::new(), Vec::new());
        for (k, seg) in p.segments.iter().enumerate() {
            let b = get(&seg.uri);
            let (o, n) = first_moof_at(&b);
            let count = mp4::fragment_samples_with(&b[o..], n, None, 0).unwrap().len();
            total += count;
            if (2..5).contains(&k) {
                groups.push(count);
                merged.extend_from_slice(if k == 2 { &b } else { &b[o..] });
            } else {
                files.push((&*Box::leak(format!("s{}.mp4", k + 1).into_boxed_str()), b));
            }
        }
        files.push(("m.mp4", merged));
        let mut out = String::new();
        let (mut k, mut extinf) = (0, None);
        for l in text.lines() {
            if l.starts_with("#EXTINF") {
                extinf = Some(l);
            } else if l.starts_with("#EXT-X-MAP") {
                out += &format!("#EXT-X-MAP:URI=\"{}\"\n", p.maps[0].uri);
            } else if l.starts_with('#') || l.is_empty() {
                out += &format!("{l}\n");
            } else {
                match k {
                    2 => out += &format!("#EXTINF:{:.3},\nm.mp4\n", p.segments[2..5].iter().map(|s| s.duration).sum::<f64>()),
                    3 | 4 => {}
                    _ => out += &format!("{}\ns{}.mp4\n", extinf.unwrap(), k + 1),
                }
                k += 1;
            }
        }
        (out, files, total, groups)
    }

    /// DEF-DSN-MULTIMOOF integration test on public content (Shaka Angel One HLS, its public
    /// Widevine test license): video and audio segments 3-5 joined into 1 segment of 3
    /// moof + mdat groups, from a local HTTP server. Plays to the end: every frame of the
    /// playlist is shown (the 3 groups included); the log has `moofs=3` for segment 3 of
    /// each stream. Network, CDM and audio output: run with `tools/headless.sh <test binary>
    /// --ignored --exact engine::tests::multimoof_angel_hls --nocapture`.
    #[test]
    #[ignore]
    fn multimoof_angel_hls() {
        let t = &testcontent::HLS_CENC;
        let agent = testcontent::agent();
        let master = hls::parse_master(&hls::fetch_text(&agent, t.master).unwrap(), t.master).unwrap();
        let v576 = master.variants.iter().find(|v| v.resolution.map(|r| r.1) == Some(576)).unwrap().uri.clone();
        let en = master.media.iter().find(|r| r.kind == hls::MediaType::Audio && r.lang.as_deref() == Some("en") && r.channels == Some(2)).unwrap().uri.clone().unwrap();
        // One server per stream: the segment names are the same.
        let (video, mut vfiles, total, groups) = multimoof_playlist(&agent, &hls::fetch_text(&agent, &v576).unwrap(), &v576);
        vfiles.push(("p.m3u8", video.into_bytes()));
        let (audio, mut afiles, _, agroups) = multimoof_playlist(&agent, &hls::fetch_text(&agent, &en).unwrap(), &en);
        afiles.push(("p.m3u8", audio.into_bytes()));
        let (vurl, aurl) = (format!("{}p.m3u8", serve(vfiles)), format!("{}p.m3u8", serve(afiles)));
        println!("[multimoof] video groups {groups:?} of {total} frames; audio groups {agroups:?}");
        let title = hls::open(&agent, t.master, (1920, 1080)).unwrap();
        let content = Source {
            name: "angel-multimoof".into(),
            video: Track { url: vurl, sidx: None },
            video_alternates: Vec::new(),
            audio: vec![crate::nfsource::AudioSource { name: "en".into(), lang: "en".into(), track: Track { url: aurl, sidx: None } }],
            pssh: title.pssh,
            license: Box::new(testcontent::HlsLicense { test: t, raw_cert: false }),
        };
        let (engine, mut view) = Engine::start(Options { limit_secs: f64::INFINITY, no_audio: false, inject_decode_err: Vec::new(), content }).unwrap();
        let t0 = Instant::now();
        loop {
            let tick = view.tick();
            let Some(wait) = tick.wait else { break };
            if view.ended() || t0.elapsed() > Duration::from_secs(120) {
                break;
            }
            std::thread::sleep(wait.min(Duration::from_micros(41_667)));
        }
        let (ended, played, dur) = (view.ended(), view.position(), view.duration());
        let report = engine.finish();
        print!("{report}");
        println!("ended={ended} played={played:?} duration={dur:?}");
        assert_eq!(report.error, None);
        assert!(ended);
        assert_eq!((report.decode_errors, report.nonmono), (0, 0));
        assert!(report.sync_p95 < 50.0, "sync p95 {}", report.sync_p95);
        assert_eq!(groups.len(), 3);
        assert_eq!(report.shown as usize, total, "every frame shown, the 3 groups included");
    }
}
