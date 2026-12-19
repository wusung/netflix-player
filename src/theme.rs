//! Style constants of every screen (REQ-STY-001, design: `docs/design/TD-UI-THEME.md`).
//!
//! One submodule per screen. Each submodule groups its constants as colors (顏色), font sizes
//! (字級), spacing (間距), corner radii (圓角) and fixed dimensions (尺寸). Names say the use,
//! not the value. The same value with two uses is two constants, so a later style task can change
//! one screen without changing another. Screens import the names they use; no screen defines its
//! own colors.
//!
//! The window size of every window comes from [`window_size`] (`OMNIPLAY_WINDOW_SIZE`, lead
//! decision 113).

use eframe::egui;

/// Default inner size of every window, in logical points.
pub const WINDOW_SIZE_DEFAULT: [f32; 2] = [1280.0, 720.0];

/// Inner size for a new window, in logical points: `OMNIPLAY_WINDOW_SIZE=<w>x<h>`, else 1280×720.
/// A value that does not parse is not used; stderr gets `window size: invalid <value>`.
pub fn window_size() -> [f32; 2] {
    match std::env::var("OMNIPLAY_WINDOW_SIZE") {
        Ok(v) => parse_window_size(&v).unwrap_or_else(|| {
            eprintln!("[ui] window size: invalid {v}");
            WINDOW_SIZE_DEFAULT
        }),
        Err(_) => WINDOW_SIZE_DEFAULT,
    }
}

/// `<w>x<h>` with positive integer sides, e.g. `1248x591`.
fn parse_window_size(v: &str) -> Option<[f32; 2]> {
    let (w, h) = v.trim().split_once(['x', 'X'])?;
    let w: u32 = w.parse().ok()?;
    let h: u32 = h.parse().ok()?;
    (w > 0 && h > 0 && w <= 16384 && h <= 16384).then_some([w as f32, h as f32])
}

/// On the first frame only: one stderr line `window inner=<w>x<h> ppp=<ppp>` (logical points), so
/// tests check the size the compositor gave, not the requested one.
pub fn log_window_inner(ctx: &egui::Context) {
    if ctx.cumulative_pass_nr() != 0 {
        return;
    }
    let s = ctx.content_rect().size();
    eprintln!("[ui] window inner={}x{} ppp={}", s.x.round(), s.y.round(), ctx.pixels_per_point());
}

/// Lowest window inner width of band 2 (REQ-STY 區間表).
pub const BAND_2_MIN: f32 = 1280.0;
/// Lowest window inner width of band 3.
pub const BAND_3_MIN: f32 = 1600.0;

/// Width band of a window inner width `w` in logical points: 1 (below 1280), 2 (1280 to 1599),
/// 3 (1600 and more). Each screen picks its values by band (lead decision 113, UX-STYLE-PLAYER).
pub const fn band(w: f32) -> u8 {
    if w < BAND_2_MIN {
        1
    } else if w < BAND_3_MIN {
        2
    } else {
        3
    }
}

#[cfg(test)]
mod tests {
    use super::{band, home, parse_window_size, player};

    #[test]
    fn window_size_parse() {
        assert_eq!(parse_window_size("1248x591"), Some([1248.0, 591.0]));
        assert_eq!(parse_window_size("1888X951"), Some([1888.0, 951.0]));
        for bad in ["abc", "", "1248", "1248x", "x591", "0x591", "1248x0", "-1x5", "12.5x9", "1248x591x2"] {
            assert_eq!(parse_window_size(bad), None, "{bad}");
        }
    }

    #[test]
    fn width_band() {
        for (w, b) in [(800.0, 1), (1248.0, 1), (1279.0, 1), (1279.9, 1), (1280.0, 2), (1366.0, 2), (1599.0, 2), (1600.0, 3), (1888.0, 3)] {
            assert_eq!(band(w), b, "{w}");
        }
    }

    /// REQ-STY-008: narrow values for band 1, wide for bands 2 and 3.
    #[test]
    fn player_bar_style() {
        let n = player::bar_style(1248.0);
        assert_eq!((n.button, n.edge_x, n.edge_bottom, n.gap, n.gap_panel), (35.0, 16.0, 24.0, 30.0, 54.0));
        assert_eq!((n.track_h, n.knob, n.font_time, n.font_title, n.back_edge), (3.0, 12.0, 12.8, 16.0, 24.0));
        for w in [1280.0, 1888.0] {
            let b = player::bar_style(w);
            assert_eq!((b.button, b.edge_x, b.edge_bottom, b.gap, b.gap_panel), (44.0, 20.0, 30.0, 38.0, 68.0));
            assert_eq!((b.track_h, b.knob, b.font_time, b.font_title, b.back_edge), (4.0, 15.0, 16.0, 20.0, 30.0));
        }
        assert_eq!(player::BAR_WIDE.height(), 114.0);
        assert_eq!(player::BAR_NARROW.height(), 91.0);
    }

    /// REQ-STY 區間表: cards n, left edge L, row title font and card radius per band; the card
    /// width formula; 16:9 cards; the row height.
    #[test]
    fn home_band_table() {
        for (w, n, l, font, radius) in [(1248.0, 4, 36.0, 18.0, 8.0), (1279.0, 4, 36.0, 18.0, 8.0), (1280.0, 5, 48.0, 24.0, 12.0), (1599.0, 5, 48.0, 24.0, 12.0), (1600.0, 6, 60.0, 24.0, 12.0), (1888.0, 6, 60.0, 24.0, 12.0)] {
            let b = home::band_style(w);
            assert_eq!((b.band, b.cards, b.left, b.font_row, b.radius_card), (band(w), n, l, font, radius), "{w}");
        }
        assert!((home::card_w(1248.0) - 284.25).abs() < 1e-3);
        assert!((home::card_w(1440.0) - 259.4).abs() < 1e-3);
        assert!((home::card_w(1888.0) - 285.5).abs() < 1e-3);
        assert!((home::row_h(1888.0) - (28.0 + 10.0 + 285.5 * 9.0 / 16.0 + 32.0)).abs() < 1e-3);
        assert!((home::row_h(1248.0) - (21.0 + 10.0 + 284.25 * 9.0 / 16.0 + 32.0)).abs() < 1e-3);
    }
}

pub mod browse {
    use eframe::egui::{self, Color32};

    // --- 顏色 ---
    // Neutral colours only (REQ-BRW-072). ACCENT is the same light grey as `ui.rs`.
    /// Focus rings, progress fill, selection stroke and text cursor (browse pages).
    pub const ACCENT: Color32 = Color32::from_gray(225);
    /// Page background (browse pages, panel fill, clear colour).
    pub const BG: Color32 = Color32::from_gray(18);
    /// Poster tile background while its image is not loaded.
    pub const TILE_BG: Color32 = Color32::from_gray(70);
    /// Secondary text (status lines, notes, hints).
    pub const DIM: Color32 = Color32::from_gray(160);
    /// Progress track under a poster tile.
    pub const TRACK: Color32 = Color32::from_gray(90);
    /// `set_style`: text selection background.
    pub const SELECTION_BG: Color32 = Color32::from_gray(90);
    /// `set_style`: inactive widget fill.
    pub const WIDGET_INACTIVE: Color32 = Color32::from_gray(55);
    /// `set_style`: hovered widget fill.
    pub const WIDGET_HOVERED: Color32 = Color32::from_gray(80);
    /// `set_style`: active (pressed) widget fill.
    pub const WIDGET_ACTIVE: Color32 = Color32::from_gray(105);
    /// `set_style`: window fill.
    pub const WINDOW_FILL: Color32 = Color32::from_gray(32);
    /// Next-episode transition screen: "重試"/"返回" button fill.
    pub const TRANSIT_BUTTON: Color32 = Color32::from_gray(55);
    /// Next-episode transition screen: hovered button fill.
    pub const TRANSIT_BUTTON_HOVER: Color32 = Color32::from_gray(80);
    /// Title band at the bottom of a poster tile.
    pub const TILE_BAND: Color32 = Color32::from_black_alpha(150);
    /// Placeholder tile of a row that is loading or failed.
    pub const ROW_PLACEHOLDER_BG: Color32 = Color32::from_gray(40);
    /// "準備播放…" box while a title starts.
    pub const STARTING_BG: Color32 = Color32::from_black_alpha(220);
    /// Notice box at the bottom of the page.
    pub const NOTICE_BG: Color32 = Color32::from_gray(45);

    // --- 字級 ---
    /// `status`: page status message (shared with `browse_details`).
    pub const FONT_STATUS: f32 = 20.0;
    /// `error_box`: load error message.
    pub const FONT_ERROR: f32 = 20.0;
    /// `error_box`: "重試（F5）" button label.
    pub const FONT_RETRY_BUTTON: f32 = 18.0;
    /// Transition screen: next episode name.
    pub const FONT_TRANSIT_TITLE: f32 = 26.0;
    /// Transition screen: "準備播放下一集…" line.
    pub const FONT_TRANSIT_NOTE: f32 = 17.0;
    /// Transition screen: play error message.
    pub const FONT_TRANSIT_ERROR: f32 = 18.0;
    /// Transition screen: "重試"/"返回" button labels.
    pub const FONT_TRANSIT_BUTTON: f32 = 17.0;
    /// Transition screen: key hint line.
    pub const FONT_TRANSIT_HINT: f32 = 14.0;
    /// Title text in the band of a poster tile.
    pub const FONT_TILE_TITLE: f32 = 15.0;
    /// Home section title (service name).
    pub const FONT_SECTION_TITLE: f32 = 22.0;
    /// Home section note (expired login with cache).
    pub const FONT_SECTION_NOTE: f32 = 17.0;
    /// Home section status line (loading, empty, error, login prompt).
    pub const FONT_SECTION_STATUS: f32 = 18.0;
    /// Home section "重新登入（L）" button label.
    pub const FONT_RELOGIN_BUTTON: f32 = 18.0;
    /// Home row rank and item count (debug line at the right).
    pub const FONT_ROW_COUNT: f32 = 13.0;
    /// Placeholder tile text of a row ("載入中…", "載入失敗").
    pub const FONT_ROW_PLACEHOLDER: f32 = 15.0;
    /// Search text field.
    pub const FONT_SEARCH_FIELD: f32 = 20.0;
    /// Search result group title (service name).
    pub const FONT_SEARCH_GROUP_TITLE: f32 = 22.0;
    /// Search group status line ("搜尋中…", "沒有結果", error).
    pub const FONT_SEARCH_STATUS: f32 = 18.0;
    /// "準備播放…" box text.
    pub const FONT_STARTING: f32 = 20.0;
    /// Notice box text.
    pub const FONT_NOTICE: f32 = 17.0;

    // --- 間距 ---
    /// Left and right page margin (home rows, search).
    pub const MARGIN: f32 = 32.0;
    /// Gap between tiles.
    pub const GAP: f32 = 12.0;
    /// Space above the first home line (under the billboard) and below the last one.
    pub const PAGE_PAD: f32 = 12.0;

    // --- 圓角 ---
    /// Poster tile, its focus ring and row placeholder tile.
    pub const RADIUS_TILE: f32 = 4.0;
    /// Progress track and fill under a poster tile.
    pub const RADIUS_PROGRESS: f32 = 2.0;
    /// Transition screen buttons and their focus ring.
    pub const RADIUS_TRANSIT_BUTTON: f32 = 4.0;
    /// "準備播放…" box.
    pub const RADIUS_STARTING: f32 = 8.0;
    /// Notice box.
    pub const RADIUS_NOTICE: f32 = 6.0;

    // --- 尺寸 ---
    /// Top bar height, the same in every band (REQ-STY-002).
    pub const TOP_BAR: f32 = 80.0;
    /// Poster tile width (search results).
    pub const TILE_W: f32 = 240.0;
    /// Poster tile height (search results).
    pub const TILE_H: f32 = 135.0;
    /// Home section title line, and the status box of a section that is loading or failed.
    pub const SECTION_H: f32 = 36.0;
    /// Status box height of a home section that is loading or failed.
    pub const SECTION_BOX_H: f32 = 150.0;
    /// Search (M2): the status line of a group with no results.
    pub const SEARCH_STATUS_H: f32 = 48.0;
    /// `error_box`: retry button size.
    pub const RETRY_BUTTON: egui::Vec2 = egui::Vec2::new(140.0, 40.0);
    /// Transition screen: width of the "重試"/"返回" buttons.
    pub const TRANSIT_BUTTON_W: f32 = 150.0;
    /// Transition screen: height of the "重試"/"返回" buttons.
    pub const TRANSIT_BUTTON_H: f32 = 40.0;
    /// Home section title: width of the profile switch button.
    pub const PROFILE_BUTTON_W: f32 = 220.0;
    /// Home section status box: "重新登入（L）" button size.
    pub const RELOGIN_BUTTON: egui::Vec2 = egui::Vec2::new(160.0, 40.0);
    /// Search text field maximum width.
    pub const SEARCH_FIELD_MAX_W: f32 = 640.0;
    /// Search text field height.
    pub const SEARCH_FIELD_H: f32 = 36.0;
    /// "準備播放…" box size.
    pub const STARTING_BOX: egui::Vec2 = egui::Vec2::new(360.0, 72.0);
}

pub mod home {
    use eframe::egui::Color32;

    // --- 區間表 ---
    /// The values of one width band of the home page (REQ-STY 區間表, lead decision 113 point 7,
    /// design: `docs/design/UX-STYLE-HOME.md` 2). `cards`, `left`, `font_row` and `radius_card`
    /// come from the band table. `row_title_h` and `card_info_h` are "other values": narrow in
    /// band 1, wide in bands 2 and 3 (band 2 **[不確定]**, REQ-STY-003).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Band {
        /// 1, 2 or 3 (`theme::band`).
        pub band: u8,
        /// Fully visible cards in a row (n).
        pub cards: usize,
        /// Left edge L: top bar padding left and right, row and section titles, first card.
        /// Band 2: **[不確定]**, REQ-STY-002.
        pub left: f32,
        /// Row title font size.
        pub font_row: f32,
        /// Card corner radius (also its focus ring). Band 2: **[不確定]**, REQ-STY-003.
        pub radius_card: f32,
        /// Row title line: the text is centred in it. Design value: the text height of the
        /// interface font at `font_row` (18: 21, 24: 28), so the gap to the cards is 10.
        pub row_title_h: f32,
        /// Open card: height under the picture (REQ-STY-005: narrow card 399 high, wide 407,
        /// less the 16:9 picture).
        pub card_info_h: f32,
    }

    /// Band 1 (below 1280), 2 (1280 to 1599), 3 (1600 and more).
    pub const BANDS: [Band; 3] = [
        Band { band: 1, cards: 4, left: 36.0, font_row: 18.0, radius_card: 8.0, row_title_h: 21.0, card_info_h: 159.0 },
        Band { band: 2, cards: 5, left: 48.0, font_row: 24.0, radius_card: 12.0, row_title_h: 28.0, card_info_h: 166.0 },
        Band { band: 3, cards: 6, left: 60.0, font_row: 24.0, radius_card: 12.0, row_title_h: 28.0, card_info_h: 166.0 },
    ];

    /// The band values for a window inner width `w`.
    pub const fn band_style(w: f32) -> Band {
        BANDS[super::band(w) as usize - 1]
    }

    /// Card width for a window inner width `w` (REQ-STY 卡片寬度的公式):
    /// (w − 2 L − gap (n − 1) − scrollbar) ÷ n. The height is 9/16 of it.
    pub const fn card_w(w: f32) -> f32 {
        let b = band_style(w);
        let n = b.cards as f32;
        let cw = (w - 2.0 * b.left - CARD_GAP * (n - 1.0) - SCROLLBAR_W) / n;
        if cw < 16.0 { 16.0 } else { cw }
    }

    /// Height of one home row for a window inner width `w`: the title line, the gap under it,
    /// the cards and the gap to the next row.
    pub const fn row_h(w: f32) -> f32 {
        band_style(w).row_title_h + ROW_TITLE_GAP + card_w(w) * 9.0 / 16.0 + ROW_GAP
    }

    // --- 顏色 ---
    // Neutral colours only (REQ-STY-001, REQ-UX-050). Brand colours of the web are white or grey here.
    /// Keyboard focus ring (bar items, billboard buttons, cards, card buttons): rgb(255, 255, 255).
    pub const FOCUS: Color32 = Color32::WHITE;
    /// Top bar before the page scrolls: top of the shade, rgba(0, 0, 0, 0.8), to clear at the bottom.
    pub const BAR_SHADE: Color32 = Color32::from_black_alpha(204);
    /// Top bar once the page scrolled down: rgb(0, 0, 0).
    pub const BAR_SCROLLED: Color32 = Color32::BLACK;
    /// Text of the top bar item of the page shown: rgb(255, 255, 255).
    pub const BAR_TEXT_SELECTED: Color32 = Color32::WHITE;
    /// Background of the top bar item of the page shown: rgba(255, 255, 255, 0.2).
    pub const BAR_BG_SELECTED: Color32 = Color32::from_rgba_premultiplied(51, 51, 51, 51);
    /// Text of the other top bar items: rgba(255, 255, 255, 0.7).
    pub const BAR_TEXT: Color32 = Color32::from_rgba_premultiplied(179, 179, 179, 179);
    /// Background of a top bar item under the mouse (design): rgba(255, 255, 255, 0.1).
    pub const BAR_BG_HOVER: Color32 = Color32::from_rgba_premultiplied(26, 26, 26, 26);
    /// Text of a disabled top bar or 瀏覽 menu item (design): rgba(255, 255, 255, 0.4).
    pub const BAR_TEXT_DISABLED: Color32 = Color32::from_rgba_premultiplied(102, 102, 102, 102);
    /// Background of the 瀏覽 menu.
    pub const MENU_BG: Color32 = Color32::from_gray(30);
    /// Tint of the billboard backdrop image.
    pub const BILLBOARD_TINT: Color32 = Color32::from_gray(170);
    /// Billboard background while the backdrop is not ready.
    pub const BILLBOARD_EMPTY: Color32 = Color32::from_gray(40);
    /// Dark shade at the left of the billboard (start of the gradient), so the text stays readable.
    pub const BILLBOARD_SHADE: Color32 = Color32::from_black_alpha(200);
    /// Background of a row arrow.
    pub const ARROW_BG: Color32 = Color32::from_black_alpha(170);
    /// Chevron of a row arrow that cannot scroll.
    pub const ARROW_DISABLED: Color32 = Color32::from_gray(90);
    /// Box behind a rank number.
    pub const RANK_BG: Color32 = Color32::from_black_alpha(190);
    /// Progress bar track, on the card and on the open card: rgb(128, 128, 128) (REQ-STY-004).
    pub const TRACK: Color32 = Color32::from_gray(128);
    /// Progress bar watched part: rgb(255, 255, 255) (REQ-STY-004, a brand colour on the web).
    pub const WATCHED: Color32 = Color32::WHITE;
    /// Background of the open card.
    pub const CARD_BG: Color32 = Color32::from_gray(24);
    /// Facts, episode line and progress text of the open card: rgb(188, 188, 188).
    pub const CARD_TEXT: Color32 = Color32::from_gray(188);
    /// Shadow of the open card: rgba(0, 0, 0, 0.75).
    pub const CARD_SHADOW: Color32 = Color32::from_black_alpha(191);
    /// Card picture background while the texture is not ready.
    pub const CARD_PIC_EMPTY: Color32 = Color32::from_gray(70);
    /// Fill of the round card buttons other than play: rgba(42, 42, 42, 0.6).
    pub const CARD_BTN_BG: Color32 = Color32::from_rgba_premultiplied(25, 25, 25, 153);
    /// Ring of the round card buttons other than play, not hovered.
    pub const CARD_BTN_RING: Color32 = Color32::from_gray(140);
    /// Icon of the round card buttons: rgb(255, 255, 255).
    pub const CARD_BTN_ICON: Color32 = Color32::WHITE;
    /// Play button of the open card: rgb(255, 255, 255), its icon rgb(0, 0, 0).
    pub const CARD_PLAY_BG: Color32 = Color32::WHITE;
    /// Play button of the open card under the mouse (design).
    pub const CARD_PLAY_HOVER: Color32 = Color32::from_gray(225);
    /// Icon of the play button.
    pub const CARD_PLAY_ICON: Color32 = Color32::BLACK;

    // --- 字級 ---
    /// Top bar items (REQ-STY-002).
    pub const FONT_BAR: f32 = 16.0;
    /// Billboard title.
    pub const FONT_BILLBOARD_TITLE: f32 = 34.0;
    /// Billboard synopsis.
    pub const FONT_BILLBOARD_SYNOPSIS: f32 = 17.0;
    /// Billboard buttons (播放, 更多資訊).
    pub const FONT_BILLBOARD_BUTTON: f32 = 18.0;
    /// Rank number on a card.
    pub const FONT_RANK: f32 = 30.0;
    /// Title on the card picture while the texture is not ready.
    pub const FONT_CARD_PIC_TITLE: f32 = 18.0;
    /// Facts, episode and progress lines of the open card (REQ-STY-005 資訊文字).
    pub const FONT_CARD_LINE: f32 = 16.0;

    // --- 間距 ---
    /// Left margin of the billboard text (REQ-UX-001 layout, unchanged).
    pub const MARGIN: f32 = 32.0;
    /// Space between two top bar items (REQ-STY-002).
    pub const BAR_GAP: f32 = 6.0;
    /// Top bar item padding left and right (REQ-STY-002).
    pub const BAR_ITEM_PAD_X: f32 = 16.0;
    /// Space between two cards of a row (REQ-STY-003).
    pub const CARD_GAP: f32 = 8.0;
    /// Web scrollbar width, kept in the card width formula (REQ-STY 卡片寬度的公式).
    pub const SCROLLBAR_W: f32 = 15.0;
    /// Space between the cards of a row and the title of the next row (REQ-STY-003).
    pub const ROW_GAP: f32 = 32.0;
    /// Space between a row title and its cards (REQ-STY-003).
    pub const ROW_TITLE_GAP: f32 = 10.0;
    /// Progress bar on a card: its bottom this far above the card bottom (REQ-STY-004: 0 to 3).
    pub const PROGRESS_BOTTOM: f32 = 2.0;
    /// Inner padding of the open card (design).
    pub const CARD_PAD: f32 = 16.0;
    /// Space between the buttons of the open card (REQ-STY-005).
    pub const CARD_BTN_GAP: f32 = 8.0;
    /// Inner padding of a round card button: the icon is 38 − 2 × 8 wide (REQ-STY-005).
    pub const CARD_BTN_PAD: f32 = 8.0;
    /// Space between the buttons and the first text line of the open card (design).
    pub const CARD_TEXT_GAP: f32 = 12.0;
    /// Line pitch of the open card text: 20.8 (REQ-STY-005 類型文字), rounded.
    pub const CARD_LINE_H: f32 = 21.0;
    /// Space between a round card button and its keyboard focus ring (UX-MYLIST).
    pub const CARD_FOCUS_GAP: f32 = 3.0;

    // --- 圓角 ---
    /// Top bar item, its background and its focus ring (REQ-STY-002).
    pub const RADIUS_BAR_ITEM: f32 = 24.0;
    /// Background of the 瀏覽 menu.
    pub const RADIUS_MENU: f32 = 4.0;
    /// Focus ring of a 瀏覽 menu item.
    pub const RADIUS_MENU_FOCUS: f32 = 4.0;
    /// Focus ring of a billboard button: the egui button radius (REQ-STY-010).
    pub const RADIUS_BILLBOARD_FOCUS: f32 = 2.0;
    /// Background of a row arrow.
    pub const RADIUS_ARROW: f32 = 4.0;
    /// Box behind a rank number.
    pub const RADIUS_RANK: f32 = 4.0;
    /// The open card, its shadow and the top corners of its picture (REQ-STY-005).
    pub const RADIUS_CARD: f32 = 6.0;

    // --- 尺寸 ---
    /// Top bar item height (REQ-STY-002: padding 10, line 24, padding 10).
    pub const BAR_ITEM_H: f32 = 44.0;
    /// Width of one top bar text character that is not CJK, over the font size (design: the
    /// measured average of the item labels).
    pub const BAR_NARROW_CHAR: f32 = 0.35;
    /// Focus ring line width (REQ-STY-010).
    pub const FOCUS_W: f32 = 2.0;
    /// Height of the billboard on the home page.
    pub const BILLBOARD_H: f32 = 320.0;
    /// Height of an item of the 瀏覽 menu.
    pub const MENU_ITEM_H: f32 = 36.0;
    /// Width of the add button of M6 at the right end of the top bar.
    pub const ADD_BUTTON_W: f32 = 148.0;
    /// The add button with its gap (`add_rect`, the room it takes from the items).
    pub const ADD_W: f32 = ADD_BUTTON_W + BAR_GAP;
    /// Progress bar on a card: width over the card width (REQ-STY-004).
    pub const PROGRESS_W: f32 = 0.6;
    /// Progress bar height, on the card and on the open card (REQ-STY-004).
    pub const PROGRESS_H: f32 = 3.0;
    /// The round buttons of the open card (REQ-STY-005).
    pub const CARD_BTN: f32 = 38.0;
    /// The play button of the open card (REQ-STY-005).
    pub const CARD_PLAY: f32 = 34.0;
    /// Shadow of the open card: down this far (REQ-STY-005).
    pub const CARD_SHADOW_Y: i8 = 3;
    /// Shadow of the open card: blur width (REQ-STY-005).
    pub const CARD_SHADOW_BLUR: u8 = 10;
}

pub mod detail {
    use eframe::egui::Color32;

    // --- 顏色 ---
    // Neutral colours, the same values as in `browse.rs` (REQ-BRW-072).
    /// Focus ring of an episode line and the watched part of its progress bar.
    pub const ACCENT: Color32 = Color32::from_gray(225);
    /// Secondary text: key hints, meta line, episode number, length, synopsis.
    pub const DIM: Color32 = Color32::from_gray(160);
    /// Unwatched part of the episode progress bar.
    pub const TRACK: Color32 = Color32::from_gray(90);
    /// Background of the details panel.
    pub const PANEL_BG: Color32 = Color32::from_gray(24);
    /// Dark layer over the page under the details panel.
    pub const SCRIM: Color32 = Color32::from_black_alpha(190);
    /// Tint of the header backdrop image.
    pub const BACKDROP_TINT: Color32 = Color32::from_gray(110);
    /// Header fill when there is no backdrop image.
    pub const HEADER_BG: Color32 = Color32::from_gray(40);
    /// Dark band at the bottom of the header, behind the title and play button.
    pub const HEADER_SHADE: Color32 = Color32::from_black_alpha(110);
    /// Background of the focused episode line.
    pub const EP_BG_FOCUSED: Color32 = Color32::from_gray(60);
    /// Background of an episode line that is not focused.
    pub const EP_BG: Color32 = Color32::from_gray(32);
    /// Episode still placeholder when there is no image.
    pub const STILL_BG: Color32 = Color32::from_gray(70);
    // Button row, progress and info lines (UX-DETAIL-FILL, `docs/design/UX-DETAIL-FILL.md`).
    // Button values: `docs/qa/NF-OBS-TRAILER.md` item 23 (white play button, grey round buttons).
    /// Play button: fill and its text and triangle.
    pub const PLAY_BG: Color32 = Color32::WHITE;
    pub const PLAY_FG: Color32 = Color32::BLACK;
    /// Play button under the mouse.
    pub const PLAY_BG_HOVER: Color32 = Color32::from_gray(205);
    /// Round button (我的清單): fill rgba(42, 42, 42, 0.6), and under the mouse.
    pub const ROUND_BG: Color32 = Color32::from_rgba_unmultiplied_const(42, 42, 42, 153);
    pub const ROUND_BG_HOVER: Color32 = Color32::from_rgba_unmultiplied_const(80, 80, 80, 200);
    /// Ring and icon of a round button.
    pub const ROUND_RING: Color32 = Color32::from_gray(170);
    pub const ROUND_ICON: Color32 = Color32::WHITE;
    /// Minutes text right of the details progress bar (REQ-UX-077).
    pub const PROGRESS_TEXT: Color32 = Color32::from_gray(210);
    /// Info lines (REQ-UX-078): year and kind text, the rating reason.
    pub const FACT: Color32 = Color32::from_gray(190);
    /// Frame of the quality mark and of the rating box.
    pub const BADGE_RING: Color32 = Color32::from_gray(150);

    // --- 字級 ---
    /// Title in the header.
    pub const FONT_TITLE: f32 = 32.0;
    /// Label of the play button (16px, NF-OBS-TRAILER item 23).
    pub const FONT_PLAY: f32 = 16.0;
    /// Minutes text of the progress line (REQ-UX-077).
    pub const FONT_PROGRESS: f32 = 16.0;
    /// Info lines: year, kind text, rating reason (REQ-UX-078).
    pub const FONT_FACT: f32 = 16.0;
    /// Quality mark and rating in their frames.
    pub const FONT_BADGE: f32 = 13.0;
    /// "第 N 季第 M 集：集名" over the synopsis (REQ-UX-067).
    pub const FONT_EP_HEAD: f32 = 18.0;
    /// Key hints next to the play button.
    pub const FONT_KEYS: f32 = 15.0;
    /// Synopsis of the title.
    pub const FONT_SYNOPSIS: f32 = 16.0;
    /// "集數" heading (REQ-UX-013).
    pub const FONT_HEADING: f32 = 22.0;
    /// Loading text of the season list and the episode list.
    pub const FONT_STATUS: f32 = 16.0;
    /// Season drop-down list: selected text and entries.
    pub const FONT_SEASON: f32 = 16.0;
    /// Episode number in an episode line.
    pub const FONT_EP_NUM: f32 = 22.0;
    /// Episode length in an episode line.
    pub const FONT_EP_LEN: f32 = 15.0;
    /// Episode title in an episode line.
    pub const FONT_EP_TITLE: f32 = 17.0;
    /// Episode synopsis in an episode line.
    pub const FONT_EP_SYNOPSIS: f32 = 14.0;

    // --- 間距 ---
    /// Side margin of the panel content (and around the panel).
    pub const MARGIN: f32 = 32.0;
    /// Space between the buttons of the button row (REQ-UX-079).
    pub const BUTTON_GAP: f32 = 8.0;
    /// Space between the last button and the key hints.
    pub const KEYS_GAP: f32 = 16.0;
    /// Space between the header bottom and the button row bottom.
    pub const ROW_BOTTOM: f32 = 16.0;
    /// Space between the progress line and the button row, and between the title and the
    /// progress line (or the button row without one).
    pub const PROGRESS_GAP: f32 = 12.0;
    /// Space between the progress bar and its minutes text.
    pub const PROGRESS_TEXT_GAP: f32 = 12.0;
    /// Space between the parts of an info line, and between the 2 lines.
    pub const FACT_GAP: f32 = 8.0;
    pub const FACT_LINE_GAP: f32 = 6.0;
    /// Inner side space of the quality mark and of the rating box.
    pub const BADGE_PAD: f32 = 6.0;

    // --- 圓角 ---
    /// Details panel background.
    pub const RADIUS_PANEL: f32 = 8.0;
    /// Header fill when there is no backdrop image.
    pub const RADIUS_HEADER: f32 = 8.0;
    /// Episode line background and focus ring.
    pub const RADIUS_EP: f32 = 4.0;
    /// Play button and its keyboard focus ring (`ACCENT`, 4px, NF-OBS-TRAILER item 23).
    pub const RADIUS_BUTTON_FOCUS: f32 = 4.0;
    /// Quality mark and rating box.
    pub const RADIUS_BADGE: f32 = 3.0;
    /// Episode still placeholder.
    pub const RADIUS_STILL: f32 = 2.0;

    // --- 尺寸 ---
    /// Widest panel.
    pub const PANEL_W: f32 = 1000.0;
    /// Backdrop band at the top of the panel, with the title, the progress line and the button
    /// row.
    pub const HEADER_H: f32 = 220.0;
    /// Dark band at the bottom of the header (`HEADER_SHADE`).
    pub const HEADER_SHADE_H: f32 = 120.0;
    /// Play button: height and least width (124x40, NF-OBS-TRAILER item 23); the triangle and
    /// the side spaces.
    pub const BUTTON_H: f32 = 40.0;
    pub const PLAY_MIN_W: f32 = 124.0;
    pub const PLAY_ICON: f32 = 14.0;
    pub const PLAY_PAD: f32 = 18.0;
    /// Round button diameter (38, NF-OBS-TRAILER item 23).
    pub const ROUND: f32 = 38.0;
    /// Details progress bar (REQ-UX-077): width and height.
    pub const PROGRESS_W: f32 = 240.0;
    pub const PROGRESS_H: f32 = 4.0;
    /// Left column of the info area (REQ-UX-067): part of the content width. The right column
    /// (REQ-UX-012) starts `COL_GAP` right of it.
    pub const LEFT_COL: f32 = 0.62;
    pub const COL_GAP: f32 = 32.0;
    /// Right column lines: font, the space between them.
    pub const FONT_RIGHT: f32 = 15.0;
    pub const RIGHT_LINE_GAP: f32 = 10.0;
    /// One episode line, and its still (16:9).
    pub const EP_H: f32 = 92.0;
    /// Width of the episode still.
    pub const STILL_W: f32 = 144.0;
    /// Height of the episode still.
    pub const STILL_H: f32 = 81.0;
}

pub mod profile {
    use eframe::egui::Color32;

    // Layout and values: `docs/design/UX-STYLE-PROFILE.md` (REQ-STY-009, 010). Every window size
    // uses the same values, the group centred: **[不確定]**, REQ-STY-009 (only 913×901 measured).

    // --- 顏色 ---
    /// Primary text: title, initials, badges, hovered or focused name, close label, error, PIN dialog.
    pub const FG: Color32 = Color32::WHITE;
    /// Profile name not hovered or focused, hint and busy text: rgba(255, 255, 255, 0.7).
    pub const NAME: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 179);
    /// PIN dialog hint text.
    pub const DIM: Color32 = Color32::from_gray(160);
    /// Border of the PIN field.
    pub const ACCENT: Color32 = Color32::from_gray(225);
    /// Full-screen background of the profile menu: rgb(0, 0, 0), no gradient.
    pub const BG: Color32 = Color32::BLACK;
    /// Profile button background under the mouse: rgba(255, 255, 255, 0.1).
    pub const BTN_HOVER_BG: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 26);
    /// Close button background (the 管理設定檔 style): rgba(0, 0, 0, 0.7).
    pub const CLOSE_BG: Color32 = Color32::from_black_alpha(179);
    /// Close button background under the mouse (design: visible on the black background).
    pub const CLOSE_HOVER_BG: Color32 = BTN_HOVER_BG;
    /// Avatar fill when there is no profile picture.
    pub const TILE_BG: Color32 = Color32::from_gray(70);
    /// Background of an avatar badge ("PIN 鎖", "兒童", "使用中"): rgba(0, 0, 0, 0.7).
    pub const BADGE_BG: Color32 = Color32::from_black_alpha(179);
    /// Dark layer behind the PIN dialog.
    pub const PIN_SCRIM: Color32 = Color32::from_black_alpha(160);
    /// Background of the PIN dialog.
    pub const PIN_PANEL_BG: Color32 = Color32::from_gray(36);
    /// Background of the PIN input field.
    pub const PIN_FIELD_BG: Color32 = Color32::from_gray(20);

    // --- 字級 ---
    /// Menu title (weight 700: the bold face when there is one).
    pub const FONT_TITLE: f32 = 32.0;
    /// First character of the name on an avatar without a picture.
    pub const FONT_INITIAL: f32 = 32.0;
    /// Avatar badge text.
    pub const FONT_BADGE: f32 = 11.0;
    /// Profile name under an avatar (weight 500: the regular face).
    pub const FONT_NAME: f32 = 14.0;
    /// Close button label (weight 500: the regular face).
    pub const FONT_CLOSE: f32 = 16.0;
    /// Key hint under the close row.
    pub const FONT_HINT: f32 = 14.0;
    /// Busy and error text under the hint.
    pub const FONT_STATUS: f32 = 16.0;
    /// Labels of the PIN dialog OK and cancel buttons.
    pub const FONT_BUTTON: f32 = 17.0;
    /// Title of the PIN dialog.
    pub const FONT_PIN_TITLE: f32 = 22.0;
    /// Mask characters in the PIN field.
    pub const FONT_PIN_MASK: f32 = 26.0;
    /// Hint or error message in the PIN dialog.
    pub const FONT_PIN_MSG: f32 = 17.0;

    // --- 間距 ---
    /// Gap between profile buttons, across and down.
    pub const GAP: f32 = 8.0;
    /// Padding inside a profile button (the avatar is at its top left + this).
    pub const BTN_PAD: f32 = 12.0;
    /// Avatar bottom to the name box (observed 913×901).
    pub const AVATAR_NAME_GAP: f32 = 11.0;
    /// Title bottom to the profile buttons (observed).
    pub const TITLE_GAP: f32 = 16.0;
    /// Profile buttons bottom to the close row (observed).
    pub const CLOSE_GAP: f32 = 36.0;
    /// Close button padding: top and bottom, left and right.
    pub const CLOSE_PAD: [f32; 2] = [6.0, 16.0];
    /// The group sits this much below the vertical centre (title y 363 at 913×901, observed).
    pub const GROUP_DROP: f32 = 40.0;
    /// Least space at the window sides and top.
    pub const EDGE: f32 = 24.0;
    /// Close row bottom to the hint centre, and hint centre to the status centre.
    pub const LINE_STEP: f32 = 28.0;
    /// Badge padding: left and right, top and bottom; inset from the avatar edge.
    pub const BADGE_PAD: [f32; 2] = [4.0, 1.0];
    pub const BADGE_INSET: f32 = 3.0;

    // --- 圓角 ---
    /// Profile button background and its focus ring.
    pub const RADIUS_BTN: f32 = 16.0;
    /// Avatar picture or fill.
    pub const RADIUS_AVATAR: f32 = 12.0;
    /// Close button (half its height: a pill).
    pub const RADIUS_CLOSE: f32 = 20.0;
    /// Avatar badge.
    pub const RADIUS_BADGE: f32 = 3.0;
    /// PIN dialog panel.
    pub const RADIUS_PIN_PANEL: f32 = 10.0;
    /// PIN input field fill and border.
    pub const RADIUS_PIN_FIELD: f32 = 6.0;

    // --- 尺寸 ---
    /// Profile button (width, height).
    pub const BTN: [f32; 2] = [96.0, 125.0];
    /// Side of the square avatar.
    pub const AVATAR: f32 = 72.0;
    /// Height of the name box.
    pub const NAME_H: f32 = 18.0;
    /// Height of the title box (line height 38.4).
    pub const TITLE_H: f32 = 38.0;
    /// Height of the close button.
    pub const CLOSE_H: f32 = 40.0;
    // The keyboard focus ring: `browse_home::focus_ring` with `home::FOCUS` and `home::FOCUS_W`.
}

pub mod services {
    use eframe::egui::{self, Color32};

    // --- 顏色 ---
    /// Text color of titles, item labels and errors on the services screens.
    pub const FG: Color32 = Color32::WHITE;
    /// Hint text color (key hints, secondary lines) on the services screens.
    pub const DIM: Color32 = Color32::from_gray(160);
    /// Focus ring color of the selected item in the add-service list.
    pub const ACCENT: Color32 = Color32::from_gray(225);
    /// Full-screen background of the remove/add service dialogs.
    pub const BG: Color32 = Color32::from_gray(18);
    /// Fill of one item in the add-service list.
    pub const ITEM_BG: Color32 = Color32::from_gray(45);

    // --- 字級 ---
    /// Label size of the buttons drawn by `browse_services::button`.
    pub const FONT_BUTTON: f32 = 17.0;
    /// First line of the empty home page ("沒有加入的服務。").
    pub const FONT_EMPTY_TITLE: f32 = 24.0;
    /// Second line of the empty home page (how to add a service back).
    pub const FONT_EMPTY_HINT: f32 = 18.0;
    /// Title of the remove and add dialogs.
    pub const FONT_TITLE: f32 = 30.0;
    /// Body line of the remove dialog (what disappears).
    pub const FONT_BODY: f32 = 18.0;
    /// KEEP_LOGIN line of the remove dialog.
    pub const FONT_KEEP_LOGIN: f32 = 20.0;
    /// Key hint line of the remove and add dialogs.
    pub const FONT_KEYS: f32 = 16.0;
    /// Service label in one add-service list item.
    pub const FONT_ITEM: f32 = 20.0;
    /// Error line under the dialogs (write failed).
    pub const FONT_ERROR: f32 = 18.0;

    // --- 間距 ---
    /// Vertical gap between items in the add-service list.
    pub const ITEM_GAP: f32 = 12.0;

    // --- 圓角 ---
    /// Corner radius of an add-service list item (fill and focus ring).
    pub const ITEM_RADIUS: f32 = 6.0;

    // --- 尺寸 ---
    /// Width of one item in the add-service list.
    pub const ITEM_W: f32 = 320.0;
    /// Height of one item in the add-service list.
    pub const ITEM_H: f32 = 48.0;
    /// Focus ring stroke width of the selected add-service item.
    pub const FOCUS_STROKE_W: f32 = 3.0;
    /// Width of the remove button of a home section (height comes from the caller).
    pub const REMOVE_BUTTON_W: f32 = 170.0;
    /// Size of the add button on the empty home page.
    pub const ADD_BUTTON_SIZE: egui::Vec2 = egui::Vec2::new(180.0, 44.0);
    /// Size of the dialog buttons (移除, 取消, 關閉).
    pub const DIALOG_BUTTON_SIZE: egui::Vec2 = egui::Vec2::new(150.0, 42.0);
}

pub mod relogin {
    use eframe::egui::{self, Color32};

    // --- 顏色 ---
    /// Dim overlay behind the re-login panel.
    pub const OVERLAY_BG: Color32 = Color32::from_black_alpha(200);
    /// Fill of the re-login panel.
    pub const PANEL_BG: Color32 = Color32::from_gray(32);
    /// Instruction line ("在終端機執行下面的指令…") of the re-login panel.
    pub const TEXT_BODY: Color32 = Color32::from_gray(200);
    /// Status line (checking, still not logged in) of the re-login panel.
    pub const TEXT_STATUS: Color32 = Color32::from_gray(160);

    // --- 字級 ---
    /// Title line ("請重新登入 <service>") of the re-login panel.
    pub const FONT_TITLE: f32 = 24.0;
    /// Instruction line of the re-login panel.
    pub const FONT_BODY: f32 = 17.0;
    /// Login command line (monospace) of the re-login panel.
    pub const FONT_COMMAND: f32 = 20.0;
    /// Status line of the re-login panel.
    pub const FONT_STATUS: f32 = 16.0;
    /// Label size of the 重新檢查 and 取消 buttons.
    pub const FONT_BUTTON: f32 = 17.0;

    // --- 間距 ---
    /// Left padding of the text and buttons inside the re-login panel.
    pub const PANEL_PAD_X: f32 = 32.0;
    /// Distance from the panel top to the center of the first text line.
    pub const PANEL_PAD_TOP: f32 = 36.0;
    /// Extra gap added after each text line (line pitch = font size + this).
    pub const LINE_GAP: f32 = 18.0;

    // --- 圓角 ---
    /// Corner radius of the re-login panel.
    pub const PANEL_RADIUS: f32 = 8.0;

    // --- 尺寸 ---
    /// Maximum width of the re-login panel.
    pub const PANEL_MAX_W: f32 = 640.0;
    /// Height of the re-login panel.
    pub const PANEL_H: f32 = 300.0;
    /// Size of the 重新檢查（Enter） button.
    pub const CHECK_BUTTON_SIZE: egui::Vec2 = egui::Vec2::new(180.0, 40.0);
    /// Size of the 取消（Esc） button.
    pub const CANCEL_BUTTON_SIZE: egui::Vec2 = egui::Vec2::new(140.0, 40.0);
}

pub mod player {
    use eframe::egui::{self, Color32};

    // --- 顏色 ---
    /// Neutral colours only (REQ-PLAY-115): dark grey bar, white text, light grey accent.
    /// Control bar background (`player_bar::draw_bar`) and the back button at rest (`draw_back`).
    pub const BAR_BG: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 225);
    /// Selection colour (`set_style`, the volume slider fill), outline and fill of the
    /// next-episode widgets.
    pub const ACCENT: Color32 = Color32::from_gray(225);
    /// Control bar icons and the back button arrow (REQ-STY-008).
    pub const ICON: Color32 = Color32::WHITE;
    /// Round fill of a control bar button under the mouse: rgba(255, 255, 255, 0.15).
    pub const BUTTON_HOVER_BG: Color32 = Color32::from_rgba_premultiplied(38, 38, 38, 38);
    /// Round fill of a control bar button while pressed: rgba(255, 255, 255, 0.3).
    pub const BUTTON_PRESS_BG: Color32 = Color32::from_rgba_premultiplied(77, 77, 77, 77);
    /// Progress track: the part not played (REQ-STY-008), rgb(128, 128, 128).
    pub const TRACK_BG: Color32 = Color32::from_gray(128);
    /// Progress track: the buffered part, rgb(211, 211, 211), from 0 to `View::buffered_end`
    /// (PLAY-BUFFER-BAR).
    pub const TRACK_BUFFERED: Color32 = Color32::from_gray(211);
    /// Progress track: the played part (a brand colour on the web, neutral here).
    pub const TRACK_PLAYED: Color32 = Color32::WHITE;
    /// Progress knob.
    pub const KNOB: Color32 = Color32::WHITE;
    /// Remaining time and title text.
    pub const BAR_TEXT: Color32 = Color32::WHITE;
    /// Back button under the mouse.
    pub const BACK_HOVER: Color32 = Color32::from_rgba_premultiplied(60, 60, 60, 235);
    /// `ui::set_style`: rail of the volume slider (inactive widget fill).
    pub const SLIDER_RAIL: Color32 = Color32::from_gray(90);
    /// `ui::set_style`: inactive widget fill (`bg_fill` overridden by `SLIDER_RAIL` afterwards).
    pub const WIDGET_INACTIVE_BG: Color32 = Color32::from_gray(55);
    /// `ui::set_style`: widget fill under the mouse.
    pub const WIDGET_HOVERED_BG: Color32 = Color32::from_gray(80);
    /// `ui::set_style`: widget fill while pressed.
    pub const WIDGET_ACTIVE_BG: Color32 = Color32::from_gray(105);
    /// `ui::set_style`: window fill.
    pub const WINDOW_FILL: Color32 = Color32::from_gray(32);
    /// `ui::draw_notice`: box behind the short message at the top of the video.
    pub const NOTICE_BG: Color32 = Color32::from_black_alpha(200);
    /// `ui::draw_e123`: box behind the E123 message and its buttons.
    pub const E123_BG: Color32 = Color32::from_black_alpha(200);
    /// `ui::draw_message`: box behind an error message on the video.
    pub const MESSAGE_BG: Color32 = Color32::from_black_alpha(200);
    /// `ui::wait_screen`: box behind the start-wait message.
    pub const WAIT_BG: Color32 = Color32::from_black_alpha(220);
    /// `ui::post_play_pass`: back button at rest.
    pub const POST_PLAY_BG: Color32 = Color32::from_gray(40);
    /// `ui::post_play_pass`: back button under the mouse.
    pub const POST_PLAY_HOVER: Color32 = Color32::from_gray(70);

    // --- 字級 ---
    /// `ui::draw_notice` message text.
    pub const FONT_NOTICE: f32 = 20.0;
    /// `ui::draw_e123` message text.
    pub const FONT_E123: f32 = 22.0;
    /// `ui::draw_e123` retry and close button labels.
    pub const FONT_E123_BUTTON: f32 = 18.0;
    /// `ui::post_play_pass` back button text.
    pub const FONT_POST_PLAY: f32 = 18.0;
    /// `ui::draw_message` message text.
    pub const FONT_MESSAGE: f32 = 22.0;
    /// `ui::wait_screen` message text.
    pub const FONT_WAIT: f32 = 20.0;

    // --- 間距 ---
    /// Room between the lowest subtitle row and the top of the shown control bar (REQ-UX-026).
    pub const SUB_BAR_GAP: f32 = 8.0;
    /// Post-play back button: margin from the top left corner.
    pub const POST_PLAY_MARGIN: f32 = 16.0;
    /// Post-play back button: padding left and right of the arrow and text.
    pub const POST_PLAY_PAD: f32 = 12.0;
    /// `ui::draw_e123`: gap between the message and the buttons, and between the 2 buttons.
    pub const E123_GAP: f32 = 16.0;
    /// `ui::draw_e123`: inner padding of the box (x, y).
    pub const E123_PAD: egui::Vec2 = egui::Vec2::new(16.0, 12.0);

    // --- 圓角 ---
    /// Back button of the embedded player.
    pub const RADIUS_BACK: f32 = 6.0;
    /// The 2 bars of the pause icon.
    pub const RADIUS_PAUSE_ICON: f32 = 1.0;
    /// Front card outline of the episodes icon.
    pub const RADIUS_EPISODES_ICON: f32 = 1.0;
    /// `ui::draw_notice` box.
    pub const RADIUS_NOTICE: f32 = 6.0;
    /// `ui::draw_e123` box.
    pub const RADIUS_E123: f32 = 8.0;
    /// `ui::post_play_pass` back button.
    pub const RADIUS_POST_PLAY: f32 = 6.0;
    /// `ui::draw_message` box.
    pub const RADIUS_MESSAGE: f32 = 8.0;
    /// `ui::wait_screen` box.
    pub const RADIUS_WAIT: f32 = 8.0;

    // --- 尺寸 ---
    /// Post-play back button height.
    pub const POST_PLAY_HEIGHT: f32 = 40.0;
    /// Post-play back button: room for the arrow.
    pub const POST_PLAY_ARROW: f32 = 22.0;
    /// `ui::draw_e123`: size of the retry and close buttons.
    pub const E123_BUTTON: egui::Vec2 = egui::Vec2::new(170.0, 40.0);

    /// Control bar, progress bar and back button sizes of one width band (REQ-STY-008, design:
    /// `docs/design/UX-STYLE-PLAYER.md` 2). All in logical points.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct BarStyle {
        /// Button width and height (square). The back button has the same size.
        pub button: f32,
        /// Button row: distance from the window left and right.
        pub edge_x: f32,
        /// Button row: distance from its bottom to the window bottom.
        pub edge_bottom: f32,
        /// Gap between 2 buttons on the same side.
        pub gap: f32,
        /// Gap left of the audio and subtitle button.
        pub gap_panel: f32,
        /// Volume slider width.
        pub slider_w: f32,
        /// Gap between the mute button and the volume slider.
        pub slider_gap: f32,
        /// Progress track height.
        pub track_h: f32,
        /// Progress track and played fill corner radius (round ends).
        pub track_radius: f32,
        /// From the progress track centre down to the button row top.
        pub track_gap: f32,
        /// From the control bar top down to the progress track centre.
        pub bar_top_pad: f32,
        /// Extra click room above and below the progress track.
        pub track_hit: f32,
        /// Progress knob diameter.
        pub knob: f32,
        /// Remaining time font size.
        pub font_time: f32,
        /// Gap between the track right end and the remaining time.
        pub time_gap: f32,
        /// Title font size.
        pub font_title: f32,
        /// Back button: distance from the window left and top.
        pub back_edge: f32,
        /// Icon half width: icon shapes are drawn in units of this.
        pub icon: f32,
        /// Icon line width.
        pub icon_stroke: f32,
        /// "10" inside the back and forward 10 s icons.
        pub font_icon_10: f32,
        /// Corner radius of the speech bubble of the audio and subtitle icon.
        pub radius_bubble: f32,
    }

    impl BarStyle {
        /// Control bar height: bottom margin, buttons, track gap, room above the track.
        pub fn height(&self) -> f32 {
            self.edge_bottom + self.button + self.track_gap + self.bar_top_pad
        }
    }

    /// Narrow values (band 1, web 1248×591).
    pub const BAR_NARROW: BarStyle = BarStyle {
        button: 35.0,
        edge_x: 16.0,
        edge_bottom: 24.0,
        gap: 30.0,
        gap_panel: 54.0,
        slider_w: 88.0,
        slider_gap: 6.0,
        track_h: 3.0,
        track_radius: 1.5,
        track_gap: 19.0,
        bar_top_pad: 13.0,
        track_hit: 6.0,
        knob: 12.0,
        font_time: 12.8,
        time_gap: 13.0,
        font_title: 16.0,
        back_edge: 24.0,
        icon: 11.0,
        icon_stroke: 1.8,
        font_icon_10: 8.0,
        radius_bubble: 1.65,
    };

    /// Wide values (bands 2 and 3, web 1888×951).
    pub const BAR_WIDE: BarStyle = BarStyle {
        button: 44.0,
        edge_x: 20.0,
        edge_bottom: 30.0,
        gap: 38.0,
        gap_panel: 68.0,
        slider_w: 110.0,
        slider_gap: 8.0,
        track_h: 4.0,
        track_radius: 2.0,
        track_gap: 24.0,
        bar_top_pad: 16.0,
        track_hit: 8.0,
        knob: 15.0,
        font_time: 16.0,
        time_gap: 16.0,
        font_title: 20.0,
        back_edge: 30.0,
        icon: 14.0,
        icon_stroke: 2.2,
        font_icon_10: 10.0,
        radius_bubble: 2.1,
    };

    /// The control bar values for a window inner width `w`: narrow in band 1, wide in bands 2
    /// and 3 (lead decision, UX-STYLE-PLAYER 2).
    pub fn bar_style(w: f32) -> &'static BarStyle {
        if super::band(w) == 1 { &BAR_NARROW } else { &BAR_WIDE }
    }
}

pub mod player_menu {
    use eframe::egui::Color32;

    // --- 顏色 ---
    /// Audio and subtitle panel background.
    pub const PANEL_BG: Color32 = Color32::from_gray(32);
    /// Panel frame stroke.
    pub const FRAME_LINE: Color32 = Color32::from_gray(70);
    /// Highlighted (focused or hovered) item background.
    pub const HIGHLIGHT: Color32 = Color32::from_gray(70);
    /// Column head text ("音軌", "字幕").
    pub const HEAD_TEXT: Color32 = Color32::from_gray(170);
    /// "載入中…" row text while the subtitle list loads.
    pub const LOADING_TEXT: Color32 = Color32::from_gray(160);
    /// "台灣用語" switch text when it cannot be used.
    pub const DISABLED_TEXT: Color32 = Color32::from_gray(120);

    // --- 字級 ---
    /// Column head text.
    pub const FONT_HEAD: f32 = 14.0;
    /// Item text (track names).
    pub const FONT_ITEM: f32 = 16.0;
    /// "載入中…" row text.
    pub const FONT_LOADING: f32 = 16.0;
    /// "台灣用語" switch text.
    pub const FONT_SWITCH: f32 = 15.0;

    // --- 間距 ---
    /// Panel bottom: this far above the panel button.
    pub const ANCHOR_GAP: f32 = 6.0;
    /// Inner margin and stroke of the panel frame.
    /// Inner margin of the panel frame (also in the list height limit).
    pub const PAD: f32 = 8.0;
    /// Free space between the window top and a full-height panel.
    pub const TOP_GAP: f32 = 16.0;
    /// Space after each column (between the audio and subtitle columns).
    pub const COLUMN_GAP: f32 = 8.0;

    // --- 圓角 ---
    /// Panel frame.
    pub const RADIUS_PANEL: f32 = 4.0;
    /// Highlighted item background.
    pub const RADIUS_HIGHLIGHT: f32 = 3.0;

    // --- 尺寸 ---
    /// Width of one column item.
    pub const ITEM_W: f32 = 180.0;
    /// Width of one speed menu item (UX-SPEED): `✓ 1.25 倍` and its margins.
    pub const SPEED_ITEM_W: f32 = 120.0;
    /// Height of one column item (also the column head and the "台灣用語" switch).
    pub const ITEM_H: f32 = 28.0;
    /// Stroke width of the panel frame (also in the list height limit).
    pub const STROKE: f32 = 1.0;
}

pub mod player_next {
    use eframe::egui::{self, Color32};

    // --- 顏色 ---
    /// Episode panel background.
    pub const PANEL_BG: Color32 = Color32::from_gray(32);
    /// Panel and prompt stroke, highlighted episode row.
    pub const LINE: Color32 = Color32::from_gray(70);
    /// Secondary text: next season, runtimes, key hint, prompt detail.
    pub const DIM: Color32 = Color32::from_gray(160);
    /// `flat_button` at rest (countdown and prompt buttons).
    pub const BUTTON_BG: Color32 = Color32::from_gray(55);
    /// `flat_button` under the mouse.
    pub const BUTTON_HOVER: Color32 = Color32::from_gray(80);
    /// Still-watching prompt background.
    pub const PROMPT_BG: Color32 = Color32::from_black_alpha(230);

    // --- 字級 ---
    /// `flat_button` label.
    pub const FONT_FLAT_BUTTON: f32 = 17.0;
    /// Episode panel head ("選集　<season>").
    pub const FONT_PANEL_HEAD: f32 = 18.0;
    /// Episode panel head note ("之後：<next season>").
    pub const FONT_PANEL_NOTE: f32 = 14.0;
    /// Episode row number and title.
    pub const FONT_EPISODE: f32 = 16.0;
    /// Episode row runtime.
    pub const FONT_RUNTIME: f32 = 14.0;
    /// Key hint below the episode list.
    pub const FONT_HINT: f32 = 13.0;
    /// Still-watching prompt title.
    pub const FONT_PROMPT_TITLE: f32 = 24.0;
    /// Still-watching prompt detail line.
    pub const FONT_PROMPT_TEXT: f32 = 15.0;

    // --- 間距 ---
    /// Episode panel inner margin.
    pub const PANEL_PAD: f32 = 8.0;
    /// Space between the episode list and the key hint.
    pub const HINT_GAP: f32 = 4.0;
    /// Countdown: gap between the "觀看片尾" and "下一集" buttons.
    pub const COUNTDOWN_GAP: f32 = 12.0;

    // --- 圓角 ---
    /// `flat_button` fill and outline.
    pub const RADIUS_BUTTON: f32 = 4.0;
    /// Episode panel frame.
    pub const RADIUS_PANEL: f32 = 4.0;
    /// Highlighted episode row.
    pub const RADIUS_ITEM: f32 = 3.0;
    /// Countdown fill inside the "下一集" button (`CornerRadius::same`).
    pub const RADIUS_COUNTDOWN_FILL: u8 = 1;
    /// Still-watching prompt box and outline.
    pub const RADIUS_PROMPT: f32 = 8.0;

    // --- 尺寸 ---
    /// Episode panel head row size.
    pub const PANEL_HEAD: egui::Vec2 = egui::Vec2::new(380.0, 30.0);
    /// Episode panel row size.
    pub const PANEL_ITEM: egui::Vec2 = egui::Vec2::new(380.0, 32.0);
    /// Countdown: width of the "觀看片尾" button.
    pub const COUNTDOWN_WATCH_W: f32 = 150.0;
    /// Countdown: width of the "下一集" button.
    pub const COUNTDOWN_NEXT_W: f32 = 170.0;
    /// Countdown: height of both buttons.
    pub const COUNTDOWN_H: f32 = 40.0;
    /// Still-watching prompt box size.
    pub const PROMPT_SIZE: egui::Vec2 = egui::Vec2::new(420.0, 170.0);
    /// Still-watching prompt: width of each button.
    pub const PROMPT_BUTTON_W: f32 = 150.0;
    /// Still-watching prompt: height of each button.
    pub const PROMPT_BUTTON_H: f32 = 40.0;
}

/// 「跳過片頭」按鈕（UX-SKIP，REQ-UX-030）。只用中性色（REQ-UX-050），和 `player_next` 的按鈕同一組灰階。
pub mod player_skip {
    use eframe::egui::{self, Color32};

    // --- 顏色 ---
    /// Button at rest (`player_next::BUTTON_BG`).
    pub const BG: Color32 = Color32::from_gray(55);
    /// Button under the mouse (`player_next::BUTTON_HOVER`).
    pub const HOVER: Color32 = Color32::from_gray(80);
    /// Outline: the button takes `Enter` (`player::ACCENT`).
    pub const ACCENT: Color32 = Color32::from_gray(225);
    /// Label.
    pub const TEXT: Color32 = Color32::WHITE;

    // --- 字級 ---
    pub const FONT: f32 = 17.0;

    // --- 尺寸與間距 ---
    /// Button size.
    pub const SIZE: egui::Vec2 = egui::Vec2::new(180.0, 40.0);
    /// Outline width.
    pub const STROKE: f32 = 2.0;
    /// Corner radius.
    pub const RADIUS: f32 = 4.0;
    /// Right edge of the button from the right edge of the video (as the countdown).
    pub const MARGIN_RIGHT: f32 = 24.0;
    /// Bottom edge of the button above the top of the control bar (as the countdown).
    pub const MARGIN_BOTTOM: f32 = 16.0;
}

pub mod subs {
    use eframe::egui::Color32;

    // --- 顏色 ---
    /// Drop shadow of subtitle text (rows whose box opacity is below `SHADOW_BELOW`).
    pub const SHADOW: Color32 = Color32::from_black_alpha(200);

    /// Subtitle row box: black at `alpha`, which comes from the box opacity setting at run time.
    pub const fn box_bg(alpha: u8) -> Color32 {
        Color32::from_black_alpha(alpha)
    }
}

/// Smooth scrolling of the browse screens and the long player menus (UX-SMOOTH-SCROLL,
/// REQ-UX-068, `docs/design/UX-SMOOTH-SCROLL.md` section 2). The web values are [待觀察]: only
/// these change after the observation.
pub mod scroll {
    use std::time::Duration;

    // --- 時間 ---
    /// One wheel step, a key move, the details page and the long menus.
    pub const STEP: Duration = Duration::from_millis(200);
    /// One page of a row (the row arrows, REQ-UX-003).
    pub const PAGE: Duration = Duration::from_millis(400);
}

/// Drag and fling scrolling (UX-FLICK-SCROLL, REQ-UX-069, `docs/design/UX-FLICK-SCROLL.md`).
pub mod flick {
    use std::time::Duration;

    // --- 距離 ---
    /// A press that moves more than this (logical pixels) is a drag, not a click. Same as the
    /// window drag of the player (REQ-PLAY-044, `ui.rs` `DRAG_START`) and egui's click limit
    /// (`max_click_dist`).
    pub const DRAG_START: f32 = 6.0;

    // --- 速度 ---
    /// Below this speed (logical pixels per second) a release does not fling.
    pub const MIN_SPEED: f32 = 200.0;
    /// Speeds above this count as this (a fling of at most `MAX_SPEED` x `FLING` / 3 points).
    pub const MAX_SPEED: f32 = 8000.0;

    // --- 時間 ---
    /// The speed of a release: the average over this time before it.
    pub const SPEED_WINDOW: Duration = Duration::from_millis(100);
    /// The longest fling (it stops sooner at an end of the page or row).
    pub const FLING: Duration = Duration::from_millis(1500);
    /// No touchpad `End` this long after its last move: the fingers left (lead decision 115).
    pub const PAN_TIMEOUT: Duration = Duration::from_millis(100);
}

pub mod test_window {
    use eframe::egui::Color32;

    // --- 顏色 ---
    /// Stand-in video area fill of the test-subs-render window.
    pub const VIDEO_BG: Color32 = Color32::from_gray(40);
}
