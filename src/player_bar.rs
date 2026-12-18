//! Player control bar (moved from ui.rs, TD-UI-PLAYER-SPLIT): buttons, progress bar, the
//! `[ui] layout` line, the back button of the embedded player, and when the bar shows.
//! UX-BAR: title and episode (REQ-UX-020), back and forward 10 s (REQ-UX-021), the same
//! auto-hide in a window and in fullscreen (REQ-UX-022), one audio and subtitle panel button
//! (REQ-UX-024). UX-SPEED: the playback speed button between the panel button and
//! fullscreen (REQ-STY-008, REQ-UX-025).

use crate::theme::player::{bar_style, BarStyle, BACK_HOVER, BAR_BG, BAR_TEXT, BUTTON_HOVER_BG, BUTTON_PRESS_BG, ICON, KNOB, RADIUS_BACK, RADIUS_EPISODES_ICON, RADIUS_PAUSE_ICON, TRACK_BUFFERED, TRACK_PLAYED};
use crate::player_menu::MenuKind;
use crate::ui::{epoch, Player, SEEK_STEP};
use eframe::egui::{self, Color32, CursorIcon, FontId, Id, Pos2, Rect, Sense, Stroke, Vec2};
use std::time::{Duration, Instant};

/// Re-exported for `ui.rs` (TD-UI-THEME).
pub(crate) use crate::theme::player::{ACCENT, SLIDER_RAIL, TRACK_BG};

/// The control bar and the cursor hide after the mouse is still (and no key is pressed) this
/// long, in a window and in fullscreen (REQ-UX-022).
const HIDE_AFTER: Duration = Duration::from_secs(3);

/// Control bar rectangle: the bottom of the playback area `area`, as high as the bar style of
/// its width (`BarStyle::height`, UX-STYLE-PLAYER).
pub(crate) fn bar_rect(area: Rect) -> Rect {
    let h = bar_style(area.width()).height();
    Rect::from_min_max(Pos2::new(area.left(), area.bottom() - h), area.max)
}

/// What the control bar names (REQ-UX-020): the title and, for an episode, its season, number
/// and name. A part is None when the caller does not have it (no extra service request).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BarTitle {
    pub title: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
}

impl BarTitle {
    /// A movie, or test content: the title only.
    pub fn movie(title: impl Into<String>) -> Self {
        BarTitle { title: Some(title.into()), ..Default::default() }
    }

    /// Bar text: `片名　第 1 季第 3 集　集名`. Missing parts are left out; empty when nothing is known.
    pub fn text(&self) -> String {
        let ep = match (self.season, self.episode) {
            (Some(s), Some(e)) => Some(format!("第 {s} 季第 {e} 集")),
            (None, Some(e)) => Some(format!("第 {e} 集")),
            _ => None,
        };
        [self.title.clone(), ep, self.episode_title.clone()].into_iter().flatten().filter(|x| !x.trim().is_empty()).collect::<Vec<_>>().join("　")
    }
}

/// A named rectangle of the `[ui] layout` line.
pub(crate) type Named = (&'static str, Rect);

/// `x0,y0..x1,y1` in points, rounded.
fn rect_s(r: Rect) -> String {
    format!("{:.0},{:.0}..{:.0},{:.0}", r.min.x, r.min.y, r.max.x, r.max.y)
}

impl Player {
    /// Control bar: hidden after HIDE_AFTER without mouse movement or key, in a window and in
    /// fullscreen alike, unless paused, ended, a menu is open or the progress bar is dragged
    /// (REQ-PLAY-043, REQ-UX-022).
    /// Logs each change; the cursor hides with the bar. Gives whether the bar shows, and the
    /// time since the last mouse movement.
    pub(crate) fn watch_bar(&mut self, now: Instant) -> (bool, Duration) {
        let idle = now - self.last_move;
        let show_bar = self.bar_stays() || idle < HIDE_AFTER;
        if show_bar != self.bar_shown {
            self.bar_shown = show_bar;
            let what = if show_bar { "shown" } else { "hidden" };
            eprintln!("[ui] t={:.3} epoch={:.3} bar {what} (idle {:.0}ms)", self.secs(now), epoch(), idle.as_secs_f64() * 1000.0);
        }
        if !show_bar {
            self.ctx.set_cursor_icon(CursorIcon::None);
        }
        (show_bar, idle)
    }

    /// The bar does not hide now, whatever the mouse does: paused, ended, a menu (the panel,
    /// the speed menu or the right-click menu) is open or the progress bar is dragged.
    fn bar_stays(&self) -> bool {
        bar_stays(self.view.is_paused(), self.view.ended(), self.menu.is_some() || self.ctxmenu.is_open(), self.drag.is_some())
    }

    /// When to wake to hide the bar (see `hide_in`). None while the bar stays (TD-BAR-REDRAW):
    /// a mouse event or a key ends that state and repaints, so no timer is needed.
    pub(crate) fn bar_hide_in(&self, show_bar: bool, idle: Duration) -> Option<Duration> {
        hide_in(show_bar, self.bar_stays(), idle)
    }

    /// The control bar, and the back button at `back` (embedded player). Gives the widget
    /// rectangles for the `[ui] layout` line (`log_layout`). Layout: `docs/design/UX-STYLE-PLAYER.md`.
    pub(crate) fn draw_bar(&mut self, ui: &mut egui::Ui, bar: Rect, back: Option<Rect>) -> Vec<Named> {
        let st = bar_style(bar.width());
        let mut rects: Vec<Named> = Vec::new();
        if let Some(r) = back {
            rects.push(("back", r));
            if draw_back(ui, r, st).clicked() {
                // Leaves fullscreen first; the browse page then releases the license.
                self.close("button");
            }
        }
        let painter = ui.painter().clone();
        painter.rect_filled(bar, 0.0, BAR_BG);
        // Absorb clicks on the empty bar so they do not reach the video.
        ui.interact(bar, Id::unique("bar-bg"), Sense::click());

        let row = row_rect(bar, st);
        // Remaining time, right of the track (REQ-STY-008). Its box is as wide as the duration
        // text, so the track does not change length while the time counts down.
        let dur = self.view.duration().filter(|d| *d > 0.0);
        let time_font = FontId::proportional(st.font_time);
        let widest = painter.layout_no_wrap(dur.map_or("--:--".into(), fmt_time), time_font.clone(), BAR_TEXT);
        let cy = row.top() - st.track_gap;
        let time = Rect::from_min_max(Pos2::new(row.right() - widest.size().x, cy - widest.size().y / 2.0), Pos2::new(row.right(), cy + widest.size().y / 2.0));
        // Top on a whole point, so an odd track height is not split over 2 pixel rows.
        let top = (cy - st.track_h / 2.0).floor();
        let track = Rect::from_min_max(Pos2::new(row.left(), top), Pos2::new(time.left() - st.time_gap, top + st.track_h));
        let cy = track.center().y;
        rects.push(("track", track));

        // Progress bar (REQ-PLAY-020): a click seeks there; a drag only moves the shown time
        // and seeks once on release.
        let seek_resp = ui.interact(track.expand2(Vec2::new(0.0, st.track_hit)), Id::unique("seek-bar"), Sense::click_and_drag());
        if let Some(d) = dur {
            let at = |p: Pos2| ((p.x - track.left()) / track.width()).clamp(0.0, 1.0) as f64 * d;
            match seek_input(&seek_resp) {
                SeekInput::Release(p) => {
                    if let Some(t) = self.drag.take().or(p.map(at)) {
                        self.seek_to(t, "drag");
                    }
                }
                SeekInput::Drag(p) => self.drag = Some(at(p)),
                SeekInput::Click(p) => self.seek_to(at(p), "click"),
                SeekInput::None => {}
            }
        }
        let pos = self.drag.unwrap_or_else(|| self.view.position().unwrap_or(0.0));
        // Bottom to top (PLAY-BUFFER-BAR): the track, the buffered part from 0, the played part.
        painter.rect_filled(track, st.track_radius, TRACK_BG);
        if let Some(d) = dur {
            let x_of = |t: f64| track.left() + track.width() * (t / d).clamp(0.0, 1.0) as f32;
            if let Some(b) = self.view.buffered_end() {
                painter.rect_filled(Rect::from_min_max(track.min, Pos2::new(x_of(b), track.bottom())), st.track_radius, TRACK_BUFFERED);
            }
            let x = x_of(pos);
            painter.rect_filled(Rect::from_min_max(track.min, Pos2::new(x, track.bottom())), st.track_radius, TRACK_PLAYED);
            // Not in the `[ui] layout` line: it moves while playing (the line gives its size).
            painter.circle_filled(Pos2::new(x, cy), st.knob / 2.0, KNOB);
        }
        if seek_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let left = dur.map_or("--:--".into(), |d| fmt_time(d - pos));
        painter.text(time.right_center(), egui::Align2::RIGHT_CENTER, left, time_font, BAR_TEXT);
        rects.push(("time", time));

        // Left side, left to right (REQ-STY-008): play or pause, back and forward 10 s, volume.
        let ended = self.view.ended();
        let (play_icon, play_tip) = match (ended, self.view.is_paused()) {
            (true, _) => (Icon::Replay, "重播"),
            (false, true) => (Icon::Play, "播放（空白鍵）"),
            (false, false) => (Icon::Pause, "暫停（空白鍵）"),
        };
        let muted = self.muted || self.volume == 0;
        let left_slots = [
            Slot { name: "play", icon: play_icon, tip: play_tip, gap: st.gap },
            Slot { name: "back10", icon: Icon::Back10, tip: "倒退 10 秒（←）", gap: st.gap },
            Slot { name: "fwd10", icon: Icon::Fwd10, tip: "快轉 10 秒（→）", gap: st.gap },
            Slot { name: "mute", icon: if muted { Icon::Muted } else { Icon::Speaker }, tip: if muted { "取消靜音（M）" } else { "靜音（M）" }, gap: st.gap },
        ];
        let mut x = row.left();
        let mut left_end = x;
        for s in left_slots {
            let r = Rect::from_min_size(Pos2::new(x, row.top()), Vec2::splat(st.button));
            rects.push((s.name, r));
            if icon_button(ui, r, s, st).clicked() {
                match s.name {
                    "play" => self.toggle_pause("button", Instant::now()),
                    // Back and forward 10 s (REQ-UX-021): the same step as the left and right keys.
                    "back10" => self.step_seek(-SEEK_STEP, "back10"),
                    "fwd10" => self.step_seek(SEEK_STEP, "fwd10"),
                    _ => self.toggle_mute("button"),
                }
            }
            left_end = r.right();
            x = r.right() + s.gap;
        }
        // The volume slider is part of the volume item, right of the mute button.
        let slider_r = Rect::from_min_size(Pos2::new(left_end + st.slider_gap, row.top()), Vec2::new(st.slider_w, st.button));
        let mut v = if self.muted { 0.0 } else { self.volume as f32 };
        let slider = ui.scope_builder(egui::UiBuilder::new().max_rect(slider_r).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.spacing_mut().slider_width = st.slider_w;
            ui.add(egui::Slider::new(&mut v, 0.0..=100.0).step_by(1.0).show_value(false).trailing_fill(true))
        });
        let slider = slider.inner;
        rects.push(("volume", slider.rect));
        // Left button and keys only: a right press or drag leaves the volume (REQ-UX-073).
        if slider.changed() && !ui.input(|i| other_button(&i.pointer)) {
            self.muted = false;
            self.volume = v.round() as i32;
            self.apply_volume("slider");
        }
        left_end = slider.rect.right();

        // Right side, right to left (REQ-STY-008): fullscreen, speed, audio and subtitles,
        // episodes, next episode. Missing functions have no slot, so the other buttons move
        // right.
        let (has_next, has_episodes) = self.next_slots();
        let mut right_slots = vec![if self.fullscreen {
            Slot { name: "fullscreen", icon: Icon::ExitFullscreen, tip: "離開全螢幕（F、Esc）", gap: st.gap }
        } else {
            Slot { name: "fullscreen", icon: Icon::Fullscreen, tip: "全螢幕（F）", gap: st.gap }
        }];
        // Playback speed (UX-SPEED, REQ-UX-025); `S` opens its menu too.
        right_slots.push(Slot { name: "speed", icon: Icon::Speed, tip: "播放速度（S）", gap: st.gap });
        // One audio and subtitle panel (REQ-UX-024); `A` opens it too. A wider gap on its left.
        right_slots.push(Slot { name: "panel", icon: Icon::Panel, tip: "音軌與字幕（A）", gap: st.gap_panel });
        if has_episodes {
            right_slots.push(Slot { name: "episodes", icon: Icon::Episodes, tip: "選集（E）", gap: st.gap });
        }
        if has_next {
            right_slots.push(Slot { name: "next", icon: Icon::Next, tip: "下一集（N）", gap: st.gap });
        }
        let mut x = row.right();
        let mut right_start = x;
        let (mut panel, mut speed) = (None, None);
        for s in right_slots {
            let r = Rect::from_min_size(Pos2::new(x - st.button, row.top()), Vec2::splat(st.button));
            rects.push((s.name, r));
            let clicked = icon_button(ui, r, s, st).clicked();
            match s.name {
                "fullscreen" if clicked => self.toggle_fullscreen("button"),
                "panel" => {
                    panel = Some(r);
                    if clicked {
                        self.toggle_panel("button");
                    }
                }
                "speed" => {
                    speed = Some(r);
                    if clicked {
                        self.open_menu(MenuKind::Speed);
                    }
                }
                "episodes" if clicked => self.next_click(false),
                "next" if clicked => self.next_click(true),
                _ => {}
            }
            right_start = r.left();
            x = r.left() - s.gap;
        }
        // The open menu above its button: the speed menu, or the panel.
        let anchor = match self.menu.as_ref().map(|m| m.kind) {
            Some(MenuKind::Speed) => speed.map(|r| (r, true)),
            Some(_) => panel.map(|r| (r, false)),
            None => None,
        };
        match anchor {
            Some((r, true)) => self.draw_speed_menu(r),
            Some((r, false)) => self.draw_panel(r),
            None => self.menu_rect = None,
        }

        // Title and episode (REQ-UX-020) centred in the space left between the two sides.
        let mid = Rect::from_min_max(Pos2::new(left_end + st.gap, row.top()), Pos2::new(right_start - st.gap, row.bottom()));
        if !self.bar_text.is_empty() && mid.width() > 24.0 {
            let font = FontId::proportional(st.font_title);
            let size = painter.layout_no_wrap(self.bar_text.clone(), font, BAR_TEXT).size();
            let r = Rect::from_center_size(mid.center(), Vec2::new(size.x.min(mid.width()), size.y));
            let label = egui::Label::new(egui::RichText::new(&self.bar_text).size(st.font_title).color(BAR_TEXT)).truncate();
            rects.push(("title", ui.put(r, label).rect));
        }
        rects
    }

    /// With `NFVIEW_UI_LAYOUT=1`: one `[ui] layout` line each time it changes. `rects`: the bar
    /// widgets (None: bar hidden). `subs`: the subtitle area after the move above the bar
    /// (REQ-UX-026), in points with one decimal; `none` when no cue shows. `buffered`:
    /// `View::buffered_end` in seconds, `none` when not known (PLAY-BUFFER-BAR).
    pub(crate) fn log_layout(&mut self, bar: Rect, rects: Option<&[Named]>, subs: Option<Rect>) {
        if !self.layout_log {
            return;
        }
        let ppp = self.ctx.pixels_per_point();
        let style = rects.map_or(String::new(), |_| format!(" {}", style_s(bar.width())));
        let bar = match rects {
            Some(v) => {
                let s: Vec<String> = v.iter().map(|(n, r)| format!("{n}={}", rect_s(*r))).collect();
                format!("bar={} {}", rect_s(bar), s.join(" "))
            }
            None => "bar=hidden".into(),
        };
        let subs = subs.map_or("none".into(), |r| format!("{:.1},{:.1}..{:.1},{:.1}", r.min.x, r.min.y, r.max.x, r.max.y));
        let buffered = self.view.buffered_end().map_or("none".into(), |b| format!("{b:.3}"));
        let line = format!("ppp={ppp} {bar}{style} subs={subs} buffered={buffered}");
        if line != self.last_layout {
            eprintln!("[ui] layout {line}");
            self.last_layout = line;
        }
    }
}

/// Back button tooltip (REQ-BRW-024): the keys that do the same.
const BACK_TIP: &str = "返回（Esc、Q）";

/// Back button rectangle in the playback area `area`: top left, the size of a bar button
/// (REQ-STY-008).
pub(crate) fn back_rect(area: Rect) -> Rect {
    let st = bar_style(area.width());
    Rect::from_min_size(area.min + Vec2::splat(st.back_edge), Vec2::splat(st.button))
}

/// Button row of the control bar `bar`: `edge_x` from the left and right, `edge_bottom` above
/// the bottom, one button high.
fn row_rect(bar: Rect, st: &BarStyle) -> Rect {
    let bottom = bar.bottom() - st.edge_bottom;
    Rect::from_min_max(Pos2::new(bar.left() + st.edge_x, bottom - st.button), Pos2::new(bar.right() - st.edge_x, bottom))
}

/// `[ui] layout` style token: band, track height, knob, font sizes and colours (REQ-STY-008
/// acceptance), for the bar of width `w`.
fn style_s(w: f32) -> String {
    let st = bar_style(w);
    let c = |c: Color32| format!("{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    format!(
        "style=band={},track_h={},knob={},font_time={},font_title={},icon={},track_bg={},played={},knob_c={}",
        crate::theme::band(w),
        st.track_h,
        st.knob,
        st.font_time,
        st.font_title,
        c(ICON),
        c(TRACK_BG),
        c(TRACK_PLAYED),
        c(KNOB)
    )
}

/// The back button at `r`: a left arrow on the bar colour, its keys as the tooltip.
fn draw_back(ui: &mut egui::Ui, r: Rect, st: &BarStyle) -> egui::Response {
    let resp = ui.interact(r, Id::unique("play-back"), Sense::click());
    ui.painter().rect_filled(r, RADIUS_BACK, if resp.hovered() { BACK_HOVER } else { BAR_BG });
    paint_icon(ui.painter(), r.center(), st, Icon::Back);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp.on_hover_text(BACK_TIP)
}

/// One control bar button: its name in the `[ui] layout` line, icon, tooltip, and the gap to
/// the next button on its side (left side: right of it; right side: left of it).
#[derive(Clone, Copy)]
struct Slot {
    name: &'static str,
    icon: Icon,
    tip: &'static str,
    gap: f32,
}

/// A control bar button at `r`: the icon, a round fill under the mouse and while pressed
/// (`docs/design/UX-STYLE-PLAYER.md` 5), the tooltip.
fn icon_button(ui: &mut egui::Ui, r: Rect, s: Slot, st: &BarStyle) -> egui::Response {
    let resp = ui.interact(r, Id::unique(("bar-button", s.name)), Sense::click());
    let p = ui.painter();
    if resp.is_pointer_button_down_on() {
        p.circle_filled(r.center(), r.width() / 2.0, BUTTON_PRESS_BG);
    } else if resp.hovered() {
        p.circle_filled(r.center(), r.width() / 2.0, BUTTON_HOVER_BG);
    }
    paint_icon(p, r.center(), st, s.icon);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp.on_hover_text(s.tip)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Icon {
    Play,
    Pause,
    Replay,
    Back10,
    Fwd10,
    Speaker,
    Muted,
    Next,
    Episodes,
    Panel,
    Speed,
    Fullscreen,
    ExitFullscreen,
    Back,
}

/// Draw an icon centred at `c` with shapes (the default fonts have no media symbols; no image
/// files, no service icons). Coordinates are in units of the icon half width `st.icon`, y down
/// (`docs/design/UX-STYLE-PLAYER.md` 4).
fn paint_icon(p: &egui::Painter, c: Pos2, st: &BarStyle, which: Icon) {
    let h = st.icon;
    let col = ICON;
    let pt = |x: f32, y: f32| Pos2::new(c.x + x * h, c.y + y * h);
    let s = Stroke::new(st.icon_stroke, col);
    let fill = |v: Vec<Pos2>| p.add(egui::Shape::convex_polygon(v, col, Stroke::NONE));
    let line = |v: Vec<Pos2>| p.add(egui::Shape::line(v, s));
    // An open circle with an arrow head at the top, turning left (`dir` -1) or right (1).
    let circle_arrow = |dir: f32| {
        let r = 0.85;
        let at = |deg: f32| {
            let a = deg.to_radians();
            pt(dir * r * a.sin(), -r * a.cos())
        };
        line((0..=24).map(|k| at(60.0 + 300.0 * k as f32 / 24.0)).collect());
        let top = at(360.0);
        let u = 0.4 * h;
        fill(vec![top + Vec2::new(-0.1 * dir * h, -u), top + Vec2::new(0.4 * dir * h, 0.0), top + Vec2::new(-0.1 * dir * h, u)]);
    };
    match which {
        Icon::Play => {
            fill(vec![pt(-0.6, -0.85), pt(0.85, 0.0), pt(-0.6, 0.85)]);
        }
        Icon::Pause => {
            p.rect_filled(Rect::from_min_max(pt(-0.7, -0.85), pt(-0.2, 0.85)), RADIUS_PAUSE_ICON, col);
            p.rect_filled(Rect::from_min_max(pt(0.2, -0.85), pt(0.7, 0.85)), RADIUS_PAUSE_ICON, col);
        }
        Icon::Replay => circle_arrow(-1.0),
        Icon::Back10 | Icon::Fwd10 => {
            circle_arrow(if which == Icon::Back10 { -1.0 } else { 1.0 });
            p.text(pt(0.0, 0.08), egui::Align2::CENTER_CENTER, "10", FontId::proportional(st.font_icon_10), col);
        }
        Icon::Speaker | Icon::Muted => {
            fill(vec![pt(-0.95, -0.32), pt(-0.5, -0.32), pt(0.0, -0.8), pt(0.0, 0.8), pt(-0.5, 0.32), pt(-0.95, 0.32)]);
            if which == Icon::Muted {
                line(vec![pt(0.3, -0.35), pt(0.95, 0.35)]);
                line(vec![pt(0.3, 0.35), pt(0.95, -0.35)]);
            } else {
                // 2 sound waves: arcs around the speaker mouth.
                for r in [0.45, 0.85] {
                    let arc = (0..=12).map(|k| {
                        let a = (-50.0 + 100.0 * k as f32 / 12.0f32).to_radians();
                        pt(0.05 + r * a.cos(), r * a.sin())
                    });
                    line(arc.collect());
                }
            }
        }
        Icon::Next => {
            fill(vec![pt(-0.75, -0.75), pt(0.45, 0.0), pt(-0.75, 0.75)]);
            p.rect_filled(Rect::from_min_max(pt(0.5, -0.75), pt(0.75, 0.75)), 0.0, col);
        }
        Icon::Episodes => {
            // A front card, and 2 cards behind it (top and right edges only).
            p.rect_stroke(Rect::from_min_max(pt(-0.9, -0.3), pt(0.5, 0.8)), RADIUS_EPISODES_ICON, s, egui::StrokeKind::Middle);
            line(vec![pt(-0.65, -0.55), pt(0.75, -0.55), pt(0.75, 0.55)]);
            line(vec![pt(-0.4, -0.8), pt(1.0, -0.8), pt(1.0, 0.3)]);
        }
        Icon::Panel => {
            // A speech bubble with 2 text lines.
            p.rect_stroke(Rect::from_min_max(pt(-0.95, -0.75), pt(0.95, 0.5)), st.radius_bubble, s, egui::StrokeKind::Middle);
            line(vec![pt(-0.55, 0.5), pt(-0.7, 0.9), pt(-0.2, 0.5)]);
            line(vec![pt(-0.6, -0.3), pt(0.6, -0.3)]);
            line(vec![pt(-0.6, 0.08), pt(0.3, 0.08)]);
        }
        Icon::Speed => {
            // A half-circle gauge with one needle (`docs/design/UX-STYLE-PLAYER.md` 4).
            let cy = 0.35;
            let r = 0.85;
            line((0..=24).map(|k| {
                let a = std::f32::consts::PI * (1.0 + k as f32 / 24.0);
                pt(r * a.cos(), cy + r * a.sin())
            })
            .collect());
            let a = (-60f32).to_radians();
            line(vec![pt(0.0, cy), pt(0.6 * a.cos(), cy + 0.6 * a.sin())]);
            p.circle_filled(pt(0.0, cy), 0.14 * h, col);
        }
        Icon::Fullscreen | Icon::ExitFullscreen => {
            // 4 corner brackets, open to the outside (enter) or to the inside (exit).
            let (o, i) = if which == Icon::Fullscreen { (0.85, 0.35) } else { (0.35, 0.85) };
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                line(vec![pt(sx * i, sy * o), pt(sx * o, sy * o), pt(sx * o, sy * i)]);
            }
        }
        Icon::Back => {
            line(vec![pt(-0.8, 0.0), pt(0.8, 0.0)]);
            line(vec![pt(-0.15, -0.65), pt(-0.8, 0.0), pt(-0.15, 0.65)]);
        }
    }
}

/// What the pointer did on the progress bar, left button only: a right or middle press, drag
/// or release does not seek (REQ-UX-073, REQ-UX-076: right is no left action).
#[derive(Clone, Copy, Debug, PartialEq)]
enum SeekInput {
    None,
    /// Dragged to here: show that time, no seek yet.
    Drag(Pos2),
    /// The drag ended (seek to the time shown, or to here).
    Release(Option<Pos2>),
    /// Clicked here: seek.
    Click(Pos2),
}

fn seek_input(r: &egui::Response) -> SeekInput {
    let p = r.interact_pointer_pos();
    if r.drag_stopped_by(egui::PointerButton::Primary) {
        SeekInput::Release(p)
    } else if r.dragged_by(egui::PointerButton::Primary) {
        p.map_or(SeekInput::None, SeekInput::Drag)
    } else if r.clicked() {
        p.map_or(SeekInput::None, SeekInput::Click)
    } else {
        SeekInput::None
    }
}

/// Another button than the left one is down or went up, the left one is not: the egui slider
/// takes any button, so its change is dropped then.
fn other_button(p: &egui::PointerState) -> bool {
    !(p.primary_down() || p.primary_released()) && (p.any_down() || p.any_released())
}

/// The bar stays shown: paused, ended, a menu is open or the progress bar is dragged.
fn bar_stays(paused: bool, ended: bool, menu: bool, drag: bool) -> bool {
    paused || ended || menu || drag
}

/// Bar shown and free to hide: wait until `idle` reaches HIDE_AFTER, plus 5 ms so the check
/// falls after it. None: the bar is hidden already, or it `stays`.
fn hide_in(show_bar: bool, stays: bool, idle: Duration) -> Option<Duration> {
    (show_bar && !stays).then(|| HIDE_AFTER.saturating_sub(idle) + Duration::from_millis(5))
}

/// `m:ss`, or `h:mm:ss` from one hour.
pub(crate) fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Press at x 100 on a progress bar with `button`, move 100 px in 10 steps, release: what
    /// `seek_input` gave each frame, and whether `other_button` was true on any frame.
    fn bar_gesture(button: egui::PointerButton) -> (Vec<SeekInput>, bool) {
        let ctx = egui::Context::default();
        let bar = Rect::from_min_max(Pos2::new(0.0, 600.0), Pos2::new(800.0, 620.0));
        let at = |x: f32| Pos2::new(x, 610.0);
        let press = |x, pressed| egui::Event::PointerButton { pos: at(x), button, pressed, modifiers: egui::Modifiers::NONE };
        let mut frames = vec![vec![egui::Event::PointerMoved(at(100.0))], vec![press(100.0, true)]];
        frames.extend((1..=10).map(|k| vec![egui::Event::PointerMoved(at(100.0 + 10.0 * k as f32))]));
        frames.push(vec![press(200.0, false)]);
        frames.push(Vec::new());
        let (mut out, mut other) = (Vec::new(), false);
        for (k, events) in frames.into_iter().enumerate() {
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 720.0))), time: Some(k as f64 * 0.016), events, ..Default::default() };
            let _ = ctx.run_ui(raw, |ui| {
                let r = ui.interact(bar, Id::unique("seek-bar"), Sense::click_and_drag());
                out.push(seek_input(&r));
                other |= ui.input(|i| other_button(&i.pointer));
            });
        }
        (out, other)
    }

    /// Review F1 (PR #374): a right press dragged 100 px on the progress bar and released does
    /// not seek and shows no other time; the slider drops its change. The left button drags
    /// and seeks at the release as before.
    #[test]
    fn progress_bar_left_button_only() {
        let (right, other) = bar_gesture(egui::PointerButton::Secondary);
        assert!(right.iter().all(|s| *s == SeekInput::None), "{right:?}");
        assert!(other, "right button: the volume change is dropped");
        let (left, other) = bar_gesture(egui::PointerButton::Primary);
        assert!(left.iter().any(|s| matches!(s, SeekInput::Drag(p) if p.x > 150.0)), "{left:?}");
        assert!(left.iter().any(|s| matches!(s, SeekInput::Release(_))), "{left:?}");
        assert!(!other, "left button: the volume changes");
    }

    #[test]
    fn time_format() {
        assert_eq!(fmt_time(0.0), "0:00");
        assert_eq!(fmt_time(59.9), "0:59");
        assert_eq!(fmt_time(888.05), "14:48");
        assert_eq!(fmt_time(3725.0), "1:02:05");
        assert_eq!(fmt_time(-1.0), "0:00");
    }

    #[test]
    fn bar_hide_wait() {
        let idle = Duration::from_secs(1);
        // Paused, ended, menu open, progress bar dragged: no wake to hide (TD-BAR-REDRAW).
        for (paused, ended, menu, drag) in [(true, false, false, false), (false, true, false, false), (false, false, true, false), (false, false, false, true)] {
            assert_eq!(hide_in(true, bar_stays(paused, ended, menu, drag), idle), None);
            // Long idle too: this was the 5 ms repaint loop.
            assert_eq!(hide_in(true, bar_stays(paused, ended, menu, drag), Duration::from_secs(10)), None);
        }
        // Playing, idle 1 s: hide in 2 s (and 5 ms).
        assert_eq!(hide_in(true, bar_stays(false, false, false, false), idle), Some(Duration::from_millis(2005)));
        // Past HIDE_AFTER but not yet hidden: check again in 5 ms.
        assert_eq!(hide_in(true, false, Duration::from_secs(4)), Some(Duration::from_millis(5)));
        // Bar hidden already: nothing to wait for.
        assert_eq!(hide_in(false, false, idle), None);
    }

    #[test]
    fn bar_title_text() {
        assert_eq!(BarTitle::default().text(), "");
        assert_eq!(BarTitle::movie("Sintel").text(), "Sintel");
        let ep = BarTitle { title: Some("影集".into()), season: Some(1), episode: Some(3), episode_title: Some("集名".into()) };
        assert_eq!(ep.text(), "影集　第 1 季第 3 集　集名");
        let no_name = BarTitle { episode_title: Some(" ".into()), ..ep.clone() };
        assert_eq!(no_name.text(), "影集　第 1 季第 3 集");
        assert_eq!(BarTitle { title: None, season: None, ..ep }.text(), "第 3 集　集名");
    }
}
