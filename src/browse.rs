//! Browse pages (B3): home rows, details, seasons and episodes, search.
//!
//! - Data comes from a `Source`: `Catalog` (real account, qa only) or `FakeSource` (JSON files,
//!   with a delay and failure windows, for development and tests).
//! - Services (TD-MULTISRC): a title is a `TitleKey` (service and id). The window holds one
//!   `Source` and one optional `Opener` per `ServiceId` (`Services`). A request goes to the
//!   source of its service; a title plays with the opener of its service (license and progress
//!   reports too, M3). A play start logs `play service=<name>` (REQ-MSV-020). A service
//!   without an opener shows `NOT_WIRED` and sends no play request.
//! - Search (M2, REQ-MSV-010～012): a term goes to every service at once (one search lane per
//!   service). The results are grouped by service, in the home section order, under the plain
//!   service name; the same title in two services stays in both groups. Each group shows when
//!   its own reply comes; a failed group shows "<service> 搜尋失敗" while the others show their
//!   results. A reply for an older term is dropped (one generation per service).
//! - Retry by key (review N2, REQ-UX-050): `F5` sends the failed parts of the page again (home
//!   sections, details, search groups), also while other sections or groups have content.
//! - Home sections (M1, REQ-MSV-001～004): one section per service, in `ServiceId` order
//!   (Netflix, then Disney+). Its title is the plain service name (`ServiceId::label`) in the
//!   normal text colour. Each section loads on its own (home and row requests have one worker
//!   lane per service): the first one ready shows first, the others show "載入中…", and a failed
//!   one shows its error and retry button while the others work. The same title in two services
//!   stays two titles, one in each section (REQ-MSV-003). Rows are ordered by `Row::rank`; the
//!   rank is never an index (D1-CATALOG review N4).
//! - Every catalog call runs on a worker thread. The UI thread never blocks: results come back
//!   on a channel and wake the UI with `request_repaint`. At most one request of each kind is
//!   in flight; a newer one waits and replaces any older waiting one.
//! - Each request carries the generation of its page. A result whose generation is no longer
//!   current (the user left the page, picked another season, typed another term, or the home
//!   was loaded again) is dropped. The home page stays in memory while details or search are
//!   open, so row pages for it are kept.
//! - Repaint only on input, on a finished request, on the search debounce timer, on the next
//!   `NFVIEW_UI_SCRIPT` action, and every 100 ms while a visible poster is still loading
//!   (REQ-BRW-061). There is no animation.
//! - Neutral colours (REQ-BRW-072): greys and the `ACCENT` light grey of `ui.rs`. No title
//!   logo images are requested.
//! - Playback (B3-PLAY): Enter on the details page (or a click on an episode or the play
//!   button) opens the title on a worker thread (`Opener`, then `Engine::start`) while the page
//!   shows "準備播放…" (`Esc` cancels). Then the playback screen (`ui::Player`) runs in this
//!   window. Back on the details page (`Esc`, `Q`, end of the last episode), `Engine::finish`
//!   has released the license, so the same title can play again at once (no E123).
//! - End of a movie (REQ-UX-034, DEF-PLAY-END-MOVIE): the player shows its post-play screen
//!   and keeps the engine (as while paused). "返回瀏覽", `Esc` or `Enter` there close it like
//!   `Esc` above; `Q` (`ui::QUIT`) finishes the engine (license released), then ends the
//!   program.
//! - Next episode (REQ-UX-035, DEF-UX-NEXT-TRANSITION): when the player closes with a next
//!   episode, the window keeps its fullscreen state and shows only an opaque transition screen
//!   with the episode name (`Transit`) until the next player opens: no details page, no episode
//!   list, no page input. `Esc` goes back to the details page; a failed start shows the error
//!   with "重試" and "返回". The log has one `next transition frame=` line per frame with the
//!   page draws since the start (0).
//! - Retry after E123 (G7-RETRY): the E123 screen of the player has a retry button (`Enter`).
//!   The player is dropped, then a start worker finishes the old engine (threads joined) and
//!   only then opens the title and starts a new engine (`retry_work`), with "準備播放…" (`Esc`
//!   cancels and goes back to the details page). A retry waits `ui::RETRY_GAP` after the start
//!   of the failed attempt.
//! - Ctrl-C (`interrupt`): on a browse page the program ends at once; while a title starts or
//!   plays, the start is cancelled or the engine is stopped and finished (license released)
//!   first; a second press then only prints a message (DEF-BROWSE-CTRLC). Exit code 130.
//! - Logs start with `[browse] t=<secs>`. They never contain a search term, an image URL query
//!   string, a cookie or a catalog response body. Catalog responses stay in memory (REQ-BRW-071).

use crate::browse_relogin::{self, Auth, Auths, Watch};
use crate::catalog_cache::{self, Cached};
use crate::catalog::{Billboard, CatalogError, CurrentEp, Details, Episode, Home, Image, Kind, Page, Row, RowId, RowOutcome, Season, TitleRef, PAGE};
use crate::engine::{self, Engine};
use crate::playreport::{self, PlayReport};
use crate::poster::{self, Posters};
pub use crate::service::{Res, Source};
use crate::service::{NavPage, PageError, Profile, ProfileError, Secret, ServiceId, TitleKey};
use crate::subs_render;
use crate::browse_details as details;
use crate::browse_home::{self as home, BarHit, BarView, Focus, Head, Lists, Nav};
use crate::browse_nav::{NavState, Tab};
use crate::browse_profile::{self as profile, MenuKey, Profiles};
use crate::browse_services::{self as svcset, Change, ServiceSet, SetKey};
use crate::{nfsource, ui};
use crate::theme::browse::{
    ACCENT, BG, DIM, FONT_ERROR, FONT_NOTICE, FONT_RELOGIN_BUTTON, FONT_RETRY_BUTTON, FONT_ROW_COUNT, FONT_ROW_PLACEHOLDER, 
    FONT_SEARCH_FIELD, FONT_SEARCH_GROUP_TITLE, FONT_SEARCH_STATUS, FONT_SECTION_NOTE, FONT_SECTION_STATUS, FONT_SECTION_TITLE, FONT_STARTING,
    FONT_STATUS, FONT_TILE_TITLE, FONT_TRANSIT_BUTTON, FONT_TRANSIT_ERROR, FONT_TRANSIT_HINT, FONT_TRANSIT_NOTE, FONT_TRANSIT_TITLE, GAP, MARGIN,
    NOTICE_BG, PAGE_PAD, PROFILE_BUTTON_W, RADIUS_NOTICE, RADIUS_PROGRESS, RADIUS_STARTING, RADIUS_TILE, RADIUS_TRANSIT_BUTTON, RELOGIN_BUTTON,
    RETRY_BUTTON, ROW_PLACEHOLDER_BG, SEARCH_FIELD_H, SEARCH_FIELD_MAX_W, SEARCH_STATUS_H, SECTION_BOX_H, SECTION_H, SELECTION_BG,
    STARTING_BG, STARTING_BOX, TILE_BAND, TILE_BG, TILE_H, TILE_W, TOP_BAR, TRACK, TRANSIT_BUTTON, TRANSIT_BUTTON_H, TRANSIT_BUTTON_HOVER,
    TRANSIT_BUTTON_W, WIDGET_ACTIVE, WIDGET_HOVERED, WIDGET_INACTIVE, WINDOW_FILL,
};
use anyhow::{anyhow, bail, Context as _, Result};
use eframe::egui::{self, Align2, Color32, Event, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Vec2};
use eframe::egui_wgpu::{self, wgpu};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Rows asked for on the home page, and items per row in the first page.
pub const HOME_ROWS: usize = 20;
pub const PER_ROW: usize = 20;
/// Search is sent this long after the last edit (REQ-BRW-032).
pub const DEBOUNCE: Duration = Duration::from_millis(300);
/// Poll interval while a visible poster is loading (`Posters` has no completion callback).
const POSTER_POLL: Duration = Duration::from_millis(100);
/// A failed playback start shows its message this long.
const NOTICE_FOR: Duration = Duration::from_secs(5);
/// Uploaded poster textures kept beyond the ones drawn in the current frame (665x375 RGBA is 1 MB each).
const TEX_KEEP: usize = 48;
/// Message of a play request on a title of a service without an opener (M1; M3 adds it).
pub const NOT_WIRED: &str = "這個來源的播放還沒有接上";

// Colours and sizes: `theme::browse` (neutral colours only, REQ-BRW-072).
/// `HomeState::row_h` until the renderer sets it: a home row in the default window width.
pub const ROW_H: f32 = crate::theme::home::row_h(crate::theme::WINDOW_SIZE_DEFAULT[0]);
/// `HomeState::view_h` until the renderer sets it: a section title and 3 rows.
pub const VIEW_H: f32 = PAGE_PAD + SECTION_H + 3.0 * ROW_H;
/// Search (M2): one row of result tiles.
const SEARCH_ROW_H: f32 = TILE_H + 24.0;

// ---------------------------------------------------------------------------------------------
// Sources

/// Requests of `op` (`home`, `row`, `details`, `seasons`, `episodes`, `search`, `continue`,
/// `list` or `all`) started between `from` and `to` after the source was created fail with
/// `CatalogError::Network` (the error `Catalog` returns after its 3 retries).
/// `op` may start with a service id (`disney.search`, `netflix.home`, M2): the window is for the
/// fake of that service. Without one it is for the Netflix fake (`FakeFail::of`).
#[derive(Debug, Clone, PartialEq)]
pub struct FakeFail {
    pub op: String,
    pub from: Duration,
    pub to: Duration,
}

impl FakeFail {
    /// `[<service>.]<op>:<from_s>:<to_s>`, for example `home:0:30` or `disney.search:0:60`.
    pub fn parse(s: &str) -> Result<FakeFail> {
        let p: Vec<&str> = s.split(':').collect();
        let secs = |x: &str| x.parse::<f64>().ok().and_then(|v| Duration::try_from_secs_f64(v).ok());
        match p.as_slice() {
            [op, a, b] => match (secs(a), secs(b)) {
                (Some(from), Some(to)) => {
                    let f = FakeFail { op: op.to_string(), from, to };
                    f.service()?;
                    Ok(f)
                }
                _ => bail!("bad fail window {s:?} (want [<service>.]<op>:<from_s>:<to_s>)"),
            },
            _ => bail!("bad fail window {s:?} (want [<service>.]<op>:<from_s>:<to_s>)"),
        }
    }

    /// The service of the window and the op without its service prefix.
    fn service(&self) -> Result<(ServiceId, &str)> {
        match self.op.split_once('.') {
            None => Ok((ServiceId::Netflix, &self.op)),
            Some((name, op)) => match [ServiceId::Netflix, ServiceId::Disney].into_iter().find(|s| s.name() == name) {
                Some(s) => Ok((s, op)),
                None => bail!("fail window op {:?}: unknown service {name:?} (netflix, disney)", self.op),
            },
        }
    }

    /// The windows of `all` for the fake of `service`, without the service prefix.
    pub fn of(all: &[FakeFail], service: ServiceId) -> Vec<FakeFail> {
        all.iter()
            .filter_map(|f| match f.service() {
                Ok((s, op)) if s == service => Some(FakeFail { op: op.to_string(), from: f.from, to: f.to }),
                _ => None,
            })
            .collect()
    }
}

struct FakeTitle {
    item: TitleRef,
    details: Details,
    seasons: Vec<(Season, Vec<Episode>)>,
    /// `content` of the title: the test content its episodes play (`FakeSource::content`).
    content: Option<String>,
}

#[derive(Clone)]
struct FakeRow {
    /// `rank` of the row in the file, else its position.
    rank: usize,
    context: String,
    name: String,
    items: Vec<TitleRef>,
}

/// Catalog from JSON files (see `tests/fixtures/browse/gen.py`): `titles.json` (and more titles
/// in any `titles-*.json`; search finds them), `home.json`, `config.json` (`delay_ms`, `fail` list of `{op, from_s, to_s}`). Image paths are files
/// relative to the directory (`poster::Config::allow_files`). No network.
/// The Disney+ fake (`load_disney`, M1): `disney-titles.json` and `disney-home.json`, string
/// ids, no delay. Its failure windows are the `fail` entries of `config.json` whose `op` starts
/// with `disney.` (M2, review N5). Ids are numbers or strings.
/// Profiles (P2, Netflix fake only): `profiles.json` (see `tests/fixtures/browse/gen-profiles.py`)
/// lists the profiles, each with its own home file. The fake session starts on the first one
/// (its home is `home.json`). Without the file, the fake has no profiles (`Unsupported`).
pub struct FakeSource {
    titles: HashMap<String, FakeTitle>,
    order: Vec<String>,
    /// The rows of `home.json`.
    rows: Arc<Vec<FakeRow>>,
    profiles: Option<FakeProfiles>,
    /// The top bar pages (UX-NAV-BAR): the rows of `page-<name>.json` (Netflix) or
    /// `disney-page-<name>.json` (Disney+), one file per page. No file: no such page.
    pages: BTreeMap<NavPage, Arc<Vec<FakeRow>>>,
    /// The billboard of `FAKE_HOME_UX` (UX-HOME), given with every home of the Netflix fake.
    billboard: Option<Box<Billboard>>,
    pub delay: Duration,
    pub fail: Vec<FakeFail>,
    t0: Instant,
    generation: AtomicU64,
    /// The service of this fake (catalog cache log lines).
    service: ServiceId,
    /// Catalog cache base (M5, `catalog::cache_base`): each home overwrites the cache of the
    /// fake session's current profile (`current_profile`). None: no cache (tests).
    pub cache_base: Option<std::path::PathBuf>,
    /// My list of each profile (index, 0 without profiles) after its first change (UX-MYLIST):
    /// the items of its `queue` row. In memory only, never written (REQ-CLI-063).
    lists: Mutex<HashMap<usize, Vec<TitleRef>>>,
}

/// `Row::context` of the my list row (the `queue` row of the home, UX-MYLIST).
pub const LIST_CONTEXT: &str = "queue";

/// Profile id in the catalog cache path (`catalog::cache_dir`) of a fake without profiles (the
/// Disney+ fake, or a Netflix fake without `profiles.json`).
pub const FAKE_PROFILE: &str = "fake";

struct FakeProfile {
    profile: Profile,
    /// Fake test PIN of the fixture.
    pin: Option<String>,
    rows: Arc<Vec<FakeRow>>,
    /// Search finds every title (else only the titles of its home rows).
    search_all: bool,
}

struct FakeProfiles {
    list: Vec<FakeProfile>,
    /// The profile of the fake session, and the home generation of the last switch: rows of an
    /// older home answer `StaleRow` (as `Catalog` does after a switch).
    current: Mutex<(usize, u64)>,
}

fn read_json(dir: &Path, name: &str) -> Result<Value> {
    let p = dir.join(name);
    let s = std::fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
    serde_json::from_str(&s).with_context(|| format!("parse {}", p.display()))
}

fn ju64(v: &Value, k: &str) -> Option<u64> {
    v.get(k).and_then(Value::as_u64)
}

fn ju32(v: &Value, k: &str) -> Option<u32> {
    ju64(v, k).and_then(|n| u32::try_from(n).ok())
}

/// A `[start, end]` pair of seconds with start < end (`intro_s`, UX-SKIP). Else None.
fn jrange(v: &Value, k: &str) -> Option<(u32, u32)> {
    let a = v.get(k)?.as_array()?;
    let n = |i: usize| a.get(i).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
    let (s, e) = (n(0)?, n(1)?);
    (a.len() == 2 && s < e).then_some((s, e))
}

fn jstr(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// An id: a JSON number (Netflix fake) or string (Disney+ fake).
fn jid_value(v: &Value) -> Option<String> {
    v.as_u64().map(|n| n.to_string()).or_else(|| v.as_str().filter(|s| !s.is_empty()).map(str::to_string))
}

fn jid(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(jid_value)
}

/// The line of a section with no rows (UX-NAV-DSN lead decision 6): 我的清單 is the watchlist.
fn empty_text(tab: Option<NavPage>) -> &'static str {
    if tab == Some(NavPage::My) { "片單中沒有內容" } else { "沒有內容" }
}

/// The file of top bar page `kind` of the fake of `service` (UX-NAV-BAR).
pub fn fake_page_file(service: ServiceId, kind: NavPage) -> String {
    match service {
        ServiceId::Netflix => format!("page-{}.json", kind.name()),
        ServiceId::Disney => format!("disney-page-{}.json", kind.name()),
    }
}

/// Home file of the Disney+ fake (`FakeSource::load_disney`).
pub const FAKE_DISNEY_HOME: &str = "disney-home.json";
/// Profiles of the Netflix fake (P2).
pub const FAKE_PROFILES: &str = "profiles.json";
/// Home of the Netflix fake (and of its first profile).
const FAKE_HOME: &str = "home.json";
/// Additions to `FAKE_HOME` (UX-HOME), optional: `{"billboard": <title id>, "rows": [rows as in
/// `FAKE_HOME`, put after its rows]}`. Without the file the fake home is as before.
pub const FAKE_HOME_UX: &str = "home-ux.json";
/// The card test titles (UX-CARD, `gen-ux-card.py`): the "continue watching" row of `home.json`
/// ends with 2 of them.
pub const FAKE_TITLES_CARD: &str = "titles-ux-card.json";
/// The titles of the long row of `home.json` (UX-ROW-PREFETCH, `gen-long-row.py`).
#[cfg(test)]
const FAKE_TITLES_LONG: &str = "titles-long-row.json";

impl FakeSource {
    /// The `content` field of the title `id`, or of the show of the episode `id` (PLAY-NEXT-AUDIO:
    /// `angel` plays Angel One, with 5 audio languages). None: no field (Sintel).
    pub fn content(&self, id: &str) -> Option<&str> {
        self.titles
            .values()
            .find(|t| t.details.id == id || t.seasons.iter().any(|(_, eps)| eps.iter().any(|e| e.id == id)))
            .and_then(|t| t.content.as_deref())
    }

    /// The Netflix fake of `dir`.
    pub fn load(dir: &Path) -> Result<FakeSource> {
        let dir = dir.canonicalize().with_context(|| format!("fake dir {}", dir.display()))?;
        let files = Self::title_files(&dir, "titles")?;
        Self::load_files(&dir, &files, FAKE_HOME, ServiceId::Netflix)
    }

    /// `<base>.json`, then more titles in `<base>-*.json` (UX-NEXT: one file per added test
    /// title), in name order.
    fn title_files(dir: &Path, base: &str) -> Result<Vec<String>> {
        let prefix = format!("{base}-");
        let mut extra: Vec<String> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with(&prefix) && n.ends_with(".json"))
            .collect();
        extra.sort();
        Ok(std::iter::once(format!("{base}.json")).chain(extra).collect())
    }

    /// The Disney+ fake of `dir` (M1). None when `dir` has no `FAKE_DISNEY_HOME`.
    pub fn load_disney(dir: &Path) -> Result<Option<FakeSource>> {
        let dir = dir.canonicalize().with_context(|| format!("fake dir {}", dir.display()))?;
        if !dir.join(FAKE_DISNEY_HOME).exists() {
            return Ok(None);
        }
        let files = Self::title_files(&dir, "disney-titles")?;
        Self::load_files(&dir, &files, FAKE_DISNEY_HOME, ServiceId::Disney).map(Some)
    }

    /// Titles of `title_files`, rows of `home_file`, and the `config.json` settings of `service`
    /// (`delay_ms` is for Netflix only).
    fn load_files(dir: &Path, title_files: &[String], home_file: &str, service: ServiceId) -> Result<FakeSource> {
        let img = |v: &Value, k: &str, w: u32, h: u32| {
            v.get(k).and_then(Value::as_str).map(|p| Image { url: dir.join(p).to_string_lossy().into_owned(), width: w, height: h })
        };
        let mut titles = HashMap::new();
        let mut order = Vec::new();
        let files = title_files.iter().map(|n| Ok((n.clone(), read_json(dir, n)?))).collect::<Result<Vec<_>>>()?;
        let all = files.iter().map(|(name, tj)| Ok(tj.get("titles").and_then(Value::as_array).ok_or_else(|| anyhow!("{name}: no titles"))?.iter().map(move |t| (name, t))));
        for (name, t) in all.collect::<Result<Vec<_>>>()?.into_iter().flatten() {
            let id = jid(t, "id").ok_or_else(|| anyhow!("{name}: title without id"))?;
            if titles.contains_key(&id) {
                bail!("{name}: title id {id} is already in an earlier file");
            }
            let kind = if jstr(t, "kind") == "show" { Kind::Show } else { Kind::Movie };
            // `card_kind`: the kind of the home and search tile when it is not the kind of the
            // details (DEF-DSN-SHOWKIND: a Disney+ show whose card says movie).
            let card_kind = match jstr(t, "card_kind").as_str() {
                "" => kind,
                "show" => Kind::Show,
                _ => Kind::Movie,
            };
            let title = jstr(t, "title");
            let runtime_s = ju32(t, "runtime_s");
            let mut seasons = Vec::new();
            for s in t.get("seasons").and_then(Value::as_array).into_iter().flatten() {
                let number = ju32(s, "number").unwrap_or(0);
                let eps: Vec<Episode> = s
                    .get("episodes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|e| Episode {
                        id: jid(e, "id").unwrap_or_else(|| "0".into()),
                        season: number,
                        number: ju32(e, "number").unwrap_or(0),
                        title: jstr(e, "title"),
                        runtime_s: ju32(e, "runtime_s"),
                        bookmark_s: ju32(e, "bookmark_s"),
                        credits_offset_s: ju32(e, "credits_offset_s"),
                        intro_s: jrange(e, "intro_s"),
                        still: img(e, "still", 665, 375),
                        synopsis: e.get("synopsis").and_then(Value::as_str).map(str::to_string),
                    })
                    .collect();
                let season = Season { id: jid(s, "id").unwrap_or_else(|| "0".into()), number, short_name: jstr(s, "short_name"), episode_count: eps.len() as u32 };
                seasons.push((season, eps));
            }
            let details = Details {
                id: id.clone(),
                kind,
                title: title.clone(),
                synopsis: jstr(t, "synopsis"),
                year: ju64(t, "year").and_then(|y| u16::try_from(y).ok()),
                maturity: t.get("maturity").and_then(Value::as_str).map(str::to_string),
                runtime_s,
                season_count: (kind == Kind::Show).then_some(seasons.len() as u32),
                episode_count: (kind == Kind::Show).then(|| seasons.iter().map(|(s, _)| s.episode_count).sum()),
                bookmark_s: ju32(t, "bookmark_s"),
                credits_offset_s: ju32(t, "credits_offset_s"),
                intro_s: jrange(t, "intro_s"),
                request_id: None,
                track_id: None,
                backdrop: img(t, "backdrop", 1920, 1080),
                // `current_episode`: an episode id of the title (as Falcor `current`, UX-DETAILS).
                current_episode: jid(t, "current_episode").map(|id| crate::catalog::EpisodeRef {
                    season: seasons.iter().find(|(_, eps)| eps.iter().any(|e| e.id == id)).map(|(s, _)| s.number),
                    id,
                }),
            };
            let item = TitleRef { id: id.clone(), kind: card_kind, title, poster: img(t, "poster", 665, 375), runtime_s, bookmark_s: None };
            order.push(id.clone());
            let content = t.get("content").and_then(Value::as_str).map(str::to_string);
            titles.insert(id, FakeTitle { item, details, seasons, content });
        }
        let rows = Arc::new(Self::home_rows(dir, home_file, &titles)?);
        let profiles = if service == ServiceId::Netflix && dir.join(FAKE_PROFILES).exists() { Some(Self::load_profiles(dir, &titles)?) } else { None };
        let mut pages = BTreeMap::new();
        for k in NavPage::ALL {
            let file = fake_page_file(service, k);
            if dir.join(&file).exists() {
                pages.insert(k, Arc::new(Self::home_rows(dir, &file, &titles)?));
            }
        }
        let billboard = if service == ServiceId::Netflix { Self::billboard(dir, &titles)? } else { None };
        let mut src = FakeSource { titles, order, rows, profiles, pages, billboard, delay: Duration::ZERO, fail: Vec::new(), t0: Instant::now(), generation: AtomicU64::new(0), service, cache_base: None, lists: Mutex::new(HashMap::new()) };
        if dir.join("config.json").exists() {
            let c = read_json(dir, "config.json")?;
            if service == ServiceId::Netflix {
                src.delay = Duration::from_millis(ju64(&c, "delay_ms").unwrap_or(0));
            }
            let mut all = Vec::new();
            for f in c.get("fail").and_then(Value::as_array).into_iter().flatten() {
                let secs = |k: &str| {
                    let v = f.get(k).and_then(Value::as_f64).ok_or_else(|| anyhow!("config.json: fail entry without number {k}"))?;
                    Duration::try_from_secs_f64(v).map_err(|e| anyhow!("config.json: fail {k}={v}: {e}"))
                };
                let w = FakeFail { op: jstr(f, "op"), from: secs("from_s")?, to: secs("to_s")? };
                w.service().map_err(|e| anyhow!("config.json: {e}"))?;
                all.push(w);
            }
            src.fail = FakeFail::of(&all, service);
        }
        Ok(src)
    }

    /// The billboard of `FAKE_HOME_UX` (UX-HOME): the title's poster item, synopsis and backdrop.
    fn billboard(dir: &Path, titles: &HashMap<String, FakeTitle>) -> Result<Option<Box<Billboard>>> {
        if !dir.join(FAKE_HOME_UX).exists() {
            return Ok(None);
        }
        let Some(id) = jid(&read_json(dir, FAKE_HOME_UX)?, "billboard") else { return Ok(None) };
        let t = titles.get(&id).ok_or_else(|| anyhow!("{FAKE_HOME_UX}: unknown billboard title {id}"))?;
        Ok(Some(Box::new(Billboard { item: t.item.clone(), synopsis: t.details.synopsis.clone(), backdrop: t.details.backdrop.clone() })))
    }

    /// The rows of `home_file`, with titles of `titles`. `FAKE_HOME` gets the rows of
    /// `FAKE_HOME_UX` after its own.
    fn home_rows(dir: &Path, home_file: &str, titles: &HashMap<String, FakeTitle>) -> Result<Vec<FakeRow>> {
        let hj = read_json(dir, home_file)?;
        let mut all: Vec<(&str, Value)> = hj.get("rows").and_then(Value::as_array).ok_or_else(|| anyhow!("{home_file}: no rows"))?.iter().map(|r| (home_file, r.clone())).collect();
        if home_file == FAKE_HOME && dir.join(FAKE_HOME_UX).exists() {
            let ux = read_json(dir, FAKE_HOME_UX)?;
            all.extend(ux.get("rows").and_then(Value::as_array).into_iter().flatten().map(|r| (FAKE_HOME_UX, r.clone())));
        }
        let mut rows = Vec::new();
        for (file, r) in &all {
            let progress = r.get("progress");
            let mut items = Vec::new();
            for id in r.get("items").and_then(Value::as_array).into_iter().flatten().filter_map(jid_value) {
                let t = titles.get(&id).ok_or_else(|| anyhow!("{file}: unknown title {id}"))?;
                let mut item = t.item.clone();
                if let Some(p) = progress.and_then(|p| p.get(&id)).and_then(Value::as_array) {
                    item.bookmark_s = p.first().and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
                    item.runtime_s = p.get(1).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
                }
                items.push(item);
            }
            let rank = ju64(r, "rank").and_then(|n| usize::try_from(n).ok()).unwrap_or(rows.len());
            rows.push(FakeRow { rank, context: jstr(r, "context"), name: jstr(r, "name"), items });
        }
        Ok(rows)
    }

    /// `FAKE_PROFILES`: `{"profiles":[{id, name, kids, pin (null or digits), home, search}]}`.
    fn load_profiles(dir: &Path, titles: &HashMap<String, FakeTitle>) -> Result<FakeProfiles> {
        let pj = read_json(dir, FAKE_PROFILES)?;
        let mut list = Vec::new();
        for p in pj.get("profiles").and_then(Value::as_array).ok_or_else(|| anyhow!("{FAKE_PROFILES}: no profiles"))? {
            let id = jstr(p, "id");
            if id.is_empty() {
                bail!("{FAKE_PROFILES}: profile without id");
            }
            let pin = p.get("pin").and_then(Value::as_str).map(str::to_string);
            let home = jstr(p, "home");
            let profile = Profile { id, name: jstr(p, "name"), kids: p.get("kids").and_then(Value::as_bool).unwrap_or(false), pin: pin.is_some(), avatar: None };
            list.push(FakeProfile { profile, pin, rows: Arc::new(Self::home_rows(dir, &home, titles)?), search_all: jstr(p, "search") == "all" });
        }
        if list.is_empty() {
            bail!("{FAKE_PROFILES}: empty list");
        }
        Ok(FakeProfiles { list, current: Mutex::new((0, 0)) })
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// The home rows of the session's profile, its search scope, and the generation of the last
    /// profile switch.
    fn now_rows(&self) -> (Arc<Vec<FakeRow>>, bool, u64) {
        match &self.profiles {
            Some(ps) => {
                let (i, g) = *ps.current.lock().unwrap_or_else(|e| e.into_inner());
                let p = &ps.list[i];
                (p.rows.clone(), p.search_all, g)
            }
            None => (self.rows.clone(), true, 0),
        }
    }

    /// The index of the fake session's current profile (0 without profiles).
    fn profile_index(&self) -> usize {
        self.profiles.as_ref().map_or(0, |ps| ps.current.lock().unwrap_or_else(|e| e.into_inner()).0)
    }

    /// `rows` with the my list of the session's profile (UX-MYLIST), each with its index in
    /// `rows` (its row id, so the ids of the other rows do not change). The first `queue` row
    /// has the items of the list once the list was changed. An empty `queue` row is not given
    /// (the real catalog drops empty rows). `append`: a list with no row gets one after the last
    /// row (the home and the 我的清單 page).
    fn listed(&self, rows: &[FakeRow], append: bool) -> Vec<(usize, FakeRow)> {
        let lists = self.lists.lock().unwrap_or_else(|e| e.into_inner());
        let list = lists.get(&self.profile_index());
        let mut seen = false;
        let mut out = Vec::new();
        for (i, r) in rows.iter().enumerate() {
            let mut r = r.clone();
            if r.context == LIST_CONTEXT && !seen {
                seen = true;
                if let Some(l) = list {
                    r.items = l.clone();
                }
            }
            if r.context == LIST_CONTEXT && r.items.is_empty() {
                continue;
            }
            out.push((i, r));
        }
        if let Some(l) = list.filter(|l| append && !seen && !l.is_empty()) {
            let rank = rows.iter().map(|r| r.rank + 1).max().unwrap_or(0);
            out.push((rows.len(), FakeRow { rank, context: LIST_CONTEXT.into(), name: NavPage::My.label().into(), items: l.clone() }));
        }
        out
    }

    /// The id of the fake session's current profile (P2), or `FAKE_PROFILE` without profiles:
    /// the catalog cache of a home goes to this profile (M5).
    pub fn current_profile(&self) -> String {
        match &self.profiles {
            Some(ps) => {
                let (i, _) = *ps.current.lock().unwrap_or_else(|e| e.into_inner());
                ps.list[i].profile.id.clone()
            }
            None => FAKE_PROFILE.to_string(),
        }
    }

    /// Wait `delay`, then fail when a window covers `op` at the start time.
    fn gate(&self, op: &str) -> Res<()> {
        let at = self.t0.elapsed();
        std::thread::sleep(self.delay);
        if self.fail.iter().any(|f| (f.op == op || f.op == "all") && at >= f.from && at < f.to) {
            eprintln!("[fake] {op} failed (injected) at {:.3}s", at.as_secs_f64());
            return Err(CatalogError::Network);
        }
        Ok(())
    }

    fn row_id(&self, i: usize) -> RowId {
        RowId { generation: self.generation.load(Ordering::Relaxed), list_id: format!("fake-{i}") }
    }

    fn page<T: Clone>(all: &[T], from: u32, size: usize) -> Page<T> {
        let from = (from as usize).min(all.len());
        let end = (from + size).min(all.len());
        Page { items: all[from..end].to_vec(), next: (end < all.len()).then_some(end as u32) }
    }
}

impl Source for FakeSource {
    fn home(&self, rows: usize, per_row: usize) -> Res<Home> {
        self.gate("home")?;
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let (now_rows, _, _) = self.now_rows();
        let rows = self
            .listed(&now_rows, true)
            .into_iter()
            .take(rows)
            .map(|(i, r)| Row {
                rank: r.rank,
                id: RowId { generation, list_id: format!("fake-{i}") },
                context: r.context.clone(),
                name: r.name.clone(),
                length: r.items.len(),
                items: r.items.iter().take(per_row).cloned().collect(),
            })
            .collect();
        let home = Home { generation, rows, billboard: self.billboard.clone() };
        if let Some(base) = &self.cache_base {
            let dir = crate::catalog::cache_dir(base, self.service, &self.current_profile());
            catalog_cache::store(Some(dir), self.service, &home);
        }
        Ok(home)
    }

    fn row_op(&self, old: &Row, from: u32, _rows: usize, _per_row: usize) -> Res<RowOutcome> {
        self.gate("row")?;
        let (rows, _, switched) = self.now_rows();
        if old.id.generation <= switched {
            return Err(CatalogError::StaleRow);
        }
        // Home rows are `fake-<i>`, page rows `fake-<page name>-<i>` (UX-NAV-BAR).
        let id = old.id.list_id.strip_prefix("fake-").unwrap_or_default();
        let (rows, i, append) = match id.split_once('-') {
            Some((name, i)) => match NavPage::ALL.into_iter().find(|k| k.name() == name).and_then(|k| Some((k, self.pages.get(&k)?))) {
                Some((k, p)) => (p.clone(), i, k == NavPage::My),
                None => return Err(CatalogError::StaleRow),
            },
            None => (rows, id, true),
        };
        let listed = self.listed(&rows, append);
        let Some((_, r)) = i.parse::<usize>().ok().and_then(|i| listed.iter().find(|(j, _)| *j == i)) else { return Err(CatalogError::StaleRow) };
        Ok(RowOutcome::Page(Self::page(&r.items, from, PAGE as usize)))
    }

    fn details(&self, id: &str) -> Res<Details> {
        self.gate("details")?;
        self.titles.get(id).map(|t| t.details.clone()).ok_or_else(|| CatalogError::Api(format!("no data for video {id}")))
    }

    fn seasons(&self, show_id: &str) -> Res<Vec<Season>> {
        self.gate("seasons")?;
        Ok(self.titles.get(show_id).map(|t| t.seasons.iter().map(|(s, _)| s.clone()).collect()).unwrap_or_default())
    }

    fn episodes(&self, season_id: &str, from: u32) -> Res<Page<Episode>> {
        self.gate("episodes")?;
        let eps = self.titles.values().flat_map(|t| &t.seasons).find(|(s, _)| s.id == season_id).map(|(_, e)| e.as_slice()).unwrap_or(&[]);
        Ok(Self::page(eps, from, PAGE as usize))
    }

    fn search(&self, term: &str, from: u32) -> Res<Page<TitleRef>> {
        self.gate("search")?;
        let term = term.trim().to_lowercase();
        if term.is_empty() {
            return Ok(Page { items: Vec::new(), next: None });
        }
        // A profile other than the first one finds only the titles of its home (P2).
        let (rows, all, _) = self.now_rows();
        let scope: HashSet<&str> = if all { HashSet::new() } else { rows.iter().flat_map(|r| r.items.iter().map(|t| t.id.as_str())).collect() };
        let hits: Vec<TitleRef> = self
            .order
            .iter()
            .filter(|id| all || scope.contains(id.as_str()))
            .filter_map(|id| self.titles.get(id))
            .filter(|t| t.item.title.to_lowercase().contains(&term))
            .map(|t| t.item.clone())
            .take(47)
            .collect();
        Ok(Self::page(&hits, from, PAGE as usize))
    }

    fn continue_watching(&self) -> Res<Option<Row>> {
        self.gate("continue")?;
        let (rows, _, _) = self.now_rows();
        Ok(self.listed(&rows, true).into_iter().find(|(_, r)| r.context == "continueWatching").map(|(i, r)| Row {
            rank: r.rank,
            id: self.row_id(i),
            context: r.context.clone(),
            name: r.name.clone(),
            length: r.items.len(),
            items: r.items.iter().take(PAGE as usize).cloned().collect(),
        }))
    }

    fn profiles(&self) -> Result<Vec<Profile>, ProfileError> {
        let Some(ps) = &self.profiles else { return Err(ProfileError::Unsupported) };
        self.gate("profiles")?;
        Ok(ps.list.iter().map(|p| p.profile.clone()).collect())
    }

    /// As `Catalog::switch_profile`: the current profile needs no request and no PIN; a profile
    /// with a PIN needs the fixture's PIN (`WrongPin` otherwise, nothing switched).
    fn switch_profile(&self, id: &str, pin: Option<Secret>) -> Result<(), ProfileError> {
        let Some(ps) = &self.profiles else { return Err(ProfileError::Unsupported) };
        self.gate("switch")?;
        let Some(i) = ps.list.iter().position(|p| p.profile.id == id) else {
            return Err(ProfileError::Failed(CatalogError::Api("profile switch: unknown profile".into())));
        };
        let mut cur = ps.current.lock().unwrap_or_else(|e| e.into_inner());
        if cur.0 != i {
            if let Some(want) = &ps.list[i].pin
                && pin.as_ref().is_none_or(|p| p.expose() != want.as_str())
            {
                return Err(ProfileError::WrongPin);
            }
            *cur = (i, self.generation.fetch_add(1, Ordering::Relaxed) + 1);
        }
        Ok(())
    }

    fn pages(&self) -> Vec<NavPage> {
        self.pages.keys().copied().collect()
    }

    /// The rows of the page file, as `home` gives the home rows (UX-NAV-BAR).
    fn page(&self, kind: NavPage, rows: usize, per_row: usize) -> Result<Home, PageError> {
        let Some(page) = self.pages.get(&kind) else { return Err(PageError::Unsupported) };
        self.gate("page")?;
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let rows = self
            .listed(page, kind == NavPage::My)
            .into_iter()
            .take(rows)
            .map(|(i, r)| Row {
                rank: r.rank,
                id: RowId { generation, list_id: format!("fake-{}-{i}", kind.name()) },
                context: r.context.clone(),
                name: r.name.clone(),
                length: r.items.len(),
                items: r.items.iter().take(per_row).cloned().collect(),
            })
            .collect();
        Ok(Home { generation, rows, billboard: None })
    }

    /// The `current_episode` of each show of `ids` (UX-CARD), with the season, number, title,
    /// runtime and bookmark of that episode in the title file. One line `[fake] current ids=<n>`
    /// per call (one call is one request of the real catalog).
    fn current(&self, ids: &[String]) -> Res<Vec<(String, CurrentEp)>> {
        eprintln!("[fake] current ids={}", ids.len());
        self.gate("current")?;
        Ok(ids
            .iter()
            .filter_map(|id| {
                let t = self.titles.get(id)?;
                let cur = t.details.current_episode.as_ref()?;
                let (s, e) = t.seasons.iter().find_map(|(s, eps)| Some((s, eps.iter().find(|e| e.id == cur.id)?)))?;
                let ep = CurrentEp { id: e.id.clone(), season: Some(s.number).filter(|&n| n > 0), number: Some(e.number).filter(|&n| n > 0), title: e.title.clone(), runtime_s: e.runtime_s, bookmark_s: e.bookmark_s };
                Some((id.clone(), ep))
            })
            .collect())
    }

    /// The Netflix fake has a my list (UX-MYLIST); the Disney+ fake has none, as the real
    /// Disney+ catalog (its pages show no 我的清單 button).
    fn list_supported(&self) -> bool {
        self.service == ServiceId::Netflix
    }

    /// Add `id` to the front of the list of the session's profile, or remove it (UX-MYLIST).
    /// The list starts as the first `queue` row of the profile's home. In memory only
    /// (REQ-CLI-063). One line `[fake] list id=<id> add=<bool> items=<n>` per call (one call is
    /// one request of a real catalog). Failure window op: `list`.
    fn set_in_list(&self, id: &str, add: bool) -> Res<bool> {
        if !self.list_supported() {
            return Err(CatalogError::Api(crate::service::LIST_UNSUPPORTED.into()));
        }
        self.gate("list")?;
        let item = self.titles.get(id).map(|t| t.item.clone()).ok_or_else(|| CatalogError::Api(format!("no data for video {id}")))?;
        let (rows, _, _) = self.now_rows();
        let mut lists = self.lists.lock().unwrap_or_else(|e| e.into_inner());
        let list = lists.entry(self.profile_index()).or_insert_with(|| rows.iter().find(|r| r.context == LIST_CONTEXT).map(|r| r.items.clone()).unwrap_or_default());
        let at = list.iter().position(|t| t.id == id);
        match (add, at) {
            (true, None) => list.insert(0, item),
            (false, Some(i)) => {
                list.remove(i);
            }
            _ => {}
        }
        eprintln!("[fake] list id={id} add={add} items={}", list.len());
        Ok(add)
    }
}

// ---------------------------------------------------------------------------------------------
// Services (TD-MULTISRC)

/// The catalog of each service.
pub type Sources = BTreeMap<ServiceId, Arc<dyn Source>>;

/// One service of the browse window: its catalog, and how its titles open for playback (the
/// opener also gives the license and the progress reports, `Opened::link`). No opener: its
/// titles show `NOT_WIRED` instead of playing (a service whose playback is not there yet).
#[derive(Clone)]
pub struct Service {
    pub source: Arc<dyn Source>,
    pub opener: Option<Opener>,
}

/// The services of the browse window. A title plays with the opener of its `TitleKey::service`.
pub type Services = BTreeMap<ServiceId, Service>;

/// The key of catalog id `id` (a title or a season) of `service`.
fn key(service: ServiceId, id: &str) -> TitleKey {
    TitleKey::new(service, id)
}

/// `src` of `service` with the `NFVIEW_INJECT_NET_ERR` scope `catalog.<service id>` (M2,
/// REQ-MSV-011): inside the window every request fails with `CatalogError::Network` before it
/// reaches `src`. Real and fake catalogs alike. Outside the window, or without the variable,
/// the request goes to `src`.
pub fn inject(service: ServiceId, src: Arc<dyn Source>) -> Arc<dyn Source> {
    Arc::new(Injected { service, inner: src })
}

struct Injected {
    service: ServiceId,
    inner: Arc<dyn Source>,
}

impl Injected {
    fn gate(&self, op: &str) -> Res<()> {
        if crate::netinject::check_catalog(self.service).is_err() {
            eprintln!("[netinject] catalog.{} {op} failed (injected)", self.service.name());
            return Err(CatalogError::Network);
        }
        Ok(())
    }
}

impl Source for Injected {
    fn home(&self, rows: usize, per_row: usize) -> Res<Home> {
        self.gate("home")?;
        self.inner.home(rows, per_row)
    }
    fn row_op(&self, old: &Row, from: u32, rows: usize, per_row: usize) -> Res<RowOutcome> {
        self.gate("row")?;
        self.inner.row_op(old, from, rows, per_row)
    }
    fn details(&self, id: &str) -> Res<Details> {
        self.gate("details")?;
        self.inner.details(id)
    }
    fn seasons(&self, show_id: &str) -> Res<Vec<Season>> {
        self.gate("seasons")?;
        self.inner.seasons(show_id)
    }
    fn episodes(&self, season_id: &str, from: u32) -> Res<Page<Episode>> {
        self.gate("episodes")?;
        self.inner.episodes(season_id, from)
    }
    fn search(&self, term: &str, from: u32) -> Res<Page<TitleRef>> {
        self.gate("search")?;
        self.inner.search(term, from)
    }
    fn continue_watching(&self) -> Res<Option<Row>> {
        self.gate("continue")?;
        self.inner.continue_watching()
    }
    fn after_play(&self, id: &str) {
        self.inner.after_play(id)
    }
    fn profiles(&self) -> Result<Vec<Profile>, ProfileError> {
        self.inner.profiles()
    }
    fn switch_profile(&self, id: &str, pin: Option<Secret>) -> Result<(), ProfileError> {
        self.inner.switch_profile(id, pin)
    }
    fn pages(&self) -> Vec<NavPage> {
        self.inner.pages()
    }
    fn page(&self, kind: NavPage, rows: usize, per_row: usize) -> Result<Home, PageError> {
        self.gate("page")?;
        self.inner.page(kind, rows, per_row)
    }
    fn postplay(&self, id: &str) -> Option<crate::catalog::PostPlay> {
        self.gate("postplay").ok()?;
        self.inner.postplay(id)
    }
    fn current(&self, ids: &[String]) -> Res<Vec<(String, CurrentEp)>> {
        self.gate("current")?;
        self.inner.current(ids)
    }
    fn list_supported(&self) -> bool {
        self.inner.list_supported()
    }
    fn set_in_list(&self, id: &str, add: bool) -> Res<bool> {
        self.gate("list")?;
        self.inner.set_in_list(id, add)
    }
}

// ---------------------------------------------------------------------------------------------
// Requests

#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Home(ServiceId),
    /// More items for home row `index` (`row` is the row as the home gave it).
    Row { service: ServiceId, index: usize, row: Row, from: u32 },
    Details(TitleKey),
    Seasons(TitleKey),
    /// Episodes of a season (the key of the season).
    Episodes { season: TitleKey, from: u32 },
    Search { service: ServiceId, term: String },
    /// Re-login check (M5, REQ-MSV-042): reload the login data (`Auth::reload`), then the home.
    Relogin(ServiceId),
    /// The rows of top bar page `kind` (UX-NAV-BAR, `Source::page`).
    Page { service: ServiceId, kind: NavPage },
    /// More items for row `index` of page `kind` (as `Row` for the home).
    PageRow { service: ServiceId, kind: NavPage, index: usize, row: Row, from: u32 },
    /// The current episode of shows `ids` for their cards (UX-CARD, `Source::current`). Not in a
    /// lane: each one starts at once, so none is replaced by a later one.
    Current { service: ServiceId, ids: Vec<String> },
    /// Add `item` to my list (`add`) or remove it (UX-MYLIST, `Source::set_in_list`). Not in a
    /// lane, as `Current`: one per press of the button (the button waits for the reply).
    List { service: ServiceId, item: TitleRef, add: bool },
}

/// Job kind, and the service for the kinds with one lane per service.
type Lane = (usize, Option<ServiceId>);

/// A row of a row job: its service, page (None: the home) and index among the service's rows.
type RowKey = (ServiceId, Tab, usize);

impl Job {
    fn kind(&self) -> usize {
        match self {
            Job::Home(_) => 0,
            Job::Row { .. } => 1,
            Job::Details(_) => 2,
            Job::Seasons(_) => 3,
            Job::Episodes { .. } => 4,
            Job::Search { .. } => 5,
            Job::Relogin(_) => 6,
            Job::PageRow { .. } => 7,
            Job::Page { kind, .. } => 8 + NavPage::ALL.iter().position(|k| k == kind).unwrap_or(0),
            Job::Current { .. } => 8 + NavPage::ALL.len(),
            Job::List { .. } => 9 + NavPage::ALL.len(),
        }
    }

    /// The tab of the home view whose state the reply changes (UX-NAV-BAR). None: a job of
    /// another page (details, search).
    fn tab(&self) -> Option<Tab> {
        match self {
            Job::Home(_) | Job::Row { .. } | Job::Relogin(_) => Some(None),
            Job::Page { kind, .. } | Job::PageRow { kind, .. } => Some(Some(*kind)),
            _ => None,
        }
    }

    /// A row job: its service, page (None: the home) and row index. Home and page rows share
    /// the row lane and queue of their service.
    fn row_key(&self) -> Option<RowKey> {
        match self {
            Job::Row { service, index, .. } => Some((*service, None, *index)),
            Job::PageRow { service, kind, index, .. } => Some((*service, Some(*kind), *index)),
            _ => None,
        }
    }

    /// Jobs of one lane run one at a time. Home and search jobs have one lane per service, so a
    /// slow service does not hold up another (REQ-MSV-002, REQ-MSV-010). The other kinds have
    /// one lane each. Row jobs do not use their lane in the `Loader`: they run by `ROW_JOBS`.
    fn lane(&self) -> Lane {
        match self {
            Job::Home(s) | Job::Row { service: s, .. } | Job::Search { service: s, .. } | Job::Relogin(s) | Job::Page { service: s, .. } => (self.kind(), Some(*s)),
            // The row lane of the service (the kind of `Job::Row`).
            Job::PageRow { service: s, .. } => (1, Some(*s)),
            _ => (self.kind(), None),
        }
    }

    /// The service whose `Source` runs the job.
    pub(crate) fn service(&self) -> ServiceId {
        match self {
            Job::Home(s)
            | Job::Row { service: s, .. }
            | Job::Search { service: s, .. }
            | Job::Relogin(s)
            | Job::Page { service: s, .. }
            | Job::PageRow { service: s, .. }
            | Job::Current { service: s, .. }
            | Job::List { service: s, .. } => *s,
            Job::Details(k) | Job::Seasons(k) | Job::Episodes { season: k, .. } => k.service,
        }
    }

    fn slot(&self) -> Slot {
        match self {
            Job::Home(_) | Job::Row { .. } | Job::Relogin(_) => Slot::Home,
            Job::Details(_) | Job::Seasons(_) => Slot::Details,
            Job::Episodes { .. } => Slot::Episodes,
            Job::Search { .. } => Slot::Search,
            Job::Page { .. } | Job::PageRow { .. } => Slot::Nav,
            Job::Current { .. } => Slot::Card,
            Job::List { .. } => Slot::List,
        }
    }

    /// Runs at once, outside the lanes (`Loader::submit`).
    fn unqueued(&self) -> bool {
        matches!(self, Job::Current { .. } | Job::List { .. })
    }
}

#[derive(Debug)]
pub enum Reply {
    Home(Res<Home>),
    Row(Res<RowOutcome>),
    Details(Res<Details>),
    Seasons(Res<Vec<Season>>),
    Episodes(Res<Page<Episode>>),
    Search(Res<Page<TitleRef>>),
    /// The rows of a top bar page (UX-NAV-BAR).
    Page(Result<Home, PageError>),
    /// The home of a service whose login expired (M5): its catalog cache, when there is one
    /// not older than 7 days.
    Expired(Option<Cached>),
    Current(Res<Vec<(String, CurrentEp)>>),
    /// Whether the title is in my list after the change (UX-MYLIST).
    List(Res<bool>),
}

/// A finished request: the job, the generation it was sent with, and the result.
#[derive(Debug)]
pub struct Done {
    pub job: Job,
    pub pgen: u64,
    pub reply: Reply,
}

pub(crate) fn run_job(src: &dyn Source, job: &Job) -> Reply {
    match job {
        Job::Home(_) | Job::Relogin(_) => Reply::Home(src.home(HOME_ROWS, PER_ROW)),
        Job::Row { row, from, .. } => Reply::Row(src.row_op(row, *from, HOME_ROWS, PER_ROW)),
        Job::Details(k) => Reply::Details(src.details(&k.id)),
        Job::Seasons(k) => Reply::Seasons(src.seasons(&k.id)),
        Job::Episodes { season, from } => Reply::Episodes(src.episodes(&season.id, *from)),
        Job::Search { term, .. } => Reply::Search(src.search(term, 0)),
        Job::Page { kind, .. } => Reply::Page(src.page(*kind, HOME_ROWS, PER_ROW)),
        Job::PageRow { row, from, .. } => Reply::Row(src.row_op(row, *from, HOME_ROWS, PER_ROW)),
        Job::Current { ids, .. } => Reply::Current(src.current(ids)),
        Job::List { item, add, .. } => Reply::List(src.set_in_list(&item.id, *add)),
    }
}

fn error_reply(job: &Job, e: CatalogError) -> Reply {
    match job {
        Job::Home(_) | Job::Relogin(_) => Reply::Home(Err(e)),
        Job::Row { .. } => Reply::Row(Err(e)),
        Job::Details(_) => Reply::Details(Err(e)),
        Job::Seasons(_) => Reply::Seasons(Err(e)),
        Job::Episodes { .. } => Reply::Episodes(Err(e)),
        Job::Search { .. } => Reply::Search(Err(e)),
        Job::Page { .. } => Reply::Page(Err(PageError::Failed(e))),
        Job::PageRow { .. } => Reply::Row(Err(e)),
        Job::Current { .. } => Reply::Current(Err(e)),
        Job::List { .. } => Reply::List(Err(e)),
    }
}

/// `run_job` with the login hooks of the service (M5). Home: a not-logged-in reply becomes the
/// catalog cache (`Reply::Expired`). Relogin: reload the login data first.
fn run_auth_job(src: &dyn Source, job: &Job, auth: Option<&Auth>) -> Reply {
    let Some(a) = auth else { return run_job(src, job) };
    match job {
        Job::Home(s) => match src.home(HOME_ROWS, PER_ROW) {
            Err(CatalogError::NotLoggedIn(_)) => Reply::Expired(catalog_cache::load(*s, (a.cache_dir)(), catalog_cache::unix_now())),
            r => Reply::Home(r),
        },
        Job::Relogin(s) => {
            eprintln!("[browse] service={} login reload", s.name());
            (a.reload)();
            Reply::Home(src.home(HOME_ROWS, PER_ROW))
        }
        _ => run_job(src, job),
    }
}

/// Row requests running at once, all rows together (REQ-BRW-013). More wait in the row queue
/// of the `Loader`, in the order they were sent.
pub const ROW_JOBS: usize = 2;

/// A row asks for its next page when fewer than this many screens of loaded cards are right
/// of the view (REQ-BRW-013).
pub const PREFETCH_SCREENS: usize = 2;

/// Loaded cards right of the view: the view starts at column `left` and shows `vis` cards.
pub fn ahead(left: usize, vis: usize, loaded: usize) -> usize {
    loaded.saturating_sub(left + vis)
}

/// Whether a row asks for its next page (REQ-BRW-013): `left` is the first column of the
/// row's scroll target, `vis` the cards of one screen, `loaded` the loaded cards, `more` the
/// service has a next page, `busy` a request of the row is on its way or failed. Whether the
/// request waits (`ROW_JOBS` run) is the `Loader`'s decision (`Loader::submit`).
pub fn prefetch(left: usize, vis: usize, loaded: usize, more: bool, busy: bool) -> bool {
    let vis = vis.max(1);
    more && !busy && ahead(left, vis, loaded) < PREFETCH_SCREENS * vis
}

/// Runs jobs on worker threads, at most one per lane (`Job::lane`) at a time.
/// - Row pages (REQ-BRW-013): at most `ROW_JOBS` at once, all services together, and one per
///   row. The others wait in a FIFO queue with at most one waiting job per row of a service (a
///   newer job for the same row replaces the waiting one), so every row that asked for a page
///   gets an answer. A new home request of a service removes the waiting rows of that service:
///   those rows are replaced when the home comes back.
/// - Other lanes: one waiting job; a newer one replaces it (only the latest matters).
pub struct Loader {
    sources: Sources,
    /// Login hooks (M5): the catalog cache of an expired service, and the re-login reload.
    auth: Auths,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    busy: HashSet<Lane>,
    queued: HashMap<Lane, (Job, u64)>,
    rows: VecDeque<(Job, u64)>,
    /// The rows (`Job::row_key`) whose page job runs.
    rows_run: Vec<RowKey>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Test: the next thread start fails.
    #[cfg(test)]
    fail_spawn: bool,
}

impl Loader {
    pub fn new(sources: Sources, wake: Arc<dyn Fn() + Send + Sync>) -> Loader {
        let (tx, rx) = mpsc::channel();
        Loader {
            sources,
            auth: Auths::new(),
            tx,
            rx,
            busy: HashSet::new(),
            queued: HashMap::new(),
            rows: VecDeque::new(),
            rows_run: Vec::new(),
            wake,
            #[cfg(test)]
            fail_spawn: false,
        }
    }

    /// The login hooks of the services (`run_auth_job`).
    pub fn set_auth(&mut self, auth: Auths) {
        self.auth = auth;
    }

    /// Send `job`. True: it waits (its lane runs a job, or `ROW_JOBS` row jobs run).
    pub fn submit(&mut self, job: Job, pgen: u64) -> bool {
        if let Job::Home(s) | Job::Relogin(s) = job {
            // The rows of the home only: page rows stay (UX-NAV-BAR).
            self.rows.retain(|(j, _)| j.row_key().is_none_or(|(rs, tab, _)| rs != s || tab.is_some()));
        }
        let lane = job.lane();
        if let Some(key) = job.row_key() {
            // A waiting row job that could run has started already (`start_rows`).
            if self.row_free(key) {
                self.start(job, pgen);
                return false;
            }
            match self.rows.iter_mut().find(|(j, _)| j.row_key() == Some(key)) {
                Some(w) => *w = (job, pgen),
                None => self.rows.push_back((job, pgen)),
            }
            true
        } else if job.unqueued() || !self.busy.contains(&lane) {
            self.start(job, pgen);
            false
        } else {
            self.queued.insert(lane, (job, pgen));
            true
        }
    }

    /// Drop the waiting row jobs that `keep` refuses (TD-LOADER-STALE, `Model::drop_stale_rows`).
    /// Running jobs go on. Returns the dropped jobs.
    pub fn drop_stale(&mut self, keep: impl Fn(&Job, u64) -> bool) -> Vec<(Job, u64)> {
        let (kept, dropped): (VecDeque<_>, VecDeque<_>) = std::mem::take(&mut self.rows).into_iter().partition(|(j, g)| keep(j, *g));
        self.rows = kept;
        dropped.into()
    }

    /// `service` was removed (M6): its waiting jobs go. A job of it that runs now ends on its
    /// own; its reply is dropped by its generation (`Model::remove_service`).
    pub fn drop_service(&mut self, service: ServiceId) {
        self.rows.retain(|(j, _)| j.service() != service);
        self.queued.retain(|_, (j, _)| j.service() != service);
    }

    /// Jobs waiting for a free worker of their lane.
    pub fn waiting(&self) -> usize {
        self.rows.len() + self.queued.len()
    }

    /// A page job of row `key` can start: fewer than `ROW_JOBS` run, none of this row.
    fn row_free(&self, key: RowKey) -> bool {
        self.rows_run.len() < ROW_JOBS && !self.rows_run.contains(&key)
    }

    /// Start the waiting row jobs that can run, oldest first.
    fn start_rows(&mut self) {
        while let Some(i) = self.rows.iter().position(|(j, _)| j.row_key().is_some_and(|k| self.row_free(k))) {
            let Some((job, pgen)) = self.rows.remove(i) else { break };
            self.start(job, pgen);
        }
    }

    /// The job is not running any more: its lane or row is free.
    fn finished(&mut self, job: &Job) {
        match job.row_key() {
            Some(key) => self.rows_run.retain(|k| *k != key),
            None => {
                self.busy.remove(&job.lane());
            }
        }
    }

    fn start(&mut self, job: Job, pgen: u64) {
        let lane = job.lane();
        if let Some(key) = job.row_key() {
            self.rows_run.push(key);
        } else if !job.unqueued() {
            self.busy.insert(lane);
        }
        let (src, tx, wake) = (self.sources.get(&job.service()).cloned(), self.tx.clone(), self.wake.clone());
        let auth = self.auth.get(&job.service()).cloned();
        let failed = job.clone();
        let work = move || {
            let reply = match src {
                Some(src) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_auth_job(src.as_ref(), &job, auth.as_ref())))
                    .unwrap_or_else(|_| error_reply(&job, CatalogError::Api("request thread panicked".into()))),
                None => error_reply(&job, CatalogError::Api(format!("no source for service {}", job.service().name()))),
            };
            let _ = tx.send(Done { job, pgen, reply });
            wake();
        };
        #[cfg(test)]
        let r = if std::mem::take(&mut self.fail_spawn) {
            drop(work);
            Err(std::io::Error::other("test: spawn fails"))
        } else {
            std::thread::Builder::new().name("browse-req".into()).spawn(work).map(drop)
        };
        #[cfg(not(test))]
        let r = std::thread::Builder::new().name("browse-req".into()).spawn(work).map(drop);
        if let Err(e) = r {
            // The kind is free again; the page gets an error (retry button), and the next
            // waiting job starts at the next `poll` (B3 review N7).
            eprintln!("[browse] cannot start a request thread: {e}");
            self.finished(&failed);
            let reply = error_reply(&failed, CatalogError::Api(format!("cannot start a request thread: {e}")));
            let _ = self.tx.send(Done { job: failed, pgen, reply });
            (self.wake)();
        }
    }

    /// Finished requests. Starts the waiting job of each kind that became free.
    pub fn poll(&mut self) -> Vec<Done> {
        let mut out = Vec::new();
        while let Ok(d) = self.rx.try_recv() {
            if d.job.unqueued() {
                out.push(d);
                continue;
            }
            let lane = d.job.lane();
            let service = d.job.service();
            self.finished(&d.job);
            if matches!(d.reply, Reply::Row(Ok(RowOutcome::Refreshed { .. }))) {
                // Every row of the service is replaced by its new home (or page): the waiting
                // row jobs carry old rows and would each reset the rows again (B3 review N6).
                let tab = d.job.row_key().map(|(_, t, _)| t);
                self.rows.retain(|(j, _)| j.row_key().is_none_or(|(rs, t, _)| rs != service || Some(t) != tab));
            }
            if d.job.row_key().is_some() {
                self.start_rows();
            } else if let Some((job, pgen)) = self.queued.remove(&lane) {
                self.start(job, pgen);
            }
            out.push(d);
        }
        out
    }

    pub fn idle(&self) -> bool {
        self.busy.is_empty() && self.rows_run.is_empty()
    }
}

// ---------------------------------------------------------------------------------------------
// Page state (no egui: unit tested)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKind {
    Home,
    Details,
    Search,
}

impl PageKind {
    fn name(self) -> &'static str {
        match self {
            PageKind::Home => "home",
            PageKind::Details => "details",
            PageKind::Search => "search",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Load {
    Loading,
    Ready,
    Failed(String),
}

/// Generation groups: a result is kept only when its slot's generation is unchanged. The home
/// slot has one generation per service (`GenKey`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Slot {
    Home = 0,
    Details = 1,
    Episodes = 2,
    Search = 3,
    /// The top bar pages (UX-NAV-BAR): one generation for all of them.
    Nav = 4,
    /// The current episodes of show cards (UX-CARD): one generation per service, new with each
    /// home of the service (the cache goes with it).
    Card = 5,
    /// My list changes (UX-MYLIST): one generation per service, new at a profile switch or a
    /// removed service (a reply for the profile before is dropped).
    List = 6,
}

pub struct RowState {
    /// The service the row comes from.
    pub service: ServiceId,
    pub row: Row,
    /// `from` of the next page; None at the end of the row.
    pub next: Option<u32>,
    pub loading: bool,
    pub failed: bool,
    /// Focused column of this row (each row keeps its own).
    pub col: usize,
    /// First visible column: the target of the row's scroll animation (REQ-BRW-013).
    pub left: usize,
    /// When the request of the next page went out (the `loaded ms=` log, REQ-BRW-013).
    pub asked: Option<Instant>,
    /// The view reached the last loaded card before the next page came: `end wait` is logged
    /// once per request (REQ-BRW-013).
    pub end_wait: bool,
}

/// One home section: the rows of one service (M1).
pub struct Section {
    pub service: ServiceId,
    pub load: Load,
    pub(crate) since: Instant,
    /// The login of the service expired (M5, REQ-MSV-040). The rows of the section, if any,
    /// come from the catalog cache.
    pub expired: Option<Expired>,
}

/// An expired section: the fetch time of its catalog cache (Unix seconds). None: no cache, or
/// older than 7 days; the section shows only the login prompt and the "重新登入" button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expired {
    pub fetched: Option<u64>,
}

/// The re-login screen (M5, REQ-MSV-041～043).
#[derive(Clone, Debug, PartialEq)]
pub struct Relogin {
    pub service: ServiceId,
    /// The title the user picked (None: the "重新登入" button). It plays after the login.
    pub title: Option<TitleRef>,
    /// A check (reload, then home) is running.
    pub checking: bool,
    /// The line under the command.
    pub status: String,
}

/// Status line of the re-login screen while it waits.
pub const RELOGIN_WAIT: &str = "登入後會自動檢查（每 2 秒）。也可以按「重新檢查」。";
pub const RELOGIN_CHECKING: &str = "檢查中…";
pub const RELOGIN_STILL: &str = "還沒有登入。請在終端機執行上面的指令，再按「重新檢查」。";

pub struct HomeState {
    /// One per service, in `ServiceId` order (REQ-MSV-002).
    pub sections: Vec<Section>,
    /// The rows of all ready sections, in section order: the rows of a service are together.
    pub rows: Vec<RowState>,
    pub focus: usize,
    /// Page position (REQ-BRW-011): points the page is scrolled down from its top. Change it
    /// with `Model::scroll_to`, which keeps it in range and sets `top`.
    pub scroll: f32,
    /// First row at least partly in view (from `scroll`, set by `Model::scroll_to`).
    pub top: usize,
    /// The user moved the focus (keys, wheel, click). Until then, a section that comes in
    /// later puts the focus back on the first row of the page.
    pub moved: bool,
    /// Height of the page area, the fully visible columns and the height of one row (set by
    /// the renderer; the row height follows the window width, REQ-STY-003).
    pub view_h: f32,
    pub vis_cols: usize,
    pub row_h: f32,
    /// Billboard and the focus above the rows (UX-HOME, `browse_home`).
    pub head: Head,
}

pub struct DetailsState {
    /// The title of the page (`item` with its service).
    pub key: TitleKey,
    pub item: TitleRef,
    since: Instant,
    pub load: Load,
    pub data: Option<Details>,
    pub seasons: Vec<Season>,
    pub seasons_load: Option<Load>,
    pub season: usize,
    pub episodes: Vec<Episode>,
    pub ep_load: Option<Load>,
    ep_since: Instant,
    pub ep_focus: usize,
    pub ep_top: usize,
    pub ep_vis: usize,
    /// The episode of the play button of a show (REQ-UX-011, `Model::settle_pick`).
    pub pick: Option<details::Pick>,
    /// The page may still switch once to the season of the pick (`settle_pick`).
    pub auto_season: bool,
    /// The keyboard focus is on the 我的清單 button (`Tab`, UX-MYLIST): `Enter` presses it.
    pub list_focus: bool,
}

impl DetailsState {
    /// Start position of the movie (REQ-BRW-023): the details bookmark, else the bookmark of the
    /// opened item ("continue watching"); 0 when watched (`playreport::start_position_s`).
    pub fn movie_start_s(&self) -> u32 {
        let data = self.data.as_ref();
        let bookmark = data.and_then(|x| x.bookmark_s).or(self.item.bookmark_s);
        let runtime = data.and_then(|x| x.runtime_s).or(self.item.runtime_s);
        playreport::start_position_s(bookmark, data.and_then(|x| x.credits_offset_s), runtime)
    }

    /// Scroll the episode list so the focused episode is visible.
    pub fn show_focus(&mut self) {
        let vis = self.ep_vis.max(1);
        if self.ep_focus < self.ep_top {
            self.ep_top = self.ep_focus;
        } else if self.ep_focus >= self.ep_top + vis {
            self.ep_top = self.ep_focus + 1 - vis;
        }
    }
}

/// The search results of one service (M2, REQ-MSV-012).
pub struct SearchGroup {
    pub service: ServiceId,
    pub load: Load,
    pub results: Vec<TitleRef>,
    since: Instant,
}

pub struct SearchState {
    pub text: String,
    last_edit: Option<Instant>,
    /// Term of the last search sent (to every service).
    pub sent: Option<String>,
    /// One group per service in `ServiceId` order (the order of the home sections), from the
    /// first search sent on; empty before.
    pub groups: Vec<SearchGroup>,
    /// None: the text field has the focus. Else result `.1` of group `.0`.
    pub focus: Option<(usize, usize)>,
    /// First visible line (`search_lines`).
    pub top: usize,
    pub cols: usize,
}

impl SearchState {
    fn new() -> SearchState {
        SearchState { text: String::new(), last_edit: None, sent: None, groups: Vec::new(), focus: None, top: 0, cols: 5 }
    }

    /// Result `i` of group `g` with its service.
    pub fn result(&self, (g, i): (usize, usize)) -> Option<(ServiceId, TitleRef)> {
        let grp = self.groups.get(g)?;
        Some((grp.service, grp.results.get(i)?.clone()))
    }
}

/// Generation key: the slot, and the service for the home slot.
type GenKey = (Slot, Option<ServiceId>);

pub struct Model {
    t0: Instant,
    pub stack: Vec<PageKind>,
    pub home: HomeState,
    pub details: Option<DetailsState>,
    pub search: SearchState,
    gens: HashMap<GenKey, u64>,
    next_gen: u64,
    /// Jobs to send (drained by the app into the `Loader`).
    pub out: Vec<(Job, u64)>,
    /// The `request` lines in `logs` whose row job has not gone to the `Loader` yet: the
    /// line, and the row (`row_submitted`).
    req_lines: Vec<(usize, RowKey)>,
    /// The browse view is not shown (play starts or runs): no waiting row job is needed
    /// (`drop_stale_rows`). Set by the app.
    pub away: bool,
    /// Log lines not yet printed.
    pub logs: Vec<String>,
    /// Playback asked for (B3-PLAY), taken by the app.
    pub play: Option<PlayReq>,
    /// Message at the bottom of the page (a failed playback start), and when it was set.
    pub notice: Option<(String, Instant)>,
    /// An episode of another season (UX-NEXT: episode 0 of the next season; UX-DETAILS: the pick
    /// of the play button): play episode `.1` of season index `.0` of the details page once its
    /// episodes are loaded, with the `Episodes::unattended` count `.2`.
    pub play_first: Option<(usize, usize, u32)>,
    /// The episodes of the next season (`play_first`) did not load: the error, for the
    /// transition screen (REQ-UX-035). Taken by the app.
    pub next_failed: Option<String>,
    /// `Episodes::unattended` of `play` (REQ-UX-033): set only by `play_next`; every other play
    /// request (`request_play` from the page) sets 0. Taken with `play`.
    pub play_unattended: u32,
    /// The re-login screen, when open (M5).
    pub relogin: Option<Relogin>,
    /// Play this title once its details page is ready (after a re-login, REQ-MSV-043).
    pub play_when_ready: Option<TitleKey>,
    /// Services added back (M6) whose first home has not come yet: an expired one opens the
    /// re-login screen (REQ-MSV-052).
    added: Vec<ServiceId>,
    /// The top bar pages (UX-NAV-BAR, `browse_nav`).
    pub nav: NavState,
    /// The current episode of show cards (UX-CARD, lead decision 112), by title, until the home
    /// of the service loads again. Shared by the open cards and the "continue watching" row.
    pub cur: HashMap<TitleKey, Cur>,
    /// My list (UX-MYLIST, `browse_home`): the services that have one, the changes in flight.
    pub lists: Lists,
}

/// The current episode of a show card (`Model::cur`).
#[derive(Clone, Debug, PartialEq)]
pub enum Cur {
    /// Asked for (`Job::Current`).
    Pending,
    /// None: the show has none.
    Ready(Option<CurrentEp>),
    /// The request failed: the card shows no progress and no episode (not asked again until the
    /// home loads again).
    Failed,
}

/// The "continue watching" row (`Row::context`).
pub const CONTINUE: &str = "continueWatching";

/// A title to play from the details page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayReq {
    /// What to play: the movie, or the episode.
    pub id: TitleKey,
    /// The title of the details page (the show of an episode).
    pub title: TitleKey,
}

/// Fraction watched of a "continue watching" item, when both times are known.
pub fn progress(t: &TitleRef) -> Option<f32> {
    watched(t.bookmark_s, t.runtime_s).map(|w| w.0)
}

/// Fraction watched, watched seconds and total seconds, when both times are known.
pub fn watched(bookmark_s: Option<u32>, runtime_s: Option<u32>) -> Option<(f32, u32, u32)> {
    match (bookmark_s, runtime_s) {
        (Some(b), Some(r)) if r > 0 => Some(((b as f32 / r as f32).clamp(0.0, 1.0), b.min(r), r)),
        _ => None,
    }
}

fn ms(d: Duration) -> u128 {
    d.as_millis()
}

impl Model {
    /// The home page with one section per service of `services` (any order, at least one).
    pub fn new(services: &[ServiceId], now: Instant) -> Model {
        Self::held(services, &[], now)
    }

    /// As `new`, but the sections of `held` load only at `load_service` (P2: after the profile
    /// of the service is set). They show "載入中…" until then.
    pub fn held(services: &[ServiceId], held: &[ServiceId], now: Instant) -> Model {
        let mut list = services.to_vec();
        list.sort();
        list.dedup();
        let sections = list.iter().map(|&service| Section { service, load: Load::Loading, since: now, expired: None }).collect();
        let mut m = Model {
            t0: now,
            stack: vec![PageKind::Home],
            home: HomeState { sections, rows: Vec::new(), focus: 0, scroll: 0.0, top: 0, moved: false, view_h: VIEW_H, vis_cols: 5, row_h: ROW_H, head: Head::default() },
            details: None,
            search: SearchState::new(),
            gens: HashMap::new(),
            next_gen: 0,
            out: Vec::new(),
            req_lines: Vec::new(),
            away: false,
            logs: Vec::new(),
            play: None,
            notice: None,
            play_first: None,
            next_failed: None,
            play_unattended: 0,
            relogin: None,
            play_when_ready: None,
            added: Vec::new(),
            nav: NavState::default(),
            cur: HashMap::new(),
            lists: Lists::default(),
        };
        // Held services have no profile yet: no page of theirs opens before `load_service`.
        m.nav.held = held.iter().copied().filter(|s| list.contains(s)).collect();
        for s in list.into_iter().filter(|s| !held.contains(s)) {
            m.send(Job::Home(s), true);
        }
        m
    }

    /// Load the home section of `service` (a held one, or again after a profile switch).
    /// The top bar pages opened before are dropped (UX-NAV-BAR, REQ-PRF-013): they load again,
    /// with this profile, at their next visit. The section is the one of the home.
    pub fn load_service(&mut self, service: ServiceId, now: Instant) {
        self.nav.held.retain(|s| *s != service);
        if self.nav.tab.is_some() || self.nav.has_pages() {
            self.nav_reset(now);
        }
        let found = self.with_tab(None, |m| {
            let Some(sec) = m.section_mut(service) else { return false };
            sec.load = Load::Loading;
            sec.since = now;
            true
        });
        if found == Some(true) {
            self.send(Job::Home(service), true);
        }
    }

    /// The profile of `service` changed (P2, REQ-PRF-013, REQ-PRF-032): the browse cache of the
    /// service goes. Its rows are dropped and its home and search generations change, so a
    /// reply sent for the profile before is dropped (`apply`). Its home loads again, and a search
    /// that was sent goes again to this service only. Other services keep their sections and
    /// search groups.
    pub fn profile_changed(&mut self, service: ServiceId, now: Instant) {
        self.nav_reset(now);
        if self.section_mut(service).is_none() {
            return;
        }
        self.drop_rows(service);
        if self.details.as_ref().is_some_and(|d| d.key.service == service) {
            self.bump(Slot::Details);
            self.bump(Slot::Episodes);
        }
        self.bump_key((Slot::Search, Some(service)));
        self.drop_list_replies(service);
        self.log(now, format!("section={} profile changed: reload", service.name()));
        self.load_service(service, now);
        if let Some(term) = self.search.sent.clone()
            && let Some(g) = self.search.groups.iter_mut().find(|g| g.service == service)
        {
            g.results.clear();
            g.load = Load::Loading;
            g.since = now;
            self.search.focus = None;
            self.send(Job::Search { service, term }, true);
        }
    }

    /// Drop the rows of `service`. The focus and the first visible row stay on the same rows
    /// of the other services.
    fn drop_rows(&mut self, service: ServiceId) {
        let range = self.rows_of(service);
        let (s, e) = (range.start, range.end);
        let anchor = self.anchor();
        self.home.rows.drain(s..e);
        self.home.head.billboards.remove(&service);
        let shift = |i: usize| if i >= e { i - (e - s) } else { i.min(s) };
        let last = self.home.rows.len().saturating_sub(1);
        self.home.focus = shift(self.home.focus).min(last);
        self.restore(anchor.map(|(r, off)| (shift(r).min(last), off)));
    }

    /// `service` was removed (M6, REQ-MSV-050): its section, rows and search group go. Its home,
    /// row and search generations change, so a reply that comes later is dropped (`apply`). A
    /// details page of the service goes too (its replies are dropped the same way).
    pub fn remove_service(&mut self, service: ServiceId, now: Instant) {
        self.nav_reset(now);
        let Some(i) = self.home.sections.iter().position(|s| s.service == service) else { return };
        self.drop_rows(service);
        self.home.sections.remove(i);
        self.bump_key((Slot::Home, Some(service)));
        self.bump_key((Slot::Search, Some(service)));
        self.drop_list_replies(service);
        if self.search.groups.iter().any(|g| g.service == service) {
            self.search.groups.retain(|g| g.service != service);
            self.search.focus = None;
            self.search.top = 0;
        }
        if self.details.as_ref().is_some_and(|d| d.key.service == service) {
            self.bump(Slot::Details);
            self.bump(Slot::Episodes);
            self.details = None;
            self.stack.retain(|p| *p != PageKind::Details);
        }
        self.added.retain(|s| *s != service);
        if self.play_when_ready.as_ref().is_some_and(|k| k.service == service) {
            self.play_when_ready = None;
        }
        // Its re-login screen closes (the app stops the login file check with it).
        if self.relogin.as_ref().is_some_and(|r| r.service == service) {
            self.relogin = None;
            self.log(now, format!("relogin closed service={}: removed", service.name()));
        }
        self.log(now, format!("section={} removed", service.name()));
    }

    /// `service` was added back (M6, REQ-MSV-052): its section is back at its place, "載入中…"
    /// until `load_service` (after its profile is set, as at start). A search that was sent
    /// goes to it too.
    pub fn add_service(&mut self, service: ServiceId, now: Instant) {
        self.nav_reset(now);
        if self.section_mut(service).is_some() {
            return;
        }
        let i = self.home.sections.partition_point(|s| s.service < service);
        self.home.sections.insert(i, Section { service, load: Load::Loading, since: now, expired: None });
        self.added.push(service);
        // Its profile is set at `load_service` (as at start): no page of it opens before.
        if !self.nav.held.contains(&service) {
            self.nav.held.push(service);
        }
        self.log(now, format!("section={} added", service.name()));
        if let Some(term) = self.search.sent.clone() {
            let g = self.search.groups.partition_point(|g| g.service < service);
            self.search.groups.insert(g, SearchGroup { service, load: Load::Loading, results: Vec::new(), since: now });
            self.search.focus = None;
            self.send(Job::Search { service, term }, true);
        }
    }

    pub fn page(&self) -> PageKind {
        *self.stack.last().unwrap_or(&PageKind::Home)
    }

    pub(crate) fn log(&mut self, now: Instant, msg: impl AsRef<str>) {
        self.logs.push(format!("[browse] t={:.3} {}", now.saturating_duration_since(self.t0).as_secs_f64(), msg.as_ref()));
    }

    fn gen_key(job: &Job) -> GenKey {
        match job.slot() {
            s @ (Slot::Home | Slot::Search | Slot::Card | Slot::List) => (s, Some(job.service())),
            s => (s, None),
        }
    }

    /// The services of the window, in `ServiceId` order.
    fn services(&self) -> Vec<ServiceId> {
        self.home_services()
    }

    /// Drop every top bar page reply in flight (`nav_reset`).
    pub(crate) fn drop_page_replies(&mut self) {
        self.bump(Slot::Nav);
    }

    /// Drop the my list replies of `service` in flight (UX-MYLIST): its buttons take a press again.
    fn drop_list_replies(&mut self, service: ServiceId) {
        self.bump_key((Slot::List, Some(service)));
        self.lists.busy.retain(|k, _| k.service != service);
    }

    /// Drop every search reply in flight (search has one generation per service).
    fn bump_search(&mut self) {
        for s in self.services() {
            self.bump_key((Slot::Search, Some(s)));
        }
    }

    fn generation(&self, k: GenKey) -> u64 {
        self.gens.get(&k).copied().unwrap_or(0)
    }

    fn bump_key(&mut self, k: GenKey) {
        self.next_gen += 1;
        self.gens.insert(k, self.next_gen);
    }

    /// A new generation of a slot that has one for all services.
    fn bump(&mut self, slot: Slot) {
        self.bump_key((slot, None));
    }

    /// Queue `job` with its slot's generation, after a new generation when `fresh`.
    pub(crate) fn send(&mut self, job: Job, fresh: bool) {
        let k = Self::gen_key(&job);
        if fresh {
            self.bump_key(k);
        }
        self.out.push((job, self.generation(k)));
    }

    // ---- results ----

    pub fn apply(&mut self, d: Done, now: Instant) {
        let k = Self::gen_key(&d.job);
        let (slot, cur) = (k.0, self.generation(k));
        if d.pgen != cur {
            self.log(now, format!("drop stale {slot:?} pgen={} now={cur}", d.pgen));
            self.billboard_play_check(now);
            return;
        }
        // Replies for the home or a page go to the state of their tab, shown or not (UX-NAV-BAR).
        match d.job.tab() {
            Some(tab) if tab != self.nav.tab => {
                if self.with_tab(tab, |m| m.dispatch(d, now)).is_none() {
                    self.log(now, "drop reply of a page not loaded");
                }
            }
            _ => self.dispatch(d, now),
        }
        self.billboard_play_check(now);
    }

    fn dispatch(&mut self, d: Done, now: Instant) {
        match (d.job, d.reply) {
            (Job::Home(service), Reply::Home(r)) => self.home_done(service, r, now),
            (Job::Home(service), Reply::Expired(c)) => self.expired_done(service, c, now),
            (Job::Relogin(service), Reply::Home(r)) => self.relogin_done(service, r, now),
            (Job::Row { service, index, from, .. }, Reply::Row(r)) => self.row_done(service, index, from, r, now),
            (Job::Details(_), Reply::Details(r)) => self.details_done(r, now),
            (Job::Seasons(_), Reply::Seasons(r)) => self.seasons_done(r, now),
            (Job::Episodes { season, from }, Reply::Episodes(r)) => self.episodes_done(season, from, r, now),
            (Job::Search { service, term }, Reply::Search(r)) => self.search_done(service, term, r, now),
            (Job::Page { service, kind }, Reply::Page(r)) => self.page_done(service, kind, r, now),
            (Job::PageRow { service, index, from, .. }, Reply::Row(r)) => self.row_done(service, index, from, r, now),
            (Job::Current { service, ids }, Reply::Current(r)) => self.current_done(service, ids, r, now),
            (Job::List { service, item, add }, Reply::List(r)) => self.list_done(service, item, add, r, now),
            (j, r) => self.log(now, format!("reply does not match its job: {j:?} {r:?}")),
        }
    }

    /// The rows of `service` in `home.rows` (an empty range at its place when it has none).
    pub fn rows_of(&self, service: ServiceId) -> std::ops::Range<usize> {
        let r = &self.home.rows;
        r.partition_point(|x| x.service < service)..r.partition_point(|x| x.service <= service)
    }

    /// Replace the rows of `service` with the rows of `home`, ordered by rank (review N4). The
    /// focus and the first visible row stay on the same rows of the other services. `index`:
    /// a row of `home` (as given); returns its place among the new rows of the service.
    pub(crate) fn set_rows(&mut self, service: ServiceId, home: Home, index: Option<usize>) -> Option<usize> {
        let mut rows: Vec<(usize, Row)> = home.rows.into_iter().enumerate().collect();
        rows.sort_by_key(|(_, r)| r.rank);
        let index = index.and_then(|i| rows.iter().position(|(j, _)| *j == i));
        let new: Vec<RowState> = rows
            .into_iter()
            .map(|(_, row)| {
                let n = row.items.len();
                RowState { service, next: (n < row.length).then_some(n as u32), row, loading: false, failed: false, col: 0, left: 0, asked: None, end_wait: false }
            })
            .collect();
        let n = new.len();
        let range = self.rows_of(service);
        let (s, e) = (range.start, range.end);
        let anchor = self.anchor();
        self.home.rows.splice(s..e, new);
        let shift = |i: usize| if i >= e { i - (e - s) + n } else { i };
        self.home.focus = shift(self.home.focus);
        self.restore(anchor.map(|(r, off)| (shift(r), off)));
        index
    }

    fn section_mut(&mut self, service: ServiceId) -> Option<&mut Section> {
        self.home.sections.iter_mut().find(|s| s.service == service)
    }

    fn home_done(&mut self, service: ServiceId, r: Res<Home>, now: Instant) {
        let Some(since) = self.section_mut(service).map(|s| s.since) else { return };
        self.added.retain(|s| *s != service);
        match r {
            Ok(mut h) => {
                let was_empty = self.home.rows.is_empty();
                let focus = self.home.focus;
                self.set_billboard(service, h.billboard.take(), now);
                self.set_rows(service, h, None);
                self.home_current(service, now);
                if let Some(sec) = self.section_mut(service) {
                    sec.load = Load::Ready;
                    sec.expired = None;
                }
                if was_empty || !self.home.moved {
                    self.home.focus = 0;
                    self.scroll_to(0.0);
                }
                let range = self.rows_of(service);
                let n = range.len();
                let per = self.home.rows[range.clone()].iter().map(|r| r.row.items.len()).min().unwrap_or(0);
                self.log(now, format!("section={} ready title={} rows={n}", service.name(), service.label()));
                self.log(now, format!("page=home ready ms={} rows={n} min_items={per}", ms(now - since)));
                if let Some((ri, cw)) = self.home.rows.iter().enumerate().skip(range.start).take(n).find(|(_, r)| r.row.context == "continueWatching") {
                    let lines: Vec<String> = cw
                        .row
                        .items
                        .iter()
                        .take(5)
                        .enumerate()
                        .map(|(i, t)| format!("progress row={ri} col={i} id={} pct={}", t.id, progress(t).map_or("-".into(), |p| format!("{:.1}", p * 100.0))))
                        .collect();
                    for l in lines {
                        self.log(now, l);
                    }
                }
                if was_empty || self.home.focus != focus {
                    self.log_focus(now);
                }
            }
            Err(e) => {
                if let Some(sec) = self.section_mut(service) {
                    sec.load = Load::Failed(e.to_string());
                }
                self.log(now, format!("section={} failed title={}", service.name(), service.label()));
                self.log(now, format!("error page=home retry ({e})"));
            }
        }
    }

    // ---- login expired (M5) ----

    /// The expired state of the section of `service`.
    pub fn expired(&self, service: ServiceId) -> Option<Expired> {
        self.home_tab().sections.iter().find(|s| s.service == service).and_then(|s| s.expired)
    }

    /// The home of `service` said "not logged in" (REQ-MSV-040): the section shows the cached
    /// titles (`cached`), else only the login prompt. The other sections do not change.
    fn expired_done(&mut self, service: ServiceId, cached: Option<Cached>, now: Instant) {
        if self.section_mut(service).is_none() {
            return;
        }
        let was_empty = self.home.rows.is_empty();
        let fetched = cached.as_ref().map(|c| c.fetched);
        let home = cached.map_or(Home { generation: 0, rows: Vec::new(), billboard: None }, |c| c.home);
        self.set_rows(service, home, None);
        if let Some(sec) = self.section_mut(service) {
            sec.load = Load::Ready;
            sec.expired = Some(Expired { fetched });
        }
        if was_empty || !self.home.moved {
            self.home.focus = 0;
            self.scroll_to(0.0);
        }
        let n = self.rows_of(service).len();
        let cache = fetched.map_or("none".to_string(), |t| format!("fetched={t} ({})", catalog_cache::local_text(t)));
        self.log(now, format!("section={} expired service={} rows={n} cache={cache}", service.name(), service.name()));
        // Added back with an expired login (M6, REQ-MSV-052): the re-login screen of M5.
        if let Some(i) = self.added.iter().position(|s| *s == service) {
            self.added.remove(i);
            if self.page() == PageKind::Home {
                self.open_relogin(service, None, now);
            }
        }
    }

    /// Open the re-login screen of `service` (REQ-MSV-041). `title`: the title to play after it.
    pub fn open_relogin(&mut self, service: ServiceId, title: Option<TitleRef>, now: Instant) {
        if self.relogin.is_some() {
            return;
        }
        let id = title.as_ref().map_or("-".to_string(), |t| t.id.clone());
        self.log(now, format!("relogin open service={} id={id}", service.name()));
        self.relogin = Some(Relogin { service, title, checking: false, status: RELOGIN_WAIT.into() });
    }

    /// The `L` key on the home page: the re-login screen of the focused row's service when it
    /// is expired, else of the first expired section.
    pub fn relogin_key(&mut self, now: Instant) {
        if self.page() != PageKind::Home || self.relogin.is_some() {
            return;
        }
        let focused = self.home.rows.get(self.home.focus).map(|r| r.service).filter(|s| self.expired(*s).is_some());
        let first = self.home_tab().sections.iter().find(|s| s.expired.is_some()).map(|s| s.service);
        if let Some(s) = focused.or(first) {
            self.open_relogin(s, None, now);
        }
    }

    /// "重新檢查" (`via` button, enter, mtime): reload the login data, then ask for the home
    /// once (REQ-MSV-042). One check at a time.
    pub fn relogin_check(&mut self, via: &str, now: Instant) {
        let Some(r) = self.relogin.as_mut() else { return };
        if r.checking {
            return;
        }
        r.checking = true;
        r.status = RELOGIN_CHECKING.into();
        let service = r.service;
        self.log(now, format!("relogin check service={} via={via}", service.name()));
        self.send(Job::Relogin(service), true);
    }

    /// "取消": back to the page under the screen.
    pub fn relogin_cancel(&mut self, now: Instant) {
        if let Some(r) = self.relogin.take() {
            self.log(now, format!("relogin cancel service={}", r.service.name()));
        }
    }

    /// The result of a re-login check. Logged in: the section shows the new home, the screen
    /// closes, and the picked title opens and plays (REQ-MSV-043). Else the screen stays.
    fn relogin_done(&mut self, service: ServiceId, r: Res<Home>, now: Instant) {
        let open = self.relogin.as_ref().is_some_and(|x| x.service == service);
        match r {
            Ok(h) => {
                self.home_done(service, Ok(h), now);
                self.log(now, format!("relogin ok service={}", service.name()));
                if !open {
                    return;
                }
                let picked = self.relogin.take().and_then(|x| x.title);
                if let Some(t) = picked {
                    // The title as the new home gives it (the cache has no kind), else as picked.
                    let range = self.rows_of(service);
                    let t = self.home.rows[range].iter().flat_map(|r| r.row.items.iter()).find(|x| x.id == t.id).cloned().unwrap_or(t);
                    while self.page() != PageKind::Home {
                        self.back(now);
                    }
                    self.open_details(service, t, now);
                    self.play_when_ready = self.details.as_ref().map(|d| d.key.clone());
                }
            }
            Err(e) => {
                let still = matches!(e, CatalogError::NotLoggedIn(_));
                self.log(now, format!("relogin failed service={} still_expired={still} ({e})", service.name()));
                if let Some(x) = self.relogin.as_mut().filter(|_| open) {
                    x.checking = false;
                    x.status = if still { RELOGIN_STILL.into() } else { format!("檢查失敗：{e}") };
                }
            }
        }
    }

    /// After a re-login: play the title of the details page once it can play.
    fn play_if_waiting(&mut self, now: Instant) {
        let Some(d) = self.details.as_ref() else { return };
        if self.play_when_ready.as_ref() != Some(&d.key) {
            return;
        }
        let ready = if d.item.kind == Kind::Show { d.ep_load == Some(Load::Ready) } else { d.load == Load::Ready };
        if ready {
            self.play_when_ready = None;
            self.log(now, "relogin play picked title");
            self.request_play(None, now);
        }
    }

    /// Row `index` of the rows of `service`, and its index in `home.rows`.
    fn service_row(&mut self, service: ServiceId, index: usize) -> Option<(usize, &mut RowState)> {
        let range = self.rows_of(service);
        let gi = range.start + index;
        if gi >= range.end {
            return None;
        }
        self.home.rows.get_mut(gi).map(|r| (gi, r))
    }

    /// A row page of row `index` of `service` (logs name the row by its index in `home.rows`).
    fn row_done(&mut self, service: ServiceId, index: usize, from: u32, r: Res<RowOutcome>, now: Instant) {
        let mut ms = 0;
        if let Some((_, rs)) = self.service_row(service, index) {
            rs.loading = false;
            rs.end_wait = false;
            ms = rs.asked.take().map_or(0, |t| now.saturating_duration_since(t).as_millis());
        }
        let gi = self.rows_of(service).start + index;
        match r {
            Ok(RowOutcome::Page(p)) => {
                let Some((index, rs)) = self.service_row(service, index) else { return };
                if from as usize != rs.row.items.len() {
                    return;
                }
                let count = p.items.len();
                rs.row.items.extend(p.items);
                rs.next = p.next.filter(|_| rs.row.items.len() < rs.row.length && count > 0);
                let (total, next, left, col) = (rs.row.items.len(), rs.next, rs.left, rs.col);
                let next = next.map_or("-".into(), |n| n.to_string());
                self.log(now, format!("row={index} loaded from={from} count={count} ms={ms} total={total} next={next} left={left} col={col}"));
                self.row_current(gi, from as usize, now);
            }
            Ok(RowOutcome::Refreshed { mut home, index: ni, matched, page }) => {
                // The home came again: its billboard too (UX-HOME review nit 3).
                self.set_billboard(service, home.billboard.take(), now);
                let local = self.set_rows(service, home, Some(ni));
                let range = self.rows_of(service);
                if matched
                    && let Some(li) = local
                    && let Some((_, rs)) = self.service_row(service, li)
                    && from as usize == rs.row.items.len()
                {
                    rs.row.items.extend(page.items);
                    rs.next = page.next.filter(|_| rs.row.items.len() < rs.row.length);
                }
                let h = &mut self.home;
                if range.contains(&h.focus) || h.focus >= h.rows.len() {
                    h.focus = h.focus.min(range.end.saturating_sub(1)).min(h.rows.len().saturating_sub(1));
                }
                let new_row = range.start + local.unwrap_or(ni);
                self.log(now, format!("row={gi} home refreshed matched={matched} new_row={new_row}"));
                self.home_current(service, now);
                self.log_focus(now);
            }
            Err(e) => {
                if let Some((_, rs)) = self.service_row(service, index) {
                    rs.failed = true;
                }
                self.log(now, format!("error page=home row={gi} ({e})"));
            }
        }
    }

    // ---- current episodes of show cards (UX-CARD) ----

    /// The home of `service` came (again): its current episodes go (lead decision 112), and the
    /// shows of its "continue watching" rows without progress in the home data are asked for.
    fn home_current(&mut self, service: ServiceId, now: Instant) {
        self.cur.retain(|k, _| k.service != service);
        self.bump_key((Slot::Card, Some(service)));
        for ri in self.rows_of(service) {
            self.row_current(ri, 0, now);
        }
    }

    /// Items `from..` of home row `ri` came: when it is the "continue watching" row, one request
    /// for the current episode of its shows that have no progress in the home data and no
    /// entry yet (lead decision 112 supplement: one request per page, this row only).
    fn row_current(&mut self, ri: usize, from: usize, now: Instant) {
        let Some(rs) = self.home.rows.get(ri).filter(|rs| rs.row.context == CONTINUE) else { return };
        let service = rs.service;
        let ids: Vec<String> = rs.row.items.iter().skip(from).filter(|t| t.kind == Kind::Show && progress(t).is_none()).map(|t| t.id.clone()).collect();
        self.want_current(service, ids, "row", now);
    }

    /// One request for the current episode of the shows `ids` of `service` that have no entry
    /// yet. `why`: `row` (the "continue watching" row) or `card` (a card opens). The log line
    /// has the number of ids only (no title).
    pub(crate) fn want_current(&mut self, service: ServiceId, ids: Vec<String>, why: &str, now: Instant) {
        let ids: Vec<String> = ids.into_iter().filter(|id| !self.cur.contains_key(&key(service, id))).collect();
        if ids.is_empty() {
            return;
        }
        for id in &ids {
            self.cur.insert(key(service, id), Cur::Pending);
        }
        self.log(now, format!("card current request service={} why={why} ids={}", service.name(), ids.len()));
        self.send(Job::Current { service, ids }, false);
    }

    fn current_done(&mut self, service: ServiceId, ids: Vec<String>, r: Res<Vec<(String, CurrentEp)>>, now: Instant) {
        match r {
            Ok(list) => {
                let mut got: HashMap<String, CurrentEp> = list.into_iter().collect();
                let found = ids.iter().filter(|id| got.contains_key(*id)).count();
                for id in ids.iter() {
                    self.cur.insert(key(service, id), Cur::Ready(got.remove(id)));
                }
                self.log(now, format!("card current ready service={} ids={} found={found}", service.name(), ids.len()));
            }
            Err(e) => {
                for id in ids.iter() {
                    self.cur.insert(key(service, id), Cur::Failed);
                }
                self.log(now, format!("card current failed service={} ids={} ({e})", service.name(), ids.len()));
            }
        }
    }

    /// The progress of title `t` of `service` on a card: fraction, watched and total seconds,
    /// and for a show its current episode (REQ-UX-004, 006, lead decision 112).
    /// - A movie: the home data (bookmark and runtime).
    /// - A show: its current episode, when read (`cur`). In the "continue watching" row (`cw`)
    ///   the home data comes first. A tile of another row (`open` false) shows no progress for
    ///   a show.
    pub fn card_progress(&self, service: ServiceId, t: &TitleRef, cw: bool, open: bool) -> (Option<(f32, u32, u32)>, Option<&CurrentEp>) {
        if t.kind != Kind::Show {
            return (watched(t.bookmark_s, t.runtime_s), None);
        }
        let ep = match self.cur.get(&key(service, &t.id)) {
            Some(Cur::Ready(Some(e))) => Some(e),
            _ => None,
        };
        let ep_prog = ep.and_then(|e| watched(e.bookmark_s, e.runtime_s));
        let home = watched(t.bookmark_s, t.runtime_s).filter(|_| cw);
        match (open, cw) {
            (false, false) => (None, None),
            (false, true) => (home.or(ep_prog), None),
            (true, _) => match ep_prog {
                Some(p) => (Some(p), ep),
                None => (home, None),
            },
        }
    }

    fn details_done(&mut self, r: Res<Details>, now: Instant) {
        let Some(d) = self.details.as_mut() else { return };
        let mut changed = None;
        let line = match r {
            Ok(x) => {
                d.load = Load::Ready;
                // The kind of the details wins over the kind of the card (DEF-DSN-SHOWKIND): a
                // Disney+ card can say movie (a `runtime` part) for a show. Netflix gives both
                // from the same field, so nothing changes there.
                let card = d.item.kind;
                if x.kind == Kind::Show && card != Kind::Show {
                    d.item.kind = Kind::Show;
                    d.seasons_load = Some(Load::Loading);
                    changed = Some(("show", card, d.key.clone()));
                } else if x.kind == Kind::Movie && card == Kind::Show {
                    d.item.kind = Kind::Movie;
                    d.seasons.clear();
                    d.episodes.clear();
                    d.seasons_load = None;
                    d.ep_load = None;
                    changed = Some(("movie", card, d.key.clone()));
                }
                d.data = Some(x);
                format!("page=details ready ms={} id={}", ms(now - d.since), d.key.id)
            }
            Err(e) => {
                d.load = Load::Failed(e.to_string());
                format!("error page=details retry ({e})")
            }
        };
        self.log(now, line);
        if let Some((kind, card, id)) = changed {
            let card = format!("{card:?}").to_lowercase();
            self.log(now, format!("page=details kind={kind} (card={card}) id={}", id.id));
            if kind == "show" {
                self.send(Job::Seasons(id), false);
            }
        }
        self.settle_pick(now);
        self.play_if_waiting(now);
    }

    fn seasons_done(&mut self, r: Res<Vec<Season>>, now: Instant) {
        // Not a show any more (the details said movie): the seasons asked for the card stay out.
        let Some(d) = self.details.as_mut().filter(|d| d.item.kind == Kind::Show) else { return };
        match r {
            Ok(s) => {
                let n = s.len();
                d.seasons = s;
                d.seasons_load = Some(Load::Ready);
                // The season of the service's current episode when the details are there (else
                // `settle_pick` may switch to it later).
                let cur = d.data.as_ref().and_then(|x| x.current_episode.as_ref()).and_then(|c| c.season);
                let first = cur.and_then(|n| d.seasons.iter().position(|s| s.number == n)).unwrap_or(0);
                self.log(now, format!("seasons count={n}"));
                if n > 0 {
                    self.select_season(first, now);
                }
            }
            Err(e) => {
                d.seasons_load = Some(Load::Failed(e.to_string()));
                self.log(now, format!("error page=details seasons retry ({e})"));
            }
        }
    }

    fn episodes_done(&mut self, season: TitleKey, from: u32, r: Res<Page<Episode>>, now: Instant) {
        let Some(d) = self.details.as_mut() else { return };
        if d.seasons.get(d.season).map(|s| key(d.key.service, &s.id)).as_ref() != Some(&season) {
            return;
        }
        match r {
            Ok(p) => {
                if from as usize != d.episodes.len() {
                    return;
                }
                d.episodes.extend(p.items);
                if let Some(next) = p.next {
                    self.send(Job::Episodes { season, from: next }, false);
                    return;
                }
                d.ep_load = Some(Load::Ready);
                let number = d.seasons[d.season].number;
                let line = format!("page=episodes ready ms={} season={number} count={}", ms(now - d.ep_since), d.episodes.len());
                let first = self.play_first.take_if(|(s, _, _)| *s == d.season);
                self.log(now, line);
                if let Some((_, ep, unattended)) = first {
                    self.request_play(Some(ep), now);
                    self.play_unattended = unattended;
                }
                self.settle_pick(now);
                self.play_if_waiting(now);
            }
            Err(e) => {
                d.ep_load = Some(Load::Failed(e.to_string()));
                self.log(now, format!("error page=details episodes retry ({e})"));
                if self.play_first.take().is_some() {
                    self.log(now, "play next: the next season did not load");
                    self.next_failed = Some(e.to_string());
                }
            }
        }
    }

    /// The result of one service shows at once, whatever the others do (REQ-MSV-010, 011). A
    /// reply for another term than the one sent last is dropped (`apply` drops it first by its
    /// generation).
    fn search_done(&mut self, service: ServiceId, term: String, r: Res<Page<TitleRef>>, now: Instant) {
        if self.search.sent.as_deref() != Some(term.as_str()) {
            self.log(now, format!("drop stale search service={}", service.name()));
            return;
        }
        let Some(g) = self.search.groups.iter_mut().find(|g| g.service == service) else { return };
        let took = ms(now - g.since);
        let line = match r {
            Ok(p) => {
                g.results = p.items;
                g.load = Load::Ready;
                let n = g.results.len();
                format!("page=search ready service={} ms={took} count={n}{}", service.name(), if n == 0 { " (沒有結果)" } else { "" })
            }
            Err(e) => {
                g.results.clear();
                g.load = Load::Failed(e.to_string());
                format!("error page=search service={} ms={took} retry ({e})", service.name())
            }
        };
        self.log(now, line);
    }

    // ---- actions ----

    pub(crate) fn log_focus(&mut self, now: Instant) {
        let (r, c) = (self.home.focus, self.home.rows.get(self.home.focus).map_or(0, |r| r.col));
        self.log(now, format!("focus row={r} col={c}"));
    }

    /// Arrow key or wheel step on the current page.
    pub fn move_focus(&mut self, dir: Dir, now: Instant) {
        match self.page() {
            PageKind::Home => self.home_move(dir, now),
            PageKind::Details => self.details_move(dir, now),
            PageKind::Search => self.search_move(dir, now),
        }
    }

    fn home_move(&mut self, dir: Dir, now: Instant) {
        if self.home.rows.is_empty() {
            return;
        }
        let h = &mut self.home;
        h.moved = true;
        h.head.focus = None;
        match dir {
            Dir::Up => h.focus = h.focus.saturating_sub(1),
            Dir::Down => h.focus = (h.focus + 1).min(h.rows.len() - 1),
            Dir::Left => {
                let r = &mut h.rows[h.focus];
                r.col = r.col.saturating_sub(1);
            }
            Dir::Right => {
                let r = &mut h.rows[h.focus];
                if r.failed && r.col + 1 >= r.row.items.len() {
                    r.failed = false; // explicit retry at the end of the row
                }
                r.col = (r.col + 1).min(r.row.items.len().saturating_sub(1));
            }
        }
        self.ensure_visible();
        self.log_focus(now);
        let f = self.home.focus;
        if matches!(dir, Dir::Left | Dir::Right) || self.moved_sideways(f) {
            self.maybe_more(f, now);
        }
    }

    /// The scroll targets for the smooth scrolling (UX-SMOOTH-SCROLL): the page, each home row,
    /// the episode list of the details page (its title and season).
    pub(crate) fn scroll_targets(&self) -> crate::browse_scroll::Targets {
        crate::browse_scroll::Targets {
            page_key: self.nav.tab.map_or("home", NavPage::name).to_string(),
            page: self.home.scroll,
            rows: self.home.rows.iter().map(|r| r.left as f32).collect(),
            ep: self.details.as_ref().map(|d| (format!("{}:{}:{}", d.key.service.name(), d.key.id, d.season), d.ep_top as f32)),
        }
    }

    /// Scroll so the focused tile is fully visible. The page scrolls only when the focused row
    /// is not fully in view (REQ-BRW-011): up to the row (with its section title, or to the page
    /// top for the first row), or down until its bottom is in view.
    pub fn ensure_visible(&mut self) {
        let lay = home_layout(self);
        let f = self.home.focus;
        if let Some(i) = lay.iter().position(|&(l, _)| l == Line::Row(f)) {
            let y = lay[i].1;
            let (s, v) = (self.home.scroll, self.home.view_h);
            if y < s {
                let block = match i.checked_sub(1).map(|j| lay[j]) {
                    _ if f == 0 => 0.0,
                    Some((Line::Title(_), ty)) => ty,
                    _ => y,
                };
                self.scroll_to(block);
            } else if y + self.home.row_h > s + v {
                self.scroll_to(y + self.home.row_h - v);
            }
        }
        self.fit_col(f);
    }

    /// Scroll row `ri` sideways so its focused tile is fully visible.
    fn fit_col(&mut self, ri: usize) {
        let vc = self.home.vis_cols.max(1);
        if let Some(r) = self.home.rows.get_mut(ri) {
            if r.col < r.left {
                r.left = r.col;
            } else if r.col >= r.left + vc {
                r.left = r.col + 1 - vc;
            }
        }
    }

    /// Set the page position to `y` points, kept between the page top and the end of the page,
    /// and `HomeState::top` with it.
    pub fn scroll_to(&mut self, y: f32) {
        let lay = home_layout(self);
        let row_h = self.home.row_h;
        let end = lay.last().map_or(0.0, |&(l, ly)| ly + l.height(row_h)) + PAGE_PAD;
        let s = y.min(end - self.home.view_h).max(0.0);
        self.home.scroll = s;
        self.home.top = lay
            .iter()
            .find_map(|&(l, ly)| match l {
                Line::Row(r) if ly + row_h > s => Some(r),
                _ => None,
            })
            .unwrap_or(0);
    }

    /// The first row in view, and the page position relative to the top of that row. None at
    /// the page top: the page stays at its top when lines above change.
    pub(crate) fn anchor(&self) -> Option<(usize, f32)> {
        if self.home.scroll <= 0.0 {
            return None;
        }
        let y = row_y(self, self.home.top)?;
        Some((self.home.top, self.home.scroll - y))
    }

    /// After lines above changed (rows or a billboard came or went): row `anchor.0` at the
    /// same place in view as before (`anchor`).
    pub(crate) fn restore(&mut self, anchor: Option<(usize, f32)>) {
        let y = anchor.and_then(|(r, off)| Some(row_y(self, r)? + off)).unwrap_or(self.home.scroll);
        self.scroll_to(y);
    }

    /// Whether row `ri` is fully in view.
    pub fn row_in_view(&self, ri: usize) -> bool {
        let (s, v, h) = (self.home.scroll, self.home.view_h, self.home.row_h);
        row_y(self, ri).is_some_and(|y| y >= s && y + h <= s + v)
    }

    /// Vertical wheel on the home page or a top bar page (REQ-BRW-011, lead decision 105): the
    /// page scrolls by `dy` points (positive: down). The focus stays, unless its row (or the
    /// billboard) went fully out of view (`focus_into_view`).
    pub fn wheel_scroll(&mut self, dy: f32, now: Instant) {
        if self.page() != PageKind::Home || self.home.sections.is_empty() {
            return;
        }
        let before = self.home.scroll;
        self.scroll_to(before + dy);
        if self.home.scroll != before {
            self.home.moved = true;
        }
        if dy != 0.0 {
            self.focus_into_view(dy > 0.0, "wheel", now);
        }
        let h = &self.home;
        let (c, left) = h.rows.get(h.focus).map_or((0, 0), |r| (r.col, r.left));
        let line = format!("wheel dy={dy:.0} scroll={:.0} top={} focus row={} col={c} left={left}", h.scroll, h.top, h.focus);
        self.log(now, line);
    }

    /// A drag or fling of the page (UX-FLICK-SCROLL, REQ-UX-069): the page position to `y`
    /// points, kept in range (`scroll_to`). The focus as for the wheel (REQ-BRW-011, lead
    /// decision 105). Returns the position.
    pub fn drag_page(&mut self, y: f32, now: Instant) -> f32 {
        if self.page() != PageKind::Home || self.home.sections.is_empty() {
            return self.home.scroll;
        }
        let before = self.home.scroll;
        self.scroll_to(y);
        let s = self.home.scroll;
        if s != before {
            self.home.moved = true;
            self.focus_into_view(s > before, "drag", now);
        }
        s
    }

    /// A drag or fling of row `ri` (UX-FLICK-SCROLL): its first column to `c` (columns, may be
    /// between two cards), kept between the row's two ends. The target `RowState::left` is the
    /// nearest whole card. When the focused card of the row goes out of view, the focus goes to
    /// the row's first card in view (REQ-UX-069). Returns the kept position.
    pub fn drag_row(&mut self, ri: usize, c: f32, now: Instant) -> f32 {
        let vis = self.home.vis_cols.max(1);
        let Some(r) = self.home.rows.get_mut(ri) else { return c.max(0.0) };
        let len = r.row.items.len();
        let c = c.clamp(0.0, len.saturating_sub(vis) as f32);
        let left = c.round() as usize;
        if left != r.left {
            r.left = left;
            if r.col < left || r.col >= left + vis {
                r.col = left.min(len.saturating_sub(1));
            }
            let col = r.col;
            self.log(now, format!("row={ri} drag left={left} col={col}"));
            self.maybe_more(ri, now);
        }
        c
    }

    /// A drag or fling of the episode list of the details page (UX-FLICK-SCROLL): its first
    /// line to `e` (lines, may be between two), kept in range. The target `ep_top` is the
    /// nearest whole line; the focused episode stays in view. Returns the kept position.
    pub fn drag_ep(&mut self, e: f32, now: Instant) -> f32 {
        let Some(d) = self.details.as_mut() else { return 0.0 };
        let vis = d.ep_vis.max(1);
        let len = d.episodes.len();
        let e = e.clamp(0.0, len.saturating_sub(vis) as f32);
        let top = e.round() as usize;
        if top != d.ep_top {
            d.ep_top = top;
            d.ep_focus = d.ep_focus.clamp(top, (top + vis - 1).min(len.saturating_sub(1)).max(top));
            let f = d.ep_focus;
            self.log(now, format!("details drag top={top} focus={f}"));
        }
        e
    }

    /// After a wheel scroll or a drag (`via`): when the focused row is fully out of view, the focus goes to the
    /// first fully visible row (`down`) or the last one, at the same place in the row (the last
    /// tile of a shorter row). The page does not scroll. A focus on the billboard goes the same
    /// way once the billboard is fully out of view; a focus on the top bar stays.
    fn focus_into_view(&mut self, down: bool, via: &str, now: Instant) {
        let (s, v, row_h) = (self.home.scroll, self.home.view_h, self.home.row_h);
        match self.home.head.focus {
            Some(Focus::Billboard(_)) if s >= home::BILLBOARD_H => {}
            Some(_) => return,
            None => {
                let f = self.home.focus;
                if row_y(self, f).is_none_or(|y| y + row_h > s && y < s + v) {
                    return;
                }
            }
        }
        let rows: Vec<(usize, f32)> = home_layout(self)
            .into_iter()
            .filter_map(|(l, y)| match l {
                Line::Row(r) => Some((r, y)),
                _ => None,
            })
            .collect();
        let pick = |want: &dyn Fn(f32) -> bool| if down { rows.iter().find(|r| want(r.1)) } else { rows.iter().rev().find(|r| want(r.1)) }.map(|r| r.0);
        let full = |y: f32| y >= s && y + row_h <= s + v;
        let part = |y: f32| y + row_h > s && y < s + v;
        let Some(ri) = pick(&full).or_else(|| pick(&part)) else { return };
        let col = self.home.rows.get(self.home.focus).map_or(0, |r| r.col);
        let r = &mut self.home.rows[ri];
        r.col = col.min(r.row.items.len().saturating_sub(1));
        self.home.focus = ri;
        self.home.head.focus = None;
        self.fit_col(ri);
        let c = self.home.rows[ri].col;
        self.log(now, format!("focus row={ri} col={c} via={via}"));
        if self.moved_sideways(ri) {
            self.maybe_more(ri, now);
        }
    }

    /// Row `ri` is not at its first card. Only such a row, or a sideways move, asks for more
    /// cards: not a row the focus or the page only passes (REQ-BRW-013).
    fn moved_sideways(&self, ri: usize) -> bool {
        self.home.rows.get(ri).is_some_and(|r| r.left > 0)
    }

    /// After a sideways move of row `i` (keys, wheel, arrows, drag and fling): ask for its next
    /// page when fewer than 2 screens of loaded cards are right of the view (REQ-BRW-013,
    /// `prefetch`). `left` is the target of the scroll animation, so a smooth scroll or a fling
    /// asks before it ends. The view at the last loaded card while the page is on its way: one
    /// `end wait` line. The `request` line gets ` queued` when the `Loader` queues the job
    /// (`row_submitted`).
    pub fn maybe_more(&mut self, i: usize, now: Instant) {
        let vc = self.home.vis_cols.max(1);
        let Some(service) = self.home.rows.get(i).map(|r| r.service) else { return };
        let start = self.rows_of(service).start;
        let Some(r) = self.home.rows.get_mut(i) else { return };
        let len = r.row.items.len();
        if r.loading && r.left + vc >= len && !r.end_wait {
            r.end_wait = true;
            self.log(now, format!("row={i} end wait"));
            return;
        }
        let Some(from) = r.next else { return };
        if !prefetch(r.left, vc, len, true, r.loading || r.failed) {
            return;
        }
        r.loading = true;
        r.asked = Some(now);
        r.end_wait = false;
        let ahead = ahead(r.left, vc, len);
        // The row job names the row by its index among the rows of its service: rows of
        // another service may come in before it while it runs.
        let (index, row) = (i - start, r.row.clone());
        let job = match self.nav.tab {
            None => Job::Row { service, index, row, from },
            Some(kind) => Job::PageRow { service, kind, index, row, from },
        };
        let key = job.row_key();
        self.send(job, false);
        self.log(now, format!("row={i} request from={from} ahead={ahead}"));
        if let Some(k) = key {
            self.req_lines.push((self.logs.len() - 1, k));
        }
    }

    /// Send the jobs of `out` to `loader`, after its waiting row jobs that are not needed any
    /// more went (`drop_stale_rows`; before: a new home request removes them without a line).
    pub fn submit_jobs(&mut self, loader: &mut Loader, now: Instant) {
        self.drop_stale_rows(loader, now);
        for (job, pgen) in std::mem::take(&mut self.out) {
            let key = job.row_key();
            let queued = loader.submit(job, pgen);
            if let Some(k) = key {
                self.row_submitted(k, queued);
            }
        }
    }

    /// The `Loader` took the row job of `key` (`Loader::submit`): its `request` line ends with
    /// ` queued` when the job waits (all rows together, TD-LOADER-STALE).
    fn row_submitted(&mut self, key: RowKey, queued: bool) {
        let Some(i) = self.req_lines.iter().position(|(_, k)| *k == key) else { return };
        let (line, _) = self.req_lines.remove(i);
        if queued && let Some(l) = self.logs.get_mut(line) {
            l.push_str(" queued");
        }
    }

    /// The log lines not yet printed. The `request` lines are final: take them after the jobs
    /// went to the `Loader`.
    pub fn take_logs(&mut self) -> Vec<String> {
        self.req_lines.clear();
        std::mem::take(&mut self.logs)
    }

    /// A waiting row job is still needed (TD-LOADER-STALE): its generation is the current one,
    /// its tab is shown, and the browse view is shown (`away` false).
    fn row_wanted(&self, job: &Job, pgen: u64) -> bool {
        !self.away && job.tab() == Some(self.nav.tab) && pgen == self.generation(Self::gen_key(job))
    }

    /// Drop the waiting row jobs that are not needed any more (`row_wanted`): after a page
    /// switch, a profile switch, or when the browse view is left (play). Runs at each
    /// `submit_jobs` (each frame), so every one of these times is covered. A running job is not
    /// stopped: its reply is applied or dropped by its generation as before. A dropped row of
    /// the current generation is not loading any more, so it asks again when it moves right
    /// past the threshold (also back on its tab). One log line when a job goes.
    fn drop_stale_rows(&mut self, loader: &mut Loader, now: Instant) {
        let dropped = loader.drop_stale(|j, g| self.row_wanted(j, g));
        if dropped.is_empty() {
            return;
        }
        self.log(now, format!("loader drop stale rows={}", dropped.len()));
        for (job, pgen) in dropped {
            let (Some(tab), Some((service, _, index))) = (job.tab(), job.row_key()) else { continue };
            if pgen != self.generation(Self::gen_key(&job)) {
                // A new home or page replaces the rows (or they are gone).
                continue;
            }
            self.with_tab(tab, |m| {
                if let Some((_, rs)) = m.service_row(service, index) {
                    rs.loading = false;
                    rs.end_wait = false;
                    rs.asked = None;
                }
            });
        }
    }

    /// Click on a home tile (or `click=<row>,<col>`): focus it and open its details.
    pub fn click_home(&mut self, row: usize, col: usize, now: Instant) {
        if self.page() != PageKind::Home || self.relogin.is_some() {
            return;
        }
        let Some(r) = self.home.rows.get_mut(row) else { return };
        if col >= r.row.items.len() {
            return;
        }
        r.col = col;
        self.home.focus = row;
        self.home.moved = true;
        self.home.head.focus = None;
        self.ensure_visible();
        self.log_focus(now);
        self.open_focused(now);
    }

    /// Enter: open the focused title, or retry on an error page.
    pub fn enter(&mut self, now: Instant) {
        if self.relogin.is_some() {
            self.relogin_check("enter", now);
            return;
        }
        if self.page() == PageKind::Home && self.home.rows.is_empty() && self.home.sections.iter().any(|s| s.expired.is_some()) {
            self.relogin_key(now);
            return;
        }
        if self.failed() {
            self.retry("enter", now);
            return;
        }
        self.open_focused(now);
    }

    fn open_focused(&mut self, now: Instant) {
        match self.page() {
            PageKind::Home => {
                let h = &self.home;
                if let Some((service, t)) = h.rows.get(h.focus).and_then(|r| Some((r.service, r.row.items.get(r.col)?.clone()))) {
                    // A title of an expired service: the re-login screen (REQ-MSV-041).
                    if self.expired(service).is_some() {
                        self.open_relogin(service, Some(t), now);
                    } else {
                        self.open_details(service, t, now);
                    }
                }
            }
            PageKind::Search => match self.search.focus {
                Some(f) => {
                    if let Some((service, t)) = self.search.result(f) {
                        self.open_details(service, t, now);
                    }
                }
                // From the text field: the first result.
                None => self.search_move(Dir::Down, now),
            },
            PageKind::Details if self.details.as_ref().is_some_and(|d| d.list_focus) => self.details_list_press(now),
            PageKind::Details => self.request_play(None, now),
        }
    }

    /// Play the movie of the details page, or episode `ep` (default: the focused one) of the show.
    pub fn request_play(&mut self, ep: Option<usize>, now: Instant) {
        self.play_unattended = 0;
        let Some(d) = self.details.as_mut() else { return };
        let title = d.key.clone();
        let id = if d.item.kind == Kind::Show {
            let i = ep.unwrap_or(d.ep_focus);
            let Some(e) = d.episodes.get(i).filter(|_| d.ep_load == Some(Load::Ready)) else {
                self.log(now, "play: no episode to play yet");
                return;
            };
            let id = key(d.key.service, &e.id);
            if d.ep_focus != i {
                d.ep_focus = i;
                self.log(now, format!("focus page=details episode={i}"));
            }
            id
        } else {
            title.clone()
        };
        self.log(now, format!("play request id={} title={}", id.id, title.id));
        self.play = Some(PlayReq { id, title });
    }

    /// What the progress reports need about `req` (B4-WIRE), from the details page: catalog ids,
    /// and the start position (REQ-BRW-023). Movie: the details bookmark, else the bookmark of
    /// the opened item ("continue watching"). Episode: its own bookmark. Both: from 0 when
    /// watched (`playreport::start_position_s`: credits and runtime, B4-FIX N5).
    /// The reports are Netflix's: `video_id` is the Netflix id of `req.id` (0 for another service).
    pub fn play_title(&self, req: &PlayReq) -> playreport::Title {
        let mut t = playreport::Title { video_id: req.id.netflix_id().unwrap_or_default(), ..Default::default() };
        let Some(d) = self.details.as_ref() else { return t };
        let data = d.data.as_ref();
        t.track_id = data.and_then(|x| x.track_id);
        t.request_id = data.and_then(|x| x.request_id.clone());
        t.start_s = if req.id == req.title {
            d.movie_start_s()
        } else {
            let e = d.episodes.iter().find(|e| key(d.key.service, &e.id) == req.id);
            playreport::start_position_s(e.and_then(|e| e.bookmark_s), e.and_then(|e| e.credits_offset_s), e.and_then(|e| e.runtime_s))
        };
        t
    }

    /// The start of episode `req` played as the next episode (REQ-UX-036): its bookmark when it
    /// is valid, else the seamless start of `seamless` (`(next id, ms)` of the episode before)
    /// when it names `req` and `next` (not a pick in the episode panel), else 0
    /// (`playreport::next_start`).
    pub fn next_start(&self, req: &PlayReq, seamless: Option<(&str, u64)>, next: bool) -> playreport::Start {
        let e = self.details.as_ref().and_then(|d| d.episodes.iter().find(|e| key(d.key.service, &e.id) == req.id));
        let bookmark = e.and_then(|e| e.bookmark_s);
        let watched = playreport::start_position_s(bookmark, e.and_then(|e| e.credits_offset_s), e.and_then(|e| e.runtime_s)) == 0;
        playreport::next_start(bookmark, watched, seamless, &req.id.id, next)
    }

    /// The episodes for the playing screen of `req` (UX-NEXT): the season of the details page
    /// (where `req` was picked), the position of `req` in it, and its credits position. None
    /// for a movie. Only data already on the page (no new request).
    pub fn play_episodes(&self, req: &PlayReq, unattended: u32) -> Option<crate::player_next::Episodes> {
        use crate::player_next::{EpisodeItem, Episodes};
        let d = self.details.as_ref()?;
        if req.id == req.title || d.ep_load != Some(Load::Ready) {
            return None;
        }
        let current = d.episodes.iter().position(|e| key(d.key.service, &e.id) == req.id)?;
        let name = |s: &Season| if s.short_name.is_empty() { format!("第 {} 季", s.number) } else { s.short_name.clone() };
        Some(Episodes {
            season: d.seasons.get(d.season).map(name).unwrap_or_default(),
            list: d.episodes.iter().map(|e| EpisodeItem { number: e.number, title: e.title.clone(), runtime_s: e.runtime_s }).collect(),
            current,
            next_season: d.seasons.get(d.season + 1).map(name),
            credits_s: d.episodes[current].credits_offset_s,
            unattended,
        })
    }

    /// The intro of `req` (UX-SKIP, REQ-UX-030), for the "跳過片頭" button: the movie's
    /// `Details::intro_s`, or the episode's. Only data already on the page (no new request).
    pub fn play_intro(&self, req: &PlayReq) -> Option<(u32, u32)> {
        let d = self.details.as_ref()?;
        if req.id == req.title {
            return d.data.as_ref()?.intro_s;
        }
        d.episodes.iter().find(|e| key(d.key.service, &e.id) == req.id)?.intro_s
    }

    /// The player closed with an episode to play (UX-NEXT): play it like a pick on this page.
    /// The next season: load its episodes first (the request of a season pick), then play its
    /// first episode. `unattended`: the count for that episode (`NextPlay::unattended`).
    pub fn play_next(&mut self, pick: crate::player_next::NextPick, unattended: u32, now: Instant) {
        use crate::player_next::NextPick;
        let Some(d) = self.details.as_ref() else { return };
        match pick {
            NextPick::Episode(i) => {
                self.log(now, format!("play next episode index={i}"));
                self.request_play(Some(i), now);
                if self.play.is_some() {
                    self.play_unattended = unattended;
                }
            }
            NextPick::NextSeason => {
                let s = d.season + 1;
                if s >= d.seasons.len() {
                    return;
                }
                self.log(now, format!("play next season index={s} episode=0 (after its episodes load)"));
                self.play_season_first(s, unattended, now);
            }
        }
    }

    /// Load the episodes of season `s`, then play its first one (`play_first`).
    pub fn play_season_first(&mut self, s: usize, unattended: u32, now: Instant) {
        self.select_season(s, now);
        self.play_first = Some((s, 0, unattended));
    }

    /// The name of the episode `pick` plays, for the transition screen (REQ-UX-035): the
    /// control bar text (title, season and episode, episode name). The next season: its first
    /// episode, without a name (its episodes are not loaded yet).
    pub fn next_label(&self, pick: crate::player_next::NextPick) -> String {
        use crate::player_next::NextPick;
        let Some(d) = self.details.as_ref() else { return String::new() };
        let name = d.data.as_ref().map_or(&d.item.title, |x| &x.title);
        let mut t = ui::BarTitle::movie(name.clone());
        match pick {
            NextPick::Episode(i) => {
                if let Some(e) = d.episodes.get(i) {
                    t.season = Some(e.season);
                    t.episode = Some(e.number);
                    t.episode_title = Some(e.title.clone());
                }
            }
            NextPick::NextSeason => {
                if let Some(s) = d.seasons.get(d.season + 1) {
                    t.season = Some(s.number);
                    t.episode = Some(1);
                }
            }
        }
        t.text()
    }

    /// Control bar text of `req` (REQ-UX-020): the details page's title, and for an episode
    /// its season, number and name from the episode list. Data already loaded only.
    pub fn bar_title(&self, req: &PlayReq) -> ui::BarTitle {
        let Some(d) = self.details.as_ref() else { return ui::BarTitle::default() };
        let name = d.data.as_ref().map_or(&d.item.title, |x| &x.title);
        let mut t = ui::BarTitle::movie(name.clone());
        if req.id != req.title
            && let Some(e) = d.episodes.iter().find(|e| key(d.key.service, &e.id) == req.id)
        {
            t.season = Some(e.season);
            t.episode = Some(e.number);
            t.episode_title = Some(e.title.clone());
        }
        t
    }

    /// Back on the details page after a playback (or a cancelled or failed start): read the
    /// details again (the cache was cleared by `Source::after_play`). Page, season and focus
    /// stay as they were.
    pub fn after_play(&mut self, now: Instant) {
        let Some(d) = self.details.as_mut() else { return };
        let id = d.key.clone();
        d.since = now;
        let line = format!("page=details back from play id={} season={} episode={}", id.id, d.season, d.ep_focus);
        self.log(now, line);
        self.send(Job::Details(id), false);
    }

    pub fn open_details(&mut self, service: ServiceId, t: TitleRef, now: Instant) {
        self.play_first = None;
        self.home.head.play_pending = None;
        self.bump(Slot::Details);
        self.bump(Slot::Episodes);
        let id = key(service, &t.id);
        let show = t.kind == Kind::Show;
        self.details = Some(DetailsState {
            key: id.clone(),
            item: t,
            since: now,
            load: Load::Loading,
            data: None,
            seasons: Vec::new(),
            seasons_load: show.then_some(Load::Loading),
            season: 0,
            episodes: Vec::new(),
            ep_load: None,
            ep_since: now,
            ep_focus: 0,
            ep_top: 0,
            ep_vis: 6,
            pick: None,
            auto_season: true,
            list_focus: false,
        });
        self.stack.push(PageKind::Details);
        self.log(now, format!("page=details open id={} kind={}", id.id, if show { "show" } else { "movie" }));
        self.send(Job::Details(id.clone()), false);
        if show {
            self.send(Job::Seasons(id), false);
        }
    }

    pub fn select_season(&mut self, i: usize, now: Instant) {
        self.play_first = None;
        let Some(d) = self.details.as_mut() else { return };
        let Some(s) = d.seasons.get(i) else { return };
        let (id, number) = (key(d.key.service, &s.id), s.number);
        d.season = i;
        d.episodes.clear();
        d.ep_load = Some(Load::Loading);
        d.ep_since = now;
        d.ep_focus = 0;
        d.ep_top = 0;
        self.log(now, format!("season index={i} number={number}"));
        self.send(Job::Episodes { season: id, from: 0 }, true);
    }

    fn details_move(&mut self, dir: Dir, now: Instant) {
        let Some(d) = self.details.as_mut() else { return };
        match dir {
            Dir::Left | Dir::Right => {
                if d.seasons.len() < 2 {
                    return;
                }
                let i = if dir == Dir::Left { d.season.saturating_sub(1) } else { (d.season + 1).min(d.seasons.len() - 1) };
                if i != d.season {
                    self.select_season(i, now);
                }
            }
            Dir::Up | Dir::Down => {
                if d.episodes.is_empty() {
                    return;
                }
                d.ep_focus = if dir == Dir::Up { d.ep_focus.saturating_sub(1) } else { (d.ep_focus + 1).min(d.episodes.len() - 1) };
                d.show_focus();
                let f = d.ep_focus;
                self.log(now, format!("focus page=details episode={f}"));
            }
        }
    }

    /// Arrow keys on the search page. The results are a grid per group; up and down go on to
    /// the nearest row of the group above or below that has results (same column, or its
    /// last tile). Up from the first row of the first group goes to the text field.
    fn search_move(&mut self, dir: Dir, now: Instant) {
        let s = &mut self.search;
        let cols = s.cols.max(1);
        let lens: Vec<usize> = s.groups.iter().map(|g| g.results.len()).collect();
        let with = |g: &usize| lens[*g] > 0;
        let next = match (s.focus, dir) {
            (None, Dir::Down) => match (0..lens.len()).find(with) {
                Some(g) => Some((g, 0)),
                None => return,
            },
            (None, _) => return,
            (Some((g, i)), Dir::Up) if i >= cols => Some((g, i - cols)),
            (Some((g, i)), Dir::Up) => (0..g).rev().find(with).map(|h| (h, ((lens[h] - 1) / cols * cols + i % cols).min(lens[h] - 1))),
            (Some((g, i)), Dir::Down) if i / cols < lens[g].saturating_sub(1) / cols => Some((g, (i + cols).min(lens[g] - 1))),
            (Some((g, i)), Dir::Down) => Some((g + 1..lens.len()).find(with).map_or((g, i), |h| (h, (i % cols).min(lens[h] - 1)))),
            (Some((g, i)), Dir::Left) => Some((g, if i % cols > 0 { i - 1 } else { i })),
            (Some((g, i)), Dir::Right) => Some((g, if i % cols + 1 < cols && i + 1 < lens[g] { i + 1 } else { i })),
        };
        s.focus = next;
        match next {
            Some((g, i)) => {
                let all = search_all(s);
                if let Some(li) = all.iter().position(|l| *l == SLine::Row(g, i / cols))
                    && li < s.top
                {
                    // Show the group title with its first row.
                    s.top = if li > 0 && all[li - 1] == SLine::Title(g) { li - 1 } else { li };
                }
                let line = format!("focus page=search service={} row={} col={}", s.groups[g].service.name(), i / cols, i % cols);
                self.log(now, line);
            }
            None => {
                s.top = 0;
                self.log(now, "focus page=search field");
            }
        }
    }

    pub fn open_search(&mut self, now: Instant) {
        // Another page: the 瀏覽 menu of the top bar closes (review F2 of #271).
        self.menu_close("page", now);
        if self.page() == PageKind::Search {
            return;
        }
        self.bump_search();
        self.search = SearchState::new();
        self.stack.push(PageKind::Search);
        self.log(now, "page=search open");
    }

    /// Text field changed.
    pub fn search_edit(&mut self, text: String, now: Instant) {
        // Typing closes the 瀏覽 menu (review F3 of #271): the next Enter is the search's.
        if text != self.search.text {
            self.menu_close("text", now);
        }
        self.search.text = text;
        self.search.last_edit = Some(now);
    }

    /// Esc or the back button.
    pub fn back(&mut self, now: Instant) {
        if self.stack.len() < 2 {
            return;
        }
        let left = self.stack.pop().unwrap_or(PageKind::Home);
        match left {
            PageKind::Details => {
                self.bump(Slot::Details);
                self.bump(Slot::Episodes);
                self.details = None;
                self.play_when_ready = None;
            }
            PageKind::Search => {
                self.bump_search();
                self.search = SearchState::new();
            }
            PageKind::Home => {}
        }
        let page = self.page();
        let top = if page == PageKind::Home { format!(" top={}", self.home.top) } else { String::new() };
        self.log(now, format!("page={} back{top}", page.name()));
        if page == PageKind::Home {
            self.log_focus(now);
        }
    }

    /// Enter retries (instead of opening a title): the page has a failed part and nothing to open.
    pub fn failed(&self) -> bool {
        match self.page() {
            // A failed section with no other rows to open: Enter retries.
            PageKind::Home => self.home.rows.is_empty() && self.any_failed(),
            PageKind::Details => self.any_failed(),
            // A failed group and no result to open.
            PageKind::Search => self.any_failed() && self.search.groups.iter().all(|g| g.results.is_empty()),
        }
    }

    /// The page has a failed part that `retry` sends again (the `F5` key, review N2, REQ-UX-050):
    /// a home section, a part of the details page, or a search group.
    pub fn any_failed(&self) -> bool {
        match self.page() {
            PageKind::Home => self.home.sections.iter().any(|s| matches!(s.load, Load::Failed(_))),
            PageKind::Details => self.details.as_ref().is_some_and(|d| {
                matches!(d.load, Load::Failed(_)) || matches!(d.seasons_load, Some(Load::Failed(_))) || matches!(d.ep_load, Some(Load::Failed(_)))
            }),
            PageKind::Search => self.search.groups.iter().any(|g| matches!(g.load, Load::Failed(_))),
        }
    }

    /// The retry button (or Enter on an error page): send the failed requests again.
    pub fn retry(&mut self, via: &str, now: Instant) {
        let page = self.page();
        self.log(now, format!("retry page={} via={via}", page.name()));
        match page {
            PageKind::Home => {
                let mut failed = Vec::new();
                for s in self.home.sections.iter_mut().filter(|s| matches!(s.load, Load::Failed(_))) {
                    s.load = Load::Loading;
                    s.since = now;
                    failed.push(s.service);
                }
                for s in failed {
                    match self.nav.tab {
                        None => self.send(Job::Home(s), true),
                        Some(kind) => self.send(Job::Page { service: s, kind }, false),
                    }
                }
            }
            PageKind::Details => {
                let Some(d) = self.details.as_mut() else { return };
                let id = d.key.clone();
                let mut jobs = Vec::new();
                if matches!(d.load, Load::Failed(_)) {
                    d.load = Load::Loading;
                    d.since = now;
                    jobs.push(Job::Details(id.clone()));
                }
                if matches!(d.seasons_load, Some(Load::Failed(_))) {
                    d.seasons_load = Some(Load::Loading);
                    jobs.push(Job::Seasons(id));
                }
                let ep = matches!(d.ep_load, Some(Load::Failed(_))).then_some(d.season);
                for j in jobs {
                    self.send(j, false);
                }
                if let Some(i) = ep {
                    self.select_season(i, now);
                }
            }
            PageKind::Search => {
                // Only the failed groups; the others keep their results.
                let Some(term) = self.search.sent.clone() else { return };
                let mut failed = Vec::new();
                for g in self.search.groups.iter_mut().filter(|g| matches!(g.load, Load::Failed(_))) {
                    g.load = Load::Loading;
                    g.since = now;
                    failed.push(g.service);
                }
                for service in failed {
                    self.log(now, format!("search send term_len={} service={}", term.chars().count(), service.name()));
                    self.send(Job::Search { service, term: term.clone() }, true);
                }
            }
        }
    }

    /// Search `term` in every service at once (REQ-MSV-010): one job per service, each on its
    /// own lane, each shown when it comes back.
    fn send_search(&mut self, term: String, now: Instant) {
        let services = self.services();
        self.search.sent = Some(term.clone());
        self.search.focus = None;
        self.search.top = 0;
        self.search.groups = services.iter().map(|&service| SearchGroup { service, load: Load::Loading, results: Vec::new(), since: now }).collect();
        // Length only: the term itself may be personal data.
        let names: Vec<&str> = services.iter().map(|s| s.name()).collect();
        self.log(now, format!("search send term_len={} services={}", term.chars().count(), names.join(",")));
        for service in services {
            self.send(Job::Search { service, term: term.clone() }, true);
        }
    }

    /// Timers: the search debounce. Returns the time until the next timer, if any.
    pub fn tick(&mut self, now: Instant) -> Option<Duration> {
        if self.page() != PageKind::Search {
            return None;
        }
        let at = self.search.last_edit?;
        let due = at + DEBOUNCE;
        if now < due {
            return Some(due - now);
        }
        self.search.last_edit = None;
        let term = self.search.text.trim().to_string();
        if term.is_empty() {
            self.bump_search();
            self.search.sent = None;
            self.search.groups.clear();
            self.search.focus = None;
            self.search.top = 0;
        } else if self.search.sent.as_deref() != Some(term.as_str()) {
            self.send_search(term, now);
        }
        None
    }
}

// ---------------------------------------------------------------------------------------------
// Page parts shared with `browse_details`

pub(crate) fn status(ui: &egui::Ui, area: Rect, msg: &str) {
    ui.painter().text(area.center(), Align2::CENTER_CENTER, msg, FontId::proportional(FONT_STATUS), DIM);
}

/// Message and retry button. Returns true when the button was clicked.
pub(crate) fn error_box(ui: &mut egui::Ui, area: Rect, msg: &str) -> bool {
    let p = ui.painter();
    let g = p.layout(format!("載入失敗：{msg}"), FontId::proportional(FONT_ERROR), Color32::WHITE, area.width() * 0.7);
    let top = area.center().y - g.size().y - 12.0;
    p.galley(Pos2::new(area.center().x - g.size().x / 2.0, top), g, Color32::WHITE);
    let b = Rect::from_center_size(Pos2::new(area.center().x, area.center().y + 30.0), RETRY_BUTTON);
    ui.put(b, egui::Button::new(egui::RichText::new("重試（F5）").size(FONT_RETRY_BUTTON))).clicked()
}

// ---------------------------------------------------------------------------------------------
// Home layout (M1; no egui: unit tested)

/// One line of the home page, top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// The title of section `i` (`HomeState::sections`).
    Title(usize),
    /// Section `i` has no rows: loading, failed or empty.
    Status(usize),
    /// Row `i` of `HomeState::rows`.
    Row(usize),
}

impl Line {
    /// The height of the line; a row is `row_h` high (`HomeState::row_h`).
    fn height(self, row_h: f32) -> f32 {
        match self {
            Line::Title(_) => SECTION_H,
            Line::Status(_) => SECTION_BOX_H,
            Line::Row(_) => row_h,
        }
    }
}

/// Every line of the home page with its top in page points (0 is the page top). The
/// billboard (UX-HOME) is above the first line. A section title shows above the first row of
/// its section; a section without rows has a status line.
pub fn home_layout(m: &Model) -> Vec<(Line, f32)> {
    let h = &m.home;
    let mut y = PAGE_PAD + if h.head.shown().is_some() { home::BILLBOARD_H } else { 0.0 };
    let mut all = Vec::new();
    for (si, sec) in h.sections.iter().enumerate() {
        let range = m.rows_of(sec.service);
        let mut lines = vec![Line::Title(si)];
        if range.is_empty() {
            lines.push(Line::Status(si));
        }
        lines.extend(range.map(Line::Row));
        for l in lines {
            all.push((l, y));
            y += l.height(h.row_h);
        }
    }
    all
}

/// Top of row `ri` in page points.
fn row_y(m: &Model, ri: usize) -> Option<f32> {
    home_layout(m).into_iter().find(|&(l, _)| l == Line::Row(ri)).map(|(_, y)| y)
}

/// The lines of the home page at least partly in view (`HomeState::scroll`, `view_h`), each
/// with its top on screen, where the page top at scroll 0 is `y0`.
pub fn home_lines(m: &Model, y0: f32) -> Vec<(Line, f32)> {
    home_lines_at(m, y0, m.home.scroll)
}

/// `home_lines` with the page scrolled to `s` points (the animated position, UX-SMOOTH-SCROLL).
pub fn home_lines_at(m: &Model, y0: f32, s: f32) -> Vec<(Line, f32)> {
    let (v, h) = (m.home.view_h, m.home.row_h);
    home_layout(m).into_iter().filter(|&(l, y)| y + l.height(h) > s && y < s + v).map(|(l, y)| (l, y0 + y - s)).collect()
}

/// One line of the search results (M2), top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SLine {
    /// The title of group `g` (the plain service name, like a home section).
    Title(usize),
    /// Group `g` has no results: searching, failed or none found.
    Status(usize),
    /// Tile row `r` of group `g`.
    Row(usize, usize),
}

impl SLine {
    fn height(self) -> f32 {
        match self {
            SLine::Title(_) => SECTION_H,
            SLine::Status(_) => SEARCH_STATUS_H,
            SLine::Row(..) => SEARCH_ROW_H,
        }
    }
}

/// Every line of the search results.
fn search_all(s: &SearchState) -> Vec<SLine> {
    let cols = s.cols.max(1);
    let mut all = Vec::new();
    for (g, grp) in s.groups.iter().enumerate() {
        all.push(SLine::Title(g));
        if grp.results.is_empty() {
            all.push(SLine::Status(g));
        }
        all.extend((0..grp.results.len().div_ceil(cols)).map(|r| SLine::Row(g, r)));
    }
    all
}

/// The lines of the search results from the first visible one (`SearchState::top`) down, each
/// with its top `y`; the first starts at `y0`.
pub fn search_lines(s: &SearchState, y0: f32) -> Vec<(SLine, f32)> {
    let all = search_all(s);
    let mut y = y0;
    all.into_iter()
        .skip(s.top)
        .map(|l| {
            let at = y;
            y += l.height();
            (l, at)
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Playback start (B3-PLAY; no egui: unit tested)

/// What to play: the engine source, the playback screen settings, and where the progress
/// reports go (B4-WIRE).
pub struct Opened {
    pub source: nfsource::Source,
    pub cfg: ui::Config,
    pub link: playreport::Link,
}

/// Opens a title of its service for playback (`netflix::open_title`, `disney_play::open`, or the
/// test content with `--fake`).
/// Runs on a worker thread. The error text is the message for the user (the opener logs the detail).
pub type Opener = Arc<dyn Fn(&TitleKey) -> Result<Opened> + Send + Sync>;

/// Result of a playback start. `Err`: the message for the user.
pub type StartResult<T> = std::result::Result<T, String>;

struct StartSlot<T> {
    cancelled: bool,
    result: Option<StartResult<T>>,
}

/// A playback start on a worker thread that can be cancelled at any time.
/// - Not cancelled: the result goes to `poll`.
/// - `cancel` returns a result that has already arrived (the caller finishes its engine). A
///   result that arrives after `cancel` goes to `orphan` on the worker thread (it finishes the
///   engine there). So every started engine is finished exactly once.
pub struct Starter<T: Send + 'static> {
    slot: Arc<Mutex<StartSlot<T>>>,
    /// Set by `cancel`; the work checks it between its steps.
    flag: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub req: PlayReq,
    pub since: Instant,
}

impl<T: Send + 'static> Starter<T> {
    pub fn spawn(
        req: PlayReq,
        now: Instant,
        work: impl FnOnce(&AtomicBool) -> StartResult<T> + Send + 'static,
        orphan: impl FnOnce(T) + Send + 'static,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> StartResult<Starter<T>> {
        let slot = Arc::new(Mutex::new(StartSlot { cancelled: false, result: None }));
        let flag = Arc::new(AtomicBool::new(false));
        let (s, f) = (slot.clone(), flag.clone());
        let thread = std::thread::Builder::new()
            .name("play-start".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&f))).unwrap_or_else(|_| Err("播放準備異常結束，請重新播放。".into()));
                let mut g = s.lock().unwrap_or_else(|e| e.into_inner());
                if g.cancelled {
                    drop(g);
                    if let Ok(t) = r {
                        orphan(t);
                    }
                } else {
                    g.result = Some(r);
                    drop(g);
                }
                // Also after a cancel: a start waiting for this thread to end goes on (review N3).
                wake();
            })
            .map_err(|e| format!("無法開始播放（{e}）。"))?;
        Ok(Starter { slot, flag, thread: Some(thread), req, since: now })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, StartSlot<T>> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The result, once it has arrived.
    pub fn poll(&mut self) -> Option<StartResult<T>> {
        self.lock().result.take()
    }

    /// Cancel the start. Returns a result that had already arrived, and the worker thread
    /// (it may still run the start, then `orphan`).
    pub fn cancel(mut self) -> (Option<T>, Option<JoinHandle<()>>) {
        self.flag.store(true, Ordering::SeqCst);
        let t = {
            let mut g = self.lock();
            g.cancelled = true;
            g.result.take().and_then(|r| r.ok())
        };
        (t, self.thread.take())
    }
}

impl<T: Send + 'static> Drop for Starter<T> {
    /// Dropped without `cancel` (the result was taken, or the app ends): a later result
    /// still goes to `orphan`.
    fn drop(&mut self) {
        self.flag.store(true, Ordering::SeqCst);
        self.lock().cancelled = true;
    }
}

/// A started engine and what the playback screen needs.
pub struct Started {
    engine: Engine,
    view: engine::View,
    cfg: ui::Config,
    /// Finished with the engine (`finish_engine`), on every path.
    report: PlayReport,
    /// The license of this engine, for the `play end` line.
    license: LicenseLog,
    /// Language codes of the engine's audio tracks, in its order (`Player::carry`).
    audio_langs: Vec<String>,
    /// The choice carried from the episode before (REQ-PLAY-063), for `Player::carry_tracks`.
    tracks: Option<crate::player_next::NextTracks>,
    /// The intro of the title (UX-SKIP), for `Player::set_intro`.
    intro: Option<(u32, u32)>,
}

/// Log line with the browse time base, printed at once (worker threads).
fn log_at(t0: Instant, msg: impl AsRef<str>) {
    eprintln!("[browse] t={:.3} {}", t0.elapsed().as_secs_f64(), msg.as_ref());
}

/// The work of a playback start: open the title, then start the engine (its CDM thread asks
/// for the license). Stops between the steps when cancelled.
/// Then seeks to the start position (REQ-BRW-023). A new `PlayReport` for each start (no
/// state of an earlier playback); finished here when no engine starts.
/// `episodes`: `ui::Config::episodes` of the playing screen (UX-NEXT).
/// `carry`: the next episode of a show starts with the choice of the episode before
/// (REQ-PLAY-063, `carry_audio`). `intro`: `Started::intro` (UX-SKIP).
#[allow(clippy::too_many_arguments)]
fn start_work(
    opener: Opener,
    key: TitleKey,
    title: playreport::Title,
    bar: ui::BarTitle,
    episodes: Option<crate::player_next::Episodes>,
    carry: Option<crate::player_next::Carry>,
    intro: Option<(u32, u32)>,
    t0: Instant,
) -> impl FnOnce(&AtomicBool) -> StartResult<Started> + Send + 'static {
    move |cancelled| {
        let id = &key.id;
        let start_s = title.start_s;
        let mut opened = opener(&key).map_err(|e| e.to_string())?;
        opened.cfg.bar_title = bar;
        opened.cfg.episodes = episodes;
        let report = PlayReport::new(opened.link, title);
        if cancelled.load(Ordering::SeqCst) {
            report.end();
            return Err("cancelled".into());
        }
        let no_audio = crate::userenv::flag(crate::userenv::NO_AUDIO);
        let license = LicenseLog::default();
        let mut content = opened.source;
        content.license = license.track(content.license, t0, id);
        let tracks = carry.map(|c| carry_audio(&mut content.audio, c));
        let audio_langs = content.audio.iter().map(|a| a.lang.clone()).collect();
        let opts = engine::Options { limit_secs: f64::INFINITY, no_audio, inject_decode_err: Vec::new(), content };
        let (engine, mut view) = Engine::start(opts).map_err(|e| {
            report.end();
            log_at(t0, format!("play engine start failed id={id} ({})", crate::seek_index::redact_queries(&format!("{e:#}"))));
            "無法開始下載影片。請檢查網路後重新播放。".to_string()
        })?;
        if start_s > 0 {
            view.seek(f64::from(start_s));
            log_at(t0, format!("play start position id={id} start_s={start_s} (bookmark)"));
        }
        // The actual start: the engine clamps the seek to the movie (review N6).
        report.clamp_start(view.duration());
        Ok(Started { engine, view, cfg: opened.cfg, report, license, audio_langs, tracks, intro })
    }
}

/// The audio track of the carried choice (`player_next::pick_audio`) goes first in `audio`: the
/// engine starts with `audio[0]`, the default track of the source (both services). The other
/// tracks keep their order. Every track counts as regular (`Player::carry`).
fn carry_audio(audio: &mut Vec<nfsource::AudioSource>, c: crate::player_next::Carry) -> crate::player_next::NextTracks {
    use crate::player_next::{pick_audio, AudioKind, AudioPick, NextTracks};
    let tracks: Vec<AudioPick> = audio.iter().map(|a| AudioPick { lang: a.lang.clone(), kind: AudioKind::Regular }).collect();
    let (i, audio_match) = pick_audio(c.audio.as_ref(), &tracks, 0);
    if i < audio.len() {
        let a = audio.remove(i);
        audio.insert(0, a);
    }
    NextTracks { audio: audio.first().map_or_else(|| "-".into(), |a| a.lang.clone()), audio_match, subs: c.subs }
}

/// The error of a play request on a service that is not in `Services`.
fn no_service_msg(req: &PlayReq) -> String {
    format!("no player for service {}", req.id.service.name())
}

/// The work of a retry after E123 (G7-RETRY): finish the engine of the failed attempt first
/// (`finish`: its threads are joined, a held license is released once), then run `start`. So
/// the old and the new engine (and their CDMs) never exist at the same time
/// (DEF-CDM-EARLY-DESTROY). The old engine is finished also when the retry was cancelled
/// before the work ran; then nothing new starts.
pub fn retry_work<E: Send + 'static, T>(
    old: E,
    finish: impl FnOnce(E) + Send + 'static,
    start: impl FnOnce(&AtomicBool) -> StartResult<T> + Send + 'static,
) -> impl FnOnce(&AtomicBool) -> StartResult<T> + Send + 'static {
    move |cancelled| {
        finish(old);
        if cancelled.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        start(cancelled)
    }
}

/// A start has finished (review F1): set the stopper first, then check for Ctrl-C. A Ctrl-C
/// whose handler ran before the stopper was set saw none to stop; this check sees it. One that
/// runs after `set_stopper` stops the engine through the stopper. Returns true when the
/// playback screen may open; false: finish the engine and end as after Ctrl-C.
pub(crate) fn open_after_start(set_stopper: impl FnOnce(), interrupted: impl FnOnce() -> bool) -> bool {
    set_stopper();
    !interrupted()
}

/// Stop the engine: joins its threads; the CDM thread releases the license first.
/// The progress reports are ended first (B4-WIRE): `engage` + `stop` are queued, not waited for
/// (TD-NF-FINISH-WAIT). `events::wait_sent` waits for them (at most `events::FINISH_WAIT`, 3 s)
/// after the playback screen has closed: before the next start (`omniplay browse` wraps the
/// opener) and before the program ends.
/// `play end` gives both times: `report_ms` (`PlayReport::end`), `release_ms` (`Engine::finish`),
/// and what happened to the license (`LicenseEnd`, DEF-RELEASE-LOG).
fn finish_engine(engine: Engine, events: &PlayReport, license: &LicenseLog, t0: Instant, id: &str, via: &str) {
    let t = Instant::now();
    events.end();
    let report_ms = t.elapsed().as_millis();
    let t = Instant::now();
    let report = engine.finish();
    let release_ms = t.elapsed().as_millis();
    print!("{report}");
    if let Some(e) = &report.error {
        log_at(t0, format!("play stopped on an error id={id}: {e}"));
    }
    // Read after `Engine::finish`: the CDM thread has ended, the state is final.
    log_at(t0, play_end_line(id, via, license.end(), report_ms, release_ms));
}

/// What the window does after the player closed and its engine was finished (`end_play`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AfterClose {
    /// Back to the page before the play (the details page), or the next episode.
    Back,
    /// The program ends already (window closed, Ctrl-C).
    Ends,
    /// `Q` on the post-play screen (`ui::QUIT`): end the program now.
    Quit,
}

fn after_close(via: &str) -> AfterClose {
    match via {
        "exit" | "Ctrl-C" => AfterClose::Ends,
        v if v == ui::QUIT => AfterClose::Quit,
        _ => AfterClose::Back,
    }
}

/// The `play end` line (without the time stamp).
fn play_end_line(id: &str, via: &str, end: LicenseEnd, report_ms: u128, release_ms: u128) -> String {
    format!("play end id={id} via={via} {} report_ms={report_ms} release_ms={release_ms}", end.text())
}

/// The license of one engine, as its `LicenseProvider` saw it (`track`).
#[derive(Clone, Default)]
struct LicenseLog(Arc<AtomicU8>);

const LICENSE_NONE: u8 = 0;
const LICENSE_GOT: u8 = 1;
const LICENSE_RELEASED: u8 = 2;
const LICENSE_RELEASE_FAILED: u8 = 3;

/// End of the license of one engine, in the `play end` line. Only `Released` writes
/// `license released`: `tools/nflease.py` and qa read that text as "the license is released".
#[derive(Clone, Copy, Debug, PartialEq)]
enum LicenseEnd {
    /// The license was installed and released (or it had no release link).
    Released,
    /// No license: the start was cancelled before the request, or the request failed (E123).
    NoLicense,
    /// The license was installed, but the release request failed, or `release` did not run
    /// (the CDM thread ended abnormally).
    ReleaseFailed,
}

impl LicenseEnd {
    fn text(self) -> &'static str {
        match self {
            LicenseEnd::Released => "license released",
            LicenseEnd::NoLicense => "no license",
            LicenseEnd::ReleaseFailed => "license release failed",
        }
    }
}

impl LicenseLog {
    /// Wrap the engine's license provider: it records its calls here.
    /// `t0`, `id`: the time base and the title of the `license request` line.
    fn track(&self, inner: Box<dyn nfsource::LicenseProvider>, t0: Instant, id: &str) -> Box<dyn nfsource::LicenseProvider> {
        Box::new(TrackedLicense { inner, log: self.clone(), t0, id: id.to_string() })
    }

    fn end(&self) -> LicenseEnd {
        match self.0.load(Ordering::SeqCst) {
            LICENSE_NONE => LicenseEnd::NoLicense,
            LICENSE_RELEASED => LicenseEnd::Released,
            _ => LicenseEnd::ReleaseFailed,
        }
    }
}

/// A `LicenseProvider` that records into a `LicenseLog`: `license` returned `Ok`, and the
/// result of `release`.
struct TrackedLicense {
    inner: Box<dyn nfsource::LicenseProvider>,
    log: LicenseLog,
    t0: Instant,
    id: String,
}

impl nfsource::LicenseProvider for TrackedLicense {
    fn license(&mut self, c: &mut crate::cdm::Cdm, pssh: &[u8]) -> Result<()> {
        // UX-NEXT: shows that the license of the previous episode was released before this request.
        log_at(self.t0, format!("license request id={}", self.id));
        self.inner.license(c, pssh)?;
        self.log.0.store(LICENSE_GOT, Ordering::SeqCst);
        Ok(())
    }

    fn release(&mut self) -> bool {
        let ok = self.inner.release();
        self.log.0.store(if ok { LICENSE_RELEASED } else { LICENSE_RELEASE_FAILED }, Ordering::SeqCst);
        ok
    }
}

/// Ctrl-C and SIGTERM in the browse window.
/// - First press on a browse page: the window closes, the program exits with 130.
/// - First press while a title plays: the engine stops and is finished (the license is
///   released), then the window closes and the program exits with 130.
/// - First press while a title starts ("準備播放…", also while a cancelled start has not ended):
///   the start is cancelled and its thread joined (a started engine is finished, its license
///   released), then as above (DEF-BROWSE-CTRLC).
/// - Second press: during that release only a message (the release goes on); otherwise exit
///   at once. Third press: exit at once (`crate::interrupt::on_press`).
pub mod interrupt {
    use super::*;
    use crate::interrupt::{Action, Presses};

    /// Exit code after Ctrl-C / SIGTERM (128 + SIGINT).
    pub const EXIT: i32 = 130;
    static PRESSES: Presses = Presses::new();
    /// A playback start runs, or a cancelled one has not been joined (it may hold a license).
    /// Set by the window (`App::sync_starting`); the handler reads it (DEF-BROWSE-CTRLC).
    pub(super) static STARTING: AtomicBool = AtomicBool::new(false);
    /// The running engine's stopper, and the window to wake.
    static HOOK: Mutex<(Option<engine::Stopper>, Option<egui::Context>)> = Mutex::new((None, None));

    fn hook() -> std::sync::MutexGuard<'static, (Option<engine::Stopper>, Option<egui::Context>)> {
        HOOK.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn install() {
        let r = ctrlc::set_handler(|| {
            let h = hook();
            let starting = STARTING.load(Ordering::SeqCst);
            match PRESSES.press(h.0.is_some() || starting) {
                // _exit skips static destructors, which would crash a CDM still in use (DEF-EXIT-SEGV).
                Action::Exit => unsafe { libc::_exit(EXIT) },
                Action::Notify => eprintln!("[browse] finishing license release; press Ctrl-C again to quit now"),
                Action::Stop => match &h.0 {
                    Some(s) => {
                        eprintln!("[browse] stopping: the license is released first; press Ctrl-C twice more to quit now");
                        s.stop();
                    }
                    None if starting => {
                        eprintln!("[browse] stopping: the playback start is cancelled, its license is released first; press Ctrl-C twice more to quit now")
                    }
                    None => eprintln!("[browse] stopping"),
                },
            }
            if let Some(c) = &h.1 {
                c.request_repaint();
            }
        });
        if let Err(e) = r {
            eprintln!("[browse] Ctrl-C handler not installed: {e}");
        }
    }

    pub fn interrupted() -> bool {
        PRESSES.interrupted()
    }

    pub(super) fn set_stopper(s: Option<engine::Stopper>) {
        hook().0 = s;
    }

    pub(super) fn set_ctx(c: egui::Context) {
        hook().1 = Some(c);
    }
}

// ---------------------------------------------------------------------------------------------
// Window

/// Poster textures: uploads decoded posters once and keeps the recently drawn ones.
struct Art {
    /// None while a title plays (REQ-BRW-062: the decoded posters are freed).
    posters: Option<Posters>,
    /// Settings to make `posters` again.
    poster_cfg: poster::Config,
    tex: HashMap<poster::Key, (TextureHandle, u64)>,
    frame: u64,
    /// Visible posters still loading in this frame, and in the last frame.
    loading: usize,
    shown: usize,
    was_loading: usize,
}

/// Top bit of a poster cache id that is not a Netflix id.
const POSTER_OTHER: u64 = 1 << 63;

/// Poster cache id of a title, with its service (TD-MULTISRC review note N1, M1). A Netflix
/// title: its Netflix id (the cache file names stay as before). Any other title (another
/// service, or a Netflix id that is not a number): an FNV-1a hash of `<service>:<id>` with the
/// top bit set, so it never equals a Netflix id below 2^63, and the same id in two services
/// gives two keys.
fn poster_id(key: &TitleKey) -> u64 {
    if let Some(n) = key.netflix_id().filter(|n| n & POSTER_OTHER == 0) {
        return n;
    }
    let text = format!("{}:{}", key.service.name(), key.id);
    POSTER_OTHER | text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

impl Art {
    /// The texture for `img` of title `id`, if it is ready; queues the download otherwise.
    fn texture(&mut self, ctx: &egui::Context, id: &TitleKey, img: &Image) -> Option<egui::TextureId> {
        let key = poster::Key { video_id: poster_id(id), width: img.width, height: img.height };
        self.shown += 1;
        if let Some((t, used)) = self.tex.get_mut(&key) {
            *used = self.frame;
            return Some(t.id());
        }
        let posters = self.posters.get_or_insert_with(|| Posters::new(copy_cfg(&self.poster_cfg)));
        match posters.get(key, &img.url) {
            poster::State::Ready(d) => {
                let ci = egui::ColorImage::from_rgba_unmultiplied([d.width as usize, d.height as usize], &d.rgba);
                let t = ctx.load_texture(format!("poster-{key}"), ci, egui::TextureOptions::LINEAR);
                let id = t.id();
                self.tex.insert(key, (t, self.frame));
                Some(id)
            }
            poster::State::Loading => {
                self.loading += 1;
                None
            }
            poster::State::Failed => None,
        }
    }

    /// A title plays: free the textures and the decoded posters (their files stay in the disk
    /// cache; the next `texture` call makes the cache again and reads them from there).
    fn free(&mut self) {
        self.tex.clear();
        self.posters = None;
    }

    fn end_frame(&mut self) {
        if self.tex.len() > TEX_KEEP {
            let mut old: Vec<(poster::Key, u64)> = self.tex.iter().filter(|(_, (_, u))| *u != self.frame).map(|(k, (_, u))| (*k, *u)).collect();
            old.sort_by_key(|(_, u)| *u);
            let drop = self.tex.len() - TEX_KEEP;
            for (k, _) in old.into_iter().take(drop) {
                self.tex.remove(&k);
            }
        }
    }
}

/// The playback screen in this window.
struct Playing {
    player: ui::Player,
    engine: Engine,
    req: PlayReq,
    report: PlayReport,
    license: LicenseLog,
    /// `Started::audio_langs`.
    audio_langs: Vec<String>,
}

enum Mode {
    Browse,
    /// "準備播放…": a cancelled start has not ended yet; this one starts after it (one license
    /// at a time), without blocking the UI (review N3).
    Waiting(PlayReq),
    /// "準備播放…" on the details page.
    Starting(Starter<Started>),
    Playing(Box<Playing>),
}

/// The transition to the next episode (REQ-UX-035, lead decision 88): from the close of the
/// player (countdown end, "下一集", `N`, panel pick, natural end, "繼續播放") to the next
/// player. The window keeps its fullscreen state and shows only an opaque screen with the name
/// of the next episode: no details page, no episode list, no page input (`Esc` cancels). A
/// failed start or season load shows the error with "重試" and "返回".
struct Transit {
    since: Instant,
    label: String,
    pick: crate::player_next::NextPick,
    unattended: u32,
    /// A pick in the episode panel (`NextPlay::picked`): no seamless start (REQ-UX-036).
    picked: bool,
    /// The audio and subtitle choice of the episode before (REQ-PLAY-063).
    carry: Option<crate::player_next::Carry>,
    /// The play request of the next episode, once made (a retry starts it again).
    req: Option<PlayReq>,
    /// The start failed: the message (retry and back shown).
    failed: Option<String>,
    /// Highlighted button of the failure screen: 0 retry, 1 back.
    hi: usize,
    /// Frames drawn in the transition, and the page draws (`Flow::draws`) at its start.
    frames: u64,
    draws: (u64, u64),
}

/// Next-episode transition state of the window.
#[derive(Default)]
struct Flow {
    transit: Option<Transit>,
    /// Draws of the details page and of its episode list since the window opened (the
    /// transition logs how many happened during it: REQ-UX-035 wants 0).
    draws: (u64, u64),
    /// `NFVIEW_UI_SCRIPT` test actions: the next starts fail (`start-fail`), or the next start
    /// waits this long first (`start-delay=<secs>`).
    fail_starts: u32,
    delay_start: Option<Duration>,
    /// The postplay data of the episode that plays (REQ-UX-036), read on a worker thread after
    /// its player opened (`App::prefetch_postplay`).
    postplay: Arc<Mutex<PostplaySlot>>,
    /// The start of the last next-episode request (`App::next_start`): a retry after E123
    /// starts the same episode at the same position.
    next_start: Option<(TitleKey, u32)>,
    /// The choice carried to the last next-episode request (`App::next_start`, REQ-PLAY-063):
    /// a retry after E123 starts with it again.
    carry: Option<(TitleKey, crate::player_next::Carry)>,
}

/// The postplay read of one play: `play` names the play (a newer play drops an older answer),
/// `value` is None while the request runs.
#[derive(Default)]
struct PostplaySlot {
    play: u64,
    value: Option<Option<crate::catalog::PostPlay>>,
}

/// Text of the window focus for the logs (`None`: the window system did not say).
fn focus_text(f: Option<bool>) -> &'static str {
    match f {
        Some(true) => "true",
        Some(false) => "false",
        None => "unknown",
    }
}

/// A start with the test actions of `Flow`: wait `delay` first (cancel checked every 50 ms),
/// then fail when `fail`, else run `work`.
fn injected<T>(fail: bool, delay: Option<Duration>, work: impl FnOnce(&AtomicBool) -> StartResult<T> + Send + 'static) -> impl FnOnce(&AtomicBool) -> StartResult<T> + Send + 'static {
    move |cancelled| {
        if let Some(d) = delay {
            let end = Instant::now() + d;
            while Instant::now() < end && !cancelled.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(50).min(end.saturating_duration_since(Instant::now())));
            }
        }
        if cancelled.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        if fail {
            return Err("測試注入的啟動失敗。".into());
        }
        work(cancelled)
    }
}

struct App {
    model: Model,
    loader: Loader,
    /// Catalog and opener of each service: a title plays with those of its service.
    services: Services,
    mode: Mode,
    /// Worker threads of cancelled starts that may still finish an engine. Joined before the
    /// next start (one license at a time) and at the end.
    pending: Vec<JoinHandle<()>>,
    /// True while a start runs or `pending` is not empty: Ctrl-C then waits for the license
    /// release (`interrupt::STARTING`; a flag of its own in tests).
    starting: &'static AtomicBool,
    /// Attempt number of the current play request (1, then +1 per retry after E123).
    attempt: u32,
    /// `Episodes::unattended` of the current play request (REQ-UX-033): `Model::play_unattended`,
    /// taken with the request. 0 after a cancelled or failed start.
    unattended: u32,
    x11: bool,
    /// The window close was asked for after Ctrl-C.
    closing: bool,
    /// X11: the window left fullscreen when the player closed; put it back (review N1).
    restore: Option<ui::FsRestore>,
    art: Art,
    ctx: egui::Context,
    t0: Instant,
    script: VecDeque<(Duration, String)>,
    /// Pointer events of `tap=` actions, one group per frame (`raw_input_hook`).
    inject: VecDeque<Vec<Event>>,
    wheel: f32,
    /// Horizontal wheel lines not yet used (smooth scrolling, DEF-BRW-HWHEEL).
    hwheel: f32,
    /// Page and home row of `hwheel`.
    hwheel_at: (PageKind, usize),
    /// Login hooks of the services (M5): the login data file of the re-login screen.
    auth: Auths,
    /// The login data file check while the re-login screen is open (REQ-MSV-042).
    watch: Option<Watch>,
    /// Profile menus (P2, `browse_profile`).
    profiles: Profiles,
    profile_worker: profile::Worker,
    /// Removed services and the remove and add screens (M6, `browse_services`).
    set: ServiceSet,
    /// The transition to the next episode (REQ-UX-035).
    flow: Flow,
    /// The home tile under the mouse and its card (UX-CARD, `hover_card`).
    hover: Option<home::Hover>,
    /// The card's rectangle in the last frame.
    card_rect: Option<Rect>,
    /// `hover_card` ran in this frame (else the card closes).
    card_frame: bool,
    /// The button of the open card with the keyboard focus (`Tab`, UX-MYLIST, REQ-UX-051).
    card_focus: Option<home::CardHit>,
    /// `Tab` presses taken from the raw input (`raw_input_hook`), `true` with Shift: on the
    /// details page and an open card the app moves the focus, not egui.
    tabs: Vec<bool>,
    /// The hand pointer is shown (REQ-UX-065, `cursor`).
    hand: bool,
    /// `NFVIEW_UI_LAYOUT=1`: layout and pointer lines for tests (REQ-UX-063, 065, 066).
    layout_log: bool,
    last_layout: HashMap<&'static str, String>,
    /// Smooth scrolling of the page, the home rows and the episode list (UX-SMOOTH-SCROLL).
    scroll: crate::browse_scroll::Scrolls,
    /// Drag and fling (UX-FLICK-SCROLL).
    flick: crate::browse_scroll::Flick,
    /// The right-click menu (UX-CONTEXT-MENU-BROWSE, REQ-UX-073 to 075).
    ctxmenu: crate::context_menu::Host<CtxTarget>,
    /// A place right-clicked in this frame, and the pointer (`context_frame`).
    ctx_right: Option<(CtxTarget, Pos2)>,
    /// The focused place in this frame and its rectangle: the menu key and Shift+F10 open its
    /// menu at its top left.
    ctx_focus: Option<(CtxTarget, Rect)>,
}

/// What a right-click menu is for (UX-CONTEXT-MENU-BROWSE).
#[derive(Clone, Debug)]
enum CtxTarget {
    /// A card: a home or page tile, the open card, or a search result.
    Card { service: ServiceId, item: TitleRef, at: CardAt },
    /// Episode `i` of the details page.
    Episode(usize),
}

/// Where a card of a right-click menu is: its `details` item clicks it there.
#[derive(Clone, Copy, Debug)]
enum CardAt {
    /// Home row and column (of the shown tab).
    Home(usize, usize),
    /// Search group and result.
    Search(usize, usize),
}

pub struct Options {
    pub posters: poster::Config,
    pub title: String,
    /// Login hooks per service (M5): catalog cache, re-login screen. A service without them
    /// shows a not-logged-in home as an error.
    pub auth: Auths,
}

/// Open the browse window and run until it closes. The home page has one section per service
/// of `services`; search asks every service.
pub fn run(services: Services, opts: Options) -> Result<()> {
    let list: Vec<ServiceId> = services.keys().copied().collect();
    if list.is_empty() {
        bail!("browse: no service");
    }
    let mut wgpu_options = egui_wgpu::WgpuConfiguration::default();
    if let egui_wgpu::WgpuSetup::CreateNew(c) = &mut wgpu_options.wgpu_setup {
        c.power_preference = wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
        // Vulkan only, GL when Vulkan has no adapter: GL costs about 16 MiB PSS (TD-PSS-VULKAN).
        c.instance_descriptor.backends = crate::gpu_select::backends();
    }
    let native = eframe::NativeOptions {
        // No narrower than the narrowest top bar (review F1 of #271, `home::bar_min_width`).
        viewport: crate::app_window::viewport(opts.title.clone()).with_min_inner_size([home::bar_min_width(), 0.0]),
        wgpu_options,
        ..Default::default()
    };
    let mut opts = Some(opts);
    interrupt::install();
    eframe::run_native(
        "omniplay",
        native,
        Box::new(move |cc| {
            subs_render::install_fonts(&cc.egui_ctx);
            set_style(&cc.egui_ctx);
            let opts = opts.take().expect("app created once");
            let ctx = cc.egui_ctx.clone();
            let wake_ctx = ctx.clone();
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake_ctx.request_repaint());
            let mut loader = Loader::new(sources(&services), wake.clone());
            loader.set_auth(opts.auth.clone());
            let profile_worker = profile::Worker::new(sources(&services), wake);
            interrupt::set_ctx(ctx.clone());
            let now = Instant::now();
            // Removed services (M6): no section, no request, no profile flow.
            let mut set = ServiceSet::load(&list, crate::userenv::services_file());
            for l in set.logs.drain(..) {
                eprintln!("[browse] {l}");
            }
            let enabled = set.enabled();
            let mut model = Model::held(&enabled, &enabled, now);
            // The top bar pages of each service (UX-NAV-BAR): no request.
            for (id, s) in &services {
                model.set_pages(*id, s.source.pages());
                // My list (UX-MYLIST): no request.
                if s.source.list_supported() {
                    model.lists.supported.insert(*id);
                }
            }
            let art = Art { posters: None, poster_cfg: opts.posters, tex: HashMap::new(), frame: 0, loading: 0, shown: 0, was_loading: 0 };
            Ok(Box::new(App {
                // Each home loads once the profile of its service is set (P2).
                model,
                loader,
                services: services.clone(),
                mode: Mode::Browse,
                pending: Vec::new(),
                starting: &interrupt::STARTING,
                attempt: 1,
                unattended: 0,
                x11: ui::is_x11(cc),
                closing: false,
                restore: None,
                art,
                ctx,
                t0: now,
                script: parse_script(&std::env::var("NFVIEW_UI_SCRIPT").unwrap_or_default()),
                inject: VecDeque::new(),
                wheel: 0.0,
                hwheel: 0.0,
                hwheel_at: (PageKind::Home, 0),
                auth: opts.auth,
                watch: None,
                profiles: Profiles::new(&enabled, crate::userenv::services_file()),
                profile_worker,
                set,
                flow: Flow::default(),
                hover: None,
                card_rect: None,
                card_frame: false,
                card_focus: None,
                tabs: Vec::new(),
                hand: false,
                layout_log: std::env::var("NFVIEW_UI_LAYOUT").is_ok_and(|v| v == "1"),
                last_layout: HashMap::new(),
                scroll: Default::default(),
                flick: Default::default(),
                ctxmenu: crate::context_menu::Host::new(std::env::var("NFVIEW_UI_LAYOUT").is_ok_and(|v| v == "1")),
                ctx_right: None,
                ctx_focus: None,
            }))
        }),
    )
    .map_err(|e| anyhow!("eframe: {e}"))
}

/// The catalog of each service.
fn sources(services: &Services) -> Sources {
    services.iter().map(|(id, s)| (*id, s.source.clone())).collect()
}

/// A copy of the poster settings (`poster::Config` has no `Clone`).
fn copy_cfg(c: &poster::Config) -> poster::Config {
    poster::Config {
        cache_dir: c.cache_dir.clone(),
        disk_limit: c.disk_limit,
        mem_limit: c.mem_limit,
        ttl: c.ttl,
        workers: c.workers,
        queue_limit: c.queue_limit,
        max_bytes: c.max_bytes,
        max_dim: c.max_dim,
        retry_delay: c.retry_delay,
        fail_backoff: c.fail_backoff,
        read_timeout: c.read_timeout,
        allow_http: c.allow_http,
        allow_files: c.allow_files,
        debug: c.debug,
        log: c.log.clone(),
    }
}

/// `rrggbbaa` of `c` (not premultiplied), for the `NFVIEW_UI_LAYOUT` lines.
fn rgba(c: Color32) -> String {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    format!("{r:02x}{g:02x}{b:02x}{a:02x}")
}

fn set_style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.selection.bg_fill = SELECTION_BG;
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    for (w, g) in [(&mut v.widgets.inactive, WIDGET_INACTIVE), (&mut v.widgets.hovered, WIDGET_HOVERED), (&mut v.widgets.active, WIDGET_ACTIVE)] {
        w.weak_bg_fill = g;
        w.bg_fill = g;
        w.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    }
    v.text_cursor.stroke = Stroke::new(2.0, ACCENT);
    v.window_fill = WINDOW_FILL;
    v.panel_fill = BG;
    ctx.set_visuals(v);
}

impl App {
    fn secs(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.t0).as_secs_f64()
    }

    /// Log line, printed at once (keeps the order with the engine and player lines).
    fn say(&mut self, now: Instant, msg: impl AsRef<str>) {
        self.model.log(now, msg);
        for l in self.model.logs.drain(..) {
            eprintln!("{l}");
        }
    }

    fn join_pending(&mut self) {
        for h in self.pending.drain(..) {
            if !h.is_finished() {
                log_at(self.t0, "waiting for a cancelled playback start to end");
            }
            let _ = h.join();
        }
        self.sync_starting();
    }

    /// Set the start flag of Ctrl-C from the state: a start runs ("準備播放…") or a cancelled
    /// start has not been joined. Runs after each change of these (DEF-BROWSE-CTRLC); the
    /// flag is set before a start thread is made (`spawn_start`).
    fn sync_starting(&self) {
        let on = matches!(self.mode, Mode::Starting(_) | Mode::Waiting(_)) || !self.pending.is_empty();
        self.starting.store(on, Ordering::SeqCst);
    }

    /// Join the cancelled starts that have ended. Returns true when none is left.
    fn pending_done(&mut self) -> bool {
        let (done, running): (Vec<_>, Vec<_>) = self.pending.drain(..).partition(|h| h.is_finished());
        for h in done {
            let _ = h.join();
        }
        self.pending = running;
        self.sync_starting();
        self.pending.is_empty()
    }

    /// Start opening `req` on a worker thread ("準備播放…"). While a cancelled start has not
    /// ended, wait for it in `poll_start` (it may still hold a license).
    fn start_play(&mut self, req: PlayReq, now: Instant) {
        if !self.pending_done() {
            self.say(now, format!("play waits for a cancelled start id={}", req.id.id));
            self.mode = Mode::Waiting(req);
            return;
        }
        if self.services.get(&req.id.service).is_some_and(|s| s.opener.is_none()) {
            return self.not_wired(req, now);
        }
        self.attempt = 1;
        self.say(now, format!("play service={} id={}", req.id.service.name(), req.id.id));
        self.say(now, format!("play prepare id={}", req.id.id));
        self.next_start(&req, now);
        let Some(work) = self.start_work(&req) else { return self.no_service(req, now) };
        let fail = self.flow.fail_starts > 0;
        self.flow.fail_starts = self.flow.fail_starts.saturating_sub(1);
        let delay = self.flow.delay_start.take();
        if fail || delay.is_some() {
            self.say(now, format!("play start test action id={} fail={fail} delay_ms={}", req.id.id, delay.map_or(0, |d| d.as_millis())));
        }
        self.spawn_start(req, now, injected(fail, delay, work));
    }

    /// The start work of `req` with the opener of its service.
    fn start_work(&self, req: &PlayReq) -> Option<impl FnOnce(&AtomicBool) -> StartResult<Started> + Send + 'static> {
        let opener = self.services.get(&req.id.service)?.opener.clone()?;
        let mut title = self.model.play_title(req);
        if let Some((_, s)) = self.flow.next_start.as_ref().filter(|(k, _)| *k == req.id) {
            title.start_s = *s;
        }
        let carry = self.flow.carry.as_ref().filter(|(k, _)| *k == req.id).map(|(_, c)| c.clone());
        Some(start_work(opener, req.id.clone(), title, self.model.bar_title(req), self.model.play_episodes(req, self.unattended), carry, self.model.play_intro(req), self.t0))
    }

    /// The start of `req` when it is the next episode (the transition is on, REQ-UX-035):
    /// `playreport::next_start` with the postplay data of the episode before, as far as it has
    /// come (no wait, REQ-UX-036). One log line. Another play: no next start.
    fn next_start(&mut self, req: &PlayReq, now: Instant) {
        self.flow.next_start = None;
        self.flow.carry = None;
        let Some((next, carry)) = self.flow.transit.as_ref().map(|t| (!t.picked, t.carry.clone())) else { return };
        if req.id == req.title {
            return;
        }
        // Every way to the next episode carries the choice, also the panel (REQ-PLAY-063).
        self.flow.carry = carry.map(|c| (req.id.clone(), c));
        let pp = match &self.flow.postplay.lock().unwrap_or_else(|e| e.into_inner()).value {
            Some(v) => v.clone(),
            None => {
                eprintln!("[browse] postplay: none (not read yet)");
                None
            }
        };
        let start = self.model.next_start(req, pp.as_ref().map(|p| (p.next_id.as_str(), p.next_start_ms)), next);
        self.say(now, start.line());
        self.flow.next_start = Some((req.id.clone(), start.s));
    }

    /// Read the postplay data of the episode `req` that now plays, on a worker thread
    /// (REQ-UX-036: before its countdown). A movie: nothing. The slot holds None until the
    /// answer comes; an answer of an older play is dropped.
    fn prefetch_postplay(&mut self, req: &PlayReq) {
        if req.id == req.title {
            return;
        }
        let Some(src) = self.services.get(&req.id.service).map(|s| s.source.clone()) else { return };
        let slot = self.flow.postplay.clone();
        let play = {
            let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
            g.play += 1;
            g.value = None;
            g.play
        };
        let id = req.id.id.clone();
        let r = std::thread::Builder::new().name("postplay".into()).spawn(move || {
            let v = src.postplay(&id);
            let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
            if g.play == play {
                g.value = Some(v);
            }
        });
        if let Err(e) = r {
            eprintln!("[browse] postplay: none (no thread: {e})");
        }
    }

    /// A title of a service without an opener (M1): one neutral line, no play request, the
    /// details page stays.
    fn not_wired(&mut self, req: PlayReq, now: Instant) {
        self.unattended = 0;
        self.say(now, format!("play not wired service={} id={}", req.id.service.name(), req.id.id));
        if self.flow.transit.is_some() {
            return self.transit_fail(NOT_WIRED.to_string(), now);
        }
        self.model.notice = Some((NOT_WIRED.to_string(), now));
    }

    fn no_service(&mut self, req: PlayReq, now: Instant) {
        let msg = no_service_msg(&req);
        self.play_failed(req, &msg, now);
    }

    /// Retry after E123 (G7-RETRY): drop the player, then on a worker thread finish the old
    /// engine and start a new one (`retry_work`). "準備播放…" shows meanwhile; `Esc` cancels.
    fn retry_play(&mut self, now: Instant) {
        let Mode::Playing(p) = std::mem::replace(&mut self.mode, Mode::Browse) else { return };
        let Playing { mut player, engine, req, report, license, .. } = *p;
        self.restore = player.take_fs_restore();
        drop(player);
        // The old engine is finished on the start thread: busy before the stopper goes.
        self.starting.store(true, Ordering::SeqCst);
        interrupt::set_stopper(None);
        set_style(&self.ctx);
        // No cancelled start is left here: this play began after `pending_done` (review N3).
        self.attempt += 1;
        eprintln!("[play] retry after E123 (attempt {})", self.attempt);
        self.say(now, format!("play retry id={} attempt={}", req.id.id, self.attempt));
        let t0 = self.t0;
        // The E123 attempt had no license, so its `PlayReport` has no `Reporter` (no events);
        // the new attempt gets a new one from `start_work` (B4-WIRE).
        let id = req.id.id.clone();
        let old = (engine, report, license);
        let finish = move |(e, r, l): (Engine, PlayReport, LicenseLog)| finish_engine(e, &r, &l, t0, &id, "retry");
        match self.start_work(&req) {
            Some(start) => {
                let work = retry_work(old, finish, start);
                self.spawn_start(req, now, work);
            }
            None => {
                // No opener: the old engine is still finished on the start thread (never on the
                // UI thread), then the start fails with the
                // `no_service` message (TD-MULTISRC review N1).
                let msg = no_service_msg(&req);
                let work = retry_work(old, finish, move |_: &AtomicBool| -> StartResult<Started> { Err(msg) });
                self.spawn_start(req, now, work);
            }
        }
    }

    fn spawn_start(&mut self, req: PlayReq, now: Instant, work: impl FnOnce(&AtomicBool) -> StartResult<Started> + Send + 'static) {
        let wake_ctx = self.ctx.clone();
        let t0 = self.t0;
        let id = req.id.id.clone();
        let orphan = move |st: Started| {
            drop(st.view);
            finish_engine(st.engine, &st.report, &st.license, t0, &id, "cancel");
        };
        // Before the thread exists: a Ctrl-C from now on waits for its license release.
        self.starting.store(true, Ordering::SeqCst);
        match Starter::spawn(req.clone(), now, work, orphan, Arc::new(move || wake_ctx.request_repaint())) {
            Ok(s) => self.mode = Mode::Starting(s),
            Err(m) => self.play_failed(req, &m, now),
        }
        self.sync_starting();
    }

    /// Esc (or Ctrl-C, or the window closing) while the title starts.
    fn cancel_start(&mut self, via: &str, now: Instant) {
        let s = match std::mem::replace(&mut self.mode, Mode::Browse) {
            Mode::Starting(s) => s,
            Mode::Waiting(req) => {
                self.say(now, format!("play cancel id={} via={via} (not started)", req.id.id));
                self.sync_starting();
                return;
            }
            m => {
                self.mode = m;
                return;
            }
        };
        let req = s.req.clone();
        self.unattended = 0;
        self.say(now, format!("play cancel id={} via={via}", req.id.id));
        let (arrived, thread) = s.cancel();
        if let Some(st) = arrived {
            drop(st.view);
            finish_engine(st.engine, &st.report, &st.license, self.t0, &req.id.id, "cancel");
        }
        self.pending.extend(thread);
        self.sync_starting();
    }

    fn play_failed(&mut self, req: PlayReq, msg: &str, now: Instant) {
        self.unattended = 0;
        self.say(now, format!("play error id={} ({msg})", req.id.id));
        if self.flow.transit.is_some() {
            return self.transit_fail(msg.to_string(), now);
        }
        self.model.notice = Some((format!("無法播放：{msg}"), now));
    }

    /// The start has finished: open the playback screen, or show the error. `rs`: the wgpu
    /// state of the window (`eframe::Frame::wgpu_render_state`).
    fn poll_start(&mut self, rs: Option<&egui_wgpu::RenderState>, now: Instant) {
        self.poll_start_inner(rs, now);
        // Every engine of an ended start is finished or plays (its stopper set) by now.
        self.sync_starting();
    }

    fn poll_start_inner(&mut self, rs: Option<&egui_wgpu::RenderState>, now: Instant) {
        if matches!(self.mode, Mode::Waiting(_))
            && !interrupt::interrupted()
            && self.pending_done()
            && let Mode::Waiting(req) = std::mem::replace(&mut self.mode, Mode::Browse)
        {
            self.start_play(req, now);
        }
        let Mode::Starting(s) = &mut self.mode else { return };
        let Some(r) = s.poll() else { return };
        let (req, since, ms) = (s.req.clone(), s.since, (now - s.since).as_millis());
        self.mode = Mode::Browse;
        match r {
            Ok(st) => match rs {
                Some(rs) => {
                    let stopper = st.engine.stopper();
                    if !open_after_start(|| interrupt::set_stopper(Some(stopper)), interrupt::interrupted) {
                        // Ctrl-C came while the start ended: no screen; `check_interrupt` ends.
                        drop(st.view);
                        finish_engine(st.engine, &st.report, &st.license, self.t0, &req.id.id, "Ctrl-C");
                        interrupt::set_stopper(None);
                        return;
                    }
                    self.say(now, format!("playing id={} title={} start_ms={ms} attempt={}", req.id.id, req.title.id, self.attempt));
                    // Posters are not drawn while the title plays: free them (REQ-BRW-062).
                    self.art.free();
                    let mut player = ui::Player::new(st.view, st.cfg, rs, self.ctx.clone(), self.x11, true);
                    player.enable_retry(since);
                    player.set_report(st.report.clone());
                    if let Some(t) = st.tracks {
                        player.carry_tracks(t);
                    }
                    player.set_intro(st.intro);
                    self.prefetch_postplay(&req);
                    self.mode = Mode::Playing(Box::new(Playing { player, engine: st.engine, req, report: st.report, license: st.license, audio_langs: st.audio_langs }));
                    self.transit_done(now);
                }
                None => {
                    drop(st.view);
                    finish_engine(st.engine, &st.report, &st.license, self.t0, &req.id.id, "error");
                    self.play_failed(req, "wgpu not available", now);
                }
            },
            Err(m) => self.play_failed(req, &m, now),
        }
    }

    /// The playback screen closed (`via` = Esc, Q, ended, a post-play way): finish the engine
    /// (the license is released), then back to the same details page. `ui::QUIT` (`Q` on the
    /// post-play screen): the program ends after the finish.
    fn end_play(&mut self, via: &str) {
        let Mode::Playing(p) = std::mem::replace(&mut self.mode, Mode::Browse) else { return };
        let Playing { mut player, engine, req, report, license, audio_langs } = *p;
        self.restore = player.take_fs_restore();
        // The episode to play next (UX-NEXT), after this engine is finished, with the audio and
        // subtitle choice of this one (REQ-PLAY-063).
        let next = player.take_next().map(|n| (n, player.carry(&audio_langs)));
        drop(player);
        // The stopper ends the play like the end of the title: name the cause (review N4).
        let via = if via == "ended" && interrupt::interrupted() { "Ctrl-C" } else { via };
        finish_engine(engine, &report, &license, self.t0, &req.id.id, via);
        interrupt::set_stopper(None);
        if let Some(svc) = self.services.get(&req.id.service) {
            svc.source.after_play(&req.id.id);
        }
        if req.title != req.id
            && let Some(svc) = self.services.get(&req.title.service)
        {
            svc.source.after_play(&req.title.id);
        }
        match after_close(via) {
            AfterClose::Quit => {
                eprintln!("[browse] t={:.3} quit via=Q (post-play screen)", self.secs(Instant::now()));
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            // The program ends: no new catalog request (review N2).
            AfterClose::Ends => return,
            AfterClose::Back => {}
        }
        set_style(&self.ctx);
        // After the finish (it can take a while): its own time.
        let now = Instant::now();
        self.model.after_play(now);
        self.unattended = 0;
        if let Some((n, carry)) = next {
            // `license released` is in the `play end` line above; the next start comes after it.
            self.say(now, format!("play next from id={} pick={:?} unattended={}", req.id.id, n.pick, n.unattended));
            self.say(now, format!("next carry audio={} subs={}", carry.audio.as_ref().map_or("-", |a| a.lang.as_str()), match &carry.subs {
                crate::player_next::SubPick::Off => "off",
                crate::player_next::SubPick::On { lang, .. } => lang.as_str(),
            }));
            self.transit_start(n, Some(carry), now);
        }
        self.flush();
    }

    /// The window state for the transition logs: fullscreen, and focus.
    fn window_state(&self) -> (bool, Option<bool>) {
        self.ctx.input(|i| (i.viewport().fullscreen.unwrap_or(false), i.viewport().focused))
    }

    /// The player closed with a next episode (`end_play`): the transition screen instead of the
    /// details page, then the play request of the pick (REQ-UX-035).
    fn transit_start(&mut self, n: crate::player_next::NextPlay, carry: Option<crate::player_next::Carry>, now: Instant) {
        let (fs, focused) = self.window_state();
        let label = self.model.next_label(n.pick);
        self.say(now, format!("next transition start pick={:?} label={label} fullscreen={fs} focused={} epoch={:.3}", n.pick, focus_text(focused), ui::epoch()));
        self.flow.transit = Some(Transit { since: now, label, pick: n.pick, unattended: n.unattended, picked: n.picked, carry, req: None, failed: None, hi: 0, frames: 0, draws: self.flow.draws });
        self.model.play_next(n.pick, n.unattended, now);
        if self.model.play.is_none() && self.model.play_first.is_none() {
            self.transit_fail("找不到下一集。".into(), now);
        }
    }

    /// The start of the next episode failed (or its season did not load): the error screen.
    fn transit_fail(&mut self, msg: String, now: Instant) {
        let Some(t) = self.flow.transit.as_mut() else { return };
        let ms = (now - t.since).as_millis();
        t.failed = Some(msg.clone());
        t.hi = 0;
        self.say(now, format!("next transition failed ms={ms} ({msg}); retry or back"));
    }

    /// The next player is open: the transition ends.
    fn transit_done(&mut self, now: Instant) {
        let Some(t) = self.flow.transit.take() else { return };
        let (fs, focused) = self.window_state();
        let (d, l) = (self.flow.draws.0 - t.draws.0, self.flow.draws.1 - t.draws.1);
        let id = t.req.as_ref().map_or("-", |r| r.id.id.as_str()).to_string();
        self.say(now, format!("next transition end id={id} label={} ms={} frames={} details_draws={d} list_draws={l} fullscreen={fs} focused={}", t.label, (now - t.since).as_millis(), t.frames, focus_text(focused)));
    }

    /// Retry after a failed start or season load.
    fn transit_retry(&mut self, via: &str, now: Instant) {
        let Some(t) = self.flow.transit.as_mut().filter(|t| t.failed.is_some()) else { return };
        t.failed = None;
        let (req, pick, unattended) = (t.req.clone(), t.pick, t.unattended);
        self.say(now, format!("next transition retry via={via} pick={pick:?} epoch={:.3}", ui::epoch()));
        match req {
            Some(req) if matches!(self.mode, Mode::Browse) => {
                self.unattended = unattended;
                self.start_play(req, now);
            }
            Some(_) => {}
            // The season did not load: load it again, then play its first episode.
            None => match self.model.details.as_ref().map(|d| d.season) {
                Some(s) if pick == crate::player_next::NextPick::NextSeason => self.model.play_season_first(s, unattended, now),
                _ => self.model.play_next(pick, unattended, now),
            },
        }
        if self.flow.transit.as_ref().is_some_and(|t| t.failed.is_none()) && matches!(self.mode, Mode::Browse) && self.model.play.is_none() && self.model.play_first.is_none() {
            self.transit_fail("找不到下一集。".into(), now);
        }
    }

    /// Leave the transition (`Esc`, "返回"): cancel the start, leave fullscreen, back on the
    /// details page.
    fn transit_back(&mut self, via: &str, now: Instant) {
        if self.flow.transit.is_none() {
            return;
        }
        self.cancel_start(via, now);
        self.model.play = None;
        self.model.play_first = None;
        self.unattended = 0;
        if let Some(t) = self.flow.transit.take() {
            self.say(now, format!("next transition back via={via} ms={} frames={}", (now - t.since).as_millis(), t.frames));
        }
        if self.window_state().0 {
            self.say(now, format!("fullscreen off via={via} (back from the transition)"));
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        self.model.after_play(now);
    }

    /// Keys of the transition: `Esc` back; on the error screen also arrows and `Enter`.
    fn transit_input(&mut self, now: Instant) {
        let Some(t) = self.flow.transit.as_ref() else { return };
        let failed = t.failed.is_some();
        let take = |k: Key| self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let (esc, enter, left, right) = (take(Key::Escape), take(Key::Enter), take(Key::ArrowLeft) | take(Key::ArrowUp), take(Key::ArrowRight) | take(Key::ArrowDown));
        if esc {
            return self.transit_back("Esc", now);
        }
        if !failed {
            return;
        }
        if let Some(t) = self.flow.transit.as_mut() {
            if left {
                t.hi = 0;
            }
            if right {
                t.hi = 1;
            }
        }
        if enter {
            match self.flow.transit.as_ref().map_or(0, |t| t.hi) {
                0 => self.transit_retry("Enter", now),
                _ => self.transit_back("Enter", now),
            }
        }
    }

    /// One frame of the transition screen: opaque black, the next episode's name, and the
    /// error with "重試" and "返回" after a failure. Logs the page draws since its start.
    fn transit_frame(&mut self, ui: &mut egui::Ui, full: Rect, now: Instant) {
        let Some(t) = self.flow.transit.as_mut() else { return };
        t.frames += 1;
        let (d, l) = (self.flow.draws.0 - t.draws.0, self.flow.draws.1 - t.draws.1);
        let line = format!("next transition frame={} details_draws={d} list_draws={l}{}", t.frames, if t.failed.is_some() { " (error shown)" } else { "" });
        let (label, failed, hi) = (t.label.clone(), t.failed.clone(), t.hi);
        self.model.log(now, line);
        let p = ui.painter();
        p.rect_filled(full, 0.0, Color32::BLACK);
        let c = full.center();
        p.text(c - Vec2::new(0.0, 40.0), Align2::CENTER_CENTER, &label, FontId::proportional(FONT_TRANSIT_TITLE), Color32::WHITE);
        let Some(msg) = failed else {
            p.text(c + Vec2::new(0.0, 8.0), Align2::CENTER_CENTER, "準備播放下一集…　Esc：取消", FontId::proportional(FONT_TRANSIT_NOTE), DIM);
            return;
        };
        let g = p.layout(format!("無法播放：{msg}"), FontId::proportional(FONT_TRANSIT_ERROR), Color32::WHITE, full.width() * 0.7);
        p.galley(Pos2::new(c.x - g.size().x / 2.0, c.y), g, Color32::WHITE);
        let (w, h) = (TRANSIT_BUTTON_W, TRANSIT_BUTTON_H);
        let y = c.y + 56.0;
        let mut act = None;
        for (i, (text, x)) in [("重試", c.x - 8.0 - w), ("返回", c.x + 8.0)].into_iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
            let resp = ui.interact(r, egui::Id::unique(("next-transit", i)), Sense::click());
            let p = ui.painter();
            p.rect_filled(r, RADIUS_TRANSIT_BUTTON, if resp.hovered() { TRANSIT_BUTTON_HOVER } else { TRANSIT_BUTTON });
            if i == hi {
                p.rect_stroke(r, RADIUS_TRANSIT_BUTTON, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
            }
            p.text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(FONT_TRANSIT_BUTTON), Color32::WHITE);
            if resp.clicked() {
                act = Some(i);
            }
        }
        ui.painter().text(Pos2::new(c.x, y + h + 24.0), Align2::CENTER_CENTER, "←→ 選擇　Enter 確定　Esc 返回", FontId::proportional(FONT_TRANSIT_HINT), DIM);
        match act {
            Some(0) => self.transit_retry("click", now),
            Some(_) => self.transit_back("click", now),
            None => {}
        }
    }

    /// After Ctrl-C, once nothing plays: close the window (the command exits with 130).
    fn check_interrupt(&mut self, now: Instant) {
        if !interrupt::interrupted() || self.closing || matches!(self.mode, Mode::Playing(_)) {
            return;
        }
        self.cancel_start("Ctrl-C", now);
        self.join_pending();
        self.say(now, "interrupted; closing");
        self.closing = true;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Profile replies in, profile requests out; homes to load or reload (P2).
    fn sync_profiles(&mut self, now: Instant) {
        for r in self.profile_worker.poll() {
            self.profiles.reply(r);
        }
        self.profiles.tick(now);
        for r in self.profiles.reqs.drain(..) {
            self.profile_worker.run(r);
        }
        for s in std::mem::take(&mut self.profiles.ready) {
            self.model.load_service(s, now);
        }
        for s in std::mem::take(&mut self.profiles.changed) {
            self.model.profile_changed(s, now);
        }
        for l in std::mem::take(&mut self.profiles.logs) {
            self.model.log(now, l);
        }
    }

    /// A service removed or added back (M6): the page, the waiting requests and the profile
    /// state follow. An added service loads after its profile is set (`sync_profiles`).
    fn apply_change(&mut self, c: Option<Change>, now: Instant) {
        match c {
            Some(Change::Removed(s)) => {
                self.model.remove_service(s, now);
                self.loader.drop_service(s);
                self.profiles.remove(s);
                // The login file check of its re-login screen stops (the thread ends on drop).
                if self.watch.as_ref().is_some_and(|w| w.service == s) {
                    self.watch = None;
                    self.model.log(now, format!("relogin watch stopped service={}", s.name()));
                }
            }
            Some(Change::Added(s)) => {
                self.model.add_service(s, now);
                self.profiles.add(s);
            }
            None => {}
        }
        for l in std::mem::take(&mut self.set.logs) {
            self.model.log(now, l);
        }
        self.sync_profiles(now);
    }

    /// The service of the focused home row, else the first section: the service that `Delete`
    /// removes.
    fn remove_target(&self) -> Option<ServiceId> {
        let focused = self.model.home.rows.get(self.model.home.focus).map(|r| r.service);
        focused.or_else(|| self.model.home.sections.first().map(|s| s.service))
    }

    /// Open the confirm screen of `service` or the add screen (home page only).
    fn open_set(&mut self, remove: Option<ServiceId>, now: Instant) {
        if self.model.page() != PageKind::Home || !matches!(self.mode, Mode::Browse) || self.profiles.menu.is_some() {
            return;
        }
        self.model.menu_close("dialog", now);
        match remove {
            Some(s) => self.set.open_remove(s),
            None => self.set.open_add(),
        };
        self.apply_change(None, now);
    }

    /// Keys of the remove and add screens.
    fn set_input(&mut self, now: Instant) {
        let keys = [(Key::ArrowUp, SetKey::Up), (Key::ArrowDown, SetKey::Down), (Key::Enter, SetKey::Enter), (Key::Escape, SetKey::Esc)];
        let hit: Vec<SetKey> = keys.iter().filter(|(k, _)| self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, *k))).map(|(_, s)| *s).collect();
        for k in hit {
            let c = self.set.key(k);
            self.apply_change(c, now);
        }
        if self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Q)) {
            eprintln!("[browse] quit via=Q");
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// The service whose profile menu the top bar and the `P` key open: the service of the
    /// focused home row when it has profiles, else the first service with profiles.
    fn profile_target(&self) -> Option<ServiceId> {
        self.model.profile_target(|s| self.profiles.supported(s))
    }

    /// Open the switch menu of `service` (home page only: the other pages hold data of the
    /// current profile).
    fn open_profiles(&mut self, service: Option<ServiceId>) {
        if self.model.page() == PageKind::Home
            && matches!(self.mode, Mode::Browse)
            && let Some(s) = service
        {
            self.model.menu_close("dialog", Instant::now());
            self.profiles.open_switch(s);
        }
    }

    fn flush(&mut self) {
        // Play starts or runs: the waiting row jobs are not needed (TD-LOADER-STALE).
        self.model.away = !matches!(self.mode, Mode::Browse);
        self.model.submit_jobs(&mut self.loader, Instant::now());
        for l in self.model.take_logs() {
            eprintln!("{l}");
        }
    }

    /// `NFVIEW_UI_SCRIPT` actions that are due (syntax at `parse_script`). Key and text actions
    /// become input events, so they go the same way as real input.
    fn run_script(&mut self, now: Instant) {
        while self.script.front().is_some_and(|(at, _)| now - self.t0 >= *at) {
            let (_, a) = self.script.pop_front().unwrap();
            let (verb, arg) = a.split_once('=').unwrap_or((a.as_str(), ""));
            // Text is not printed (a search term may be personal data).
            // Keys in the PIN box are not printed either (REQ-PRF-016).
            let shown = if verb == "text" {
                format!("text len={}", arg.chars().count())
            } else if verb == "key" && self.profiles.pin_open() {
                "key (PIN box)".to_string()
            } else {
                a.clone()
            };
            eprintln!("[browse] t={:.3} script {shown}", self.secs(now));
            match verb {
                "key" => match key_arg(arg) {
                    Some((key, modifiers)) => self.ctx.input_mut(|i| i.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers })),
                    None => eprintln!("[browse] script: unknown key {arg}"),
                },
                "text" => {
                    let s = arg.to_string();
                    self.ctx.input_mut(|i| i.events.push(Event::Text(s)));
                }
                "click" => match arg.split_once(',').and_then(|(r, c)| Some((r.trim().parse().ok()?, c.trim().parse().ok()?))) {
                    Some((r, c)) => self.model.click_home(r, c, now),
                    None => eprintln!("[browse] script: bad click {arg}"),
                },
                "wheel" | "hwheel" => match wheel_arg(arg) {
                    // One `Line` event per notch, one frame each, through the normal input.
                    Some(n) => {
                        let d = if n < 0 { -1.0 } else { 1.0 };
                        let delta = if verb == "hwheel" { Vec2::new(d, 0.0) } else { Vec2::new(0.0, d) };
                        let ev = Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE };
                        self.inject.extend((0..n.unsigned_abs()).map(|_| vec![ev.clone()]));
                        self.ctx.request_repaint();
                    }
                    None => eprintln!("[browse] script: bad wheel {arg}"),
                },
                "hover" => match tap_arg(arg) {
                    Some(pos) => {
                        self.inject.push_back(vec![Event::PointerMoved(pos)]);
                        self.ctx.request_repaint();
                    }
                    None => eprintln!("[browse] script: bad hover {arg}"),
                },
                "tap" | "rtap" => match tap_arg(arg) {
                    Some(pos) => {
                        let button = if verb == "rtap" { egui::PointerButton::Secondary } else { egui::PointerButton::Primary };
                        self.inject.extend(click_events(pos, button));
                        // The events go in at the next frame (`raw_input_hook`): make one now.
                        self.ctx.request_repaint();
                    }
                    None => eprintln!("[browse] script: bad {verb} {arg}"),
                },
                // The window loses or gets the keyboard focus (UX-CONTEXT-MENU-BROWSE: `reason=focus`).
                "window-focus" => match arg {
                    "on" | "off" => {
                        self.inject.push_back(vec![Event::WindowFocused(arg == "on")]);
                        self.ctx.request_repaint();
                    }
                    _ => eprintln!("[browse] script: bad window-focus {arg}"),
                },
                // Drag and touchpad input (UX-FLICK-SCROLL): one group per frame; moves due in
                // the same frame go into one group (the last position counts).
                "press" | "release" => match tap_arg(arg) {
                    Some(pos) => {
                        let pressed = verb == "press";
                        let button = Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
                        if pressed {
                            self.inject.push_back(vec![Event::PointerMoved(pos)]);
                        }
                        self.inject.push_back(vec![button]);
                        self.ctx.request_repaint();
                    }
                    None => eprintln!("[browse] script: bad {verb} {arg}"),
                },
                "move" => match tap_arg(arg) {
                    Some(pos) => self.inject_merged(Event::PointerMoved(pos)),
                    None => eprintln!("[browse] script: bad move {arg}"),
                },
                "pan" => match pan_arg(arg) {
                    Some((phase, delta)) => {
                        let ev = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, phase, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE };
                        if phase == egui::TouchPhase::Move {
                            self.inject_merged(ev);
                        } else {
                            self.inject.push_back(vec![ev]);
                            self.ctx.request_repaint();
                        }
                    }
                    None => eprintln!("[browse] script: bad pan {arg}"),
                },
                // The browse window full screen or back (REQ-UX-069 (9): the same drag rules).
                "fullscreen" => match arg {
                    "on" | "off" => self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(arg == "on")),
                    _ => eprintln!("[browse] script: bad fullscreen {arg}"),
                },
                "size" => match tap_arg(arg).filter(|p| p.x >= 200.0 && p.y >= 200.0) {
                    // The window's least width (`with_min_inner_size`): the compositor keeps a user
                    // resize to it, but not a resize the program asks for, so clamp here too.
                    Some(p) => {
                        let w = p.x.max(home::bar_min_width());
                        if w > p.x {
                            eprintln!("[browse] script: size width {} below the least width, {w}", p.x);
                        }
                        self.ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(w, p.y)));
                    }
                    None => eprintln!("[browse] script: bad size {arg}"),
                },
                "retry" => self.model.retry("script", now),
                // Test actions of the next-episode transition (REQ-UX-035).
                "start-fail" => self.flow.fail_starts += 1,
                "start-delay" => match arg.trim().parse::<f64>().ok().and_then(|v| Duration::try_from_secs_f64(v).ok()) {
                    Some(d) => self.flow.delay_start = Some(d),
                    None => eprintln!("[browse] script: bad start-delay {arg}"),
                },
                "shot" => self.screenshot(arg),
                _ => eprintln!("[browse] script: unknown action {a}"),
            }
        }
    }

    /// Inject `ev` (a pointer move or a touchpad move) at the next frame: into the last waiting
    /// group when that has only the same kind of event, so the moves do not lag behind.
    fn inject_merged(&mut self, ev: Event) {
        let kind = |e: &Event| match e {
            Event::PointerMoved(_) => 1,
            Event::MouseWheel { phase: egui::TouchPhase::Move, unit: egui::MouseWheelUnit::Point, .. } => 2,
            _ => 0,
        };
        let k = kind(&ev);
        match self.inject.back_mut() {
            Some(g) if k != 0 && !g.is_empty() && g.iter().all(|e| kind(e) == k) => g.push(ev),
            _ => self.inject.push_back(vec![ev]),
        }
        self.ctx.request_repaint();
    }

    /// Program-internal screenshot of the next frame to a PNG file (no desktop capture).
    /// While a title plays, only of public test content (`--fake`): a Netflix frame is refused
    /// (`ui::shot`).
    fn screenshot(&self, path: &str) {
        let allowed = match &self.mode {
            Mode::Playing(p) => p.player.test_content(),
            _ => true,
        };
        ui::shot(&self.ctx, path, allowed, "browse", self.t0);
    }

    /// The input of this frame. Smooth scrolling (UX-SMOOTH-SCROLL): targets changed before
    /// (data, script clicks) jump; the ones the input changes move in `STEP`.
    fn scrolled_input(&mut self, now: Instant) {
        self.scroll.sync(&self.model.scroll_targets(), None, now);
        self.flick_input(now);
        if self.flow.transit.is_some() {
            // The transition takes the keys; the page takes none (REQ-UX-035).
            self.transit_input(now);
        } else {
            let field_focused = self.model.page() == PageKind::Search && self.model.search.focus.is_none();
            self.input(now, field_focused);
        }
        self.scroll.sync(&self.model.scroll_targets(), Some(crate::theme::scroll::STEP), now);
    }

    /// Drag and fling (UX-FLICK-SCROLL, REQ-UX-069, `docs/design/UX-FLICK-SCROLL.md`): the
    /// presses, moves and releases of the primary button, and the touchpad sequences (wheel
    /// events from `Start` to `End`). Those wheel events are taken out of the input, so the
    /// wheel code (`input`) does not see them. A press, a wheel event or a key stops a fling.
    /// Not on the playback screen (`ui` returns before this) and not under a menu or dialog.
    fn flick_input(&mut self, now: Instant) {
        use crate::browse_scroll::{Gesture, Src};
        use egui::TouchPhase;
        self.flick.no_click = false;
        let page = self.model.page();
        let ok = matches!(self.mode, Mode::Browse)
            && self.flow.transit.is_none()
            && self.profiles.menu.is_none()
            && self.set.dialog.is_none()
            && self.model.relogin.is_none()
            && self.model.nav.menu.is_none()
            && !self.ctxmenu.is_open()
            && page != PageKind::Search;
        if !ok {
            self.drop_gesture(now);
            self.flick.stopped = false;
            return;
        }
        // The touchpad fingers left without `End` (lead decision 115).
        if let Some(g) = self.flick.g.as_ref().filter(|g| g.pad) {
            let due = g.last + crate::theme::flick::PAN_TIMEOUT;
            if now >= due {
                let last = g.last;
                self.release(Src::Timeout, last, now);
            } else {
                self.ctx.request_repaint_after(due - now);
            }
        }
        let (home, details) = (page == PageKind::Home && !self.model.home.sections.is_empty(), page == PageKind::Details);
        let hover = self.ctx.input(|i| i.pointer.latest_pos());
        let pad_ok = hover.is_some_and(|p| self.flick.under(p, home, details).any());
        let pad_on = self.flick.g.as_ref().is_some_and(|g| g.pad);
        let line_px = self.ctx.options(|o| o.input_options.line_scroll_speed);
        let page_px = self.model.home.view_h;
        // The events of this frame in order; the touchpad's are taken out.
        let (events, stop) = self.ctx.input_mut(|i| {
            let (mut out, mut stop, mut pad) = (Vec::new(), false, pad_on);
            i.events.retain(|e| match e {
                Event::PointerButton { button: egui::PointerButton::Primary, .. } | Event::PointerMoved(_) => {
                    out.push(e.clone());
                    true
                }
                Event::MouseWheel { phase: TouchPhase::Start, .. } if pad_ok => {
                    pad = true;
                    out.push(e.clone());
                    false
                }
                Event::MouseWheel { phase, .. } if pad => {
                    if matches!(phase, TouchPhase::End | TouchPhase::Cancel) {
                        pad = false;
                    }
                    out.push(e.clone());
                    false
                }
                Event::MouseWheel { .. } | Event::Key { pressed: true, .. } => {
                    stop = true;
                    true
                }
                _ => true,
            });
            (out, stop)
        });
        if stop {
            self.stop_flings(now);
        }
        for e in events {
            match e {
                Event::PointerButton { pos, pressed: true, .. } => {
                    self.flick.stopped = self.stop_flings(now);
                    self.drop_gesture(now);
                    let u = self.flick.under(pos, home, details);
                    self.flick.g = u.any().then(|| Gesture::press(pos.to_vec2(), u, now));
                }
                Event::PointerMoved(pos) => {
                    if let Some(g) = self.flick.g.as_mut().filter(|g| !g.pad) {
                        let d = g.to(pos.to_vec2(), now);
                        self.drag_move(d, now);
                    }
                }
                Event::PointerButton { pressed: false, .. } => {
                    if self.flick.g.as_ref().is_some_and(|g| !g.pad) {
                        self.release(Src::Drag, now, now);
                    }
                    // Dragged, or the press only stopped a fling: no click (REQ-UX-069).
                    self.flick.no_click |= self.flick.stopped;
                    self.flick.stopped = false;
                }
                Event::MouseWheel { phase: TouchPhase::Start, .. } => {
                    self.stop_flings(now);
                    self.drop_gesture(now);
                    let u = hover.map_or_else(Default::default, |p| self.flick.under(p, home, details));
                    self.flick.g = Some(Gesture::pan(u, now));
                }
                Event::MouseWheel { phase: TouchPhase::Move, unit, delta, .. } => {
                    let f = match unit {
                        egui::MouseWheelUnit::Point => 1.0,
                        egui::MouseWheelUnit::Line => line_px,
                        egui::MouseWheelUnit::Page => page_px,
                    };
                    if let Some(g) = self.flick.g.as_mut().filter(|g| g.pad) {
                        let cur = g.cur() + delta * f;
                        let d = g.to(cur, now);
                        if self.layout_log {
                            eprintln!("[ui] pan dx={:.1} dy={:.1} t={:.3}", delta.x * f, delta.y * f, self.secs(now));
                        }
                        self.drag_move(d, now);
                    }
                }
                Event::MouseWheel { .. } if self.flick.g.as_ref().is_some_and(|g| g.pad) => self.release(Src::Ended, now, now),
                _ => {}
            }
        }
    }

    /// End a gesture without a release (another press, a dialog): a row or the episode list
    /// held between two cards aligns.
    fn drop_gesture(&mut self, now: Instant) {
        if let Some(Some(s)) = self.flick.g.take().and_then(|g| g.on)
            && let Some(a) = self.flick_anim(s)
        {
            a.snap(crate::theme::scroll::STEP, now);
        }
    }

    /// The units of `s` in points: a row's card column, an episode line.
    fn flick_unit(&self, s: crate::browse_scroll::Scroller) -> f32 {
        use crate::browse_scroll::Scroller;
        match s {
            Scroller::Page => 1.0,
            Scroller::Row(_) => self.flick.step.max(1.0),
            Scroller::Ep => crate::theme::detail::EP_H,
        }
    }

    /// The animation of `s`.
    fn flick_anim(&mut self, s: crate::browse_scroll::Scroller) -> Option<&mut crate::browse_scroll::ScrollAnim> {
        use crate::browse_scroll::Scroller;
        match s {
            Scroller::Page => Some(&mut self.scroll.page),
            Scroller::Row(ri) => self.scroll.rows.get_mut(ri),
            Scroller::Ep => Some(&mut self.scroll.ep),
        }
    }

    /// The gesture moved; `decided`: the drag started in this move (`Gesture::to`). The
    /// scroller follows the pointer: no animation (`ScrollAnim::jump`, `hold`).
    fn drag_move(&mut self, decided: Option<Option<crate::browse_scroll::Scroller>>, now: Instant) {
        use crate::browse_scroll::Scroller;
        if let Some(d) = decided {
            let start = d.and_then(|s| self.flick_anim(s).map(|a| a.pos(now)));
            if let Some(g) = self.flick.g.as_mut() {
                g.start = start.unwrap_or(0.0);
            }
            if self.layout_log {
                let what = match d {
                    Some(Scroller::Page) => "page".to_string(),
                    Some(Scroller::Row(ri)) => format!("row={ri}"),
                    Some(Scroller::Ep) => "details".to_string(),
                    None => "none".to_string(),
                };
                eprintln!("[ui] drag {what} t={:.3}", self.secs(now));
            }
            // No card while it drags (REQ-UX-004).
            self.close_card("drag", now);
        }
        let Some((Some(Some(s)), start, off)) = self.flick.g.as_ref().map(|g| (g.on, g.start, g.offset())) else { return };
        let x = start + off / self.flick_unit(s);
        self.scroll_at(s, x, now);
    }

    /// `s` at `x` (its units), kept in range by the model; the animation holds there.
    fn scroll_at(&mut self, s: crate::browse_scroll::Scroller, x: f32, now: Instant) {
        use crate::browse_scroll::Scroller;
        match s {
            Scroller::Page => {
                let y = self.model.drag_page(x, now);
                self.scroll.page.jump(y);
            }
            Scroller::Row(ri) => {
                let c = self.model.drag_row(ri, x, now);
                let left = self.model.home.rows.get(ri).map_or(0.0, |r| r.left as f32);
                if let Some(a) = self.scroll.rows.get_mut(ri) {
                    a.hold(c, left);
                }
            }
            Scroller::Ep => {
                let e = self.model.drag_ep(x, now);
                let top = self.model.details.as_ref().map_or(0.0, |d| d.ep_top as f32);
                self.scroll.ep.hold(e, top);
            }
        }
    }

    /// The gesture ended (`src`), its speed taken up to `end`. Fast enough: a fling, slowing
    /// down to a stop in `FLING` at most, at an end of the page or row sooner; a row then
    /// aligns to its nearest card in `STEP`. Else it stays (a row aligns).
    fn release(&mut self, src: crate::browse_scroll::Src, end: Instant, now: Instant) {
        use crate::browse_scroll::{fling_end, fling_time, Scroller};
        use crate::theme::flick::{FLING, MAX_SPEED, MIN_SPEED, SPEED_WINDOW};
        let Some(g) = self.flick.g.take() else { return };
        if !g.pad {
            self.flick.no_click = self.flick.stopped || g.on.is_some();
        }
        let Some(Some(s)) = g.on else { return };
        let v = g.speed(end, SPEED_WINDOW).clamp(-MAX_SPEED, MAX_SPEED);
        if self.layout_log {
            eprintln!("[ui] fling v={:.0} src={} t={:.3} last={:.3}", v.abs(), src.name(), self.secs(now), self.secs(g.last));
        }
        let unit = self.flick_unit(s);
        let Some(p) = self.flick_anim(s).map(|a| a.pos(now)) else { return };
        let what = match s {
            Scroller::Page => "page".to_string(),
            Scroller::Row(ri) => format!("row={ri}"),
            Scroller::Ep => "details".to_string(),
        };
        self.model.log(now, format!("drag end {what} pos={:.1} v={v:.0} src={}", p * unit, src.name()));
        let step = crate::theme::scroll::STEP;
        if v.abs() < MIN_SPEED {
            if let Some(a) = self.flick_anim(s) {
                a.snap(step, now);
            }
            return;
        }
        let vu = v / unit;
        let to = fling_end(p, vu, FLING);
        let kept = match s {
            Scroller::Page => self.model.drag_page(to, now),
            Scroller::Row(ri) => self.model.drag_row(ri, to, now),
            Scroller::Ep => self.model.drag_ep(to, now),
        };
        let target = match s {
            Scroller::Page => kept,
            Scroller::Row(ri) => self.model.home.rows.get(ri).map_or(kept, |r| r.left as f32),
            Scroller::Ep => self.model.details.as_ref().map_or(kept, |d| d.ep_top as f32),
        };
        let fd = fling_time(p, kept, vu, FLING);
        if let Some(a) = self.flick_anim(s) {
            a.fling(kept, fd, target, step, now);
        }
    }

    /// Stop every fling where it is (REQ-UX-069): the page stays there, a row or the episode
    /// list aligns from there. Returns whether one ran.
    fn stop_flings(&mut self, now: Instant) -> bool {
        use crate::browse_scroll::Scroller;
        let mut any = false;
        let mut list = vec![Scroller::Page, Scroller::Ep];
        list.extend((0..self.scroll.rows.len()).map(Scroller::Row));
        for s in list {
            let Some(p) = self.flick_anim(s).filter(|a| a.flinging()).map(|a| a.pos(now)) else { continue };
            any = true;
            self.scroll_at(s, p, now);
            if let Some(a) = self.flick_anim(s) {
                a.snap(crate::theme::scroll::STEP, now);
            }
        }
        if any {
            self.model.log(now, "fling stop");
        }
        any
    }

    /// A drag or a fling is on: no card opens (REQ-UX-004).
    fn flicking(&self) -> bool {
        self.flick.dragging() || self.scroll.page.flinging() || self.scroll.ep.flinging() || self.scroll.rows.iter().any(|a| a.flinging())
    }

    /// One focus step per wheel notch: vertical between rows, horizontal (or Shift) in a row.
    fn wheel_steps(&mut self, n: i32, horizontal: bool, now: Instant) {
        for _ in 0..n.unsigned_abs() {
            let dir = match (horizontal, n < 0) {
                (false, true) => Dir::Down,
                (false, false) => Dir::Up,
                (true, true) => Dir::Right,
                (true, false) => Dir::Left,
            };
            self.model.move_focus(dir, now);
        }
    }

    fn input(&mut self, now: Instant, field_focused: bool) {
        if matches!(self.mode, Mode::Starting(_) | Mode::Waiting(_)) {
            // "準備播放…": only Esc (cancel); other keys wait for the playback screen.
            if self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.cancel_start("Esc", now);
                self.model.after_play(now);
            }
            return;
        }
        // A full-screen menu (profiles, with its PIN box) or dialog takes the keys: the 瀏覽 menu
        // closes, whatever opened the screen (review F3 of #271).
        if self.profiles.menu.is_some() || self.set.dialog.is_some() {
            self.model.menu_close("dialog", now);
        }
        if self.profiles.menu.is_some() {
            self.profile_input();
            return;
        }
        if self.set.dialog.is_some() {
            self.set_input(now);
            return;
        }
        // `Tab` (UX-MYLIST, REQ-UX-051): the focus between the buttons of the details page or of
        // the open card. Presses from the window come through `raw_input_hook`, script presses
        // here.
        let tabs = std::mem::take(&mut self.tabs);
        if self.model.relogin.is_none() && (self.model.page() == PageKind::Details || self.card_full()) {
            let mut tabs = tabs;
            if self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
                tabs.push(false);
            }
            for back in tabs {
                if self.model.page() == PageKind::Details {
                    self.model.details_tab(now);
                } else {
                    self.card_tab(back, now);
                }
            }
        }
        let take = |k: Key| self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if self.model.relogin.is_some() {
            // The re-login screen: Enter checks again, Esc cancels, Q ends the program as in the
            // rest of the browse window (lead decision 104, REQ-MSV-041). The screen has no text
            // field, so Q is never typed text here. Other keys do nothing.
            if take(Key::Enter) {
                self.model.relogin_check("enter", now);
            }
            if take(Key::Escape) {
                self.model.relogin_cancel(now);
            }
            if take(Key::Q) {
                let s = self.model.relogin.as_ref().map_or("", |r| r.service.name());
                eprintln!("[browse] t={:.3} quit via=Q relogin={s}", self.secs(now));
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        let page = self.model.page();
                let mut keys = vec![Key::ArrowUp, Key::ArrowDown, Key::Enter, Key::F5];
        // An open drop-down list (the seasons of the details page) closes on Esc first.
        if !egui::Popup::is_any_open(&self.ctx) {
            keys.push(Key::Escape);
        }
        if page == PageKind::Home {
            keys.extend([Key::P, Key::Delete, Key::A]);
        }
        if !(page == PageKind::Search && field_focused) {
            keys.extend([Key::ArrowLeft, Key::ArrowRight, Key::Slash, Key::Q, Key::L]);
        }
        let hit: Vec<Key> = keys.into_iter().filter(|k| take(*k)).collect();
        for k in hit {
            // The 瀏覽 menu takes the arrows, Enter and Esc only: another key closes it first,
            // then does what it does (review F2 of #271).
            if self.model.nav.menu.is_some() && closes_menu(k) {
                self.model.menu_close("key", now);
            }
            let dir = match k {
                Key::ArrowUp => Some(Dir::Up),
                Key::ArrowDown => Some(Dir::Down),
                Key::ArrowLeft => Some(Dir::Left),
                Key::ArrowRight => Some(Dir::Right),
                _ => None,
            };
            if let Some(d) = dir {
                // The top bar and the billboard first (UX-HOME), then the rows as before.
                if !self.model.head_key(d, now) {
                    self.model.move_focus(d, now);
                }
                continue;
            }
            match k {
                // The focused button of the open card (`Tab`, UX-MYLIST).
                Key::Enter if page == PageKind::Home && self.card_focus.is_some() && self.card_full() => self.card_enter(now),
                // The 瀏覽 menu is open: Enter opens its highlighted item (UX-NAV-BAR2).
                Key::Enter if self.model.nav.menu.is_some() => {
                    if let Some(n) = self.model.menu_pick(now) {
                        self.nav(n, "menu-enter", now);
                    }
                }
                Key::Enter if page == PageKind::Home && self.model.home.head.focus.is_some() => match self.model.home.head.focus {
                    Some(Focus::Nav(n)) => self.nav(n, "enter", now),
                    Some(Focus::Billboard(b)) => self.model.billboard_press(b, now),
                    None => {}
                },
                // Every service removed: Enter opens the add screen (REQ-MSV-053).
                Key::Enter if page == PageKind::Home && self.model.home.sections.is_empty() => self.open_set(None, now),
                Key::Enter => self.model.enter(now),
                // Closes the 瀏覽 menu; on the home view (the home or a page) stays (REQ-UX-060 (6)).
                Key::Escape => self.model.escape(now),
                Key::F5 if self.model.any_failed() => self.model.retry("F5", now),
                Key::Slash if page == PageKind::Home => self.model.open_search(now),
                Key::L if page == PageKind::Home => self.model.relogin_key(now),
                Key::P => self.open_profiles(self.profile_target()),
                Key::Delete => {
                    if let Some(s) = self.remove_target() {
                        self.open_set(Some(s), now);
                    }
                }
                Key::A => self.open_set(None, now),
                Key::Q => {
                    eprintln!("[browse] t={:.3} quit via=Q", self.secs(now));
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
            }
        }
        // Wheel: raw events. Steps of the focus: one per line (about 50 points for pixel
        // wheels). Page scroll (`py`, REQ-BRW-011): points as sent, a line is egui's line scroll
        // speed (40 points), a page the page height.
        let line_px = self.ctx.options(|o| o.input_options.line_scroll_speed);
        let page_px = self.model.home.view_h;
        let (dy, dx, py) = self.ctx.input(|i| {
            i.events.iter().fold((0.0, 0.0, 0.0), |(y, x, py), e| match e {
                Event::MouseWheel { unit, delta, modifiers, .. } => {
                    let (f, px) = match unit {
                        egui::MouseWheelUnit::Point => (1.0 / 50.0, 1.0),
                        egui::MouseWheelUnit::Line => (1.0, line_px),
                        egui::MouseWheelUnit::Page => (3.0, page_px),
                    };
                    if modifiers.shift { (y, x + (delta.y + delta.x) * f, py) } else { (y + delta.y * f, x + delta.x * f, py + delta.y * px) }
                }
                _ => (y, x, py),
            })
        });
        // Horizontal lines left over belong to one page and row. Checked on every frame, so
        // another row, or a page opened and closed again (details, search), starts from 0.
        let at = (self.model.page(), self.model.home.focus);
        if self.hwheel_at != at {
            self.hwheel = 0.0;
            self.hwheel_at = at;
        }
        if page != PageKind::Search && (dy != 0.0 || dx != 0.0) {
            if dx.abs() > dy.abs() {
                // Same as vertical, and a change of direction starts again from 0 (smooth
                // scrolling sends about 0.2 to 0.4 lines per event).
                if self.hwheel * dx < 0.0 {
                    self.hwheel = 0.0;
                }
                self.hwheel += dx;
                let n = self.hwheel.trunc() as i32;
                self.hwheel -= n as f32;
                self.wheel_steps(n, true, now);
            } else if page == PageKind::Home {
                // The page scrolls; the focus stays (lead decision 105). Positive `py`: up.
                self.model.wheel_scroll(-py, now);
            } else {
                self.wheel += dy;
                let n = self.wheel.trunc() as i32;
                self.wheel -= n as f32;
                self.wheel_steps(n, false, now);
            }
        }
    }

    /// Keys of the profile menu. Digits come from key events only (text events are dropped
    /// while the PIN box is open, `raw_input_hook`).
    fn profile_input(&mut self) {
        // `Q` ends the program from the menu too (not in the PIN box).
        if !self.profiles.pin_open() && self.ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Q)) {
            eprintln!("[browse] quit via=Q");
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let mut keys = vec![
            (Key::ArrowUp, MenuKey::Up),
            (Key::ArrowDown, MenuKey::Down),
            (Key::ArrowLeft, MenuKey::Left),
            (Key::ArrowRight, MenuKey::Right),
            (Key::Enter, MenuKey::Enter),
            (Key::Escape, MenuKey::Esc),
            (Key::Backspace, MenuKey::Backspace),
        ];
        let digits = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        keys.extend(digits.iter().enumerate().map(|(d, k)| (*k, MenuKey::Digit(d as u8))));
        // In the order pressed (digits of a PIN typed in one frame keep their order).
        let hit: Vec<MenuKey> = self.ctx.input_mut(|i| {
            let mut out = Vec::new();
            i.events.retain(|e| match e {
                Event::Key { key, pressed: true, modifiers, .. } if modifiers.is_none() => match keys.iter().find(|(k, _)| k == key) {
                    Some((_, m)) => {
                        out.push(*m);
                        false
                    }
                    None => true,
                },
                _ => true,
            });
            out
        });
        for k in hit {
            self.profiles.key(k);
        }
    }

    // ---- drawing ----

    /// The top bar (UX-HOME, REQ-UX-002, `browse_home::draw_bar`).
    fn top_bar(&mut self, ui: &mut egui::Ui, r: Rect, now: Instant) {
        let page = self.model.page();
        let focus = match self.model.home.head.focus {
            Some(Focus::Nav(n)) if page == PageKind::Home => Some(n),
            _ => None,
        };
        let back = self.model.stack.len() > 1;
        // The add button (M6): while a service is removed.
        let add = page == PageKind::Home && !self.set.removed().is_empty();
        let reserve = if add { home::ADD_W } else { 0.0 };
        self.model.set_bar_room(home::bar_room(r.width(), back, reserve), now);
        // The page under the bar (under the details page: the page it opened from) scrolled
        // down: the bar is black (REQ-STY-002).
        let under = match page {
            PageKind::Details => self.model.stack.iter().rev().nth(1).copied().unwrap_or(PageKind::Home),
            p => p,
        };
        let scrolled = match under {
            PageKind::Home => self.model.home.scroll > 0.0,
            PageKind::Search => self.model.search.top > 0,
            PageKind::Details => false,
        };
        let v = BarView { back, page: home::bar_page(&self.model.stack), profiles: self.profile_target().is_some(), focus, tab: self.model.nav.tab, layout: self.model.bar_layout(), menu: self.model.nav.menu, scrolled, reserve };
        let (hit, items) = home::draw_bar(ui, r, &v);
        if self.layout_log {
            let f = |r: Rect| format!("{:.0},{:.0},{:.0},{:.0}", r.left(), r.top(), r.width(), r.height());
            let list: Vec<String> = items.iter().map(|i| format!("{}@{}:{:.0}{}", i.name, f(i.rect), i.text_w, if i.selected { ":sel" } else { "" })).collect();
            let focus = items.iter().find(|i| v.focus.is_some_and(|n| n.name() == i.name)).map_or("-".to_string(), |i| f(i.rect));
            let line = format!(
                "[ui] layout bar rect={} pad={:.0} bg={} font={:.0} radius={:.0} gap={:.0} text={} sel_text={} sel_bg={} focus={focus} ring={:.0}:{} items={}",
                f(r),
                home::bar_pad(r.width()),
                if scrolled { rgba(crate::theme::home::BAR_SCROLLED) } else { format!("shade:{}", rgba(crate::theme::home::BAR_SHADE)) },
                crate::theme::home::FONT_BAR,
                crate::theme::home::RADIUS_BAR_ITEM,
                home::BAR_GAP,
                rgba(crate::theme::home::BAR_TEXT),
                rgba(crate::theme::home::BAR_TEXT_SELECTED),
                rgba(crate::theme::home::BAR_BG_SELECTED),
                crate::theme::home::FOCUS_W,
                rgba(crate::theme::home::FOCUS),
                list.join(" ")
            );
            self.layout("bar", line);
        }
        match hit {
            Some(BarHit::Back) => self.model.back(now),
            Some(BarHit::Nav(n)) => self.nav(n, "click", now),
            Some(BarHit::Menu(n)) => self.nav(n, "menu-click", now),
            Some(BarHit::MenuClose) => self.model.menu_close("click", now),
            None => {}
        }
        if add {
            let b = home::add_rect(r);
            if svcset::add_button(ui, b) {
                self.open_set(None, now);
            }
        }
    }

    /// A top bar item (click or `Enter`): each goes to the home page first. 瀏覽 opens or closes
    /// its menu; any other item closes it.
    fn nav(&mut self, n: Nav, via: &str, now: Instant) {
        self.say(now, format!("nav={} via={via}", n.name()));
        if n != Nav::Browse {
            self.model.menu_close("nav", now);
        }
        match n {
            Nav::Browse => self.model.menu_toggle(now),
            Nav::Home => {
                self.model.show_home_tab(now);
                self.model.go_home(now);
                self.say(now, "page=home top");
            }
            Nav::Page(kind) => self.model.open_page(kind, now),
            Nav::MyList => self.model.notice = Some((home::MYLIST_LATER.to_string(), now)),
            Nav::Search => self.model.nav_search(now),
            Nav::Profile => {
                let target = self.model.nav_profile(|s| self.profiles.supported(s), now);
                self.open_profiles(target);
            }
        }
    }

    /// A tile: its picture, or without one the title on a grey box (REQ-UX-063: the picture has
    /// the title on it, so no title text under it). `bar`: the progress bar. `home`: the corner
    /// radius of a home card (REQ-STY-003), whose progress bar is inside the picture
    /// (REQ-STY-004); None: a search tile, the bar under the picture. `focused`: the keyboard
    /// focus ring (REQ-STY-010).
    #[allow(clippy::too_many_arguments)]
    fn tile(art: &mut Art, ui: &mut egui::Ui, clip: Rect, r: Rect, service: ServiceId, t: &TitleRef, bar: Option<f32>, focused: bool, home: Option<f32>, id: egui::Id) -> egui::Response {
        let p = ui.painter_at(clip);
        let radius = home.unwrap_or(RADIUS_TILE);
        let tex = t.poster.as_ref().and_then(|img| art.texture(ui.ctx(), &key(service, &t.id), img));
        match tex {
            Some(tex) => home::rounded_image(&p, tex, r, radius),
            None => {
                p.rect_filled(r, radius, TILE_BG);
                let band = Rect::from_min_max(Pos2::new(r.left(), r.bottom() - 26.0), r.max);
                let r8 = radius.round() as u8;
                p.rect_filled(band, egui::CornerRadius { nw: 0, ne: 0, sw: r8, se: r8 }, TILE_BAND);
                let g = p.layout_no_wrap(t.title.clone(), FontId::proportional(FONT_TILE_TITLE), Color32::WHITE);
                p.with_clip_rect(band.intersect(clip)).galley(Pos2::new(band.left() + 8.0, band.center().y - g.size().y / 2.0), g, Color32::WHITE);
            }
        }
        match (bar, home) {
            (Some(f), Some(_)) => home::draw_progress(&p, home::progress_rect(r), f),
            (Some(f), None) => {
                let track = Rect::from_min_size(Pos2::new(r.left(), r.bottom() + 6.0), Vec2::new(r.width(), 5.0));
                p.rect_filled(track, RADIUS_PROGRESS, TRACK);
                p.rect_filled(Rect::from_min_size(track.min, Vec2::new(track.width() * f, track.height())), RADIUS_PROGRESS, ACCENT);
            }
            (None, _) => {}
        }
        if focused {
            home::focus_ring(&p, r, radius);
        }
        ui.interact(r.intersect(clip), id, Sense::click())
    }

    /// `NFVIEW_UI_LAYOUT=1`: print `line` when it differs from the last line of its `kind`.
    fn layout(&mut self, kind: &'static str, line: String) {
        if self.last_layout.get(kind) != Some(&line) {
            eprintln!("{line}");
            self.last_layout.insert(kind, line);
        }
    }

    /// The card of the tile under the mouse (UX-CARD, REQ-UX-004). `under`: the home tile the
    /// mouse is on in this frame (None: no tile); `ok`: a card may be open on this page. The
    /// card opens `CARD_WAIT` after the mouse stops on a tile and grows for `CARD_GROW`; it
    /// stays while the mouse is on it, and closes at once when the mouse leaves it. When it
    /// starts to open, a show without an entry asks for its current episode (one request, not
    /// for a mouse that only passes). Returns a click on the card.
    fn hover_card(&mut self, ctx: &egui::Context, area: Rect, under: Option<home::Hover>, ok: bool, now: Instant) -> Option<(ServiceId, TitleRef, home::CardHit)> {
        self.card_frame = true;
        if !ok {
            self.close_card("page", now);
            return None;
        }
        let pointer = ctx.pointer_hover_pos();
        let in_card = self.hover.as_ref().is_some_and(|h| h.open.is_some()) && self.card_rect.zip(pointer).is_some_and(|(r, p)| r.contains(p));
        let same = |h: &home::Hover, u: &home::Hover| (h.row, h.col, h.service, &h.item.id) == (u.row, u.col, u.service, &u.item.id);
        match under {
            _ if in_card => {}
            Some(u) => match &mut self.hover {
                Some(h) if same(h, &u) => h.tile = u.tile,
                _ => {
                    self.close_card("leave", now);
                    self.hover = Some(u);
                }
            },
            None => self.close_card("leave", now),
        }
        let h = self.hover.as_mut()?;
        if h.open.is_none() {
            let at = h.since + home::CARD_WAIT;
            if now < at {
                ctx.request_repaint_after(at - now);
                return None;
            }
            h.open = Some(now);
            let h = h.clone();
            self.model.log(now, format!("card open start row={} col={} id={} wait_ms={}", h.row, h.col, h.item.id, ms(now - h.since)));
            if h.item.kind == Kind::Show {
                self.model.want_current(h.service, vec![h.item.id.clone()], "card", now);
            }
        }
        let h = self.hover.clone()?;
        let (prog, ep) = self.model.card_progress(h.service, &h.item, h.cw, true);
        let tex = h.item.poster.as_ref().and_then(|img| self.art.texture(ctx, &key(h.service, &h.item.id), img));
        let list = self.model.list_button(&key(h.service, &h.item.id));
        let v = home::CardView {
            tex,
            title: h.item.title.clone(),
            facts: home::facts_text(h.item.kind, h.item.runtime_s),
            episode: ep.filter(|_| prog.is_some()).map(home::episode_text),
            progress: prog.map(|(f, w, t)| (f, home::minutes_text(w, t))),
            list,
            focus: self.card_focus.filter(|_| h.full),
        };
        let (rect, hit, rects) = home::draw_card(ctx, area, &h, &v, now);
        self.card_rect = Some(rect);
        // A right click on the card (it covers its tile): the card's menu (REQ-UX-074).
        if let Some(p) = ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Secondary).then(|| i.pointer.interact_pos()).flatten()).filter(|p| rect.contains(*p)) {
            self.ctx_right = Some((CtxTarget::Card { service: h.service, item: h.item.clone(), at: CardAt::Home(h.row, h.col) }, p));
        }
        if h.grow(now) < 1.0 {
            ctx.request_repaint();
        } else if !h.full {
            if let Some(x) = self.hover.as_mut() {
                x.full = true;
            }
            self.model.log(now, format!("card open full row={} col={} id={} ms={} progress={} episode={}", h.row, h.col, h.item.id, ms(now - h.since), v.progress.is_some(), v.episode.is_some()));
        }
        if self.layout_log && h.full {
            let r = |r: Rect| format!("{:.0},{:.0},{:.0},{:.0}", r.left(), r.top(), r.width(), r.height());
            let btns: Vec<String> = rects.iter().map(|(b, x)| format!("{}={}", b.name(), r(*x))).collect();
            use crate::theme::home as th;
            let style = format!(
                "radius={:.0} shadow={}:0,{}:{} bg={} btn_bg={} play_bg={} text={} font={:.0}",
                th::RADIUS_CARD,
                rgba(th::CARD_SHADOW),
                th::CARD_SHADOW_Y,
                th::CARD_SHADOW_BLUR,
                rgba(th::CARD_BG),
                rgba(th::CARD_BTN_BG),
                rgba(th::CARD_PLAY_BG),
                rgba(th::CARD_TEXT),
                th::FONT_CARD_LINE
            );
            let focus = v.focus.and_then(|f| rects.iter().find(|(b, _)| *b == f)).map_or("-".to_string(), |(b, x)| format!("{}:{}", b.name(), r(x.expand(th::CARD_FOCUS_GAP + th::FOCUS_W))));
            self.layout("card", format!("[ui] layout card row={} col={} card={} {} {style} focus={focus}", h.row, h.col, r(rect), btns.join(" ")));
            // The 我的清單 button (UX-MYLIST): its state and the keyboard focus.
            let focus = v.focus.map_or("-", |f| f.name());
            let line = format!("[ui] mylist card id={} button={} focus={focus}", h.item.id, list.map_or("none", |b| b.name()));
            self.layout("mylist-card", line);
        }
        let b = hit?;
        // 我的清單 keeps the card open: its button shows the new state.
        if b != home::CardHit::MyList {
            self.close_card("click", now);
        }
        Some((h.service, h.item, b))
    }

    /// The card is fully open (its buttons take `Tab` and `Enter`).
    fn card_full(&self) -> bool {
        self.hover.as_ref().is_some_and(|h| h.full) && self.model.page() == PageKind::Home
    }

    /// `Tab` (`back`: Shift+`Tab`) on the fully open card: the keyboard focus goes to its next
    /// button (REQ-UX-051).
    fn card_tab(&mut self, back: bool, now: Instant) {
        let Some(h) = self.hover.as_ref() else { return };
        let list = self.model.list_button(&key(h.service, &h.item.id)).is_some();
        self.card_focus = home::card_tab(&home::card_buttons(list), self.card_focus, back);
        let line = format!("card focus id={} button={}", h.item.id, self.card_focus.map_or("-", |b| b.name()));
        self.model.log(now, line);
    }

    /// `Enter` on the focused button of the open card: as a click on it.
    fn card_enter(&mut self, now: Instant) {
        let (Some(h), Some(b)) = (self.hover.clone(), self.card_focus) else { return };
        if b != home::CardHit::MyList {
            self.close_card("enter", now);
        }
        self.model.card_press(h.service, h.item, b, now);
    }

    /// Close the card (and forget the tile under the mouse). `via`: `leave`, `page`, `click`,
    /// `enter`.
    fn close_card(&mut self, via: &str, now: Instant) {
        self.card_focus = None;
        if let Some(h) = self.hover.take()
            && h.open.is_some()
        {
            self.model.log(now, format!("card close row={} col={} id={} via={via}", h.row, h.col, h.item.id));
        }
        self.card_rect = None;
    }

    /// The mouse pointer on the browse pages (REQ-UX-065): a hand on what takes a click, the
    /// normal pointer elsewhere. "What takes a click" is the widget a click would go to (egui's
    /// hit test), except the layer and the panel of the details page (they only take the
    /// clicks around and between its buttons). A widget that set its own pointer (the text
    /// field) keeps it. `NFVIEW_UI_LAYOUT=1`: one line `[ui] cursor <pointer|default>` when it
    /// changes.
    fn cursor(&mut self) {
        let hand = self.ctx.viewport(|v| v.hits.click.as_ref().is_some_and(|w| w.enabled && !details::no_hand(w.id)));
        let hand = hand && self.ctx.output(|o| o.cursor_icon) == egui::CursorIcon::Default;
        if hand {
            self.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if self.layout_log && self.hand != hand {
            eprintln!("[ui] cursor {}", if hand { "pointer" } else { "default" });
        }
        self.hand = hand;
    }

    /// The re-login screen (M5) over `area`, and the login data file check while it is open.
    fn relogin_screen(&mut self, ui: &mut egui::Ui, area: Rect, now: Instant) {
        let want = self.model.relogin.as_ref().map(|r| r.service);
        if self.watch.as_ref().map(|w| w.service) != want {
            self.watch = None;
            if let Some((s, a)) = want.and_then(|s| Some((s, self.auth.get(&s)?))) {
                let ctx = self.ctx.clone();
                self.watch = Some(Watch::start(s, a.file.clone(), browse_relogin::CHECK_EVERY, Arc::new(move || ctx.request_repaint())));
                self.model.log(now, format!("relogin watch service={} every_s={}", s.name(), browse_relogin::CHECK_EVERY.as_secs()));
            }
        }
        let checking = self.model.relogin.as_ref().is_some_and(|r| r.checking);
        if !checking && self.watch.as_ref().is_some_and(|w| w.take_changed()) {
            self.model.relogin_check("mtime", now);
        }
        let Some(r) = &self.model.relogin else { return };
        match browse_relogin::draw(ui, area, r.service, &r.status) {
            browse_relogin::Action::Check => self.model.relogin_check("button", now),
            browse_relogin::Action::Cancel => self.model.relogin_cancel(now),
            browse_relogin::Action::None => {}
        }
    }

    fn draw_home(&mut self, ui: &mut egui::Ui, area: Rect, now: Instant) {
        self.flick.area = None;
        self.flick.rows.clear();
        if self.model.home.sections.is_empty() {
            // Every service removed (REQ-MSV-053): a message and the add button, no error.
            if svcset::draw_empty(ui, area) {
                self.open_set(None, now);
            }
            return;
        }
        let h = &mut self.model.home;
        h.view_h = area.height();
        // 16:9 cards from the band table, the next one partly in view at the right end
        // (REQ-STY-003, REQ-UX-063). The page is as wide as the window.
        let win_w = area.width();
        let band = crate::theme::home::band_style(win_w);
        let (tile, vis) = home::card_size(win_w);
        let (gap, edge) = (crate::theme::home::CARD_GAP, band.left);
        h.vis_cols = vis;
        h.row_h = crate::theme::home::row_h(win_w);
        let row_h = h.row_h;
        let mut titles = Vec::new();
        let mut bars = Vec::new();
        let mut focus_ring = None;
        let mut row_tops = Vec::new();
        // A card opens only for the mouse on the home rows of this page (REQ-UX-004), not while
        // a drag or fling moves them (UX-FLICK-SCROLL).
        let hover_ok = ui.is_enabled() && self.model.page() != PageKind::Search && self.model.nav.menu.is_none() && matches!(self.mode, Mode::Browse) && !self.flicking() && !self.ctxmenu.is_open();
        // Drags start on this area, sideways on a row's cards (UX-FLICK-SCROLL).
        self.flick.area = Some(area);
        self.flick.step = tile.x + gap;
        let mut under = None;
        // The window size or the page may have changed: keep the page position in range.
        self.model.scroll_to(self.model.home.scroll);
        // Drawn at the animated position (UX-SMOOTH-SCROLL); a target changed in this frame
        // outside the input (the range kept above) jumps.
        self.scroll.page.follow(self.model.home.scroll);
        let scroll = self.scroll.page.pos(now);
        if self.layout_log
            && let Some(f) = self.scroll.page.frame(now)
        {
            eprintln!("{}", crate::browse_scroll::log_line("page", f, 1.0));
        }
        let lines = home_lines_at(&self.model, area.top(), scroll);
        // Lines partly scrolled out of the area are cut at its edges (also their buttons).
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.intersect(area));
        let mut pressed = None;
        // The billboard (UX-HOME) is above the first section and scrolls with the page.
        if scroll < home::BILLBOARD_H
            && let Some((service, bb)) = self.model.home.head.shown()
        {
            let r = Rect::from_min_size(Pos2::new(area.left(), area.top() - scroll), Vec2::new(area.width(), home::BILLBOARD_H));
            let tex = bb.backdrop.as_ref().and_then(|img| self.art.texture(ui.ctx(), &key(service, &bb.item.id), img));
            let focus = match self.model.home.head.focus {
                Some(Focus::Billboard(b)) => Some(b),
                _ => None,
            };
            pressed = home::draw_billboard(ui, area, r, bb, tex, focus);
        }
        let mut clicked = None;
        let mut retry = false;
        let mut relogin = None;
        let mut switch = None;
        let mut remove = None;
        let mut arrow = None;
        let empty = empty_text(self.model.nav.tab);
        let h = &self.model.home;
        for (line, y) in lines {
            if y > area.bottom() {
                break;
            }
            let p = ui.painter_at(area);
            match line {
                Line::Title(si) => {
                    // Plain text in the normal text colour (REQ-MSV-004, 062).
                    let service = h.sections[si].service;
                    let r = p.text(Pos2::new(area.left() + edge, y + SECTION_H / 2.0), Align2::LEFT_CENTER, service.label(), FontId::proportional(FONT_SECTION_TITLE), Color32::WHITE);
                    // The switch entry of this service (REQ-PRF-013): its own menu.
                    let mut x = r.right() + 16.0;
                    if self.profiles.supported(service) {
                        let name = self.profiles.current_name(service).unwrap_or("未選擇");
                        let b = Rect::from_min_size(Pos2::new(x, y + 4.0), Vec2::new(PROFILE_BUTTON_W, SECTION_H - 8.0));
                        if ui.put(b, egui::Button::new(format!("設定檔：{name}　切換"))).clicked() {
                            switch = Some(service);
                        }
                        x = b.right() + 12.0;
                    }
                    // M6: next to the profile entry.
                    let rb = svcset::remove_button(ui, x, y + 4.0, SECTION_H - 8.0);
                    if rb.clicked() {
                        remove = Some(service);
                    }
                    let note_x = rb.rect.right() + 16.0;
                    // Expired with a cache (REQ-MSV-040): the notice and the cache fetch time.
                    if let Some(Expired { fetched: Some(t) }) = h.sections[si].expired {
                        let note = format!("登入已失效　目錄取得時間 {}　按 Enter 或 L 重新登入", catalog_cache::local_text(t));
                        p.text(Pos2::new(note_x, y + SECTION_H / 2.0), Align2::LEFT_CENTER, note, FontId::proportional(FONT_SECTION_NOTE), DIM);
                    }
                }
                Line::Status(si) => {
                    let r = Rect::from_min_size(Pos2::new(area.left(), y), Vec2::new(area.width(), SECTION_BOX_H));
                    // Loading and empty: one line under the title, so it shows even when only
                    // the top of the box is in view.
                    let line = |msg: &str| {
                        p.text(Pos2::new(area.left() + edge, y + 20.0), Align2::LEFT_CENTER, msg, FontId::proportional(FONT_SECTION_STATUS), DIM);
                    };
                    let sec = &h.sections[si];
                    if sec.expired.is_some() {
                        // Expired without a cache: the login prompt and the button only.
                        line(&format!("請重新登入 {}", sec.service.label()));
                        let b = Rect::from_min_size(Pos2::new(area.left() + edge, y + 44.0), RELOGIN_BUTTON);
                        if ui.put(b, egui::Button::new(egui::RichText::new("重新登入（L）").size(FONT_RELOGIN_BUTTON))).clicked() {
                            relogin = Some(sec.service);
                        }
                        continue;
                    }
                    match &sec.load {
                        Load::Loading => line("載入中…"),
                        Load::Failed(m) => {
                            let m = m.clone();
                            if error_box(ui, r, &m) {
                                retry = true;
                            }
                        }
                        Load::Ready => line(empty),
                    }
                }
                Line::Row(ri) => {
                    let rs = &h.rows[ri];
                    // The row title (REQ-STY-003): at L, centred in its line, `ROW_TITLE_GAP` above the cards.
                    let tr = p.text(Pos2::new(area.left() + edge, y + band.row_title_h / 2.0), Align2::LEFT_CENTER, &rs.row.name, FontId::proportional(band.font_row), Color32::WHITE);
                    titles.push(format!("{ri}@{:.0},{:.0},{:.0}", tr.left(), tr.top(), tr.height()));
                    // The row count is test information: only with `NFVIEW_UI_LAYOUT=1` (REQ-UX-066).
                    if self.layout_log {
                        p.text(Pos2::new(area.right() - edge, y + band.row_title_h / 2.0), Align2::RIGHT_CENTER, format!("#{}  {}/{}", rs.row.rank, rs.row.items.len(), rs.row.length), FontId::proportional(FONT_ROW_COUNT), DIM);
                    }
                    let ty = y + band.row_title_h + crate::theme::home::ROW_TITLE_GAP;
                    row_tops.push(format!("{ri}@{ty:.0}"));
                    let cw = rs.row.context == CONTINUE;
                    // The animated first column (UX-SMOOTH-SCROLL): from its whole part on, the
                    // first card moved left by the rest (cut at the page edge).
                    let step = tile.x + gap;
                    let c = match self.scroll.rows.get_mut(ri) {
                        Some(a) => {
                            a.follow(rs.left as f32);
                            if self.layout_log
                                && let Some(f) = a.frame(now)
                            {
                                eprintln!("{}", crate::browse_scroll::log_line(&format!("row={ri}"), f, step));
                            }
                            a.pos(now).max(0.0)
                        }
                        None => rs.left as f32,
                    };
                    let first = c.floor() as usize;
                    let mut x = area.left() + edge - (c - first as f32) * step;
                    for ci in first..rs.row.items.len() {
                        if x > area.right() {
                            break;
                        }
                        let r = Rect::from_min_size(Pos2::new(x, ty), tile);
                        let focused = h.head.focus.is_none() && ri == h.focus && ci == rs.col;
                        let t = &rs.row.items[ci];
                        let bar = self.model.card_progress(rs.service, t, cw, false).0.map(|w| w.0);
                        if let Some(f) = bar.filter(|_| self.layout_log && r.right() <= area.right()) {
                            let b = home::progress_rect(r);
                            bars.push(format!("{ri}:{ci}@{:.1},{:.1},{:.1},{:.1}:{:.1}:{f:.3}", b.left(), b.top(), b.width(), b.height(), b.width() * f.clamp(0.0, 1.0)));
                        }
                        if focused {
                            focus_ring = Some(r);
                        }
                        let resp = Self::tile(&mut self.art, ui, area, r, rs.service, t, bar, focused, Some(band.radius_card), egui::Id::unique(("tile", ri, ci)));
                        if resp.clicked() {
                            clicked = Some((ri, ci));
                        }
                        // The right-click menu of the card (REQ-UX-074); not a click.
                        let target = || CtxTarget::Card { service: rs.service, item: t.clone(), at: CardAt::Home(ri, ci) };
                        if ui.is_enabled()
                            && resp.secondary_clicked()
                            && let Some(p) = resp.interact_pointer_pos()
                        {
                            self.ctx_right = Some((target(), p));
                        }
                        if focused && ui.is_enabled() && area.intersects(r) {
                            self.ctx_focus = Some((target(), r.intersect(area)));
                        }
                        if hover_ok && resp.hovered() {
                            under = Some(home::Hover { row: ri, col: ci, service: rs.service, item: t.clone(), cw, tile: r, since: now, open: None, full: false });
                        }
                        if let Some(n) = home::rank_of(&rs.row.context, ci) {
                            home::draw_rank(&p, r, n);
                        }
                        x += step;
                    }
                    // A next page on its way shows nothing at the row end (REQ-BRW-013).
                    if x <= area.right() && rs.failed && !rs.loading {
                        let r = Rect::from_min_size(Pos2::new(x, ty), tile);
                        p.rect_filled(r, band.radius_card, ROW_PLACEHOLDER_BG);
                        p.text(r.center(), Align2::CENTER_CENTER, "載入失敗，按 → 重試", FontId::proportional(FONT_ROW_PLACEHOLDER), DIM);
                    }
                    // Row arrows (UX-HOME, REQ-UX-003), after the tiles so they take the click.
                    let row = Rect::from_min_max(Pos2::new(area.left(), y), Pos2::new(area.right(), y + row_h)).intersect(area);
                    let band = Rect::from_min_size(Pos2::new(area.left(), ty), Vec2::new(area.width(), tile.y));
                    self.flick.rows.push((ri, band.intersect(area)));
                    let vis = h.vis_cols.max(1);
                    // The right arrow also shows at the last loaded card while the service has
                    // more (REQ-BRW-013).
                    let (can_l, can_r) = (rs.left > 0, rs.left + vis < rs.row.items.len() || (rs.next.is_some() && !rs.failed));
                    if let Some(right) = home::row_arrows(ui, row, band, can_l, can_r, egui::Id::unique(("row-arrow", ri))) {
                        arrow = Some((ri, right));
                    }
                }
            }
        }
        ui.set_clip_rect(clip);
        if self.layout_log {
            // Tile size, and the top of the tiles of each row in view (for `hover=` and `tap=`).
            // Then the band values (REQ-STY-003), the row titles (x, y, height) and the progress
            // bars of the cards in view (REQ-STY-004).
            let peek = (win_w - edge - vis as f32 * (tile.x + gap)) / tile.x;
            let x0 = area.left() + edge;
            let line = format!(
                "[ui] layout home tile={:.1}x{:.1} ratio={:.3} cols={vis} peek={peek:.2} x0={x0:.0} step={:.1} rows={} band={} radius={:.0} gap={gap:.0} row_gap={:.0} title_gap={:.0} title_font={:.0} titles={}",
                tile.x,
                tile.y,
                tile.x / tile.y,
                tile.x + gap,
                row_tops.join(","),
                band.band,
                band.radius_card,
                crate::theme::home::ROW_GAP,
                crate::theme::home::ROW_TITLE_GAP,
                band.font_row,
                titles.join(",")
            );
            self.layout("home", line);
            let c = |c: Color32| rgba(c);
            self.layout("progress", format!("[ui] layout progress track={} watched={} bars={}", c(crate::theme::home::TRACK), c(crate::theme::home::WATCHED), if bars.is_empty() { "-".to_string() } else { bars.join(",") }));
            let f = focus_ring.map_or("-".to_string(), |r| format!("{:.0},{:.0},{:.0},{:.0} ring={:.0}:{} radius={:.0}", r.left(), r.top(), r.width(), r.height(), crate::theme::home::FOCUS_W, c(crate::theme::home::FOCUS), band.radius_card));
            self.layout("focus-tile", format!("[ui] layout focus tile={f}"));
        }
        let mut card = self.hover_card(ui.ctx(), area, under, hover_ok, now);
        if self.flick.no_click {
            // A drag ended, or the press stopped a fling: no click (REQ-UX-069).
            (clicked, pressed, arrow, card) = (None, None, None, None);
        }
        if let Some(b) = pressed {
            self.model.billboard_press(b, now);
        }
        if let Some((service, item, b)) = card {
            self.model.card_press(service, item, b, now);
        }
        if let Some((ri, right)) = arrow {
            self.model.row_page(ri, right, now);
            // One page moves in `PAGE` (UX-SMOOTH-SCROLL).
            if let (Some(a), Some(r)) = (self.scroll.rows.get_mut(ri), self.model.home.rows.get(ri)) {
                a.scroll_to(r.left as f32, crate::theme::scroll::PAGE, now);
            }
        }
        if retry {
            self.model.retry("click", now);
        }
        if let Some(s) = relogin {
            self.model.open_relogin(s, None, now);
        }
        if let Some((r, c)) = clicked {
            self.model.click_home(r, c, now);
        }
        if switch.is_some() {
            self.open_profiles(switch);
        }
        if remove.is_some() {
            self.open_set(remove, now);
        }
    }

    /// Returns whether the text field has the keyboard focus.
    fn draw_search(&mut self, ui: &mut egui::Ui, area: Rect, now: Instant) -> bool {
        let field = Rect::from_min_size(Pos2::new(area.left() + MARGIN, area.top() + 16.0), Vec2::new((area.width() - 2.0 * MARGIN).min(SEARCH_FIELD_MAX_W), SEARCH_FIELD_H));
        let mut text = self.model.search.text.clone();
        let resp = ui.put(field, egui::TextEdit::singleline(&mut text).hint_text("輸入片名（中文或英文）").font(FontId::proportional(FONT_SEARCH_FIELD)));
        if resp.changed() {
            self.model.search_edit(text, now);
        }
        // Under the details page (a disabled `ui`), the field keeps the focus it had.
        match self.model.search.focus {
            None if ui.is_enabled() && !resp.has_focus() => resp.request_focus(),
            Some(_) if ui.is_enabled() && resp.has_focus() => resp.surrender_focus(),
            _ => {}
        }
        let res = Rect::from_min_max(Pos2::new(area.left(), field.bottom() + 16.0), area.max);
        let s = &mut self.model.search;
        s.cols = (((res.width() - 2.0 * MARGIN + GAP) / (TILE_W + GAP)) as usize).max(1);
        if s.groups.is_empty() {
            status(ui, res, "輸入文字後自動搜尋");
            return resp.has_focus();
        }
        // Scroll on until the focused row fits (lines have different heights).
        let y0 = res.top() + 8.0;
        if let Some((g, i)) = s.focus {
            let target = SLine::Row(g, i / s.cols);
            if let Some(ti) = search_all(s).iter().position(|l| *l == target) {
                s.top = s.top.min(ti);
                while s.top < ti && search_lines(s, y0).iter().find(|(l, _)| *l == target).is_some_and(|&(_, y)| y + SEARCH_ROW_H > res.bottom()) {
                    s.top += 1;
                }
            }
        }
        let (mut open, mut retry) = (None, false);
        let s = &self.model.search;
        let left = res.left() + MARGIN;
        for (line, y) in search_lines(s, y0) {
            if y > res.bottom() {
                break;
            }
            let p = ui.painter_at(res);
            match line {
                SLine::Title(g) => {
                    // Plain text in the normal text colour, like a home section (REQ-MSV-012, 062).
                    p.text(Pos2::new(left, y + SECTION_H / 2.0), Align2::LEFT_CENTER, s.groups[g].service.label(), FontId::proportional(FONT_SEARCH_GROUP_TITLE), Color32::WHITE);
                }
                SLine::Status(g) => {
                    let grp = &s.groups[g];
                    let cy = y + SEARCH_STATUS_H / 2.0 - 4.0;
                    match &grp.load {
                        Load::Loading => {
                            p.text(Pos2::new(left, cy), Align2::LEFT_CENTER, "搜尋中…", FontId::proportional(FONT_SEARCH_STATUS), DIM);
                        }
                        Load::Ready => {
                            p.text(Pos2::new(left, cy), Align2::LEFT_CENTER, "沒有結果", FontId::proportional(FONT_SEARCH_STATUS), DIM);
                        }
                        Load::Failed(m) => {
                            // REQ-MSV-011: name the failed service; F5 or the button retries.
                            let msg = format!("{} 搜尋失敗（{m}）。按 F5 重試。", grp.service.label());
                            let r = p.text(Pos2::new(left, cy), Align2::LEFT_CENTER, msg, FontId::proportional(FONT_SEARCH_STATUS), Color32::WHITE);
                            let b = Rect::from_min_size(Pos2::new(r.right() + 16.0, cy - 16.0), Vec2::new(80.0, 32.0));
                            if ui.put(b, egui::Button::new("重試")).clicked() {
                                retry = true;
                            }
                        }
                    }
                }
                SLine::Row(g, r) => {
                    let grp = &s.groups[g];
                    for i in r * s.cols..((r + 1) * s.cols).min(grp.results.len()) {
                        let t = Rect::from_min_size(Pos2::new(left + (i % s.cols) as f32 * (TILE_W + GAP), y), Vec2::new(TILE_W, TILE_H));
                        let focused = s.focus == Some((g, i));
                        let resp = Self::tile(&mut self.art, ui, res, t, grp.service, &grp.results[i], progress(&grp.results[i]), focused, None, egui::Id::unique(("result", g, i)));
                        if resp.clicked() {
                            open = Some((g, i));
                        }
                        // The right-click menu of the result (REQ-UX-074); not a click.
                        let target = || CtxTarget::Card { service: grp.service, item: grp.results[i].clone(), at: CardAt::Search(g, i) };
                        if ui.is_enabled()
                            && resp.secondary_clicked()
                            && let Some(p) = resp.interact_pointer_pos()
                        {
                            self.ctx_right = Some((target(), p));
                        }
                        if focused && ui.is_enabled() && res.intersects(t) {
                            self.ctx_focus = Some((target(), t.intersect(res)));
                        }
                    }
                }
            }
        }
        if retry {
            self.model.retry("click", now);
        }
        if let Some(f) = open {
            self.open_result(f, now);
        }
        resp.has_focus()
    }

    /// A click on search result `f`: focus it and open its details.
    fn open_result(&mut self, f: (usize, usize), now: Instant) {
        self.model.search.focus = Some(f);
        if let Some((service, t)) = self.model.search.result(f) {
            self.model.open_details(service, t, now);
        }
    }

    /// A right-click menu may open: the page of the browse window, nothing over it
    /// (REQ-UX-073: not under the profile menu, the service screens, the re-login screen, the
    /// 瀏覽 menu, the next-episode transition, a start or the player).
    fn menu_ok(&self) -> bool {
        matches!(self.mode, Mode::Browse)
            && self.flow.transit.is_none()
            && self.profiles.menu.is_none()
            && self.set.dialog.is_none()
            && self.model.relogin.is_none()
            && self.model.nav.menu.is_none()
    }

    /// The items of the menu of `t` (REQ-UX-074, 075): each one an existing function.
    /// `mylist` only when the service can change my list, its text by the current state.
    fn context_items(&self, t: &CtxTarget) -> Vec<crate::context_menu::Item> {
        use crate::context_menu::Item;
        match t {
            CtxTarget::Card { service, item, .. } => {
                let mut v = vec![Item::new("play", "播放"), Item::new("details", "詳細資料")];
                // The REQ-UX-074 (c) texts: the remove text names the list (the button says
                // only 移除 next to the list icon).
                if let Some(b) = self.model.list_button(&key(*service, &item.id)) {
                    v.push(Item::new("mylist", if b.in_list { "從我的清單移除" } else { home::LIST_ADD }));
                }
                v
            }
            CtxTarget::Episode(_) => vec![Item::new("play", "播放這一集")],
        }
    }

    /// The right-click menu after the page was drawn: open it on a right click or on the menu
    /// key, draw it, run the item clicked (UX-CONTEXT-MENU-BROWSE).
    fn context_frame(&mut self, screen: Rect, now: Instant) {
        let ok = self.menu_ok();
        if let Some((t, p)) = self.ctx_right.take().filter(|_| ok) {
            let items = self.context_items(&t);
            let at = if matches!(t, CtxTarget::Episode(_)) { "episode" } else { "card" };
            self.ctxmenu.open(&self.ctx, at, items, p, screen, false, t);
        }
        if self.ctxmenu.take_key_open()
            && ok
            && let Some((t, r)) = self.ctx_focus.take()
        {
            let items = self.context_items(&t);
            let at = if matches!(t, CtxTarget::Episode(_)) { "episode" } else { "card" };
            self.ctxmenu.open(&self.ctx, at, items, r.min, screen, true, t);
        }
        if let Some((t, code)) = self.ctxmenu.draw(&self.ctx) {
            self.context_pick(t, code, now);
        }
        self.ctxmenu.end_frame(&self.ctx);
    }

    /// Run item `code` of the menu of `t`: the same function as its existing button or key.
    fn context_pick(&mut self, t: CtxTarget, code: &str, now: Instant) {
        match (t, code) {
            // The play and 我的清單 buttons of the open card (REQ-UX-004, 007).
            (CtxTarget::Card { service, item, .. }, "play") => self.model.card_press(service, item, home::CardHit::Play, now),
            (CtxTarget::Card { service, item, .. }, "mylist") => self.model.card_press(service, item, home::CardHit::MyList, now),
            // A click on the card (REQ-BRW-020); the same title when the row changed since.
            (CtxTarget::Card { service, item, at }, "details") => {
                let same = match at {
                    CardAt::Home(r, c) => self.model.home.rows.get(r).and_then(|x| x.row.items.get(c)).is_some_and(|x| x.id == item.id),
                    CardAt::Search(g, i) => self.model.search.result((g, i)).is_some_and(|(_, x)| x.id == item.id),
                };
                match at {
                    CardAt::Home(r, c) if same => self.model.click_home(r, c, now),
                    CardAt::Search(g, i) if same => self.open_result((g, i), now),
                    _ => self.model.open_details(service, item, now),
                }
            }
            // A click on the episode (REQ-BRW-022).
            (CtxTarget::Episode(i), "play") => self.model.request_play(Some(i), now),
            _ => {}
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if matches!(self.mode, Mode::Playing(_)) { ui::CLEAR } else { BG.to_normalized_gamma_f32() }
    }

    /// The window closes (Ctrl-C, `Q`, or the window manager): no engine may be left running.
    fn on_exit(&mut self) {
        let now = Instant::now();
        self.cancel_start("exit", now);
        self.end_play("exit");
        self.join_pending();
    }

    /// `tap=` input (`run_script`): one group per frame, ahead of the frame's own input.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.profiles.pin_open() {
            profile::strip_text(&mut raw.events);
        }
        if let Some(group) = self.inject.pop_front() {
            raw.events.extend(group);
            ctx.request_repaint();
        }
        // The right-click menu: presses outside it, the window focus, the wheel.
        self.ctxmenu.raw_input(&mut raw.events);
        // The player's right-click menu (UX-CONTEXT-MENU-PLAYER); no menu open: no change.
        if let Mode::Playing(p) = &mut self.mode {
            p.player.raw_input(raw);
        }
        // `Tab` on the details page and an open card moves the app's focus (UX-MYLIST): egui
        // does not see it, so it puts no focus of its own on a widget. Not under the
        // right-click menu (it takes all keys).
        if matches!(self.mode, Mode::Browse) && self.flow.transit.is_none() && !self.ctxmenu.is_open() && (self.model.page() == PageKind::Details || self.card_full()) {
            raw.events.retain(|e| match e {
                Event::Key { key: Key::Tab, pressed, modifiers, .. } if !modifiers.ctrl && !modifiers.alt && !modifiers.command => {
                    if *pressed {
                        self.tabs.push(modifiers.shift);
                    }
                    false
                }
                _ => true,
            });
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        crate::theme::log_window_inner(ui.ctx());
        let mut now = Instant::now();
        for d in self.loader.poll() {
            self.model.apply(d, now);
        }
        self.run_script(now);
        self.poll_start(frame.wgpu_render_state(), now);
        // X11 restore after fullscreen (B3-PLAY review N1). It goes on while a retry starts and
        // after it (G7-RETRY review N2): the player itself is not in fullscreen then.
        if let Some(r) = &mut self.restore
            && !r.poll(&self.ctx, now)
        {
            self.restore = None;
        }
        if let Mode::Playing(p) = &mut self.mode {
            match p.player.update(ui, frame) {
                ui::PlayerState::Running => {
                    self.flush();
                    if let Some((t, _)) = self.script.front() {
                        self.ctx.request_repaint_after((self.t0 + *t).saturating_duration_since(now));
                    }
                    return;
                }
                ui::PlayerState::Closed(via) => {
                    self.end_play(via);
                    // The engine finish took a while: the next start (UX-NEXT) logs after it.
                    now = Instant::now();
                }
                ui::PlayerState::Retry => self.retry_play(now),
            }
        }
        self.check_interrupt(now);
        self.sync_profiles(now);
        if let Some(e) = self.model.next_failed.take()
            && self.flow.transit.is_some()
        {
            self.transit_fail(format!("下一季的集數沒有載入（{e}）"), now);
        }
        // The right-click menu takes the keys first (REQ-UX-073).
        let can = self.menu_ok();
        if !can {
            self.ctxmenu.close(crate::context_menu::Reason::Focus);
        }
        if let Some((t, code)) = self.ctxmenu.keys(&self.ctx, can) {
            self.context_pick(t, code, now);
        }
        self.ctx_right = None;
        self.ctx_focus = None;
        self.scrolled_input(now);

        self.art.frame += 1;
        self.art.loading = 0;
        self.art.shown = 0;
        self.card_frame = false;
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, BG);
        let bar = Rect::from_min_max(full.min, Pos2::new(full.right(), full.top() + TOP_BAR));
        let area = Rect::from_min_max(Pos2::new(full.left(), bar.bottom()), full.max);
        let transit = self.flow.transit.is_some();
        if transit {
            // Instead of the page: no details page, no episode list (REQ-UX-035).
            self.transit_frame(ui, full, now);
        } else if self.profiles.menu.is_some() {
            // The full-screen profile menu (REQ-UX-040) instead of the page.
            let art = &mut self.art;
            let mut avatar = |ctx: &egui::Context, service: ServiceId, p: &Profile| {
                let url = p.avatar.as_ref()?;
                // Picture key from the URL hash: no profile id in the poster cache names.
                let key = TitleKey::new(service, format!("avatar-{}", crate::catalog::profile_hash(url)));
                art.texture(ctx, &key, &Image { url: url.clone(), width: 320, height: 320 })
            };
            if let Some(c) = profile::draw(ui, full, &mut self.profiles, &mut avatar) {
                profile::click(&mut self.profiles, c);
            }
            self.sync_profiles(now);
        } else if self.set.dialog.is_some() {
            // The remove and add screens (M6), full screen like the profile menu.
            if let Some(c) = svcset::draw(ui, full, &self.set) {
                let c = self.set.click(c);
                self.apply_change(c, now);
            }
        } else {
            let relogin = self.model.relogin.is_some();
            // The details page is a panel over the page it was opened from (REQ-UX-010): that
            // page is drawn first, as it is, and takes no input.
            let page = self.model.page();
            let under = match page {
                PageKind::Details => self.model.stack.iter().rev().nth(1).copied().unwrap_or(PageKind::Home),
                p => p,
            };
            ui.scope(|ui| {
                // Under the re-login screen the page takes no clicks.
                if relogin {
                    ui.disable();
                }
                self.top_bar(ui, bar, now);
                ui.scope(|ui| {
                    if page == PageKind::Details {
                        ui.disable();
                    }
                    match under {
                        PageKind::Search => {
                            self.draw_search(ui, area, now);
                        }
                        _ => self.draw_home(ui, area, now),
                    }
                });
                if page == PageKind::Details {
                    // Page draws for the next-episode transition log (REQ-UX-035).
                    self.flow.draws.0 += 1;
                    if self.model.details.as_ref().is_some_and(|d| d.item.kind == Kind::Show && d.ep_load == Some(Load::Ready)) {
                        self.flow.draws.1 += 1;
                    }
                    let art = &mut self.art;
                    let mut tex = |ctx: &egui::Context, k: &TitleKey, img: &Image| art.texture(ctx, k, img);
                    // The episode list at its animated line (UX-SMOOTH-SCROLL), in `EP_H` points.
                    let ep = self.model.details.as_ref().map_or(0.0, |d| d.ep_top as f32);
                    self.scroll.ep.follow(ep);
                    if self.layout_log
                        && let Some(f) = self.scroll.ep.frame(now)
                    {
                        eprintln!("{}", crate::browse_scroll::log_line("details", f, crate::theme::detail::EP_H));
                    }
                    let mut drag = details::EpDrag { clicks: !self.flick.no_click, ..Default::default() };
                    let list = details::draw_details(ui, area, &mut self.model, &mut tex, self.scroll.ep.pos(now), &mut drag, now);
                    self.flick.ep = drag.list;
                    if let Some((i, p)) = drag.right {
                        self.ctx_right = Some((CtxTarget::Episode(i), p));
                    }
                    if let Some((i, r)) = drag.focus {
                        self.ctx_focus = Some((CtxTarget::Episode(i), r));
                    }
                    if self.layout_log
                        && let (Some(l), Some(d)) = (list, self.model.details.as_ref())
                    {
                        // The 我的清單 button (UX-MYLIST): its state, the keyboard focus, its place.
                        let r = l.rect;
                        let line = format!("[ui] mylist details id={} button={} focus={} rect={:.0},{:.0},{:.0},{:.0}", d.key.id, l.button.name(), if l.focused { "mylist" } else { "play" }, r.left(), r.top(), r.width(), r.height());
                        self.layout("mylist-details", line);
                    }
                }
            });
            self.sync_profiles(now);
        }
        if !transit {
            self.relogin_screen(ui, full, now);
        }
        self.context_frame(full, now);
        if !self.card_frame {
            self.close_card("page", now);
        }
        self.cursor();
        // Enter or a click on this page asked to play (or the next episode, in the transition).
        if let Some(req) = self.model.play.take()
            && matches!(self.mode, Mode::Browse)
            && !interrupt::interrupted()
        {
            self.unattended = std::mem::take(&mut self.model.play_unattended);
            if let Some(t) = self.flow.transit.as_mut() {
                t.label = self.model.bar_title(&req).text();
                t.req = Some(req.clone());
            }
            self.start_play(req, now);
        }
        if matches!(self.mode, Mode::Starting(_) | Mode::Waiting(_)) && self.flow.transit.is_none() {
            let r = Rect::from_center_size(area.center(), STARTING_BOX);
            ui.painter().rect_filled(r, RADIUS_STARTING, STARTING_BG);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, "準備播放…\nEsc：取消", FontId::proportional(FONT_STARTING), Color32::WHITE);
        }
        if let Some((msg, at)) = &self.model.notice {
            if transit {
                // Shown on the page after the transition.
            } else if now - *at < NOTICE_FOR {
                let p = ui.painter();
                let g = p.layout(msg.clone(), FontId::proportional(FONT_NOTICE), Color32::WHITE, area.width() * 0.8);
                let r = Rect::from_center_size(Pos2::new(area.center().x, area.bottom() - 48.0), g.size() + Vec2::new(32.0, 20.0));
                p.rect_filled(r, RADIUS_NOTICE, NOTICE_BG);
                p.galley(r.min + Vec2::new(16.0, 10.0), g, Color32::WHITE);
            } else {
                self.model.notice = None;
            }
        }
        // Visible poster state changes (evidence for REQ-BRW-040).
        let (loading, shown) = (self.art.loading, self.art.shown);
        if loading > 0 && self.art.was_loading == 0 {
            self.model.log(now, format!("posters loading visible={shown} loading={loading}"));
        } else if loading == 0 && self.art.was_loading > 0 {
            self.model.log(now, format!("posters ready visible={shown}"));
        }
        self.art.was_loading = loading;
        self.art.end_frame();
        // A scroll animation runs: the next frame now; none once it ended (idle CPU).
        if self.scroll.settle(now) {
            self.ctx.request_repaint();
        }
        // Debounce after the text field ran this frame.
        let debounce = self.model.tick(now);
        self.flush();

        // Repaint plan: only timers that are waiting for something.
        let mut wait: Option<Duration> = debounce;
        let mut at = |d: Duration| wait = Some(wait.map_or(d, |w| w.min(d)));
        if loading > 0 {
            at(POSTER_POLL);
        }
        if let Some((t, _)) = self.script.front() {
            at((self.t0 + *t).saturating_duration_since(now));
        }
        if let Some((_, t)) = &self.model.notice {
            at((*t + NOTICE_FOR).saturating_duration_since(now));
        }
        // A profile list or start switch that may time out (`browse_profile::START_TIMEOUT`).
        if let Some(d) = self.profiles.deadline(now) {
            at(d);
        }
        // `is_finished` turns true only after the thread's last `wake()`: check again soon (review N5).
        if matches!(self.mode, Mode::Waiting(_)) {
            at(Duration::from_millis(50));
        }
        if let Some(w) = wait {
            self.ctx.request_repaint_after(w);
        }
    }
}

/// A key that closes the open 瀏覽 menu before it runs: all but the arrows, Enter and Esc.
fn closes_menu(k: Key) -> bool {
    !matches!(k, Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight | Key::Enter | Key::Escape)
}

/// Largest `wheel=` step count of one script action.
const WHEEL_MAX: i32 = 100;
/// Latest `NFVIEW_UI_SCRIPT` time (one day).
const SCRIPT_MAX_SECS: f64 = 86400.0;

/// Step count of `wheel=<n>`: an integer from -WHEEL_MAX to WHEEL_MAX.
fn wheel_arg(arg: &str) -> Option<i32> {
    arg.trim().parse::<i32>().ok().filter(|n| n.abs() <= WHEEL_MAX)
}

/// Position of `tap=<x>,<y>`: two finite numbers.
fn tap_arg(arg: &str) -> Option<Pos2> {
    let (x, y) = arg.split_once(',')?;
    let (x, y): (f32, f32) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
    (x.is_finite() && y.is_finite()).then(|| Pos2::new(x, y))
}

/// `pan=<start|end|cancel|dx,dy>`: a touchpad wheel event, its phase and delta (points; a
/// `dx,dy` is a `Move`, negative `dy`: the page down, egui's sign as for `wheel=`).
fn pan_arg(arg: &str) -> Option<(egui::TouchPhase, Vec2)> {
    match arg.trim() {
        "start" => Some((egui::TouchPhase::Start, Vec2::ZERO)),
        "end" => Some((egui::TouchPhase::End, Vec2::ZERO)),
        "cancel" => Some((egui::TouchPhase::Cancel, Vec2::ZERO)),
        a => tap_arg(a).map(|p| (egui::TouchPhase::Move, p.to_vec2())),
    }
}

/// Numbers of a script argument `a,b,...`: `min` to `max` finite numbers.
fn nums(arg: &str, min: usize, max: usize) -> Option<Vec<f32>> {
    let v: Vec<f32> = arg.split(',').map(|x| x.trim().parse::<f32>().ok().filter(|x| x.is_finite())).collect::<Option<_>>()?;
    (min..=max).contains(&v.len()).then_some(v)
}

/// Longest `drag=` or `swipe=` (ms), and most `swipe=` moves.
const GESTURE_MAX_MS: f32 = 10_000.0;
const SWIPE_MAX: f32 = 100.0;

/// The items of a `drag=` or `swipe=` at `t` (UX-FLICK-SCROLL); None: another action (kept as
/// it is), Some(None): bad.
/// - `drag=<x>,<y>,<dx>,<dy>,<ms>[,<hold ms>]`: press at `x`,`y`, move by `dx`,`dy` in `ms`
///   (one move per 10 ms), stay `hold` ms, release.
/// - `swipe=<dx>,<dy>,<n>,<ms>[,noend]`: touchpad `start`, `n` moves of `dx`,`dy` every `ms`, then
///   `end` `ms` after the last move (none with `noend`).
#[allow(clippy::option_option)]
fn expand(t: Duration, a: &str) -> Option<Option<Vec<(Duration, String)>>> {
    let at = |ms: f32| t + Duration::from_micros((ms.max(0.0) * 1000.0).round() as u64);
    if let Some(arg) = a.strip_prefix("drag=") {
        let Some(v) = nums(arg, 5, 6).filter(|v| (0.0..=GESTURE_MAX_MS).contains(&v[4]) && v.get(5).is_none_or(|h| (0.0..=GESTURE_MAX_MS).contains(h))) else { return Some(None) };
        let (x, y, dx, dy, ms, hold) = (v[0], v[1], v[2], v[3], v[4], v.get(5).copied().unwrap_or(0.0));
        let n = ((ms / 10.0).round() as usize).max(1);
        let mut out = vec![(t, format!("press={x},{y}"))];
        for k in 1..=n {
            let f = k as f32 / n as f32;
            out.push((at(ms * f), format!("move={:.1},{:.1}", x + dx * f, y + dy * f)));
        }
        out.push((at(ms + hold), format!("release={:.1},{:.1}", x + dx, y + dy)));
        return Some(Some(out));
    }
    if let Some(arg) = a.strip_prefix("swipe=") {
        let (arg, end) = match arg.strip_suffix(",noend") {
            Some(a) => (a, false),
            None => (arg, true),
        };
        let Some(v) = nums(arg, 4, 4).filter(|v| (1.0..=SWIPE_MAX).contains(&v[2]) && v[2].fract() == 0.0 && (0.0..=GESTURE_MAX_MS).contains(&v[3])) else { return Some(None) };
        let (dx, dy, n, ms) = (v[0], v[1], v[2] as usize, v[3]);
        let mut out = vec![(t, "pan=start".to_string())];
        out.extend((1..=n).map(|k| (at(ms * k as f32), format!("pan={dx},{dy}"))));
        if end {
            out.push((at(ms * (n + 1) as f32), "pan=end".to_string()));
        }
        return Some(Some(out));
    }
    None
}

/// The input of `tap=` (primary button) and `rtap=` (secondary, lead decision 121) at `pos`,
/// one group per frame: move there (so the widgets under the mouse are known, and the hidden
/// control bar shows), press, release.
fn click_events(pos: Pos2, button: egui::PointerButton) -> [Vec<Event>; 3] {
    let press = |pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
    [vec![Event::PointerMoved(pos)], vec![press(true)], vec![press(false)]]
}

/// The key of `key=<name>`: an egui key name or variant, any case; before it, modifiers
/// `shift+`, `ctrl+`, `alt+` (`key=shift+f10`, UX-CONTEXT-MENU-BROWSE).
fn key_arg(arg: &str) -> Option<(Key, Modifiers)> {
    let find = |n: &str| Key::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(n) || format!("{k:?}").eq_ignore_ascii_case(n));
    if let Some(k) = find(arg) {
        return Some((k, Modifiers::NONE));
    }
    let (mods, name) = arg.rsplit_once('+')?;
    let mut m = Modifiers::NONE;
    for x in mods.split('+') {
        match x.trim().to_ascii_lowercase().as_str() {
            "shift" => m.shift = true,
            "ctrl" => {
                m.ctrl = true;
                m.command = true;
            }
            "alt" => m.alt = true,
            _ => return None,
        }
    }
    Some((find(name.trim())?, m))
}

/// `NFVIEW_UI_SCRIPT`: `<secs>:<action>` items separated by `;`, time since the window opened
/// (same format as `ui.rs`). Actions:
/// - `key=<name>`: press a key (egui name or variant, any case: `down`, `arrowright`, `enter`,
///   `escape`, `slash`, `q`, `f5`).
/// - `text=<text>`: text input, as an IME commit or typed characters would give (`;` not allowed).
/// - `click=<row>,<col>`: click a home tile.
/// - `wheel=<n>`: `n` wheel notches (negative: down), -100 to 100.
/// - `hwheel=<n>`: `n` horizontal wheel notches (negative: right, egui's sign), -100 to 100.
/// - `key=<mod>+<name>`: the key with modifiers `shift`, `ctrl`, `alt` (`key=shift+f10`).
/// - `tap=<x>,<y>`: move the mouse to `x`,`y` (points, as in the `[ui] layout` line), then
///   press and release the primary button there, one frame each (for the playback screen).
/// - `rtap=<x>,<y>`: the same with the secondary button (right-click menu, lead decision 121).
/// - `window-focus=<on|off>`: the window gets or loses the keyboard focus.
/// - `hover=<x>,<y>`: move the mouse to `x`,`y` only (the row arrows show, UX-HOME).
/// - `size=<w>,<h>`: resize the window to `w` x `h` points (200 or more each), for the 瀏覽
///   menu of a narrow top bar (UX-NAV-BAR2). Not narrower than `home::bar_min_width`.
/// - `press=<x>,<y>`, `move=<x>,<y>`, `release=<x>,<y>`: the primary button down at `x`,`y`
///   (after a move there), the mouse to `x`,`y`, the button up (UX-FLICK-SCROLL).
/// - `drag=<x>,<y>,<dx>,<dy>,<ms>[,<hold ms>]`: press, moves and release at given times (`expand`).
/// - `pan=<start|end|cancel|dx,dy>`: one touchpad wheel event with its phase, `Point` units.
/// - `swipe=<dx>,<dy>,<n>,<ms>[,noend]`: a touchpad sequence (`expand`).
/// - `fullscreen=<on|off>`: the browse window full screen or back.
/// - `retry`: the retry button.
/// - `start-fail`: the next playback start fails (its error message), without opening the title.
/// - `start-delay=<secs>`: the next playback start waits this long first (a slow start).
/// - `shot=<file.png>`: save the next frame as PNG (program-internal, not a desktop capture).
///   Refused while a Netflix title plays (`App::screenshot`).
fn parse_script(s: &str) -> VecDeque<(Duration, String)> {
    let mut v: Vec<(Duration, String)> = s
        .split(';')
        .filter(|x| !x.trim().is_empty())
        .flat_map(|x| {
            let item = x
                .trim_start()
                .split_once(':')
                .and_then(|(t, a)| Some((t.trim().parse::<f64>().ok().filter(|t| *t <= SCRIPT_MAX_SECS)?, a)))
                .and_then(|(t, a)| Some((Duration::try_from_secs_f64(t).ok()?, a.to_string())))
                .filter(|(_, a)| a.strip_prefix("wheel=").or_else(|| a.strip_prefix("hwheel=")).is_none_or(|n| wheel_arg(n).is_some()))
                .and_then(|(t, a)| match expand(t, &a) {
                    None => Some(vec![(t, a)]),
                    Some(items) => items,
                });
            if item.is_none() {
                eprintln!("[browse] NFVIEW_UI_SCRIPT: bad item {x}");
            }
            item.unwrap_or_default()
        })
        .collect();
    v.sort_by_key(|(t, _)| *t);
    v.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-PLAY-063: the carried audio language goes first (the engine starts with `audio[0]`);
    /// the other tracks keep their order. No match: the source order stays (default first).
    #[test]
    fn carry_audio_first() {
        use crate::player_next::{AudioKind, AudioPick, Carry, SubPick};
        let src = |langs: &[&str]| -> Vec<nfsource::AudioSource> {
            langs.iter().map(|l| nfsource::AudioSource { lang: l.to_string(), name: l.to_string(), track: nfsource::Track { url: format!("https://example.invalid/{l}"), sidx: None } }).collect()
        };
        let langs = |a: &[nfsource::AudioSource]| a.iter().map(|t| t.lang.clone()).collect::<Vec<_>>();
        let carry = |l: &str, subs: SubPick| Carry { audio: Some(AudioPick { lang: l.into(), kind: AudioKind::Regular }), subs };
        let mut a = src(&["en", "ja", "ko", "fr"]);
        let t = carry_audio(&mut a, carry("ko", SubPick::Off));
        assert_eq!((t.audio.as_str(), t.audio_match, t.subs), ("ko", true, SubPick::Off));
        assert_eq!(langs(&a), ["ko", "en", "ja", "fr"]);
        let mut a = src(&["en", "ja"]);
        let t = carry_audio(&mut a, carry("ko", SubPick::Off));
        assert_eq!((t.audio.as_str(), t.audio_match), ("en", false));
        assert_eq!(langs(&a), ["en", "ja"]);
        let mut a = src(&["en", "ja"]);
        let t = carry_audio(&mut a, Carry { audio: None, subs: SubPick::Off });
        assert_eq!((t.audio.as_str(), t.audio_match), ("en", false));
    }

    /// PLAY-NEXT-AUDIO: the `content` field of the fake show, for the show and its episodes.
    #[test]
    fn fake_content_field() {
        let f = FakeSource::load(&fixtures()).unwrap();
        assert_eq!(f.content("89002"), Some("angel"));
        assert_eq!(f.content("89000301"), Some("angel"));
        assert_eq!(f.content("89000304"), Some("angel"));
        assert_eq!(f.content("89001"), None);
        assert_eq!(f.content("89000101"), None);
        assert_eq!(f.content("nope"), None);
    }

    /// Review F2 of #271: with the 瀏覽 menu open, only the arrows, Enter and Esc keep it.
    #[test]
    fn keys_that_close_menu() {
        for k in [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::Enter, Key::Escape] {
            assert!(!closes_menu(k), "{k:?}");
        }
        for k in [Key::Slash, Key::P, Key::L, Key::A, Key::Delete, Key::F5, Key::Q] {
            assert!(closes_menu(k), "{k:?}");
        }
    }

    /// UX-NAV-DSN lead decision 6: an empty 我的清單 says the watchlist is empty; the other tabs
    /// keep the line of the home.
    #[test]
    fn empty_section_text() {
        assert_eq!(empty_text(Some(NavPage::My)), "片單中沒有內容");
        for tab in [None, Some(NavPage::Shows), Some(NavPage::Movies), Some(NavPage::New), Some(NavPage::Languages)] {
            assert_eq!(empty_text(tab), "沒有內容", "{tab:?}");
        }
    }

    fn fixtures() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/browse")
    }

    fn fake() -> FakeSource {
        let mut f = FakeSource::load(&fixtures()).unwrap();
        f.delay = Duration::ZERO;
        f.fail.clear();
        f
    }

    /// Run the queued jobs on `src` and apply the results, until none is left.
    fn settle(m: &mut Model, src: &dyn Source, now: Instant) {
        while !m.out.is_empty() {
            for (job, pgen) in std::mem::take(&mut m.out) {
                let reply = run_job(src, &job);
                m.apply(Done { job, pgen, reply }, now);
            }
        }
    }

    /// A window state without a window (no frame): only the start flow is used. Its own start
    /// flag (tests run in parallel). The opener waits for one message on `gate` (or for the
    /// sender to drop), then fails: no engine starts.
    fn start_app() -> (App, mpsc::Sender<()>) {
        let (app, tx, _entered) = gated_app();
        (app, tx)
    }

    /// `start_app`, and a message on `entered` each time a start thread is in the opener.
    /// A start cancelled before it is in the opener ends at once (`injected` checks the cancel
    /// first), so a test that needs a cancelled start that still runs waits on `entered`
    /// before the cancel (TD-FLAKY-START-FLAG).
    fn gated_app() -> (App, mpsc::Sender<()>, mpsc::Receiver<()>) {
        let (tx, rx) = mpsc::channel::<()>();
        let (in_tx, entered) = mpsc::channel::<()>();
        let rx = Mutex::new(rx);
        let opener: Opener = Arc::new(move |_| {
            let _ = in_tx.send(());
            let _ = rx.lock().unwrap().recv();
            Err(anyhow!("test opener"))
        });
        let src: Arc<dyn Source> = Arc::new(fake());
        let now = Instant::now();
        let art = Art { posters: None, poster_cfg: poster::Config::default(), tex: HashMap::new(), frame: 0, loading: 0, shown: 0, was_loading: 0 };
        let app = App {
            model: Model::new(&[ServiceId::Netflix], now),
            loader: Loader::new(netflix(src.clone()), Arc::new(|| {})),
            profiles: Profiles::new(&[], std::env::temp_dir().join("browse-start-app-services.json")),
            profile_worker: profile::Worker::new(netflix(src.clone()), Arc::new(|| {})),
            services: Services::from([(ServiceId::Netflix, Service { source: src, opener: Some(opener) })]),
            mode: Mode::Browse,
            pending: Vec::new(),
            starting: Box::leak(Box::new(AtomicBool::new(false))),
            attempt: 1,
            unattended: 0,
            x11: false,
            closing: false,
            restore: None,
            art,
            ctx: egui::Context::default(),
            t0: now,
            script: VecDeque::new(),
            inject: VecDeque::new(),
            wheel: 0.0,
            hwheel: 0.0,
            hwheel_at: (PageKind::Home, 0),
            auth: Auths::new(),
            watch: None,
            set: ServiceSet::load(&[ServiceId::Netflix], std::env::temp_dir().join("browse-start-app-none/services.json")),
            flow: Flow::default(),
            hover: None,
            card_rect: None,
            card_frame: false,
            card_focus: None,
            tabs: Vec::new(),
            hand: false,
            layout_log: false,
            last_layout: HashMap::new(),
            scroll: Default::default(),
            flick: Default::default(),
            ctxmenu: Default::default(),
            ctx_right: None,
            ctx_focus: None,
        };
        (app, tx, entered)
    }

    fn starting(app: &App) -> bool {
        app.starting.load(Ordering::SeqCst)
    }

    /// Poll the start until it has ended (opened, failed or cancelled).
    fn poll_until_ended(app: &mut App) {
        let end = Instant::now() + Duration::from_secs(10);
        while matches!(app.mode, Mode::Starting(_) | Mode::Waiting(_)) {
            assert!(Instant::now() < end, "start did not end");
            app.poll_start(None, Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn play_req(id: &str, title: &str) -> PlayReq {
        PlayReq { id: TitleKey::new(ServiceId::Netflix, id), title: TitleKey::new(ServiceId::Netflix, title) }
    }

    /// A `Sources` with `src` as the only (Netflix) source.
    fn netflix(src: Arc<dyn Source>) -> Sources {
        Sources::from([(ServiceId::Netflix, src)])
    }

    // ---- DEF-BRW-HWHEEL: wheel events (REQ-BRW-011, REQ-UX-053) ----

    /// The app on the home page of the fake source, focus on the first title of the first row.
    fn wheel_app() -> App {
        let (mut app, _tx) = start_app();
        settle_all(&mut app.model, &netflix(Arc::new(fake())), Instant::now());
        assert!(app.model.home.rows.len() >= 2 && app.model.home.rows[0].row.items.len() >= 3);
        app
    }

    /// One pass with one wheel event (`delta` in `unit`; negative x: right, negative y: down).
    /// Returns the focused (row, column).
    fn wheel(app: &mut App, unit: egui::MouseWheelUnit, delta: Vec2, shift: bool) -> (usize, usize) {
        let modifiers = if shift { Modifiers::SHIFT } else { Modifiers::NONE };
        let ev = Event::MouseWheel { unit, delta, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers };
        pass(app, vec![ev]);
        let h = &app.model.home;
        (h.focus, h.rows[h.focus].col)
    }

    /// One frame of input with `events`. Returns the frame output.
    fn pass(app: &mut App, events: Vec<Event>) -> egui::FullOutput {
        app.ctx.begin_pass(egui::RawInput { events, ..Default::default() });
        app.input(Instant::now(), false);
        let mut out = app.ctx.end_pass();
        // The first pass uploads the font atlas. No renderer applies it here; epaint's debug
        // assert fails when an unapplied TexturesDelta is dropped.
        out.textures_delta.clear();
        out
    }

    // ---- DEF-RELOGIN-Q: keys of the re-login screen (REQ-MSV-041, lead decision 104) ----

    /// One frame with `key` pressed. Returns whether the frame asks the window to close.
    fn key_pass(app: &mut App, key: Key) -> bool {
        let ev = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let out = pass(app, vec![ev]);
        out.viewport_output.values().flat_map(|v| &v.commands).any(|c| matches!(c, egui::ViewportCommand::Close))
    }

    /// The app with the re-login screen of `service` open.
    fn relogin_app(service: ServiceId) -> App {
        let (mut app, _tx) = start_app();
        app.model.open_relogin(service, None, Instant::now());
        assert!(app.model.relogin.is_some());
        app
    }

    /// `Q` on the re-login screen asks the window to close (Netflix and Disney+).
    #[test]
    fn relogin_q_quits() {
        for s in [ServiceId::Netflix, ServiceId::Disney] {
            let mut app = relogin_app(s);
            assert!(key_pass(&mut app, Key::Q), "{s:?}: Q closes the window");
        }
    }

    /// `Esc` on the re-login screen closes the screen only: back to the browse screen, the
    /// window stays. `Q` after that still ends the program.
    #[test]
    fn relogin_esc_closes_screen_not_program() {
        let mut app = relogin_app(ServiceId::Disney);
        assert!(!key_pass(&mut app, Key::Escape), "Esc does not close the window");
        assert_eq!(app.model.relogin, None);
        assert_eq!(app.model.page(), PageKind::Home);
        assert!(key_pass(&mut app, Key::Q));
    }

    /// Other keys do not close the window or the screen.
    #[test]
    fn relogin_other_keys_stay() {
        let mut app = relogin_app(ServiceId::Netflix);
        for k in [Key::A, Key::L, Key::P, Key::ArrowDown] {
            assert!(!key_pass(&mut app, k), "{k:?}");
            assert!(app.model.relogin.is_some(), "{k:?}: the screen stays");
        }
    }

    /// Right 0.9 lines, another row, right 0.3 lines: no move (the rest is not kept).
    #[test]
    fn horizontal_wheel_rest_reset_on_row_change() {
        let mut app = wheel_app();
        let p = egui::MouseWheelUnit::Point;
        for _ in 0..3 {
            assert_eq!(wheel(&mut app, p, Vec2::new(-15.0, 0.0), false), (0, 0));
        }
        app.model.move_focus(Dir::Down, Instant::now());
        assert_eq!(wheel(&mut app, p, Vec2::new(-15.0, 0.0), false), (1, 0));
    }

    /// Right 0.9 lines, details page opened and closed, right 0.3 lines: no move.
    #[test]
    fn horizontal_wheel_rest_reset_after_details() {
        let mut app = wheel_app();
        let p = egui::MouseWheelUnit::Point;
        for _ in 0..3 {
            assert_eq!(wheel(&mut app, p, Vec2::new(-15.0, 0.0), false), (0, 0));
        }
        app.model.enter(Instant::now());
        assert_eq!(app.model.page(), PageKind::Details);
        pass(&mut app, Vec::new());
        app.model.back(Instant::now());
        assert_eq!(app.model.page(), PageKind::Home);
        assert_eq!(wheel(&mut app, p, Vec2::new(-15.0, 0.0), false), (0, 0));
    }

    /// Smooth horizontal scrolling: 0.3 lines (15 points) per event, 4 events: 1 title right.
    #[test]
    fn smooth_horizontal_wheel_adds_up() {
        let mut app = wheel_app();
        let p = egui::MouseWheelUnit::Point;
        for _ in 0..3 {
            assert_eq!(wheel(&mut app, p, Vec2::new(-15.0, 0.0), false), (0, 0), "below 1 line: no move");
        }
        assert_eq!(wheel(&mut app, p, Vec2::new(-15.0, 0.0), false), (0, 1));
        // The rest (0.2) stays: 3 more events make 1.1 lines.
        for _ in 0..2 {
            wheel(&mut app, p, Vec2::new(-15.0, 0.0), false);
        }
        assert_eq!(wheel(&mut app, p, Vec2::new(-15.0, 0.0), false), (0, 2));
    }

    /// Shift + smooth vertical scrolling moves in the row like horizontal scrolling.
    #[test]
    fn shift_smooth_vertical_wheel_moves_in_row() {
        let mut app = wheel_app();
        let p = egui::MouseWheelUnit::Point;
        for _ in 0..3 {
            assert_eq!(wheel(&mut app, p, Vec2::new(0.0, -15.0), true), (0, 0));
        }
        assert_eq!(wheel(&mut app, p, Vec2::new(0.0, -15.0), true), (0, 1));
    }

    /// A change of direction starts again from 0: right 0.6, then left 0.6: no move.
    #[test]
    fn horizontal_wheel_direction_change_resets() {
        let mut app = wheel_app();
        let p = egui::MouseWheelUnit::Point;
        assert_eq!(wheel(&mut app, egui::MouseWheelUnit::Line, Vec2::new(-1.0, 0.0), false), (0, 1));
        assert_eq!(wheel(&mut app, p, Vec2::new(-30.0, 0.0), false), (0, 1));
        assert_eq!(wheel(&mut app, p, Vec2::new(30.0, 0.0), false), (0, 1));
        // Left 0.6 more makes 1.2 to the left: 1 title left. Without the reset, 0.6 right
        // and 1.2 left would give 0.6 left: no move.
        assert_eq!(wheel(&mut app, p, Vec2::new(30.0, 0.0), false), (0, 0));
    }

    /// `Line` units: 1 notch is 1 step in the row, as before (horizontal and Shift). The
    /// vertical wheel scrolls the page and leaves the focus (REQ-BRW-011).
    #[test]
    fn line_wheel_unchanged() {
        let mut app = wheel_app();
        assert_eq!(wheel(&mut app, egui::MouseWheelUnit::Line, Vec2::new(-1.0, 0.0), false), (0, 1));
        assert_eq!(wheel(&mut app, egui::MouseWheelUnit::Line, Vec2::new(-2.0, 0.0), false), (0, 3));
        assert_eq!(wheel(&mut app, egui::MouseWheelUnit::Line, Vec2::new(1.0, 0.0), false), (0, 2));
        assert_eq!(wheel(&mut app, egui::MouseWheelUnit::Line, Vec2::new(0.0, -1.0), true), (0, 3));
        assert_eq!(wheel(&mut app, egui::MouseWheelUnit::Line, Vec2::new(0.0, 1.0), true), (0, 2));
        assert_eq!(wheel(&mut app, egui::MouseWheelUnit::Line, Vec2::new(0.0, -1.0), false), (0, 2));
        assert_eq!(app.model.home.scroll, 40.0, "1 line: 40 points down");
        assert_eq!(wheel(&mut app, egui::MouseWheelUnit::Line, Vec2::new(0.0, 1.0), false), (0, 2));
        assert_eq!(app.model.home.scroll, 0.0);
    }

    // ---- UX-SMOOTH-SCROLL: input moves smoothly, other changes jump (REQ-UX-068) ----

    /// One frame of input as `ui` runs it (`scrolled_input`), at `now`.
    fn scroll_pass(app: &mut App, events: Vec<Event>, now: Instant) {
        app.ctx.begin_pass(egui::RawInput { events, ..Default::default() });
        app.scrolled_input(now);
        app.ctx.end_pass().textures_delta.clear();
    }

    /// The vertical wheel: the target is 1 line down at once, the drawn position gets there
    /// in `STEP`, only down. 3 notches add up; one up from the middle goes back from there.
    /// A change outside the input (a data reload) jumps.
    #[test]
    fn wheel_moves_smoothly() {
        use crate::theme::scroll::STEP;
        let mut app = wheel_app();
        let t0 = Instant::now();
        let notch = |dy: f32| Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: Vec2::new(0.0, dy), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE };
        let down = notch(-1.0);
        scroll_pass(&mut app, vec![down.clone()], t0);
        assert_eq!(app.model.home.scroll, 40.0);
        assert_eq!((app.scroll.page.pos(t0), app.scroll.page.target()), (0.0, 40.0));
        let mut last = 0.0;
        for ms in (0..=200).step_by(10) {
            let p = app.scroll.page.pos(t0 + Duration::from_millis(ms));
            assert!(p >= last && p <= 40.0);
            last = p;
        }
        assert_eq!(app.scroll.page.pos(t0 + STEP), 40.0);
        // 3 notches within 100 ms: 3 lines in all, no jump back.
        let t1 = t0 + Duration::from_secs(1);
        for k in 0..3 {
            let t = t1 + Duration::from_millis(30 * k);
            let before = app.scroll.page.pos(t);
            scroll_pass(&mut app, vec![down.clone()], t);
            assert_eq!(app.scroll.page.pos(t), before);
        }
        assert_eq!(app.scroll.page.target(), 160.0);
        // One up in the middle: from where it is, up.
        let t2 = t1 + Duration::from_millis(120);
        let mid = app.scroll.page.pos(t2);
        assert!(mid > 40.0 && mid < 160.0, "{mid}");
        scroll_pass(&mut app, vec![notch(1.0)], t2);
        assert_eq!((app.scroll.page.pos(t2), app.scroll.page.target()), (mid, 120.0));
        assert!(app.scroll.page.pos(t2 + Duration::from_millis(50)) < mid);
        // Not by the input (e.g. lines above came in): a jump.
        app.scroll.settle(t2 + STEP);
        app.model.scroll_to(200.0);
        scroll_pass(&mut app, vec![], t2 + STEP);
        assert!(!app.scroll.page.running());
        assert_eq!(app.scroll.page.pos(t2 + STEP), app.model.home.scroll);
    }

    /// A key that moves the row: the row's first column moves smoothly to its new place.
    #[test]
    fn row_moves_smoothly() {
        let mut app = wheel_app();
        app.model.home.vis_cols = 2;
        let t0 = Instant::now();
        let right = Event::Key { key: Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        scroll_pass(&mut app, vec![right.clone()], t0);
        assert!(!app.scroll.rows[0].running(), "col 1 is in view: no scroll");
        scroll_pass(&mut app, vec![right], t0);
        assert_eq!(app.model.home.rows[0].left, 1);
        let a = app.scroll.rows[0];
        assert!(a.running());
        assert_eq!((a.pos(t0), a.target()), (0.0, 1.0));
        assert_eq!(a.pos(t0 + crate::theme::scroll::STEP), 1.0);
    }

    // ---- UX-FLICK-SCROLL: drag and fling (REQ-UX-069) ----

    /// `wheel_app` with the areas the drawing would set: the page under a 80 px top bar, row 1's
    /// cards at y 400 to 535, one card column 250 px.
    fn flick_app() -> App {
        let mut app = wheel_app();
        app.flick.area = Some(Rect::from_min_max(Pos2::new(0.0, 80.0), Pos2::new(1280.0, 720.0)));
        app.flick.rows = vec![(1, Rect::from_min_max(Pos2::new(0.0, 400.0), Pos2::new(1280.0, 535.0)))];
        app.flick.step = 250.0;
        app.model.home.view_h = 640.0;
        app
    }

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    fn button(x: f32, y: f32, pressed: bool) -> Event {
        Event::PointerButton { pos: Pos2::new(x, y), button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    fn moved(x: f32, y: f32) -> Event {
        Event::PointerMoved(Pos2::new(x, y))
    }

    fn pan(phase: egui::TouchPhase, dx: f32, dy: f32) -> Event {
        Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(dx, dy), phase, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE }
    }

    /// Press at `x`,`y` at `t0`, `n` moves of `dx`,`dy` every 10 ms. Returns the time of the
    /// last move.
    fn drag_by(app: &mut App, x: f32, y: f32, dx: f32, dy: f32, n: u64, t0: Instant) -> Instant {
        scroll_pass(app, vec![moved(x, y), button(x, y, true)], t0);
        for k in 1..=n {
            scroll_pass(app, vec![moved(x + dx * k as f32, y + dy * k as f32)], at(t0, 10 * k));
        }
        at(t0, 10 * n)
    }

    /// REQ-UX-069 (1): up 300 px in 300 ms, 200 ms still, release: the page 300 px down, no
    /// fling, no click.
    #[test]
    fn flick_slow_drag_no_fling() {
        let mut app = flick_app();
        let t0 = Instant::now();
        let t = drag_by(&mut app, 600.0, 650.0, 0.0, -10.0, 30, t0);
        assert_eq!(app.model.home.scroll, 300.0);
        assert_eq!(app.scroll.page.pos(t), 300.0);
        assert!(!app.scroll.page.running(), "follows the hand, no animation");
        scroll_pass(&mut app, vec![button(600.0, 350.0, false)], at(t, 200));
        assert!(app.flick.no_click, "a drag is no click");
        assert!(app.flick.g.is_none());
        assert!(!app.scroll.page.flinging());
        assert_eq!(app.scroll.page.pos(at(t, 1000)), 300.0);
        scroll_pass(&mut app, vec![], at(t, 210));
        assert!(!app.flick.no_click, "the next frame takes clicks again");
    }

    /// REQ-UX-069 (2), (5): up 300 px in 100 ms and release: it goes on down, one way only,
    /// stops within 2 s, more than 300 px in all. A press while it slides stops it where it is,
    /// and its release is no click.
    #[test]
    fn flick_fast_drag_flings_and_press_stops() {
        let mut app = flick_app();
        let t0 = Instant::now();
        let t = drag_by(&mut app, 600.0, 650.0, 0.0, -30.0, 10, t0);
        scroll_pass(&mut app, vec![button(600.0, 350.0, false)], t);
        assert!(app.scroll.page.flinging());
        let target = app.scroll.page.target();
        assert!(target > 300.0 && app.model.home.scroll == target, "{target}");
        let mut last = 300.0;
        for ms in (0..=2000).step_by(10) {
            let p = app.scroll.page.pos(at(t, ms));
            assert!(p >= last && p <= target, "{ms}: {p}");
            last = p;
        }
        assert_eq!(app.scroll.page.pos(at(t, 2000)), target);
        // A press at 300 ms, no move: it stops there.
        let ts = at(t, 300);
        let p = app.scroll.page.pos(ts);
        assert!(p > 300.0 && p < target);
        scroll_pass(&mut app, vec![moved(600.0, 350.0), button(600.0, 350.0, true)], ts);
        assert!(!app.scroll.page.flinging() && !app.scroll.page.running());
        assert_eq!((app.scroll.page.pos(at(ts, 500)), app.model.home.scroll), (p, p));
        assert!(!app.flick.no_click, "not yet: on the release");
        scroll_pass(&mut app, vec![button(600.0, 350.0, false)], at(ts, 50));
        assert!(app.flick.no_click, "stopped a fling: no click");
    }

    /// PR #370 review nit (UX-CONTEXT-MENU-PLAYER): a press on the right-click menu and a drag
    /// from it go to the menu only: the page under it does not move, and its fling goes on.
    #[test]
    fn flick_ignored_under_context_menu() {
        let mut app = flick_app();
        let t0 = Instant::now();
        let t = drag_by(&mut app, 600.0, 650.0, 0.0, -30.0, 10, t0);
        scroll_pass(&mut app, vec![button(600.0, 350.0, false)], t);
        assert!(app.scroll.page.flinging());
        let target = app.scroll.page.target();
        app.ctx.begin_pass(egui::RawInput::default());
        let screen = Rect::from_min_max(Pos2::ZERO, Pos2::new(1280.0, 720.0));
        app.ctxmenu.open(&app.ctx, "episode", vec![crate::context_menu::Item::new("play", "播放這一集")], Pos2::new(600.0, 300.0), screen, false, CtxTarget::Episode(0));
        app.ctx.end_pass().textures_delta.clear();
        assert!(app.ctxmenu.is_open());
        let ts = at(t, 100);
        let t2 = drag_by(&mut app, 650.0, 320.0, 0.0, -30.0, 10, ts);
        scroll_pass(&mut app, vec![button(650.0, 20.0, false)], t2);
        assert!(app.flick.g.is_none() && !app.flick.no_click, "no gesture under the menu");
        assert!(app.scroll.page.flinging(), "the fling goes on");
        assert_eq!((app.scroll.page.target(), app.model.home.scroll), (target, target));
    }

    /// REQ-UX-069 (4): a press that moves 4 px is a click; 10 px is a drag (no click).
    #[test]
    fn flick_click_threshold() {
        let mut app = flick_app();
        let t0 = Instant::now();
        drag_by(&mut app, 600.0, 450.0, 0.0, -4.0, 1, t0);
        assert!(!app.flick.dragging());
        scroll_pass(&mut app, vec![button(600.0, 446.0, false)], at(t0, 50));
        assert!(!app.flick.no_click);
        assert_eq!(app.model.home.scroll, 0.0);
        let t1 = at(t0, 1000);
        drag_by(&mut app, 600.0, 450.0, 10.0, 0.0, 1, t1);
        assert!(app.flick.dragging());
        scroll_pass(&mut app, vec![button(610.0, 450.0, false)], at(t1, 50));
        assert!(app.flick.no_click);
    }

    /// REQ-UX-069 (3), (7): left 200 px on row 1 (with 20 px down): the row moves on, the page
    /// stays; the release aligns it to a whole card in `STEP`.
    #[test]
    fn flick_row_drag_aligns() {
        let mut app = flick_app();
        app.model.home.vis_cols = 2;
        let t0 = Instant::now();
        let t = drag_by(&mut app, 900.0, 450.0, -20.0, 2.0, 10, t0);
        assert_eq!(app.scroll.rows[1].pos(t), 0.8, "200 / 250 columns");
        assert_eq!(app.model.home.rows[1].left, 1, "the target: the nearest card");
        assert_eq!(app.model.home.scroll, 0.0, "the page stays");
        scroll_pass(&mut app, vec![button(700.0, 470.0, false)], at(t, 200));
        let a = app.scroll.rows[1];
        assert!(a.running() && !a.flinging(), "slow: it aligns");
        assert_eq!(a.pos(at(t, 200) + crate::theme::scroll::STEP), 1.0);
        assert_eq!(app.model.home.scroll, 0.0);
        // Fast: a fling, then aligned to a whole card, within 2 s.
        let t1 = at(t, 1000);
        let t2 = drag_by(&mut app, 900.0, 450.0, -30.0, 0.0, 10, t1);
        scroll_pass(&mut app, vec![button(600.0, 450.0, false)], t2);
        let a = app.scroll.rows[1];
        assert!(a.flinging());
        let left = app.model.home.rows[1].left as f32;
        assert!(left > 2.0, "{left}");
        assert_eq!((a.target(), a.pos(at(t2, 2000))), (left, left));
        let r = &app.model.home.rows[1];
        assert!(r.col >= r.left && r.col < r.left + 2, "the focus card in view: {} {}", r.col, r.left);
    }

    /// REQ-UX-069 (6): a fast fling near the bottom stops at the page end, never past it.
    #[test]
    fn flick_stops_at_page_end() {
        let mut app = flick_app();
        app.model.scroll_to(f32::MAX);
        let end = app.model.home.scroll;
        assert!(end > 300.0);
        app.model.scroll_to(end - 100.0);
        scroll_pass(&mut app, vec![], Instant::now());
        let t0 = Instant::now();
        let t = drag_by(&mut app, 600.0, 650.0, 0.0, -5.0, 10, t0);
        scroll_pass(&mut app, vec![button(600.0, 600.0, false)], t);
        assert_eq!(app.scroll.page.target(), end);
        for ms in 0..=2000 {
            assert!(app.scroll.page.pos(at(t, ms)) <= end);
        }
        assert_eq!(app.scroll.page.pos(at(t, 2000)), end);
    }

    /// REQ-UX-069 (8), lead decision 115: a touchpad sequence scrolls with the fingers, `End`
    /// flings; without `End` the fling starts 100 ms after the last move. Wheel events without
    /// `Start` are the wheel: no fling.
    #[test]
    fn flick_touchpad() {
        use egui::TouchPhase::{End, Move, Start};
        let mut app = flick_app();
        let t0 = Instant::now();
        scroll_pass(&mut app, vec![moved(600.0, 200.0), pan(Start, 0.0, 0.0)], t0);
        for k in 1..=10 {
            scroll_pass(&mut app, vec![pan(Move, 0.0, -30.0)], at(t0, 10 * k));
        }
        assert_eq!(app.model.home.scroll, 300.0);
        assert!(!app.scroll.page.running());
        scroll_pass(&mut app, vec![pan(End, 0.0, 0.0)], at(t0, 110));
        assert!(app.flick.g.is_none() && app.scroll.page.flinging());
        assert!(app.scroll.page.target() > 300.0);
        assert!(!app.flick.no_click, "the touchpad is no press");
        // Again without `End`: nothing before 100 ms, the fling at 100 ms.
        let t1 = at(t0, 3000);
        scroll_pass(&mut app, vec![pan(Start, 0.0, 0.0)], t1);
        assert!(!app.scroll.page.flinging(), "Start stops the fling");
        let base = app.model.home.scroll;
        for k in 1..=5 {
            scroll_pass(&mut app, vec![pan(Move, 0.0, 30.0)], at(t1, 10 * k));
        }
        assert_eq!(app.model.home.scroll, base - 150.0);
        scroll_pass(&mut app, vec![], at(t1, 50 + 99));
        assert!(app.flick.g.is_some());
        scroll_pass(&mut app, vec![], at(t1, 50 + 100));
        assert!(app.flick.g.is_none() && app.scroll.page.flinging());
        assert!(app.scroll.page.target() < base - 150.0);
        // A key stops it.
        let key = Event::Key { key: Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        scroll_pass(&mut app, vec![key], at(t1, 300));
        assert!(!app.scroll.page.flinging());
        // `Move` without `Start` (a wheel): the wheel scroll (REQ-BRW-011), no gesture.
        let mut app = flick_app();
        scroll_pass(&mut app, vec![moved(600.0, 200.0), pan(Move, 0.0, -30.0)], t0);
        assert!(app.flick.g.is_none() && !app.scroll.page.flinging());
        assert_eq!(app.model.home.scroll, 30.0);
        // Sideways on a row: the row moves with the fingers.
        let mut app = flick_app();
        scroll_pass(&mut app, vec![moved(600.0, 450.0), pan(Start, 0.0, 0.0)], t0);
        scroll_pass(&mut app, vec![pan(Move, -125.0, 0.0)], at(t0, 10));
        assert_eq!(app.scroll.rows[1].pos(at(t0, 10)), 0.5);
        assert_eq!(app.model.home.scroll, 0.0);
    }

    /// The script's drag and touchpad actions expand to timed items.
    #[test]
    fn script_drag_items() {
        let s = parse_script("1:drag=100,200,0,-300,100,50;3:swipe=0,-30,3,10;4:swipe=5,0,1,10,noend;5:drag=1,2;6:pan=start");
        let items: Vec<(u128, &str)> = s.iter().map(|(t, a)| (t.as_millis(), a.as_str())).collect();
        assert_eq!(items[0], (1000, "press=100,200"));
        assert_eq!(items[1], (1010, "move=100.0,170.0"));
        assert_eq!(items[10], (1100, "move=100.0,-100.0"));
        assert_eq!(items[11], (1150, "release=100.0,-100.0"));
        assert_eq!(&items[12..17], &[(3000, "pan=start"), (3010, "pan=0,-30"), (3020, "pan=0,-30"), (3030, "pan=0,-30"), (3040, "pan=end")]);
        assert_eq!(&items[17..19], &[(4000, "pan=start"), (4010, "pan=5,0")]);
        assert_eq!(items[19], (6000, "pan=start"), "the bad drag is dropped");
        assert_eq!(items.len(), 20);
        assert_eq!(pan_arg("0,-30"), Some((egui::TouchPhase::Move, Vec2::new(0.0, -30.0))));
        assert_eq!(pan_arg("end"), Some((egui::TouchPhase::End, Vec2::ZERO)));
        assert_eq!(pan_arg("x"), None);
    }

    /// The drag threshold is egui's click limit, as for the player (REQ-PLAY-044).
    #[test]
    fn flick_threshold_is_egui_click_limit() {
        assert_eq!(egui::Context::default().options(|o| o.input_options.max_click_dist), crate::theme::flick::DRAG_START);
    }

    #[test]
    fn start_flag_failed_start() {
        let (mut app, tx) = start_app();
        assert!(!starting(&app));
        app.start_play(play_req("7", "7"), Instant::now());
        assert!(matches!(app.mode, Mode::Starting(_)));
        assert!(starting(&app), "set while the start runs");
        tx.send(()).unwrap();
        poll_until_ended(&mut app);
        assert!(app.model.notice.is_some(), "the error is shown");
        assert!(!starting(&app), "cleared after a failed start");
    }

    #[test]
    fn start_flag_cancel_then_join() {
        // Esc or Ctrl-C (`check_interrupt`): cancel, then join the start thread.
        let (mut app, tx, entered) = gated_app();
        app.start_play(play_req("7", "7"), Instant::now());
        entered.recv_timeout(Duration::from_secs(10)).expect("the start thread is in the opener");
        app.cancel_start("Ctrl-C", Instant::now());
        assert!(matches!(app.mode, Mode::Browse));
        assert!(starting(&app), "the cancelled start thread may still hold a license");
        drop(tx);
        app.join_pending();
        assert!(!starting(&app), "cleared once the cancelled start is joined");
    }

    #[test]
    fn start_flag_waiting_then_start() {
        // A new start while a cancelled one runs: "準備播放…" (Waiting), then the start.
        let (mut app, tx, entered) = gated_app();
        app.start_play(play_req("7", "7"), Instant::now());
        entered.recv_timeout(Duration::from_secs(10)).expect("the start thread is in the opener");
        app.cancel_start("Esc", Instant::now());
        app.start_play(play_req("7", "7"), Instant::now());
        assert!(matches!(app.mode, Mode::Waiting(_)));
        assert!(starting(&app));
        // Cancel of the waiting start: the old thread is still there.
        app.cancel_start("Esc", Instant::now());
        assert!(starting(&app));
        app.start_play(play_req("7", "7"), Instant::now());
        assert!(matches!(app.mode, Mode::Waiting(_)));
        tx.send(()).unwrap();
        tx.send(()).unwrap();
        poll_until_ended(&mut app);
        assert!(app.pending.is_empty());
        assert!(!starting(&app), "cleared after the waiting start ran and failed");
    }

    #[test]
    fn start_flag_pending_done() {
        let (mut app, tx, entered) = gated_app();
        app.start_play(play_req("7", "7"), Instant::now());
        entered.recv_timeout(Duration::from_secs(10)).expect("the start thread is in the opener");
        app.cancel_start("Esc", Instant::now());
        assert!(!app.pending_done());
        assert!(starting(&app));
        drop(tx);
        let end = Instant::now() + Duration::from_secs(10);
        while !app.pending_done() {
            assert!(Instant::now() < end, "start thread did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!starting(&app));
    }

    fn ready_model(src: &FakeSource) -> (Model, Instant) {
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix], t);
        m.home.vis_cols = 5;
        m.home.view_h = VIEW_H;
        settle(&mut m, src, t);
        assert_eq!(m.home.sections[0].load, Load::Ready);
        (m, t)
    }

    #[test]
    fn fake_source_loads() {
        let f = FakeSource::load(&fixtures()).unwrap();
        assert_eq!(f.delay, Duration::from_millis(500));
        let f = fake();
        let h = f.home(HOME_ROWS, PER_ROW).unwrap();
        assert!(h.rows.len() >= 5, "rows {}", h.rows.len());
        for r in &h.rows {
            assert_eq!(r.items.len(), PER_ROW.min(r.length), "row {}", r.name);
            // The ranked row of home-ux.json (UX-HOME) has 10 items, its card test row 5 (UX-CARD).
            assert!(r.length >= 20 || r.context == "topTen" || r.name == "卡片測試", "row {}", r.name);
        }
        let next = f.row_op(&h.rows[1], PER_ROW as u32, HOME_ROWS, PER_ROW).unwrap();
        let RowOutcome::Page(p) = next else { panic!("not a page") };
        assert_eq!(p.items.len(), PAGE as usize);
        let show = h.rows.iter().flat_map(|r| &r.items).find(|t| t.kind == Kind::Show).unwrap();
        let d = f.details(&show.id).unwrap();
        assert!(!d.synopsis.is_empty() && d.year.is_some() && d.maturity.is_some());
        let s = f.seasons(&show.id).unwrap();
        assert!(s.len() >= 2);
        let e = f.episodes(&s[1].id, 0).unwrap();
        assert_eq!(e.items.len() as u32, s[1].episode_count);
        assert!(e.items.iter().all(|e| e.season == s[1].number && e.runtime_s.is_some()));
        assert!(f.search("zzqqxx123", 0).unwrap().items.is_empty());
        assert!(!f.search("山城", 0).unwrap().items.is_empty());
        assert!(!f.search("river", 0).unwrap().items.is_empty());
        let cw = f.continue_watching().unwrap().unwrap();
        assert_eq!(cw.context, "continueWatching");
        let poster = h.rows[0].items[0].poster.as_ref().unwrap();
        assert!(Path::new(&poster.url).is_file(), "poster file {}", poster.url);
    }

    /// Netflix ids keep their poster cache id; other ids get a stable hash (N2).
    #[test]
    fn poster_ids() {
        let n = |id: &str| poster_id(&TitleKey::new(ServiceId::Netflix, id));
        let d = |id: &str| poster_id(&TitleKey::new(ServiceId::Disney, id));
        assert_eq!(n("81014"), 81014);
        assert_eq!(d("entity-a"), d("entity-a"));
        assert_ne!(d("entity-a"), d("entity-b"));
        assert_ne!(n("007"), 7);
    }

    #[test]
    fn fake_fail_window() {
        let mut f = fake();
        f.fail.push(FakeFail::parse("home:0:30").unwrap());
        assert_eq!(f.home(1, 1), Err(CatalogError::Network));
        assert!(f.details("81000").is_ok());
        f.fail = vec![FakeFail::parse("all:0:0.001").unwrap()];
        std::thread::sleep(Duration::from_millis(5));
        assert!(f.home(1, 1).is_ok());
        assert!(FakeFail::parse("home:x:1").is_err());
        assert!(FakeFail::parse("home:1").is_err());
    }

    /// The progress bar value is the fixture's bookmark / runtime (5 %, 10 %, ...).
    #[test]
    fn continue_watching_progress() {
        let f = fake();
        let h = f.home(HOME_ROWS, PER_ROW).unwrap();
        let cw = h.rows.iter().find(|r| r.context == "continueWatching").unwrap();
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(fixtures().join("home.json")).unwrap()).unwrap();
        let prog = &raw["rows"][0]["progress"];
        for (i, t) in cw.items.iter().enumerate() {
            let p = prog[t.id.as_str()].as_array().unwrap();
            let want = p[0].as_f64().unwrap() / p[1].as_f64().unwrap();
            let got = progress(t).unwrap() as f64;
            assert!((got - want).abs() < 1e-4, "item {i}: {got} vs {want}");
            assert!((got * 100.0 - (5 + (i * 5) % 95) as f64).abs() < 0.1, "item {i}: {got}");
        }
        assert_eq!(progress(&TitleRef { bookmark_s: Some(10), runtime_s: None, ..cw.items[0].clone() }), None);
    }

    #[test]
    fn search_debounce() {
        let t0 = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix], t0);
        m.out.clear();
        m.open_search(t0);
        let mut text = String::new();
        for (i, c) in "abcdefghij".chars().enumerate() {
            let now = t0 + Duration::from_millis(50 * i as u64);
            text.push(c);
            m.search_edit(text.clone(), now);
            let wait = m.tick(now).unwrap();
            assert_eq!(wait, DEBOUNCE);
            // A frame between two keys sends nothing either.
            assert!(m.tick(now + Duration::from_millis(25)).is_some());
        }
        let last = t0 + Duration::from_millis(450);
        assert!(m.tick(last + Duration::from_millis(299)).is_some());
        assert!(m.out.is_empty());
        assert_eq!(m.tick(last + DEBOUNCE), None);
        assert_eq!(m.out.len(), 1);
        assert!(matches!(&m.out[0].0, Job::Search { term: s, .. } if s == "abcdefghij"));
        assert_eq!(m.logs.iter().filter(|l| l.contains("search send term_len=10")).count(), 1);
        assert!(!m.logs.iter().any(|l| l.contains("abcdefghij")), "term not logged");
        // Same term again: nothing new.
        m.search_edit("abcdefghij ".into(), last + Duration::from_secs(1));
        m.tick(last + Duration::from_secs(2));
        assert_eq!(m.out.len(), 1);
    }

    #[test]
    fn stale_results_dropped() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        // Open a title, then leave before its details come back.
        m.enter(t);
        assert_eq!(m.page(), PageKind::Details);
        let (job, pgen) = m.out.remove(0);
        assert!(matches!(job, Job::Details(_)));
        m.out.clear();
        m.back(t);
        assert_eq!(m.page(), PageKind::Home);
        // Open another title; the old reply must not fill it.
        m.move_focus(Dir::Right, t);
        m.enter(t);
        let reply = run_job(&f, &job);
        m.apply(Done { job, pgen, reply }, t);
        let d = m.details.as_ref().unwrap();
        assert_eq!(d.load, Load::Loading);
        assert!(d.data.is_none());
        assert!(m.logs.iter().any(|l| l.contains("drop stale Details")));
        settle(&mut m, &f, t);
        let d = m.details.as_ref().unwrap();
        assert_eq!(d.data.as_ref().unwrap().id, d.item.id);

        // A search reply for an older term is dropped.
        m.back(t);
        m.open_search(t);
        m.search_edit("山城".into(), t);
        m.tick(t + DEBOUNCE);
        let old = m.out.pop().unwrap();
        m.search_edit("river".into(), t + DEBOUNCE);
        m.tick(t + DEBOUNCE * 2);
        let reply = run_job(&f, &old.0);
        m.apply(Done { job: old.0, pgen: old.1, reply }, t);
        assert_eq!(m.search.groups[0].load, Load::Loading);
        settle(&mut m, &f, t);
        assert!(m.search.groups[0].results.iter().all(|r| r.title.to_lowercase().contains("river")));

        // Episodes of a season the user left are dropped.
        m.back(t);
        let show = m.home.rows.iter().flat_map(|r| &r.row.items).find(|t| t.kind == Kind::Show).unwrap().clone();
        m.open_details(ServiceId::Netflix, show, t);
        settle(&mut m, &f, t);
        let first = m.details.as_ref().unwrap().episodes.clone();
        m.select_season(1, t);
        let old = m.out.pop().unwrap();
        m.select_season(0, t);
        let reply = run_job(&f, &old.0);
        m.apply(Done { job: old.0, pgen: old.1, reply }, t);
        assert_eq!(m.details.as_ref().unwrap().ep_load, Some(Load::Loading));
        settle(&mut m, &f, t);
        assert_eq!(m.details.as_ref().unwrap().episodes, first);
    }

    // ---- DEF-BRW-VWHEEL: the vertical wheel scrolls the page (REQ-BRW-011, lead decision 105) ----

    /// Scroll down by 40 points (one wheel line) until `stop` holds; at most 200 steps.
    fn wheel_until(m: &mut Model, dy: f32, t: Instant, stop: impl Fn(&Model) -> bool) {
        for _ in 0..200 {
            if stop(m) {
                return;
            }
            m.wheel_scroll(dy, t);
        }
        panic!("wheel did not get there: scroll={}", m.home.scroll);
    }

    fn fully_out(m: &Model, ri: usize) -> bool {
        let (s, v) = (m.home.scroll, m.home.view_h);
        row_y(m, ri).is_some_and(|y| y + ROW_H <= s || y >= s + v)
    }

    /// Down: equal steps; the focus stays while its row is partly in view, then goes to the
    /// first fully visible row at the same place (3rd tile), with no scroll. `→` moves in that
    /// row and does not scroll back.
    #[test]
    fn wheel_down_moves_focus_off_screen_only() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        m.move_focus(Dir::Right, t);
        m.move_focus(Dir::Right, t);
        assert_eq!((m.home.focus, m.home.rows[0].col, m.home.scroll), (0, 2, 0.0));
        let mut last = 0.0;
        for i in 0..3 {
            m.wheel_scroll(40.0, t);
            assert_eq!(m.home.scroll - last, 40.0, "step {i}");
            last = m.home.scroll;
            assert_eq!(m.home.focus, 0, "row 0 still in view");
        }
        wheel_until(&mut m, 40.0, t, |m| m.home.focus != 0);
        assert!(fully_out(&m, 0));
        let ri = m.home.focus;
        let first_full = (0..m.home.rows.len()).find(|&r| m.row_in_view(r)).unwrap();
        assert_eq!((ri, m.home.rows[ri].col), (first_full, 2));
        assert!(m.logs.iter().any(|l| l.ends_with(&format!("focus row={ri} col=2 via=wheel"))), "{:?}", m.logs);
        assert!(m.logs.last().unwrap().contains(&format!("wheel dy=40 scroll={:.0} top=", m.home.scroll)));
        let s = m.home.scroll;
        m.move_focus(Dir::Right, t);
        assert_eq!((m.home.focus, m.home.rows[ri].col, m.home.scroll), (ri, 3, s), "no jump back");
        // Down to a row below the view: the page scrolls only as far as needed.
        while m.row_in_view(m.home.focus + 1) {
            m.move_focus(Dir::Down, t);
            assert_eq!(m.home.scroll, s);
        }
        m.move_focus(Dir::Down, t);
        let y = row_y(&m, m.home.focus).unwrap();
        assert_eq!(m.home.scroll, y + ROW_H - m.home.view_h);
        assert!(m.row_in_view(m.home.focus));
    }

    /// Up: the focused row goes out at the bottom; the focus goes to the last fully visible row.
    #[test]
    fn wheel_up_moves_focus_to_last_full_row() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        wheel_until(&mut m, 40.0, t, |m| m.home.focus >= 3);
        let start = m.home.focus;
        m.home.rows[start].col = 1;
        wheel_until(&mut m, -40.0, t, |m| m.home.focus != start);
        assert!(fully_out(&m, start));
        let ri = m.home.focus;
        let last_full = (0..m.home.rows.len()).rev().find(|&r| m.row_in_view(r)).unwrap();
        assert_eq!((ri, m.home.rows[ri].col), (last_full, 1));
        // `↑` from there: the row above is fully in view, no scroll.
        let s = m.home.scroll;
        if ri > 0 && m.row_in_view(ri - 1) {
            m.move_focus(Dir::Up, t);
            assert_eq!(m.home.scroll, s);
        }
    }

    /// A shorter row: the focus goes to its last tile.
    #[test]
    fn wheel_focus_to_shorter_row_last_tile() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        for r in m.home.rows.iter_mut().skip(1) {
            r.row.items.truncate(3);
        }
        m.home.rows[0].col = 5;
        wheel_until(&mut m, 40.0, t, |m| m.home.focus != 0);
        assert_eq!(m.home.rows[m.home.focus].col, 2);
    }

    /// The billboard with the focus: the focus goes to the rows once it is fully out of view.
    /// The top bar keeps the focus.
    #[test]
    fn wheel_billboard_and_bar_focus() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        assert!(m.home.head.shown().is_some());
        assert!(m.head_key(Dir::Up, t));
        assert!(matches!(m.home.head.focus, Some(Focus::Billboard(_))));
        m.wheel_scroll(home::BILLBOARD_H - 1.0, t);
        assert!(m.home.head.focus.is_some(), "billboard partly in view");
        m.wheel_scroll(1.0, t);
        assert_eq!(m.home.head.focus, None);
        assert!(m.row_in_view(m.home.focus));
        m.home.head.focus = Some(Focus::Nav(Nav::Home));
        m.wheel_scroll(10_000.0, t);
        assert_eq!(m.home.head.focus, Some(Focus::Nav(Nav::Home)));
    }

    /// A section that comes in above the view keeps the rows in view in place.
    #[test]
    fn wheel_view_stays_when_section_comes_above() {
        let t = Instant::now();
        let srcs = both();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], t);
        let jobs = std::mem::take(&mut m.out);
        let ds = jobs.iter().find(|(j, _)| j.service() == ServiceId::Disney).unwrap().clone();
        let nf = jobs.iter().find(|(j, _)| j.service() == ServiceId::Netflix).unwrap().clone();
        let reply = run_job(srcs[&ServiceId::Disney].as_ref(), &ds.0);
        m.apply(Done { job: ds.0, pgen: ds.1, reply }, t);
        m.wheel_scroll(300.0, t);
        let top = m.home.top;
        let (name, off) = (m.home.rows[top].row.name.clone(), m.home.scroll - row_y(&m, top).unwrap());
        let reply = run_job(srcs[&ServiceId::Netflix].as_ref(), &nf.0);
        m.apply(Done { job: nf.0, pgen: nf.1, reply }, t);
        let top = m.home.top;
        assert_eq!(m.home.rows[top].service, ServiceId::Disney);
        assert_eq!((m.home.rows[top].row.name.clone(), m.home.scroll - row_y(&m, top).unwrap()), (name, off));
    }

    #[test]
    fn focus_bounds() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        m.move_focus(Dir::Up, t);
        assert_eq!((m.home.focus, m.home.rows[0].col), (0, 0), "first row, up");
        m.move_focus(Dir::Left, t);
        assert_eq!(m.home.rows[0].col, 0, "first column, left");
        for _ in 0..30 {
            m.move_focus(Dir::Down, t);
        }
        assert_eq!(m.home.focus, m.home.rows.len() - 1, "last row, down");
        assert!(m.row_in_view(m.home.focus), "focused row visible");
        // Row 4 has 30 items: 20 first, then one more page of 10.
        let ri = 4;
        assert_eq!(m.home.rows[ri].row.length, 30);
        m.home.focus = ri;
        m.out.clear();
        for i in 0..19 {
            m.move_focus(Dir::Right, t);
            let r = &m.home.rows[ri];
            assert!(r.col >= r.left && r.col < r.left + m.home.vis_cols, "col visible at step {i}");
        }
        assert_eq!(m.home.rows[ri].col, 19);
        let jobs: Vec<_> = m.out.iter().filter(|(j, _)| matches!(j, Job::Row { .. })).collect();
        assert_eq!(jobs.len(), 1, "one page request when the row end is in view");
        assert!(matches!(&jobs[0].0, Job::Row { service: ServiceId::Netflix, index: 4, from: 20, .. }));
        // While it loads, right at the row end stays.
        m.move_focus(Dir::Right, t);
        assert_eq!(m.home.rows[ri].col, 19);
        settle(&mut m, &f, t);
        assert_eq!(m.home.rows[ri].row.items.len(), 30);
        assert_eq!(m.home.rows[ri].next, None);
        for _ in 0..20 {
            m.move_focus(Dir::Right, t);
        }
        assert_eq!(m.home.rows[ri].col, 29, "last item, right stays");
        assert!(m.out.is_empty(), "no request after the end");
        // Each row keeps its own column.
        m.move_focus(Dir::Up, t);
        assert_eq!(m.home.rows[ri - 1].col, 0);
        m.move_focus(Dir::Down, t);
        assert_eq!(m.home.rows[ri].col, 29);
        let focus_logs = m.logs.iter().filter(|l| l.contains(" focus row=")).count();
        assert!(focus_logs >= 70, "one focus line per move: {focus_logs}");
    }

    #[test]
    fn details_back_keeps_focus_and_seasons_switch() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        let ri = m.home.rows.iter().position(|r| r.row.context == "genre" && r.row.items.iter().any(|t| t.kind == Kind::Show)).unwrap();
        let ci = m.home.rows[ri].row.items.iter().position(|t| t.kind == Kind::Show).unwrap();
        m.click_home(ri, ci, t);
        assert_eq!(m.page(), PageKind::Details);
        settle(&mut m, &f, t);
        let d = m.details.as_ref().unwrap();
        assert!(d.seasons.len() >= 2);
        assert_eq!(d.episodes.len() as u32, d.seasons[0].episode_count);
        m.move_focus(Dir::Right, t);
        settle(&mut m, &f, t);
        let d = m.details.as_ref().unwrap();
        assert_eq!(d.season, 1);
        assert!(d.episodes.iter().all(|e| e.season == d.seasons[1].number));
        m.back(t);
        assert_eq!(m.page(), PageKind::Home);
        assert_eq!((m.home.focus, m.home.rows[ri].col), (ri, ci));
        assert!(m.logs.last().unwrap().ends_with(&format!("focus row={ri} col={ci}")));
    }

    #[test]
    fn error_then_retry() {
        let mut f = fake();
        f.fail.push(FakeFail { op: "home".into(), from: Duration::ZERO, to: Duration::from_secs(3600) });
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix], t);
        settle(&mut m, &f, t);
        assert!(matches!(m.home.sections[0].load, Load::Failed(_)));
        assert!(m.failed());
        assert!(m.logs.iter().any(|l| l.contains("error page=home retry")));
        f.fail.clear();
        m.enter(t);
        assert_eq!(m.home.sections[0].load, Load::Loading);
        settle(&mut m, &f, t);
        assert_eq!(m.home.sections[0].load, Load::Ready);
    }

    #[test]
    fn loader_one_per_kind() {
        struct Slow(std::sync::Mutex<Vec<String>>);
        impl Source for Slow {
            fn home(&self, _: usize, _: usize) -> Res<Home> {
                Err(CatalogError::Network)
            }
            fn row_op(&self, _: &Row, _: u32, _: usize, _: usize) -> Res<RowOutcome> {
                Err(CatalogError::Network)
            }
            fn details(&self, _: &str) -> Res<Details> {
                Err(CatalogError::Network)
            }
            fn seasons(&self, _: &str) -> Res<Vec<Season>> {
                Err(CatalogError::Network)
            }
            fn episodes(&self, _: &str, _: u32) -> Res<Page<Episode>> {
                Err(CatalogError::Network)
            }
            fn search(&self, term: &str, _: u32) -> Res<Page<TitleRef>> {
                self.0.lock().unwrap().push(term.to_string());
                std::thread::sleep(Duration::from_millis(100));
                Ok(Page { items: Vec::new(), next: None })
            }
            fn continue_watching(&self) -> Res<Option<Row>> {
                Ok(None)
            }
        }
        let src = Arc::new(Slow(Default::default()));
        let mut l = Loader::new(netflix(src.clone()), Arc::new(|| {}));
        for (i, t) in ["a", "b", "c"].iter().enumerate() {
            l.submit(Job::Search { service: ServiceId::Netflix, term: t.to_string() }, i as u64);
        }
        let mut got = Vec::new();
        let t0 = Instant::now();
        while got.len() < 2 && t0.elapsed() < Duration::from_secs(5) {
            got.extend(l.poll().into_iter().map(|d| d.pgen));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(got, vec![0, 2]);
        assert_eq!(*src.0.lock().unwrap(), vec!["a".to_string(), "c".to_string()]);
        assert!(l.idle());
    }

    /// F1: row page requests of other rows wait in a FIFO queue; none is lost.
    #[test]
    fn row_requests_queue_per_row() {
        let mut f = fake();
        f.delay = Duration::from_millis(50);
        let src: Arc<FakeSource> = Arc::new(f);
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix], t);
        m.home.vis_cols = 5;
        settle(&mut m, src.as_ref(), t);
        let mut l = Loader::new(netflix(src.clone()), Arc::new(|| {}));
        // Rows A, B, C: each scrolled so its end is in view, one after the other.
        let rows = [1usize, 2, 3];
        let before: Vec<usize> = rows.iter().map(|&i| m.home.rows[i].row.items.len()).collect();
        for &i in &rows {
            m.home.rows[i].left = 15;
            m.maybe_more(i, t);
            for (job, g) in m.out.drain(..) {
                l.submit(job, g);
            }
        }
        assert!(rows.iter().all(|&i| m.home.rows[i].loading));
        assert_eq!(l.waiting(), 1, "C waits while A and B run (REQ-BRW-013)");
        // Same row again while waiting: replaces its own entry, no second entry.
        l.submit(Job::Row { service: ServiceId::Netflix, index: 3, row: m.home.rows[3].row.clone(), from: 20 }, m.generation((Slot::Home, Some(ServiceId::Netflix))));
        assert_eq!(l.waiting(), 1);
        let t0 = Instant::now();
        let mut done = 0;
        while (done < 3 || !l.idle()) && t0.elapsed() < Duration::from_secs(5) {
            for d in l.poll() {
                done += 1;
                m.apply(d, Instant::now());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(l.idle() && l.waiting() == 0);
        for (k, &i) in rows.iter().enumerate() {
            let r = &m.home.rows[i];
            assert!(!r.loading, "row {i} still loading");
            assert!(r.row.items.len() > before[k], "row {i} got its next page");
        }
        // A new home request empties the row queue: rows 4 and 5 run, 6 waits.
        for (i, r) in m.home.rows.iter().enumerate().take(7).skip(4) {
            l.submit(Job::Row { service: ServiceId::Netflix, index: i, row: r.row.clone(), from: 20 }, 0);
        }
        assert_eq!(l.waiting(), 1);
        l.submit(Job::Home(ServiceId::Netflix), 0);
        assert_eq!(l.waiting(), 0);
    }

    /// REQ-BRW-013 (1)～(3): the prefetch decision, 6 cards a screen, 45 loaded. (4) is the
    /// `Loader`'s (`prefetch_two_requests_at_once`).
    #[test]
    fn prefetch_decision() {
        // (1) First card 33 (left 32): 7 cards right of the view, request. First card 27: 13, none.
        assert_eq!((ahead(32, 6, 45), prefetch(32, 6, 45, true, false)), (7, true));
        assert_eq!((ahead(26, 6, 45), prefetch(26, 6, 45, true, false)), (13, false));
        // The edge: 12 cards (2 screens) right, none; 11, request.
        assert_eq!((ahead(27, 6, 45), prefetch(27, 6, 45, true, false)), (12, false));
        assert_eq!((ahead(28, 6, 45), prefetch(28, 6, 45, true, false)), (11, true));
        // (2) A request of the row on its way, or (3) failed: none. (3) No next page: none.
        assert!(!prefetch(32, 6, 45, true, true));
        assert!(!prefetch(32, 6, 45, false, false));
        // At the last loaded card: 0 right, request.
        assert_eq!((ahead(40, 6, 45), prefetch(40, 6, 45, true, false)), (0, true));
    }

    /// A model whose rows 1, 2, 3 have 45 loaded cards and a next page; 6 cards a screen.
    fn rows_45() -> (Model, Instant) {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        m.home.vis_cols = 6;
        for (i, r) in m.home.rows.iter_mut().enumerate().take(4).skip(1) {
            let all = f.row_op(&r.row, 20, HOME_ROWS, PER_ROW).ok();
            if let Some(RowOutcome::Page(p)) = all {
                r.row.items.extend(p.items);
            }
            r.row.items.truncate(45);
            r.row.length = r.row.length.max(90);
            r.next = Some(45);
            assert_eq!(r.row.items.len(), 45, "row {i}");
        }
        m.out.clear();
        m.logs.clear();
        (m, t)
    }

    fn row_jobs(m: &Model) -> Vec<usize> {
        m.out.iter().filter_map(|(j, _)| j.row_key().map(|k| k.2)).collect()
    }

    /// REQ-BRW-013 (1)～(3) on the model: the drag of a row asks once, at the row's target.
    #[test]
    fn prefetch_model_once_per_row() {
        let (mut m, t) = rows_45();
        m.drag_row(1, 26.0, t);
        assert!(row_jobs(&m).is_empty(), "13 right of the view: none");
        m.drag_row(1, 32.0, t);
        assert_eq!(row_jobs(&m), [1]);
        assert!(m.logs.iter().any(|l| l.ends_with("row=1 request from=45 ahead=7")), "{:?}", m.logs);
        // (2) On its way: no second one, also at the end.
        m.drag_row(1, 39.0, t);
        assert_eq!(row_jobs(&m), [1]);
        // (3) Failed: none until the right key at the row end.
        let r = &mut m.home.rows[2];
        (r.failed, r.left) = (true, 0);
        m.drag_row(2, 32.0, t);
        assert_eq!(row_jobs(&m), [1]);
        // No next page: none.
        m.home.rows[3].next = None;
        m.drag_row(3, 32.0, t);
        assert_eq!(row_jobs(&m), [1]);
    }

    /// REQ-BRW-013 (4): three rows ask at once; two run, the third starts when one came.
    #[test]
    fn prefetch_two_requests_at_once() {
        let (mut m, t) = rows_45();
        for i in 1..=3 {
            m.drag_row(i, 32.0, t);
        }
        assert_eq!(row_jobs(&m), [1, 2, 3]);
        let (started_tx, started) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let src = Arc::new(HeldRows { inner: fake(), started: Mutex::new(started_tx), release: Mutex::new(release_rx) });
        let mut l = Loader::new(netflix(src), Arc::new(|| {}));
        m.submit_jobs(&mut l, t);
        assert!(m.logs.iter().any(|l| l.ends_with("row=2 request from=45 ahead=7")), "{:?}", m.logs);
        assert!(m.logs.iter().any(|l| l.ends_with("row=3 request from=45 ahead=7 queued")), "{:?}", m.logs);
        // No page switch: the waiting job stays.
        m.submit_jobs(&mut l, t);
        assert!(!m.logs.iter().any(|l| l.contains("loader drop stale")), "{:?}", m.logs);
        let wait = Duration::from_secs(10);
        let mut first = [started.recv_timeout(wait).unwrap(), started.recv_timeout(wait).unwrap()];
        first.sort();
        assert_eq!(first, [m.home.rows[1].row.rank, m.home.rows[2].row.rank]);
        assert_eq!(l.waiting(), 1, "the third waits");
        assert!(started.recv_timeout(Duration::from_millis(200)).is_err(), "no third one runs");
        release.send(()).unwrap();
        let t0 = Instant::now();
        let mut done = Vec::new();
        while done.is_empty() && t0.elapsed() < wait {
            done = l.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(done.len(), 1);
        assert_eq!(started.recv_timeout(wait), Ok(m.home.rows[3].row.rank), "the third starts after one came");
        assert_eq!(l.waiting(), 0);
        drop(release);
        while !l.idle() && t0.elapsed() < wait {
            l.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(l.idle());
    }

    /// TD-LOADER-STALE: rows 1 and 2 run, row 3 waits (`HeldRows`); then `leave` runs.
    /// Returns the loader, the started rows, and the release of the running ones.
    fn stale_setup(leave: impl FnOnce(&mut Model, Instant)) -> (Model, Instant, Loader, Receiver<usize>, Sender<()>) {
        let (mut m, t) = rows_45();
        m.set_pages(ServiceId::Netflix, vec![NavPage::Shows]);
        for i in 1..=3 {
            m.drag_row(i, 32.0, t);
        }
        let (started_tx, started) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let src = Arc::new(HeldRows { inner: fake(), started: Mutex::new(started_tx), release: Mutex::new(release_rx) });
        let mut l = Loader::new(netflix(src), Arc::new(|| {}));
        m.submit_jobs(&mut l, t);
        let wait = Duration::from_secs(10);
        let mut first = [started.recv_timeout(wait).unwrap(), started.recv_timeout(wait).unwrap()];
        first.sort();
        assert_eq!(first, [m.home.rows[1].row.rank, m.home.rows[2].row.rank]);
        assert_eq!(l.waiting(), 1, "the third waits");
        leave(&mut m, t);
        m.submit_jobs(&mut l, t);
        (m, t, l, started, release)
    }

    /// TD-LOADER-STALE: after the switch, the waiting row job is gone (one log line) and does
    /// not start when the running ones came; no row request reaches the source after them.
    fn assert_dropped(m: &mut Model, l: &mut Loader, started: &Receiver<usize>, release: Sender<()>) {
        assert_eq!(m.logs.iter().filter(|l| l.ends_with("loader drop stale rows=1")).count(), 1, "{:?}", m.logs);
        assert!(l.rows.iter().all(|(j, _)| j.row_key().is_none()), "no waiting row job");
        drop(release);
        let t0 = Instant::now();
        while !l.idle() && t0.elapsed() < Duration::from_secs(10) {
            for d in l.poll() {
                m.apply(d, Instant::now());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(l.idle());
        assert!(started.recv_timeout(Duration::from_millis(200)).is_err(), "the third did not start");
    }

    #[test]
    fn stale_rows_dropped_at_page_switch() {
        let (mut m, t, mut l, started, release) = stale_setup(|m, t| m.open_page(NavPage::Shows, t));
        assert_dropped(&mut m, &mut l, &started, release);
        // The dropped row is back on the screen: not loading; right past the threshold it asks
        // again. The rows that ran got their pages (their tab was not shown: `with_tab`).
        m.show_home_tab(t);
        let r = &m.home.rows[3];
        assert!(!r.loading && r.asked.is_none(), "row 3 not stuck loading");
        assert!([1, 2].iter().all(|&i| m.home.rows[i].row.items.len() > 45 && !m.home.rows[i].loading));
        m.out.clear();
        m.drag_row(3, 33.0, t);
        assert_eq!(row_jobs(&m), [3]);
        m.submit_jobs(&mut l, t);
        assert_eq!(started.recv_timeout(Duration::from_secs(10)), Ok(m.home.rows[3].row.rank), "row 3 asks again");
    }

    #[test]
    fn stale_rows_dropped_at_profile_switch() {
        let (mut m, _, mut l, started, release) = stale_setup(|m, t| m.profile_changed(ServiceId::Netflix, t));
        assert_dropped(&mut m, &mut l, &started, release);
    }

    #[test]
    fn stale_rows_dropped_when_leaving() {
        let (mut m, t, mut l, started, release) = stale_setup(|m, _| m.away = true);
        assert_dropped(&mut m, &mut l, &started, release);
        // Back on the browse view: row 3 asks again past the threshold.
        m.away = false;
        assert!(!m.home.rows[3].loading);
        m.drag_row(3, 33.0, t);
        assert_eq!(row_jobs(&m), [3]);
    }

    /// TD-LOADER-STALE: ` queued` comes from the `Loader`: two rows of another tab run, so a
    /// request of the shown tab waits (no row of the shown tab is loading).
    #[test]
    fn queued_suffix_from_loader() {
        let (mut m, t) = rows_45();
        let src: Arc<FakeSource> = Arc::new(fake());
        let mut l = Loader::new(netflix(src), Arc::new(|| {}));
        let page_row = |i: usize| (ServiceId::Netflix, Some(NavPage::Shows), i);
        l.rows_run = vec![page_row(0), page_row(1)];
        m.drag_row(1, 32.0, t);
        assert!(m.home.rows.iter().filter(|r| r.loading).count() == 1);
        m.submit_jobs(&mut l, t);
        assert!(m.logs.iter().any(|l| l.ends_with("row=1 request from=45 ahead=7 queued")), "{:?}", m.logs);
        assert_eq!(l.waiting(), 1);
        // One of them came: the next request of the shown tab starts at once (no suffix).
        l.rows_run = vec![page_row(0)];
        l.rows.clear();
        m.home.rows[1].loading = false;
        m.logs.clear();
        m.drag_row(2, 32.0, t);
        m.submit_jobs(&mut l, t);
        assert!(m.logs.iter().any(|l| l.ends_with("row=2 request from=45 ahead=7")), "{:?}", m.logs);
    }

    /// REQ-BRW-013 (5): a fling asks at its target, while the row still shows the cards before
    /// the edge.
    #[test]
    fn prefetch_fling_target() {
        let (mut m, t) = rows_45();
        let mut a = crate::browse_scroll::ScrollAnim::at(20.0);
        let kept = m.drag_row(1, 34.4, t);
        let target = m.home.rows[1].left as f32;
        a.fling(kept, Duration::from_millis(900), target, crate::theme::scroll::STEP, t);
        let pos = a.pos(t + Duration::from_millis(30));
        assert!(ahead(pos as usize, 6, 45) >= 12, "the row is still before the edge: {pos}");
        assert_eq!(a.target(), 34.0);
        assert_eq!(row_jobs(&m), [1]);
    }

    /// REQ-BRW-013 (6): the next page comes: first card, focus and scroll target stay; `loaded`
    /// with its time; at the last loaded card before it, one `end wait`.
    #[test]
    fn prefetch_arrival_keeps_view() {
        let f = fake();
        let (mut m, t) = rows_45();
        m.home.focus = 1;
        for _ in 0..33 {
            m.move_focus(Dir::Right, t);
        }
        let r = &m.home.rows[1];
        assert_eq!((r.col, r.left, r.loading), (33, 28, true));
        // To the last loaded card: one `end wait`.
        for _ in 0..15 {
            m.move_focus(Dir::Right, t);
        }
        let r = &m.home.rows[1];
        assert_eq!((r.col, r.left), (44, 39));
        assert_eq!(m.logs.iter().filter(|l| l.ends_with("row=1 end wait")).count(), 1);
        let mut a = crate::browse_scroll::ScrollAnim::at(30.0);
        a.scroll_to(39.0, crate::theme::scroll::STEP, t);
        let jobs = std::mem::take(&mut m.out);
        assert_eq!(jobs.len(), 1, "{jobs:?}");
        let later = t + Duration::from_millis(250);
        for (job, pgen) in jobs {
            let reply = run_job(&f, &job);
            m.apply(Done { job, pgen, reply }, later);
        }
        let r = &m.home.rows[1];
        assert_eq!((r.row.items.len(), r.col, r.left, r.loading, m.home.focus), (90, 44, 39, false, 1));
        assert!(!a.follow(r.left as f32), "the animation target stays");
        assert!(m.logs.iter().any(|l| l.ends_with("row=1 loaded from=45 count=45 ms=250 total=90 next=- left=39 col=44")), "{:?}", m.logs);
        // The next move goes on to the right.
        m.move_focus(Dir::Right, later);
        assert_eq!(m.home.rows[1].col, 45);
    }

    /// REQ-BRW-013 (12): moving down the page only asks for nothing.
    #[test]
    fn prefetch_not_for_rows_passed() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        m.home.vis_cols = 9;
        m.out.clear();
        for _ in 0..30 {
            m.move_focus(Dir::Down, t);
        }
        for _ in 0..30 {
            m.move_focus(Dir::Up, t);
        }
        m.wheel_scroll(5000.0, t);
        m.wheel_scroll(-5000.0, t);
        assert!(row_jobs(&m).is_empty(), "{:?}", m.out);
        assert!(!m.logs.iter().any(|l| l.contains(" request ")));
    }

    /// `FakeSource` whose row requests report their row on `started`, then block until
    /// `release` drops. A started row job stays busy until the test releases it, so `idle()`
    /// does not depend on thread timing (DEF-FLAKY-ROW).
    struct HeldRows {
        inner: FakeSource,
        started: Mutex<Sender<usize>>,
        release: Mutex<Receiver<()>>,
    }

    impl Source for HeldRows {
        fn home(&self, rows: usize, per_row: usize) -> Res<Home> {
            self.inner.home(rows, per_row)
        }
        fn row_op(&self, old: &Row, from: u32, rows: usize, per_row: usize) -> Res<RowOutcome> {
            let _ = self.started.lock().unwrap().send(old.rank);
            let _ = self.release.lock().unwrap().recv();
            self.inner.row_op(old, from, rows, per_row)
        }
        fn details(&self, id: &str) -> Res<Details> {
            self.inner.details(id)
        }
        fn seasons(&self, show_id: &str) -> Res<Vec<Season>> {
            self.inner.seasons(show_id)
        }
        fn episodes(&self, season_id: &str, from: u32) -> Res<Page<Episode>> {
            self.inner.episodes(season_id, from)
        }
        fn search(&self, term: &str, from: u32) -> Res<Page<TitleRef>> {
            self.inner.search(term, from)
        }
        fn continue_watching(&self) -> Res<Option<Row>> {
            self.inner.continue_watching()
        }
    }

    /// B3 review N6: a `Refreshed` row reply empties the row queue (no second reset).
    #[test]
    fn refreshed_row_empties_queue() {
        let f = fake();
        let home = f.home(HOME_ROWS, PER_ROW).unwrap();
        let (started_tx, started) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let src = Arc::new(HeldRows { inner: f, started: Mutex::new(started_tx), release: Mutex::new(release_rx) });
        let mut l = Loader::new(netflix(src), Arc::new(|| {}));
        let row = |i: usize| Job::Row { service: ServiceId::Netflix, index: i, row: home.rows[i].clone(), from: 20 };
        let key = |i: usize| row(i).row_key().unwrap();
        // Rows 1 and 0 "run" (no thread): `ROW_JOBS` run, so rows 2 and 3 wait.
        l.rows_run = vec![key(1), key(0)];
        l.submit(row(2), 0);
        l.submit(row(3), 0);
        assert_eq!(l.waiting(), 2);
        let reply = Reply::Row(Ok(RowOutcome::Refreshed { home: home.clone(), index: 1, matched: true, page: Page { items: Vec::new(), next: None } }));
        l.tx.send(Done { job: row(1), pgen: 0, reply }).unwrap();
        let done = l.poll();
        assert_eq!(done.len(), 1);
        assert_eq!(l.waiting(), 0, "queued rows dropped");
        assert_eq!(l.rows_run, [key(0)], "no old row job started");
        // A plain page keeps the queue: the next row job starts.
        l.rows_run = vec![key(1), key(0)];
        l.submit(row(2), 0);
        let reply = Reply::Row(Ok(RowOutcome::Page(Page { items: Vec::new(), next: None })));
        l.tx.send(Done { job: row(1), pgen: 0, reply }).unwrap();
        l.poll();
        assert_eq!(l.waiting(), 0);
        l.rows_run.retain(|k| *k != key(0));
        // Row 2's job is held in `row_op`: its reply cannot arrive before `release` drops.
        assert!(!l.idle(), "row 2 started");
        assert_eq!(started.recv_timeout(Duration::from_secs(10)), Ok(2), "row 2 job running");
        // Released, row 2's reply frees the kind.
        drop(release);
        let t0 = Instant::now();
        let mut got = Vec::new();
        while got.is_empty() && t0.elapsed() < Duration::from_secs(10) {
            got = l.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(&got[..], [Done { job: Job::Row { service: ServiceId::Netflix, index: 2, .. }, .. }]), "row 2 reply");
        assert!(l.idle());
    }

    /// B3 review N7: a failed thread start frees the kind and sends an error reply.
    #[test]
    fn spawn_failure_frees_kind() {
        let src: Arc<FakeSource> = Arc::new(fake());
        let mut l = Loader::new(netflix(src), Arc::new(|| {}));
        l.fail_spawn = true;
        l.submit(Job::Details(TitleKey::netflix(81014)), 7);
        assert!(l.idle(), "busy reset");
        let done = l.poll();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].pgen, 7);
        assert!(matches!(&done[0].reply, Reply::Details(Err(CatalogError::Api(m))) if m.contains("cannot start")));
        // The kind works again.
        l.submit(Job::Details(TitleKey::netflix(81014)), 8);
        let t0 = Instant::now();
        let mut got = Vec::new();
        while got.is_empty() && t0.elapsed() < Duration::from_secs(5) {
            got = l.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(&got[0].reply, Reply::Details(Ok(_))));
    }

    /// TD-MULTISRC: a job goes to the source of its service; no source gives an error reply.
    #[test]
    fn job_without_source_fails() {
        let mut l = Loader::new(Sources::new(), Arc::new(|| {}));
        l.submit(Job::Details(TitleKey::netflix(81014)), 3);
        let t0 = Instant::now();
        let mut got = Vec::new();
        while got.is_empty() && t0.elapsed() < Duration::from_secs(5) {
            got = l.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(&got[..], [Done { pgen: 3, reply: Reply::Details(Err(CatalogError::Api(m))), .. }] if m == "no source for service netflix"));
        assert!(l.idle());
    }

    /// Start position and catalog ids of a play request (B4-WIRE, REQ-BRW-023).
    #[test]
    fn play_title_start_position() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        // "Continue watching" col 3: a movie with a bookmark on the item (1140 s), none in the details.
        m.click_home(0, 3, t);
        settle(&mut m, &f, t);
        let d = m.details.as_ref().unwrap();
        let (id, item_bm) = (d.item.id.clone(), d.item.bookmark_s);
        assert_eq!((d.item.kind, item_bm), (Kind::Movie, Some(1140)));
        let req = play_req(&id, &id);
        let id: u64 = id.parse().unwrap();
        assert_eq!(m.play_title(&req), playreport::Title { video_id: id, start_s: 1140, ..Default::default() });
        // The details bookmark wins; at or after the credits: from 0.
        let data = m.details.as_mut().unwrap().data.as_mut().unwrap();
        data.bookmark_s = Some(60);
        data.credits_offset_s = Some(4000);
        data.track_id = Some(7);
        data.request_id = Some("r".into());
        assert_eq!(m.play_title(&req), playreport::Title { video_id: id, track_id: Some(7), request_id: Some("r".into()), start_s: 60, in_my_list: false });
        m.details.as_mut().unwrap().data.as_mut().unwrap().bookmark_s = Some(4000);
        assert_eq!(m.play_title(&req).start_s, 0);
        // An episode: its own bookmark only.
        // (The show's item bookmark, 120 s, is not used: which episode it is for is not known.)
        m.back(t);
        m.click_home(0, 0, t);
        settle(&mut m, &f, t);
        settle(&mut m, &f, t);
        let show = m.details.as_ref().unwrap();
        assert_eq!(show.item.kind, Kind::Show);
        let (sid, eid) = (show.item.id.clone(), show.episodes[0].id.clone());
        // Fixture: season 1 episode 1 has a bookmark of 60 s; episode 2 has none.
        assert_eq!(m.play_title(&play_req(&eid, &sid)).start_s, 60);
        let e2 = m.details.as_ref().unwrap().episodes[1].id.clone();
        assert_eq!(m.play_title(&play_req(&e2, &sid)).start_s, 0);
        m.details.as_mut().unwrap().episodes[0].bookmark_s = Some(30);
        assert_eq!(m.play_title(&play_req(&eid, &sid)).start_s, 30);
        // Episodes use the watched rule too (B4-FIX N5): runtime 3000, credits 2900: watched at 2850.
        let ep = &mut m.details.as_mut().unwrap().episodes[0];
        (ep.runtime_s, ep.credits_offset_s, ep.bookmark_s) = (Some(3000), Some(2900), Some(2849));
        assert_eq!(m.play_title(&play_req(&eid, &sid)).start_s, 2849);
        m.details.as_mut().unwrap().episodes[0].bookmark_s = Some(2850);
        assert_eq!(m.play_title(&play_req(&eid, &sid)).start_s, 0);
        // No credits: watched at 90 % of the runtime (2700).
        let ep = &mut m.details.as_mut().unwrap().episodes[0];
        (ep.credits_offset_s, ep.bookmark_s) = (None, Some(2700));
        assert_eq!(m.play_title(&play_req(&eid, &sid)).start_s, 0);
        m.details.as_mut().unwrap().episodes[0].bookmark_s = Some(2699);
        assert_eq!(m.play_title(&play_req(&eid, &sid)).start_s, 2699);
    }

    /// Control bar text (REQ-UX-020): the movie's title; the show's title with the episode's
    /// season, number and name.
    #[test]
    fn bar_title_from_details() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        assert_eq!(m.bar_title(&play_req("1", "1")), ui::BarTitle::default());
        m.click_home(0, 3, t);
        settle(&mut m, &f, t);
        let d = m.details.as_ref().unwrap();
        let (id, name) = (d.item.id.clone(), d.data.as_ref().map_or(d.item.title.clone(), |x| x.title.clone()));
        assert_eq!(m.bar_title(&play_req(&id, &id)), ui::BarTitle::movie(name));
        m.back(t);
        m.click_home(0, 0, t);
        settle(&mut m, &f, t);
        settle(&mut m, &f, t);
        let show = m.details.as_ref().unwrap();
        let e = show.episodes[1].clone();
        let name = show.data.as_ref().map_or(show.item.title.clone(), |x| x.title.clone());
        let b = m.bar_title(&play_req(&e.id, &show.item.id));
        assert_eq!(b, ui::BarTitle { title: Some(name), season: Some(e.season), episode: Some(e.number), episode_title: Some(e.title) });
        assert!(b.text().contains(&format!("第 {} 季第 {} 集", e.season, e.number)));
    }

    /// Enter on the details page asks to play: the movie, or the focused episode.
    #[test]
    fn play_request_targets() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        let (ri, ci) = (1, 0);
        m.click_home(ri, ci, t);
        settle(&mut m, &f, t);
        let movie = m.details.as_ref().unwrap().item.id.clone();
        assert_eq!(m.details.as_ref().unwrap().item.kind, Kind::Movie);
        m.enter(t);
        assert_eq!(m.play.take(), Some(play_req(&movie, &movie)));
        m.back(t);
        // A show: episode 2 of season 2.
        m.click_home(0, 0, t);
        let show = m.details.as_ref().unwrap().item.id.clone();
        m.enter(t);
        assert_eq!(m.play, None, "no episodes yet");
        settle(&mut m, &f, t);
        m.move_focus(Dir::Right, t);
        settle(&mut m, &f, t);
        m.move_focus(Dir::Down, t);
        m.move_focus(Dir::Down, t);
        let ep = m.details.as_ref().unwrap().episodes[2].id.clone();
        m.enter(t);
        assert_eq!(m.play.take(), Some(play_req(&ep, &show)));
        // Back from the playback: same page, season and episode; the details are read again.
        m.after_play(t);
        let d = m.details.as_ref().unwrap();
        assert_eq!((m.page(), d.season, d.ep_focus), (PageKind::Details, 1, 2));
        assert!(m.out.iter().any(|(j, _)| *j == Job::Details(TitleKey::new(ServiceId::Netflix, show.as_str()))));
        settle(&mut m, &f, t);
        assert!(m.logs.last().unwrap().contains("page=details ready"));
        // A click on an episode focuses and plays it.
        m.request_play(Some(4), t);
        assert_eq!(m.details.as_ref().unwrap().ep_focus, 4);
        assert_eq!(m.play.map(|p| p.id), Some(TitleKey::new(ServiceId::Netflix, m.details.as_ref().unwrap().episodes[4].id.as_str())));
    }

    /// DEF-PLAY-END-MOVIE: the ways out of the post-play screen go back to the page before the
    /// play (`Esc`, "返回瀏覽", `Enter`), `Q` ends the program; a movie played from its details
    /// page comes back to the same details page.
    #[test]
    fn post_play_back_to_details() {
        assert_eq!(after_close("Esc"), AfterClose::Back);
        assert_eq!(after_close("post-play-click"), AfterClose::Back);
        assert_eq!(after_close("post-play-Enter"), AfterClose::Back);
        assert_eq!(after_close("ended"), AfterClose::Back);
        assert_eq!(after_close(ui::QUIT), AfterClose::Quit);
        assert_eq!(after_close("exit"), AfterClose::Ends);
        assert_eq!(after_close("Ctrl-C"), AfterClose::Ends);
        let f = fake();
        let (mut m, t) = ready_model(&f);
        m.click_home(1, 0, t);
        settle(&mut m, &f, t);
        let movie = m.details.as_ref().unwrap().item.id.clone();
        assert_eq!(m.details.as_ref().unwrap().item.kind, Kind::Movie);
        let stack = m.stack.clone();
        m.enter(t);
        assert_eq!(m.play.take(), Some(play_req(&movie, &movie)));
        m.after_play(t);
        assert_eq!(m.page(), PageKind::Details);
        assert_eq!(m.stack, stack);
        assert_eq!(m.details.as_ref().unwrap().item.id, movie);
    }

    /// UX-SKIP: the intro of `titles-ux-skip.json` (movie and episode 1: 10-40 s, the others
    /// none) reaches the playing screen (`play_intro`).
    #[test]
    fn skip_intro_from_fixture() {
        let f = fake();
        let hits = f.search("片頭測試", 0).unwrap().items;
        let ids: Vec<&str> = hits.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids.len(), 3, "{ids:?}");
        let (mut m, t) = ready_model(&f);
        for (id, want) in [("89501", Some((10, 40))), ("89502", None)] {
            m.open_details(ServiceId::Netflix, hits.iter().find(|h| h.id == id).unwrap().clone(), t);
            settle(&mut m, &f, t);
            assert_eq!(m.play_intro(&play_req(id, id)), want, "movie {id}");
            m.back(t);
        }
        m.open_details(ServiceId::Netflix, hits.iter().find(|h| h.id == "89503").unwrap().clone(), t);
        settle(&mut m, &f, t);
        assert_eq!(m.play_intro(&play_req("89503101", "89503")), Some((10, 40)));
        assert_eq!(m.play_intro(&play_req("89503102", "89503")), None);
        // A pair that is not `[start, end]` with start < end: no intro.
        for bad in [r#"{"intro_s": [40, 10]}"#, r#"{"intro_s": [10]}"#, r#"{"intro_s": [1, 2, 3]}"#, r#"{"intro_s": "10-40"}"#, "{}"] {
            assert_eq!(jrange(&serde_json::from_str(bad).unwrap(), "intro_s"), None, "{bad}");
        }
    }

    /// UX-NEXT: the test show of `titles-ux-next.json` (2 seasons of 4 episodes, credits at
    /// 20 s) is found by search; the episodes of the playing screen and the next-episode picks.
    #[test]
    fn next_episode_flow() {
        use crate::player_next::NextPick;
        let f = fake();
        let hits = f.search("接力測試", 0).unwrap().items;
        assert_eq!(hits.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["89001"]);
        let (mut m, t) = ready_model(&f);
        m.open_details(ServiceId::Netflix, hits[0].clone(), t);
        settle(&mut m, &f, t);
        let d = m.details.as_ref().unwrap();
        assert_eq!((d.seasons.len(), d.episodes.len()), (2, 4));
        // Episode 1: 4 episodes, the next season, credits at 20 s, the count passed on.
        let ep = |m: &Model, i: usize| m.details.as_ref().unwrap().episodes[i].id.clone();
        let e = m.play_episodes(&play_req(&ep(&m, 0), "89001"), 2).unwrap();
        assert_eq!((e.season.as_str(), e.list.len(), e.current, e.next_season.as_deref(), e.credits_s, e.unattended), ("第 1 季", 4, 0, Some("第 2 季"), Some(20), 2));
        assert_eq!(e.next(), Some(NextPick::Episode(1)));
        // A pick plays that episode of the page.
        m.play_next(NextPick::Episode(1), 1, t);
        assert_eq!(m.play.take(), Some(play_req(&ep(&m, 1), "89001")));
        assert_eq!(std::mem::take(&mut m.play_unattended), 1);
        assert_eq!(m.details.as_ref().unwrap().ep_focus, 1);
        // Last episode of season 1: the next season loads, then its episode 1 plays.
        assert_eq!(m.play_episodes(&play_req(&ep(&m, 3), "89001"), 0).unwrap().next(), Some(NextPick::NextSeason));
        m.play_next(NextPick::NextSeason, 2, t);
        assert_eq!(m.play, None, "waits for the episodes of season 2");
        settle(&mut m, &f, t);
        assert_eq!(m.details.as_ref().unwrap().season, 1);
        assert_eq!(m.play.take(), Some(play_req("89000201", "89001")));
        assert_eq!(std::mem::take(&mut m.play_unattended), 2);
        // Last episode of the last season: no next episode.
        let e = m.play_episodes(&play_req("89000204", "89001"), 0).unwrap();
        assert_eq!((e.current, e.next_season.clone(), e.next()), (3, None, None));
        // A movie: no episodes.
        let movie = m.home.rows[1].row.items[0].clone();
        assert_eq!(movie.kind, Kind::Movie);
        m.open_details(ServiceId::Netflix, movie.clone(), t);
        settle(&mut m, &f, t);
        assert_eq!(m.play_episodes(&play_req(&movie.id, &movie.id), 0), None);
    }

    /// A season picked by the user while the next season loads: no play starts by itself.
    #[test]
    fn next_season_cancelled_by_a_season_pick() {
        use crate::player_next::NextPick;
        let f = fake();
        let (mut m, t) = ready_model(&f);
        let show = f.search("接力測試", 0).unwrap().items.remove(0);
        m.open_details(ServiceId::Netflix, show, t);
        settle(&mut m, &f, t);
        m.play_next(NextPick::NextSeason, 2, t);
        m.select_season(0, t);
        settle(&mut m, &f, t);
        assert_eq!((m.play.clone(), m.play_first), (None, None));
    }

    /// REQ-UX-035: the transition screen names the next episode; a next season that does not
    /// load is an error for the transition (retry loads it again, then plays its episode 1).
    #[test]
    fn next_label_and_season_retry() {
        use crate::player_next::NextPick;
        let f = fake();
        let (mut m, t) = ready_model(&f);
        let show = f.search("接力測試", 0).unwrap().items.remove(0);
        m.open_details(ServiceId::Netflix, show, t);
        settle(&mut m, &f, t);
        assert_eq!(m.next_label(NextPick::Episode(1)), "接力測試影集　第 1 季第 2 集　第 2 集：接力 1-2");
        assert_eq!(m.next_label(NextPick::NextSeason), "接力測試影集　第 2 季第 1 集");
        m.play_next(NextPick::NextSeason, 1, t);
        let s = m.details.as_ref().unwrap().seasons[1].clone();
        let d = Done { job: Job::Episodes { season: key(ServiceId::Netflix, &s.id), from: 0 }, pgen: m.generation((Slot::Episodes, None)), reply: Reply::Episodes(Err(CatalogError::Network)) };
        m.out.clear();
        m.apply(d, t);
        assert!(m.next_failed.take().is_some(), "the transition shows the error");
        assert_eq!((m.play.clone(), m.play_first), (None, None));
        // Retry: the same season again, then its first episode with the count.
        let season = m.details.as_ref().unwrap().season;
        assert_eq!(season, 1);
        m.play_season_first(season, 1, t);
        settle(&mut m, &f, t);
        assert_eq!(m.play.take(), Some(play_req("89000201", "89001")));
        assert_eq!(m.play_unattended, 1);
    }

    /// REQ-UX-035: in the transition a failed start shows the error (not the page notice);
    /// back leaves it; nothing to play is an error too.
    #[test]
    fn transit_fail_and_back() {
        use crate::player_next::{NextPick, NextPlay};
        let (mut app, _tx) = start_app();
        let t = Instant::now();
        // No details page: no next episode to play.
        app.transit_start(NextPlay { pick: NextPick::Episode(1), unattended: 0, picked: false }, None, t);
        assert_eq!(app.flow.transit.as_ref().and_then(|x| x.failed.clone()).as_deref(), Some("找不到下一集。"));
        app.flow.transit.as_mut().unwrap().failed = None;
        app.play_failed(play_req("89000102", "89001"), "boom", t);
        assert_eq!(app.flow.transit.as_ref().and_then(|x| x.failed.clone()).as_deref(), Some("boom"));
        assert!(app.model.notice.is_none(), "no page notice in the transition");
        app.transit_back("Esc", t);
        assert!(app.flow.transit.is_none());
        // Out of the transition: the page notice as before.
        app.play_failed(play_req("89000102", "89001"), "boom", t);
        assert!(app.model.notice.is_some());
    }

    /// REQ-UX-036: the start of the next episode in the transition. The postplay data of the
    /// episode before names it: its seamless start, rounded up; not for a panel pick, nor for
    /// another episode, nor before the answer came; a bookmark wins. Out of the transition: none.
    #[test]
    fn next_start_in_the_transition() {
        use crate::catalog::PostPlay;
        use crate::player_next::{NextPick, NextPlay};
        let (mut app, _tx) = start_app();
        let f = fake();
        let (m, t) = ready_model(&f);
        app.model = m;
        let show = f.search("接力測試", 0).unwrap().items.remove(0);
        app.model.open_details(ServiceId::Netflix, show, t);
        settle(&mut app.model, &f, t);
        let (title, ep2) = { let d = app.model.details.as_ref().unwrap(); (d.key.id.clone(), d.episodes[1].id.clone()) };
        let req = play_req(&ep2, &title);
        let set = |app: &App, v: Option<Option<PostPlay>>| app.flow.postplay.lock().unwrap().value = v;
        let pp = |id: &str| Some(Some(PostPlay { next_id: id.into(), next_start_ms: 5922, end_ms: Some(3_653_900) }));
        let start_of = |app: &mut App, picked: bool, v: Option<Option<PostPlay>>| {
            set(app, v);
            app.transit_start(NextPlay { pick: NextPick::Episode(1), unattended: 0, picked }, None, t);
            let r = app.model.play.take().expect("next episode requested");
            assert_eq!(r, req);
            app.next_start(&r, t);
            app.flow.transit = None;
            let s = app.flow.next_start.clone().map(|(k, s)| (k.id, s));
            (s, app.start_work(&r).is_some())
        };
        // Countdown end, "下一集", `N`: the seamless start, 5922 ms is 6 s.
        assert_eq!(start_of(&mut app, false, pp(&ep2)), (Some((ep2.clone(), 6)), true));
        // A panel pick of the same episode: from 0.
        assert_eq!(start_of(&mut app, true, pp(&ep2)).0, Some((ep2.clone(), 0)));
        // Another next id, no data, not read yet: from 0.
        assert_eq!(start_of(&mut app, false, pp("1")).0, Some((ep2.clone(), 0)));
        assert_eq!(start_of(&mut app, false, Some(None)).0, Some((ep2.clone(), 0)));
        assert_eq!(start_of(&mut app, false, None).0, Some((ep2.clone(), 0)));
        // A valid bookmark wins (not watched: runtime 3000 s, no credits position).
        let e = &mut app.model.details.as_mut().unwrap().episodes[1];
        (e.bookmark_s, e.runtime_s, e.credits_offset_s) = (Some(300), Some(3000), None);
        assert_eq!(start_of(&mut app, false, pp(&ep2)).0, Some((ep2.clone(), 300)));
        app.model.details.as_mut().unwrap().episodes[1].bookmark_s = None;
        // A play out of the transition (a pick on the details page): no next start.
        set(&app, pp(&ep2));
        app.next_start(&req, t);
        assert_eq!(app.flow.next_start, None);
        assert_eq!(app.model.play_title(&req).start_s, 0);
        // The prefetch of a play drops the data of the play before; the fake has none.
        app.prefetch_postplay(&req);
        let until = Instant::now() + Duration::from_secs(5);
        while app.flow.postplay.lock().unwrap().value.is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.flow.postplay.lock().unwrap().value, Some(None));
    }

    /// The `start-fail` and `start-delay` test actions of the transition cases.
    #[test]
    fn injected_start() {
        let ok = |_: &AtomicBool| -> StartResult<u8> { Ok(7) };
        let no = AtomicBool::new(false);
        assert_eq!(injected(false, None, ok)(&no), Ok(7));
        assert_eq!(injected(true, None, ok)(&no), Err("測試注入的啟動失敗。".to_string()));
        let t = Instant::now();
        assert_eq!(injected(false, Some(Duration::from_millis(120)), ok)(&no), Ok(7));
        assert!(t.elapsed() >= Duration::from_millis(120));
        // Cancelled during the wait: ends at once.
        let yes = AtomicBool::new(true);
        let t = Instant::now();
        assert_eq!(injected(false, Some(Duration::from_secs(30)), ok)(&yes), Err("cancelled".to_string()));
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    /// The count of `play_next` goes only with the play it starts (review N2): a play the user
    /// starts on the page has 0, also after a `play_next` that did not start (the next season
    /// was cancelled or did not load).
    #[test]
    fn unattended_only_for_play_next() {
        use crate::player_next::NextPick;
        let f = fake();
        let (mut m, t) = ready_model(&f);
        let show = f.search("接力測試", 0).unwrap().items.remove(0);
        m.open_details(ServiceId::Netflix, show.clone(), t);
        settle(&mut m, &f, t);
        // A pick on the page after a next-episode play: 0.
        m.play_next(NextPick::Episode(1), 2, t);
        assert_eq!(m.play_unattended, 2);
        m.request_play(Some(2), t);
        assert_eq!((m.play.take().map(|p| p.id.id), m.play_unattended), (Some("89000103".to_string()), 0));
        // Next season cancelled by a season pick, then a pick on the page: 0.
        m.play_next(NextPick::NextSeason, 2, t);
        m.select_season(0, t);
        settle(&mut m, &f, t);
        m.request_play(Some(0), t);
        assert_eq!((m.play.is_some(), m.play_unattended), (true, 0));
        m.play = None;
        // Next season does not load: no play, no count kept.
        m.play_next(NextPick::NextSeason, 2, t);
        let s = m.details.as_ref().unwrap().seasons[1].clone();
        let d = Done { job: Job::Episodes { season: key(ServiceId::Netflix, &s.id), from: 0 }, pgen: m.generation((Slot::Episodes, None)), reply: Reply::Episodes(Err(CatalogError::Network)) };
        m.out.clear();
        m.apply(d, t);
        assert_eq!((m.play.clone(), m.play_first, m.play_unattended), (None, None, 0));
        // Another details page: its plays have 0.
        m.play_next(NextPick::NextSeason, 2, t);
        m.open_details(ServiceId::Netflix, show, t);
        settle(&mut m, &f, t);
        m.request_play(None, t);
        assert_eq!((m.play.is_some(), m.play_unattended, m.play_first), (true, 0, None));
    }

    /// Playback start states: done, cancelled before the result, cancelled after it.
    #[test]
    fn starter_cancel_states() {
        use std::sync::mpsc::sync_channel;
        let req = play_req("1", "1");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let wait = |s: &mut Starter<u32>| {
            let t0 = Instant::now();
            loop {
                if let Some(r) = s.poll() {
                    return r;
                }
                assert!(t0.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        // Not cancelled: the result goes to poll, nothing to orphan.
        let (otx, orx) = mpsc::channel();
        let o = otx.clone();
        let mut s = Starter::spawn(req.clone(), Instant::now(), |_| Ok(5u32), move |t| o.send(t).unwrap(), wake.clone()).unwrap();
        assert_eq!(wait(&mut s), Ok(5));
        drop(s);
        // Error: the message for the user.
        let o = otx.clone();
        let mut s = Starter::spawn(req.clone(), Instant::now(), |_| Err("no".to_string()), move |t| o.send(t).unwrap(), wake.clone()).unwrap();
        assert_eq!(wait(&mut s), Err("no".into()));
        // Cancelled while the work runs: the work sees the flag; its result goes to orphan.
        let (go_tx, go_rx) = sync_channel::<()>(0);
        let (seen_tx, seen_rx) = mpsc::channel();
        let o = otx.clone();
        let s = Starter::spawn(
            req.clone(),
            Instant::now(),
            move |c| {
                go_rx.recv().unwrap();
                seen_tx.send(c.load(Ordering::SeqCst)).unwrap();
                Ok(7u32)
            },
            move |t| o.send(t).unwrap(),
            wake.clone(),
        )
        .unwrap();
        let (arrived, th) = s.cancel();
        assert_eq!(arrived, None);
        go_tx.send(()).unwrap();
        th.unwrap().join().unwrap();
        assert!(seen_rx.recv().unwrap(), "work saw the cancel");
        assert_eq!(orx.try_recv(), Ok(7), "started engine finished by orphan");
        // Cancelled after the result arrived: the caller gets it, orphan is not called.
        let o = otx.clone();
        let s = Starter::spawn(req.clone(), Instant::now(), |_| Ok(9u32), move |t| o.send(t).unwrap(), wake.clone()).unwrap();
        while s.lock().result.is_none() {
            std::thread::sleep(Duration::from_millis(2));
        }
        let (arrived, th) = s.cancel();
        th.unwrap().join().unwrap();
        assert_eq!(arrived, Some(9));
        assert!(orx.try_recv().is_err());
    }

    /// G7-RETRY: a fake engine of attempt `n`. Attempt 1 gets E123 (no license), the others a
    /// license. `finish` logs, and releases a held license once.
    struct FakeEngine {
        n: u32,
        licensed: bool,
        log: Arc<Mutex<Vec<String>>>,
    }

    fn fake_start(n: u32, log: &Arc<Mutex<Vec<String>>>) -> StartResult<FakeEngine> {
        log.lock().unwrap().push(format!("start {n}"));
        Ok(FakeEngine { n, licensed: n > 1, log: log.clone() })
    }

    fn fake_finish(e: FakeEngine) {
        let mut l = e.log.lock().unwrap();
        l.push(format!("finish {}", e.n));
        if e.licensed {
            l.push(format!("release {}", e.n));
        }
    }

    fn wait_start<T: Send + 'static>(s: &mut Starter<T>) -> StartResult<T> {
        let t0 = Instant::now();
        loop {
            if let Some(r) = s.poll() {
                return r;
            }
            assert!(t0.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// AC1: E123 on attempt 1, success on attempt 2. The old engine is finished before the new
    /// one starts; releases: 0 for the E123 attempt, 1 at the end of the good one.
    #[test]
    fn retry_finishes_old_engine_before_new_start() {
        let req = play_req("1", "1");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let log = Arc::new(Mutex::new(Vec::new()));
        let first = fake_start(1, &log).unwrap();
        let l = log.clone();
        let mut s = Starter::spawn(req.clone(), Instant::now(), retry_work(first, fake_finish, move |_| fake_start(2, &l)), fake_finish, wake).unwrap();
        let second = wait_start(&mut s).unwrap();
        drop(s);
        assert_eq!(*log.lock().unwrap(), ["start 1", "finish 1", "start 2"]);
        fake_finish(second);
        assert_eq!(*log.lock().unwrap(), ["start 1", "finish 1", "start 2", "finish 2", "release 2"]);
    }

    /// AC1: a retry cancelled at any time leaves no engine and no license behind: every started
    /// engine is finished once, every held license released once.
    #[test]
    fn retry_cancel_leaks_nothing() {
        use std::sync::mpsc::sync_channel;
        let req = play_req("1", "1");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let count = |log: &Arc<Mutex<Vec<String>>>, p: &str| log.lock().unwrap().iter().filter(|x| x.starts_with(p)).count();
        // Cancelled before the work ran: the old engine is still finished, nothing new starts.
        let log = Arc::new(Mutex::new(Vec::new()));
        let (go_tx, go_rx) = sync_channel::<()>(0);
        let first = fake_start(1, &log).unwrap();
        let l = log.clone();
        let s = Starter::spawn(
            req.clone(),
            Instant::now(),
            move |c| {
                go_rx.recv().unwrap();
                retry_work(first, fake_finish, move |_| fake_start(2, &l))(c)
            },
            fake_finish,
            wake.clone(),
        )
        .unwrap();
        let (arrived, th) = s.cancel();
        assert!(arrived.is_none());
        go_tx.send(()).unwrap();
        th.unwrap().join().unwrap();
        assert_eq!(*log.lock().unwrap(), ["start 1", "finish 1"]);
        // Cancelled while the new engine starts: it goes to orphan, which finishes it.
        let log = Arc::new(Mutex::new(Vec::new()));
        let (go_tx, go_rx) = sync_channel::<()>(0);
        let first = fake_start(1, &log).unwrap();
        let l = log.clone();
        let s = Starter::spawn(
            req.clone(),
            Instant::now(),
            retry_work(first, fake_finish, move |_| {
                go_rx.recv().unwrap();
                fake_start(2, &l)
            }),
            fake_finish,
            wake.clone(),
        )
        .unwrap();
        while count(&log, "finish 1") == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        let (arrived, th) = s.cancel();
        assert!(arrived.is_none());
        go_tx.send(()).unwrap();
        th.unwrap().join().unwrap();
        assert_eq!(*log.lock().unwrap(), ["start 1", "finish 1", "start 2", "finish 2", "release 2"]);
        // Cancelled after the new engine arrived: the caller gets it and finishes it.
        let log = Arc::new(Mutex::new(Vec::new()));
        let first = fake_start(1, &log).unwrap();
        let l = log.clone();
        let s = Starter::spawn(req.clone(), Instant::now(), retry_work(first, fake_finish, move |_| fake_start(2, &l)), fake_finish, wake).unwrap();
        while s.lock().result.is_none() {
            std::thread::sleep(Duration::from_millis(2));
        }
        let (arrived, th) = s.cancel();
        th.unwrap().join().unwrap();
        fake_finish(arrived.expect("arrived before the cancel"));
        assert_eq!(count(&log, "start"), count(&log, "finish"));
        assert_eq!(count(&log, "release"), 1);
    }

    /// Review F1: the stopper is set before the Ctrl-C check, and a Ctrl-C seen there keeps the
    /// playback screen closed.
    #[test]
    fn ctrl_c_when_start_ends() {
        let order = std::cell::RefCell::new(Vec::new());
        let open = open_after_start(|| order.borrow_mut().push("stopper"), || {
            order.borrow_mut().push("check");
            true
        });
        assert!(!open, "Ctrl-C before the screen: no screen");
        assert_eq!(*order.borrow(), ["stopper", "check"]);
        assert!(open_after_start(|| {}, || false), "no Ctrl-C: the screen opens");
    }

    /// N2: bad fail times in config.json are an error, not a panic.
    #[test]
    fn fake_config_bad_times() {
        let dir = std::env::temp_dir().join(format!("nfb3-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["titles.json", "home.json", FAKE_TITLES_CARD, FAKE_TITLES_LONG] {
            std::fs::copy(fixtures().join(n), dir.join(n)).unwrap();
        }
        for bad in [r#"-1"#, r#"1e300"#, r#""x""#] {
            std::fs::write(dir.join("config.json"), format!(r#"{{"delay_ms": 0, "fail": [{{"op": "home", "from_s": {bad}, "to_s": 5}}]}}"#)).unwrap();
            assert!(FakeSource::load(&dir).is_err(), "from_s {bad}");
        }
        std::fs::write(dir.join("config.json"), r#"{"delay_ms": 0, "fail": [{"op": "home", "from_s": 0, "to_s": 2.5}]}"#).unwrap();
        let f = FakeSource::load(&dir).unwrap();
        assert_eq!(f.fail, vec![FakeFail { op: "home".into(), from: Duration::ZERO, to: Duration::from_millis(2500) }]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// DEF-PLAY-BACK: `tap=<x>,<y>` gives move, press, release at that point, one frame each.
    #[test]
    fn script_tap() {
        assert_eq!(tap_arg(" 40.5, 22"), Some(Pos2::new(40.5, 22.0)));
        for bad in ["", "1", "a,2", "1,2,3", "inf,2", "NaN,1"] {
            assert_eq!(tap_arg(bad), None, "{bad}");
        }
        let p = Pos2::new(10.0, 20.0);
        let [moved, press, release] = click_events(p, egui::PointerButton::Primary);
        assert!(matches!(moved[..], [Event::PointerMoved(q)] if q == p));
        assert!(matches!(press[..], [Event::PointerButton { pos, pressed: true, .. }] if pos == p));
        assert!(matches!(release[..], [Event::PointerButton { pos, pressed: false, .. }] if pos == p));
        // `rtap=` (lead decision 121): the same with the secondary button.
        let [_, press, release] = click_events(p, egui::PointerButton::Secondary);
        assert!(matches!(press[..], [Event::PointerButton { button: egui::PointerButton::Secondary, pressed: true, .. }]));
        assert!(matches!(release[..], [Event::PointerButton { button: egui::PointerButton::Secondary, pressed: false, .. }]));
    }

    /// `key=`: names as before, and modifiers before the name (`shift+f10`, UX-CONTEXT-MENU-BROWSE).
    #[test]
    fn script_key_modifiers() {
        assert_eq!(key_arg("down"), Some((Key::ArrowDown, Modifiers::NONE)));
        assert_eq!(key_arg("Menu"), Some((Key::Menu, Modifiers::NONE)));
        assert_eq!(key_arg("plus"), Some((Key::Plus, Modifiers::NONE)));
        let (k, m) = key_arg("shift+f10").unwrap();
        assert_eq!((k, m.shift, m.ctrl, m.alt), (Key::F10, true, false, false));
        let (k, m) = key_arg("ctrl+alt+q").unwrap();
        assert_eq!((k, m.shift, m.ctrl, m.alt), (Key::Q, false, true, true));
        for bad in ["", "nokey", "super+f10", "shift+", "shift+nokey"] {
            assert_eq!(key_arg(bad), None, "{bad}");
        }
    }

    #[test]
    fn script_items() {
        let s = parse_script("2:key=down; 1.5:text=山城;3:click=1,2;x:key=q;4:text=a:b");
        let v: Vec<_> = s.into_iter().collect();
        assert_eq!(v.len(), 4);
        assert_eq!(v[0], (Duration::from_millis(1500), "text=山城".to_string()));
        assert_eq!(v[3].1, "text=a:b");
        // N1: wheel steps limited to -100..100; bad click values stay (run_script reports them).
        let v: Vec<_> = parse_script("1:wheel=100;2:wheel=-100;3:wheel=101;4:wheel=-5000;5:wheel=x;6:click=a,b").into_iter().map(|(_, a)| a).collect();
        assert_eq!(v, vec!["wheel=100", "wheel=-100", "click=a,b"]);
    }

    /// DEF-RELEASE-LOG: the `play end` wording for each end of the license. Only a released
    /// license writes `license released` (`tools/nflease.py` and qa look for that text).
    #[test]
    fn play_end_license_wording() {
        let ends = [(LicenseEnd::Released, "license released"), (LicenseEnd::NoLicense, "no license"), (LicenseEnd::ReleaseFailed, "license release failed")];
        for (end, text) in ends {
            assert_eq!(end.text(), text);
            assert_eq!(end.text().contains("license released"), end == LicenseEnd::Released, "{end:?}");
        }
    }

    /// Counts `release` calls; `release` returns `.1`.
    struct CountRelease(Arc<AtomicU64>, bool);
    impl nfsource::LicenseProvider for CountRelease {
        fn license(&mut self, _: &mut crate::cdm::Cdm, _: &[u8]) -> Result<()> {
            unreachable!()
        }
        fn release(&mut self) -> bool {
            self.0.fetch_add(1, Ordering::SeqCst);
            self.1
        }
    }

    /// DEF-RELEASE-LOG: no `license` call (cancelled, E123) is `no license`; a license whose
    /// `release` did not run is `license release failed`; `release` (passed on once) is
    /// `license released`; a failed release request is `license release failed`.
    #[test]
    fn license_log_states() {
        let log = LicenseLog::default();
        let calls = Arc::new(AtomicU64::new(0));
        let mut p = log.track(Box::new(CountRelease(calls.clone(), true)), Instant::now(), "1");
        assert_eq!(log.end(), LicenseEnd::NoLicense);
        log.0.store(LICENSE_GOT, Ordering::SeqCst);
        assert_eq!(log.end(), LicenseEnd::ReleaseFailed);
        assert!(p.release());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(log.end(), LicenseEnd::Released);

        let log = LicenseLog::default();
        let mut p = log.track(Box::new(CountRelease(calls.clone(), false)), Instant::now(), "1");
        log.0.store(LICENSE_GOT, Ordering::SeqCst);
        assert!(!p.release());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(log.end(), LicenseEnd::ReleaseFailed);
        let line = play_end_line("81034", "Q", log.end(), 0, 5);
        assert_eq!(line, "play end id=81034 via=Q license release failed report_ms=0 release_ms=5");
        assert!(!line.contains("license released"), "{line}");
    }

    // ---- M1: home sections ----

    fn disney_fake() -> FakeSource {
        FakeSource::load_disney(&fixtures()).unwrap().expect("fixture has the Disney+ fake")
    }

    fn both() -> Sources {
        Sources::from([(ServiceId::Netflix, Arc::new(fake()) as Arc<dyn Source>), (ServiceId::Disney, Arc::new(disney_fake()) as Arc<dyn Source>)])
    }

    /// `settle` with the source of each job's service.
    fn settle_all(m: &mut Model, srcs: &Sources, now: Instant) {
        while !m.out.is_empty() {
            for (job, pgen) in std::mem::take(&mut m.out) {
                let reply = run_job(srcs[&job.service()].as_ref(), &job);
                m.apply(Done { job, pgen, reply }, now);
            }
        }
    }

    /// UX-HOME review nit 1: 設定檔 of the top bar opens the menu of the service `P` gives (the
    /// focused row's), not the one of the first row after `go_home`.
    #[test]
    fn nav_profile_target_before_home() {
        let srcs = both();
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], t);
        settle_all(&mut m, &srcs, t);
        m.home.focus = m.rows_of(ServiceId::Disney).start;
        assert_eq!(m.profile_target(|_| true), Some(ServiceId::Disney));
        assert_eq!(m.nav_profile(|_| true, t), Some(ServiceId::Disney));
        assert_eq!((m.home.focus, m.page()), (0, PageKind::Home));
        assert_eq!(m.profile_target(|_| true), Some(ServiceId::Netflix), "after go_home: the first row's");
        assert_eq!(m.profile_target(|s| s == ServiceId::Netflix), Some(ServiceId::Netflix));
    }

    /// UX-HOME review nit 2: 搜尋 of the top bar on the search page (also under a details page)
    /// keeps the text and the results.
    #[test]
    fn nav_search_keeps_text() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        m.nav_search(t);
        assert_eq!(m.page(), PageKind::Search);
        m.search_edit("海風".into(), t);
        m.tick(t + DEBOUNCE);
        settle(&mut m, &f, t);
        let n = m.search.groups[0].results.len();
        assert!(n > 0);
        m.nav_search(t);
        assert_eq!((m.page(), m.search.text.as_str(), m.search.groups[0].results.len()), (PageKind::Search, "海風", n));
        m.move_focus(Dir::Down, t);
        m.enter(t);
        assert_eq!(m.page(), PageKind::Details);
        m.nav_search(t);
        assert_eq!((m.stack.clone(), m.search.text.as_str()), (vec![PageKind::Home, PageKind::Search], "海風"));
        // From the home page: a new search page, as `/`.
        m.back(t);
        m.nav_search(t);
        assert_eq!((m.page(), m.search.text.as_str()), (PageKind::Search, ""));
    }

    /// UX-HOME review nit 3: the billboard of a `Refreshed` home replaces the one shown.
    #[test]
    fn refreshed_home_updates_billboard() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        assert_eq!(m.home.head.shown().map(|(_, b)| b.item.id.clone()), Some("81005".to_string()));
        let mut home = f.home(HOME_ROWS, PER_ROW).unwrap();
        let mut b = home.billboard.take().unwrap();
        b.item = m.home.rows[1].row.items[0].clone();
        home.billboard = Some(b.clone());
        let job = Job::Row { service: ServiceId::Netflix, index: 1, row: m.home.rows[1].row.clone(), from: PER_ROW as u32 };
        let pgen = m.generation((Slot::Home, Some(ServiceId::Netflix)));
        let reply = Reply::Row(Ok(RowOutcome::Refreshed { home, index: 1, matched: false, page: Page { items: Vec::new(), next: None } }));
        m.apply(Done { job, pgen, reply }, t);
        assert_eq!(m.home.head.shown().map(|(_, x)| x.item.id.clone()), Some(b.item.id.clone()));
        assert_ne!(b.item.id, "81005");
    }

    fn titles_of(m: &Model, service: ServiceId) -> Vec<String> {
        m.home.rows[m.rows_of(service)].iter().flat_map(|r| r.row.items.iter().map(|t| t.title.clone())).collect()
    }

    #[test]
    fn disney_fake_loads_string_ids_and_ranks() {
        let d = disney_fake();
        let h = d.home(HOME_ROWS, PER_ROW).unwrap();
        let got: Vec<(usize, &str)> = h.rows.iter().map(|r| (r.rank, r.name.as_str())).collect();
        assert_eq!(got, [(1, "精選推薦"), (2, "新上架電影"), (5, "影集")]);
        let first = &h.rows[0].items[0];
        assert_eq!((first.id.as_str(), first.title.as_str()), ("entity-00000000-0000-4000-8000-000000000001", "海風少年 1"));
        let show = h.rows[2].items[0].clone();
        assert_eq!(show.kind, Kind::Show);
        assert_eq!(d.details(&show.id).unwrap().season_count, Some(2));
        let seasons = d.seasons(&show.id).unwrap();
        assert_eq!(seasons.len(), 2);
        assert_eq!(d.episodes(&seasons[1].id, 0).unwrap().items.len(), 5);
        // No Disney+ fake in a directory without its home file: only Netflix.
        let dir = std::env::temp_dir().join(format!("nfview-nodisney-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(FakeSource::load_disney(&dir).unwrap().is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// REQ-MSV-001, 002, 003: one section per service, Netflix first, the same title in both.
    #[test]
    fn two_sections_in_order() {
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Disney, ServiceId::Netflix], t);
        let order: Vec<ServiceId> = m.home.sections.iter().map(|s| s.service).collect();
        assert_eq!(order, [ServiceId::Netflix, ServiceId::Disney]);
        let jobs: Vec<Job> = m.out.iter().map(|(j, _)| j.clone()).collect();
        assert_eq!(jobs, [Job::Home(ServiceId::Netflix), Job::Home(ServiceId::Disney)]);
        settle_all(&mut m, &both(), t);
        assert!(m.home.sections.iter().all(|s| s.load == Load::Ready));
        let (n, d) = (m.rows_of(ServiceId::Netflix), m.rows_of(ServiceId::Disney));
        assert_eq!((n.start, n.end, d.end), (0, fake().row_count(), m.home.rows.len()));
        assert_eq!(d.len(), 3);
        let ranks: Vec<usize> = m.home.rows[d.clone()].iter().map(|r| r.row.rank).collect();
        assert_eq!(ranks, [1, 2, 5], "ordered by rank, gaps kept");
        // REQ-MSV-003: not merged, one in each section.
        assert!(titles_of(&m, ServiceId::Netflix).iter().any(|x| x == "海風少年 1"));
        assert!(titles_of(&m, ServiceId::Disney).iter().any(|x| x == "海風少年 1"));
        let lines: Vec<&String> = m.logs.iter().filter(|l| l.contains("section=")).collect();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains("section=netflix ready title=Netflix"));
        assert!(lines[1].contains("section=disney ready title=Disney+ rows=3"));
        // The focus moves down from the last Netflix row into the Disney+ section.
        m.home.focus = n.end - 1;
        m.move_focus(Dir::Down, t);
        assert_eq!(m.home.focus, d.start);
        assert_eq!(m.home.rows[m.home.focus].service, ServiceId::Disney);
        m.enter(t);
        let det = m.details.as_ref().unwrap();
        assert_eq!(det.key.service, ServiceId::Disney);
        assert!(det.key.id.starts_with("entity-"));
    }

    /// REQ-MSV-002: the section that comes back first shows first; a later section of an
    /// earlier service goes above it, and the focus stays on the same row.
    #[test]
    fn late_section_goes_in_its_place() {
        let t = Instant::now();
        let srcs = both();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], t);
        let jobs = std::mem::take(&mut m.out);
        let (nf, dn) = (jobs[0].clone(), jobs[1].clone());
        let reply = run_job(srcs[&ServiceId::Disney].as_ref(), &dn.0);
        m.apply(Done { job: dn.0, pgen: dn.1, reply }, t);
        assert_eq!(m.home.sections[0].load, Load::Loading);
        assert_eq!(m.home.sections[1].load, Load::Ready);
        assert_eq!(m.home.rows.len(), 3);
        assert!(m.logs.iter().any(|l| l.contains("focus row=0 col=0")));
        // Layout: the loading Netflix section stays visible above.
        let lines: Vec<Line> = home_lines(&m, 0.0).into_iter().map(|(l, _)| l).collect();
        assert_eq!(&lines[..4], [Line::Title(0), Line::Status(0), Line::Title(1), Line::Row(0)]);
        m.move_focus(Dir::Down, t);
        m.move_focus(Dir::Right, t);
        let focused = m.home.rows[m.home.focus].row.items[m.home.rows[m.home.focus].col].id.clone();
        // Netflix arrives: its rows go first; the focus stays on the same Disney+ tile.
        let reply = run_job(srcs[&ServiceId::Netflix].as_ref(), &nf.0);
        m.logs.clear();
        m.apply(Done { job: nf.0, pgen: nf.1, reply }, t);
        let n = m.rows_of(ServiceId::Netflix).len();
        assert!(n > 0);
        assert_eq!(m.home.focus, n + 1);
        let r = &m.home.rows[m.home.focus];
        assert_eq!((r.service, r.row.items[r.col].id.clone()), (ServiceId::Disney, focused));
        assert!(m.logs.iter().any(|l| l.contains(&format!("focus row={} col=1", n + 1))), "{:?}", m.logs);
        // Not moved yet: the page starts at the first section when the later one comes in.
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], t);
        let jobs = std::mem::take(&mut m.out);
        for (job, pgen) in jobs.into_iter().rev() {
            let reply = run_job(srcs[&job.service()].as_ref(), &job);
            m.apply(Done { job, pgen, reply }, t);
        }
        assert_eq!((m.home.focus, m.home.top), (0, 0));
        assert_eq!(m.home.rows[0].service, ServiceId::Netflix);
    }

    /// One service fails: only its section shows the error; retry asks only that service again.
    #[test]
    fn failed_section_alone() {
        let mut f = fake();
        f.fail.push(FakeFail { op: "home".into(), from: Duration::ZERO, to: Duration::from_secs(3600) });
        let srcs = Sources::from([(ServiceId::Netflix, Arc::new(f) as Arc<dyn Source>), (ServiceId::Disney, Arc::new(disney_fake()) as Arc<dyn Source>)]);
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], t);
        settle_all(&mut m, &srcs, t);
        assert!(matches!(m.home.sections[0].load, Load::Failed(_)));
        assert_eq!(m.home.sections[1].load, Load::Ready);
        assert_eq!(m.rows_of(ServiceId::Disney), 0..3);
        assert!(!m.failed(), "Disney+ rows can be opened: Enter opens, not retries");
        assert!(m.logs.iter().any(|l| l.contains("section=netflix failed")));
        m.retry("script", t);
        let jobs: Vec<Job> = m.out.iter().map(|(j, _)| j.clone()).collect();
        assert_eq!(jobs, [Job::Home(ServiceId::Netflix)]);
        assert_eq!(m.home.sections[0].load, Load::Loading);
        // Both failed: Enter retries both.
        let mut g = fake();
        g.fail.push(FakeFail { op: "all".into(), from: Duration::ZERO, to: Duration::from_secs(3600) });
        let mut d = disney_fake();
        d.fail.push(FakeFail { op: "all".into(), from: Duration::ZERO, to: Duration::from_secs(3600) });
        let srcs = Sources::from([(ServiceId::Netflix, Arc::new(g) as Arc<dyn Source>), (ServiceId::Disney, Arc::new(d) as Arc<dyn Source>)]);
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], t);
        settle_all(&mut m, &srcs, t);
        assert!(m.failed());
        m.enter(t);
        assert_eq!(m.out.len(), 2);
    }

    /// The home generation is per service: sending the Disney+ home again does not drop the
    /// Netflix home reply.
    #[test]
    fn home_generation_per_service() {
        let t = Instant::now();
        let srcs = both();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], t);
        let jobs = std::mem::take(&mut m.out);
        m.send(Job::Home(ServiceId::Disney), true);
        let (job, pgen) = jobs[0].clone();
        let reply = run_job(srcs[&ServiceId::Netflix].as_ref(), &job);
        m.apply(Done { job, pgen, reply }, t);
        assert_eq!(m.home.sections[0].load, Load::Ready);
        // The old Disney+ reply is stale now.
        let (job, pgen) = jobs[1].clone();
        let reply = run_job(srcs[&ServiceId::Disney].as_ref(), &job);
        m.apply(Done { job, pgen, reply }, t);
        assert_eq!(m.home.sections[1].load, Load::Loading);
        assert!(m.logs.iter().any(|l| l.contains("drop stale Home")));
    }

    /// A row job names its row inside its service: rows of another service that come in while
    /// it runs do not move it.
    #[test]
    fn row_job_index_per_service() {
        let t = Instant::now();
        let srcs = both();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], t);
        m.home.vis_cols = 2;
        let jobs = std::mem::take(&mut m.out);
        let (dj, dg) = jobs[1].clone();
        let reply = run_job(srcs[&ServiceId::Disney].as_ref(), &dj);
        m.apply(Done { job: dj, pgen: dg, reply }, t);
        // Disney+ row 0 has 7 items; ask for more from 3 (a short first page).
        m.home.rows[0].row.items.truncate(3);
        m.home.rows[0].next = Some(3);
        m.home.rows[0].left = 1;
        m.maybe_more(0, t);
        let (rj, rg) = m.out.pop().unwrap();
        assert!(matches!(&rj, Job::Row { service: ServiceId::Disney, index: 0, from: 3, .. }), "{rj:?}");
        // Netflix arrives first.
        let (nj, ng) = jobs[0].clone();
        let reply = run_job(srcs[&ServiceId::Netflix].as_ref(), &nj);
        m.apply(Done { job: nj, pgen: ng, reply }, t);
        let reply = run_job(srcs[&ServiceId::Disney].as_ref(), &rj);
        m.apply(Done { job: rj, pgen: rg, reply }, t);
        let r = &m.home.rows[m.rows_of(ServiceId::Disney).start];
        assert_eq!((r.service, r.row.items.len(), r.loading), (ServiceId::Disney, 7, false));
        let n0 = &m.home.rows[0];
        assert_eq!(n0.service, ServiceId::Netflix);
        assert!(!n0.loading);
    }

    /// A source whose home blocks until `release` drops.
    struct HeldHome {
        inner: FakeSource,
        release: Mutex<Receiver<()>>,
    }

    impl Source for HeldHome {
        fn home(&self, rows: usize, per_row: usize) -> Res<Home> {
            let _ = self.release.lock().unwrap().recv();
            self.inner.home(rows, per_row)
        }
        fn row_op(&self, old: &Row, from: u32, rows: usize, per_row: usize) -> Res<RowOutcome> {
            self.inner.row_op(old, from, rows, per_row)
        }
        fn details(&self, id: &str) -> Res<Details> {
            self.inner.details(id)
        }
        fn seasons(&self, show_id: &str) -> Res<Vec<Season>> {
            self.inner.seasons(show_id)
        }
        fn episodes(&self, season_id: &str, from: u32) -> Res<Page<Episode>> {
            self.inner.episodes(season_id, from)
        }
        fn search(&self, term: &str, from: u32) -> Res<Page<TitleRef>> {
            self.inner.search(term, from)
        }
        fn continue_watching(&self) -> Res<Option<Row>> {
            self.inner.continue_watching()
        }
    }

    /// REQ-MSV-002: the home of each service has its own worker lane. A Disney+ home that does
    /// not end does not hold up the Netflix home; a second Disney+ home waits for the first.
    #[test]
    fn loader_home_lane_per_service() {
        let (release, rx) = mpsc::channel::<()>();
        let held: Arc<dyn Source> = Arc::new(HeldHome { inner: disney_fake(), release: Mutex::new(rx) });
        let srcs = Sources::from([(ServiceId::Netflix, Arc::new(fake()) as Arc<dyn Source>), (ServiceId::Disney, held)]);
        let mut l = Loader::new(srcs, Arc::new(|| {}));
        l.submit(Job::Home(ServiceId::Disney), 1);
        l.submit(Job::Home(ServiceId::Netflix), 2);
        assert_eq!(l.waiting(), 0, "both run");
        l.submit(Job::Home(ServiceId::Disney), 3);
        assert_eq!(l.waiting(), 1, "the second Disney+ home waits");
        let t0 = Instant::now();
        let mut got = Vec::new();
        while got.is_empty() && t0.elapsed() < Duration::from_secs(10) {
            got = l.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(&got[..], [Done { job: Job::Home(ServiceId::Netflix), pgen: 2, reply: Reply::Home(Ok(_)) }]), "{got:?}");
        assert!(!l.idle(), "Disney+ home still runs");
        drop(release);
        let mut pg = Vec::new();
        while pg.len() < 2 && t0.elapsed() < Duration::from_secs(10) {
            pg.extend(l.poll().into_iter().map(|d| d.pgen));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(pg, [1, 3]);
        assert!(l.idle());
        // Row jobs: the queue keeps one per row of each service; a home of one service removes
        // only that service's waiting rows.
        let h = fake().home(HOME_ROWS, PER_ROW).unwrap();
        let row = |s: ServiceId, i: usize| Job::Row { service: s, index: i, row: h.rows[i].clone(), from: 20 };
        l.rows_run = vec![row(ServiceId::Netflix, 0).row_key().unwrap(), row(ServiceId::Disney, 0).row_key().unwrap()];
        l.submit(row(ServiceId::Netflix, 1), 0);
        l.submit(row(ServiceId::Disney, 1), 0);
        l.submit(row(ServiceId::Disney, 1), 0);
        assert_eq!(l.waiting(), 2, "same index, other service: two entries; same row: one");
        l.busy.insert(Job::Home(ServiceId::Disney).lane());
        l.submit(Job::Home(ServiceId::Disney), 0);
        assert_eq!(l.rows.len(), 1);
        assert!(matches!(l.rows[0].0, Job::Row { service: ServiceId::Netflix, .. }));
    }

    /// TD-MULTISRC review N1: the poster cache key has the service.
    #[test]
    fn poster_key_has_service() {
        assert_eq!(poster_id(&TitleKey::netflix(80_100_172)), 80_100_172, "Netflix cache names unchanged");
        let d = poster_id(&TitleKey::new(ServiceId::Disney, "80100172"));
        assert_ne!(d, 80_100_172, "same id, other service");
        assert_ne!(d & POSTER_OTHER, 0);
        let e = TitleKey::new(ServiceId::Disney, "entity-00000000-0000-4000-8000-000000000001");
        assert_eq!(poster_id(&e), poster_id(&e.clone()));
        assert_ne!(poster_id(&e), poster_id(&TitleKey::new(ServiceId::Netflix, e.id.clone())));
        assert_ne!(poster_id(&TitleKey::new(ServiceId::Netflix, "abc")) & POSTER_OTHER, 0);
    }

    /// The layout of the home lines: a title over the first row of each section. Scrolled
    /// down, the lines in view move up by the page position; `top` is the first row in view.
    #[test]
    fn home_lines_titles_and_scroll() {
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], t);
        settle_all(&mut m, &both(), t);
        let n = m.rows_of(ServiceId::Netflix).len();
        let y0 = PAGE_PAD + if m.home.head.shown().is_some() { home::BILLBOARD_H } else { 0.0 };
        let all = home_layout(&m);
        assert_eq!(all[0], (Line::Title(0), y0));
        assert_eq!(all[1], (Line::Row(0), y0 + SECTION_H));
        assert_eq!(all[n + 1].0, Line::Title(1));
        assert_eq!(all[n + 2].0, Line::Row(n));
        m.home.view_h = 10_000.0;
        assert_eq!(home_lines(&m, 10.0)[0], (Line::Title(0), 10.0 + y0));
        // Row 2 at the top of the view: the lines start with it; 10 points less, with the
        // bottom of row 1.
        m.home.view_h = VIEW_H;
        let y2 = all[3].1;
        m.scroll_to(y2);
        assert_eq!((m.home.scroll, m.home.top), (y2, 2));
        assert_eq!(home_lines(&m, 0.0)[0], (Line::Row(2), 0.0));
        m.scroll_to(y2 - 10.0);
        assert_eq!(m.home.top, 1);
        // The row height follows the window width (REQ-STY-003): not a whole number of points.
        let l = home_lines(&m, 0.0);
        assert_eq!((l[0].0, l[1]), (Line::Row(1), (Line::Row(2), 10.0)));
        assert!((l[0].1 - (10.0 - ROW_H)).abs() < 1e-3, "{l:?}");
        // Past the end: the page stops with its last line in view.
        m.scroll_to(1e9);
        let (last, ly) = *all.last().unwrap();
        assert_eq!(m.home.scroll, ly + last.height(ROW_H) + PAGE_PAD - VIEW_H);
        m.scroll_to(-5.0);
        assert_eq!((m.home.scroll, m.home.top), (0.0, 0));
        // One section only, as before M1 with a title line.
        let mut m = Model::new(&[ServiceId::Netflix], t);
        settle(&mut m, &fake(), t);
        assert_eq!(home_layout(&m).len(), 1 + m.home.rows.len());
    }

    /// A title of a service without an opener: one neutral line, no start, no play request.
    #[test]
    fn not_wired_service_shows_message() {
        let (mut app, _tx) = start_app();
        app.services.insert(ServiceId::Disney, Service { source: Arc::new(disney_fake()), opener: None });
        let id = TitleKey::new(ServiceId::Disney, "entity-00000000-0000-4000-8000-000000000002");
        app.start_play(PlayReq { id: id.clone(), title: id }, Instant::now());
        assert!(matches!(app.mode, Mode::Browse), "no start");
        assert!(!starting(&app));
        let (msg, _) = app.model.notice.clone().unwrap();
        assert_eq!(msg, NOT_WIRED);
        assert!(!msg.contains("Disney"), "no service name in the message");
    }

    /// M3 (REQ-MSV-020): a Disney+ title starts with the Disney+ opener, not the Netflix one;
    /// its error shows on the details page.
    #[test]
    fn title_plays_with_the_opener_of_its_service() {
        let (mut app, _tx) = start_app();
        let seen: Arc<Mutex<Vec<TitleKey>>> = Arc::default();
        let s = seen.clone();
        let opener: Opener = Arc::new(move |k: &TitleKey| {
            s.lock().unwrap().push(k.clone());
            Err(anyhow!("登入已失效，已停止播放。"))
        });
        app.services.insert(ServiceId::Disney, Service { source: Arc::new(disney_fake()), opener: Some(opener) });
        let id = TitleKey::new(ServiceId::Disney, "entity-00000000-0000-4000-8000-000000000002");
        app.start_play(PlayReq { id: id.clone(), title: id.clone() }, Instant::now());
        assert!(matches!(app.mode, Mode::Starting(_)), "started");
        poll_until_ended(&mut app);
        assert_eq!(*seen.lock().unwrap(), vec![id]);
        let (msg, _) = app.model.notice.clone().unwrap();
        assert_eq!(msg, "無法播放：登入已失效，已停止播放。");
        assert!(!starting(&app));
    }

    // ---- M2: search in every service ----

    /// The search page of a window with both services, `term` typed and its debounce over.
    fn searched(term: &str) -> (Model, Instant) {
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], t);
        settle_all(&mut m, &both(), t);
        m.open_search(t);
        m.search.cols = 5;
        m.search_edit(term.into(), t);
        m.tick(t + DEBOUNCE);
        (m, t + DEBOUNCE)
    }

    fn group_titles(m: &Model, g: usize) -> Vec<String> {
        m.search.groups[g].results.iter().map(|t| t.title.clone()).collect()
    }

    /// REQ-MSV-010, 012: one job per service, results grouped in the home section order, the
    /// same title kept once in each group; logs with service, count and time, never the term.
    #[test]
    fn search_groups_by_service() {
        let (mut m, t) = searched("海風少年 1");
        let jobs: Vec<Job> = m.out.iter().map(|(j, _)| j.clone()).collect();
        let term = "海風少年 1".to_string();
        assert_eq!(jobs, [Job::Search { service: ServiceId::Netflix, term: term.clone() }, Job::Search { service: ServiceId::Disney, term }]);
        assert_ne!(jobs[0].lane(), jobs[1].lane(), "one lane per service");
        assert!(m.search.groups.iter().all(|g| g.load == Load::Loading));
        settle_all(&mut m, &both(), t);
        let order: Vec<ServiceId> = m.search.groups.iter().map(|g| g.service).collect();
        assert_eq!(order, [ServiceId::Netflix, ServiceId::Disney]);
        for g in 0..2 {
            assert_eq!(m.search.groups[g].load, Load::Ready);
            assert_eq!(group_titles(&m, g).iter().filter(|x| *x == "海風少年 1").count(), 1, "group {g}");
        }
        assert_eq!(m.search.result((1, 0)).map(|(s, t)| (s, t.title)), Some((ServiceId::Disney, "海風少年 1".into())));
        for svc in ["netflix", "disney"] {
            assert!(m.logs.iter().any(|l| l.contains(&format!("page=search ready service={svc} ms=")) && l.contains("count=")), "{svc}");
        }
        assert!(m.logs.iter().any(|l| l.contains("search send term_len=6 services=netflix,disney")));
        assert!(!m.logs.iter().any(|l| l.contains("海風少年")), "term not logged");
    }

    /// REQ-MSV-010: the result of one service shows while the other is still searching.
    #[test]
    fn search_group_shows_alone() {
        let (mut m, t) = searched("Harbor");
        let srcs = both();
        let (job, pgen) = m.out.remove(1);
        assert_eq!(job.service(), ServiceId::Disney);
        let reply = run_job(srcs[&ServiceId::Disney].as_ref(), &job);
        m.apply(Done { job, pgen, reply }, t);
        assert_eq!(m.search.groups[0].load, Load::Loading);
        assert_eq!(m.search.groups[1].load, Load::Ready);
        assert_eq!(group_titles(&m, 1), ["Harbor Lights"]);
        let lines: Vec<SLine> = search_lines(&m.search, 0.0).into_iter().map(|(l, _)| l).collect();
        assert_eq!(lines, [SLine::Title(0), SLine::Status(0), SLine::Title(1), SLine::Row(1, 0)]);
    }

    /// A reply for an older term is dropped per service, even when the other service already
    /// answered the new term.
    #[test]
    fn search_stale_term_dropped_per_service() {
        let (mut m, t) = searched("Harbor");
        let old = std::mem::take(&mut m.out);
        m.search_edit("山城".into(), t);
        m.tick(t + DEBOUNCE);
        let srcs = both();
        settle_all(&mut m, &srcs, t);
        let now: Vec<Vec<String>> = (0..2).map(|g| group_titles(&m, g)).collect();
        for (job, pgen) in old {
            let reply = run_job(srcs[&job.service()].as_ref(), &job);
            m.apply(Done { job, pgen, reply }, t);
        }
        assert_eq!((0..2).map(|g| group_titles(&m, g)).collect::<Vec<_>>(), now);
        assert!(group_titles(&m, 1).iter().all(|x| x.contains("山城")));
        assert_eq!(m.logs.iter().filter(|l| l.contains("drop stale Search")).count(), 2);
        // A reply of the right generation but another term (cannot happen through `send`) is dropped too.
        let pgen = m.generation((Slot::Search, Some(ServiceId::Disney)));
        m.apply(Done { job: Job::Search { service: ServiceId::Disney, term: "x".into() }, pgen, reply: Reply::Search(Err(CatalogError::Network)) }, t);
        assert_eq!(m.search.groups[1].load, Load::Ready);
        // Leaving the page drops every reply in flight.
        m.search_edit("Harbor".into(), t);
        m.tick(t + DEBOUNCE * 2);
        let late = std::mem::take(&mut m.out);
        m.back(t);
        m.open_search(t);
        for (job, pgen) in late {
            let reply = run_job(srcs[&job.service()].as_ref(), &job);
            m.apply(Done { job, pgen, reply }, t);
        }
        assert!(m.search.groups.is_empty());
    }

    fn fail_search(mut f: FakeSource) -> Arc<dyn Source> {
        f.fail.push(FakeFail::parse("search:0:3600").unwrap());
        Arc::new(f)
    }

    /// REQ-MSV-011: one service fails, the other shows its results; Enter opens a result, `F5`
    /// (`any_failed`, `retry`) asks only the failed service again, and the group then fills.
    #[test]
    fn search_one_service_fails_then_retry() {
        for failing in [ServiceId::Disney, ServiceId::Netflix] {
            let ok = if failing == ServiceId::Disney { ServiceId::Netflix } else { ServiceId::Disney };
            let mut srcs = both();
            srcs.insert(failing, fail_search(if failing == ServiceId::Disney { disney_fake() } else { fake() }));
            let (mut m, t) = searched("海風少年 1");
            settle_all(&mut m, &srcs, t);
            let (gf, go) = if failing == ServiceId::Netflix { (0, 1) } else { (1, 0) };
            assert!(matches!(m.search.groups[gf].load, Load::Failed(_)), "{failing:?}");
            assert_eq!(m.search.groups[go].load, Load::Ready);
            assert!(!group_titles(&m, go).is_empty());
            assert!(m.logs.iter().any(|l| l.starts_with("[browse]") && l.contains(&format!("error page=search service={} ms=", failing.name()))));
            assert!(m.any_failed());
            assert!(!m.failed(), "results to open: Enter opens, F5 retries");
            m.enter(t);
            assert_eq!(m.search.focus, Some((go, 0)));
            // Retry: only the failed service, the other group keeps its results.
            m.retry("F5", t);
            let jobs: Vec<ServiceId> = m.out.iter().map(|(j, _)| j.service()).collect();
            assert_eq!(jobs, [failing]);
            assert_eq!(m.search.groups[gf].load, Load::Loading);
            assert_eq!(m.search.focus, Some((go, 0)), "focus stays");
            // Still failing: failed again. Then the failure ends: the retry fills the group.
            settle_all(&mut m, &srcs, t);
            assert!(matches!(m.search.groups[gf].load, Load::Failed(_)));
            srcs = both();
            m.retry("F5", t);
            settle_all(&mut m, &srcs, t);
            assert_eq!(m.search.groups[gf].load, Load::Ready);
            assert_eq!(group_titles(&m, gf).iter().filter(|x| *x == "海風少年 1").count(), 1);
            assert!(!m.any_failed());
            assert!(m.logs.iter().any(|l| l.contains("retry page=search via=F5")));
            assert_eq!(m.search.result((go, 0)).map(|(s, _)| s), Some(ok));
        }
        // Both fail: nothing to open, Enter retries both.
        let srcs = Sources::from([(ServiceId::Netflix, fail_search(fake())), (ServiceId::Disney, fail_search(disney_fake()))]);
        let (mut m, t) = searched("海風少年 1");
        settle_all(&mut m, &srcs, t);
        assert!(m.failed());
        m.enter(t);
        assert_eq!(m.out.len(), 2);
    }

    /// Arrow keys go across the groups; up from the first row goes back to the text field.
    #[test]
    fn search_focus_across_groups() {
        let (mut m, t) = searched("海風少年 1");
        settle_all(&mut m, &both(), t);
        assert_eq!((group_titles(&m, 0).len(), group_titles(&m, 1).len()), (2, 1));
        // Two columns: the Netflix group is one row of 2, the Disney+ group one row of 1.
        m.search.cols = 2;
        m.move_focus(Dir::Down, t);
        assert_eq!(m.search.focus, Some((0, 0)));
        m.move_focus(Dir::Right, t);
        assert_eq!(m.search.focus, Some((0, 1)));
        m.move_focus(Dir::Right, t);
        assert_eq!(m.search.focus, Some((0, 1)), "end of the row");
        m.move_focus(Dir::Down, t);
        assert_eq!(m.search.focus, Some((1, 0)), "column 1 clamps to the one Disney+ result");
        m.move_focus(Dir::Down, t);
        assert_eq!(m.search.focus, Some((1, 0)), "nothing below");
        m.move_focus(Dir::Up, t);
        assert_eq!(m.search.focus, Some((0, 0)), "same column in the last row above");
        m.move_focus(Dir::Up, t);
        assert_eq!(m.search.focus, None, "the text field");
        assert!(m.logs.iter().any(|l| l.contains("focus page=search service=disney row=0 col=0")));
        assert!(m.logs.iter().any(|l| l.ends_with("focus page=search field")));
        // One column: down goes row by row, then on to the next group.
        m.search.cols = 1;
        let mut seen = Vec::new();
        for _ in 0..4 {
            m.move_focus(Dir::Down, t);
            seen.push(m.search.focus.unwrap());
        }
        assert_eq!(seen, [(0, 0), (0, 1), (1, 0), (1, 0)]);
        m.move_focus(Dir::Up, t);
        assert_eq!(m.search.focus, Some((0, 1)), "last row of the group above");
        // Enter opens the focused result with its service.
        m.move_focus(Dir::Down, t);
        m.enter(t);
        assert_eq!(m.page(), PageKind::Details);
        assert_eq!(m.details.as_ref().unwrap().key.service, ServiceId::Disney);
        // Enter in the text field focuses the first result.
        m.back(t);
        m.open_search(t);
        m.search_edit("Harbor".into(), t);
        m.tick(t + DEBOUNCE);
        settle_all(&mut m, &both(), t);
        m.enter(t);
        assert_eq!(m.search.focus, Some((0, 0)));
    }

    /// Scrolling up to a group shows its title line too.
    #[test]
    fn search_scroll_keeps_group_title() {
        let (mut m, t) = searched("海風少年 1");
        settle_all(&mut m, &both(), t);
        m.search.cols = 1;
        let all = search_all(&m.search);
        assert_eq!(all, [SLine::Title(0), SLine::Row(0, 0), SLine::Row(0, 1), SLine::Title(1), SLine::Row(1, 0)]);
        for _ in 0..3 {
            m.move_focus(Dir::Down, t);
        }
        assert_eq!(m.search.focus, Some((1, 0)));
        // The renderer scrolled down to the Disney+ row.
        m.search.top = 4;
        m.move_focus(Dir::Up, t);
        assert_eq!(search_lines(&m.search, 0.0)[0].0, SLine::Row(0, 1), "the row above, no title between");
        m.move_focus(Dir::Up, t);
        assert_eq!(search_lines(&m.search, 0.0)[0].0, SLine::Title(0), "first row: its group title shows too");
        let ys: Vec<f32> = search_lines(&m.search, 10.0).iter().map(|(_, y)| *y).collect();
        assert_eq!(ys[..3], [10.0, 10.0 + SECTION_H, 10.0 + SECTION_H + SEARCH_ROW_H]);
    }

    /// N2 (REQ-UX-050): a failed home section can be retried by key while the other section
    /// has rows (`any_failed` is the F5 condition; Enter still opens a title).
    #[test]
    fn home_failed_section_retry_by_key() {
        let mut f = fake();
        f.fail.push(FakeFail::parse("home:0:3600").unwrap());
        let srcs = Sources::from([(ServiceId::Netflix, Arc::new(f) as Arc<dyn Source>), (ServiceId::Disney, Arc::new(disney_fake()) as Arc<dyn Source>)]);
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], t);
        settle_all(&mut m, &srcs, t);
        assert!(!m.failed() && m.any_failed());
        m.retry("F5", t);
        settle_all(&mut m, &both(), t);
        assert!(m.home.sections.iter().all(|s| s.load == Load::Ready));
        assert!(!m.any_failed());
    }

    // ---- DEF-DSN-SHOWKIND: the kind of the details wins over the kind of the card ----

    /// The Disney+ fake show whose card says movie (`disney-titles-showkind.json`).
    const SHOWKIND: &str = "entity-00000000-0000-4000-8000-000000009001";
    /// Its season 1 episode 1.
    const SHOWKIND_S1E1: &str = "entity-00000000-0000-4000-8000-000000009101";

    /// A Disney+ model on the details page of `t` (the jobs of the open still queued).
    fn disney_details(t: TitleRef, now: Instant) -> Model {
        let mut m = Model::new(&[ServiceId::Disney], now);
        settle(&mut m, &disney_fake(), now);
        m.open_details(ServiceId::Disney, t, now);
        m
    }

    fn showkind_card(d: &FakeSource) -> TitleRef {
        let hits = d.search("潮汐對照組", 0).unwrap().items;
        assert_eq!(ids_of(&hits), [SHOWKIND]);
        hits[0].clone()
    }

    fn ids_of(items: &[TitleRef]) -> Vec<&str> {
        items.iter().map(|t| t.id.as_str()).collect()
    }

    fn jobs(m: &Model) -> Vec<Job> {
        m.out.iter().map(|(j, _)| j.clone()).collect()
    }

    /// The details reply of the fake for `id`, with its kind set to `kind`.
    fn details_as(src: &FakeSource, id: &str, kind: Kind) -> Reply {
        let mut x = src.details(id).unwrap();
        x.kind = kind;
        Reply::Details(Ok(x))
    }

    /// Apply the queued job of `m` that matches `pick`, with `reply`.
    fn reply_to(m: &mut Model, pick: impl Fn(&Job) -> bool, reply: Reply, now: Instant) {
        let i = m.out.iter().position(|(j, _)| pick(j)).expect("job queued");
        let (job, pgen) = m.out.remove(i);
        m.apply(Done { job, pgen, reply }, now);
    }

    /// T1: card movie, details show (2 seasons): seasons and episodes load, play picks S1E1.
    #[test]
    fn showkind_card_movie_details_show() {
        let now = Instant::now();
        let d = disney_fake();
        let card = showkind_card(&d);
        assert_eq!(card.kind, Kind::Movie);
        let mut m = disney_details(card, now);
        let key = TitleKey::new(ServiceId::Disney, SHOWKIND);
        assert_eq!(jobs(&m), [Job::Details(key.clone())], "a movie card asks only the details");
        reply_to(&mut m, |j| matches!(j, Job::Details(_)), run_job(&d, &Job::Details(key.clone())), now);
        assert_eq!(m.details.as_ref().unwrap().item.kind, Kind::Show);
        assert_eq!(m.details.as_ref().unwrap().seasons_load, Some(Load::Loading));
        assert_eq!(jobs(&m), [Job::Seasons(key.clone())]);
        settle(&mut m, &d, now);
        let dd = m.details.as_ref().unwrap();
        assert_eq!((dd.seasons.len(), dd.seasons_load.clone(), dd.ep_load.clone(), dd.episodes.len()), (2, Some(Load::Ready), Some(Load::Ready), 3));
        m.request_play(None, now);
        let play = m.play.take().expect("plays");
        assert_eq!((play.id.id.as_str(), play.title.id.as_str()), (SHOWKIND_S1E1, SHOWKIND));
        let want = format!("page=details kind=show (card=movie) id={SHOWKIND}");
        assert_eq!(m.logs.iter().filter(|l| l.contains(&want)).count(), 1, "{:?}", m.logs);
        assert!(m.logs.iter().any(|l| l.contains("seasons count=2")), "{:?}", m.logs);
    }

    /// T2: card show, details movie: no seasons and episodes (also when they came first), play
    /// picks the title id.
    #[test]
    fn showkind_card_show_details_movie() {
        let now = Instant::now();
        let d = disney_fake();
        let show = d.order.iter().map(|id| &d.titles[id]).find(|t| t.item.kind == Kind::Show && t.item.id != SHOWKIND).unwrap().item.clone();
        let id = show.id.clone();
        let mut m = disney_details(show, now);
        let key = TitleKey::new(ServiceId::Disney, id.clone());
        assert_eq!(jobs(&m), [Job::Details(key.clone()), Job::Seasons(key.clone())]);
        // The seasons and the first episodes come first.
        reply_to(&mut m, |j| matches!(j, Job::Seasons(_)), run_job(&d, &Job::Seasons(key.clone())), now);
        let ep = m.out.iter().find(|(j, _)| matches!(j, Job::Episodes { .. })).map(|(j, _)| j.clone()).unwrap();
        reply_to(&mut m, |j| matches!(j, Job::Episodes { .. }), run_job(&d, &ep), now);
        assert_eq!(m.details.as_ref().unwrap().ep_load, Some(Load::Ready));
        reply_to(&mut m, |j| matches!(j, Job::Details(_)), details_as(&d, &id, Kind::Movie), now);
        let dd = m.details.as_ref().unwrap();
        assert_eq!(dd.item.kind, Kind::Movie);
        assert!(dd.seasons.is_empty() && dd.episodes.is_empty());
        assert_eq!((dd.seasons_load.clone(), dd.ep_load.clone()), (None, None));
        assert!(m.out.is_empty(), "{:?}", m.out);
        m.request_play(None, now);
        let play = m.play.take().expect("plays");
        assert_eq!((play.id.id.as_str(), play.title.id.as_str()), (id.as_str(), id.as_str()));
        assert!(m.logs.iter().any(|l| l.contains(&format!("page=details kind=movie (card=show) id={id}"))), "{:?}", m.logs);
    }

    /// T2: card show, details movie before the seasons: the late seasons stay out.
    #[test]
    fn showkind_late_seasons_dropped() {
        let now = Instant::now();
        let d = disney_fake();
        let show = d.order.iter().map(|id| &d.titles[id]).find(|t| t.item.kind == Kind::Show && t.item.id != SHOWKIND).unwrap().item.clone();
        let id = show.id.clone();
        let mut m = disney_details(show, now);
        let key = TitleKey::new(ServiceId::Disney, id.clone());
        reply_to(&mut m, |j| matches!(j, Job::Details(_)), details_as(&d, &id, Kind::Movie), now);
        reply_to(&mut m, |j| matches!(j, Job::Seasons(_)), run_job(&d, &Job::Seasons(key)), now);
        let dd = m.details.as_ref().unwrap();
        assert!(dd.seasons.is_empty() && dd.seasons_load.is_none() && dd.ep_load.is_none());
        assert!(m.out.is_empty(), "no episodes asked: {:?}", m.out);
    }

    /// T3: card movie, details unknown: the kind stays, no seasons asked.
    #[test]
    fn showkind_details_unknown_keeps_card() {
        let now = Instant::now();
        let d = disney_fake();
        let mut m = disney_details(showkind_card(&d), now);
        reply_to(&mut m, |j| matches!(j, Job::Details(_)), details_as(&d, SHOWKIND, Kind::Unknown), now);
        assert_eq!(m.details.as_ref().unwrap().item.kind, Kind::Movie);
        assert_eq!(m.details.as_ref().unwrap().seasons_load, None);
        assert!(m.out.is_empty(), "{:?}", m.out);
        assert!(!m.logs.iter().any(|l| l.contains("(card=")), "{:?}", m.logs);
    }

    /// T4: card movie, details show, but the user went back and opened another title first:
    /// the old reply changes nothing and asks no seasons.
    #[test]
    fn showkind_stale_details_reply() {
        let now = Instant::now();
        let d = disney_fake();
        let mut m = disney_details(showkind_card(&d), now);
        let (old, pgen) = m.out.remove(0);
        m.back(now);
        let other = d.order.iter().map(|id| &d.titles[id]).find(|t| t.item.kind == Kind::Movie && t.item.id != SHOWKIND).unwrap().item.clone();
        let other_id = other.id.clone();
        m.open_details(ServiceId::Disney, other, now);
        let before = jobs(&m);
        let reply = run_job(&d, &old);
        m.apply(Done { job: old, pgen, reply }, now);
        let dd = m.details.as_ref().unwrap();
        assert_eq!((dd.key.id.as_str(), dd.item.kind, dd.load.clone()), (other_id.as_str(), Kind::Movie, Load::Loading));
        assert_eq!(jobs(&m), before, "no seasons asked");
        assert!(!m.logs.iter().any(|l| l.contains("(card=")), "{:?}", m.logs);
    }

    /// T5: after a re-login (`relogin_done` sets `play_when_ready`), a show whose card says
    /// movie plays once its episodes are ready, and plays the episode id.
    #[test]
    fn showkind_relogin_play_waits_for_episodes() {
        let now = Instant::now();
        let d = disney_fake();
        let mut m = disney_details(showkind_card(&d), now);
        m.play_when_ready = m.details.as_ref().map(|d| d.key.clone());
        let key = TitleKey::new(ServiceId::Disney, SHOWKIND);
        reply_to(&mut m, |j| matches!(j, Job::Details(_)), run_job(&d, &Job::Details(key)), now);
        assert!(m.play.is_none(), "not before the episodes");
        assert!(m.play_when_ready.is_some());
        settle(&mut m, &d, now);
        let play = m.play.take().expect("plays");
        assert_eq!(play.id.id, SHOWKIND_S1E1);
        assert_eq!(m.play_when_ready, None);
    }

    /// T6: Netflix (card and details kinds from the same field): the jobs are as before, no
    /// kind line.
    #[test]
    fn showkind_netflix_unchanged() {
        let now = Instant::now();
        let src = fake();
        for kind in [Kind::Movie, Kind::Show] {
            let t = src.order.iter().map(|id| &src.titles[id]).find(|t| t.item.kind == kind).unwrap().item.clone();
            let key = TitleKey::new(ServiceId::Netflix, t.id.clone());
            let mut m = Model::new(&[ServiceId::Netflix], now);
            settle(&mut m, &src, now);
            m.open_details(ServiceId::Netflix, t, now);
            let want = if kind == Kind::Show { vec![Job::Details(key.clone()), Job::Seasons(key.clone())] } else { vec![Job::Details(key.clone())] };
            assert_eq!(jobs(&m), want);
            reply_to(&mut m, |j| matches!(j, Job::Details(_)), run_job(&src, &Job::Details(key)), now);
            assert_eq!(m.details.as_ref().unwrap().item.kind, kind);
            assert_eq!(jobs(&m), want[1..], "no more jobs after the details");
            assert!(!m.logs.iter().any(|l| l.contains("(card=")), "{:?}", m.logs);
        }
    }

    /// N5: the Disney+ fake has failure windows too: `disney.<op>` in `--fake-fail` and in
    /// `config.json`; an op without a service stays the Netflix fake's.
    #[test]
    fn disney_fake_fail_windows() {
        let all: Vec<FakeFail> = ["home:0:1", "disney.search:0:60", "netflix.row:2:3"].iter().map(|s| FakeFail::parse(s).unwrap()).collect();
        let ops = |s| FakeFail::of(&all, s).into_iter().map(|f| f.op).collect::<Vec<_>>();
        assert_eq!(ops(ServiceId::Netflix), ["home", "row"]);
        assert_eq!(ops(ServiceId::Disney), ["search"]);
        assert!(FakeFail::parse("hulu.search:0:1").is_err());
        let mut d = disney_fake();
        d.fail = FakeFail::of(&all, ServiceId::Disney);
        assert_eq!(d.search("Harbor", 0), Err(CatalogError::Network));
        assert!(d.home(1, 1).is_ok());
        // config.json
        let dir = std::env::temp_dir().join(format!("nfm2-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["titles.json", "home.json", FAKE_TITLES_CARD, FAKE_TITLES_LONG, "disney-titles.json", FAKE_DISNEY_HOME] {
            std::fs::copy(fixtures().join(n), dir.join(n)).unwrap();
        }
        std::fs::write(dir.join("config.json"), r#"{"delay_ms": 7, "fail": [{"op": "disney.search", "from_s": 0, "to_s": 60}, {"op": "home", "from_s": 0, "to_s": 1}]}"#).unwrap();
        let n = FakeSource::load(&dir).unwrap();
        let d = FakeSource::load_disney(&dir).unwrap().unwrap();
        assert_eq!(n.fail, vec![FakeFail { op: "home".into(), from: Duration::ZERO, to: Duration::from_secs(1) }]);
        assert_eq!(d.fail, vec![FakeFail { op: "search".into(), from: Duration::ZERO, to: Duration::from_secs(60) }]);
        assert_eq!((n.delay, d.delay), (Duration::from_millis(7), Duration::ZERO), "delay_ms is the Netflix fake's");
        std::fs::write(dir.join("config.json"), r#"{"fail": [{"op": "hulu.home", "from_s": 0, "to_s": 1}]}"#).unwrap();
        assert!(FakeSource::load(&dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// `inject` passes every request on outside an injection window (this test process never
    /// calls `netinject::init`; the window itself is tested in `netinject`).
    #[test]
    fn inject_passes_through() {
        let src = inject(ServiceId::Disney, Arc::new(disney_fake()));
        assert_eq!(src.search("Harbor", 0).unwrap().items.len(), 1);
        assert!(src.home(HOME_ROWS, PER_ROW).is_ok());
    }

    // ---- M5: login expired, catalog cache, re-login ----

    /// A source that is "not logged in" while `on`, else the Disney+ fake.
    struct Expiring {
        on: AtomicBool,
        inner: FakeSource,
    }

    impl Expiring {
        fn gate(&self) -> Res<()> {
            if self.on.load(Ordering::SeqCst) { Err(CatalogError::NotLoggedIn("disney")) } else { Ok(()) }
        }
    }

    impl Source for Expiring {
        fn home(&self, rows: usize, per_row: usize) -> Res<Home> {
            self.gate()?;
            self.inner.home(rows, per_row)
        }
        fn row_op(&self, old: &Row, from: u32, rows: usize, per_row: usize) -> Res<RowOutcome> {
            self.gate()?;
            self.inner.row_op(old, from, rows, per_row)
        }
        fn details(&self, id: &str) -> Res<Details> {
            self.gate()?;
            self.inner.details(id)
        }
        fn seasons(&self, show_id: &str) -> Res<Vec<Season>> {
            self.gate()?;
            self.inner.seasons(show_id)
        }
        fn episodes(&self, season_id: &str, from: u32) -> Res<Page<Episode>> {
            self.gate()?;
            self.inner.episodes(season_id, from)
        }
        fn search(&self, term: &str, from: u32) -> Res<Page<TitleRef>> {
            self.gate()?;
            self.inner.search(term, from)
        }
        fn continue_watching(&self) -> Res<Option<Row>> {
            self.gate()?;
            self.inner.continue_watching()
        }
    }

    fn m5_dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("omniplay-m5-browse-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// Netflix fake and an expiring Disney+ fake, with login hooks for Disney+: the reload ends
    /// the expiry when `lift` is set; the cache is in `dir`.
    fn m5_setup(dir: &std::path::Path, lift: Arc<AtomicBool>) -> (Sources, Arc<Expiring>, Auths) {
        let d = Arc::new(Expiring { on: AtomicBool::new(true), inner: disney_fake() });
        let srcs = Sources::from([(ServiceId::Netflix, Arc::new(fake()) as Arc<dyn Source>), (ServiceId::Disney, d.clone() as Arc<dyn Source>)]);
        let (d2, cache) = (d.clone(), dir.to_path_buf());
        let auth = Auth {
            file: dir.join("login.json"),
            reload: Arc::new(move || {
                if lift.load(Ordering::SeqCst) {
                    d2.on.store(false, Ordering::SeqCst);
                }
            }),
            cache_dir: Arc::new(move || Some(cache.clone())),
        };
        (srcs, d, Auths::from([(ServiceId::Disney, auth)]))
    }

    fn settle_auth(m: &mut Model, srcs: &Sources, auth: &Auths, now: Instant) {
        while !m.out.is_empty() {
            for (job, pgen) in std::mem::take(&mut m.out) {
                let reply = run_auth_job(srcs[&job.service()].as_ref(), &job, auth.get(&job.service()));
                m.apply(Done { job, pgen, reply }, now);
            }
        }
    }

    /// REQ-MSV-040: a cache not older than 7 days: the section lists the cached titles and is
    /// expired with the cache fetch time. Netflix is not changed. Older than 7 days, or no
    /// cache: no rows, only the prompt.
    #[test]
    fn expired_section_from_cache() {
        let dir = m5_dir("cache");
        let (srcs, _d, auth) = m5_setup(&dir, Arc::new(AtomicBool::new(false)));
        let home = disney_fake().home(HOME_ROWS, PER_ROW).unwrap();
        let now_s = catalog_cache::unix_now();
        catalog_cache::write_at(&dir, &home, now_s - 3600).unwrap();
        let now = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], now);
        settle_auth(&mut m, &srcs, &auth, now);
        let nf = titles_of(&m, ServiceId::Netflix);
        assert!(!nf.is_empty());
        assert_eq!(m.expired(ServiceId::Netflix), None);
        assert_eq!(m.expired(ServiceId::Disney), Some(Expired { fetched: Some(now_s - 3600) }));
        let want: Vec<String> = home.rows.iter().flat_map(|r| r.items.iter().map(|t| t.title.clone())).collect();
        assert_eq!(titles_of(&m, ServiceId::Disney), want);
        assert!(m.logs.iter().any(|l| l.contains("section=disney expired service=disney") && l.contains(&format!("fetched={}", now_s - 3600))), "{:?}", m.logs);
        // 8 days old: prompt only.
        catalog_cache::write_at(&dir, &home, now_s - 8 * 24 * 3600).unwrap();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], now);
        settle_auth(&mut m, &srcs, &auth, now);
        assert_eq!(m.expired(ServiceId::Disney), Some(Expired { fetched: None }));
        assert!(titles_of(&m, ServiceId::Disney).is_empty());
        assert_eq!(titles_of(&m, ServiceId::Netflix), nf);
        // No cache: the same.
        std::fs::remove_file(dir.join(catalog_cache::FILE)).unwrap();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], now);
        settle_auth(&mut m, &srcs, &auth, now);
        assert_eq!(m.expired(ServiceId::Disney), Some(Expired { fetched: None }));
        // Without login hooks a not-logged-in home stays an error (as before M5).
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], now);
        settle_all(&mut m, &srcs, now);
        assert_eq!(m.expired(ServiceId::Disney), None);
        assert!(matches!(m.home.sections[1].load, Load::Failed(_)));
    }

    /// REQ-MSV-041～043: a cached title opens the re-login screen (no details request). Cancel
    /// goes back. A check while still expired keeps the screen; after the reload ends the
    /// expiry, the section shows the new home, the screen closes, and the title opens and plays.
    #[test]
    fn relogin_flow() {
        let dir = m5_dir("flow");
        let lift = Arc::new(AtomicBool::new(false));
        let (srcs, d, auth) = m5_setup(&dir, lift.clone());
        catalog_cache::write_at(&dir, &disney_fake().home(HOME_ROWS, PER_ROW).unwrap(), catalog_cache::unix_now()).unwrap();
        let now = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], now);
        settle_auth(&mut m, &srcs, &auth, now);
        let first = m.rows_of(ServiceId::Disney).start;
        let picked = m.home.rows[first].row.items[0].clone();
        assert_eq!(picked.kind, Kind::Unknown);
        m.click_home(first, 0, now);
        assert_eq!(m.page(), PageKind::Home);
        assert!(m.out.is_empty(), "{:?}", m.out);
        let r = m.relogin.clone().unwrap();
        assert_eq!((r.service, r.title.as_ref().map(|t| t.id.clone()), r.checking), (ServiceId::Disney, Some(picked.id.clone()), false));
        // Cancel.
        m.relogin_cancel(now);
        assert_eq!(m.relogin, None);
        assert_eq!(m.page(), PageKind::Home);
        // Enter on the title: the screen again; Enter there checks.
        m.home.focus = first;
        m.enter(now);
        assert!(m.relogin.is_some());
        m.enter(now);
        assert!(m.relogin.as_ref().unwrap().checking);
        assert_eq!(m.out.iter().map(|(j, _)| j.clone()).collect::<Vec<_>>(), [Job::Relogin(ServiceId::Disney)]);
        // A second check while one runs: nothing more.
        m.relogin_check("button", now);
        assert_eq!(m.out.len(), 1);
        settle_auth(&mut m, &srcs, &auth, now);
        let r = m.relogin.clone().unwrap();
        assert_eq!((r.checking, r.status.as_str()), (false, RELOGIN_STILL));
        assert!(m.expired(ServiceId::Disney).is_some());
        // The login data was updated: the reload ends the expiry.
        lift.store(true, Ordering::SeqCst);
        m.relogin_check("mtime", now);
        settle_auth(&mut m, &srcs, &auth, now);
        assert!(!d.on.load(Ordering::SeqCst));
        assert_eq!(m.relogin, None);
        assert_eq!(m.expired(ServiceId::Disney), None);
        assert!(m.home.rows[m.rows_of(ServiceId::Disney)].iter().all(|r| r.row.context != catalog_cache::CONTEXT));
        assert_eq!(m.page(), PageKind::Details);
        let key = TitleKey::new(ServiceId::Disney, picked.id.clone());
        assert_eq!(m.details.as_ref().unwrap().key, key);
        // The kind comes from the new home (the cache has none).
        assert_ne!(m.details.as_ref().unwrap().item.kind, Kind::Unknown);
        let play = m.play.take().expect("the picked title plays");
        assert_eq!(play.title, key);
        assert_eq!(m.play_when_ready, None);
        for l in ["relogin open service=disney", "relogin check service=disney via=enter", "relogin failed service=disney still_expired=true", "relogin check service=disney via=mtime", "relogin ok service=disney"] {
            assert!(m.logs.iter().any(|x| x.contains(l)), "{l}: {:?}", m.logs);
        }
    }

    /// No cache: Enter on a home without rows, or `L`, opens the screen of the expired service;
    /// a check that succeeds without a picked title only updates the section.
    #[test]
    fn relogin_without_title() {
        let dir = m5_dir("notitle");
        let lift = Arc::new(AtomicBool::new(true));
        let (srcs, _d, auth) = m5_setup(&dir, lift);
        let now = Instant::now();
        let mut m = Model::new(&[ServiceId::Disney], now);
        settle_auth(&mut m, &srcs, &auth, now);
        assert!(m.home.rows.is_empty());
        m.enter(now);
        assert_eq!(m.relogin.as_ref().map(|r| (r.service, r.title.is_none())), Some((ServiceId::Disney, true)));
        m.relogin_cancel(now);
        m.relogin_key(now);
        assert!(m.relogin.is_some());
        m.relogin_check("button", now);
        settle_auth(&mut m, &srcs, &auth, now);
        assert_eq!(m.relogin, None);
        assert_eq!(m.page(), PageKind::Home);
        assert!(m.play.is_none());
        assert!(!m.home.rows.is_empty());
        // `L` with no expired section: nothing.
        m.relogin_key(now);
        assert_eq!(m.relogin, None);
    }

    /// A fake catalog with a cache base overwrites the cache of its profile after each home (a
    /// fake without profiles: `FAKE_PROFILE`).
    #[test]
    fn fake_home_writes_cache() {
        let base = m5_dir("fakewrite");
        let mut f = disney_fake();
        f.cache_base = Some(base.clone());
        let h = f.home(HOME_ROWS, PER_ROW).unwrap();
        let dir = crate::catalog::cache_dir(&base, ServiceId::Disney, FAKE_PROFILE);
        let c = catalog_cache::read(&dir.join(catalog_cache::FILE)).unwrap();
        assert_eq!(c.home.rows.iter().map(|r| r.items.len()).sum::<usize>(), h.rows.iter().map(|r| r.items.len()).sum::<usize>());
        assert!(catalog_cache::fresh(c.fetched, catalog_cache::unix_now()));
        std::fs::remove_dir_all(&base).unwrap();
    }

    fn cached_titles(dir: &Path) -> HashSet<String> {
        let c = catalog_cache::read(&dir.join(catalog_cache::FILE)).unwrap();
        c.home.rows.iter().flat_map(|r| r.items.iter().map(|t| t.title.clone())).collect()
    }

    /// Cache per profile after a P2 switch (#205): each home goes to the cache of the current
    /// profile; the cache of the profile before is not touched. The expired view reads only the
    /// profile remembered in `services.json`, also when another profile wrote later.
    #[test]
    fn fake_cache_follows_profile_switch() {
        let base = m5_dir("fakeswitch");
        let mut f = FakeSource::load(&fixtures()).unwrap();
        f.cache_base = Some(base.clone());
        let list = f.profiles().unwrap();
        let (a, b) = (list[0].id.clone(), list.iter().skip(1).find(|p| !p.pin).unwrap().id.clone());
        let nf = ServiceId::Netflix;
        let (dir_a, dir_b) = (crate::catalog::cache_dir(&base, nf, &a), crate::catalog::cache_dir(&base, nf, &b));
        assert_eq!(f.current_profile(), a);
        let ta = home_titles(&f.home(HOME_ROWS, PER_ROW).unwrap());
        assert_eq!(cached_titles(&dir_a), ta);
        assert!(!dir_b.exists());
        let before = std::fs::read(dir_a.join(catalog_cache::FILE)).unwrap();
        f.switch_profile(&b, None).unwrap();
        assert_eq!(f.current_profile(), b);
        let tb = home_titles(&f.home(HOME_ROWS, PER_ROW).unwrap());
        assert!(ta.is_disjoint(&tb));
        assert_eq!(cached_titles(&dir_b), tb, "the new profile's cache");
        assert_eq!(std::fs::read(dir_a.join(catalog_cache::FILE)).unwrap(), before, "the profile before is untouched");
        // A failed switch (wrong PIN) keeps the profile: the next home goes to the same cache.
        let locked = list.iter().find(|p| p.pin).unwrap();
        assert_eq!(f.switch_profile(&locked.id, None), Err(ProfileError::WrongPin));
        f.home(HOME_ROWS, PER_ROW).unwrap();
        assert!(!crate::catalog::cache_dir(&base, nf, &locked.id).exists());
        // Expired view: profile A is remembered (its cache is older than B's): A's titles.
        let services = base.join("services.json");
        let mut cfg = crate::svcconfig::ServicesConfig::default();
        cfg.set_profile(nf, &a);
        cfg.save(&services).unwrap();
        let dir = catalog_cache::remembered_dir(&base, nf, &services);
        assert_eq!(dir.as_deref(), Some(dir_a.as_path()));
        let c = catalog_cache::load(nf, dir, catalog_cache::unix_now()).unwrap();
        assert_eq!(c.home.rows.iter().flat_map(|r| r.items.iter().map(|t| t.title.clone())).collect::<HashSet<_>>(), ta);
        std::fs::remove_dir_all(&base).unwrap();
    }

    // ---- P2: profiles ----

    /// The fixture's fake profiles: (id, PIN).
    fn fixture_profiles() -> Vec<(String, Option<String>)> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(fixtures().join(FAKE_PROFILES)).unwrap()).unwrap();
        v["profiles"].as_array().unwrap().iter().map(|p| (p["id"].as_str().unwrap().to_string(), p["pin"].as_str().map(str::to_string))).collect()
    }

    fn home_titles(h: &Home) -> HashSet<String> {
        h.rows.iter().flat_map(|r| r.items.iter().map(|t| t.title.clone())).collect()
    }

    /// The first title of `from` in alphabetical order that is not a part of another title of
    /// `others` (search matches a part of a title, case-insensitive). A fixed pick keeps the
    /// test the same on each run (`HashSet` order changes).
    fn unique_title(from: &HashSet<String>, others: &HashSet<String>) -> String {
        let mut sorted: Vec<&String> = from.iter().collect();
        sorted.sort();
        sorted
            .into_iter()
            .find(|t| {
                let low = t.to_lowercase();
                !others.iter().any(|o| o != *t && o.to_lowercase().contains(&low))
            })
            .unwrap_or_else(|| panic!("each title is a part of another title: the fixture must change"))
            .clone()
    }

    /// The Netflix fake switches its home with the profile; rows of the home before answer
    /// StaleRow; a PIN profile needs the fixture PIN; search of a later profile finds only the
    /// titles of its home. The Disney+ fake has no profiles.
    #[test]
    fn fake_profiles_switch_home() {
        let src = fake();
        let list = src.profiles().unwrap();
        let ids = fixture_profiles();
        assert_eq!(list.iter().map(|p| p.id.clone()).collect::<Vec<_>>(), ids.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>());
        assert!(list.len() >= 2 && list.iter().any(|p| p.pin) && list.iter().any(|p| p.kids));
        assert_eq!(disney_fake().profiles(), Err(ProfileError::Unsupported));
        let h0 = src.home(HOME_ROWS, PER_ROW).unwrap();
        // Before any switch: the home of main (home.json).
        assert_eq!(h0.rows.len(), FakeSource::load(&fixtures()).unwrap().row_count());
        let t0 = home_titles(&h0);
        let free = list.iter().skip(1).find(|p| !p.pin).unwrap();
        src.switch_profile(&free.id, None).unwrap();
        assert!(matches!(src.row_op(&h0.rows[0], PER_ROW as u32, HOME_ROWS, PER_ROW), Err(CatalogError::StaleRow)));
        let h1 = src.home(HOME_ROWS, PER_ROW).unwrap();
        let t1 = home_titles(&h1);
        assert!(!t1.is_empty() && t0.is_disjoint(&t1), "no title of the profile before");
        assert!(src.row_op(&h1.rows[0], 0, HOME_ROWS, PER_ROW).is_ok());
        let any0 = unique_title(&t0, &t0.union(&t1).cloned().collect());
        assert!(src.search(&any0, 0).unwrap().items.is_empty(), "search of a later profile: its own titles only");
        let any1 = unique_title(&t1, &t1);
        assert_eq!(src.search(&any1, 0).unwrap().items.len(), 1);
        let (pi, pin) = ids.iter().enumerate().find_map(|(i, (_, p))| p.clone().map(|p| (i, p))).unwrap();
        assert_eq!(src.switch_profile(&ids[pi].0, None), Err(ProfileError::WrongPin));
        let wrong: String = pin.chars().map(|c| if c == '1' { '2' } else { '1' }).collect();
        assert_eq!(src.switch_profile(&ids[pi].0, Some(Secret::new(wrong))), Err(ProfileError::WrongPin));
        assert_eq!(home_titles(&src.home(HOME_ROWS, PER_ROW).unwrap()), t1, "a wrong PIN switches nothing");
        src.switch_profile(&ids[pi].0, Some(Secret::new(pin))).unwrap();
        assert!(home_titles(&src.home(HOME_ROWS, PER_ROW).unwrap()).is_disjoint(&t1));
        assert!(src.switch_profile("NO-SUCH-PROFILE", None).is_err());
        // The injection wrapper (M2) passes the profile calls on.
        let wrapped = inject(ServiceId::Netflix, Arc::new(fake()));
        assert_eq!(wrapped.profiles(), fake().profiles());
        assert_eq!(wrapped.switch_profile(&ids[pi].0, None), Err(ProfileError::WrongPin));
        assert!(wrapped.switch_profile(&free.id, None).is_ok());
        assert_eq!(home_titles(&wrapped.home(HOME_ROWS, PER_ROW).unwrap()), t1, "the switch reached the inner source");
    }

    /// Held sections load only at `load_service` (P2: after the profile is set).
    #[test]
    fn held_sections_wait() {
        let now = Instant::now();
        let mut m = Model::held(&[ServiceId::Netflix, ServiceId::Disney], &[ServiceId::Netflix], now);
        assert_eq!(m.out.iter().map(|(j, _)| j.clone()).collect::<Vec<_>>(), vec![Job::Home(ServiceId::Disney)]);
        let srcs = both();
        settle_all(&mut m, &srcs, now);
        assert!(m.rows_of(ServiceId::Netflix).is_empty());
        assert_eq!(m.home.sections[0].load, Load::Loading);
        m.load_service(ServiceId::Netflix, now);
        settle_all(&mut m, &srcs, now);
        assert!(!m.rows_of(ServiceId::Netflix).is_empty());
        // `new` holds nothing (main behaviour).
        let m = Model::new(&[ServiceId::Netflix, ServiceId::Disney], now);
        assert_eq!(m.out.len(), 2);
    }

    /// REQ-PRF-013, REQ-PRF-032 (browse cache key): a switch changes the home and search keys
    /// of that service only; a reply for the profile before is dropped; the section and the
    /// search group get the new profile's data; the other service keeps its section.
    #[test]
    fn profile_change_drops_old_profile_data() {
        let now = Instant::now();
        let srcs = both();
        let (nf, dn) = (ServiceId::Netflix, ServiceId::Disney);
        let mut m = Model::new(&[nf, dn], now);
        settle_all(&mut m, &srcs, now);
        let (nf0, dn0) = (titles_of(&m, nf), titles_of(&m, dn));
        // A search in both services, still shown on the search page.
        m.open_search(now);
        m.search_edit("片".into(), now);
        m.tick(now + DEBOUNCE);
        settle_all(&mut m, &srcs, now);
        let groups0: Vec<usize> = m.search.groups.iter().map(|g| g.results.len()).collect();
        let keys = |m: &Model| [m.generation((Slot::Home, Some(nf))), m.generation((Slot::Search, Some(nf))), m.generation((Slot::Home, Some(dn))), m.generation((Slot::Search, Some(dn)))];
        let k0 = keys(&m);
        // Replies of the old profile, sent before the switch.
        let old_home = Done { job: Job::Home(nf), pgen: k0[0], reply: run_job(srcs[&nf].as_ref(), &Job::Home(nf)) };
        let term = m.search.sent.clone().unwrap();
        let old_search = Done { job: Job::Search { service: nf, term: term.clone() }, pgen: k0[1], reply: run_job(srcs[&nf].as_ref(), &Job::Search { service: nf, term }) };
        let list = srcs[&nf].profiles().unwrap();
        let free = list.iter().skip(1).find(|p| !p.pin).unwrap();
        srcs[&nf].switch_profile(&free.id, None).unwrap();
        m.profile_changed(nf, now);
        let k1 = keys(&m);
        assert_ne!(k1[0], k0[0], "home key of the switched service changes");
        assert_ne!(k1[1], k0[1], "search key of the switched service changes");
        assert_eq!((k1[2], k1[3]), (k0[2], k0[3]), "the other service keeps its keys");
        assert!(m.rows_of(nf).is_empty(), "rows of the profile before are gone at once");
        assert_eq!(titles_of(&m, dn), dn0);
        m.apply(old_home, now);
        m.apply(old_search, now);
        assert!(m.rows_of(nf).is_empty(), "old home reply dropped");
        assert_eq!(m.search.groups[0].load, Load::Loading, "old search reply dropped");
        settle_all(&mut m, &srcs, now);
        let nf1 = titles_of(&m, nf);
        assert!(!nf1.is_empty());
        assert!(nf1.iter().all(|t| !nf0.contains(t)), "no title of the profile before");
        assert_eq!(titles_of(&m, dn), dn0);
        assert_eq!(m.search.groups[1].results.len(), groups0[1], "the other group is unchanged");
        assert!(m.search.groups[0].results.iter().all(|t| !nf0.contains(&t.title)));
    }

    /// M6, REQ-MSV-050: removing a service drops its section and rows; home, row and search
    /// replies that come later are dropped; the other section and the focus on it stay.
    #[test]
    fn remove_service_drops_late_replies() {
        let t = Instant::now();
        let srcs = both();
        let (nf, ds) = (ServiceId::Netflix, ServiceId::Disney);
        let mut m = Model::new(&[nf, ds], t);
        m.home.vis_cols = 5;
        m.home.view_h = VIEW_H;
        let jobs = std::mem::take(&mut m.out);
        // Netflix home in flight; Disney+ ready.
        let (nf_job, ds_job) = (jobs[0].clone(), jobs[1].clone());
        let reply = run_job(srcs[&ds].as_ref(), &ds_job.0);
        m.apply(Done { job: ds_job.0, pgen: ds_job.1, reply }, t);
        let ds_rows = m.home.rows.len();
        m.move_focus(Dir::Down, t);
        let focused = m.home.rows[m.home.focus].row.name.clone();
        m.remove_service(nf, t);
        assert_eq!(m.home.sections.iter().map(|s| s.service).collect::<Vec<_>>(), [ds]);
        let reply = run_job(srcs[&nf].as_ref(), &nf_job.0);
        m.apply(Done { job: nf_job.0, pgen: nf_job.1, reply }, t);
        assert_eq!(m.home.rows.len(), ds_rows, "late Netflix home dropped");
        assert!(m.home.rows.iter().all(|r| r.service == ds));
        assert!(m.logs.iter().any(|l| l.contains("drop stale Home")));
        assert_eq!(m.home.rows[m.home.focus].row.name, focused);
        m.remove_service(ds, t);
        assert!(m.home.sections.is_empty() && m.home.rows.is_empty());
        // A Netflix row page in flight, then Netflix removed: dropped too.
        let mut m2 = Model::new(&[nf, ds], t);
        m2.home.vis_cols = 5;
        settle_all(&mut m2, &srcs, t);
        let i = (0..m2.home.rows.len()).find(|&i| m2.home.rows[i].service == nf && m2.home.rows[i].next.is_some()).expect("a Netflix row with more");
        m2.home.rows[i].left = m2.home.rows[i].row.items.len();
        m2.maybe_more(i, t);
        let (row_job, row_pgen) = m2.out.pop().expect("row job");
        assert!(matches!(row_job, Job::Row { .. }));
        m2.remove_service(nf, t);
        let n = m2.home.rows.len();
        assert!(m2.home.rows.iter().all(|r| r.service == ds));
        let reply = run_job(srcs[&nf].as_ref(), &row_job);
        m2.apply(Done { job: row_job, pgen: row_pgen, reply }, t);
        assert_eq!(m2.home.rows.len(), n);
        assert!(m2.logs.iter().any(|l| l.contains("drop stale Home")), "the row reply has the home generation");
        // Search with no service: no request, no error.
        m.open_search(t);
        m.search_edit("river".into(), t);
        m.tick(t + DEBOUNCE);
        assert!(m.out.is_empty());
        assert!(!m.any_failed());
        m.back(t);
        assert!(!m.failed());
        assert!(m.logs.iter().any(|l| l.contains("section=disney removed")));
    }

    /// M6: a search reply of a removed service is dropped; adding it back puts its section in
    /// its place, loading until `load_service`.
    #[test]
    fn remove_service_search_and_add_back() {
        let t = Instant::now();
        let srcs = both();
        let (nf, ds) = (ServiceId::Netflix, ServiceId::Disney);
        let mut m = Model::new(&[nf, ds], t);
        settle_all(&mut m, &srcs, t);
        m.open_search(t);
        m.search_edit("海風".into(), t);
        m.tick(t + DEBOUNCE);
        let jobs = std::mem::take(&mut m.out);
        assert_eq!(jobs.len(), 2);
        m.remove_service(ds, t);
        assert_eq!(m.search.groups.iter().map(|g| g.service).collect::<Vec<_>>(), [nf]);
        for (job, pgen) in jobs {
            let reply = run_job(srcs[&job.service()].as_ref(), &job);
            m.apply(Done { job, pgen, reply }, t);
        }
        assert_eq!(m.search.groups.len(), 1);
        assert_eq!(m.search.groups[0].load, Load::Ready);
        assert!(m.logs.iter().any(|l| l.contains("drop stale Search")));
        m.back(t);
        // Add back: the section is back after Netflix, loading; no request until load_service.
        m.add_service(ds, t);
        m.add_service(ds, t);
        assert_eq!(m.home.sections.iter().map(|s| s.service).collect::<Vec<_>>(), [nf, ds]);
        assert_eq!(m.home.sections[1].load, Load::Loading);
        assert!(m.out.is_empty());
        m.load_service(ds, t);
        settle_all(&mut m, &srcs, t);
        assert_eq!(m.home.sections[1].load, Load::Ready);
        assert_eq!(m.rows_of(ds).len(), 3);
        // A search now goes to both again.
        m.open_search(t);
        m.search_edit("海風".into(), t);
        m.tick(t + DEBOUNCE);
        assert_eq!(m.out.len(), 2);
    }

    /// M6: the waiting jobs of a removed service go; the other service's stay.
    #[test]
    fn loader_drops_waiting_jobs_of_removed_service() {
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        struct Slow(Mutex<mpsc::Receiver<()>>);
        impl Source for Slow {
            fn home(&self, _: usize, _: usize) -> Res<Home> {
                let _ = self.0.lock().unwrap().recv();
                Err(CatalogError::Network)
            }
            fn row_op(&self, _: &Row, _: u32, _: usize, _: usize) -> Res<RowOutcome> {
                Err(CatalogError::Network)
            }
            fn details(&self, _: &str) -> Res<Details> {
                Err(CatalogError::Network)
            }
            fn seasons(&self, _: &str) -> Res<Vec<Season>> {
                Err(CatalogError::Network)
            }
            fn episodes(&self, _: &str, _: u32) -> Res<Page<Episode>> {
                Err(CatalogError::Network)
            }
            fn search(&self, _: &str, _: u32) -> Res<Page<TitleRef>> {
                Err(CatalogError::Network)
            }
            fn continue_watching(&self) -> Res<Option<Row>> {
                Ok(None)
            }
        }
        let slow: Arc<dyn Source> = Arc::new(Slow(Mutex::new(gate_rx)));
        let mut srcs = Sources::new();
        srcs.insert(ServiceId::Netflix, slow.clone());
        srcs.insert(ServiceId::Disney, slow);
        let mut l = Loader::new(srcs, Arc::new(|| {}));
        l.submit(Job::Home(ServiceId::Netflix), 1);
        l.submit(Job::Home(ServiceId::Disney), 1);
        l.submit(Job::Home(ServiceId::Netflix), 2);
        l.submit(Job::Home(ServiceId::Disney), 2);
        assert_eq!(l.waiting(), 2);
        l.drop_service(ServiceId::Disney);
        assert_eq!(l.waiting(), 1);
        drop(gate_tx);
        let end = Instant::now() + Duration::from_secs(10);
        let mut got = Vec::new();
        while got.len() < 3 {
            assert!(Instant::now() < end, "replies did not come");
            got.extend(l.poll().into_iter().map(|d| (d.job, d.pgen)));
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(50));
        got.extend(l.poll().into_iter().map(|d| (d.job, d.pgen)));
        got.sort_by_key(|(j, p)| (j.service(), *p));
        assert_eq!(got, [(Job::Home(ServiceId::Netflix), 1), (Job::Home(ServiceId::Netflix), 2), (Job::Home(ServiceId::Disney), 1)]);
        assert!(l.idle());
    }

    // ---- M6 with M5: add back an expired service, remove with the re-login screen open ----

    /// REQ-MSV-052: a service added back whose login is valid shows its section, no re-login
    /// screen; added back while expired, the re-login screen of M5 opens.
    #[test]
    fn add_back_expired_opens_relogin() {
        let dir = m5_dir("m6-add");
        let (srcs, d, auth) = m5_setup(&dir, Arc::new(AtomicBool::new(false)));
        let t = Instant::now();
        let (nf, ds) = (ServiceId::Netflix, ServiceId::Disney);
        // Valid login: no screen.
        d.on.store(false, Ordering::SeqCst);
        let mut m = Model::new(&[nf, ds], t);
        settle_auth(&mut m, &srcs, &auth, t);
        m.remove_service(ds, t);
        m.add_service(ds, t);
        m.load_service(ds, t);
        settle_auth(&mut m, &srcs, &auth, t);
        assert_eq!(m.expired(ds), None);
        assert!(m.relogin.is_none());
        assert_eq!(m.rows_of(ds).len(), 3);
        // Expired: removed, added back, the re-login screen.
        d.on.store(true, Ordering::SeqCst);
        m.remove_service(ds, t);
        m.add_service(ds, t);
        m.load_service(ds, t);
        settle_auth(&mut m, &srcs, &auth, t);
        assert!(m.expired(ds).is_some());
        assert_eq!(m.relogin.as_ref().map(|r| r.service), Some(ds));
        assert!(m.logs.iter().any(|l| l.contains("relogin open service=disney id=-")));
        // Only the first home after the add: a later expired home opens nothing by itself.
        m.relogin_cancel(t);
        m.load_service(ds, t);
        settle_auth(&mut m, &srcs, &auth, t);
        assert!(m.relogin.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Removing a service with its re-login screen open closes the screen; a late re-login
    /// reply is dropped.
    #[test]
    fn remove_closes_relogin() {
        let dir = m5_dir("m6-remove");
        let lift = Arc::new(AtomicBool::new(true));
        let (srcs, _d, auth) = m5_setup(&dir, lift);
        let t = Instant::now();
        let (nf, ds) = (ServiceId::Netflix, ServiceId::Disney);
        let mut m = Model::new(&[nf, ds], t);
        settle_auth(&mut m, &srcs, &auth, t);
        m.relogin_key(t);
        assert_eq!(m.relogin.as_ref().map(|r| r.service), Some(ds));
        m.relogin_check("enter", t);
        let (job, pgen) = m.out.pop().expect("relogin job");
        assert_eq!(job, Job::Relogin(ds));
        m.remove_service(ds, t);
        assert!(m.relogin.is_none());
        assert!(m.logs.iter().any(|l| l.contains("relogin closed service=disney: removed")));
        let reply = run_auth_job(srcs[&ds].as_ref(), &job, auth.get(&ds));
        m.apply(Done { job, pgen, reply }, t);
        assert!(m.home.sections.iter().all(|s| s.service == nf));
        assert!(m.home.rows.iter().all(|r| r.service == nf));
        assert!(m.relogin.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The app: removing the service of the open re-login screen stops its login file check
    /// (the watch thread ends).
    #[test]
    fn remove_stops_relogin_watch() {
        let (mut app, _tx) = start_app();
        let t = Instant::now();
        let dir = m5_dir("m6-watch");
        std::fs::create_dir_all(&dir).unwrap();
        let nf = ServiceId::Netflix;
        app.model.open_relogin(nf, None, t);
        app.watch = Some(Watch::start(nf, dir.join("login.json"), Duration::from_millis(20), Arc::new(|| {})));
        let t0 = Instant::now();
        app.apply_change(Some(Change::Removed(nf)), t);
        assert!(t0.elapsed() < Duration::from_millis(500), "the watch thread ended at once");
        assert!(app.watch.is_none());
        assert!(app.model.relogin.is_none());
        assert!(app.model.home.sections.is_empty());
        assert!(app.model.logs.iter().any(|l| l.contains("relogin watch stopped service=netflix")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- UX-CARD: current episodes of show cards ----

    fn card_logs(m: &Model, s: &str) -> usize {
        m.logs.iter().filter(|l| l.contains(s)).count()
    }

    /// Load the second page of the "continue watching" row (its 2 last items are shows without
    /// home progress, `titles-ux-card.json`). Returns the row index.
    fn cw_page2(m: &mut Model, src: &dyn Source, t: Instant) -> usize {
        let cw = m.home.rows.iter().position(|r| r.row.context == CONTINUE).unwrap();
        m.home.rows[cw].left = 15;
        m.maybe_more(cw, t);
        settle(m, src, t);
        assert_eq!(m.home.rows[cw].row.items.len(), 26);
        cw
    }

    /// REQ-UX-006, lead decision 112 supplement: the first page of "continue watching" has
    /// progress in the home data (no request); its second page has 2 shows without: one request
    /// for the page, with both ids. The show with a current episode gets its progress, the other
    /// none. Opening the card of that show sends nothing more (shared cache).
    #[test]
    fn card_current_cw_one_request_per_page() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        assert_eq!(card_logs(&m, "card current request"), 0, "first page: home data only");
        let cw = cw_page2(&mut m, &f, t);
        assert_eq!(card_logs(&m, "card current request service=netflix why=row ids=2"), 1, "{:?}", m.logs);
        assert_eq!(card_logs(&m, "card current ready service=netflix ids=2 found=1"), 1);
        let items = m.home.rows[cw].row.items.clone();
        let (a, b) = (&items[24], &items[25]);
        assert_eq!((a.id.as_str(), b.id.as_str()), ("89302", "89305"));
        // 19 of 59 minutes (S2E4 of the fixture).
        let (p, ep) = m.card_progress(ServiceId::Netflix, a, true, false);
        assert_eq!(p.map(|p| (p.1, p.2)), Some((1140, 3540)));
        assert!(ep.is_none(), "a tile shows no episode line");
        let (p, ep) = m.card_progress(ServiceId::Netflix, a, true, true);
        assert_eq!(p.map(|p| (p.1, p.2)), Some((1140, 3540)));
        assert_eq!(ep.map(home::episode_text).as_deref(), Some("第 2 季第 4 集：卡片測試 2-4"));
        assert_eq!(m.card_progress(ServiceId::Netflix, b, true, true), (None, None));
        m.want_current(ServiceId::Netflix, vec!["89302".into()], "card", t);
        assert!(m.out.is_empty(), "cached: no request");
        assert_eq!(card_logs(&m, "card current request"), 1);
        // No title in the log lines.
        assert!(m.logs.iter().filter(|l| l.contains("card current")).all(|l| !l.contains("卡片測試")));
    }

    /// REQ-UX-004: a card of a show not in "continue watching" asks once; the second open uses
    /// the cache. Its tile in the other row has no bar, its open card has the episode and
    /// progress. A movie uses the home data. A new home drops the cache.
    #[test]
    fn card_current_open_once_and_home_clears() {
        let f = fake();
        let (mut m, t) = ready_model(&f);
        let row = m.home.rows.iter().position(|r| r.row.name == "卡片測試").unwrap();
        let items = m.home.rows[row].row.items.clone();
        let (movie, show, none) = (&items[0], &items[1], &items[2]);
        assert_eq!((movie.id.as_str(), show.id.as_str(), none.id.as_str()), ("89301", "89303", "89304"));
        assert_eq!(m.card_progress(ServiceId::Netflix, movie, false, false).0.map(|p| (p.1, p.2)), Some((1800, 5400)));
        assert_eq!(m.card_progress(ServiceId::Netflix, none, false, true), (None, None));
        for _ in 0..2 {
            m.want_current(ServiceId::Netflix, vec![show.id.clone()], "card", t);
            settle(&mut m, &f, t);
        }
        assert_eq!(card_logs(&m, "card current request service=netflix why=card ids=1"), 1);
        assert_eq!(m.card_progress(ServiceId::Netflix, show, false, false), (None, None), "no bar on a show tile of another row");
        let (p, ep) = m.card_progress(ServiceId::Netflix, show, false, true);
        assert_eq!(p.map(|p| (p.1, p.2)), Some((1620, 3840)));
        assert_eq!(ep.map(home::episode_text).as_deref(), Some("第 1 季第 3 集：卡片測試 1-3"));
        m.send(Job::Home(ServiceId::Netflix), true);
        settle(&mut m, &f, t);
        assert!(m.cur.is_empty(), "the home came again: no cache");
        m.want_current(ServiceId::Netflix, vec![show.id.clone()], "card", t);
        assert_eq!(m.out.len(), 1);
    }

    /// REQ-UX-004, 006: a failed request: no progress, no episode, one log line without the
    /// title; not asked again. A reply of an older home is dropped.
    #[test]
    fn card_current_failure_and_stale() {
        let mut f = fake();
        let (mut m, t) = ready_model(&f);
        f.fail = vec![FakeFail { op: "current".into(), from: Duration::ZERO, to: Duration::from_secs(3600) }];
        m.want_current(ServiceId::Netflix, vec!["89303".into()], "card", t);
        settle(&mut m, &f, t);
        assert_eq!(m.cur.get(&TitleKey::netflix(89303)), Some(&Cur::Failed));
        let fail: Vec<&String> = m.logs.iter().filter(|l| l.contains("card current failed")).collect();
        assert_eq!(fail.len(), 1);
        assert!(!fail[0].contains("卡片測試"), "{}", fail[0]);
        let show = TitleRef { id: "89303".into(), kind: Kind::Show, title: String::new(), poster: None, runtime_s: None, bookmark_s: None };
        assert_eq!(m.card_progress(ServiceId::Netflix, &show, false, true), (None, None));
        m.want_current(ServiceId::Netflix, vec!["89303".into()], "card", t);
        assert!(m.out.is_empty());
        // Stale: asked, then the home comes again before the reply.
        f.fail.clear();
        m.want_current(ServiceId::Netflix, vec!["89302".into()], "card", t);
        let (job, pgen) = m.out.pop().unwrap();
        m.send(Job::Home(ServiceId::Netflix), true);
        settle(&mut m, &f, t);
        let reply = run_job(&f, &job);
        m.apply(Done { job, pgen, reply }, t);
        assert_eq!(m.cur.get(&TitleKey::netflix(89302)), None, "stale reply dropped");
    }

    /// `Job::Current` runs at once, outside the lanes: none waits for or replaces another.
    #[test]
    fn loader_current_not_queued() {
        let src: Arc<dyn Source> = Arc::new(fake());
        let mut l = Loader::new(netflix(src), Arc::new(|| {}));
        for (i, id) in ["89302", "89303", "89305"].iter().enumerate() {
            l.submit(Job::Current { service: ServiceId::Netflix, ids: vec![id.to_string()] }, i as u64);
        }
        assert_eq!(l.waiting(), 0);
        let mut got = Vec::new();
        let t0 = Instant::now();
        while got.len() < 3 && t0.elapsed() < Duration::from_secs(5) {
            got.extend(l.poll().into_iter().map(|d| (d.pgen, matches!(d.reply, Reply::Current(Ok(_))))));
            std::thread::sleep(Duration::from_millis(5));
        }
        got.sort();
        assert_eq!(got, [(0, true), (1, true), (2, true)]);
        assert!(l.idle());
    }

    /// Lead decision 112 point 3: the `NFVIEW_INJECT_NET_ERR` wrapper passes `current` on.
    #[test]
    fn injected_passes_current_on() {
        let w = inject(ServiceId::Netflix, Arc::new(fake()));
        let got = w.current(&["89303".into(), "81000".into()]).unwrap();
        assert_eq!(got.iter().map(|(id, c)| (id.as_str(), c.id.as_str(), c.number)).collect::<Vec<_>>(), [("89303", "89303103", Some(3))]);
    }
}
