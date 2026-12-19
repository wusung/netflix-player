//! Details page over the page it came from, play label, episode list (UX-DETAILS, REQ-UX-010,
//! 011, 013), button row, progress and info lines (UX-DETAIL-FILL, REQ-UX-067, 077 to 079).
//! Layout and values: `docs/design/UX-DETAIL-FILL.md`.
//!
//! - Over the page it was opened from (REQ-UX-010): the home page (or the search page) is drawn
//!   as it is, under a dark layer, and takes no input. The details page is a panel on top. The
//!   page under it keeps its state (focus, scroll, search text and results). `Esc`, 關閉, a click
//!   on the dark layer or 返回 go back to it. After a play the details page is still open.
//! - Play button (REQ-UX-011). Movie: "接續播放" when the play starts at the bookmark
//!   (`playreport::start_position_s` > 0), else "播放". Show: the episode of `pick_episode` with
//!   its season and number, for example "接續播放 第 1 季第 3 集". It is picked once, when the
//!   details and the episodes are loaded (`Model::settle_pick`); the episode focus goes to it,
//!   so `Enter` plays it too. No bookmark data (Disney+): "播放 第 1 季第 1 集".
//! - Button row (REQ-UX-079): play, 我的清單, 評分, left to right. A button the service does not
//!   have is not drawn and the next one moves left (`row_buttons`, `row_rects`). No service has
//!   a rating yet (REQ-UX-008): no 評分 button.
//! - Progress line under the title (REQ-UX-077): the movie's own bookmark, or the current
//!   episode of a show (the card cache `Model::cur`, lead decision 112). None: no line, no space.
//! - Info area, left column (REQ-UX-067, 078): year, kind text, quality mark; rating box and
//!   rating reason; for a show with a current episode "第 N 季第 M 集：集名" and its synopsis,
//!   else the title's synopsis. A part without data is not drawn.
//! - Episodes (REQ-UX-013): heading "集數", the season name at the right (a drop-down list with 2
//!   seasons or more). Each line: still, number, title, runtime and synopsis; a progress bar in
//!   the neutral colours when it has a bookmark. The stills load as the posters do (`Art`).
//!   `←` `→` still switch the season (REQ-BRW-021) while the focus is on play.
//! - 我的清單 button (UX-MYLIST, REQ-UX-007): a round button right of the play button, "+" or a
//!   check (`browse_home::ListButton`), only for a service with a my list. `Tab` moves the
//!   keyboard focus between the buttons (a ring on the focused one); so do `←` `→` on a movie, a
//!   show of one season, or from 我的清單. `Enter` presses the focused one.
//! - Neutral colours and text only (REQ-UX-050).

use crate::browse::{error_box, status, Cur, DetailsState, Dir, Load, Model};
use crate::browse_home::{episode_text, minutes_text, ListButton};
use crate::catalog::{CurrentEp, Details, Episode, Image, Kind};
use crate::playreport::start_position_s;
use crate::service::TitleKey;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::time::Instant;

// Style constants (colours, font sizes, margins, radii, sizes) live in `theme::detail`.
use crate::theme::detail::{
    ACCENT, BACKDROP_TINT, BADGE_PAD, BADGE_RING, BUTTON_GAP, BUTTON_H, COL_GAP, DIM, EP_BG, EP_BG_FOCUSED, EP_H, FACT, FACT_GAP, FACT_LINE_GAP, FONT_BADGE, FONT_EP_HEAD, FONT_EP_LEN, FONT_EP_NUM, FONT_EP_SYNOPSIS, FONT_EP_TITLE, FONT_FACT, FONT_HEADING,
    FONT_KEYS, FONT_PLAY, FONT_PROGRESS, FONT_RIGHT, FONT_SEASON, FONT_STATUS, FONT_SYNOPSIS, FONT_TITLE, HEADER_BG, HEADER_H, HEADER_SHADE, HEADER_SHADE_H, KEYS_GAP, LEFT_COL, MARGIN, PANEL_BG, PANEL_W, PLAY_BG, PLAY_BG_HOVER, PLAY_FG, PLAY_ICON, PLAY_MIN_W, PLAY_PAD,
    PROGRESS_GAP, PROGRESS_H, PROGRESS_TEXT, PROGRESS_TEXT_GAP, PROGRESS_W, RADIUS_BADGE, RADIUS_BUTTON_FOCUS, RADIUS_EP, RADIUS_HEADER, RADIUS_PANEL, RADIUS_STILL, RIGHT_LINE_GAP, ROUND, ROUND_BG, ROUND_BG_HOVER, ROUND_ICON, ROUND_RING, ROW_BOTTOM, SCRIM, STILL_BG, STILL_H, STILL_W, TRACK,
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

/// Text of the play button: "播放" or "接續播放" (the web client's word, REQ-UX-011), and for an
/// episode its season and number.
pub fn play_label(resume: bool, episode: Option<(u32, u32)>) -> String {
    let verb = if resume { "接續播放" } else { "播放" };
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

/// A button of the button row (REQ-UX-079).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowButton {
    Play,
    MyList,
    Rate,
}

impl RowButton {
    fn name(self) -> &'static str {
        match self {
            RowButton::Play => "play",
            RowButton::MyList => "mylist",
            RowButton::Rate => "rate",
        }
    }
}

/// REQ-UX-008: no service has a rating yet, so the row has no 評分 button.
const RATE: bool = false;

/// The buttons of the row, left to right: play, then 我的清單 (`list`) and 評分 (`rate`) when the
/// service has them. The bell and the trailer sound button are not made (REQ-UX-079, 009).
pub fn row_buttons(list: bool, rate: bool) -> Vec<RowButton> {
    let mut v = vec![RowButton::Play];
    if list {
        v.push(RowButton::MyList);
    }
    if rate {
        v.push(RowButton::Rate);
    }
    v
}

/// The rectangles of `buttons` on the row from (`left`, `top`): the play button `play_w` wide and
/// `BUTTON_H` high, the round ones after it, `BUTTON_GAP` apart, centred on the same line. A
/// button that is not in `buttons` takes no space.
pub fn row_rects(left: f32, top: f32, play_w: f32, buttons: &[RowButton]) -> Vec<Rect> {
    let mut x = left;
    buttons
        .iter()
        .map(|b| {
            let r = match b {
                RowButton::Play => Rect::from_min_size(Pos2::new(x, top), Vec2::new(play_w, BUTTON_H)),
                _ => Rect::from_min_size(Pos2::new(x, top + (BUTTON_H - ROUND) / 2.0), Vec2::splat(ROUND)),
            };
            x = r.right() + BUTTON_GAP;
            r
        })
        .collect()
}

/// The button next to `from` on the row (`right`: to the right). The ends stay.
pub fn row_step(buttons: &[RowButton], from: RowButton, right: bool) -> RowButton {
    let i = buttons.iter().position(|b| *b == from).unwrap_or(0);
    let j = if right { (i + 1).min(buttons.len().saturating_sub(1)) } else { i.saturating_sub(1) };
    buttons.get(j).copied().unwrap_or(from)
}

/// The progress line (REQ-UX-077): the watched fraction and "N 分鐘/M 分鐘" (the card format,
/// REQ-UX-006). None without a bookmark above 0 or a length: no line.
pub fn progress_line(bookmark_s: Option<u32>, runtime_s: Option<u32>) -> Option<(f32, String)> {
    crate::browse::watched(bookmark_s.filter(|&b| b > 0), runtime_s).map(|(f, w, t)| (f, minutes_text(w, t)))
}

/// A part of an info line (REQ-UX-078): plain text, or text in a frame (quality mark, rating).
#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    Text(String),
    Badge(String),
}

impl Fact {
    fn name(&self) -> &'static str {
        match self {
            Fact::Text(_) => "text",
            Fact::Badge(_) => "badge",
        }
    }
}

/// A length as on the web client: "1 小時 41 分鐘", "2 小時", "45 分鐘" (whole minutes, rounded).
pub fn length_text(s: u32) -> String {
    let m = (s + 30) / 60;
    match (m / 60, m % 60) {
        (0, m) => format!("{m} 分鐘"),
        (h, 0) => format!("{h} 小時"),
        (h, m) => format!("{h} 小時 {m} 分鐘"),
    }
}

/// The 2 info lines of the left column (REQ-UX-078). Line 1: year, the length of a movie or the
/// kind text of a show (lead, issue #379), quality mark. Line 2: rating box, rating reason. A
/// part without data is left out; a line without parts is not drawn and takes no space.
pub fn info_lines(x: &Details) -> [Vec<Fact>; 2] {
    let e = &x.extra;
    let text = |s: &Option<String>| s.as_deref().filter(|s| !s.is_empty()).map(|s| Fact::Text(s.to_string()));
    let badge = |s: &Option<String>| s.as_deref().filter(|s| !s.is_empty()).map(|s| Fact::Badge(s.to_string()));
    let kind = match x.kind {
        Kind::Show => text(&e.kind_text),
        _ => x.runtime_s.filter(|&s| s > 0).map(|s| Fact::Text(length_text(s))),
    };
    let one = [x.year.map(|y| Fact::Text(y.to_string())), kind, badge(&e.quality)];
    let two = [badge(&x.maturity), text(&e.maturity_reason)];
    [one.into_iter().flatten().collect(), two.into_iter().flatten().collect()]
}

/// The lines of the right column (REQ-UX-012): label and the values joined with ", ". The traits
/// label is "電影性質" for a movie and "節目性質" for a show (lead, issue #379). A line without
/// values is left out.
pub fn right_lines(x: &Details) -> Vec<(&'static str, String)> {
    let traits = if x.kind == Kind::Show { "節目性質" } else { "電影性質" };
    [("演員", &x.extra.cast), ("類型", &x.extra.genres), (traits, &x.extra.traits)].into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k, v.join(", "))).collect()
}

// ---------------------------------------------------------------------------------------------
// Page state (no egui: unit tested)

impl Model {
    /// The current episode of the show of the details page, from the card cache (`cur`, lead
    /// decision 112). None: a movie, not read yet, none, or the read failed.
    fn details_current(&self) -> Option<&CurrentEp> {
        let d = self.details.as_ref().filter(|d| d.item.kind == Kind::Show)?;
        match self.cur.get(&d.key) {
            Some(Cur::Ready(Some(e))) => Some(e),
            _ => None,
        }
    }

    /// The progress line of the details page (REQ-UX-077). A movie: its bookmark and length (the
    /// details, else the home item). A show: its current episode (`details_current`).
    pub fn details_progress(&self) -> Option<(f32, String)> {
        let d = self.details.as_ref()?;
        if d.item.kind != Kind::Show {
            let x = d.data.as_ref();
            return progress_line(x.and_then(|x| x.bookmark_s).or(d.item.bookmark_s), x.and_then(|x| x.runtime_s).or(d.item.runtime_s));
        }
        let e = self.details_current()?;
        progress_line(e.bookmark_s, e.runtime_s)
    }

    /// The current episode of a show for the left column (REQ-UX-067): "第 N 季第 M 集：集名", and
    /// its synopsis when its season is loaded. None: no current episode (the title's synopsis).
    pub fn details_episode(&self) -> Option<(String, Option<String>)> {
        let e = self.details_current()?;
        let d = self.details.as_ref()?;
        let synopsis = d.episodes.iter().find(|x| x.id == e.id).and_then(|x| x.synopsis.clone()).filter(|s| !s.is_empty());
        Some((episode_text(e), synopsis))
    }

    /// `←` `→` on the button row (REQ-UX-079): the keyboard focus moves to the next button. The
    /// ends stay. Log `details focus=<button>` as `Tab` does.
    pub(crate) fn details_side(&mut self, dir: Dir, now: Instant) {
        let Some(key) = self.details.as_ref().map(|d| d.key.clone()) else { return };
        let buttons = row_buttons(self.list_button(&key).is_some(), RATE);
        let Some(d) = self.details.as_mut() else { return };
        let from = if d.list_focus { RowButton::MyList } else { RowButton::Play };
        let to = row_step(&buttons, from, dir == Dir::Right);
        if to == from {
            return;
        }
        d.list_focus = to == RowButton::MyList;
        self.log(now, format!("details focus={}", to.name()));
    }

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
}

/// What `draw_details` drew: the 我的清單 button, and the `[ui] layout details` line (no title
/// or episode name, REQ-UX-077 to 079 checks).
pub struct Shown {
    pub list: Option<ListShown>,
    pub layout: Option<String>,
}

/// One info line (`info_lines`) from (`x`, `y`): its parts `FACT_GAP` apart, centred on the line.
/// Returns its height.
fn draw_facts(p: &egui::Painter, x: f32, y: f32, facts: &[Fact]) -> f32 {
    let galleys: Vec<_> = facts
        .iter()
        .map(|f| match f {
            Fact::Text(t) => (false, p.layout_no_wrap(t.clone(), FontId::proportional(FONT_FACT), FACT)),
            Fact::Badge(t) => (true, p.layout_no_wrap(t.clone(), FontId::proportional(FONT_BADGE), Color32::WHITE)),
        })
        .collect();
    let h = galleys.iter().map(|(b, g)| g.size().y + if *b { 4.0 } else { 0.0 }).fold(0.0, f32::max);
    let cy = y + h / 2.0;
    let mut x = x;
    for (badge, g) in galleys {
        let size = g.size();
        if badge {
            let r = Rect::from_min_size(Pos2::new(x, cy - size.y / 2.0 - 2.0), Vec2::new(size.x + 2.0 * BADGE_PAD, size.y + 4.0));
            p.rect_stroke(r, RADIUS_BADGE, Stroke::new(1.0, BADGE_RING), StrokeKind::Inside);
            p.galley(Pos2::new(x + BADGE_PAD, cy - size.y / 2.0), g, Color32::WHITE);
            x = r.right() + FACT_GAP;
        } else {
            p.galley(Pos2::new(x, cy - size.y / 2.0), g, FACT);
            x += size.x + FACT_GAP;
        }
    }
    h
}

/// A round button of the row (REQ-UX-079): fill, ring and icon (`+`, or a check for "移除").
fn draw_round(p: &egui::Painter, r: Rect, hovered: bool, check: bool) {
    let c = r.center();
    p.circle_filled(c, ROUND / 2.0, if hovered { ROUND_BG_HOVER } else { ROUND_BG });
    p.circle_stroke(c, ROUND / 2.0 - 1.0, Stroke::new(2.0, ROUND_RING));
    let s = Stroke::new(2.0, ROUND_ICON);
    if check {
        p.line(vec![c + Vec2::new(-7.0, 0.0), c + Vec2::new(-2.0, 5.0), c + Vec2::new(7.0, -5.0)], s);
    } else {
        p.line_segment([c + Vec2::new(-7.0, 0.0), c + Vec2::new(7.0, 0.0)], s);
        p.line_segment([c + Vec2::new(0.0, -7.0), c + Vec2::new(0.0, 7.0)], s);
    }
}

fn rect_text(r: Rect) -> String {
    format!("{:.0},{:.0},{:.0},{:.0}", r.left(), r.top(), r.width(), r.height())
}

/// The details page as a panel over the page under it (drawn before, in `area`). `tex`: the
/// texture of an image of a title or an episode (the poster loader of `browse.rs`).
/// `ep_pos`: the animated first episode line (UX-SMOOTH-SCROLL, `DetailsState::ep_top` is the
/// target).
pub fn draw_details(ui: &mut egui::Ui, area: Rect, m: &mut Model, tex: &mut dyn FnMut(&egui::Context, &TitleKey, &Image) -> Option<egui::TextureId>, ep_pos: f32, drag: &mut EpDrag, now: Instant) -> Shown {
    let list = m.details.as_ref().and_then(|d| m.list_button(&d.key));
    let mut shown = Shown { list: None, layout: None };
    let Some(d) = m.details.as_ref() else { return shown };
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

    // Header: backdrop, title, progress line, button row, close button.
    let header = Rect::from_min_size(panel.min, Vec2::new(panel.width(), HEADER_H));
    match d.data.as_ref().and_then(|x| x.backdrop.as_ref()).and_then(|bd| tex(ui.ctx(), &d.key, bd)) {
        Some(t) => p.image(t, header, cover_uv(header), BACKDROP_TINT),
        None => p.rect_filled(header, RADIUS_HEADER, HEADER_BG),
    };
    let bottom = Rect::from_min_max(Pos2::new(header.left(), header.bottom() - HEADER_SHADE_H), header.max);
    p.rect_filled(bottom, 0.0, HEADER_SHADE);
    let left = panel.left() + MARGIN;
    let wrap = (panel.width() - 2.0 * MARGIN).max(200.0);
    let row_top = header.bottom() - ROW_BOTTOM - BUTTON_H;
    // Progress line (REQ-UX-077): bar and minutes, centred on one line above the buttons.
    let progress = m.details_progress();
    let mut title_bottom = row_top - PROGRESS_GAP;
    let mut layout = vec![format!("[ui] layout details id={}", d.key.id)];
    match &progress {
        Some((f, text)) => {
            let g = p.layout_no_wrap(text.clone(), FontId::proportional(FONT_PROGRESS), PROGRESS_TEXT);
            let cy = row_top - PROGRESS_GAP - g.size().y / 2.0;
            let track = Rect::from_min_size(Pos2::new(left, cy - PROGRESS_H / 2.0), Vec2::new(PROGRESS_W, PROGRESS_H));
            p.rect_filled(track, PROGRESS_H / 2.0, TRACK);
            p.rect_filled(Rect::from_min_size(track.min, Vec2::new(PROGRESS_W * f, PROGRESS_H)), PROGRESS_H / 2.0, ACCENT);
            layout.push(format!("progress={f:.3}:{text} bar={} text_x={:.0}", rect_text(track), track.right() + PROGRESS_TEXT_GAP));
            p.galley(Pos2::new(track.right() + PROGRESS_TEXT_GAP, cy - g.size().y / 2.0), g.clone(), PROGRESS_TEXT);
            title_bottom = cy - g.size().y / 2.0 - PROGRESS_GAP;
        }
        None => layout.push("progress=-".to_string()),
    }
    let title = d.data.as_ref().map_or(d.item.title.clone(), |x| x.title.clone());
    let g = p.layout(title, FontId::proportional(FONT_TITLE), Color32::WHITE, wrap);
    p.galley(Pos2::new(left, title_bottom - g.size().y), g, Color32::WHITE);
    if d.load == Load::Ready {
        // Button row (REQ-UX-079): play, then the round buttons the service has.
        let (label, can) = button(d);
        let lg = p.layout_no_wrap(label, FontId::proportional(FONT_PLAY), PLAY_FG);
        let play_w = (PLAY_PAD + PLAY_ICON + BUTTON_GAP + lg.size().x + PLAY_PAD).max(PLAY_MIN_W);
        let kinds = row_buttons(list.is_some(), RATE);
        let rects = row_rects(left, row_top, play_w, &kinds);
        let focus = if d.list_focus { RowButton::MyList } else { RowButton::Play };
        let mut parts = Vec::new();
        for (k, r) in kinds.iter().zip(&rects) {
            let resp = ui.interact(*r, egui::Id::unique(("details-button", k.name())), Sense::click());
            let (hovered, clicked) = (resp.hovered(), resp.clicked());
            match k {
                RowButton::Play => {
                    p.rect_filled(*r, RADIUS_BUTTON_FOCUS, if hovered { PLAY_BG_HOVER } else { PLAY_BG });
                    let (x, cy) = (r.left() + PLAY_PAD, r.center().y);
                    let h = PLAY_ICON / 2.0;
                    p.add(egui::Shape::convex_polygon(vec![Pos2::new(x, cy - h), Pos2::new(x + PLAY_ICON * 0.87, cy), Pos2::new(x, cy + h)], PLAY_FG, Stroke::NONE));
                    p.galley(Pos2::new(x + PLAY_ICON + BUTTON_GAP, cy - lg.size().y / 2.0), lg.clone(), PLAY_FG);
                    if clicked && can {
                        hit = Some(Hit::Play);
                    }
                }
                RowButton::MyList => {
                    let Some(lb) = list else { continue };
                    draw_round(&p, *r, hovered, lb.in_list);
                    resp.on_hover_text(lb.label());
                    if clicked {
                        hit = Some(Hit::List);
                    }
                    shown.list = Some(ListShown { rect: *r, button: lb, focused: d.list_focus });
                }
                // REQ-UX-008: not shown before a service has a rating (`RATE`).
                RowButton::Rate => draw_round(&p, *r, hovered, false),
            }
            parts.push(format!("{}:{}", k.name(), rect_text(*r)));
        }
        // The keyboard focus (`Tab`, `←` `→`): a ring on the focused button.
        if let Some(r) = kinds.iter().position(|k| *k == focus).map(|i| rects[i]) {
            match focus {
                RowButton::Play => ui.painter().rect_stroke(r, RADIUS_BUTTON_FOCUS, Stroke::new(2.0, ACCENT), StrokeKind::Outside),
                _ => ui.painter().circle_stroke(r.center(), ROUND / 2.0 + 3.0, Stroke::new(2.0, ACCENT)),
            };
        }
        layout.push(format!("buttons={} focus={}", parts.join(";"), focus.name()));
        let right = rects.last().map_or(left, |r| r.right());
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
        p.text(Pos2::new(right + KEYS_GAP, row_top + BUTTON_H / 2.0), Align2::LEFT_CENTER, keys, FontId::proportional(FONT_KEYS), DIM);
    }
    let close = Rect::from_min_size(Pos2::new(header.right() - 96.0, header.top() + 12.0), Vec2::new(84.0, 32.0));
    if ui.put(close, egui::Button::new("關閉 Esc")).clicked() {
        hit = Some(Hit::Close);
    }

    let body = Rect::from_min_max(Pos2::new(panel.left(), header.bottom()), panel.max);
    let mut y = body.top() + 16.0;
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
    // Info area: left column (REQ-UX-067, 078), right column (REQ-UX-012).
    let left_w = (wrap * LEFT_COL).max(200.0);
    let lines = info_lines(x);
    let mut names = Vec::new();
    for (i, line) in lines.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
        y += draw_facts(&p, left, y, line) + FACT_LINE_GAP;
        names.push(format!("line{}={}", i + 1, line.iter().map(Fact::name).collect::<Vec<_>>().join(",")));
    }
    if !names.is_empty() {
        y += 10.0 - FACT_LINE_GAP;
    }
    let episode = m.details_episode();
    let synopsis = match &episode {
        Some((head, syn)) => {
            let mut job = egui::text::LayoutJob::simple_singleline(head.clone(), FontId::proportional(FONT_EP_HEAD), Color32::WHITE);
            job.wrap = egui::text::TextWrapping::truncate_at_width(left_w);
            let g = ui.fonts_mut(|f| f.layout_job(job));
            p.galley(Pos2::new(left, y), g.clone(), Color32::WHITE);
            y += g.size().y + 8.0;
            syn.clone().unwrap_or_else(|| x.synopsis.clone())
        }
        None => x.synopsis.clone(),
    };
    let mut job = egui::text::LayoutJob::simple(synopsis, FontId::proportional(FONT_SYNOPSIS), Color32::WHITE, left_w);
    job.wrap.max_rows = 3;
    let g = ui.fonts_mut(|f| f.layout_job(job));
    p.galley(Pos2::new(left, y), g.clone(), Color32::WHITE);
    let left_bottom = y + g.size().y;
    let rx = left + left_w + COL_GAP;
    let rw = (panel.right() - MARGIN - rx).max(80.0);
    let mut ry = body.top() + 16.0;
    let right = right_lines(x);
    for (label, values) in &right {
        let mut job = egui::text::LayoutJob::default();
        job.append(&format!("{label}："), 0.0, egui::TextFormat::simple(FontId::proportional(FONT_RIGHT), DIM));
        job.append(values, 0.0, egui::TextFormat::simple(FontId::proportional(FONT_RIGHT), Color32::WHITE));
        job.wrap.max_width = rw;
        job.wrap.max_rows = 2;
        let g = ui.fonts_mut(|f| f.layout_job(job));
        p.galley(Pos2::new(rx, ry), g.clone(), Color32::WHITE);
        ry += g.size().y + RIGHT_LINE_GAP;
    }
    y = left_bottom.max(ry - RIGHT_LINE_GAP) + 16.0;
    names.push(format!("episode={} right={}", if episode.is_some() { "yes" } else { "no" }, if right.is_empty() { "-".to_string() } else { right.iter().map(|(l, _)| *l).collect::<Vec<_>>().join(",") }));
    layout.extend(names);
    if d.item.kind != Kind::Show {
        shown.layout = Some(layout.join(" "));
        return apply(m, hit, None, now, shown);
    }

    // Episodes: heading "集數", the season name or drop-down list at the right, then the list.
    p.text(Pos2::new(left, y + 16.0), Align2::LEFT_CENTER, "集數", FontId::proportional(FONT_HEADING), Color32::WHITE);
    let season = match &d.seasons_load {
        Some(Load::Loading) => {
            p.text(Pos2::new(left + 80.0, y + 16.0), Align2::LEFT_CENTER, "載入季清單…", FontId::proportional(FONT_STATUS), DIM);
            "-"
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
            "menu"
        }
        // One season: its name, not a menu (REQ-UX-013).
        _ => match d.seasons.get(d.season) {
            Some(s) => {
                p.text(Pos2::new(panel.right() - MARGIN, y + 16.0), Align2::RIGHT_CENTER, season_name(s), FontId::proportional(FONT_SEASON), Color32::WHITE);
                "name"
            }
            None => "-",
        },
    };
    layout.push(format!("season={season}"));
    shown.layout = Some(layout.join(" "));
    y += 44.0;
    let list = Rect::from_min_max(Pos2::new(left, y), Pos2::new(panel.right() - MARGIN, panel.bottom() - 8.0));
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
fn apply(m: &mut Model, hit: Option<Hit>, vis: Option<usize>, now: Instant, shown: Shown) -> Shown {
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
        assert_eq!(play_label(true, None), "接續播放");
        assert_eq!(play_label(true, Some((1, 3))), "接續播放 第 1 季第 3 集");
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
        assert_eq!(open(&mut m, &f, "89202", t).0, "接續播放");
        // Watched movie: from 0, so "播放".
        m.details.as_mut().unwrap().data.as_mut().unwrap().bookmark_s = Some(5200);
        assert_eq!(button(m.details.as_ref().unwrap()).0, "播放");
        m.back(t);
        assert_eq!(open(&mut m, &f, "89203", t), ("接續播放 第 1 季第 3 集".to_string(), true));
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
        assert_eq!(button(m.details.as_ref().unwrap()).0, "接續播放 第 1 季第 3 集", "the pick stays");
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
        assert_eq!(open(&mut m, &f, "89205", t).0, "接續播放 第 2 季第 2 集");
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
        assert_eq!(button(m.details.as_ref().unwrap()).0, "接續播放 第 2 季第 2 集");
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
        assert_eq!((d.season, button(d).0.as_str()), (1, "接續播放 第 2 季第 2 集"), "season 2: its own bookmark");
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
        assert_eq!(button(m.details.as_ref().unwrap()), ("接續播放".to_string(), true));
        m.play_button(t);
        let req = m.play.take().expect("the play button plays");
        assert_eq!((req.id.id.as_str(), m.play_title(&req).start_s), (item.id.as_str(), 1140));
    }

    /// One frame of the details page on a 1280x720 screen, with `events`.
    fn frame(ctx: &egui::Context, m: &mut Model, events: Vec<egui::Event>, t: Instant) {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            let ep = m.details.as_ref().map_or(0.0, |d| d.ep_top as f32);
            draw_details(ui, screen, m, &mut |_, _, _| None, ep, &mut EpDrag { clicks: true, list: None }, t);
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

    /// REQ-UX-077: the progress line text and fraction.
    #[test]
    fn progress_text() {
        assert_eq!(progress_line(Some(1800), Some(6060)), Some((1800.0 / 6060.0, "30 分鐘/101 分鐘".to_string())));
        assert_eq!(progress_line(Some(300), Some(2700)).map(|p| p.1), Some("5 分鐘/45 分鐘".to_string()));
        assert_eq!(progress_line(Some(9000), Some(2700)), Some((1.0, "45 分鐘/45 分鐘".to_string())), "past the end: full");
        for (b, r) in [(None, Some(2700)), (Some(0), Some(2700)), (Some(300), None), (Some(300), Some(0))] {
            assert_eq!(progress_line(b, r), None, "{b:?} {r:?}");
        }
        assert_eq!((length_text(6060), length_text(7200), length_text(2700), length_text(89)), ("1 小時 41 分鐘".into(), "2 小時".into(), "45 分鐘".into(), "1 分鐘".into()));
    }

    /// REQ-UX-077 with the fixtures: the movie's bookmark, the show's current episode (the card
    /// cache: a card read first, then no new request), none for the others.
    #[test]
    fn details_progress_fixtures() {
        let f = fake();
        let (mut m, t) = ready(&f, ServiceId::Netflix);
        let want = [("89201", None), ("89202", Some("30 分鐘/90 分鐘")), ("89203", None), ("89205", Some("5 分鐘/45 分鐘"))];
        for (id, text) in want {
            open(&mut m, &f, id, t);
            assert_eq!(m.details_progress().map(|p| p.1), text.map(str::to_string), "{id}");
            m.back(t);
        }
        // The card asked first: the details page sends no current episode request.
        let (mut m, t) = ready(&f, ServiceId::Netflix);
        m.want_current(ServiceId::Netflix, vec!["89205".into()], "card", t);
        settle(&mut m, &f, t);
        let n = m.logs.iter().filter(|l| l.contains("card current request")).count();
        m.open_details(ServiceId::Netflix, test_title(&f, "89205"), t);
        assert!(!m.out.iter().any(|(j, _)| matches!(j, crate::browse::Job::Current { .. })), "{:?}", m.out);
        settle(&mut m, &f, t);
        assert_eq!(m.logs.iter().filter(|l| l.contains("card current request")).count(), n);
        assert_eq!(m.details_progress().map(|p| p.1).as_deref(), Some("5 分鐘/45 分鐘"));
        // REQ-UX-067: the current episode and its synopsis.
        let (head, syn) = m.details_episode().unwrap();
        assert_eq!(head, "第 2 季第 2 集：第 2 集：細節 2-2");
        assert!(syn.unwrap().starts_with("虛構的第 2 季第 2 集簡介"));
    }

    /// REQ-UX-078, 012: the info lines and the right column; no data, no part (no space).
    #[test]
    fn info_and_right_lines() {
        let f = fake();
        let (mut m, t) = ready(&f, ServiceId::Netflix);
        let lines = |m: &Model| {
            let x = m.details.as_ref().unwrap().data.as_ref().unwrap();
            (info_lines(x), right_lines(x))
        };
        let text = |s: &str| Fact::Text(s.into());
        let badge = |s: &str| Fact::Badge(s.into());
        open(&mut m, &f, "89202", t);
        let (info, right) = lines(&m);
        assert_eq!(info, [vec![text("2026"), text("1 小時 30 分鐘"), badge("高畫質")], vec![badge("保護級"), text("虛構的分級原因")]]);
        assert_eq!(right, vec![("演員", "演員甲, 演員乙, 演員丙".to_string()), ("類型", "測試類型一, 測試類型二".to_string()), ("電影性質", "測試性質".to_string())]);
        m.back(t);
        open(&mut m, &f, "89205", t);
        let (info, right) = lines(&m);
        assert_eq!(info, [vec![text("2026"), text("迷你影集"), badge("高畫質")], vec![badge("普遍級"), text("虛構的分級原因")]]);
        assert_eq!(right.iter().map(|r| r.0).collect::<Vec<_>>(), ["演員", "類型", "節目性質"]);
        m.back(t);
        // No kind text, quality, reason or right column data: only the year and the rating.
        open(&mut m, &f, "89203", t);
        let (info, right) = lines(&m);
        assert_eq!(info, [vec![text("2026")], vec![badge("普遍級")]]);
        assert!(right.is_empty());
        assert_eq!(m.details_episode(), None, "no current episode: the title's synopsis");
        // Nothing at all: no line.
        let x = Details { year: None, maturity: None, runtime_s: None, ..m.details.as_ref().unwrap().data.clone().unwrap() };
        assert_eq!(info_lines(&x), [vec![], vec![]]);
    }

    /// REQ-UX-079: the row order, a button the service lacks leaves no space, the focus order.
    #[test]
    fn button_row() {
        use RowButton::*;
        assert_eq!(row_buttons(true, true), vec![Play, MyList, Rate]);
        assert_eq!(row_buttons(false, true), vec![Play, Rate]);
        assert_eq!(row_buttons(true, false), vec![Play, MyList]);
        assert_eq!(row_buttons(false, false), vec![Play]);
        let all = row_rects(100.0, 50.0, 124.0, &[Play, MyList, Rate]);
        assert_eq!(all[0], Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(124.0, BUTTON_H)));
        assert_eq!((all[1].left(), all[1].width(), all[1].center().y), (124.0 + 100.0 + BUTTON_GAP, ROUND, all[0].center().y));
        assert_eq!(all[2].left(), all[1].right() + BUTTON_GAP);
        // No my list: 評分 moves left into its place.
        let no_list = row_rects(100.0, 50.0, 124.0, &[Play, Rate]);
        assert_eq!(no_list[1], all[1]);
        let row = [Play, MyList, Rate];
        assert_eq!((row_step(&row, Play, true), row_step(&row, MyList, true), row_step(&row, Rate, true)), (MyList, Rate, Rate));
        assert_eq!((row_step(&row, Rate, false), row_step(&row, MyList, false), row_step(&row, Play, false)), (MyList, Play, Play));
        assert_eq!(row_step(&[Play], Play, true), Play);
    }

    /// REQ-UX-079 (4): `→` from play goes to 我的清單 on a movie and a show of one season; on a
    /// show of 2 seasons it switches the season (REQ-BRW-021), and from 我的清單 `←` goes back.
    #[test]
    fn button_row_keys() {
        let f = fake();
        let (mut m, t) = ready(&f, ServiceId::Netflix);
        m.lists.supported.insert(ServiceId::Netflix);
        for id in ["89202", "89204"] {
            open(&mut m, &f, id, t);
            m.move_focus(Dir::Right, t);
            assert!(m.details.as_ref().unwrap().list_focus, "{id}");
            m.move_focus(Dir::Right, t);
            assert!(m.details.as_ref().unwrap().list_focus, "the end stays");
            m.move_focus(Dir::Left, t);
            assert!(!m.details.as_ref().unwrap().list_focus);
            m.back(t);
        }
        assert!(m.logs.iter().any(|l| l.ends_with("details focus=mylist")));
        open(&mut m, &f, "89203", t);
        m.move_focus(Dir::Right, t);
        settle(&mut m, &f, t);
        let d = m.details.as_ref().unwrap();
        assert_eq!((d.season, d.list_focus), (1, false), "2 seasons: → switches the season");
        m.details_tab(t);
        m.move_focus(Dir::Left, t);
        let d = m.details.as_ref().unwrap();
        assert_eq!((d.season, d.list_focus), (1, false), "from 我的清單: ← to play");
        // No my list: the focus stays on play.
        m.lists.supported.clear();
        m.back(t);
        open(&mut m, &f, "89202", t);
        m.move_focus(Dir::Right, t);
        assert!(!m.details.as_ref().unwrap().list_focus);
    }
}
