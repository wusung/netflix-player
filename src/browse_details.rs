//! Details page over the page it came from, play label, episode list (UX-DETAILS, REQ-UX-010,
//! 011, 013).
//!
//! - Over the page it was opened from (REQ-UX-010): the home page (or the search page) is drawn
//!   as it is, under a dark layer, and takes no input. The details page is a panel on top. The
//!   page under it keeps its state (focus, scroll, search text and results). `Esc`, 關閉, a click
//!   on the dark layer or 返回 go back to it. After a play the details page is still open.
//! - Play button (REQ-UX-011). Movie: "繼續播放" when the play starts at the bookmark
//!   (`playreport::start_position_s` > 0), else "播放". Show: the episode of `pick_episode` with
//!   its season and number, for example "繼續播放 第 1 季第 3 集". It is picked once, when the
//!   details and the episodes are loaded (`Model::settle_pick`); the episode focus goes to it,
//!   so `Enter` plays it too. No bookmark data (Disney+): "播放 第 1 季第 1 集".
//! - Episodes (REQ-UX-013): still, number, title, runtime and synopsis; a progress bar in the
//!   neutral colours when it has a bookmark. The stills load as the posters do (`Art`). The
//!   seasons are a drop-down list, not shown for one season. `←` `→` still switch the season
//!   (REQ-BRW-021).
//! - 我的清單 button (UX-MYLIST, REQ-UX-007): right of the play button, "加入我的清單" or "移除"
//!   (`browse_home::ListButton`), only for a service with a my list. `Tab` moves the keyboard
//!   focus between the two buttons (a ring on the focused one), `Enter` presses the focused one.
//! - 預告及更多資訊 (UX-TRAILER-BTN, REQ-UX-072): when the details have a trailer id, a section
//!   with one item (a 242x137 thumbnail and its title) under the synopsis of a movie, or under the
//!   episode list of a show. A click, or `Tab` to it and `Enter`, plays the trailer
//!   (`Model::trailer_press`, `crate::trailer`). No trailer id: no section, no space.
//! - Neutral colours and text only (REQ-UX-050).

use crate::browse::{error_box, status, DetailsState, Load, Model};
use crate::browse_home::ListButton;
use crate::catalog::{Episode, Image, Kind};
use crate::playreport::start_position_s;
use crate::service::TitleKey;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::time::Instant;

// Style constants (colours, font sizes, margins, radii, sizes) live in `theme::detail`.
use crate::theme::detail::{
    ACCENT, BACKDROP_TINT, DIM, EP_BG, EP_BG_FOCUSED, EP_H, FONT_EP_LEN, FONT_EP_NUM, FONT_EP_SYNOPSIS, FONT_EP_TITLE, FONT_HEADING, FONT_KEYS, FONT_META, FONT_PLAY, FONT_SEASON, FONT_STATUS,
    FONT_SYNOPSIS, FONT_TITLE, FONT_TRAILER_HEADING, FONT_TRAILER_TITLE, HEADER_BG, HEADER_H, HEADER_SHADE, LIST_GAP, MARGIN, PANEL_BG, PANEL_W, RADIUS_BUTTON_FOCUS, RADIUS_EP, RADIUS_HEADER,
    RADIUS_PANEL, RADIUS_STILL, SCRIM, STILL_BG, STILL_H, STILL_W, TRACK, TRAILER_GAP, TRAILER_H, TRAILER_HEADING_H, TRAILER_SECTION_H, TRAILER_TITLE_GAP, TRAILER_TITLE_H, TRAILER_W,
};

/// The episode of the play button (REQ-UX-011), from the episodes of one season.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EpPick {
    /// Episode `index` of the list. `resume`: the play starts at its bookmark.
    At { index: usize, resume: bool },
    /// The first episode of the next season: the last episode of the list is watched.
    NextSeason,
}

/// The play button's episode of a show, kept on the details page (`DetailsState::pick`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    /// Season index (`DetailsState::seasons`) and episode index in that season.
    pub season: usize,
    pub index: usize,
    /// Season and episode numbers for the label.
    pub season_no: u32,
    pub number: u32,
    pub resume: bool,
}

/// The play starts at the bookmark (REQ-BRW-023 rule).
fn resumes(e: &Episode) -> bool {
    start_position_s(e.bookmark_s, e.credits_offset_s, e.runtime_s) > 0
}

/// Watched: a bookmark, and the play starts from 0 (at or after the credits).
pub fn watched(e: &Episode) -> bool {
    e.bookmark_s.is_some_and(|b| b > 0) && !resumes(e)
}

/// **[不確定]** The episode the play button plays (REQ-UX-011), from the loaded episodes of one
/// season. Rule: the service's current episode (`current`, Netflix Falcor `current`) when it is
/// in the list, else the last episode with a bookmark. When that one is watched, the episode
/// after it (the next season after the last one). No such episode: the first one. None: no
/// episodes. The rule is not checked against a real account yet (qa).
pub fn pick_episode(eps: &[Episode], current: Option<&str>) -> Option<EpPick> {
    if eps.is_empty() {
        return None;
    }
    let found = current.and_then(|c| eps.iter().position(|e| e.id == c)).or_else(|| eps.iter().rposition(|e| e.bookmark_s.is_some_and(|b| b > 0)));
    let Some(i) = found else { return Some(EpPick::At { index: 0, resume: false }) };
    let i = if watched(&eps[i]) { i + 1 } else { i };
    Some(match eps.get(i) {
        Some(e) => EpPick::At { index: i, resume: resumes(e) },
        None => EpPick::NextSeason,
    })
}

/// Text of the play button: "播放" or "繼續播放", and for an episode its season and number.
pub fn play_label(resume: bool, episode: Option<(u32, u32)>) -> String {
    let verb = if resume { "繼續播放" } else { "播放" };
    match episode {
        Some((s, n)) => format!("{verb} 第 {s} 季第 {n} 集"),
        None => verb.to_string(),
    }
}

/// The play button of `d`: its text, and whether it can play now (a show waits for its pick).
pub fn button(d: &DetailsState) -> (String, bool) {
    if d.item.kind != Kind::Show {
        return (play_label(d.movie_start_s() > 0, None), true);
    }
    match d.pick {
        Some(p) => (play_label(p.resume, Some((p.season_no, p.number))), true),
        None => (play_label(false, None), false),
    }
}

/// The season drop-down list is shown (REQ-UX-013): more than one season.
pub fn season_menu(d: &DetailsState) -> bool {
    d.seasons.len() > 1
}

/// Name of a season.
pub fn season_name(s: &crate::catalog::Season) -> String {
    if s.short_name.is_empty() { format!("第 {} 季", s.number) } else { s.short_name.clone() }
}

// ---------------------------------------------------------------------------------------------
// Page state (no egui: unit tested)

impl Model {
    /// The play button's episode of a show (REQ-UX-011), once the details and the episodes of
    /// the shown season are loaded. The first time only, the page may switch to another season
    /// first: the season of the service's current episode, or the next season when the last
    /// episode of this one is watched. The pick is made when that season is loaded. The episode
    /// focus goes to the pick, so `Enter` plays it.
    pub(crate) fn settle_pick(&mut self, now: Instant) {
        let Some(d) = self.details.as_mut() else { return };
        if d.item.kind != Kind::Show || d.pick.is_some() || d.load != Load::Ready || d.ep_load != Some(Load::Ready) {
            return;
        }
        let current = d.data.as_ref().and_then(|x| x.current_episode.clone());
        let found = pick_episode(&d.episodes, current.as_ref().map(|c| c.id.as_str()));
        if std::mem::take(&mut d.auto_season) {
            let to = current
                .as_ref()
                .and_then(|c| c.season)
                .and_then(|n| d.seasons.iter().position(|s| s.number == n))
                .filter(|&si| si != d.season && !d.episodes.iter().any(|e| Some(&e.id) == current.as_ref().map(|c| &c.id)))
                .map(|si| (si, "current episode"))
                .or_else(|| (found == Some(EpPick::NextSeason) && d.season + 1 < d.seasons.len()).then_some((d.season + 1, "next season")));
            if let Some((si, why)) = to {
                self.log(now, format!("play pick: season index={si} ({why})"));
                self.select_season(si, now);
                return;
            }
        }
        let pick = match found {
            Some(EpPick::At { index, resume }) => {
                let e = &d.episodes[index];
                Pick { season: d.season, index, season_no: d.seasons.get(d.season).map_or(e.season, |s| s.number), number: e.number, resume }
            }
            Some(EpPick::NextSeason) => match d.seasons.get(d.season + 1) {
                Some(s) => Pick { season: d.season + 1, index: 0, season_no: s.number, number: 1, resume: false },
                // The last episode of the show is watched: it again, from 0.
                None => {
                    let index = d.episodes.len() - 1;
                    let e = &d.episodes[index];
                    Pick { season: d.season, index, season_no: d.seasons.get(d.season).map_or(e.season, |s| s.number), number: e.number, resume: false }
                }
            },
            None => return,
        };
        d.pick = Some(pick);
        if pick.season == d.season {
            d.ep_focus = pick.index;
            d.show_focus();
        }
        let id = d.episodes.get(pick.index).filter(|_| pick.season == d.season).map_or("-".to_string(), |e| e.id.clone());
        let line = format!("play pick season={} episode={} id={id} resume={}", pick.season_no, pick.number, pick.resume);
        self.log(now, line);
    }

    /// The play button: the movie, or the pick of the show. The pick in another season than
    /// the one shown: that season loads first, then the pick plays (as the next season of
    /// UX-NEXT does).
    pub fn play_button(&mut self, now: Instant) {
        let Some(d) = self.details.as_ref() else { return };
        if d.item.kind != Kind::Show {
            self.request_play(None, now);
            return;
        }
        let Some(p) = d.pick else {
            self.log(now, "play: no episode to play yet");
            return;
        };
        if p.season == d.season {
            self.request_play(Some(p.index), now);
        } else {
            self.log(now, format!("play button: season index={} first", p.season));
            self.select_season(p.season, now);
            self.play_first = Some((p.season, p.index, 0));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing

/// What the user did on the details page in this frame.
enum Hit {
    Close,
    Retry,
    Play,
    List,
    Season(usize),
    Episode(usize),
    Trailer,
}

/// The 16:9 `uv` that covers `r` (cut at the top and bottom, or at the sides).
fn cover_uv(r: Rect) -> Rect {
    let (ra, ia) = (r.width() / r.height().max(1.0), 16.0 / 9.0);
    if ra > ia {
        let h = ia / ra;
        Rect::from_min_max(Pos2::new(0.0, (1.0 - h) / 2.0), Pos2::new(1.0, (1.0 + h) / 2.0))
    } else {
        let w = ra / ia;
        Rect::from_min_max(Pos2::new((1.0 - w) / 2.0, 0.0), Pos2::new((1.0 + w) / 2.0, 1.0))
    }
}

fn layer_id() -> egui::Id {
    egui::Id::unique("details-layer")
}

fn panel_id() -> egui::Id {
    egui::Id::unique("details-panel")
}

/// The dark layer and the panel of the details page take clicks only so the page under them
/// gets none: no hand pointer on them (REQ-UX-065, `App::cursor`).
pub fn no_hand(id: egui::Id) -> bool {
    id == layer_id() || id == panel_id()
}

/// The 我的清單 button of a drawn details page, for the `NFVIEW_UI_LAYOUT` line.
pub struct ListShown {
    pub rect: Rect,
    pub button: ListButton,
    pub focused: bool,
}

/// The episode list and drags (UX-FLICK-SCROLL): `clicks` false drops the clicks of this frame
/// (a drag ended, or the press stopped a fling); `list` is set to the episode list's rectangle.
pub struct EpDrag {
    pub clicks: bool,
    pub list: Option<Rect>,
    /// Set to the trailer item's rectangle when it is drawn (UX-TRAILER-BTN, the layout line).
    pub trailer: Option<Rect>,
}

/// The "預告及更多資訊" section from `top` (UX-TRAILER-BTN): heading, then one item, a
/// thumbnail (no image: the placeholder with a play mark) and its title. `focused`: the
/// keyboard focus ring. Returns the item's rectangle and whether it was clicked.
fn draw_trailer(ui: &mut egui::Ui, left: f32, top: f32, focused: bool) -> (Rect, bool) {
    let p = ui.painter().clone();
    let y = top + TRAILER_GAP;
    p.text(Pos2::new(left, y + TRAILER_HEADING_H / 2.0), Align2::LEFT_CENTER, "預告及更多資訊", FontId::proportional(FONT_TRAILER_HEADING), Color32::WHITE);
    let thumb = Rect::from_min_size(Pos2::new(left, y + TRAILER_HEADING_H + TRAILER_GAP), Vec2::new(TRAILER_W, TRAILER_H));
    let item = Rect::from_min_max(thumb.min, Pos2::new(thumb.right(), thumb.bottom() + TRAILER_TITLE_GAP + TRAILER_TITLE_H));
    let clicked = ui.interact(item, egui::Id::unique("details-trailer"), Sense::click()).clicked();
    p.rect_filled(thumb, RADIUS_STILL, STILL_BG);
    // A play mark in the middle (neutral colours, no logo).
    let c = thumb.center();
    p.add(egui::Shape::convex_polygon(vec![Pos2::new(c.x - 12.0, c.y - 16.0), Pos2::new(c.x + 16.0, c.y), Pos2::new(c.x - 12.0, c.y + 16.0)], Color32::WHITE, Stroke::NONE));
    p.text(Pos2::new(left, thumb.bottom() + TRAILER_TITLE_GAP), Align2::LEFT_TOP, "預告片", FontId::proportional(FONT_TRAILER_TITLE), Color32::WHITE);
    if focused {
        p.rect_stroke(item.expand(4.0), RADIUS_BUTTON_FOCUS, Stroke::new(2.0, ACCENT), StrokeKind::Outside);
    }
    (item, clicked)
}

/// The details page as a panel over the page under it (drawn before, in `area`). `tex`: the
/// texture of an image of a title or an episode (the poster loader of `browse.rs`). Returns the
/// 我的清單 button when it is drawn.
/// `ep_pos`: the animated first episode line (UX-SMOOTH-SCROLL, `DetailsState::ep_top` is the
/// target).
pub fn draw_details(ui: &mut egui::Ui, area: Rect, m: &mut Model, tex: &mut dyn FnMut(&egui::Context, &TitleKey, &Image) -> Option<egui::TextureId>, ep_pos: f32, drag: &mut EpDrag, now: Instant) -> Option<ListShown> {
    let list = m.details.as_ref().and_then(|d| m.list_button(&d.key));
    let mut shown = None;
    let d = m.details.as_ref()?;
    // The dark layer: a click on it closes the page. The panel takes the clicks on it.
    let mut hit = None;
    ui.painter().rect_filled(area, 0.0, SCRIM);
    if ui.interact(area, layer_id(), Sense::click()).clicked() {
        hit = Some(Hit::Close);
    }
    let w = (area.width() - 2.0 * MARGIN).clamp(320.0, PANEL_W);
    let panel = Rect::from_min_max(Pos2::new(area.center().x - w / 2.0, area.top() + 12.0), Pos2::new(area.center().x + w / 2.0, area.bottom()));
    ui.interact(panel, panel_id(), Sense::click());
    let p = ui.painter_at(panel);
    p.rect_filled(panel, RADIUS_PANEL, PANEL_BG);

    // Header: backdrop, title, play button, close button.
    let header = Rect::from_min_size(panel.min, Vec2::new(panel.width(), HEADER_H));
    match d.data.as_ref().and_then(|x| x.backdrop.as_ref()).and_then(|bd| tex(ui.ctx(), &d.key, bd)) {
        Some(t) => p.image(t, header, cover_uv(header), BACKDROP_TINT),
        None => p.rect_filled(header, RADIUS_HEADER, HEADER_BG),
    };
    let bottom = Rect::from_min_max(Pos2::new(header.left(), header.bottom() - 90.0), header.max);
    p.rect_filled(bottom, 0.0, HEADER_SHADE);
    let left = panel.left() + MARGIN;
    let wrap = (panel.width() - 2.0 * MARGIN).max(200.0);
    let title = d.data.as_ref().map_or(d.item.title.clone(), |x| x.title.clone());
    let by = header.bottom() - 56.0;
    let g = p.layout(title, FontId::proportional(FONT_TITLE), Color32::WHITE, wrap);
    p.galley(Pos2::new(left, by - 12.0 - g.size().y), g, Color32::WHITE);
    if d.load == Load::Ready {
        let (label, can) = button(d);
        let width = |label: &str| (label.chars().count() as f32 * 18.0 + 40.0).max(120.0);
        let b = Rect::from_min_size(Pos2::new(left, by), Vec2::new(width(&label), 40.0));
        if ui.put(b, egui::Button::new(egui::RichText::new(label).size(FONT_PLAY))).clicked() && can {
            hit = Some(Hit::Play);
        }
        let mut right = b.right();
        if let Some(lb) = list {
            let r = Rect::from_min_size(Pos2::new(b.right() + LIST_GAP, by), Vec2::new(width(lb.label()), 40.0));
            if ui.put(r, egui::Button::new(egui::RichText::new(lb.label()).size(FONT_PLAY))).clicked() {
                hit = Some(Hit::List);
            }
            // The keyboard focus (`Tab`): a ring on the play button or on this one (none here
            // while the trailer item has it).
            let ring = if d.list_focus { Some(r) } else { (!d.trailer_focus).then_some(b) };
            if let Some(ring) = ring {
                ui.painter().rect_stroke(ring, RADIUS_BUTTON_FOCUS, Stroke::new(2.0, ACCENT), StrokeKind::Outside);
            }
            shown = Some(ListShown { rect: r, button: lb, focused: d.list_focus });
            right = r.right();
        }
        let keys = match d.item.kind {
            Kind::Show if season_menu(d) => "Enter：播放選取的集　↑↓：選集　←→：換季　Esc：關閉",
            Kind::Show => "Enter：播放選取的集　↑↓：選集　Esc：關閉",
            _ => "Enter：播放　Esc：關閉",
        };
        let keys = match list {
            // `Enter` presses the 我的清單 button while it has the focus.
            Some(lb) if d.list_focus => format!("Tab：換按鈕　Enter：{}　Esc：關閉", lb.label()),
            Some(_) => format!("Tab：換按鈕　{keys}"),
            None => keys.to_string(),
        };
        p.text(Pos2::new(right + 16.0, b.center().y), Align2::LEFT_CENTER, keys, FontId::proportional(FONT_KEYS), DIM);
    }
    let close = Rect::from_min_size(Pos2::new(header.right() - 96.0, header.top() + 12.0), Vec2::new(84.0, 32.0));
    if ui.put(close, egui::Button::new("關閉 Esc")).clicked() {
        hit = Some(Hit::Close);
    }

    let body = Rect::from_min_max(Pos2::new(panel.left(), header.bottom()), panel.max);
    let mut y = body.top() + 14.0;
    match &d.load {
        Load::Failed(msg) => {
            if error_box(ui, body, msg) {
                hit = Some(Hit::Retry);
            }
            return apply(m, hit, None, now, shown);
        }
        Load::Loading => {
            status(ui, body, "載入中…");
            return apply(m, hit, None, now, shown);
        }
        Load::Ready => {}
    }
    let Some(x) = d.data.as_ref() else { return apply(m, hit, None, now, shown) };
    let mut meta = Vec::new();
    if let Some(yr) = x.year {
        meta.push(yr.to_string());
    }
    if let Some(r) = &x.maturity {
        meta.push(r.clone());
    }
    if let Some(r) = x.runtime_s {
        meta.push(format!("{} 分鐘", r.div_ceil(60)));
    }
    if let Some(n) = x.season_count {
        meta.push(format!("{n} 季"));
    }
    let g = p.layout_no_wrap(meta.join("  ·  "), FontId::proportional(FONT_META), DIM);
    p.galley(Pos2::new(left, y), g.clone(), DIM);
    y += g.size().y + 8.0;
    let mut job = egui::text::LayoutJob::simple(x.synopsis.clone(), FontId::proportional(FONT_SYNOPSIS), Color32::WHITE, wrap);
    job.wrap.max_rows = 3;
    let g = ui.fonts_mut(|f| f.layout_job(job));
    p.galley(Pos2::new(left, y), g.clone(), Color32::WHITE);
    y += g.size().y + 16.0;
    let trailer = x.trailer_id.is_some();
    if d.item.kind != Kind::Show {
        if trailer {
            let (r, clicked) = draw_trailer(ui, left, y - 16.0, d.trailer_focus);
            drag.trailer = Some(r);
            if clicked {
                hit = Some(Hit::Trailer);
            }
        }
        return apply(m, hit, None, now, shown);
    }

    // Episodes: heading, season drop-down list, then the list.
    p.text(Pos2::new(left, y + 16.0), Align2::LEFT_CENTER, "選集", FontId::proportional(FONT_HEADING), Color32::WHITE);
    match &d.seasons_load {
        Some(Load::Loading) => {
            p.text(Pos2::new(left + 64.0, y + 16.0), Align2::LEFT_CENTER, "載入季清單…", FontId::proportional(FONT_STATUS), DIM);
        }
        Some(Load::Failed(msg)) => {
            if error_box(ui, Rect::from_min_max(Pos2::new(body.left(), y), body.max), msg) {
                hit = Some(Hit::Retry);
            }
            return apply(m, hit, None, now, shown);
        }
        _ if season_menu(d) => {
            let r = Rect::from_min_size(Pos2::new(panel.right() - MARGIN - 200.0, y), Vec2::new(200.0, 32.0));
            let cur = d.seasons.get(d.season).map(season_name).unwrap_or_default();
            ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                egui::ComboBox::from_id_salt("details-season").width(200.0).selected_text(egui::RichText::new(cur).size(FONT_SEASON)).show_ui(ui, |ui| {
                    for (i, s) in d.seasons.iter().enumerate() {
                        if ui.selectable_label(i == d.season, egui::RichText::new(season_name(s)).size(FONT_SEASON)).clicked() {
                            hit = Some(Hit::Season(i));
                        }
                    }
                });
            });
        }
        _ => {}
    }
    y += 44.0;
    // The trailer section under the list (REQ-UX-072): the list ends above it.
    let below = if trailer { TRAILER_SECTION_H } else { 0.0 };
    let list = Rect::from_min_max(Pos2::new(left, y), Pos2::new(panel.right() - MARGIN, (panel.bottom() - 8.0 - below).max(y + EP_H)));
    if trailer {
        let (r, clicked) = draw_trailer(ui, left, list.bottom(), d.trailer_focus);
        drag.trailer = Some(r);
        if clicked {
            hit = Some(Hit::Trailer);
        }
    }
    let vis = ((list.height() / EP_H) as usize).max(1);
    match &d.ep_load {
        Some(Load::Loading) => {
            p.text(list.left_top(), Align2::LEFT_TOP, "載入集數…", FontId::proportional(FONT_STATUS), DIM);
        }
        Some(Load::Failed(msg)) => {
            if error_box(ui, list, msg) {
                hit = Some(Hit::Retry);
            }
            return apply(m, hit, Some(vis), now, shown);
        }
        _ => {
            drag.list = Some(list);
            let lp = ui.painter_at(list);
            // While it moves, the first line is cut at the list top and one more line fills
            // the bottom (cut at the list bottom).
            let first = ep_pos.max(0.0).floor() as usize;
            let off = (ep_pos.max(0.0) - first as f32) * EP_H;
            for (vi, i) in (first..d.episodes.len()).enumerate().take(vis + usize::from(off > 0.0)) {
                let e = &d.episodes[i];
                let r = Rect::from_min_size(Pos2::new(list.left(), list.top() + vi as f32 * EP_H - off), Vec2::new(list.width(), EP_H - 6.0));
                if ui.interact(r.intersect(list), egui::Id::unique(("episode", i)), Sense::click()).clicked() {
                    hit = Some(Hit::Episode(i));
                }
                let focused = i == d.ep_focus;
                lp.rect_filled(r, RADIUS_EP, if focused { EP_BG_FOCUSED } else { EP_BG });
                if focused {
                    lp.rect_stroke(r, RADIUS_EP, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
                }
                lp.text(Pos2::new(r.left() + 22.0, r.center().y), Align2::CENTER_CENTER, e.number.to_string(), FontId::proportional(FONT_EP_NUM), DIM);
                let still = Rect::from_min_size(Pos2::new(r.left() + 44.0, r.center().y - STILL_H / 2.0), Vec2::new(STILL_W, STILL_H));
                let key = TitleKey::new(d.key.service, e.id.clone());
                match e.still.as_ref().and_then(|img| tex(ui.ctx(), &key, img)) {
                    Some(t) => lp.image(t, still, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE),
                    None => lp.rect_filled(still, RADIUS_STILL, STILL_BG),
                };
                // Progress (neutral colours), at the bottom of the still.
                if let (Some(b), Some(rt)) = (e.bookmark_s.filter(|&b| b > 0), e.runtime_s.filter(|&r| r > 0)) {
                    let f = if watched(e) { 1.0 } else { (b as f32 / rt as f32).clamp(0.0, 1.0) };
                    let track = Rect::from_min_size(Pos2::new(still.left(), still.bottom() - 5.0), Vec2::new(still.width(), 5.0));
                    lp.rect_filled(track, 0.0, TRACK);
                    lp.rect_filled(Rect::from_min_size(track.min, Vec2::new(track.width() * f, track.height())), 0.0, ACCENT);
                }
                let tx = still.right() + 14.0;
                let tw = (r.right() - 12.0 - tx).max(80.0);
                let len = e.runtime_s.map_or(String::new(), |s| format!("{} 分鐘", s.div_ceil(60)));
                let lg = lp.layout_no_wrap(len, FontId::proportional(FONT_EP_LEN), DIM);
                let top = r.top() + 8.0;
                lp.galley(Pos2::new(r.right() - 12.0 - lg.size().x, top), lg.clone(), DIM);
                let mut tj = egui::text::LayoutJob::simple_singleline(e.title.clone(), FontId::proportional(FONT_EP_TITLE), Color32::WHITE);
                tj.wrap = egui::text::TextWrapping::truncate_at_width((tw - lg.size().x - 12.0).max(40.0));
                let tg = ui.fonts_mut(|f| f.layout_job(tj));
                lp.galley(Pos2::new(tx, top), tg.clone(), Color32::WHITE);
                if let Some(s) = e.synopsis.as_deref().filter(|s| !s.is_empty()) {
                    let mut sj = egui::text::LayoutJob::simple(s.to_string(), FontId::proportional(FONT_EP_SYNOPSIS), DIM, tw);
                    sj.wrap.max_rows = 2;
                    let sg = ui.fonts_mut(|f| f.layout_job(sj));
                    lp.galley(Pos2::new(tx, top + tg.size().y + 6.0), sg, DIM);
                }
            }
        }
    }
    apply(m, hit.filter(|_| drag.clicks), Some(vis), now, shown)
}

/// Act on `hit` after the drawing; `vis`: the episode lines that fit. Returns `shown`.
fn apply(m: &mut Model, hit: Option<Hit>, vis: Option<usize>, now: Instant, shown: Option<ListShown>) -> Option<ListShown> {
    if let (Some(v), Some(d)) = (vis, m.details.as_mut()) {
        d.ep_vis = v;
    }
    match hit {
        Some(Hit::Close) => m.back(now),
        Some(Hit::Retry) => m.retry("click", now),
        Some(Hit::Play) => m.play_button(now),
        Some(Hit::List) => m.details_list_press(now),
        Some(Hit::Season(i)) => {
            if m.details.as_ref().is_some_and(|d| d.season != i) {
                m.select_season(i, now);
            }
        }
        Some(Hit::Episode(i)) => m.request_play(Some(i), now),
        Some(Hit::Trailer) => m.trailer_press(now),
        None => {}
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browse::{run_job, Dir, Done, FakeSource, PageKind, Source};
    use crate::catalog::TitleRef;
    use crate::service::ServiceId;
    use std::path::PathBuf;
    use std::time::Duration;

    fn fixtures() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/browse")
    }

    fn no_delay(mut f: FakeSource) -> FakeSource {
        f.delay = Duration::ZERO;
        f.fail.clear();
        f
    }

    fn fake() -> FakeSource {
        no_delay(FakeSource::load(&fixtures()).unwrap())
    }

    fn settle(m: &mut Model, src: &dyn Source, now: Instant) {
        while !m.out.is_empty() {
            for (job, pgen) in std::mem::take(&mut m.out) {
                let reply = run_job(src, &job);
                m.apply(Done { job, pgen, reply }, now);
            }
        }
    }

    fn ready(src: &dyn Source, service: ServiceId) -> (Model, Instant) {
        let t = Instant::now();
        let mut m = Model::new(&[service], t);
        m.home.vis_cols = 5;
        m.home.view_h = crate::browse::VIEW_H;
        settle(&mut m, src, t);
        (m, t)
    }

    fn ep(id: &str, bookmark: Option<u32>) -> Episode {
        Episode { id: id.into(), season: 1, number: 1, title: String::new(), runtime_s: Some(2700), bookmark_s: bookmark, credits_offset_s: Some(2580), intro_s: None, still: None, synopsis: None }
    }

    /// The test title `id` of `titles-ux-details.json`, found by search.
    fn test_title(f: &FakeSource, id: &str) -> TitleRef {
        f.search("詳細頁", 0).unwrap().items.into_iter().find(|t| t.id == id).unwrap()
    }

    /// Open `id` and load everything: the button text and whether it can play.
    fn open(m: &mut Model, f: &FakeSource, id: &str, t: Instant) -> (String, bool) {
        m.open_details(ServiceId::Netflix, test_title(f, id), t);
        settle(m, f, t);
        button(m.details.as_ref().unwrap())
    }

    #[test]
    fn pick_rule() {
        const W: u32 = 2650; // watched: runtime 2700, credits 2580
        assert_eq!(pick_episode(&[], None), None);
        let none = [ep("1", None), ep("2", Some(0)), ep("3", None)];
        assert_eq!(pick_episode(&none, None), Some(EpPick::At { index: 0, resume: false }), "no progress: the first");
        // The last episode with a bookmark, in progress: resume it.
        let eps = [ep("1", Some(W)), ep("2", Some(100)), ep("3", Some(900)), ep("4", None)];
        assert_eq!(pick_episode(&eps, None), Some(EpPick::At { index: 2, resume: true }));
        // Watched: the next one.
        let eps = [ep("1", Some(W)), ep("2", Some(W)), ep("3", None)];
        assert_eq!(pick_episode(&eps, None), Some(EpPick::At { index: 2, resume: false }));
        assert!(watched(&eps[0]) && !watched(&eps[2]) && !watched(&ep("x", Some(2534))) && watched(&ep("x", Some(2535))));
        // The last one watched: the next season.
        let eps = [ep("1", Some(W)), ep("2", Some(W))];
        assert_eq!(pick_episode(&eps, None), Some(EpPick::NextSeason));
        // The service's current episode wins over the bookmarks; watched: the next one.
        let eps = [ep("1", Some(W)), ep("2", None), ep("3", Some(600))];
        assert_eq!(pick_episode(&eps, Some("2")), Some(EpPick::At { index: 1, resume: false }));
        assert_eq!(pick_episode(&eps, Some("1")), Some(EpPick::At { index: 1, resume: false }));
        assert_eq!(pick_episode(&eps, Some("not-here")), Some(EpPick::At { index: 2, resume: true }));
        // No progress data (Disney+: all None): the first episode, no error.
        let eps: Vec<Episode> = (1..4).map(|i| Episode { bookmark_s: None, credits_offset_s: None, ..ep(&i.to_string(), None) }).collect();
        assert_eq!(pick_episode(&eps, None), Some(EpPick::At { index: 0, resume: false }));
    }

    #[test]
    fn labels() {
        assert_eq!(play_label(false, None), "播放");
        assert_eq!(play_label(true, None), "繼續播放");
        assert_eq!(play_label(true, Some((1, 3))), "繼續播放 第 1 季第 3 集");
        assert_eq!(play_label(false, Some((2, 1))), "播放 第 2 季第 1 集");
    }

    /// REQ-UX-011 with the 3 fixtures of the requirement, and the play of the show's button.
    #[test]
    fn button_text_and_play() {
        let f = fake();
        let (mut m, t) = ready(&f, ServiceId::Netflix);
        assert_eq!(open(&mut m, &f, "89201", t), ("播放".to_string(), true));
        m.enter(t);
        assert_eq!(m.play.take().map(|p| p.id.id), Some("89201".to_string()));
        m.back(t);
        assert_eq!(open(&mut m, &f, "89202", t).0, "繼續播放");
        // Watched movie: from 0, so "播放".
        m.details.as_mut().unwrap().data.as_mut().unwrap().bookmark_s = Some(5200);
        assert_eq!(button(m.details.as_ref().unwrap()).0, "播放");
        m.back(t);
        assert_eq!(open(&mut m, &f, "89203", t), ("繼續播放 第 1 季第 3 集".to_string(), true));
        let d = m.details.as_ref().unwrap();
        assert_eq!((d.season, d.ep_focus), (0, 2), "the focus on the pick");
        assert!(m.logs.iter().any(|l| l.contains("play pick season=1 episode=3 id=89203103 resume=true")));
        // Enter and the button play episode 3.
        m.enter(t);
        assert_eq!(m.play.take().map(|p| p.id.id), Some("89203103".to_string()));
        m.move_focus(Dir::Down, t);
        m.play_button(t);
        assert_eq!(m.play.take().map(|p| p.id.id), Some("89203103".to_string()));
        // The button from another season: that season loads first, then the pick plays.
        m.move_focus(Dir::Right, t);
        settle(&mut m, &f, t);
        assert_eq!(m.details.as_ref().unwrap().season, 1);
        assert_eq!(button(m.details.as_ref().unwrap()).0, "繼續播放 第 1 季第 3 集", "the pick stays");
        m.play_button(t);
        assert_eq!(m.play, None);
        settle(&mut m, &f, t);
        assert_eq!((m.details.as_ref().unwrap().season, m.play.take().map(|p| p.id.id)), (0, Some("89203103".to_string())));
    }

    /// The service's current episode in season 2 (Falcor `current`): the page shows season 2.
    #[test]
    fn current_episode_season() {
        let f = fake();
        let (mut m, t) = ready(&f, ServiceId::Netflix);
        assert_eq!(open(&mut m, &f, "89205", t).0, "繼續播放 第 2 季第 2 集");
        let d = m.details.as_ref().unwrap();
        assert_eq!((d.season, d.ep_focus, d.episodes[d.ep_focus].id.as_str()), (1, 1, "89205202"));
        // Details after the seasons: the page switches once, then picks.
        let item = test_title(&f, "89205");
        m.back(t);
        m.open_details(ServiceId::Netflix, item, t);
        let mut jobs = std::mem::take(&mut m.out);
        jobs.reverse(); // seasons first, details last
        for (job, pgen) in jobs {
            let reply = run_job(&f, &job);
            m.apply(Done { job, pgen, reply }, t);
        }
        settle(&mut m, &f, t);
        assert_eq!(button(m.details.as_ref().unwrap()).0, "繼續播放 第 2 季第 2 集");
        // All of season 1 watched, no current: the next season's first episode.
        let mut d = m.details.take().unwrap();
        d.data.as_mut().unwrap().current_episode = None;
        d.pick = None;
        d.auto_season = true;
        d.season = 0;
        d.episodes = f.episodes("89351", 0).unwrap().items;
        m.details = Some(d);
        m.stack.push(PageKind::Details);
        m.settle_pick(t);
        settle(&mut m, &f, t);
        let d = m.details.as_ref().unwrap();
        assert_eq!((d.season, button(d).0.as_str()), (1, "繼續播放 第 2 季第 2 集"), "season 2: its own bookmark");
    }

    /// REQ-UX-013: the season list only with 2 seasons or more; still and synopsis per episode.
    #[test]
    fn season_menu_and_episodes() {
        let f = fake();
        let (mut m, t) = ready(&f, ServiceId::Netflix);
        open(&mut m, &f, "89203", t);
        let d = m.details.as_ref().unwrap();
        assert!(season_menu(d));
        assert!(d.episodes.iter().all(|e| e.still.is_some() && e.synopsis.as_deref().is_some_and(|s| !s.is_empty())));
        m.back(t);
        assert_eq!(open(&mut m, &f, "89204", t).0, "播放 第 1 季第 1 集");
        assert!(!season_menu(m.details.as_ref().unwrap()));
    }

    /// Disney+ has no progress data: "播放", the first episode, no error.
    #[test]
    fn disney_no_progress() {
        let d = FakeSource::load_disney(&fixtures()).unwrap().unwrap();
        let (mut m, t) = ready(&d, ServiceId::Disney);
        let rows: Vec<TitleRef> = m.home.rows.iter().flat_map(|r| r.row.items.clone()).collect();
        for kind in [Kind::Movie, Kind::Show] {
            let item = rows.iter().find(|i| i.kind == kind).unwrap().clone();
            m.open_details(ServiceId::Disney, item, t);
            settle(&mut m, &d, t);
            let (label, can) = button(m.details.as_ref().unwrap());
            let want = if kind == Kind::Show { "播放 第 1 季第 1 集" } else { "播放" };
            assert_eq!((label.as_str(), can), (want, true));
            m.back(t);
        }
        assert!(!m.logs.iter().any(|l| l.contains("error")), "{:?}", m.logs);
    }

    /// REQ-UX-010: closing the details page (also after a play) keeps the home focus and scroll;
    /// from the search page, back to it with its text and results.
    #[test]
    fn close_keeps_page_under() {
        let f = fake();
        let (mut m, t) = ready(&f, ServiceId::Netflix);
        for _ in 0..5 {
            m.move_focus(Dir::Down, t);
        }
        m.move_focus(Dir::Right, t);
        m.move_focus(Dir::Right, t);
        let before = (m.home.focus, m.home.top, m.home.rows[5].col, m.home.rows[5].left);
        assert_eq!((before.0, before.2), (5, 2));
        assert!(before.1 > 0, "scrolled");
        m.enter(t);
        settle(&mut m, &f, t);
        assert_eq!(m.page(), PageKind::Details);
        m.back(t);
        assert_eq!((m.home.focus, m.home.top, m.home.rows[5].col, m.home.rows[5].left), before);
        assert!(m.logs.iter().any(|l| l.ends_with(&format!("page=home back top={}", before.1))));
        // Play, back from the play: the details page; Esc: the same home place.
        m.enter(t);
        settle(&mut m, &f, t);
        m.enter(t);
        assert!(m.play.take().is_some());
        m.after_play(t);
        settle(&mut m, &f, t);
        assert_eq!(m.page(), PageKind::Details);
        m.back(t);
        assert_eq!((m.page(), m.home.focus, m.home.top, m.home.rows[5].col, m.home.rows[5].left), (PageKind::Home, before.0, before.1, before.2, before.3));
        // From search.
        m.open_search(t);
        m.search_edit("詳細頁".into(), t);
        m.tick(t + crate::browse::DEBOUNCE);
        settle(&mut m, &f, t);
        m.move_focus(Dir::Down, t);
        m.enter(t);
        settle(&mut m, &f, t);
        assert_eq!(m.stack, vec![PageKind::Home, PageKind::Search, PageKind::Details]);
        m.back(t);
        assert_eq!((m.page(), m.search.text.as_str(), m.search.groups[0].results.len(), m.search.focus), (PageKind::Search, "詳細頁", 5, Some((0, 0))));
    }

    /// REQ-BRW-020, REQ-UX-006 (UX-PLAYFLOW): a click or `Enter` on a "continue watching" card
    /// opens its details page, as on the other rows; nothing plays. The play button of that
    /// page plays from the bookmark (REQ-BRW-023).
    #[test]
    fn continue_watching_opens_details() {
        let f = fake();
        let (mut m, t) = ready(&f, ServiceId::Netflix);
        assert_eq!(m.home.rows[0].row.context, "continueWatching");
        // Column 3: a movie with a bookmark of 1140 s on the item.
        let item = m.home.rows[0].row.items[3].clone();
        assert_eq!((item.kind, item.bookmark_s), (Kind::Movie, Some(1140)));
        m.click_home(0, 3, t);
        settle(&mut m, &f, t);
        assert_eq!((m.page(), m.details.as_ref().map(|d| d.item.id.clone())), (PageKind::Details, Some(item.id.clone())), "click");
        assert_eq!(m.play, None, "click: no play");
        m.back(t);
        assert_eq!((m.page(), m.home.focus, m.home.rows[0].col), (PageKind::Home, 0, 3));
        m.enter(t);
        settle(&mut m, &f, t);
        assert_eq!((m.page(), m.details.as_ref().map(|d| d.item.id.clone())), (PageKind::Details, Some(item.id.clone())), "Enter");
        assert_eq!(m.play, None, "Enter: no play");
        assert!(!m.logs.iter().any(|l| l.contains("play start")), "{:?}", m.logs);
        assert_eq!(button(m.details.as_ref().unwrap()), ("繼續播放".to_string(), true));
        m.play_button(t);
        let req = m.play.take().expect("the play button plays");
        assert_eq!((req.id.id.as_str(), m.play_title(&req).start_s), (item.id.as_str(), 1140));
    }

    /// One frame of the details page on a 1280x720 screen, with `events`.
    fn frame(ctx: &egui::Context, m: &mut Model, events: Vec<egui::Event>, t: Instant) {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            let ep = m.details.as_ref().map_or(0.0, |d| d.ep_top as f32);
            draw_details(ui, screen, m, &mut |_, _, _| None, ep, &mut EpDrag { clicks: true, list: None, trailer: None }, t);
        });
        // The first pass uploads the font atlas. No renderer applies it here; epaint's debug
        // assert fails when an unapplied TexturesDelta is dropped.
        out.textures_delta.clear();
    }

    /// A mouse click at `pos`: move, press, release (one frame each).
    fn click(ctx: &egui::Context, m: &mut Model, pos: Pos2, t: Instant) {
        frame(ctx, m, vec![egui::Event::PointerMoved(pos)], t);
        for pressed in [true, false] {
            frame(ctx, m, vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }], t);
        }
    }

    /// REQ-BRW-020, REQ-UX-010 (UX-PLAYFLOW): a click outside the details panel closes the page;
    /// the home focus and scroll are as before. A click on the panel itself does not close it.
    #[test]
    fn click_outside_closes() {
        let f = fake();
        let (mut m, t) = ready(&f, ServiceId::Netflix);
        for _ in 0..5 {
            m.move_focus(Dir::Down, t);
        }
        m.move_focus(Dir::Right, t);
        m.move_focus(Dir::Right, t);
        let before = (m.home.focus, m.home.top, m.home.rows[5].col, m.home.rows[5].left);
        assert!(before.1 > 0, "scrolled");
        m.enter(t);
        settle(&mut m, &f, t);
        assert_eq!(m.page(), PageKind::Details);
        let ctx = egui::Context::default();
        frame(&ctx, &mut m, Vec::new(), t);
        // The panel is 1000 wide, in the middle: x 140 to 1140, from y 12. The empty top of its
        // header: a click on the panel, not on a button or an episode.
        click(&ctx, &mut m, Pos2::new(640.0, 60.0), t);
        assert_eq!(m.page(), PageKind::Details, "a click on the panel keeps the page");
        assert_eq!(m.play, None);
        // Left of the panel: the dark layer.
        click(&ctx, &mut m, Pos2::new(60.0, 400.0), t);
        assert_eq!(m.page(), PageKind::Home, "a click outside closes the page");
        assert_eq!((m.home.focus, m.home.top, m.home.rows[5].col, m.home.rows[5].left), before);
        assert!(m.logs.iter().any(|l| l.ends_with(&format!("page=home back top={}", before.1))));
        assert_eq!(m.play, None);
    }

    /// REQ-UX-007, 051: `Tab` puts the focus on the 我的清單 button, `Enter` presses it (one
    /// request, no play), `Tab` goes back to play. Without a my list `Tab` stays on play.
    #[test]
    fn list_button_keys() {
        let f = fake();
        let (mut m, t) = ready(&f, ServiceId::Netflix);
        let queue: Vec<String> = m.home.rows.iter().filter(|r| r.row.context == crate::browse::LIST_CONTEXT).flat_map(|r| r.row.items.iter().map(|t| t.id.clone())).collect();
        let item = m.home.rows.iter().flat_map(|r| &r.row.items).find(|t| t.kind == crate::catalog::Kind::Movie && !queue.contains(&t.id)).unwrap().clone();
        m.open_details(ServiceId::Netflix, item.clone(), t);
        settle(&mut m, &f, t);
        m.details_tab(t);
        assert!(!m.details.as_ref().unwrap().list_focus, "no my list: the focus stays");
        m.lists.supported.insert(ServiceId::Netflix);
        let key = m.details.as_ref().unwrap().key.clone();
        assert_eq!(m.list_button(&key).map(|b| b.label()), Some(crate::browse_home::LIST_ADD));
        m.details_tab(t);
        assert!(m.details.as_ref().unwrap().list_focus);
        m.enter(t);
        assert!(m.play.is_none());
        assert!(matches!(m.out.as_slice(), [(crate::browse::Job::List { add: true, .. }, _)]), "{:?}", m.out);
        settle(&mut m, &f, t);
        assert_eq!(m.list_button(&key).map(|b| b.label()), Some(crate::browse_home::LIST_REMOVE));
        assert_eq!(m.page(), PageKind::Details);
        m.details_tab(t);
        assert!(!m.details.as_ref().unwrap().list_focus);
        m.enter(t);
        assert!(m.play.is_some(), "Enter on play plays");
    }

}
