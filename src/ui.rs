//! Playback screen (G5, G6): video, subtitles, control bar, menus, shortcuts, fullscreen,
//! seek (progress bar, left and right keys), audio track switch, end of play, network error.
//!
//! `run` opens the window and drives an `engine::View`. It does not know where the content
//! comes from: the caller gives the subtitle sources and audio track names (`Config`).
//! G7 `nfview play` uses the same screen.
//! `Player` is the screen itself; `run` puts it in its own window. `nfview browse` (B3-PLAY)
//! puts it in the browse window instead (`Player::new(.., embedded = true)`): there `Esc`
//! (not in fullscreen) and `Q` go back to the browse page, and the end of play closes only
//! the player (`PlayerState::Closed`). The caller stops the engine in both cases.
//! The control bar is in `player_bar.rs`, the audio and subtitle menus in `player_menu.rs`
//! (TD-UI-PLAYER-SPLIT); both add methods to `Player`.
//!
//! Repaint: on a new frame (`View::tick` wait), on input, on a finished subtitle download,
//! and on the timers below (single click, control bar hide). Nothing else repaints, so a
//! paused player with no input does not repaint.
//! Log lines start with `[ui]` and give the time since start, the action, how it was
//! triggered (`via=`), and the latency where the action is delayed or asynchronous.

use crate::browse::Starter;
use crate::engine::{Engine, Stopper, View};
pub use crate::player_bar::BarTitle;
use crate::player_bar::{back_rect, bar_rect, fmt_time, ACCENT, SLIDER_RAIL};
use crate::player_menu::{Menu, MenuKind};
use crate::playreport::{PlayReport, Snapshot};
use crate::subs;
use crate::subs_render;
use crate::theme::player::{
    E123_BG, E123_BUTTON, E123_GAP, E123_PAD, FONT_E123, FONT_E123_BUTTON, FONT_MESSAGE, FONT_NOTICE, FONT_POST_PLAY, FONT_WAIT, MESSAGE_BG, NOTICE_BG, POST_PLAY_ARROW, POST_PLAY_BG, POST_PLAY_HEIGHT, POST_PLAY_HOVER, POST_PLAY_MARGIN, POST_PLAY_PAD, RADIUS_E123, RADIUS_MESSAGE, RADIUS_NOTICE, RADIUS_POST_PLAY, RADIUS_WAIT, SUB_BAR_GAP, WAIT_BG, WIDGET_ACTIVE_BG, WIDGET_HOVERED_BG, WIDGET_INACTIVE_BG, WINDOW_FILL,
};
use crate::video_out::VideoOut;
use anyhow::{anyhow, Result};
use eframe::egui::{self, Color32, Event, FontId, Id, Key, LayerId, Modifiers, Pos2, Rect, Sense, Stroke, Vec2};
use eframe::egui::emath::TSTransform;
use eframe::egui::layers::ShapeIdx;
use eframe::egui_wgpu::{self, wgpu};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A single click on the video waits this long for a second click (double click =
/// fullscreen) before it toggles pause. Counted from the release of the first click.
const DOUBLE_CLICK: Duration = Duration::from_millis(180);
/// After a fullscreen change, `geometry` lines log the window rectangles this long.
const GEOMETRY_LOG: Duration = Duration::from_secs(3);
/// X11: the window counts as placed after the exit from fullscreen when its rectangle has not
/// changed for this long (see `watch_geometry`).
const SETTLE: Duration = Duration::from_millis(250);
/// Volume step of the up and down keys, in percent.
const VOLUME_STEP: i32 = 10;
/// A volume or mute change is saved once no other change came for this long (REQ-PLAY-034).
const VOLUME_SAVE_AFTER: Duration = Duration::from_millis(500);
/// Seek step of the left and right keys and of the 10 s buttons, in seconds (REQ-PLAY-021,
/// REQ-UX-021).
pub(crate) const SEEK_STEP: f64 = 10.0;
/// Message on the video while the engine is paused on a network error (REQ-PLAY-082).
const NET_MSG: &str = "網路中斷，按播放鍵重試";
/// The default subtitle track's menu neighbours are downloaded in the background after this
/// delay, so a switch up or down is instant. Other tracks load when they are picked.
const PREFETCH_AFTER: Duration = Duration::from_secs(3);
/// Most subtitle tracks kept in memory; the least recently used goes first (G7-SUBS).
const SUB_CACHE_MAX: usize = 8;
/// A message on the video (for example a failed subtitle download) stays this long.
const NOTICE_FOR: Duration = Duration::from_secs(3);
/// The loading notice of a picked subtitle track stays until the download ends, at most this
/// long; then the pick counts as failed (G7-SUBS-FIX).
const LOADING_MAX: Duration = Duration::from_secs(30);
/// Largest subtitle file read from disk (`SubSrc::File`).
pub const SUB_FILE_MAX: u64 = 10 << 20;

/// Where a subtitle track is read from.
#[derive(Clone, Debug)]
pub enum SubSrc {
    Url(String),
    File(PathBuf),
    /// HLS WebVTT segment URLs in order, merged in memory (`hls::subtitle_text`, D1-HLS).
    Segments(Vec<String>),
}

/// One subtitle language in the subtitle menu.
#[derive(Clone, Debug)]
pub struct SubSource {
    pub lang: String,
    /// Forced narrative: shown even when subtitles are off.
    pub forced: bool,
    pub src: SubSrc,
}

pub struct Config {
    /// Window title.
    pub title: String,
    /// Title and episode shown in the control bar (REQ-UX-020).
    pub bar_title: BarTitle,
    /// Subtitle menu entries known at start (for example local files), in menu order
    /// (after "關閉" and after the `subs_later` entries).
    pub subs: Vec<SubSource>,
    /// Subtitle entries that need a slow fetch (the title's track list). Runs in a
    /// background thread after the window opens; the menu shows "載入中" until it returns.
    /// These entries come first in the menu.
    pub subs_later: Option<Box<dyn FnOnce() -> Vec<SubSource> + Send>>,
    /// Language shown at start. When no regular track has it, subtitles start off (REQ-PLAY-052).
    pub sub_lang: String,
    /// Audio track names, used only when the engine lists none (`View::audio_tracks`).
    pub audio: Vec<String>,
    /// Subtitle row box opacity in percent, 0 to 100 (`subs_render::bg_opacity`, REQ-PLAY-056).
    pub sub_bg_opacity: u8,
    /// Public test content (`testcontent`, e.g. Sintel). Only then may a test screenshot
    /// (`shot`) save the decoded picture; false for a Netflix title.
    pub test_content: bool,
    /// Close the window `ERROR_EXIT_AFTER` after the engine stops on an error (REQ-PLAY-087).
    /// True for the `test-*` commands; false for `play` and `browse`: the message stays until
    /// the user closes the window.
    pub exit_on_error: bool,
    /// Episodes of the playing show, from the browse window (UX-NEXT): the episode panel,
    /// the next episode button and countdown. None: a movie, or not known (`play`, `test-*`).
    pub episodes: Option<crate::player_next::Episodes>,
}

/// `Config::exit_on_error`: the error message stays this long, then the window closes.
pub const ERROR_EXIT_AFTER: Duration = Duration::from_secs(3);

/// What `ErrorExit::poll` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorExitStep {
    /// Nothing to do (no error, or `exit_on_error` is off).
    Stay,
    /// The message is shown; repaint after this time.
    Wait(Duration),
    /// The time is over: close the window now.
    Close,
}

/// The close after an error of `Config::exit_on_error`.
#[derive(Clone, Copy, Debug)]
pub struct ErrorExit {
    on: bool,
    /// The error was first seen.
    since: Option<Instant>,
    /// `poll` returned `Close` before (the close is logged once).
    closing: bool,
}

impl ErrorExit {
    pub fn new(on: bool) -> Self {
        ErrorExit { on, since: None, closing: false }
    }

    /// True only the first time: log the close once (the close command is sent on each pass
    /// until the window is gone).
    pub fn first_close(&mut self) -> bool {
        !std::mem::replace(&mut self.closing, true)
    }

    /// Call on each pass while the error message is shown.
    pub fn poll(&mut self, now: Instant) -> ErrorExitStep {
        if !self.on {
            return ErrorExitStep::Stay;
        }
        let since = *self.since.get_or_insert(now);
        match (since + ERROR_EXIT_AFTER).checked_duration_since(now) {
            Some(d) if !d.is_zero() => ErrorExitStep::Wait(d),
            _ => ErrorExitStep::Close,
        }
    }
}

/// Open the playback window and run until it closes (window closed, `Q`, end of play).
/// The caller stops the engine afterwards.
pub fn run(view: View, cfg: Config) -> Result<()> {
    // Low power GPU: the CDM decodes on the CPU, the GPU only converts colour (G3-VIDEO: -17 MiB).
    let mut wgpu_options = egui_wgpu::WgpuConfiguration::default();
    if let egui_wgpu::WgpuSetup::CreateNew(c) = &mut wgpu_options.wgpu_setup {
        c.power_preference = wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
        // Vulkan only, GL when Vulkan has no adapter: GL costs about 16 MiB PSS (TD-PSS-VULKAN).
        c.instance_descriptor.backends = crate::gpu_select::backends();
    }
    let opts = eframe::NativeOptions {
        viewport: crate::app_window::viewport(cfg.title.clone()),
        wgpu_options,
        ..Default::default()
    };
    let mut view = Some(view);
    let mut cfg = Some(cfg);
    eframe::run_native(
        "omniplay",
        opts,
        Box::new(|cc| {
            let rs = cc.wgpu_render_state.as_ref().ok_or_else(|| anyhow!("wgpu backend not available"))?;
            let ai = rs.adapter.get_info();
            eprintln!("[ui] GPU: {} ({:?}, {:?})", ai.name, ai.device_type, ai.backend);
            // Subtitles and the Chinese menu labels need the CJK font (mapped, not read: G4-FONTMEM).
            subs_render::install_fonts(&cc.egui_ctx);
            let view = view.take().expect("app created once");
            let p = Player::new(view, cfg.take().expect("app created once"), rs, cc.egui_ctx.clone(), is_x11(cc), false);
            Ok(Box::new(Standalone(p)))
        }),
    )
    .map_err(|e| anyhow!("eframe: {e}"))
}

/// Visuals of the playback screen (`Player::new` sets them).
pub fn set_style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0, Color32::BLACK);
    for (w, g) in [
        (&mut v.widgets.inactive, WIDGET_INACTIVE_BG),
        (&mut v.widgets.hovered, WIDGET_HOVERED_BG),
        (&mut v.widgets.active, WIDGET_ACTIVE_BG),
    ] {
        w.weak_bg_fill = g;
        w.bg_fill = g;
        w.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    }
    v.widgets.inactive.bg_fill = SLIDER_RAIL;
    v.window_fill = WINDOW_FILL;
    ctx.set_visuals(v);
}

/// A parsed subtitle track.
type Loaded = Arc<subs::Track>;
/// A finished subtitle download: track, whether it came from `request` (not the prefetch),
/// and the result.
type SubMsg = (usize, bool, Result<subs::Track, String>);

/// What `Player::update` gives back after each pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerState {
    Running,
    /// Embedded player only: the user went back (`via` = "Esc", "Q") or the play ended
    /// (`via` = "ended"). The caller stops the engine (`Engine::finish`) and drops the player.
    Closed(&'static str),
    /// Retry after E123 (only after `enable_retry`): the caller drops the player, finishes the
    /// engine, and only then starts the title again (G7-RETRY).
    Retry,
}

/// Least time between two playback starts of the same title, so the retry button cannot send
/// many license requests (G7-RETRY).
pub const RETRY_GAP: Duration = Duration::from_secs(10);

/// The retry button of the E123 screen. It sends a new start `RETRY_GAP` after the start of the
/// failed attempt at the earliest. A press before that arms it: the retry then runs when the
/// countdown ends (no second request in the gap).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RetryGate {
    ready_at: Instant,
    armed: bool,
}

impl RetryGate {
    /// `since`: when the start of the attempt that failed began.
    pub fn new(since: Instant) -> Self {
        RetryGate { ready_at: since + RETRY_GAP, armed: false }
    }

    /// The button was pressed: true when the retry runs now; else it is armed.
    pub fn press(&mut self, now: Instant) -> bool {
        if now >= self.ready_at {
            return true;
        }
        self.armed = true;
        false
    }

    /// Armed and the countdown has ended: the retry runs now.
    pub fn due(&self, now: Instant) -> bool {
        self.armed && now >= self.ready_at
    }

    /// Time left in the countdown, None when it has ended.
    pub fn left(&self, now: Instant) -> Option<Duration> {
        let d = self.ready_at.saturating_duration_since(now);
        (!d.is_zero()).then_some(d)
    }

    pub fn armed(&self) -> bool {
        self.armed
    }
}

/// The `NFVIEW_UI_SCRIPT` actions not run yet, and their time base: handed from one standalone
/// player to the next one after a retry, so each action runs once.
pub struct ScriptState {
    t0: Instant,
    items: std::collections::VecDeque<(Duration, String)>,
}

/// The playback screen of one `engine::View`.
pub struct Player {
    pub(crate) view: View,
    video: VideoOut,
    pub(crate) ctx: egui::Context,
    t0: Instant,
    pub(crate) title_audio: Vec<String>,
    pub(crate) subs: Vec<SubSource>,
    /// Menu order of `subs` (indexes into `subs`).
    pub(crate) order: Vec<usize>,
    /// The `subs_later` list, until it arrives.
    pub(crate) list_rx: Option<Receiver<Vec<SubSource>>>,
    /// Default subtitle language (applied again when `subs_later` arrives).
    sub_lang: String,
    /// `Config::sub_bg_opacity`.
    sub_bg_opacity: u8,
    /// `Config::test_content`.
    test_content: bool,
    /// The user chose a subtitle setting; a late default does not change it.
    sub_chosen: bool,
    /// Selected regular track (None = off). The shown track follows when it is loaded.
    pub(crate) sel: Option<usize>,
    /// Shown regular track.
    shown: Option<(usize, Loaded)>,
    /// Last regular track that was on, for `C`.
    last_on: Option<usize>,
    cache: SubCache<Loaded>,
    /// Default track (`sub_lang`), kept in the cache.
    sub_default: Option<usize>,
    /// Tracks being downloaded by `request`, with the time they were requested. Only the
    /// result of that request removes the entry (not a prefetch result).
    loading: HashMap<usize, Instant>,
    sub_tx: Sender<SubMsg>,
    sub_rx: Receiver<SubMsg>,
    /// Message shown on the video, and when it was set. It is hidden `NOTICE_FOR` after that
    /// time, so a loading notice sets a later time (`LoadingNotice::notice_at`).
    notice: Option<(String, Instant)>,
    /// Track whose loading notice is in `notice`.
    loading_notice: Option<LoadingNotice>,
    /// Forced narrative track, shown while subtitles are off.
    forced: Option<usize>,
    /// Volume in percent, kept while muted.
    pub(crate) volume: i32,
    pub(crate) muted: bool,
    /// Last volume or mute change not saved yet (REQ-PLAY-034).
    volume_unsaved: Option<Instant>,
    pub(crate) menu: Option<Menu>,
    /// Menu rectangle of the last pass (for click-outside).
    pub(crate) menu_rect: Option<Rect>,
    pub(crate) fullscreen: bool,
    /// Fullscreen change asked for: (when, target, via).
    fs_req: Option<(Instant, bool, &'static str)>,
    /// Window runs on the winit X11 backend (XWayland included). See `toggle_fullscreen`.
    x11: bool,
    /// Last fullscreen state change seen by `watch_fullscreen`.
    fs_changed: Option<Instant>,
    /// Window rectangles (inner, outer, viewport size) of the last `geometry` log line, and when
    /// they changed. Wayland gives no position, so inner and outer are unknown there.
    geom: Option<(Option<Rect>, Option<Rect>, Vec2, Instant)>,
    /// X11: client area to restore after leaving fullscreen, and the client area position at
    /// our latest request to enter fullscreen (where winit puts the frame when it leaves).
    fs_saved: Option<(Rect, Pos2)>,
    /// X11: left fullscreen; check the position once the window is placed (`watch_geometry`).
    fs_check: bool,
    pub(crate) last_move: Instant,
    pub(crate) bar_shown: bool,
    /// Clicks and window drag on the video (REQ-PLAY-011, 040, 044).
    clicks: VideoPointer,
    pub(crate) layout_log: bool,
    pub(crate) last_layout: String,
    /// Control bar text (`Config::bar_title`).
    pub(crate) bar_text: String,
    /// Test actions from `NFVIEW_UI_SCRIPT`, in time order (time since start).
    script: VecDeque<(Duration, String)>,
    /// Pointer events of `move=` and `tap=` actions, one group per frame (`raw_input`).
    inject: VecDeque<Vec<Event>>,
    clock_seen: bool,
    /// Progress bar drag in progress: the time shown (seek on release).
    pub(crate) drag: Option<f64>,
    /// A seek or a track switch was asked after the tick: tick again at once, so the engine
    /// is polled for the new frame (its waker only fires after a tick found no frame).
    kick: bool,
    /// Since the last seek: waiting for its first frame, and for the first regular subtitle
    /// cue (logged once each, for the seek tests).
    seek_frame: Option<Instant>,
    seek_cue: Option<Instant>,
    /// Last seen `View::ended` and network error state, to log each change once.
    ended_seen: bool,
    net_seen: bool,
    /// In the browse window (B3-PLAY), not in a window of its own.
    embedded: bool,
    /// Embedded player: closed, and how.
    pub(crate) closed: Option<&'static str>,
    /// Retry button on the E123 screen (`enable_retry`); None: no retry (`run`, test commands).
    retry: Option<RetryGate>,
    /// The retry was asked for (`PlayerState::Retry`).
    retrying: bool,
    /// Embedded player: `close` asked to leave fullscreen (see `take_fs_restore`).
    closed_fs: bool,
    /// Progress reports (B4-WIRE), ticked on each pass. The caller finishes them.
    report: Option<PlayReport>,
    /// User seeks so far, for `report`.
    seeks: u64,
    /// `Config::exit_on_error`.
    error_exit: ErrorExit,
    /// `Config::episodes` and the next-episode state (`player_next`).
    pub(crate) next: Option<crate::player_next::NextState>,
    /// Embedded player, a movie played to the end: the post-play screen is shown, since then
    /// (`end_step`, REQ-UX-034).
    post_play: Option<Instant>,
    /// The choice carried from the episode before (`carry_tracks`, REQ-PLAY-063), until the
    /// subtitle track is picked.
    carry: Option<crate::player_next::NextTracks>,
    /// The "跳過片頭" button (`set_intro`, UX-SKIP).
    pub(crate) skip: crate::player_skip::SkipState,
    /// The right-click menu of the video (UX-CONTEXT-MENU-PLAYER, REQ-UX-076).
    pub(crate) ctxmenu: crate::context_menu::Host<()>,
}

impl Player {
    /// `x11`: the window runs on the winit X11 backend (see `toggle_fullscreen`).
    /// `embedded`: in the browse window. The test actions of `NFVIEW_UI_SCRIPT` are then left to
    /// the browse window (its key actions reach the player as input), so they run only once.
    pub fn new(view: View, cfg: Config, rs: &egui_wgpu::RenderState, ctx: egui::Context, x11: bool, embedded: bool) -> Self {
        set_style(&ctx);
        let waker = ctx.clone();
        view.set_waker(move || waker.request_repaint());
        let video = VideoOut::new(rs);
        let (sub_tx, sub_rx) = mpsc::channel();
        let now = Instant::now();
        let mut p = Player {
            view,
            video,
            ctx,
            t0: now,
            title_audio: Vec::new(),
            order: (0..cfg.subs.len()).collect(),
            subs: cfg.subs,
            list_rx: None,
            sub_lang: cfg.sub_lang,
            sub_bg_opacity: cfg.sub_bg_opacity,
            test_content: cfg.test_content,
            sub_chosen: false,
            notice: None,
            loading_notice: None,
            sel: None,
            shown: None,
            last_on: None,
            cache: SubCache::default(),
            sub_default: None,
            loading: HashMap::new(),
            sub_tx,
            sub_rx,
            forced: None,
            volume: 100,
            muted: false,
            volume_unsaved: None,
            menu: None,
            menu_rect: None,
            fullscreen: false,
            fs_req: None,
            x11,
            fs_changed: None,
            geom: None,
            fs_saved: None,
            fs_check: false,
            last_move: now,
            bar_shown: true,
            clicks: VideoPointer::default(),
            layout_log: std::env::var("NFVIEW_UI_LAYOUT").is_ok_and(|v| v == "1"),
            last_layout: String::new(),
            bar_text: cfg.bar_title.text(),
            inject: VecDeque::new(),
            script: if embedded { Default::default() } else { parse_script(&std::env::var("NFVIEW_UI_SCRIPT").unwrap_or_default()) },
            clock_seen: false,
            drag: None,
            kick: false,
            seek_frame: None,
            seek_cue: None,
            ended_seen: false,
            net_seen: false,
            embedded,
            closed: None,
            retry: None,
            retrying: false,
            closed_fs: false,
            report: None,
            seeks: 0,
            error_exit: ErrorExit::new(cfg.exit_on_error),
            next: cfg.episodes.map(crate::player_next::NextState::new),
            post_play: None,
            carry: None,
            skip: Default::default(),
            ctxmenu: crate::context_menu::Host::new(std::env::var("NFVIEW_UI_LAYOUT").is_ok_and(|v| v == "1")),
        };
        let tracks = p.view.audio_tracks();
        p.title_audio = if tracks.is_empty() { cfg.audio } else { tracks };
        if let Some(f) = cfg.subs_later {
            p.list_rx = spawn_list(p.ctx.clone(), f);
        }
        p.restore_volume();
        p.log_sub_menu();
        eprintln!("[ui] audio menu: {}", p.title_audio.join(" "));
        eprintln!("[ui] bar title: {}", if p.bar_text.is_empty() { "(none)" } else { &p.bar_text });
        p.add_subs(0);
        p
    }

    /// It plays public test content (`Config::test_content`): a test screenshot may be taken.
    pub fn test_content(&self) -> bool {
        self.test_content
    }

    /// Show the retry button on the E123 screen (G7-RETRY). `since`: when the start of this
    /// attempt began (the 10 s gap counts from it). The caller handles `PlayerState::Retry`.
    pub fn enable_retry(&mut self, since: Instant) {
        self.retry = Some(RetryGate::new(since));
    }

    /// Standalone player: the test script actions not run yet (see `ScriptState`).
    pub fn take_script(&mut self) -> ScriptState {
        ScriptState { t0: self.t0, items: std::mem::take(&mut self.script) }
    }

    /// Standalone player after a retry: go on with the script of the player before, and use its
    /// time base (also for the log times).
    pub fn resume_script(&mut self, s: ScriptState) {
        self.t0 = s.t0;
        self.script = s.items;
    }

    /// Stopped on E123 and the retry button is on.
    fn e123(&self) -> bool {
        self.retry.is_some() && self.view.error().is_some_and(|m| crate::netflix::is_e123_message(&m))
    }

    /// The retry button (Enter, click): retry now, or arm it until the countdown ends.
    fn press_retry(&mut self, via: &str) {
        let now = Instant::now();
        let Some(g) = &mut self.retry else { return };
        if g.press(now) {
            self.start_retry(via, now);
        } else {
            let left = g.left(now).unwrap_or_default().as_secs_f64();
            eprintln!("[ui] t={:.3} retry via={via} armed: runs in {left:.1}s (10 s gap)", self.secs(now));
        }
    }

    /// Ask the caller for the retry. Embedded: leave fullscreen first, as `close` (the browse
    /// page shows "準備播放…").
    fn start_retry(&mut self, via: &str, now: Instant) {
        eprintln!("[ui] t={:.3} retry via={via}", self.secs(now));
        if self.embedded && self.fullscreen {
            self.toggle_fullscreen("retry");
            self.closed_fs = true;
        }
        self.retrying = true;
    }

    /// E123 screen, `Esc` or the close button: back (embedded) or close the window.
    fn leave_error(&mut self, via: &'static str) {
        if self.embedded {
            self.close(via);
        } else {
            eprintln!("[ui] t={:.3} quit via={via}", self.secs(Instant::now()));
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Entries `subs[from..]` are new: pick the forced and the default track among them,
    /// and prefetch the default's neighbours once the list is complete.
    fn add_subs(&mut self, from: usize) {
        if self.forced.is_none() {
            self.forced = (from..self.subs.len()).find(|&i| self.subs[i].forced);
            if let Some(f) = self.forced {
                self.request(f);
            }
        }
        if self.carry.is_some() {
            self.carry_subs();
        } else if self.sel.is_none() && !self.sub_chosen {
            let lang = self.sub_lang.clone();
            match self.default_sub() {
                Some(i) => {
                    eprintln!("[ui] subtitles: default {lang} found");
                    self.sub_default = Some(i);
                    self.select_sub(Some(i), "default");
                }
                None if self.list_rx.is_some() => eprintln!("[ui] subtitles: default {lang} not in the list yet; waiting for the track list"),
                None => eprintln!("[ui] subtitles: default {lang} not in the list; subtitles off"),
            }
        }
        if self.list_rx.is_none() {
            let regular: Vec<usize> = self.order.iter().copied().filter(|&i| !self.subs[i].forced).collect();
            let list = prefetch_list(&regular, self.sub_default);
            let langs: Vec<&str> = list.iter().map(|&i| self.subs[i].lang.as_str()).collect();
            eprintln!("[ui] subtitles: prefetch {}", if langs.is_empty() { "(none)".to_string() } else { langs.join(",") });
            self.prefetch(&list, PREFETCH_AFTER.saturating_sub(self.t0.elapsed()));
        }
    }

    /// The regular track of the default rule (REQ-PLAY-052): `sub_lang`. The last match in menu
    /// order wins, so a `--subs` file (after the title's tracks) is preferred.
    fn default_sub(&self) -> Option<usize> {
        self.order.iter().rev().copied().find(|&i| !self.subs[i].forced && self.subs[i].lang == self.sub_lang)
    }

    /// The next episode of a show starts with the choice of the episode before (REQ-PLAY-063):
    /// `t.audio` is the engine's first track already; the subtitle setting follows here once
    /// the track list is known.
    pub fn carry_tracks(&mut self, t: crate::player_next::NextTracks) {
        self.carry = Some(t);
        self.carry_subs();
    }

    /// The subtitle track of `carry` (`player_next::pick_sub`), and the `next tracks` line.
    /// Waits for the `subs_later` list while the carried language is not in the menu yet.
    fn carry_subs(&mut self) {
        let Some(t) = self.carry.clone() else { return };
        if self.sub_chosen {
            // The user chose before the list came: that choice stays.
            self.carry = None;
            return;
        }
        let regular: Vec<usize> = self.order.iter().copied().filter(|&i| !self.subs[i].forced).collect();
        let tracks: Vec<(String, crate::player_next::SubKind)> = regular.iter().map(|&i| (self.subs[i].lang.clone(), crate::player_next::SubKind::Regular)).collect();
        let default = self.default_sub().and_then(|d| regular.iter().position(|&i| i == d));
        let (pick, matched) = crate::player_next::pick_sub(&t.subs, &tracks, default);
        if !matched && self.list_rx.is_some() {
            eprintln!("[ui] subtitles: carried track not in the list yet; waiting for the track list");
            return;
        }
        self.carry = None;
        let pick = pick.map(|p| regular[p]);
        self.sub_default = pick;
        if pick != self.sel {
            self.select_sub(pick, "next");
        }
        // A later default does not change it.
        self.sub_chosen = true;
        let lang = pick.map(|i| self.subs[i].lang.clone());
        eprintln!("[ui] {}", crate::player_next::tracks_line(&t, lang.as_deref(), matched));
    }

    /// The `subs_later` list arrived: put it first in the menu.
    fn poll_list(&mut self) {
        let Some(rx) = &self.list_rx else { return };
        let list = match rx.try_recv() {
            Ok(v) => v,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                // The thread panicked before it sent (its exit still repaints): no list.
                eprintln!("[ui] subtitles: track list thread ended without a list");
                Vec::new()
            }
        };
        self.list_rx = None;
        let from = self.subs.len();
        self.subs.extend(list);
        self.order = (from..self.subs.len()).chain(self.order.drain(..)).collect();
        self.log_sub_menu();
        // An open menu keeps the highlight on the same entry.
        if let Some(m) = &mut self.menu
            && m.kind == MenuKind::Subs
            && m.hi > 0
        {
            m.hi += self.subs.len() - from;
        }
        self.add_subs(from);
    }

    /// Download tracks `list` (not cached or loading yet) one after another in one background
    /// thread. Called once, when the track list is complete.
    fn prefetch(&self, list: &[usize], delay: Duration) {
        let list: Vec<(usize, SubSrc, String)> = list.iter().filter(|&&i| !self.cache.contains(i) && !self.loading.contains_key(&i)).map(|&i| (i, self.subs[i].src.clone(), self.subs[i].lang.clone())).collect();
        if list.is_empty() {
            return;
        }
        let (tx, ctx) = (self.sub_tx.clone(), self.ctx.clone());
        let r = std::thread::Builder::new().name("subs-prefetch".into()).spawn(move || {
            std::thread::sleep(delay);
            for (i, src, lang) in list {
                let r = load_sub(&src, &lang).map_err(|e| format!("{e:#}"));
                if tx.send((i, false, r)).is_err() {
                    return; // window closed
                }
                ctx.request_repaint();
            }
        });
        if let Err(e) = r {
            eprintln!("[ui] subtitles: cannot start the prefetch thread: {e}");
        }
    }

    /// The subtitle track on screen: the selected regular track, else the forced track while
    /// subtitles are off. Its index, and the parsed track when it is loaded.
    pub(crate) fn screen_sub(&self) -> Option<(usize, Option<Loaded>)> {
        match self.sel {
            Some(i) => Some((i, self.shown.as_ref().filter(|(j, _)| *j == i).map(|(_, t)| t.clone()))),
            None => self.forced.map(|f| (f, self.cache.peek(f).cloned())),
        }
    }

    pub(crate) fn secs(&self, now: Instant) -> f64 {
        (now - self.t0).as_secs_f64()
    }

    // ---- actions ----

    /// Play key, play button and single click. At the end of play: replay from the start
    /// (REQ-PLAY-014). After a network error the engine is paused, so this resumes, and the
    /// engine reconnects at the current position (REQ-PLAY-082).
    pub(crate) fn toggle_pause(&mut self, via: &str, since: Instant) {
        if self.view.ended() {
            self.seek_to(0.0, "replay");
            self.view.pause(false);
            if let Some(r) = &self.report {
                r.replay(self.seeks);
            }
            return;
        }
        let on = !self.view.is_paused();
        let pos = self.view.position().unwrap_or(0.0);
        self.view.pause(on);
        let now = Instant::now();
        eprintln!(
            "[ui] t={:.3} {} via={via} pos={pos:.3}s latency={:.1}ms",
            self.secs(now),
            if on { "pause" } else { "play" },
            (now - since).as_secs_f64() * 1000.0
        );
    }

    /// Seek to `t` seconds (the engine clamps it to the movie). Keeps the pause state
    /// (REQ-PLAY-023). `seek done` is logged when the engine reports the seek complete.
    pub(crate) fn seek_to(&mut self, t: f64, via: &str) {
        let from = self.view.position().unwrap_or(0.0);
        self.view.seek(t);
        self.seeks += 1;
        self.kick = true;
        let now = Instant::now();
        self.seek_frame = Some(now);
        self.seek_cue = self.sel.is_some().then_some(now);
        let target = self.view.position().unwrap_or(t);
        eprintln!("[ui] t={:.3} seek via={via} target={target:.3} from={from:.3}", self.secs(Instant::now()));
    }

    pub(crate) fn step_seek(&mut self, d: f64, via: &str) {
        let pos = self.view.position().unwrap_or(0.0);
        self.seek_to(pos + d, via);
    }

    /// Select audio track `i` (REQ-PLAY-060, 061).
    pub(crate) fn select_audio(&mut self, i: usize, via: &str) {
        let Some(name) = self.title_audio.get(i).cloned() else { return };
        let pos = self.view.position().unwrap_or(0.0);
        let now = self.secs(Instant::now());
        if i == self.view.audio_track() {
            eprintln!("[ui] t={now:.3} audio track={name} via={via} pos={pos:.3} (current track; unchanged)");
            return;
        }
        if !self.view.has_audio() {
            // No audio output (NFVIEW_NO_AUDIO=1 or no device): the engine keeps the track.
            eprintln!("[ui] t={now:.3} audio track={name} via={via} ignored (no audio)");
            return;
        }
        self.view.set_audio_track(i);
        self.kick = true;
        eprintln!("[ui] t={now:.3} audio track={name} via={via} pos={pos:.3}");
    }

    /// Log the seek and track switch reports of the engine (complete after 2 s of play, or
    /// superseded by a later one).
    fn log_events(&mut self, now: Instant) {
        // Missing values print as `-`. `frame_ms`: time to the first frame at the target
        // (lead decision 39). A seek while paused reports at that frame, with `resume_ms=-`.
        let ms = |v: Option<f64>| v.map_or("-".into(), |v| format!("{v:.0}"));
        while let Some(e) = self.view.take_event() {
            let sup = if e.superseded { " superseded" } else { "" };
            let sync = e.sync_p95_2s.map_or("-".into(), |v| format!("{v:.1}ms"));
            match &e.track {
                None => eprintln!(
                    "[ui] t={:.3} seek done target={:.3} first_pts={} frame_ms={} resume_ms={} sync_p95_2s={sync}{sup}",
                    self.secs(now),
                    e.clamped,
                    e.first_pts.map_or("-".into(), |v| format!("{v:.3}")),
                    ms(e.frame_ms),
                    ms(e.resume_ms)
                ),
                Some(lang) => eprintln!("[ui] t={:.3} audio switch done track={lang} at={:.3} resume_ms={} sync_p95_2s={sync}{sup}", self.secs(now), e.target, ms(e.resume_ms)),
            }
        }
    }

    /// Log the start and the end of the end-of-play and network error states.
    fn watch_state(&mut self, now: Instant) {
        let ended = self.view.ended();
        if ended != self.ended_seen {
            self.ended_seen = ended;
            let pos = self.view.position().unwrap_or(0.0);
            let what = if ended { "ended (last frame stays; play button = replay)" } else { "ended state left" };
            eprintln!("[ui] t={:.3} {what} pos={pos:.3}s", self.secs(now));
        }
        let net = self.view.net_error();
        if net.is_some() != self.net_seen {
            self.net_seen = net.is_some();
            match net {
                Some(e) => eprintln!("[ui] t={:.3} network error shown: {NET_MSG} ({e})", self.secs(now)),
                None => eprintln!("[ui] t={:.3} network error cleared", self.secs(now)),
            }
        }
    }

    pub(crate) fn apply_volume(&mut self, via: &str) {
        self.output_volume(via);
        self.volume_unsaved = Some(Instant::now());
    }

    fn output_volume(&mut self, via: &str) {
        let eff = if self.muted { 0 } else { self.volume };
        self.view.set_volume(eff as f32 / 100.0);
        eprintln!("[ui] t={:.3} volume={}% muted={} output={eff}% via={via}", self.secs(Instant::now()), self.volume, self.muted);
    }

    /// The volume and mute of the last play (REQ-PLAY-034), shared by all services.
    fn restore_volume(&mut self) {
        let (volume, muted, warn) = crate::settings::saved_volume(crate::settings::Settings::load(&crate::settings::file()));
        if let Some(w) = warn {
            eprintln!("[ui] warning: saved volume not used ({w}); default used");
        }
        self.volume = volume;
        self.muted = muted;
        eprintln!("[ui] volume restored={volume} muted={muted}");
        self.output_volume("restore");
    }

    /// Save the volume and mute when the last change is `VOLUME_SAVE_AFTER` old, or at once
    /// (`force`, leaving the play). Returns the time until the save is due.
    fn save_volume(&mut self, now: Instant, force: bool) -> Option<Duration> {
        let at = self.volume_unsaved?;
        let left = (at + VOLUME_SAVE_AFTER).saturating_duration_since(now);
        if !force && !left.is_zero() {
            return Some(left);
        }
        self.volume_unsaved = None;
        let path = crate::settings::file();
        let r = crate::settings::Settings::load(&path).and_then(|mut s| {
            s.set_int(crate::settings::VOLUME, self.volume.into());
            s.set_bool(crate::settings::MUTED, self.muted);
            s.save(&path)
        });
        match r {
            Ok(()) => eprintln!("[ui] volume saved={} muted={}", self.volume, self.muted),
            Err(e) => eprintln!("[ui] warning: cannot save the volume: {e}"),
        }
        None
    }

    fn step_volume(&mut self, d: i32, via: &str) {
        self.muted = false;
        self.volume = (self.volume + d).clamp(0, 100);
        self.apply_volume(via);
    }

    pub(crate) fn toggle_mute(&mut self, via: &str) {
        self.muted = !self.muted;
        self.apply_volume(via);
    }

    pub(crate) fn toggle_fullscreen(&mut self, via: &'static str) {
        let target = !self.fullscreen;
        self.fs_req = Some((Instant::now(), target, via));
        // See `watch_geometry`: X11 restores the saved client area after the exit.
        if target && self.x11 {
            let cur = self.ctx.input(|i| i.viewport().inner_rect);
            self.fs_saved = fs_save(self.fs_check, self.fs_saved, cur);
        }
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(target));
    }

    /// Start a download of subtitle track `i` unless it is cached or already loading.
    fn request(&mut self, i: usize) {
        if self.cache.contains(i) || self.loading.contains_key(&i) {
            return;
        }
        self.loading.insert(i, Instant::now());
        let (src, lang, tx, ctx) = (self.subs[i].src.clone(), self.subs[i].lang.clone(), self.sub_tx.clone(), self.ctx.clone());
        let r = std::thread::Builder::new().name("subs-load".into()).spawn(move || {
            let r = load_sub(&src, &lang).map_err(|e| format!("{e:#}"));
            let _ = tx.send((i, true, r));
            ctx.request_repaint();
        });
        if let Err(e) = r {
            self.loading.remove(&i);
            let now = Instant::now();
            eprintln!("[ui] t={:.3} subtitles {}: cannot start the download thread: {e}", self.secs(now), self.subs[i].lang);
            self.pick_failed(i, now);
        }
    }

    /// Select a regular track (None = off). The old track stays on screen until the new one
    /// is loaded.
    pub(crate) fn select_sub(&mut self, i: Option<usize>, via: &str) {
        let now = Instant::now();
        if let Some(p) = self.sel {
            self.clear_loading_notice(p, now);
        }
        self.sel = i;
        if via != "default" {
            self.sub_chosen = true;
        }
        let name = i.map_or("關閉", |i| self.subs[i].lang.as_str()).to_string();
        eprintln!("[ui] t={:.3} subtitles={name} via={via}", self.secs(now));
        match i {
            None => self.shown = None,
            Some(i) => {
                self.last_on = Some(i);
                match self.cache.get(i) {
                    Some(t) => {
                        self.shown = Some((i, t.clone()));
                        eprintln!("[ui] t={:.3} subtitles={name} shown (cached) latency=0.0ms", self.secs(now));
                    }
                    None => {
                        self.request(i);
                        // The user's choice is not cached and is downloading (a failed start
                        // has shown the failure notice): show that it is loading.
                        if via != "default" && via != "next" && self.loading.contains_key(&i) {
                            let msg = loading_msg(&name);
                            eprintln!("[ui] t={:.3} notice: {msg}", self.secs(now));
                            let n = LoadingNotice { track: i, since: now };
                            self.notice = Some((msg, n.notice_at()));
                            self.loading_notice = Some(n);
                        }
                    }
                }
            }
        }
    }

    /// Hide the loading notice of track `i`, if it is the one shown. Compares the track
    /// index: two tracks can have the same language.
    fn clear_loading_notice(&mut self, i: usize, now: Instant) {
        if self.loading_notice.is_some_and(|n| n.is_for(i)) {
            self.loading_notice = None;
            if self.notice.take().is_some() {
                eprintln!("[ui] t={:.3} notice hidden", self.secs(now));
            }
        }
    }

    /// Track `i` did not load (download failed, timed out, or did not start). When it is the
    /// selected track, the menu goes back to the track on screen and a failure notice shows.
    fn pick_failed(&mut self, i: usize, now: Instant) {
        let shown = self.shown.as_ref().map(|(j, _)| *j);
        let Some(back) = failed_pick(self.sel, self.cache.contains(i), i, shown) else { return };
        self.loading.remove(&i);
        self.clear_loading_notice(i, now);
        self.sel = back;
        let lang = &self.subs[i].lang;
        let back = back.map_or("關閉", |j| self.subs[j].lang.as_str());
        eprintln!("[ui] t={:.3} subtitles={back} via=load-failed (menu restored; notice shown)", self.secs(now));
        let msg = format!("字幕 {lang} 載入失敗");
        eprintln!("[ui] t={:.3} notice: {msg}", self.secs(now));
        self.notice = Some((msg, now));
    }

    fn poll_subs(&mut self) {
        while let Ok((i, from_request, r)) = self.sub_rx.try_recv() {
            let asked = if from_request { self.loading.remove(&i) } else { self.loading.get(&i).copied() };
            let now = Instant::now();
            let lang = self.subs[i].lang.clone();
            match r {
                Ok(t) => {
                    if self.cache.contains(i) {
                        continue; // loaded twice (prefetch and a request)
                    }
                    let t = Arc::new(t);
                    let keep = [self.shown.as_ref().map(|(j, _)| *j), self.sel, self.forced, self.sub_default];
                    for j in self.cache.insert(i, t.clone(), &keep.into_iter().flatten().collect::<Vec<_>>()) {
                        eprintln!("[ui] subtitles: evict {}", self.subs[j].lang);
                    }
                    if self.sel == Some(i) {
                        self.clear_loading_notice(i, now);
                        self.shown = Some((i, t.clone()));
                        let ms = asked.map_or(0.0, |a| (now - a).as_secs_f64() * 1000.0);
                        eprintln!("[ui] t={:.3} subtitles={lang} shown cues={} latency={ms:.1}ms", self.secs(now), t.cues().len());
                    }
                }
                Err(e) => {
                    let via = if from_request { "request" } else { "prefetch" };
                    eprintln!("[ui] t={:.3} subtitles {lang}: load failed via={via} ({e}); keeping the previous track", self.secs(now));
                    // A failed prefetch of the selected track counts too: the request for it
                    // returned early (or is still running) and shows no failure itself.
                    self.pick_failed(i, now);
                }
            }
        }
        // The loading notice is due to be hidden: the download took too long.
        let now = Instant::now();
        if let Some(n) = self.loading_notice
            && n.timed_out(now)
        {
            eprintln!("[ui] t={:.3} subtitles {}: still loading after {}s; giving up", self.secs(now), self.subs[n.track].lang, LOADING_MAX.as_secs());
            self.clear_loading_notice(n.track, now);
            self.pick_failed(n.track, now);
        }
    }

    fn toggle_subs(&mut self, via: &str) {
        if self.sel.is_some() {
            self.select_sub(None, via);
        } else {
            let i = self.last_on.or_else(|| self.order.iter().copied().find(|&i| !self.subs[i].forced));
            if let Some(i) = i {
                self.select_sub(Some(i), via);
            }
        }
    }

    // ---- input ----

    /// Run the due `NFVIEW_UI_SCRIPT` actions (test input on a display without an input
    /// device; syntax at `parse_script`). Runs before `keys`, so a `key=` action goes through
    /// the same path as a real key press.
    fn run_script(&mut self, now: Instant) {
        while self.script.front().is_some_and(|(at, _)| now - self.t0 >= *at) {
            let (_, a) = self.script.pop_front().unwrap();
            eprintln!("[ui] t={:.3} script {a}", self.secs(now));
            let (verb, arg) = a.split_once('=').unwrap_or((a.as_str(), ""));
            match verb {
                "key" => match script_key(arg) {
                    Some(&key) => self.ctx.input_mut(|i| {
                        i.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE })
                    }),
                    None => eprintln!("[ui] script: unknown key {arg}"),
                },
                "menu" => match arg {
                    "subs" => self.open_menu(MenuKind::Subs),
                    "audio" => self.open_menu(MenuKind::Audio),
                    "panel" => self.toggle_panel("script"),
                    "speed" => self.open_menu(MenuKind::Speed),
                    _ => eprintln!("[ui] script: unknown menu {arg}"),
                },
                "seek" => match arg.parse::<f64>() {
                    Ok(t) if t.is_finite() => self.seek_to(t, "click"),
                    _ => eprintln!("[ui] script: bad seek time {arg}"),
                },
                "track" => match self.title_audio.iter().position(|l| l == arg) {
                    Some(i) => self.menu_pick(MenuKind::Audio, i, "script"),
                    None => eprintln!("[ui] script: no audio track {arg} in the menu"),
                },
                "shot" => {
                    shot(&self.ctx, arg, self.test_content, "ui", self.t0);
                }
                "move" | "tap" | "rtap" => match point_arg(arg) {
                    Some(pos) => {
                        if verb == "move" {
                            self.inject.push_back(vec![Event::PointerMoved(pos)]);
                        } else {
                            let button = if verb == "rtap" { egui::PointerButton::Secondary } else { egui::PointerButton::Primary };
                            self.inject.extend(tap_events(pos, button));
                        }
                        // The events go in at the next frame (`raw_input`): make one now.
                        self.ctx.request_repaint();
                    }
                    None => eprintln!("[ui] script: bad point {arg}"),
                },
                "drag" => match drag_arg(arg) {
                    Some((pos, d)) => {
                        self.inject.extend(drag_events(pos, d));
                        // The events go in at the next frame (`raw_input`): make one now.
                        self.ctx.request_repaint();
                    }
                    None => eprintln!("[ui] script: bad drag {arg}"),
                },
                // The window loses or gets the keyboard focus (right-click menu `reason=focus`).
                "window-focus" => match arg {
                    "on" | "off" => {
                        self.inject.push_back(vec![Event::WindowFocused(arg == "on")]);
                        self.ctx.request_repaint();
                    }
                    _ => eprintln!("[ui] script: bad window-focus {arg}"),
                },
                "maximize" => match arg {
                    "on" | "off" => self.ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(arg == "on")),
                    _ => eprintln!("[ui] script: bad maximize {arg}"),
                },
                "wheel" => match wheel_arg(arg) {
                    Some((pos, dy)) => {
                        self.inject.extend(wheel_events(pos, dy));
                        // The events go in at the next frame (`raw_input`): make one now.
                        self.ctx.request_repaint();
                    }
                    None => eprintln!("[ui] script: bad wheel {arg}"),
                },
                "sub" if arg == "off" => self.menu_pick(MenuKind::Subs, 0, "script"),
                "sub" => match self.order.iter().rposition(|&i| self.subs[i].lang == arg) {
                    Some(k) => self.menu_pick(MenuKind::Subs, k + 1, "script"),
                    None => eprintln!("[ui] script: no subtitle {arg} in the menu"),
                },
                _ => eprintln!("[ui] script: unknown action {a}"),
            }
        }
    }

    /// Shortcuts (REQ-PLAY-070, 071). Keys are consumed before the widgets run, so a focused
    /// slider or button does not act on them a second time. A key shows the control bar, as
    /// a mouse movement does (REQ-UX-022, keyboard only: REQ-UX-051).
    fn keys(&mut self) {
        let pass_start = Instant::now();
        let pressed = |k: Key| self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let keys = [Key::Space, Key::K, Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::M, Key::F, Key::Escape, Key::C, Key::Q, Key::Enter, Key::A, Key::S];
        let hit: Vec<Key> = keys.into_iter().filter(|k| pressed(*k)).collect();
        if !hit.is_empty() {
            self.last_move = pass_start;
        }
        let e123 = !hit.is_empty() && self.e123();
        for k in hit {
            // Panel open: arrows, space and enter only work the panel (`menu_key`).
            if self.menu_key(k) {
                continue;
            }
            match k {
                Key::Space => self.toggle_pause("space", pass_start),
                Key::K => self.toggle_pause("K", pass_start),
                Key::ArrowUp => self.step_volume(VOLUME_STEP, "up"),
                Key::ArrowDown => self.step_volume(-VOLUME_STEP, "down"),
                Key::ArrowLeft => self.step_seek(-SEEK_STEP, "left"),
                Key::ArrowRight => self.step_seek(SEEK_STEP, "right"),
                Key::M => self.toggle_mute("M"),
                Key::F => self.toggle_fullscreen("F"),
                Key::Escape if self.fullscreen => self.toggle_fullscreen("Esc"),
                Key::Escape if self.embedded => self.close("Esc"),
                Key::Escape if e123 => self.leave_error("Esc"),
                Key::Enter if e123 => self.press_retry("Enter"),
                Key::C => self.toggle_subs("C"),
                Key::A => self.toggle_panel("A"),
                // Playback speed menu (UX-SPEED, REQ-UX-025, 051).
                Key::S => self.open_menu(MenuKind::Speed),
                Key::Q if self.embedded => self.close("Q"),
                Key::Q => {
                    eprintln!("[ui] t={:.3} quit via=Q", self.secs(Instant::now()));
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
            }
        }
    }

    /// Track the real fullscreen state and log each change with its latency.
    fn watch_fullscreen(&mut self, now: Instant) {
        let (fs, inner, outer) = self.ctx.input(|i| (i.viewport().fullscreen.unwrap_or(false), i.viewport().inner_rect, i.viewport().outer_rect));
        let size = self.ctx.input(|i| i.viewport_rect().size());
        if fs == self.fullscreen {
            self.watch_geometry(now, inner, outer, size);
            return;
        }
        self.fullscreen = fs;
        self.fs_changed = Some(now);
        self.geom = None;
        let (via, ms) = match self.fs_req.take() {
            Some((at, target, via)) if target == fs => (via, format!("{:.1}ms", (now - at).as_secs_f64() * 1000.0)),
            _ => ("window-manager", "n/a".to_string()),
        };
        if fs && via == "window-manager" {
            self.fs_saved = None; // not entered by us: nothing saved for this exit
        }
        self.fs_check = !fs && self.fs_saved.is_some();
        eprintln!("[ui] t={:.3} epoch={:.3} fullscreen={fs} via={via} latency={ms} inner={} outer={}", self.secs(now), epoch(), rect_str(inner), rect_str(outer));
        self.last_move = now;
    }

    /// For GEOMETRY_LOG after a fullscreen change, log each change of the window rectangles
    /// (the `fullscreen=` line shows them before the window manager has moved the window).
    ///
    /// X11 (DEF-X11-FS-POS): on KWin/XWayland the client window is not nested in a frame
    /// window, so winit 0.30 sets the frame extents to 0 and its outer position is the client
    /// area position. winit saves that position when it enters fullscreen and sends it back as
    /// the window position (ConfigureWindow x/y) when it leaves. KWin places the frame there
    /// (NorthWest gravity), so the client area ends one title bar lower after each exit. When
    /// the window is placed, move it back: the frame extents are `now - entry` (winit asked for
    /// the client area position at the fullscreen request, `entry`), so ask for the position
    /// `saved - extents`, and KWin puts the client area at `saved`. `entry` differs from `saved`
    /// when fullscreen was entered again before the last restore (TD-X11-FS-RAPID).
    fn watch_geometry(&mut self, now: Instant, inner: Option<Rect>, outer: Option<Rect>, size: Vec2) {
        let Some(at) = self.fs_changed else { return };
        if now - at > GEOMETRY_LOG {
            self.fs_check = false;
            return;
        }
        let last = self.geom;
        if last.is_none_or(|(gi, go, gs, _)| (gi, go, gs) != (inner, outer, size)) {
            self.geom = Some((inner, outer, size, now));
            eprintln!("[ui] t={:.3} geometry fs={} size={}x{} inner={} outer={}", self.secs(now), self.fullscreen, size.x, size.y, rect_str(inner), rect_str(outer));
        } else if self.fs_check
            && last.is_some_and(|(.., since)| now - since >= SETTLE)
            // Entering fullscreen again (TD-X11-FS-RAPID): no restore now; the next exit restores.
            && !matches!(self.fs_req, Some((_, true, _)))
        {
            self.fs_check = false;
            // Only once the window has its size from before fullscreen again.
            if let (Some((saved, entry)), Some(inner)) = (self.fs_saved.take(), inner)
                && (inner.size() - saved.size()).length() <= 1.0
                && let Some(to) = restore_target(saved.min, entry, inner.min)
            {
                eprintln!("[ui] t={:.3} restore position via=x11 saved={},{} now={},{} request={},{}", self.secs(now), saved.min.x, saved.min.y, inner.min.x, inner.min.y, to.x, to.y);
                self.ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(to));
            }
        }
        if self.fs_check {
            self.ctx.request_repaint_after(SETTLE);
        }
    }

    // ---- drawing ----

    /// Subtitles above the control bar (REQ-UX-026): the subtitle shapes painted on `layer`
    /// since `start`, moved up as one block when the bar shows (`bar_top`), so the lowest row
    /// ends `SUB_BAR_GAP` above the bar. Bar hidden: not moved, so they are where they were
    /// before the bar showed. Gives the subtitle area after the move (None: nothing painted).
    fn lift_subs(&self, layer: LayerId, start: ShapeIdx, bar_top: Option<f32>) -> Option<Rect> {
        let ppp = self.ctx.pixels_per_point();
        self.ctx.graphics_mut(|g| {
            let list = g.entry(layer);
            let end = list.next_idx();
            let area = list.all_entries().skip(start.0).map(|c| c.shape.visual_bounding_rect()).filter(|r| r.is_positive()).fold(Rect::NOTHING, |a, r| a.union(r));
            if !area.is_positive() {
                return None;
            }
            let dy = bar_top.map_or(0.0, |top| sub_lift(area.bottom(), top, ppp));
            if dy > 0.0 {
                list.transform_range(start, end, TSTransform::from_translation(Vec2::new(0.0, -dy)));
            }
            Some(area.translate(Vec2::new(0.0, -dy)))
        })
    }

    /// Short message at the top of the video area.
    fn draw_notice(&self, ui: &egui::Ui, area: Rect, msg: &str) {
        let galley = ui.painter().layout_no_wrap(msg.to_string(), FontId::proportional(FONT_NOTICE), Color32::WHITE);
        let rect = Rect::from_center_size(Pos2::new(area.center().x, area.top() + 40.0), galley.size() + Vec2::new(28.0, 16.0));
        ui.painter().rect_filled(rect, RADIUS_NOTICE, NOTICE_BG);
        ui.painter().galley(rect.min + Vec2::new(14.0, 8.0), galley, Color32::WHITE);
    }

    /// The E123 message with the retry and close (embedded: back) buttons. While the countdown
    /// runs, the retry button shows the seconds left and a press arms it.
    fn draw_e123(&mut self, ui: &mut egui::Ui, msg: &str, now: Instant) {
        let Some(g) = self.retry else { return };
        let area = ui.max_rect();
        let galley = ui.painter().layout(msg.to_string(), FontId::proportional(FONT_E123), Color32::WHITE, area.width() * 0.8);
        let btn = E123_BUTTON;
        let (gap, pad) = (E123_GAP, E123_PAD);
        let inner = Vec2::new(galley.size().x.max(btn.x * 2.0 + gap), galley.size().y + gap + btn.y);
        let rect = Rect::from_center_size(area.center(), inner + pad * 2.0);
        ui.painter().rect_filled(rect, RADIUS_E123, E123_BG);
        ui.painter().galley(Pos2::new(rect.center().x - galley.size().x / 2.0, rect.top() + pad.y), galley, Color32::WHITE);
        let y = rect.bottom() - pad.y - btn.y;
        let left = g.left(now);
        let label = match left {
            Some(d) if g.armed() => format!("{} 秒後重試", d.as_secs_f64().ceil()),
            Some(d) => format!("重試（{} 秒）", d.as_secs_f64().ceil()),
            None => "重試（Enter）".to_string(),
        };
        let back = if self.embedded { "返回（Esc）" } else { "關閉（Esc）" };
        let button = |t: &str| egui::Button::new(egui::RichText::new(t).size(FONT_E123_BUTTON));
        if ui.put(Rect::from_min_size(Pos2::new(rect.center().x - gap / 2.0 - btn.x, y), btn), button(&label)).clicked() {
            self.press_retry("click");
        }
        if ui.put(Rect::from_min_size(Pos2::new(rect.center().x + gap / 2.0, y), btn), button(back)).clicked() {
            self.leave_error("click");
        }
        if let Some(d) = left {
            // Repaint when the shown second changes (and when the countdown ends).
            let frac = (d.as_nanos() % 1_000_000_000) as u64;
            self.ctx.request_repaint_after(if frac == 0 { Duration::from_secs(1) } else { Duration::from_nanos(frac) });
        }
    }

    fn draw_error(&self, ui: &egui::Ui, msg: &str) {
        draw_message(ui, msg);
    }

    /// `Config::exit_on_error`: close the window `ERROR_EXIT_AFTER` after the error is shown
    /// (REQ-PLAY-087). The caller then finishes the engine (license end, REQ-PLAY-090).
    fn exit_after_error(&mut self, now: Instant) {
        let first = self.error_exit.since.is_none();
        match self.error_exit.poll(now) {
            ErrorExitStep::Stay => {}
            ErrorExitStep::Wait(d) => {
                if first {
                    eprintln!("[ui] t={:.3} playback error shown; closing in {} s (exit_on_error)", self.secs(now), ERROR_EXIT_AFTER.as_secs());
                }
                self.ctx.request_repaint_after(d);
            }
            ErrorExitStep::Close => {
                if self.error_exit.first_close() {
                    eprintln!("[ui] t={:.3} closing after the playback error (exit_on_error)", self.secs(now));
                }
                if self.embedded {
                    self.close("error");
                } else {
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }
}

// ---- end of the title in the browse window (DEF-PLAY-END-MOVIE) ----

/// What the player does at the end of the streams (`View::ended`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EndStep {
    /// Nothing here: not at the end, the standalone player (the last frame stays, play =
    /// replay, REQ-PLAY-014), or an episode with a next one (`player_next` plays it, or the
    /// last frame stays after "觀看片尾").
    Stay,
    /// A movie in the browse window: the post-play screen (REQ-UX-034, lead decision 110).
    PostPlay,
    /// The last episode of a show in the browse window: back to the details page
    /// (REQ-BRW-022 [待觀察]).
    Close,
}

/// `has_next`: `None` for a movie, else whether the show has an episode after this one.
pub(crate) fn end_step(embedded: bool, ended: bool, has_next: Option<bool>) -> EndStep {
    match (embedded && ended, has_next) {
        (false, _) | (true, Some(true)) => EndStep::Stay,
        (true, None) => EndStep::PostPlay,
        (true, Some(false)) => EndStep::Close,
    }
}

/// A key on the post-play screen: close the player with this `via`. `Esc` and `Enter` (the
/// only button) go back to the page before the play; `Q` ends the program (`QUIT`).
pub(crate) fn post_play_key(k: Key) -> Option<&'static str> {
    match k {
        Key::Escape => Some("Esc"),
        Key::Enter => Some("post-play-Enter"),
        Key::Q => Some(QUIT),
        _ => None,
    }
}

/// `PlayerState::Closed` via: `Q` on the post-play screen. The caller finishes the engine
/// (license released), then ends the program.
pub const QUIT: &str = "quit";

/// The button of the post-play screen: text, size, and margin from the top left corner.
const POST_PLAY_TEXT: &str = "返回瀏覽（Esc）";
/// Repaint interval of the post-play screen with no input (progress reports and the script
/// have their own times).
const POST_PLAY_WAIT: Duration = Duration::from_secs(1);

impl Player {
    /// At the end of the streams: the post-play screen for a movie, back to the details page
    /// after the last episode (`end_step`). The post-play screen stays with no time limit; the
    /// engine (and its license) stays as while paused, until the player closes.
    fn watch_end(&mut self, now: Instant) {
        if self.post_play.is_some() || self.closed.is_some() {
            return;
        }
        let has_next = self.next.as_ref().map(|n| n.has_next());
        let pos = self.view.position().unwrap_or(0.0);
        match end_step(self.embedded, self.view.ended(), has_next) {
            EndStep::Stay => {}
            EndStep::PostPlay => {
                self.post_play = Some(now);
                self.menu = None;
                self.drag = None;
                eprintln!("[ui] t={:.3} epoch={:.3} post-play screen shown pos={pos:.3} (back button only; license kept until back)", self.secs(now), epoch());
            }
            EndStep::Close => {
                eprintln!("[ui] t={:.3} last episode ended pos={pos:.3}; back to the details page", self.secs(now));
                self.close("ended");
            }
        }
    }

    /// One pass of the post-play screen: no video, no control bar, only the back button at
    /// the top left. Keys: `post_play_key`; other keys do nothing.
    fn post_play_pass(&mut self, ui: &mut egui::Ui, over: bool, now: Instant) {
        if over {
            // Ctrl-C: the engine stopped (`end_play` names it).
            self.close("ended");
            return;
        }
        let keys = [Key::Escape, Key::Enter, Key::Q];
        let hit = keys.into_iter().find(|k| self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, *k)));
        if let Some(via) = hit.and_then(post_play_key) {
            self.leave_post_play(via, now);
            return;
        }
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, Color32::BLACK);
        let galley = ui.painter().layout_no_wrap(POST_PLAY_TEXT.to_string(), FontId::proportional(FONT_POST_PLAY), Color32::WHITE);
        let w = POST_PLAY_PAD + POST_PLAY_ARROW + galley.size().x + POST_PLAY_PAD;
        let r = Rect::from_min_size(area.min + Vec2::splat(POST_PLAY_MARGIN), Vec2::new(w, POST_PLAY_HEIGHT));
        let resp = ui.interact(r, Id::unique("post-play-back"), Sense::click());
        let p = ui.painter();
        p.rect_filled(r, RADIUS_POST_PLAY, if resp.hovered() { POST_PLAY_HOVER } else { POST_PLAY_BG });
        let c = Pos2::new(r.left() + POST_PLAY_PAD + POST_PLAY_ARROW / 2.0 - 2.0, r.center().y);
        let s = Stroke::new(2.0, Color32::WHITE);
        p.line_segment([Pos2::new(c.x - 7.0, c.y), Pos2::new(c.x + 7.0, c.y)], s);
        p.line_segment([Pos2::new(c.x - 7.0, c.y), Pos2::new(c.x - 1.0, c.y - 6.0)], s);
        p.line_segment([Pos2::new(c.x - 7.0, c.y), Pos2::new(c.x - 1.0, c.y + 6.0)], s);
        p.galley(Pos2::new(r.left() + POST_PLAY_PAD + POST_PLAY_ARROW, r.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
        if resp.hovered() {
            self.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            self.leave_post_play("post-play-click", now);
            return;
        }
        let mut wait = POST_PLAY_WAIT;
        if let Some(d) = self.report.as_ref().and_then(PlayReport::wake_in) {
            wait = wait.min(d);
        }
        self.ctx.request_repaint_after(wait);
    }

    fn leave_post_play(&mut self, via: &'static str, now: Instant) {
        let shown = self.post_play.map_or(0.0, |at| (now - at).as_secs_f64());
        eprintln!("[ui] t={:.3} post-play screen left via={via} shown_s={shown:.1}", self.secs(now));
        self.close(via);
    }
}

/// A message box in the middle of `ui` (error messages on the video).
pub fn draw_message(ui: &egui::Ui, msg: &str) {
    let area = ui.max_rect();
    let galley = ui.painter().layout(msg.to_string(), FontId::proportional(FONT_MESSAGE), Color32::WHITE, area.width() * 0.8);
    let rect = Rect::from_center_size(area.center(), galley.size() + Vec2::new(32.0, 24.0));
    ui.painter().rect_filled(rect, RADIUS_MESSAGE, MESSAGE_BG);
    ui.painter().galley(rect.min + Vec2::new(16.0, 12.0), galley, Color32::WHITE);
}

/// Background of the playback screen.
pub const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// The player in a window of its own (`run`).
struct Standalone(Player);

impl eframe::App for Standalone {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        CLEAR
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        crate::theme::log_window_inner(ui.ctx());
        self.0.update(ui, frame);
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.0.raw_input(raw);
    }
}

impl Player {
    /// One pass: input, video, subtitles, control bar, repaint plan.
    pub fn update(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) -> PlayerState {
        if self.closed.is_none() && !self.retrying {
            self.pass(ui, frame);
        }
        match self.closed {
            Some(via) => PlayerState::Closed(via),
            None if self.retrying => PlayerState::Retry,
            None => PlayerState::Running,
        }
    }

    /// `move=` and `tap=` input of the script (`run_script`): one group per frame, ahead of the
    /// frame's own input; then the right-click menu (presses outside it, the window focus, the
    /// wheel; no menu open: the input is not changed). For the window's `raw_input_hook` (the
    /// browse window's too, while it plays).
    pub fn raw_input(&mut self, raw: &mut egui::RawInput) {
        if let Some(group) = self.inject.pop_front() {
            raw.events.extend(group);
            self.ctx.request_repaint();
        }
        self.ctxmenu.raw_input(&mut raw.events);
    }

    /// The right-click menu can be open: the video shows, with no panel, speed menu, episode
    /// panel, countdown, prompt, error screen or post-play screen (`docs/design/UX-CONTEXT-MENU-PLAYER.md`).
    fn ctx_ok(&self) -> bool {
        // The error screen (not the network error: playback goes on there with the play key).
        let net = self.view.net_error();
        let error = self.view.error().is_some_and(|m| net.as_ref() != Some(&m));
        self.closed.is_none() && !self.retrying && self.post_play.is_none() && !error && self.menu.is_none() && !self.next.as_ref().is_some_and(|n| n.overlay_open())
    }

    /// The menu items, their text from the state now (REQ-UX-076).
    fn context_items(&self) -> Vec<crate::context_menu::Item> {
        use crate::context_menu::Item;
        let play = self.view.is_paused() || self.view.ended();
        vec![
            Item::new("pause", if play { "播放" } else { "暫停" }),
            Item::new("tracks", "音軌與字幕"),
            Item::new("fullscreen", if self.fullscreen { "離開全螢幕" } else { "全螢幕" }),
            Item::new("back", "返回"),
        ]
    }

    /// After the video, the control bar and the overlays: open the menu on a right click on the
    /// video (not on `controls`), or at the video's top left on the menu key; draw it.
    fn context_frame(&mut self, video: &egui::Response, area: Rect, controls: &[Rect], now: Instant) {
        if self.ctx_ok() {
            let at = video.secondary_clicked().then(|| self.ctx.input(|i| i.pointer.press_origin().or(i.pointer.interact_pos()))).flatten();
            if let Some(p) = at.filter(|p| !controls.iter().any(|r| r.contains(*p))) {
                let items = self.context_items();
                self.ctxmenu.open(&self.ctx, "player", items, p, area, false, ());
            }
            if self.ctxmenu.take_key_open() {
                let items = self.context_items();
                self.ctxmenu.open(&self.ctx, "player", items, area.min, area, true, ());
            }
        }
        if let Some(((), code)) = self.ctxmenu.draw(&self.ctx) {
            self.context_pick(code, now);
        }
        self.ctxmenu.end_frame(&self.ctx);
    }

    /// Run a picked menu item: the same function as its key or button (REQ-UX-076).
    fn context_pick(&mut self, code: &str, now: Instant) {
        match code {
            "pause" => self.toggle_pause("context", now),
            "tracks" => self.toggle_panel("context"),
            "fullscreen" => self.toggle_fullscreen("context"),
            // The back button; the window of its own has none: `Q` there.
            "back" if self.embedded => self.close("context"),
            "back" => {
                eprintln!("[ui] t={:.3} quit via=context", self.secs(Instant::now()));
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
    }

    /// Embedded player: back to the browse page. Leaves fullscreen first.
    pub(crate) fn close(&mut self, via: &'static str) {
        if self.fullscreen {
            self.toggle_fullscreen(via);
            self.closed_fs = true;
        }
        eprintln!("[ui] t={:.3} back via={via}", self.secs(Instant::now()));
        self.closed = Some(via);
    }

    /// Progress reports (B4-WIRE): ticked on each pass; the caller finishes them.
    pub fn set_report(&mut self, r: PlayReport) {
        self.report = Some(r);
    }

    /// X11, embedded player closed in fullscreen: the restore step of `watch_geometry` for the
    /// caller to run after the player is gone (B3-PLAY review N1). None on Wayland, or when
    /// the player was not in fullscreen.
    pub fn take_fs_restore(&mut self) -> Option<FsRestore> {
        if !(self.x11 && self.closed_fs) {
            return None;
        }
        let (saved, entry) = self.fs_saved.take()?;
        Some(FsRestore { saved, entry, since: Instant::now(), last: None, sized: false })
    }

    fn pass(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let now = Instant::now();
        let t = self.view.tick();
        let paused_at_tick = self.view.is_paused();
        if let Some(r) = &self.report {
            let v = &self.view;
            // No position before the first frame: a start seek gives a position before any
            // play, and an attempt without a license (E123) never shows a frame.
            let position_s = self.video.video_rect(Rect::ZERO).and(v.position());
            r.tick(Snapshot { position_s, paused: v.is_paused(), ended: v.ended(), audio_track: v.audio_track(), seeks: self.seeks });
        }
        if let (Some(f), Some(rs)) = (&t.frame, frame.wgpu_render_state()) {
            if self.video.video_rect(Rect::ZERO).is_none() {
                eprintln!("[ui] t={:.3} epoch={:.3} first frame (control bar shown since the first pass)", self.secs(now), epoch());
            }
            self.video.upload(rs, f.width, f.height, &f.data);
            if let Some(at) = self.seek_frame.take() {
                let pos = self.view.position().unwrap_or(0.0);
                eprintln!("[ui] t={:.3} seek frame shown pts={:.3} bar={} pos={pos:.3} latency={:.0}ms", self.secs(now), f.ts as f64 / 1e6, fmt_time(pos), (now - at).as_secs_f64() * 1000.0);
            }
        }
        if !self.clock_seen && self.view.position().is_some() {
            self.clock_seen = true;
            eprintln!("[ui] t={:.3} epoch={:.3} clock started (audio playing)", self.secs(now), epoch());
        }
        self.poll_list();
        self.poll_subs();
        self.log_events(now);
        self.watch_state(now);
        self.watch_fullscreen(now);
        if self.ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::PointerMoved(_) | Event::PointerButton { .. }))) {
            self.last_move = now;
        }
        self.run_script(now);
        // The right-click menu takes the keys first (REQ-UX-073), before the panels, the
        // skip button and the shortcuts.
        let can = self.ctx_ok();
        if !can {
            self.ctxmenu.close(crate::context_menu::Reason::Focus);
        }
        if let Some(((), code)) = self.ctxmenu.keys(&self.ctx, can) {
            self.context_pick(code, now);
        }
        self.next_pass(now);
        self.watch_end(now);
        if self.closed.is_some() {
            return;
        }
        if self.post_play.is_some() {
            self.post_play_pass(ui, t.wait.is_none(), now);
            return;
        }
        self.skip_pass(now);
        self.keys();
        if self.retry.is_some_and(|g| g.due(now)) && self.e123() {
            self.start_retry("countdown", now);
        }
        if self.closed.is_some() || self.retrying {
            return;
        }

        let area = ui.max_rect();
        self.video.paint(ui);
        let net = self.view.net_error();
        if let Some(msg) = self.view.error().filter(|m| net.as_ref() != Some(m)) {
            if self.e123() {
                // E123 with the retry button (G7-RETRY).
                self.draw_e123(ui, &msg, now);
            } else {
                // Stopped on an error: keep the window open with the message (REQ-PLAY-083).
                self.draw_error(ui, &msg);
            }
            if let Some((at, _)) = self.script.front() {
                self.ctx.request_repaint_after((self.t0 + *at).saturating_duration_since(now));
            }
            self.exit_after_error(now);
            return;
        }
        let (show_bar, idle) = self.watch_bar(now);
        let bar = bar_rect(area);
        let mut sub_area = None;
        let vrect = self.video.video_rect(area);
        if let (Some(vr), Some(pos)) = (vrect, self.view.position()) {
            let mut cues: Vec<&subs::Cue> = Vec::new();
            let regular = self.shown.as_ref().map(|(_, t)| t.clone());
            let forced = if self.sel.is_none() { self.forced.and_then(|f| self.cache.peek(f).cloned()) } else { None };
            let tw = crate::subs_twterms::enabled();
            if let Some(t) = &regular {
                cues.extend(t.at_alt(pos, tw));
                if let (Some(at), Some(c)) = (self.seek_cue, cues.first()) {
                    self.seek_cue = None;
                    eprintln!("[ui] t={:.3} subtitles after seek: cue {:.3}-{:.3} shown pos={pos:.3} latency={:.0}ms", self.secs(now), c.start, c.end, (now - at).as_secs_f64() * 1000.0);
                }
            }
            if let Some(t) = &forced {
                cues.extend(t.at_alt(pos, tw));
            }
            let layer = ui.layer_id();
            let start = self.ctx.graphics(|g| g.get(layer).map_or(ShapeIdx(0), |l| l.next_idx()));
            subs_render::paint_with(ui.painter(), vr, &cues, self.sub_bg_opacity);
            sub_area = self.lift_subs(layer, start, show_bar.then_some(bar.top()));
        }
        if self.notice.as_ref().is_some_and(|(_, at)| now - *at >= NOTICE_FOR) {
            self.notice = None;
            eprintln!("[ui] t={:.3} notice hidden", self.secs(now));
        }
        if let Some((msg, _)) = &self.notice {
            self.draw_notice(ui, area, msg);
        }
        if net.is_some() {
            // Paused by the engine; the play key resumes and reconnects (REQ-PLAY-082).
            self.draw_error(ui, NET_MSG);
        }

        // Back button, top left (REQ-BRW-024): only in the browse window, shown with the bar.
        let back = self.embedded.then(|| back_rect(area));

        // Video area: single click = pause (after the double-click wait), double click =
        // fullscreen, press and move = drag the window (`VideoPointer`).
        let video_resp = ui.interact(area, Id::unique("video"), Sense::click());
        let controls: Vec<Rect> = if show_bar { std::iter::once(bar).chain(back).collect() } else { Vec::new() };
        let f = pointer_frame(&self.ctx, &video_resp, now, &controls, self.menu_rect, self.menu.is_some(), self.fullscreen);
        for a in self.clicks.step(&f) {
            match a {
                VideoAction::CloseMenu => self.close_menu("click-outside"),
                VideoAction::Fullscreen => self.toggle_fullscreen("double-click"),
                VideoAction::Pause(c) => self.toggle_pause("click", c),
                VideoAction::StartDrag => {
                    eprintln!("[ui] t={:.3} window drag start", self.secs(now));
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                VideoAction::DragSkipped => eprintln!("[ui] t={:.3} window drag skipped (maximized)", self.secs(now)),
            }
        }

        let rects = if show_bar {
            Some(self.draw_bar(ui, bar, back))
        } else {
            self.drag = None;
            None
        };
        self.log_layout(bar, rects.as_deref(), sub_area);
        self.draw_next(area);
        self.draw_skip(area);
        self.context_frame(&video_resp, area, &controls, now);

        // Repaint plan.
        let Some(mut wait) = t.wait else {
            eprintln!("[ui] t={:.3} playback over; closing", self.secs(now));
            if self.embedded {
                self.close("ended");
            } else {
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        };
        // Take `kick` first, so it is cleared on every frame: with `a || take(..)` the take
        // is skipped on the frame where the pause state changed, and the next frame would
        // tick again for no reason.
        let kicked = std::mem::take(&mut self.kick);
        if self.view.is_paused() != paused_at_tick || kicked {
            // Paused, resumed, seeked or switched after the tick: its wait no longer holds
            // (resume after a pause would otherwise wait for the paused-state timeout).
            wait = Duration::ZERO;
        }
        if let Some(c) = self.clicks.pending_click {
            wait = wait.min((c + DOUBLE_CLICK).saturating_duration_since(now));
        }
        if let Some((_, at)) = &self.notice {
            wait = wait.min((*at + NOTICE_FOR).saturating_duration_since(now));
        }
        if let Some((at, _)) = self.script.front() {
            wait = wait.min((self.t0 + *at).saturating_duration_since(now));
        }
        if let Some(d) = self.bar_hide_in(show_bar, idle) {
            wait = wait.min(d);
        }
        if let Some(d) = self.report.as_ref().and_then(PlayReport::wake_in) {
            wait = wait.min(d);
        }
        if let Some(d) = self.next_wake() {
            wait = wait.min(d);
        }
        if let Some(d) = self.save_volume(now, false) {
            wait = wait.min(d);
        }
        self.ctx.request_repaint_after(wait);
    }
}

/// Leaving the play (window closed, back to browse, retry): save a volume change not saved yet.
impl Drop for Player {
    fn drop(&mut self) {
        self.save_volume(Instant::now(), true);
    }
}

// ---- clicks and window drag on the video (REQ-PLAY-011, 040, 044) ----

/// Distance from the press position (points = logical pixels) after which a press on the video
/// drags the window (REQ-PLAY-044). Same as egui's click limit (`max_click_dist`), so a press
/// is either a click or a drag, never both.
const DRAG_START: f32 = 6.0;

/// What the pointer did on the video area in one pass (`pointer_frame`), for `VideoPointer::step`.
#[derive(Clone, Copy, Debug)]
struct PointerFrame {
    now: Instant,
    /// The primary button went down on the video area (it is the top widget under the mouse):
    /// the press position.
    pressed: Option<Pos2>,
    /// The press is on the control bar or the back button.
    on_controls: bool,
    /// The press is in the open menu.
    in_menu: bool,
    menu_open: bool,
    fullscreen: bool,
    /// The window is maximized (unknown counts as not maximized). No window drag then: the
    /// window manager would un-maximize it (REQ-PLAY-044, DEF-BACK-SHRINK).
    maximized: bool,
    /// egui saw a click on the video area (released near the press, not held too long).
    clicked: bool,
    /// The primary button went up.
    released: bool,
    /// Mouse position while the primary button is held.
    held_at: Option<Pos2>,
    /// The mouse left the window or the window focus changed. After a window drag the window
    /// manager has the pointer, so the release may never come (lead decision 97, item 5).
    reset: bool,
    /// Any pointer event (move or button) this pass.
    pointer_event: bool,
    /// Window frame rectangle (None on Wayland).
    outer: Option<Rect>,
}

/// A press on the video, from press to release.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Gesture {
    #[default]
    Idle,
    /// Pressed, not moved past `DRAG_START` yet. `second`: second press of a double click.
    /// `can_drag`: windowed, no menu open, not on the controls (REQ-PLAY-044).
    /// `skip`: same, but maximized; past `DRAG_START` only logs once (DEF-BACK-SHRINK).
    Pressed { origin: Pos2, second: bool, can_drag: bool, skip: bool },
    /// `StartDrag` sent; the window manager moves the window. `outer`: window frame then.
    Dragging { outer: Option<Rect> },
}

/// What `VideoPointer::step` asks the player to do.
#[derive(Clone, Copy, Debug, PartialEq)]
enum VideoAction {
    /// Single click: toggle pause. The time is the click release.
    Pause(Instant),
    /// Double click: toggle fullscreen.
    Fullscreen,
    /// Press outside the open menu: close it (this click does nothing else).
    CloseMenu,
    /// Move the window with the mouse (`ViewportCommand::StartDrag`).
    StartDrag,
    /// A drag past `DRAG_START` on a maximized window: nothing moves, only a log line.
    DragSkipped,
}

/// Clicks and window drag on the video area. Single click = pause after the double-click wait;
/// double click = fullscreen, decided at the second release; a press that moves past
/// `DRAG_START` drags the window and is no click (REQ-PLAY-011, 040, 044, lead decision 97).
#[derive(Debug, Default)]
struct VideoPointer {
    gesture: Gesture,
    /// Release time of a single click, waiting for a possible second click.
    pending_click: Option<Instant>,
    /// The next click release on the video closed a menu: no pause.
    swallow_click: bool,
}

impl VideoPointer {
    fn step(&mut self, f: &PointerFrame) -> Vec<VideoAction> {
        let mut out = Vec::new();
        if f.reset {
            self.gesture = Gesture::Idle;
        }
        if let Gesture::Dragging { outer } = self.gesture
            && f.pointer_event
            && f.outer != outer
        {
            // First pointer event after the window moved: the drag is over.
            self.gesture = Gesture::Idle;
        }
        if let Some(origin) = f.pressed {
            // A new press also ends a drag whose release never came.
            self.gesture = Gesture::Idle;
            if f.menu_open && !f.on_controls && !f.in_menu {
                out.push(VideoAction::CloseMenu);
                self.swallow_click = true;
            } else if !f.on_controls {
                let second = self.pending_click.is_some_and(|c| f.now - c < DOUBLE_CLICK);
                if second {
                    // Decided at the release: a drag is no second click.
                    self.pending_click = None;
                }
                let drag = !f.fullscreen && !f.menu_open && !f.in_menu;
                self.gesture = Gesture::Pressed { origin, second, can_drag: drag && !f.maximized, skip: drag && f.maximized };
            }
        }
        if let (Gesture::Pressed { origin, can_drag: true, .. }, Some(pos)) = (self.gesture, f.held_at)
            && pos.distance(origin) > DRAG_START
        {
            self.gesture = Gesture::Dragging { outer: f.outer };
            self.pending_click = None;
            out.push(VideoAction::StartDrag);
        }
        if let (Gesture::Pressed { origin, second, skip: true, .. }, Some(pos)) = (self.gesture, f.held_at)
            && pos.distance(origin) > DRAG_START
        {
            // Like a drag: no click, no half of a double click; but the window stays.
            self.gesture = Gesture::Pressed { origin, second, can_drag: false, skip: false };
            self.pending_click = None;
            out.push(VideoAction::DragSkipped);
        }
        if f.clicked {
            if self.swallow_click {
                self.swallow_click = false;
            } else if let Gesture::Pressed { second: true, .. } = self.gesture {
                out.push(VideoAction::Fullscreen);
            } else {
                self.pending_click = Some(f.now);
            }
        }
        if f.released {
            self.gesture = Gesture::Idle;
            self.swallow_click = false;
        }
        if let Some(c) = self.pending_click
            && f.now - c >= DOUBLE_CLICK
        {
            self.pending_click = None;
            out.push(VideoAction::Pause(c));
        }
        out
    }
}

/// The pointer input of this pass for `VideoPointer::step`. `resp`: the video area;
/// `controls`: control bar and back button rectangles while they are shown.
fn pointer_frame(ctx: &egui::Context, resp: &egui::Response, now: Instant, controls: &[Rect], menu_rect: Option<Rect>, menu_open: bool, fullscreen: bool) -> PointerFrame {
    // The response reads the context: not inside `ctx.input` (its lock is not reentrant).
    let (hovered, clicked) = (resp.hovered(), resp.clicked());
    ctx.input(|i| {
        let p = &i.pointer;
        let pressed = (p.primary_pressed() && hovered).then(|| p.press_origin().or(p.interact_pos())).flatten();
        let at = |r: &Rect| pressed.is_some_and(|q| r.contains(q));
        PointerFrame {
            now,
            pressed,
            on_controls: controls.iter().any(at),
            in_menu: menu_rect.as_ref().is_some_and(at),
            menu_open,
            fullscreen,
            maximized: i.viewport().maximized.unwrap_or(false),
            clicked,
            released: p.primary_released(),
            held_at: p.primary_down().then(|| p.latest_pos()).flatten(),
            reset: i.events.iter().any(|e| matches!(e, Event::PointerGone | Event::WindowFocused(_))),
            pointer_event: i.events.iter().any(|e| matches!(e, Event::PointerMoved(_) | Event::PointerButton { .. })),
            outer: i.viewport().outer_rect,
        }
    })
}

// ---- standalone player with retry (nfview play, G7-RETRY) ----

/// A started playback attempt: the engine, its view and the screen settings.
pub struct Session {
    pub engine: Engine,
    pub view: View,
    pub cfg: Config,
    /// Progress reports of this attempt (B4-WIRE): the player ticks them; `Retry::finish`
    /// finishes them.
    pub report: Option<PlayReport>,
}

/// Opens the title and starts a new engine (retry after E123). Err: the message for the user.
pub type Restart = Arc<dyn Fn(&AtomicBool) -> std::result::Result<Session, String> + Send + Sync>;
/// Finishes an engine and reports it; the `&str` says why.
pub type Finish = Arc<dyn Fn(Engine, &str) + Send + Sync>;

/// What `run_retry` needs from the command.
pub struct Retry {
    /// Title id (for the log).
    pub id: u64,
    /// Open the title and start a new engine, on a start worker thread. Checks the cancel flag
    /// between its steps. Err: the message for the user.
    pub restart: Restart,
    /// Stop an engine (`Engine::finish`: threads joined, a held license released once) and
    /// report it. `via`: why (`retry`, `cancel`, `exit`). Runs on the UI or a worker thread.
    pub finish: Finish,
    /// Ctrl-C: the stopper of the engine that plays, None while none plays.
    pub set_stopper: Box<dyn Fn(Option<Stopper>)>,
    /// Ctrl-C was pressed.
    pub interrupted: fn() -> bool,
    /// A retry start failed: its message for the user (the exit status of the command).
    pub failed: Box<dyn Fn(&str)>,
}

/// While a retry starts, check Ctrl-C this often (the handler cannot wake the window).
const START_POLL: Duration = Duration::from_millis(100);

enum Stage {
    Playing(Box<Player>, Engine),
    /// "準備播放…" after a retry; the script goes on to the next player.
    Starting(Starter<Session>, ScriptState),
    /// The retry start failed: its message, until the window closes (the script goes on).
    Failed(String, ScriptState),
    Done,
}

/// The player in a window of its own, with the retry after E123: drop the player, finish the
/// engine and only then start a new one (`browse::retry_work`), as in the browse window.
struct Retrying {
    stage: Stage,
    r: Retry,
    attempt: u32,
    /// Start worker threads of cancelled retries; joined before the next start and at the end.
    pending: Vec<std::thread::JoinHandle<()>>,
    x11: bool,
    ctx: egui::Context,
}

/// Open the playback window of `first` (its start began at `since`) and run until it closes.
/// The E123 screen has the retry button. Every engine is finished (`Retry::finish`) before this
/// returns, also the one that plays at the end.
pub fn run_retry(first: Session, since: Instant, r: Retry) -> Result<()> {
    let mut wgpu_options = egui_wgpu::WgpuConfiguration::default();
    if let egui_wgpu::WgpuSetup::CreateNew(c) = &mut wgpu_options.wgpu_setup {
        c.power_preference = wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
        // Vulkan only, GL when Vulkan has no adapter: GL costs about 16 MiB PSS (TD-PSS-VULKAN).
        c.instance_descriptor.backends = crate::gpu_select::backends();
    }
    let opts = eframe::NativeOptions {
        viewport: crate::app_window::viewport(first.cfg.title.clone()),
        wgpu_options,
        ..Default::default()
    };
    let mut init = Some((first, r));
    let res = eframe::run_native(
        "omniplay",
        opts,
        Box::new(|cc| {
            let (first, r) = init.take().expect("app created once");
            let Some(rs) = cc.wgpu_render_state.as_ref() else {
                drop(first.view);
                (r.finish)(first.engine, "error");
                return Err(anyhow!("wgpu backend not available").into());
            };
            let ai = rs.adapter.get_info();
            eprintln!("[ui] GPU: {} ({:?}, {:?})", ai.name, ai.device_type, ai.backend);
            subs_render::install_fonts(&cc.egui_ctx);
            let mut p = Player::new(first.view, first.cfg, rs, cc.egui_ctx.clone(), is_x11(cc), false);
            p.enable_retry(since);
            p.report = first.report;
            Ok(Box::new(Retrying { stage: Stage::Playing(Box::new(p), first.engine), r, attempt: 1, pending: Vec::new(), x11: is_x11(cc), ctx: cc.egui_ctx.clone() }))
        }),
    );
    // The app was never made (the window did not open): the first engine is still here.
    if let Some((first, r)) = init.take() {
        drop(first.view);
        (r.finish)(first.engine, "error");
    }
    res.map_err(|e| anyhow!("eframe: {e}"))
}

impl Retrying {
    fn join_pending(&mut self) {
        for h in self.pending.drain(..) {
            let _ = h.join();
        }
    }

    fn retry(&mut self, now: Instant) {
        let Stage::Playing(mut p, engine) = std::mem::replace(&mut self.stage, Stage::Done) else { return };
        let script = p.take_script();
        drop(p);
        (self.r.set_stopper)(None);
        self.join_pending();
        self.attempt += 1;
        eprintln!("[play] retry after E123 (attempt {})", self.attempt);
        let (finish, restart) = (self.r.finish.clone(), self.r.restart.clone());
        let work = crate::browse::retry_work(engine, move |e| finish(e, "retry"), move |c| restart(c));
        let finish = self.r.finish.clone();
        let orphan = move |s: Session| {
            drop(s.view);
            finish(s.engine, "cancel");
        };
        let wake = self.ctx.clone();
        let key = crate::service::TitleKey::netflix(self.r.id);
        let req = crate::browse::PlayReq { id: key.clone(), title: key };
        match Starter::spawn(req, now, work, orphan, Arc::new(move || wake.request_repaint())) {
            Ok(s) => self.stage = Stage::Starting(s, script),
            Err(m) => self.fail(m, script),
        }
    }

    fn fail(&mut self, m: String, script: ScriptState) {
        eprintln!("[play] retry start failed: {m}");
        (self.r.failed)(&m);
        self.stage = Stage::Failed(m, script);
    }

    /// Esc, Ctrl-C or the window closing while a retry starts: cancel it. A started engine is
    /// finished by the worker (`orphan`) or here.
    fn cancel_start(&mut self, via: &str) {
        if !matches!(self.stage, Stage::Starting(..)) {
            return;
        }
        let Stage::Starting(s, _) = std::mem::replace(&mut self.stage, Stage::Done) else { unreachable!() };
        eprintln!("[play] retry cancel via={via}");
        let (arrived, thread) = s.cancel();
        if let Some(st) = arrived {
            drop(st.view);
            (self.r.finish)(st.engine, "cancel");
        }
        self.pending.extend(thread);
    }

    fn poll_start(&mut self, frame: &eframe::Frame) {
        let Stage::Starting(s, _) = &mut self.stage else { return };
        let Some(r) = s.poll() else { return };
        let (since, ms) = (s.since, s.since.elapsed().as_millis());
        let Stage::Starting(_, script) = std::mem::replace(&mut self.stage, Stage::Done) else { unreachable!() };
        match (r, frame.wgpu_render_state()) {
            (Ok(st), Some(rs)) => {
                // As browse (B3-PLAY review F1): a Ctrl-C whose handler ran before the stopper
                // was set stopped nothing; it is seen here, and no screen opens.
                let stopper = st.engine.stopper();
                if !crate::browse::open_after_start(|| (self.r.set_stopper)(Some(stopper)), self.r.interrupted) {
                    drop(st.view);
                    (self.r.finish)(st.engine, "Ctrl-C");
                    (self.r.set_stopper)(None);
                    eprintln!("[play] quit via=Ctrl-C");
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
                eprintln!("[play] playing after retry (attempt {}) start_ms={ms}", self.attempt);
                let mut p = Player::new(st.view, st.cfg, rs, self.ctx.clone(), self.x11, false);
                p.resume_script(script);
                p.enable_retry(since);
                p.report = st.report;
                self.stage = Stage::Playing(Box::new(p), st.engine);
            }
            (Ok(st), None) => {
                drop(st.view);
                (self.r.finish)(st.engine, "error");
                self.fail("wgpu not available".into(), script);
            }
            (Err(m), _) => self.fail(m, script),
        }
    }

    /// "準備播放…" or the start error. `Esc` or `Q` (also from the test script) or Ctrl-C
    /// cancels the start and closes the window. Repaints at the next script action and every
    /// `START_POLL` (Ctrl-C and SIGTERM cannot wake the window).
    fn wait_screen(&mut self, ui: &mut egui::Ui, now: Instant) {
        let (msg, script) = match &mut self.stage {
            Stage::Starting(_, script) => ("準備播放…\nEsc：取消".to_string(), script),
            Stage::Failed(m, script) => (format!("無法播放：{m}\nEsc：關閉"), script),
            _ => return,
        };
        while script.items.front().is_some_and(|(at, _)| now - script.t0 >= *at) {
            let (_, a) = script.items.pop_front().unwrap();
            eprintln!("[ui] t={:.3} script {a}", (now - script.t0).as_secs_f64());
            match a.strip_prefix("key=").and_then(script_key) {
                Some(&key) => self.ctx.input_mut(|i| i.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE })),
                None => eprintln!("[ui] script: {a} ignored (no player)"),
            }
        }
        let next = script.items.front().map(|(at, _)| (script.t0 + *at).saturating_duration_since(now));
        self.ctx.request_repaint_after(next.map_or(START_POLL, |d| d.min(START_POLL)));
        let area = ui.max_rect();
        let galley = ui.painter().layout(msg, FontId::proportional(FONT_WAIT), Color32::WHITE, area.width() * 0.8);
        let rect = Rect::from_center_size(area.center(), galley.size() + Vec2::new(32.0, 24.0));
        ui.painter().rect_filled(rect, RADIUS_WAIT, WAIT_BG);
        ui.painter().galley(rect.min + Vec2::new(16.0, 12.0), galley, Color32::WHITE);
        let esc = self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::NONE, Key::Q));
        if esc || (self.r.interrupted)() {
            let via = if esc { "Esc" } else { "Ctrl-C" };
            self.cancel_start(via);
            self.stage = Stage::Done;
            eprintln!("[play] quit via={via}");
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for Retrying {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        CLEAR
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        crate::theme::log_window_inner(ui.ctx());
        let now = Instant::now();
        self.poll_start(frame);
        if let Stage::Playing(p, _) = &mut self.stage
            && p.update(ui, frame) == PlayerState::Retry
        {
            self.retry(now);
        }
        self.wait_screen(ui, now);
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Stage::Playing(p, _) = &mut self.stage {
            p.raw_input(raw);
        }
    }

    /// The window closes: no engine may be left running.
    fn on_exit(&mut self) {
        self.end();
    }
}

impl Retrying {
    /// Finish the engine that plays, cancel a start, join the start workers. Runs once more
    /// from `drop` (eframe may end without `on_exit`); the second run finds nothing to do.
    fn end(&mut self) {
        self.cancel_start("exit");
        if let Stage::Playing(p, engine) = std::mem::replace(&mut self.stage, Stage::Done) {
            drop(p);
            (self.r.set_stopper)(None);
            (self.r.finish)(engine, "exit");
        }
        self.join_pending();
    }
}

impl Drop for Retrying {
    fn drop(&mut self) {
        self.end();
    }
}

/// X11: the window left fullscreen after the embedded player closed. The caller runs `poll`
/// on each pass until it returns false: once the window rectangle has not changed for
/// `SETTLE`, the client area goes back to its size, then to its place from before fullscreen
/// (as `Player::watch_geometry` does for the player itself).
pub struct FsRestore {
    saved: Rect,
    entry: Pos2,
    since: Instant,
    /// Last seen inner rectangle and fullscreen state, and when they changed.
    last: Option<(Option<Rect>, bool, Instant)>,
    /// The size was asked for once.
    sized: bool,
}

impl FsRestore {
    /// One pass. Returns false when done (also after `GEOMETRY_LOG` without a settled window).
    pub fn poll(&mut self, ctx: &egui::Context, now: Instant) -> bool {
        let (fs, inner) = ctx.input(|i| (i.viewport().fullscreen.unwrap_or(false), i.viewport().inner_rect));
        if now - self.since > GEOMETRY_LOG {
            eprintln!("[ui] restore after close: window not settled (inner={} fs={fs})", rect_str(inner));
            return false;
        }
        if self.last.is_none_or(|(i, f, _)| (i, f) != (inner, fs)) {
            self.last = Some((inner, fs, now));
            ctx.request_repaint_after(SETTLE);
            return true;
        }
        let settled = self.last.is_some_and(|(.., at)| now - at >= SETTLE);
        let Some(inner) = inner.filter(|_| settled && !fs) else {
            ctx.request_repaint_after(SETTLE);
            return true;
        };
        if !self.sized && (inner.size() - self.saved.size()).length() > 1.0 {
            self.sized = true;
            eprintln!("[ui] restore size after close via=x11 saved={} now={}", rect_str(Some(self.saved)), rect_str(Some(inner)));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(self.saved.size()));
            ctx.request_repaint_after(SETTLE);
            return true;
        }
        match restore_target(self.saved.min, self.entry, inner.min) {
            Some(to) => {
                eprintln!("[ui] restore position after close via=x11 saved={} now={} request={},{}", rect_str(Some(self.saved)), rect_str(Some(inner)), to.x, to.y);
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(to));
            }
            None => eprintln!("[ui] restore after close done inner={} saved={}", rect_str(Some(inner)), rect_str(Some(self.saved))),
        }
        false
    }
}

/// Check a subtitle file before it is listed: a regular file of at most `SUB_FILE_MAX` bytes.
pub fn check_sub_file(p: &Path) -> Result<()> {
    let m = std::fs::metadata(p).map_err(|e| anyhow!("{}: {e}", p.display()))?;
    if !m.is_file() {
        return Err(anyhow!("not a file: {}", p.display()));
    }
    if m.len() > SUB_FILE_MAX {
        return Err(anyhow!("{}: {} bytes; the limit is {} bytes (10 MiB)", p.display(), m.len(), SUB_FILE_MAX));
    }
    Ok(())
}

/// Read a subtitle file, at most `SUB_FILE_MAX` bytes (the file can change after the check).
fn read_sub_file(p: &Path) -> Result<String> {
    check_sub_file(p)?;
    let f = std::fs::File::open(p).map_err(|e| anyhow!("read {}: {e}", p.display()))?;
    let mut text = String::new();
    f.take(SUB_FILE_MAX + 1).read_to_string(&mut text).map_err(|e| anyhow!("read {}: {e}", p.display()))?;
    if text.len() as u64 > SUB_FILE_MAX {
        return Err(anyhow!("{}: larger than {} bytes (10 MiB)", p.display(), SUB_FILE_MAX));
    }
    Ok(text)
}

/// Download or read, parse, and convert Traditional Chinese to Taiwan terms
/// (`subs_twterms::apply`, REQ-PLAY-057). `lang`: the track language.
fn load_sub(src: &SubSrc, lang: &str) -> Result<subs::Track> {
    let text = match src {
        SubSrc::Url(u) => ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(10))
            .build()
            .get(u)
            .call()
            .map_err(crate::seek_index::http_error)?
            .into_string()
            .map_err(|e| anyhow!("{}", crate::seek_index::read_error(&e)))?,
        SubSrc::File(p) => read_sub_file(p)?,
        SubSrc::Segments(u) => crate::hls::subtitle_text(u)?,
    };
    let mut track = subs::parse(&text)?;
    crate::subs_twterms::apply(&mut track, lang);
    Ok(track)
}

/// Program-internal screenshot of the next frame of `ctx` to the PNG file `path` (no desktop
/// capture). The frame has the decoded picture, so it is taken only when `allowed` (public test
/// content, `Config::test_content`); otherwise it logs `shot refused: not test content`, writes
/// nothing and returns false. `tag`, `t0`: log prefix and time base.
pub fn shot(ctx: &egui::Context, path: &str, allowed: bool, tag: &'static str, t0: Instant) -> bool {
    let t = t0.elapsed().as_secs_f64();
    if !allowed {
        eprintln!("[{tag}] t={t:.3} shot refused: not test content");
        return false;
    }
    let path = std::path::PathBuf::from(path);
    ctx.request_screenshot(move |img| {
        let [w, h] = img.resolution();
        let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
        let r = image::RgbaImage::from_raw(w as u32, h as u32, rgba)
            .ok_or_else(|| "bad image size".to_string())
            .and_then(|im| im.save(&path).map_err(|e| e.to_string()));
        let t = t0.elapsed().as_secs_f64();
        match r {
            Ok(()) => eprintln!("[{tag}] t={t:.3} shot saved {} {w}x{h}", path.display()),
            Err(e) => eprintln!("[{tag}] t={t:.3} shot {}: {e}", path.display()),
        }
    });
    // The capture is of the next frame: make sure there is one.
    ctx.request_repaint();
    true
}

/// Key of a `key=` script action: the egui name (`Down`) or the variant name (`ArrowDown`),
/// any case.
fn script_key(arg: &str) -> Option<&'static Key> {
    Key::ALL.iter().find(|k| k.name().eq_ignore_ascii_case(arg) || format!("{k:?}").eq_ignore_ascii_case(arg))
}

/// Latest `NFVIEW_UI_SCRIPT` time (one day), so `t0 + secs` cannot overflow.
const SCRIPT_MAX_SECS: f64 = 86400.0;

/// `NFVIEW_UI_SCRIPT`: `<secs>:<action>` items separated by `;` (time since the window
/// opened, in seconds, 0 to 86400). A malformed item is logged as `bad item` and skipped. Actions:
/// - `key=<name>`: press a key (egui key name, any case: `space`, `k`, `c`, `m`, `f`, `q`,
///   `escape`, `arrowup`, `arrowdown`, `enter`, ...). Same handling as a real key.
/// - `menu=subs` / `menu=audio`: open the audio and subtitle panel on that column (or close it,
///   when it is open on that column). `menu=panel`: open or close it, like its button.
///   `menu=speed`: open or close the speed menu, like its button (UX-SPEED).
/// - `sub=<lang>` / `sub=off`: pick that subtitle menu item (the last match), like a click.
/// - `seek=<secs>`: seek there, like a click on the progress bar (logged `via=click`).
/// - `track=<lang>`: pick that audio menu item, like a click (logged `via=script`).
/// - `shot=<file.png>`: save the next frame as PNG (program-internal, not a desktop capture).
///   Public test content only (`shot`).
/// - `move=<x>,<y>`: move the mouse there (points). `tap=<x>,<y>`: move there, press and release
///   the left button, one step per frame. Real input events (the window's `raw_input_hook`).
///   `rtap=<x>,<y>`: the same with the right button (right-click menu, lead decision 121).
/// - `window-focus=on` / `window-focus=off`: the window gets or loses the keyboard focus.
/// - `wheel=<x>,<y>,<dy>`: move the mouse there, then turn the wheel by `dy` points (egui sign:
///   negative moves the content up, to show what is below). One step per frame, like `tap=`.
/// - `drag=<x>,<y>,<dx>,<dy>`: move the mouse to `x,y`, press the left button, move by
///   `dx,dy` points in 10 steps, release. One step per frame, like `tap=` (REQ-PLAY-044).
/// - `maximize=on` / `maximize=off`: maximize or restore the window (DEF-BACK-SHRINK).
fn parse_script(s: &str) -> std::collections::VecDeque<(Duration, String)> {
    let mut v: Vec<(Duration, String)> = s
        .split(';')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .filter_map(|x| {
            let item = x
                .split_once(':')
                .and_then(|(t, a)| Some((t.parse::<f64>().ok().filter(|t| *t <= SCRIPT_MAX_SECS)?, a)))
                .and_then(|(t, a)| Some((Duration::try_from_secs_f64(t).ok()?, a.to_string())));
            if item.is_none() {
                eprintln!("[ui] NFVIEW_UI_SCRIPT: bad item {x}");
            }
            item
        })
        .collect();
    v.sort_by_key(|(t, _)| *t);
    v.into()
}

/// Point of `move=` and `tap=`: `<x>,<y>`, two finite numbers.
fn point_arg(arg: &str) -> Option<Pos2> {
    let (x, y) = arg.split_once(',')?;
    let (x, y): (f32, f32) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
    (x.is_finite() && y.is_finite()).then(|| Pos2::new(x, y))
}

/// The input of `tap=` (primary button) and `rtap=` (secondary, lead decision 121) at `pos`,
/// one group per frame: move there (so the widgets under the mouse are known, and a hidden
/// control bar shows), press, release.
fn tap_events(pos: Pos2, button: egui::PointerButton) -> [Vec<Event>; 3] {
    let button = |pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
    [vec![Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]]
}

/// Argument of `wheel=`: `<x>,<y>,<dy>`, three finite numbers.
fn wheel_arg(arg: &str) -> Option<(Pos2, f32)> {
    let (point, dy) = arg.rsplit_once(',')?;
    let dy = dy.trim().parse::<f32>().ok().filter(|d| d.is_finite())?;
    Some((point_arg(point)?, dy))
}

/// Argument of `drag=`: `<x>,<y>,<dx>,<dy>`, four finite numbers.
fn drag_arg(arg: &str) -> Option<(Pos2, Vec2)> {
    let (rest, dy) = arg.rsplit_once(',')?;
    let (pos, dx) = wheel_arg(rest)?;
    let dy = dy.trim().parse::<f32>().ok().filter(|d| d.is_finite())?;
    Some((pos, Vec2::new(dx, dy)))
}

/// Steps of the mouse movement of `drag=`.
const DRAG_STEPS: usize = 10;

/// The input of `drag=`, one group per frame: move to `pos`, press the left button, move by
/// `d` in `DRAG_STEPS` equal steps, release.
fn drag_events(pos: Pos2, d: Vec2) -> Vec<Vec<Event>> {
    let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut v = vec![vec![Event::PointerMoved(pos)], vec![button(pos, true)]];
    v.extend((1..=DRAG_STEPS).map(|i| vec![Event::PointerMoved(pos + d * (i as f32 / DRAG_STEPS as f32))]));
    v.push(vec![button(pos + d, false)]);
    v
}

/// The input of `wheel=`, one group per frame: move to `pos`, turn the wheel by `dy` points.
fn wheel_events(pos: Pos2, dy: f32) -> [Vec<Event>; 2] {
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: Vec2::new(0.0, dy),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    [vec![Event::PointerMoved(pos)], vec![wheel]]
}

/// How far to move the subtitles up (points, whole pixels) so their bottom `bottom` ends
/// `SUB_BAR_GAP` above the bar top `bar_top`; 0 when they are above it already (REQ-UX-026).
fn sub_lift(bottom: f32, bar_top: f32, ppp: f32) -> f32 {
    ((bottom - (bar_top - SUB_BAR_GAP)).max(0.0) * ppp).ceil() / ppp
}

/// X11, our request to enter fullscreen: the client area to restore after the exit and the
/// client area position now (`entry`, see `restore_target`), from the current client area `cur`.
/// If the restore after the last exit is still pending (`pending`, TD-X11-FS-RAPID), the window
/// is still one title bar too low: keep the client area saved before that fullscreen. If the
/// window is not placed yet (size differs from the saved one, e.g. still fullscreen-sized), `cur`
/// gives no usable `entry`: nothing to restore after this exit.
fn fs_save(pending: bool, saved: Option<(Rect, Pos2)>, cur: Option<Rect>) -> Option<(Rect, Pos2)> {
    match (pending, saved, cur) {
        (true, Some((saved, _)), Some(cur)) => ((cur.size() - saved.size()).length() <= 1.0).then_some((saved, cur.min)),
        _ => cur.map(|r| (r, r.min)),
    }
}

/// X11 exit from fullscreen: the window position to ask for so the client area goes back from
/// `now` to `saved`, or None when it is there (within 1 point). winit asked for `entry` (the
/// client area position at the fullscreen request), so `now - entry` is the frame extents.
/// See `Player::watch_geometry`.
fn restore_target(saved: Pos2, entry: Pos2, now: Pos2) -> Option<Pos2> {
    let err = now - saved;
    (err.x.abs() > 1.0 || err.y.abs() > 1.0).then(|| saved - (now - entry))
}

/// `WxH+X+Y` in points, `?` when unknown.
fn rect_str(r: Option<Rect>) -> String {
    r.map_or("?".into(), |r| format!("{}x{}+{}+{}", r.width(), r.height(), r.min.x, r.min.y))
}

/// The window uses the winit X11 backend (also under XWayland).
pub fn is_x11(w: &impl wgpu::rwh::HasWindowHandle) -> bool {
    use wgpu::rwh::RawWindowHandle;
    matches!(w.window_handle().map(|h| h.as_raw()), Ok(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)))
}

/// Run the `subs_later` fetch `f` in a background thread; its list arrives on the receiver.
fn spawn_list(ctx: egui::Context, f: Box<dyn FnOnce() -> Vec<SubSource> + Send>) -> Option<Receiver<Vec<SubSource>>> {
    let (tx, rx) = mpsc::channel();
    let r = std::thread::Builder::new().name("subs-list".into()).spawn(move || {
        // Repaint on every exit, a panic included, after `tx` is dropped (locals drop in
        // reverse order), so a paused player sees the result or the disconnect.
        let _wake = RepaintOnDrop(ctx);
        let tx = tx;
        let _ = tx.send(f());
    });
    match r {
        Ok(_) => Some(rx),
        Err(e) => {
            eprintln!("[ui] subtitles: cannot start the track list thread: {e}");
            None
        }
    }
}

/// Asks for a repaint when dropped (also while a thread unwinds from a panic).
struct RepaintOnDrop(egui::Context);

impl Drop for RepaintOnDrop {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

/// Wall clock in Unix seconds, to line up log lines with an outside test driver.
pub(crate) fn epoch() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Notice while a picked subtitle track downloads.
fn loading_msg(lang: &str) -> String {
    format!("字幕 {lang} 載入中…")
}

/// The loading notice of a picked track: which track (by index; languages can repeat) and
/// when the notice was shown.
#[derive(Clone, Copy, Debug)]
struct LoadingNotice {
    track: usize,
    since: Instant,
}

impl LoadingNotice {
    /// Time to store with the notice text: the notice is hidden `NOTICE_FOR` after it, so
    /// it stays up to `LOADING_MAX` (and the repaint timer wakes the player then).
    fn notice_at(&self) -> Instant {
        self.since + LOADING_MAX.saturating_sub(NOTICE_FOR)
    }

    /// The notice belongs to track `i` (not to another track with the same language).
    fn is_for(&self, i: usize) -> bool {
        self.track == i
    }

    fn timed_out(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) >= LOADING_MAX
    }
}

/// Track `i` did not load. When it is the selected track and not cached (a second download
/// may have loaded it), return the selection to go back to: the track on screen.
fn failed_pick(sel: Option<usize>, cached: bool, i: usize, shown: Option<usize>) -> Option<Option<usize>> {
    (sel == Some(i) && !cached).then_some(shown)
}

/// Tracks to prefetch: the default and the regular tracks just before and after it in menu
/// order (`regular` is the menu order without forced tracks). No default: none.
fn prefetch_list(regular: &[usize], default: Option<usize>) -> Vec<usize> {
    let Some(p) = default.and_then(|d| regular.iter().position(|&i| i == d)) else { return Vec::new() };
    regular[p.saturating_sub(1)..(p + 2).min(regular.len())].to_vec()
}

/// Subtitle tracks in memory, at most `SUB_CACHE_MAX`. When full, the least recently used
/// track that is not kept (shown, selected, forced, default) goes.
struct SubCache<T> {
    map: HashMap<usize, (T, u64)>,
    /// Use counter: a larger value is a more recent use.
    tick: u64,
}

impl<T> Default for SubCache<T> {
    fn default() -> Self {
        SubCache { map: HashMap::new(), tick: 0 }
    }
}

impl<T: Clone> SubCache<T> {
    fn contains(&self, i: usize) -> bool {
        self.map.contains_key(&i)
    }

    /// Get without marking it used (drawing the forced track every frame).
    fn peek(&self, i: usize) -> Option<&T> {
        self.map.get(&i).map(|(t, _)| t)
    }

    /// Get and mark it used.
    fn get(&mut self, i: usize) -> Option<T> {
        self.tick += 1;
        let tick = self.tick;
        self.map.get_mut(&i).map(|(t, used)| {
            *used = tick;
            t.clone()
        })
    }

    /// Add track `i` and return the evicted tracks, least recently used first.
    fn insert(&mut self, i: usize, t: T, keep: &[usize]) -> Vec<usize> {
        self.tick += 1;
        self.map.insert(i, (t, self.tick));
        let mut old: Vec<(u64, usize)> = self.map.iter().filter(|(j, _)| **j != i && !keep.contains(j)).map(|(j, (_, used))| (*used, *j)).collect();
        old.sort_unstable();
        let n = self.map.len().saturating_sub(SUB_CACHE_MAX).min(old.len());
        let out: Vec<usize> = old[..n].iter().map(|&(_, j)| j).collect();
        for j in &out {
            self.map.remove(j);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DEF-PLAY-END-MOVIE: a movie in the browse window gets the post-play screen at the end;
    /// an episode with a next one stays for `player_next` (it plays the next episode); the last
    /// episode goes back to the details page; the standalone player keeps the last frame.
    #[test]
    fn end_of_title() {
        assert_eq!(end_step(true, false, None), EndStep::Stay, "not at the end");
        assert_eq!(end_step(true, true, None), EndStep::PostPlay, "movie");
        assert_eq!(end_step(true, true, Some(true)), EndStep::Stay, "episode with a next one");
        assert_eq!(end_step(true, true, Some(false)), EndStep::Close, "last episode");
        assert_eq!(end_step(false, true, None), EndStep::Stay, "standalone movie");
        assert_eq!(end_step(false, true, Some(false)), EndStep::Stay, "standalone episode");
    }

    /// Keys of the post-play screen: `Esc` and `Enter` go back, `Q` ends the program, the
    /// playback keys do nothing (no replay, no seek).
    #[test]
    fn post_play_keys() {
        assert_eq!(post_play_key(Key::Escape), Some("Esc"));
        assert_eq!(post_play_key(Key::Enter), Some("post-play-Enter"));
        assert_eq!(post_play_key(Key::Q), Some(QUIT));
        for k in [Key::Space, Key::K, Key::ArrowLeft, Key::ArrowRight, Key::F, Key::N] {
            assert_eq!(post_play_key(k), None, "{k:?}");
        }
    }

    /// UX-WINDRAG: real mouse events through egui, the same `pointer_frame` and
    /// `VideoPointer::step` as the player. The video fills an 800x450 window; the control bar
    /// is a button at the bottom (drawn on top, as in the player).
    struct Mouse {
        ctx: egui::Context,
        vp: VideoPointer,
        t0: Instant,
        /// egui time (seconds).
        t: f64,
        pos: Pos2,
        fullscreen: bool,
        /// `ViewportInfo::maximized` is `Some(this)`.
        maximized: bool,
        menu: Option<Rect>,
        outer: Option<Rect>,
        bar_clicks: usize,
        acts: Vec<VideoAction>,
    }

    const AREA: Rect = Rect { min: Pos2::new(0.0, 0.0), max: Pos2::new(800.0, 450.0) };
    const BAR: Rect = Rect { min: Pos2::new(0.0, 400.0), max: Pos2::new(800.0, 450.0) };
    const BACK: Rect = Rect { min: Pos2::new(10.0, 10.0), max: Pos2::new(50.0, 50.0) };

    impl Mouse {
        fn new() -> Self {
            let mut m = Mouse { ctx: egui::Context::default(), vp: VideoPointer::default(), t0: Instant::now(), t: 0.0, pos: Pos2::new(400.0, 200.0), fullscreen: false, maximized: false, menu: None, outer: None, bar_clicks: 0, acts: Vec::new() };
            m.frame(vec![Event::PointerMoved(m.pos)], 0);
            m
        }

        /// One pass after `ms` milliseconds with these events.
        fn frame(&mut self, events: Vec<Event>, ms: u64) {
            self.t += ms as f64 / 1000.0;
            let now = self.t0 + Duration::from_secs_f64(self.t);
            let mut raw = egui::RawInput { screen_rect: Some(AREA), time: Some(self.t), events, ..Default::default() };
            let info = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
            info.outer_rect = self.outer;
            info.maximized = Some(self.maximized);
            let (vp, acts, clicks) = (&mut self.vp, &mut self.acts, &mut self.bar_clicks);
            let (fullscreen, menu) = (self.fullscreen, self.menu);
            let mut out = self.ctx.run_ui(raw, |ui| {
                let resp = ui.interact(AREA, Id::unique("video"), Sense::click());
                let f = pointer_frame(ui.ctx(), &resp, now, &[BAR, BACK], menu, menu.is_some(), fullscreen);
                acts.extend(vp.step(&f));
                for r in [BAR, BACK] {
                    if ui.put(r, egui::Button::new("x")).clicked() {
                        *clicks += 1;
                    }
                }
            });
            out.textures_delta.clear();
        }

        fn button(&mut self, pressed: bool, ms: u64) {
            let e = Event::PointerButton { pos: self.pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![e], ms);
        }

        fn go(&mut self, to: Pos2) -> &mut Self {
            self.pos = to;
            self.frame(vec![Event::PointerMoved(to)], 16);
            self
        }

        fn press(&mut self) -> &mut Self {
            self.button(true, 16);
            self
        }

        /// Move right by `dx` points in 1-point steps (button held or not).
        fn drag_by(&mut self, dx: f32) -> &mut Self {
            for _ in 0..dx as usize {
                self.go(self.pos + Vec2::new(1.0, 0.0));
            }
            self
        }

        fn release(&mut self) -> &mut Self {
            self.button(false, 16);
            self
        }

        /// Press, move `dx`, release (REQ-PLAY-044 (a) with 5, (b) with 7).
        fn gesture(&mut self, dx: f32) -> &mut Self {
            self.press().drag_by(dx).release()
        }

        /// Past the double-click wait, so a pending single click fires.
        fn settle(&mut self) -> Vec<VideoAction> {
            self.frame(Vec::new(), 300);
            std::mem::take(&mut self.acts)
        }
    }

    /// REQ-UX-076 (7), REQ-UX-073: right clicks on the video are no left-click actions: two
    /// within the double-click time do not toggle fullscreen, none pauses, a right press that
    /// moves past `DRAG_START` drags no window (maximized or not).
    #[test]
    fn right_clicks_no_video_action() {
        for maximized in [false, true] {
            let mut m = Mouse::new();
            m.maximized = maximized;
            let right = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
            for _ in 0..2 {
                m.frame(vec![right(m.pos, true)], 16);
                m.frame(vec![right(m.pos, false)], 16);
            }
            m.frame(vec![right(m.pos, true)], 16);
            m.drag_by(20.0);
            m.frame(vec![right(m.pos, false)], 16);
            assert_eq!(m.settle(), Vec::new(), "maximized={maximized}");
            assert_eq!(m.bar_clicks, 0);
        }
    }

    fn pauses(a: &[VideoAction]) -> usize {
        a.iter().filter(|x| matches!(x, VideoAction::Pause(_))).count()
    }

    /// Clicks and drags agree: egui's click limit is the drag threshold (REQ-PLAY-044).
    #[test]
    fn windrag_threshold_is_egui_click_limit() {
        assert_eq!(egui::Context::default().options(|o| o.input_options.max_click_dist), DRAG_START);
    }

    /// `drag=` script action: move, press, 10 steps, release at the end point.
    #[test]
    fn windrag_script_action() {
        assert_eq!(drag_arg("400,200,100,0"), Some((Pos2::new(400.0, 200.0), Vec2::new(100.0, 0.0))));
        for bad in ["400,200,100", "400,200,x,0", "400,200,100,inf", ""] {
            assert_eq!(drag_arg(bad), None, "{bad}");
        }
        let ev = drag_events(Pos2::new(400.0, 200.0), Vec2::new(100.0, 0.0));
        assert_eq!(ev.len(), DRAG_STEPS + 3);
        assert_eq!(ev[2], vec![Event::PointerMoved(Pos2::new(410.0, 200.0))]);
        assert!(matches!(ev.last().unwrap()[..], [Event::PointerButton { pos, pressed: false, .. }] if pos == Pos2::new(500.0, 200.0)));
        // Through egui and `VideoPointer`: one drag, no click.
        let mut m = Mouse::new();
        for g in ev {
            m.frame(g, 16);
        }
        assert_eq!(m.settle(), vec![VideoAction::StartDrag]);
    }

    /// REQ-PLAY-044 (1)(a): press, move 5 px, release = one click (pause), no drag.
    #[test]
    fn windrag_a_small_move_is_click() {
        let mut m = Mouse::new();
        m.gesture(5.0);
        let a = m.settle();
        assert_eq!(pauses(&a), 1, "{a:?}");
        assert_eq!(a.len(), 1, "{a:?}");
    }

    /// REQ-PLAY-044 (1)(b): press, move 7 px = one drag; after the release no click.
    #[test]
    fn windrag_b_move_past_threshold_drags_once() {
        let mut m = Mouse::new();
        m.press().drag_by(7.0);
        assert_eq!(m.acts, vec![VideoAction::StartDrag]);
        m.drag_by(50.0).release();
        assert_eq!(m.settle(), vec![VideoAction::StartDrag]);
    }

    /// REQ-PLAY-044 (1)(c): two (a) within the double-click time = fullscreen, no pause.
    #[test]
    fn windrag_c_double_click_fullscreen() {
        let mut m = Mouse::new();
        m.gesture(0.0).gesture(5.0);
        assert_eq!(m.settle(), vec![VideoAction::Fullscreen]);
        // Decided at the second release, not at the second press.
        let mut m = Mouse::new();
        m.gesture(0.0).press();
        assert!(m.acts.is_empty(), "{:?}", m.acts);
        m.release();
        assert_eq!(m.settle(), vec![VideoAction::Fullscreen]);
    }

    /// REQ-PLAY-044 (1)(d): (b), then (a) within the double-click time = single click only.
    /// Also a drag as the second press of a double click: no fullscreen, no pause.
    #[test]
    fn windrag_d_drag_is_no_double_click_half() {
        let mut m = Mouse::new();
        m.gesture(7.0).gesture(0.0);
        let a = m.settle();
        assert_eq!(a.iter().filter(|x| **x == VideoAction::Fullscreen).count(), 0, "{a:?}");
        assert_eq!(pauses(&a), 1, "{a:?}");
        let mut m = Mouse::new();
        m.gesture(0.0).gesture(7.0);
        assert_eq!(m.settle(), vec![VideoAction::StartDrag]);
    }

    /// REQ-PLAY-044 (1)(e): fullscreen, (b) = no drag (and no click: moved too far).
    /// Double click still leaves fullscreen.
    #[test]
    fn windrag_e_no_drag_in_fullscreen() {
        let mut m = Mouse::new();
        m.fullscreen = true;
        m.gesture(7.0);
        assert_eq!(m.settle(), vec![]);
        m.gesture(0.0).gesture(0.0);
        assert_eq!(m.settle(), vec![VideoAction::Fullscreen]);
    }

    /// REQ-PLAY-044 (1)(f): (b) on the control bar, the back button, in the menu, or outside
    /// the open menu = no drag. The controls still work: a click on the bar or back button
    /// clicks it, a press outside the menu closes it.
    #[test]
    fn windrag_f_no_drag_on_controls_and_menus() {
        for at in [BAR.center(), BACK.center()] {
            let mut m = Mouse::new();
            m.go(at).gesture(7.0);
            assert_eq!(m.settle(), vec![], "{at:?}");
            assert_eq!(m.bar_clicks, 0);
            m.go(at).gesture(0.0);
            assert_eq!(m.settle(), vec![], "{at:?}");
            assert_eq!(m.bar_clicks, 1, "{at:?}");
        }
        let menu = Rect::from_min_size(Pos2::new(500.0, 100.0), Vec2::new(200.0, 200.0));
        let mut m = Mouse::new();
        m.menu = Some(menu);
        m.go(menu.center()).gesture(7.0);
        assert_eq!(m.settle(), vec![]);
        m.go(Pos2::new(100.0, 200.0)).gesture(7.0);
        assert_eq!(m.settle(), vec![VideoAction::CloseMenu]);
        // Closed by a click: that click does not pause, the next one does.
        m.go(Pos2::new(100.0, 200.0)).gesture(0.0);
        assert_eq!(m.settle(), vec![VideoAction::CloseMenu]);
        m.menu = None;
        m.gesture(0.0);
        assert_eq!(pauses(&m.settle()), 1);
    }

    /// REQ-PLAY-044 (1)(g), DEF-BACK-SHRINK: maximized, (b) = no drag, no click, one log
    /// action per press. Then (a) within the double-click time = single click, no fullscreen.
    /// (b) as the second press of a double click: no fullscreen, no pause. A double click
    /// still toggles fullscreen; restored, (b) drags again.
    #[test]
    fn windrag_g_no_drag_when_maximized() {
        let mut m = Mouse::new();
        m.maximized = true;
        m.press().drag_by(7.0);
        assert_eq!(m.acts, vec![VideoAction::DragSkipped]);
        m.drag_by(50.0).release();
        assert_eq!(m.acts, vec![VideoAction::DragSkipped], "one log per press");
        m.gesture(0.0);
        let a = m.settle();
        assert_eq!(a.iter().filter(|x| **x == VideoAction::Fullscreen).count(), 0, "{a:?}");
        assert_eq!(pauses(&a), 1, "{a:?}");
        assert_eq!(a.len(), 2, "{a:?}");
        m.gesture(0.0).gesture(7.0);
        assert_eq!(m.settle(), vec![VideoAction::DragSkipped]);
        m.gesture(0.0).gesture(0.0);
        assert_eq!(m.settle(), vec![VideoAction::Fullscreen]);
        m.maximized = false;
        m.gesture(7.0);
        assert_eq!(m.settle(), vec![VideoAction::StartDrag]);
    }

    /// Lead decision 97 item 5: after a drag the release may never come (the window manager
    /// has the pointer). The next press, the mouse leaving, a focus change, or the first
    /// pointer event after the window moved ends the drag, with no click action.
    #[test]
    fn windrag_lost_release() {
        // Next press: a normal single click; the lost release is no first half of a double click.
        let mut m = Mouse::new();
        m.press().drag_by(7.0);
        assert_eq!(m.settle(), vec![VideoAction::StartDrag]);
        m.gesture(0.0);
        assert_eq!(pauses(&m.settle()), 1);
        // Mouse left, focus changed, window moved: back to idle, nothing happens.
        let end: [fn(&mut Mouse); 3] = [
            |m| m.frame(vec![Event::PointerGone], 16),
            |m| m.frame(vec![Event::WindowFocused(false)], 16),
            |m| {
                m.outer = Some(Rect::from_min_size(Pos2::new(100.0, 0.0), Vec2::new(800.0, 450.0)));
                m.go(m.pos);
            },
        ];
        for (i, f) in end.into_iter().enumerate() {
            let mut m = Mouse::new();
            m.outer = Some(AREA);
            m.press().drag_by(7.0);
            m.acts.clear();
            f(&mut m);
            assert_eq!(m.vp.gesture, Gesture::Idle, "case {i}");
            assert_eq!(m.settle(), vec![], "case {i}");
            m.gesture(0.0);
            assert_eq!(pauses(&m.settle()), 1, "case {i}");
        }
    }

    /// Screenshot commands that one pass sending `shot(.., allowed, ..)` gives.
    fn shot_commands(allowed: bool) -> (bool, usize) {
        let ctx = egui::Context::default();
        let mut sent = false;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| sent = shot(ui.ctx(), "/nonexistent/x.png", allowed, "test", Instant::now()));
        // The first pass uploads the font atlas. No renderer applies it here; epaint's debug
        // assert fails when an unapplied TexturesDelta is dropped.
        out.textures_delta.clear();
        let n = out.viewport_output.values().flat_map(|v| &v.commands).filter(|c| matches!(c, egui::ViewportCommand::Screenshot(_))).count();
        (sent, n)
    }

    /// DEF-SUB-BG: a screenshot has the decoded picture, so it is taken only of public test
    /// content. For a Netflix title nothing is asked from the renderer (no file can be written).
    #[test]
    fn shot_only_for_test_content() {
        assert_eq!(shot_commands(false), (false, 0));
        assert_eq!(shot_commands(true), (true, 1));
    }

    /// G7-PLAY review N1: a failed subtitle download names no URL query (token).
    #[test]
    fn load_sub_error_hides_url_query() {
        let e = format!("{:#}", load_sub(&SubSrc::Url("http://127.0.0.1:9/s.vtt?t=SECRET".into()), "en").err().unwrap());
        assert!(!e.contains("SECRET") && !e.contains("127.0.0.1"), "{e}");
    }

    #[test]
    fn x11_restore_target() {
        let saved = Pos2::new(320.0, 194.0);
        // Moved down by a 28 px title bar: ask for 28 px above the saved client position.
        assert_eq!(restore_target(saved, saved, Pos2::new(320.0, 222.0)), Some(Pos2::new(320.0, 166.0)));
        assert_eq!(restore_target(saved, saved, Pos2::new(324.0, 222.0)), Some(Pos2::new(316.0, 166.0)));
        // Already in place (within 1 point): nothing to do.
        assert_eq!(restore_target(saved, saved, saved), None);
        assert_eq!(restore_target(saved, saved, Pos2::new(320.5, 195.0)), None);
        // TD-X11-FS-RAPID: entered again at 222 before the restore, left at 250. The frame
        // extents are still 28 px (250 - 222): ask for 166, not 138.
        assert_eq!(restore_target(saved, Pos2::new(320.0, 222.0), Pos2::new(320.0, 250.0)), Some(Pos2::new(320.0, 166.0)));
    }

    #[test]
    fn x11_fs_save() {
        let win = |y: f32| Rect::from_min_size(Pos2::new(320.0, y), Vec2::new(1280.0, 720.0));
        let saved = Some((win(194.0), Pos2::new(320.0, 194.0)));
        // No restore pending: save the current client area.
        assert_eq!(fs_save(false, None, Some(win(194.0))), saved);
        assert_eq!(fs_save(false, Some((win(100.0), Pos2::ZERO)), Some(win(194.0))), saved);
        assert_eq!(fs_save(false, None, None), None);
        // Restore pending, window placed one title bar lower: keep saved, entry is now.
        assert_eq!(fs_save(true, saved, Some(win(222.0))), Some((win(194.0), Pos2::new(320.0, 222.0))));
        // Restore pending, window not placed yet (still fullscreen-sized): nothing to restore.
        let full = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        assert_eq!(fs_save(true, saved, Some(full)), None);
        assert_eq!(fs_save(true, saved, None), None);
    }

    #[test]
    fn prefetch_tracks() {
        let regular = [4, 0, 1, 2, 3];
        // Default in the middle: it and one track on each side, in menu order.
        assert_eq!(prefetch_list(&regular, Some(1)), vec![0, 1, 2]);
        // No default (or not a regular track): nothing.
        assert_eq!(prefetch_list(&regular, None), Vec::<usize>::new());
        assert_eq!(prefetch_list(&regular, Some(9)), Vec::<usize>::new());
        // Default first: no track before it.
        assert_eq!(prefetch_list(&regular, Some(4)), vec![4, 0]);
        // Default last: no track after it.
        assert_eq!(prefetch_list(&regular, Some(3)), vec![2, 3]);
        // Only track.
        assert_eq!(prefetch_list(&[7], Some(7)), vec![7]);
    }

    #[test]
    fn sub_cache_evicts_lru() {
        let mut c = SubCache::default();
        for i in 0..SUB_CACHE_MAX {
            assert!(c.insert(i, i, &[]).is_empty());
        }
        // Use 0 again: 1 is now the least recently used.
        assert_eq!(c.get(0), Some(0));
        assert_eq!(c.insert(8, 8, &[]), vec![1]);
        assert!(!c.contains(1) && c.contains(0) && c.contains(8));
        // peek does not mark use: 2 goes next.
        assert_eq!(c.peek(2), Some(&2));
        assert_eq!(c.insert(9, 9, &[]), vec![2]);
        assert_eq!(c.map.len(), SUB_CACHE_MAX);
    }

    #[test]
    fn sub_cache_keeps_shown_forced_default() {
        let mut c = SubCache::default();
        for i in 0..SUB_CACHE_MAX {
            c.insert(i, i, &[]);
        }
        // 0 shown, 1 forced, 2 default: the oldest others go instead.
        let keep = [0, 1, 2];
        assert_eq!(c.insert(10, 10, &keep), vec![3]);
        assert_eq!(c.insert(11, 11, &keep), vec![4]);
        for i in 12..30 {
            c.insert(i, i, &keep);
            assert_eq!(c.map.len(), SUB_CACHE_MAX);
            assert!(keep.iter().all(|&k| c.contains(k)), "kept tracks stay");
            assert!(c.contains(i), "the new track stays");
        }
    }

    /// `exit_on_error` true: wait `ERROR_EXIT_AFTER` from the first poll, then close
    /// (REQ-PLAY-087). False: never close (`play`, `browse`).
    #[test]
    fn error_exit_closes_after_three_seconds_only_when_on() {
        let t = Instant::now();
        let mut on = ErrorExit::new(true);
        assert_eq!(on.poll(t), ErrorExitStep::Wait(ERROR_EXIT_AFTER));
        assert_eq!(on.poll(t + Duration::from_secs(1)), ErrorExitStep::Wait(Duration::from_secs(2)));
        assert_eq!(on.poll(t + ERROR_EXIT_AFTER), ErrorExitStep::Close);
        assert_eq!(on.poll(t + Duration::from_secs(10)), ErrorExitStep::Close);
        assert!(on.first_close());
        assert!(!on.first_close());
        assert!(ERROR_EXIT_AFTER <= Duration::from_secs(5), "REQ-PLAY-087: exit within 5 s");

        let mut off = ErrorExit::new(false);
        for s in [0, 3, 30, 3600] {
            assert_eq!(off.poll(t + Duration::from_secs(s)), ErrorExitStep::Stay);
        }
    }

    /// AC1: no second start within 10 s of the failed attempt's start; a press in the gap arms
    /// the button, and the retry runs when the countdown ends.
    #[test]
    fn retry_gate_waits_ten_seconds() {
        let since = Instant::now();
        let at = |s: f64| since + Duration::from_secs_f64(s);
        let mut g = RetryGate::new(since);
        assert!(!g.due(at(11.0)), "not armed: nothing runs by itself");
        assert_eq!(g.left(at(2.5)), Some(Duration::from_secs_f64(7.5)));
        assert!(!g.press(at(5.0)), "a press in the gap sends nothing");
        assert!(g.armed());
        assert!(!g.due(at(9.999)));
        assert!(g.due(at(10.0)));
        assert_eq!(g.left(at(10.0)), None);
        let mut g = RetryGate::new(since);
        assert!(g.press(at(10.0)), "after the gap a press retries at once");
        assert!(!g.armed());
    }

    #[test]
    fn failed_prefetch_of_the_pick_restores() {
        // N2: track 3 is selected, track 1 on screen. Any failed load of 3 (prefetch or
        // request) goes back to 1; with nothing on screen, back to off.
        assert_eq!(failed_pick(Some(3), false, 3, Some(1)), Some(Some(1)));
        assert_eq!(failed_pick(Some(3), false, 3, None), Some(None));
        // Another track failed, or a second download already loaded 3: no change.
        assert_eq!(failed_pick(Some(3), false, 2, Some(1)), None);
        assert_eq!(failed_pick(Some(3), true, 3, Some(1)), None);
        assert_eq!(failed_pick(None, false, 3, Some(1)), None);
    }

    #[test]
    fn loading_notice_lasts_until_the_cap() {
        // N1: the frame hides a notice `NOTICE_FOR` after its time (`Player::ui`).
        let hidden = |at: Instant, now: Instant| now.saturating_duration_since(at) >= NOTICE_FOR;
        let t0 = Instant::now();
        let n = LoadingNotice { track: 0, since: t0 };
        let at = n.notice_at();
        for s in [0, 3, 10, 29] {
            let now = t0 + Duration::from_secs(s);
            assert!(!hidden(at, now) && !n.timed_out(now), "{s}s");
        }
        let cap = t0 + LOADING_MAX;
        assert!(hidden(at, cap) && n.timed_out(cap));
        // The repaint timer wakes the player at the cap.
        assert_eq!(at + NOTICE_FOR, cap);
    }

    #[test]
    fn loading_notice_matches_the_track_index() {
        // N4: tracks 2 and 5 are both "en"; the notice of 5 is not the notice of 2.
        let n = LoadingNotice { track: 5, since: Instant::now() };
        let langs = ["ja", "zh", "en", "fr", "de", "en"];
        assert_eq!(loading_msg(langs[2]), loading_msg(langs[5]));
        assert!(n.is_for(5));
        assert!(!n.is_for(2));
    }

    /// G7-RETRY review F1: the standalone retry uses `browse::open_after_start` as browse does:
    /// the stopper of the new engine is set before the Ctrl-C check, for both results.
    #[test]
    fn retry_start_sets_stopper_before_ctrl_c_check() {
        for ctrl_c in [false, true] {
            let log = std::cell::RefCell::new(Vec::new());
            let open = crate::browse::open_after_start(|| log.borrow_mut().push("stopper"), || {
                log.borrow_mut().push("check");
                ctrl_c
            });
            assert_eq!(open, !ctrl_c);
            assert_eq!(*log.borrow(), ["stopper", "check"]);
        }
    }

    #[test]
    fn script_parse() {
        let v: Vec<(Duration, String)> = parse_script(" 6.0:key=space; 1:key=space;;x;-1:key=q; 8.5:sub=en ").into();
        assert_eq!(
            v,
            vec![
                (Duration::from_secs(1), "key=space".to_string()),
                (Duration::from_secs(6), "key=space".to_string()),
                (Duration::from_millis(8500), "sub=en".to_string()),
            ]
        );
        assert!(parse_script("").is_empty());
    }

    #[test]
    fn script_parse_bounds() {
        // Too large (would panic in from_secs_f64 or overflow t0 + at), no ':', NaN, inf: skipped.
        let v: Vec<(Duration, String)> = parse_script("1e30:key=q;x;3.0:key=q;86400.5:key=q;NaN:key=q;inf:key=q;1e19:key=q").into();
        assert_eq!(v, vec![(Duration::from_secs(3), "key=q".to_string())]);
        let v: Vec<(Duration, String)> = parse_script("86400:key=q;0:key=space").into();
        assert_eq!(v, vec![(Duration::ZERO, "key=space".to_string()), (Duration::from_secs(86400), "key=q".to_string())]);
    }

    #[test]
    fn subtitles_lift_above_the_bar() {
        // Bottom at 700, bar top at 656: up to 648 (gap 8).
        assert_eq!(sub_lift(700.0, 656.0, 1.0), 52.0);
        // Already above: no move.
        assert_eq!(sub_lift(600.0, 656.0, 1.0), 0.0);
        assert_eq!(sub_lift(648.0, 656.0, 1.0), 0.0);
        // Whole pixels at 1.5 points per pixel: 0.3 pt is 0.45 px, one pixel.
        assert!((sub_lift(648.3, 656.0, 1.5) - 1.0 / 1.5).abs() < 1e-6);
    }

    #[test]
    fn script_points() {
        assert_eq!(point_arg("10, 20.5"), Some(Pos2::new(10.0, 20.5)));
        assert_eq!(point_arg("10"), None);
        assert_eq!(point_arg("x,1"), None);
        assert_eq!(point_arg("inf,1"), None);
        assert_eq!(wheel_arg("10, 20.5, -300"), Some((Pos2::new(10.0, 20.5), -300.0)));
        assert_eq!(wheel_arg("10,20"), None);
        assert_eq!(wheel_arg("10,-300"), None);
        assert_eq!(wheel_arg("10,20,x"), None);
        assert_eq!(wheel_arg("x,20,5"), None);
        assert_eq!(wheel_arg("10,20,NaN"), None);
        let [m, w] = wheel_events(Pos2::new(1.0, 2.0), -5.0);
        assert!(matches!(m[..], [Event::PointerMoved(q)] if q == Pos2::new(1.0, 2.0)));
        assert!(matches!(w[..], [Event::MouseWheel { delta, .. }] if delta == Vec2::new(0.0, -5.0)));
        let [m, p, r] = tap_events(Pos2::new(1.0, 2.0), egui::PointerButton::Primary);
        assert!(matches!(m[..], [Event::PointerMoved(q)] if q == Pos2::new(1.0, 2.0)));
        assert!(matches!(p[..], [Event::PointerButton { pressed: true, button: egui::PointerButton::Primary, .. }]));
        assert!(matches!(r[..], [Event::PointerButton { pressed: false, .. }]));
        // `rtap=` (lead decision 121): the same with the secondary button.
        let [_, p, r] = tap_events(Pos2::new(1.0, 2.0), egui::PointerButton::Secondary);
        assert!(matches!(p[..], [Event::PointerButton { pressed: true, button: egui::PointerButton::Secondary, .. }]));
        assert!(matches!(r[..], [Event::PointerButton { pressed: false, button: egui::PointerButton::Secondary, .. }]));
    }

    #[test]
    fn script_key_names() {
        for (arg, key) in [("arrowdown", Key::ArrowDown), ("Down", Key::ArrowDown), ("ArrowUp", Key::ArrowUp), ("space", Key::Space), ("escape", Key::Escape), ("f", Key::F)] {
            assert_eq!(script_key(arg), Some(&key), "{arg}");
        }
        assert_eq!(script_key("nokey"), None);
    }

    #[test]
    fn list_thread_panic_is_seen() {
        // `spawn_list` with a fetch that panics: the thread asks for a repaint, and at that
        // repaint the receiver already sees Disconnected (`tx` dropped before the repaint).
        type Slot = Arc<std::sync::Mutex<Option<Receiver<Vec<SubSource>>>>>;
        let slot: Slot = Arc::default();
        let (seen_tx, seen_rx) = mpsc::channel::<bool>();
        let ctx = egui::Context::default();
        let s = slot.clone();
        ctx.set_request_repaint_callback(move |_| {
            let disconnected = s.lock().unwrap().as_ref().is_some_and(|rx| matches!(rx.try_recv(), Err(TryRecvError::Disconnected)));
            let _ = seen_tx.send(disconnected);
        });
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let f: Box<dyn FnOnce() -> Vec<SubSource> + Send> = Box::new(move || {
            let _ = go_rx.recv();
            panic!("test panic");
        });
        let rx = spawn_list(ctx, f).expect("thread starts");
        *slot.lock().unwrap() = Some(rx);
        go_tx.send(()).unwrap();
        let seen = seen_rx.recv_timeout(Duration::from_secs(5)).expect("repaint requested");
        assert!(seen, "tx must be dropped before the repaint");
    }
}
