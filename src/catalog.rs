//! Netflix catalog: home rows, details, seasons and episodes, search (B1). Design: docs/catalog/api.md (branch B0).
//!
//! All calls are blocking (`ureq`, like `msl`). A GUI calls them on a worker thread.
//! Responses stay in memory only (REQ-BRW-071). Errors and log lines never contain cookies,
//! `authURL`, response bodies or image URL query strings (REQ-BRW-070).

use crate::catalog_gql::{self, GqlError};
use crate::catalog_pinot::{self as pinot, PinotError, PinotPage, SectionKind, Sections};
use crate::msl::{self, Cookies, Site, SiteError};
use crate::netinject::{self, Scope};
use crate::service::{self, Profile, ProfileError, Secret, ServiceId};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Items per page (`from` .. `from + 44`), as in the reference implementation.
pub const PAGE: u32 = 45;
/// Search result limit: the web UI `pageSize` of `SearchPageQueryResults`.
const SEARCH_MAX: u32 = 48;
/// LoCo rows read for the home structure (`componentSummary` only).
const LOCO_ROWS: usize = 50;
/// Extra LoCo ranks whose items come with the first home request (billboard and empty rows are dropped).
const HOME_SLACK: usize = 2;
/// `FetchMoreSections` requests of one Pinot home at most (lead, PR #351): the service may keep
/// saying `hasNextPage` with empty sections.
const FETCH_MORE_MAX: usize = 3;
/// `context` of the home row of 我的清單 (UX-NAV-MY).
const QUEUE: &str = "queue";
/// The top bar pages of the Netflix catalog (UX-NAV-MY, `Source::pages`).
pub const PAGES: [service::NavPage; 1] = [service::NavPage::My];
const TTL_HOME: Duration = Duration::from_secs(10 * 60);
const TTL_DETAILS: Duration = Duration::from_secs(60 * 60);
const TTL_SEARCH: Duration = Duration::from_secs(15 * 60);
/// Waits between the attempts after a connection error (3 retries).
const RETRY_DELAYS: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)];
const ITEM_FIELDS: [&str; 4] = ["title", "summary", "runtime", "bookmarkPosition"];
/// Episode list fields: `ITEM_FIELDS`, `creditsOffset` (B0 api.md 2.3.2, B4-FIX N5) and
/// `synopsis` (UX-DETAILS, REQ-UX-013).
const EPISODE_FIELDS: [&str; 6] = ["title", "summary", "runtime", "bookmarkPosition", "creditsOffset", "synopsis"];
const POSTER: (&str, u32, u32) = ("_665x375", 665, 375);
const BACKDROP: (&str, u32, u32) = ("_1920x1080", 1920, 1080);
/// Profile switch (docs/catalog/api.md 2.8.2). On www.netflix.com, not the `memberapi` prefix.
const PROFILE_SWITCH_URL: &str = "https://www.netflix.com/api/shakti/mre/profiles/switch";
/// Profile PIN check (docs/catalog/api.md 2.8.4).
const PROFILE_LOCK_URL: &str = "https://www.netflix.com/api/shakti/mre/profileLock";
const QUERY: &str = "drmSystem=widevine&falcor_server=0.1.0&withSize=false&materialize=false\
&routeAPIRequestsThroughFTL=false&isVolatileBillboardsEnabled=true&isTop10Supported=true\
&original_path=%2Fshakti%2Fmre%2FpathEvaluator";
/// Query of a Falcor call (`method=call`, docs/catalog/api.md 1.4): the values of the web
/// client's `postplay` call (docs/qa/DEF-NEXT-START-POS.md 8.1). Only for calls; get keeps `QUERY`.
const CALL_QUERY: &str = "webp=true&drmSystem=widevine&isVolatileBillboardsEnabled=true&isTop10Supported=true\
&hasVideoMerchInBob=true&hasVideoMerchInJaw=true&falcor_server=0.1.0&withSize=true&materialize=true\
&original_path=%2Fshakti%2Fmre%2FpathEvaluator&method=call";
/// The 3 `param` values of the `postplay` call, in this order (docs/qa/DEF-NEXT-START-POS.md 9).
const POSTPLAY_PARAMS: [&str; 3] = ["\"webp\"", "false", "false"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Movie,
    Show,
    Season,
    Episode,
    Supplemental,
    Unknown,
}

impl Kind {
    fn parse(s: Option<&str>) -> Kind {
        match s {
            Some("movie") => Kind::Movie,
            Some("show") => Kind::Show,
            Some("season") => Kind::Season,
            Some("episode") => Kind::Episode,
            Some("supplemental") => Kind::Supplemental,
            _ => Kind::Unknown,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Movie => "movie",
            Kind::Show => "show",
            Kind::Season => "season",
            Kind::Episode => "episode",
            Kind::Supplemental => "supplemental",
            Kind::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub url: String,
    pub width: u32,
    pub height: u32,
}

impl Image {
    /// The URL without its query string, for output and logs.
    pub fn display_url(&self) -> &str {
        self.url.split(['?', '#']).next().unwrap_or("")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TitleRef {
    /// The service's own id (`service::TitleKey::id`). Netflix: `u64::to_string`.
    pub id: String,
    pub kind: Kind,
    pub title: String,
    /// boxarts _665x375
    pub poster: Option<Image>,
    pub runtime_s: Option<u32>,
    /// None: no bookmark (-1).
    pub bookmark_s: Option<u32>,
}

/// Names one row of one home: the list id is valid only with the home `generation` it came from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RowId {
    pub generation: u64,
    pub list_id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Position in the LoCo, from 0 (billboard and empty rows keep their rank but are not listed).
    pub rank: usize,
    pub id: RowId,
    /// continueWatching, queue, topTen, ...
    pub context: String,
    /// displayName
    pub name: String,
    pub length: usize,
    /// First page (`per_row` items).
    pub items: Vec<TitleRef>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Home {
    /// Plus 1 each time the home is fetched again.
    pub generation: u64,
    pub rows: Vec<Row>,
    /// The billboard (UX-HOME, REQ-UX-001). None: the service gave none. Boxed: `Home` is in
    /// `RowOutcome::Refreshed`.
    pub billboard: Option<Box<Billboard>>,
}

/// The billboard of a home (UX-HOME, REQ-UX-001): the first item of the first `billboard` row
/// (docs/ux-flow/research.md section 4, way A). Its synopsis and backdrop come with the home
/// request.
#[derive(Debug, Clone, PartialEq)]
pub struct Billboard {
    pub item: TitleRef,
    pub synopsis: String,
    /// boxarts _1920x1080
    pub backdrop: Option<Image>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Details {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub synopsis: String,
    pub year: Option<u16>,
    pub maturity: Option<String>,
    pub runtime_s: Option<u32>,
    pub season_count: Option<u32>,
    pub episode_count: Option<u32>,
    pub bookmark_s: Option<u32>,
    pub credits_offset_s: Option<u32>,
    /// Intro (start, end), seconds (UX-SKIP, REQ-UX-030): the "跳過片頭" button. None: not
    /// known. Netflix gives none yet (the source is not observed, `docs/ux-flow/research.md`).
    pub intro_s: Option<(u32, u32)>,
    /// For progress reports (B4).
    pub request_id: Option<String>,
    /// trackId_jaw (movie) or trackId_jawEpisode (episode).
    pub track_id: Option<u64>,
    /// boxarts _1920x1080
    pub backdrop: Option<Image>,
    /// A show: the episode the service plays next (UX-DETAILS, REQ-UX-011). None: not known.
    pub current_episode: Option<EpisodeRef>,
    /// The trailer id (UX-TRAILER-BTN, REQ-UX-072, lead decision 119): Netflix Falcor
    /// `promoVideo.id` of the details request. None: no trailer (the details page shows no
    /// "預告及更多資訊" section). Never logged.
    pub trailer_id: Option<String>,
}

/// An episode named by a show (`Details::current_episode`).
#[derive(Debug, Clone, PartialEq)]
pub struct EpisodeRef {
    pub id: String,
    /// Season number, when the service gives it.
    pub season: Option<u32>,
}

/// The current episode of a show, for its card (UX-CARD, lead decision 112, REQ-UX-004, 006):
/// Falcor `["videos",<show id>,"current",ITEM_FIELDS]`.
#[derive(Debug, Clone, PartialEq)]
pub struct CurrentEp {
    pub id: String,
    /// Season and episode number, when the summary gives them (`season`, `episode`, as in the
    /// episode list).
    pub season: Option<u32>,
    pub number: Option<u32>,
    pub title: String,
    pub runtime_s: Option<u32>,
    /// None: no bookmark (-1).
    pub bookmark_s: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Season {
    pub id: String,
    pub number: u32,
    pub short_name: String,
    pub episode_count: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    /// manifest viewableId (Netflix)
    pub id: String,
    pub season: u32,
    pub number: u32,
    pub title: String,
    pub runtime_s: Option<u32>,
    pub bookmark_s: Option<u32>,
    /// End credits start, seconds (`creditsOffset`), as in `Details`.
    pub credits_offset_s: Option<u32>,
    /// Intro (start, end), seconds, as in `Details`.
    pub intro_s: Option<(u32, u32)>,
    /// interestingMoment _665x375
    pub still: Option<Image>,
    /// Synopsis of the episode (UX-DETAILS, REQ-UX-013). None: the service gave none.
    pub synopsis: Option<String>,
}

/// The 3 values of Falcor `videos.<id>.postplay` that omniplay keeps (DEF-NEXT-START-POS,
/// REQ-UX-036, `docs/catalog/api.md` 2.9). The other fields of the answer are not kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostPlay {
    /// The episode the service plays next: `items[0].actions[0].videoId`, else `items[0].videoId`.
    pub next_id: String,
    /// Where the next episode starts (`items[0].actions[0].seamlessStartMillis`), ms.
    pub next_start_ms: u64,
    /// The seamless end of the episode that plays (`currentEpisodeSeamlessData.seamlessEndMillis`),
    /// ms. Kept for a later task (countdown position, triage 6.2); not used yet.
    pub end_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// `from` of the next page.
    pub next: Option<u32>,
}

/// Messages carry only request names, ids and HTTP status codes.
#[derive(Debug, Clone, PartialEq)]
pub enum CatalogError {
    /// Connection failed after 3 retries.
    Network,
    /// Login rejected (Netflix: no reactContext, or not a current member). The value is the
    /// `omniplay login` argument of the service, for example `netflix`.
    NotLoggedIn(&'static str),
    /// The row's list id is no longer valid: fetch the home again (docs/catalog/api.md 6.2).
    StaleRow,
    Api(String),
    Parse(String),
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CatalogError::Network => f.write_str("catalog: network error (3 retries failed)"),
            CatalogError::NotLoggedIn(s) => write!(f, "catalog: not logged in (run `omniplay login {s}`)"),
            CatalogError::StaleRow => f.write_str("catalog: row expired, reload the home page"),
            CatalogError::Api(m) => write!(f, "catalog: API error: {m}"),
            CatalogError::Parse(m) => write!(f, "catalog: unexpected response: {m}"),
        }
    }
}

impl std::error::Error for CatalogError {}

/// Result of `Catalog::row_op` (one user action on a row).
#[derive(Debug, Clone, PartialEq)]
pub enum RowOutcome {
    /// The row id was still valid.
    Page(Page<TitleRef>),
    /// The row was stale and the home was fetched again. `index` is the row in `home.rows`
    /// that replaces the old one. `matched` false: no row with the same context and name,
    /// so this is the first row from 0 (rule 5).
    Refreshed { home: Home, index: usize, matched: bool, page: Page<TitleRef> },
}

type Res<T> = Result<T, CatalogError>;
type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;
type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// One HTTP exchange. `Err` is a connection error (retried); the string is safe to log.
trait Http: Send + Sync {
    /// POST a form; returns the status code and, for 200, the body.
    fn post(&self, url: &str, headers: &[(&str, String)], body: &str) -> Result<(u16, String), String>;
    /// GET; returns the status code and, for 200, the body.
    fn get(&self, url: &str, headers: &[(&str, String)]) -> Result<(u16, String), String>;
    /// Read `/browse` again.
    fn fetch_site(&self, cookies: &Cookies) -> Result<Site, SiteError>;
    /// GET the `/browse` HTML (the Pinot home, TD-NF-HOME-PINOT); same result as `get`.
    fn browse(&self, cookies: &Cookies) -> Result<(u16, String), String>;
}

struct UreqHttp {
    agent: ureq::Agent,
    browse_url: String,
}

fn transport_msg(e: &(dyn std::error::Error + 'static)) -> String {
    if msl::is_timeout(e) { "catalog request timed out".into() } else { "catalog request failed".into() }
}

impl Http for UreqHttp {
    fn post(&self, url: &str, headers: &[(&str, String)], body: &str) -> Result<(u16, String), String> {
        let mut req = self.agent.post(url);
        for (k, v) in headers {
            req = req.set(k, v);
        }
        match req.send_string(body) {
            Ok(r) => {
                let code = r.status();
                r.into_string().map(|b| (code, b)).map_err(|e| transport_msg(&e))
            }
            Err(ureq::Error::Status(code, _)) => Ok((code, String::new())),
            Err(e) => Err(transport_msg(&e)),
        }
    }

    fn get(&self, url: &str, headers: &[(&str, String)]) -> Result<(u16, String), String> {
        let mut req = self.agent.get(url);
        for (k, v) in headers {
            req = req.set(k, v);
        }
        match req.call() {
            Ok(r) => {
                let code = r.status();
                r.into_string().map(|b| (code, b)).map_err(|e| transport_msg(&e))
            }
            Err(ureq::Error::Status(code, _)) => Ok((code, String::new())),
            Err(e) => Err(transport_msg(&e)),
        }
    }

    fn fetch_site(&self, cookies: &Cookies) -> Result<Site, SiteError> {
        Site::fetch_from(&self.agent, &self.browse_url, cookies)
    }

    fn browse(&self, cookies: &Cookies) -> Result<(u16, String), String> {
        self.get(&self.browse_url, &[("User-Agent", msl::UA.to_string()), ("Cookie", cookies.header())])
    }
}

/// Fault injection for the `catalog` scope (lead decision 31): inside the
/// `NFVIEW_INJECT_NET_ERR` window, `Err("injected network error (catalog)")`, which takes
/// the same retry path as a real network error.
pub(crate) fn inject_check() -> Result<(), String> {
    netinject::check(Scope::Catalog).map_err(|e| e.to_string())
}

struct Cached<T> {
    at: Instant,
    value: T,
}

struct HomeRow {
    row: Row,
    /// Items requested for the first page (0: not fetched).
    fetched: usize,
}

struct HomeCache {
    at: Instant,
    generation: u64,
    rows: Vec<HomeRow>,
    billboard: Option<Box<Billboard>>,
}

/// A fetched home: rows, billboard, and the Pinot rows when it came from Pinot (None: `loco`).
struct HomeFetch {
    rows: Vec<HomeRow>,
    billboard: Option<Box<Billboard>>,
    pinot: Option<PinotHome>,
}

/// The Pinot sections of the home of `generation` (TD-NF-HOME-PINOT). Row pages and fills read
/// the video ids here and ask `FetchMoreSections` again with the cursor of the section before.
#[derive(Clone)]
struct PinotHome {
    generation: u64,
    page_id: String,
    rows: HashMap<String, PinotRow>,
}

#[derive(Clone)]
struct PinotRow {
    /// `sectionsAfterCursor` that gives this section first: the cursor of the section before
    /// (None: the first section, or the section before had none).
    after: Option<String>,
    /// False: no cursor for this section (`after` is None), so it cannot be asked again. The
    /// first section is not asked again: the web UI never sends a `null` cursor (lead decision 122).
    pageable: bool,
    ids: Vec<u64>,
    /// The entities have a next page.
    more: bool,
    /// Ids dropped after playback (continueWatching): ask the section again.
    stale: bool,
}

/// Why the Pinot home was not used: a Pinot error (fall back to `loco`) or a catalog error
/// (returned as is: not logged in, Falcor `videos` failed, ...).
enum PinotFail {
    Pinot(PinotError),
    Catalog(CatalogError),
}

impl From<CatalogError> for PinotFail {
    fn from(e: CatalogError) -> Self {
        PinotFail::Catalog(e)
    }
}

/// A Pinot error of a row request, as a `CatalogError`.
fn pinot_err(what: &str, e: PinotError) -> CatalogError {
    match e {
        PinotError::Network => CatalogError::Network,
        e => CatalogError::Api(format!("{what}: pinot {e}")),
    }
}

#[derive(Default)]
struct State {
    generation: u64,
    home: Option<HomeCache>,
    home_busy: bool,
    rows: HashMap<(String, u32), Cached<Page<TitleRef>>>,
    details: HashMap<u64, Cached<Details>>,
    seasons: HashMap<u64, Cached<Vec<Season>>>,
    episodes: HashMap<(u64, u32), Cached<Page<Episode>>>,
    search: HashMap<(String, u32), Cached<Page<TitleRef>>>,
    /// Goes up by 1 on each profile switch. A fetch started under an older profile stores nothing.
    profile_epoch: u64,
    /// The `Site` may be of another profile than the session (M5, #205 review): set when a
    /// switch request went through, cleared only when a new `Site` was read. While set, no home
    /// goes to the disk catalog cache.
    site_stale: bool,
    /// Profile ids of the last `profiles` call, in list order (log lines use "profile #n").
    profile_ids: Vec<String>,
    /// The Pinot rows of the home (None: the home came from `loco`).
    pinot: Option<PinotHome>,
}

/// Held during a home fetch (lock not held). If the fetch panics, clears `home_busy` and wakes
/// the waiters. The normal path clears the flag itself, in the same lock that stores the result,
/// so a waiter never sees "not busy" before the result is there.
struct BusyGuard<'a>(&'a Catalog);

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.lock().home_busy = false;
            self.0.home_done.notify_all();
        }
    }
}

pub struct Catalog {
    cookies: Cookies,
    site: Arc<RwLock<Site>>,
    http: Box<dyn Http>,
    clock: Clock,
    log: Log,
    retry: Vec<Duration>,
    state: Mutex<State>,
    home_done: Condvar,
    /// Base directory of the catalog cache (M5, `cache_base`). None: no cache is written (the
    /// parts of the unit tests, so they never write the user's cache).
    cache_base: Option<PathBuf>,
}

impl Catalog {
    /// `site` is shared with `Msl`: a refresh after HTTP 404/401 updates both.
    pub fn new(cookies: Cookies, site: Arc<RwLock<Site>>) -> Self {
        let http = UreqHttp { agent: msl::http_agent(msl::HTTP_READ_TIMEOUT), browse_url: msl::BROWSE_URL.into() };
        let mut c = Self::with_parts(cookies, site, Box::new(http), Arc::new(Instant::now), Arc::new(|m| eprintln!("{m}")), RETRY_DELAYS.to_vec());
        c.cache_base = Some(cache_base());
        c
    }

    fn with_parts(cookies: Cookies, site: Arc<RwLock<Site>>, http: Box<dyn Http>, clock: Clock, log: Log, retry: Vec<Duration>) -> Self {
        Catalog { cookies, site, http, clock, log, retry, state: Mutex::new(State::default()), home_done: Condvar::new(), cache_base: None }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn now(&self) -> Instant {
        (self.clock)()
    }

    fn fresh(&self, at: Instant, ttl: Duration) -> bool {
        self.now().saturating_duration_since(at) < ttl
    }

    /// Store a fetched value, unless the profile changed since the fetch started (`epoch`).
    fn store(&self, epoch: u64, f: impl FnOnce(&mut State, Instant)) {
        let at = self.now();
        let mut st = self.lock();
        if st.profile_epoch == epoch {
            f(&mut st, at);
        }
    }

    /// Home rows (billboard and empty rows removed), first `per_row` items of the first `rows` rows.
    /// Concurrent calls share one fetch, so `generation` goes up by 1 per fetch.
    pub fn home(&self, rows: usize, per_row: usize) -> Res<Home> {
        let per_row = per_row.clamp(1, PAGE as usize);
        let rows = rows.clamp(1, LOCO_ROWS);
        let mut st = self.lock();
        loop {
            if st.home_busy {
                st = self.home_done.wait(st).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            let valid = st.home.as_ref().is_some_and(|h| self.fresh(h.at, TTL_HOME));
            if !valid {
                st.home = None;
                st.home_busy = true;
                let epoch = st.profile_epoch;
                drop(st);
                let busy = BusyGuard(self);
                let r = self.fetch_home(rows, per_row);
                drop(busy);
                st = self.lock();
                st.home_busy = false;
                self.home_done.notify_all();
                if st.profile_epoch != epoch {
                    continue; // The profile changed during the fetch: fetch again for the new one.
                }
                let HomeFetch { rows: mut fetched, billboard, pinot } = r?;
                st.generation += 1;
                let generation = st.generation;
                for r in &mut fetched {
                    r.row.id.generation = generation;
                }
                st.pinot = pinot.map(|p| PinotHome { generation, ..p });
                st.home = Some(HomeCache { at: self.now(), generation, rows: fetched, billboard });
                continue;
            }
            let h = st.home.as_ref().unwrap();
            let missing: Vec<String> = h.rows.iter().take(rows).filter(|r| r.fetched < per_row).map(|r| r.row.id.list_id.clone()).collect();
            if missing.is_empty() {
                let rows = h.rows.iter().take(rows).map(|r| {
                    let mut row = r.row.clone();
                    row.items.truncate(per_row);
                    row
                });
                return Ok(Home { generation: h.generation, rows: rows.collect(), billboard: h.billboard.clone() });
            }
            // Some rows lack items (more per_row, more rows, or cleared after play): fill them.
            let generation = h.generation;
            st.home_busy = true;
            drop(st);
            let busy = BusyGuard(self);
            let r = self.fetch_row_items(&missing, per_row);
            drop(busy);
            st = self.lock();
            st.home_busy = false;
            self.home_done.notify_all();
            let filled = r?;
            if let Some(h) = st.home.as_mut().filter(|h| h.generation == generation) {
                for hr in h.rows.iter_mut().filter(|r| missing.contains(&r.row.id.list_id)) {
                    // A list missing from the answer keeps no items; do not ask again for this home.
                    hr.row.items = filled.get(&hr.row.id.list_id).cloned().unwrap_or_default();
                    hr.fetched = per_row;
                }
            }
        }
    }

    /// The home from the Pinot page (docs/catalog/api.md 2.1); on a Pinot error, one log line
    /// and the home from `loco` (lead decision, issue #350).
    fn fetch_home(&self, rows: usize, per_row: usize) -> Res<HomeFetch> {
        match self.fetch_home_pinot(rows, per_row) {
            Ok(f) => Ok(f),
            Err(PinotFail::Catalog(e)) => Err(e),
            Err(PinotFail::Pinot(e)) => {
                (self.log)(&format!("[catalog] pinot failed: {e}; using loco"));
                let (rows, billboard) = self.fetch_home_loco(rows, per_row)?;
                Ok(HomeFetch { rows, billboard, pinot: None })
            }
        }
    }

    /// The Pinot page: the one of the shared `Site` when it is fresh (read at the start, so no
    /// second `/browse` read) and the `Site` is of the session's profile; else `/browse` again.
    /// A Pinot error of the start page does not stop that read (DEF-NF-PINOT-NOCACHE): it is
    /// logged (kind only) and `/browse` is read once more. When that page has no readable cache,
    /// one more line gives its structure only (`pinot::CacheDiag`, DEF-NF-PINOT-GATE).
    fn pinot_page(&self) -> Result<PinotPage, PinotFail> {
        let taken = {
            let st = self.lock();
            if st.site_stale { None } else { self.site.write().unwrap_or_else(|e| e.into_inner()).pinot.take() }
        };
        match taken {
            Some(Ok(p)) if self.fresh(p.at, TTL_HOME) => return Ok(self.pinot_source(p)),
            Some(Err(e)) => (self.log)(&format!("[catalog] pinot start page: {e}; reading /browse again")),
            _ => {}
        }
        let (code, html) = self.with_retry("home page", || self.http.browse(&self.cookies))?;
        if code != 200 {
            return Err(PinotFail::Pinot(PinotError::Http(code)));
        }
        pinot::from_html(&html, self.now()).map(|p| self.pinot_source(p)).map_err(|e| {
            if e.cache_miss() {
                (self.log)(&format!("[catalog] pinot cache: {}", pinot::cache_diag(&html)));
            }
            PinotFail::Pinot(e)
        })
    }

    /// Log where the cache of `p` was read when it is not the parsed reactContext alone
    /// (`pinot::CacheSource::note`, lead decision 120).
    fn pinot_source(&self, p: PinotPage) -> PinotPage {
        if let Some(note) = p.source.note() {
            (self.log)(&format!("[catalog] pinot cache: {note}"));
        }
        p
    }

    /// POST `FetchMoreSections`: `count` sections after the cursor `after`, up to `carousel`
    /// entities each. An answer with `errors` logs their structure (`pinot::errors_diag`, lead
    /// decision 122) and gives `PinotError::Errors`.
    fn fetch_more(&self, page_id: &str, after: &str, count: usize, carousel: usize) -> Result<Sections, PinotError> {
        let body = pinot::fetch_more_body(page_id, after, count, carousel);
        let headers = pinot::headers(&msl::read_site(&self.site), &self.cookies);
        let (code, text) = self.post_retry("home sections", catalog_gql::URL, &headers, &body).map_err(|_| PinotError::Network)?;
        if code != 200 {
            return Err(PinotError::Http(code));
        }
        pinot::parse_fetch_more(&text).inspect_err(|e| {
            if *e == PinotError::Errors {
                (self.log)(&format!("[catalog] pinot errors: {}", pinot::errors_diag(&text)));
            }
        })
    }

    /// Section `list_id` again (one `FetchMoreSections`, `sectionCount` 1, the cursor of the
    /// section before). Ok(None): another section came, or none (the row is gone).
    fn fetch_section(&self, page_id: &str, list_id: &str, row: &PinotRow, carousel: usize) -> Result<Option<pinot::RowSection>, PinotError> {
        let after = row.after.as_deref().ok_or(PinotError::Field("cursor"))?;
        let got = self.fetch_more(page_id, after, 1, carousel)?;
        Ok(got.sections.into_iter().next().and_then(|s| match s.kind {
            SectionKind::Row(r) if r.id == list_id => Some(r),
            _ => None,
        }))
    }

    /// Home from Pinot (docs/catalog/api.md 2.1): the sections of the page, then
    /// `FetchMoreSections` until `rows` rows with videos (one request for all that are missing),
    /// then the titles, posters and bookmarks of the first `per_row` videos of the first `rows`
    /// rows and the billboard in one Falcor `videos` request. Rank is the section order.
    fn fetch_home_pinot(&self, rows: usize, per_row: usize) -> Result<HomeFetch, PinotFail> {
        let page = self.pinot_page()?;
        let page_id = page.page_id;
        let Sections { mut sections, mut end_cursor, mut has_next } = page.first;
        let listed = |s: &[pinot::Section]| s.iter().filter(|s| matches!(&s.kind, SectionKind::Row(r) if !r.ids.is_empty())).count();
        // Why the loop stopped before `rows` rows (an error only when no row came at all).
        let mut stopped = None;
        let mut calls = 0;
        while listed(&sections) < rows && has_next {
            if calls == FETCH_MORE_MAX {
                stopped = Some(PinotError::FetchMoreLimit);
                break;
            }
            let Some(after) = end_cursor.clone() else { return Err(PinotFail::Pinot(PinotError::Field("endCursor"))) };
            calls += 1;
            // The cursor of the cache (`pageInfo.endCursor`, else the cursor of its last section)
            // or of the answer before; the counts of the web UI (lead decision 122).
            let more = self.fetch_more(&page_id, &after, pinot::SECTION_COUNT, pinot::CAROUSEL_PAGE_SIZE).map_err(PinotFail::Pinot)?;
            if more.sections.is_empty() {
                break;
            }
            sections.extend(more.sections);
            if more.end_cursor.as_deref() == Some(after.as_str()) {
                stopped = Some(PinotError::CursorStuck);
                break;
            }
            (end_cursor, has_next) = (more.end_cursor, more.has_next);
        }
        let mut out = Vec::new();
        let mut prows = HashMap::new();
        let mut billboard_id = None;
        let mut billboard_seen = false;
        let mut prev: Option<String> = None;
        for (rank, s) in sections.into_iter().enumerate() {
            let (after, pageable) = (prev.clone(), prev.is_some());
            prev = s.cursor;
            match s.kind {
                SectionKind::Billboard(id) => {
                    if !billboard_seen {
                        billboard_id = id;
                    }
                    billboard_seen = true;
                }
                SectionKind::Row(r) if !r.ids.is_empty() && !prows.contains_key(&r.id) => {
                    let length = r.total.unwrap_or(if r.more { r.ids.len() + PAGE as usize } else { r.ids.len() });
                    out.push(HomeRow {
                        row: Row { rank, id: RowId { generation: 0, list_id: r.id.clone() }, context: r.context, name: r.name, length, items: Vec::new() },
                        fetched: 0,
                    });
                    prows.insert(r.id, PinotRow { after, pageable, ids: r.ids, more: r.more, stale: false });
                }
                _ => {}
            }
        }
        if out.is_empty() {
            return Err(PinotFail::Pinot(stopped.unwrap_or(PinotError::Field("sections"))));
        }
        let mut ids: Vec<u64> = Vec::new();
        for hr in out.iter().take(rows) {
            for id in prows[&hr.row.id.list_id].ids.iter().take(per_row) {
                if !ids.contains(id) {
                    ids.push(*id);
                }
            }
        }
        let g = self.videos_graph("home", &ids, billboard_id)?;
        for hr in out.iter_mut().take(rows) {
            hr.row.items = self.titles_in("home", &g, &prows[&hr.row.id.list_id].ids[..prows[&hr.row.id.list_id].ids.len().min(per_row)]);
            hr.fetched = per_row;
        }
        let billboard = billboard_id.and_then(|id| {
            let entry = json!({"$type": "ref", "value": ["videos", id.to_string()]});
            let item = parse_title(&g, &entry)?;
            let v = resolve(&g, &entry)?;
            Some(Box::new(Billboard { item, synopsis: str_field(&g, v, "synopsis"), backdrop: image(&g, v, "boxarts", BACKDROP) }))
        });
        Ok(HomeFetch { rows: out, billboard, pinot: Some(PinotHome { generation: 0, page_id, rows: prows }) })
    }

    /// Falcor `videos` of `ids` (title fields, poster) and of `billboard` (also synopsis and
    /// backdrop), in one request. No ids and no billboard: no request.
    fn videos_graph(&self, what: &str, ids: &[u64], billboard: Option<u64>) -> Res<Value> {
        let mut keys: Vec<String> = ids.iter().map(u64::to_string).collect();
        if let Some(b) = billboard.map(|b| b.to_string()).filter(|b| !keys.contains(b)) {
            keys.push(b);
        }
        if keys.is_empty() {
            return Ok(Value::Null);
        }
        let mut paths = vec![json!(["videos", keys, ITEM_FIELDS]), json!(["videos", keys, "boxarts", POSTER.0, "jpg"])];
        if let Some(b) = billboard {
            paths.push(json!(["videos", [b.to_string()], "synopsis"]));
            paths.push(json!(["videos", [b.to_string()], "boxarts", BACKDROP.0, "jpg"]));
        }
        self.path_request(what, &paths)
    }

    /// Titles of `ids` in graph `g`, in the order of `ids`. Ids without a `videos` entry are
    /// dropped and logged with the graph key names only.
    fn titles_in(&self, what: &str, g: &Value, ids: &[u64]) -> Vec<TitleRef> {
        let items: Vec<TitleRef> =
            ids.iter().filter_map(|id| parse_title(g, &json!({"$type": "ref", "value": ["videos", id.to_string()]}))).collect();
        if items.len() < ids.len() {
            let top: Vec<&str> = g.as_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default();
            (self.log)(&format!(
                "[catalog] {what}: {} of {} ids without videos entry (graph keys: {})",
                ids.len() - items.len(),
                ids.len(),
                top.join(",")
            ));
        }
        items
    }

    /// Home rows from `loco`, and the billboard: the first item of the first `billboard` row. The rank of
    /// that row is not known before the answer, so item 0 of every rank of the request also
    /// asks for `synopsis` and the backdrop (UX-HOME, docs/ux-flow/research.md section 4).
    fn fetch_home_loco(&self, rows: usize, per_row: usize) -> Res<(Vec<HomeRow>, Option<Box<Billboard>>)> {
        let ranks = json!({"from": 0, "to": rows + HOME_SLACK - 1});
        let items = json!({"from": 0, "to": per_row - 1});
        let mut paths = vec![
            json!(["loco", "componentSummary"]),
            json!(["loco", {"from": 0, "to": LOCO_ROWS}, "componentSummary"]),
        ];
        paths.extend(item_paths(json!(["loco", ranks, items]), POSTER.0));
        paths.push(json!(["loco", ranks, 0, "reference", "synopsis"]));
        paths.push(json!(["loco", ranks, 0, "reference", "boxarts", BACKDROP.0, "jpg"]));
        let g = self.path_request("home", &paths)?;
        let root = resolve(&g, g.get("loco").unwrap_or(&Value::Null)).ok_or_else(|| CatalogError::Parse("home: no loco".into()))?;
        let mut out = Vec::new();
        let mut billboard = None;
        let mut billboard_seen = false;
        for (rank, entry) in list_entries(&g, root) {
            let Some(list_id) = ref_path(entry).and_then(|p| (p.len() == 2 && p[0] == "lists").then(|| p[1].clone())) else {
                continue;
            };
            let Some(list) = resolve(&g, entry) else { continue };
            let Some(sum) = list.get("componentSummary").and_then(|v| resolve(&g, v)) else { continue };
            let context = sum.get("context").and_then(Value::as_str).unwrap_or_default().to_string();
            let length = sum.get("length").and_then(Value::as_u64).unwrap_or(0) as usize;
            let has_items = rank < rows + HOME_SLACK;
            if context == "billboard" {
                // Only the first billboard row counts; its row is not listed.
                if !billboard_seen && has_items {
                    billboard = parse_billboard(&g, list);
                }
                billboard_seen = true;
                continue;
            }
            if length == 0 {
                continue;
            }
            let items = if has_items { parse_titles(&g, list).0 } else { Vec::new() };
            out.push(HomeRow {
                row: Row {
                    rank,
                    id: RowId { generation: 0, list_id },
                    context,
                    name: sum.get("displayName").and_then(Value::as_str).unwrap_or_default().to_string(),
                    length,
                    items,
                },
                fetched: if has_items { per_row } else { 0 },
            });
        }
        Ok((out, billboard))
    }

    /// First `per_row` items of each list, in one request. Lists missing from the answer are left out.
    fn fetch_row_items(&self, list_ids: &[String], per_row: usize) -> Res<HashMap<String, Vec<TitleRef>>> {
        let pinot = {
            let st = self.lock();
            let generation = st.home.as_ref().map(|h| h.generation);
            st.pinot.clone().filter(|p| Some(p.generation) == generation)
        };
        if let Some(p) = pinot {
            return self.pinot_row_items(p, list_ids, per_row);
        }
        let items = json!({"from": 0, "to": per_row - 1});
        let paths: Vec<Value> = list_ids.iter().flat_map(|id| item_paths(json!(["lists", id, items]), POSTER.0)).collect();
        let g = self.path_request("home rows", &paths)?;
        let mut out = HashMap::new();
        for id in list_ids {
            if let Some(list) = g.get("lists").and_then(|l| l.get(id)).and_then(|v| resolve(&g, v)) {
                out.insert(id.clone(), parse_titles(&g, list).0);
            }
        }
        Ok(out)
    }

    /// `fetch_row_items` of a Pinot home: the stored video ids; a row cleared after playback is
    /// asked again with its section cursor first. One Falcor `videos` request for all rows.
    fn pinot_row_items(&self, p: PinotHome, list_ids: &[String], per_row: usize) -> Res<HashMap<String, Vec<TitleRef>>> {
        let mut want: Vec<(String, Vec<u64>)> = Vec::new();
        for id in list_ids {
            let Some(mut r) = p.rows.get(id).cloned() else { continue };
            if r.stale {
                if !r.pageable {
                    continue;
                }
                let Some(sec) = self.fetch_section(&p.page_id, id, &r, pinot::CAROUSEL_PAGE_SIZE).map_err(|e| pinot_err("home rows", e))? else {
                    continue;
                };
                (r.ids, r.more, r.stale) = (sec.ids, sec.more, false);
                self.update_pinot_row(p.generation, id, &r);
            }
            want.push((id.clone(), r.ids.into_iter().take(per_row).collect()));
        }
        let mut ids: Vec<u64> = Vec::new();
        for id in want.iter().flat_map(|(_, v)| v) {
            if !ids.contains(id) {
                ids.push(*id);
            }
        }
        let g = self.videos_graph("home rows", &ids, None)?;
        Ok(want.into_iter().map(|(l, v)| (l, self.titles_in("home rows", &g, &v))).collect())
    }

    /// Store the refreshed row `list_id` of the Pinot home of `generation`.
    fn update_pinot_row(&self, generation: u64, list_id: &str, row: &PinotRow) {
        let mut st = self.lock();
        if let Some(p) = st.pinot.as_mut().filter(|p| p.generation == generation) {
            p.rows.insert(list_id.to_string(), row.clone());
        }
    }

    /// The home and row caches dropped because row `id` is gone (rule 2 of docs/catalog/api.md
    /// 6.2). Only a row of the current home may drop it: a newer home has its own list ids.
    fn drop_gone_row(st: &mut State, id: &RowId) {
        if id.generation == st.generation {
            st.home = None;
            st.rows.retain(|(l, _), _| *l != id.list_id);
        }
    }

    /// One page of a row of a Pinot home: the stored video ids; past them, the section again with
    /// the cursor of the section before (`FetchMoreSections`, `carouselPageSize` up to the end of
    /// the page). Another section in its place: `StaleRow` (docs/catalog/api.md 6.2).
    fn pinot_row(&self, id: &RowId, from: u32, page_id: &str, row: Option<PinotRow>) -> Res<Page<TitleRef>> {
        let Some(mut r) = row else { return Err(CatalogError::StaleRow) };
        let end = from as usize + PAGE as usize;
        if r.pageable && (r.stale || (r.more && r.ids.len() < end)) {
            match self.fetch_section(page_id, &id.list_id, &r, end).map_err(|e| pinot_err("row", e))? {
                Some(sec) => {
                    (r.ids, r.more, r.stale) = (sec.ids, sec.more, false);
                    self.update_pinot_row(id.generation, &id.list_id, &r);
                }
                None => {
                    Self::drop_gone_row(&mut self.lock(), id);
                    return Err(CatalogError::StaleRow);
                }
            }
        }
        let slice = &r.ids[(from as usize).min(r.ids.len())..end.min(r.ids.len())];
        let items = if slice.is_empty() { Vec::new() } else { self.titles_in("row", &self.videos_graph("row", slice, None)?, slice) };
        // An empty page ends the row, even when the service still says `more` (it may cap
        // `carouselPageSize`): no next page that would come back empty again.
        let next = (!slice.is_empty() && (end < r.ids.len() || (r.more && r.pageable))).then(|| from.checked_add(PAGE)).flatten();
        let page = Page { items, next };
        let mut st = self.lock();
        if id.generation == st.generation {
            st.rows.insert((id.list_id.clone(), from), Cached { at: self.now(), value: page.clone() });
        }
        Ok(page)
    }

    /// One page of a row. Rules 1 and 2 of docs/catalog/api.md 6.2: `StaleRow` without a request
    /// when `id` comes from an older home; `StaleRow` and the home cache dropped when the list is gone.
    pub fn row(&self, id: &RowId, from: u32) -> Res<Page<TitleRef>> {
        let pinot = {
            let st = self.lock();
            if id.generation != st.generation {
                return Err(CatalogError::StaleRow);
            }
            if let Some(c) = st.rows.get(&(id.list_id.clone(), from)).filter(|c| self.fresh(c.at, TTL_HOME)) {
                return Ok(c.value.clone());
            }
            st.pinot.as_ref().filter(|p| p.generation == id.generation).map(|p| (p.page_id.clone(), p.rows.get(&id.list_id).cloned()))
        };
        if let Some((page_id, r)) = pinot {
            return self.pinot_row(id, from, &page_id, r);
        }
        let Some(to) = from.checked_add(PAGE - 1) else { return Ok(Page { items: Vec::new(), next: None }) };
        let range = json!({"from": from, "to": to});
        let mut paths = item_paths(json!(["lists", id.list_id, range]), POSTER.0);
        paths.push(json!(["lists", id.list_id, "componentSummary"]));
        let g = self.path_request("row", &paths)?;
        let list = g.get("lists").and_then(|l| l.get(&id.list_id)).and_then(|v| resolve(&g, v));
        let mut st = self.lock();
        let Some(list) = list else {
            Self::drop_gone_row(&mut st, id);
            return Err(CatalogError::StaleRow);
        };
        let (items, count) = parse_titles(&g, list);
        let page = Page { items, next: if count >= PAGE as usize { from.checked_add(PAGE) } else { None } };
        if id.generation == st.generation {
            st.rows.insert((id.list_id.clone(), from), Cached { at: self.now(), value: page.clone() });
        }
        Ok(page)
    }

    /// One user action on a row (rules 4 to 6 of docs/catalog/api.md 6.2): on `StaleRow`, fetch the
    /// home once, find the row with the same context and name (closest rank), and read the same `from`.
    /// No match: the first row from 0. A second `StaleRow` is returned as is (show the retry message).
    pub fn row_op(&self, old: &Row, from: u32, rows: usize, per_row: usize) -> Res<RowOutcome> {
        match self.row(&old.id, from) {
            Err(CatalogError::StaleRow) => {}
            r => return r.map(RowOutcome::Page),
        }
        let home = self.home(rows, per_row)?;
        let (index, matched, from) = match match_row(&home, old) {
            Some(i) => (i, true, from),
            None if !home.rows.is_empty() => (0, false, 0),
            None => return Err(CatalogError::StaleRow),
        };
        let page = self.row(&home.rows[index].id, from)?;
        Ok(RowOutcome::Refreshed { home, index, matched, page })
    }

    pub fn details(&self, id: u64) -> Res<Details> {
        let epoch = {
            let st = self.lock();
            if let Some(c) = st.details.get(&id).filter(|c| self.fresh(c.at, TTL_DETAILS)) {
                return Ok(c.value.clone());
            }
            st.profile_epoch
        };
        let fields = [
            "title", "summary", "synopsis", "releaseYear", "maturity", "runtime", "seasonCount", "episodeCount",
            "bookmarkPosition", "creditsOffset", "requestId", "trackIds", "promoVideo",
        ];
        // `current`: the show's current episode (UX-DETAILS). **[不確定]** The web client asks for
        // `["videos",<id>,"current",...]` (docs/qa/R-UXDATA-obs.md line 109); its `summary` is
        // not checked with a real account yet.
        let paths = [
            json!(["videos", [id], fields]),
            json!(["videos", [id], "boxarts", BACKDROP.0, "jpg"]),
            json!(["videos", [id], "current", "summary"]),
        ];
        let g = self.path_request("details", &paths)?;
        let v = g
            .get("videos")
            .and_then(|vs| vs.get(id.to_string()))
            .and_then(|v| resolve(&g, v))
            .ok_or_else(|| CatalogError::Api(format!("no data for video {id}")))?;
        let summary = field(&g, v, "summary");
        let kind = Kind::parse(summary.and_then(|s| s.get("type")).and_then(Value::as_str));
        let tracks = field(&g, v, "trackIds");
        let track_key = if kind == Kind::Episode { "trackId_jawEpisode" } else { "trackId_jaw" };
        let d = Details {
            id: id.to_string(),
            kind,
            title: str_field(&g, v, "title"),
            synopsis: str_field(&g, v, "synopsis"),
            year: num(field(&g, v, "releaseYear")).and_then(|n| u16::try_from(n).ok()),
            maturity: field(&g, v, "maturity")
                .and_then(|m| m.get("rating"))
                .and_then(|r| resolve(&g, r))
                .and_then(|r| r.get("value").and_then(Value::as_str).or(r.as_str()))
                .map(str::to_string),
            runtime_s: secs(field(&g, v, "runtime")),
            season_count: secs(field(&g, v, "seasonCount")),
            episode_count: secs(field(&g, v, "episodeCount")),
            bookmark_s: secs(field(&g, v, "bookmarkPosition")),
            credits_offset_s: secs(field(&g, v, "creditsOffset")),
            // UX-SKIP: the intro source is not observed yet (lead decision, issue #325).
            intro_s: None,
            request_id: field(&g, v, "requestId").and_then(|r| r.as_str().map(str::to_string).or_else(|| r.as_u64().map(|n| n.to_string()))),
            track_id: num(tracks.and_then(|t| t.get(track_key))),
            backdrop: image(&g, v, "boxarts", BACKDROP),
            current_episode: (kind == Kind::Show).then(|| current_episode(&g, v)).flatten(),
            trailer_id: promo_video_id(field(&g, v, "promoVideo")),
        };
        self.store(epoch, |st, at| {
            st.details.insert(id, Cached { at, value: d.clone() });
        });
        Ok(d)
    }

    pub fn seasons(&self, show_id: u64) -> Res<Vec<Season>> {
        let epoch = {
            let st = self.lock();
            if let Some(c) = st.seasons.get(&show_id).filter(|c| self.fresh(c.at, TTL_DETAILS)) {
                return Ok(c.value.clone());
            }
            st.profile_epoch
        };
        let paths = [json!(["videos", show_id, "seasonList", {"from": 0, "to": PAGE - 1}, "summary"])];
        let g = self.path_request("seasons", &paths)?;
        let list = get_path(&g, &["videos", &show_id.to_string(), "seasonList"]);
        let mut out = Vec::new();
        for (i, node) in list.map(|l| list_refs(&g, l)).unwrap_or_default().into_iter().enumerate() {
            let Some(sum) = field(&g, node, "summary") else { continue };
            let Some(id) = num(sum.get("id")) else { continue };
            let short_name = sum.get("shortName").and_then(Value::as_str).unwrap_or_default().to_string();
            let digits: String = short_name.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
            out.push(Season {
                id: id.to_string(),
                number: digits.parse().unwrap_or(i as u32 + 1),
                short_name,
                episode_count: secs(sum.get("length")).unwrap_or(0),
            });
        }
        self.store(epoch, |st, at| {
            st.seasons.insert(show_id, Cached { at, value: out.clone() });
        });
        Ok(out)
    }

    pub fn episodes(&self, season_id: u64, from: u32) -> Res<Page<Episode>> {
        let epoch = {
            let st = self.lock();
            if let Some(c) = st.episodes.get(&(season_id, from)).filter(|c| self.fresh(c.at, TTL_DETAILS)) {
                return Ok(c.value.clone());
            }
            st.profile_epoch
        };
        let Some(to) = from.checked_add(PAGE - 1) else { return Ok(Page { items: Vec::new(), next: None }) };
        let range = json!({"from": from, "to": to});
        let paths = [
            json!(["seasons", season_id, "episodes", range, EPISODE_FIELDS]),
            json!(["seasons", season_id, "episodes", range, "interestingMoment", POSTER.0, "jpg"]),
        ];
        let g = self.path_request("episodes", &paths)?;
        let list = get_path(&g, &["seasons", &season_id.to_string(), "episodes"]);
        let entries = list.map(|l| list_entries(&g, l)).unwrap_or_default();
        let count = entries.len();
        let mut items = Vec::new();
        for (_, entry) in entries {
            let Some(v) = resolve(&g, entry) else { continue };
            let sum = field(&g, v, "summary");
            let Some(id) = num(sum.and_then(|s| s.get("id"))).or_else(|| ref_id(entry)) else { continue };
            items.push(Episode {
                id: id.to_string(),
                season: secs(sum.and_then(|s| s.get("season"))).unwrap_or(0),
                number: secs(sum.and_then(|s| s.get("episode"))).unwrap_or(0),
                title: str_field(&g, v, "title"),
                runtime_s: secs(field(&g, v, "runtime")),
                bookmark_s: secs(field(&g, v, "bookmarkPosition")),
                credits_offset_s: secs(field(&g, v, "creditsOffset")),
                intro_s: None,
                still: image(&g, v, "interestingMoment", POSTER),
                synopsis: Some(str_field(&g, v, "synopsis")).filter(|s| !s.is_empty()),
            });
        }
        let page = Page { items, next: if count >= PAGE as usize { from.checked_add(PAGE) } else { None } };
        self.store(epoch, |st, at| {
            st.episodes.insert((season_id, from), Cached { at, value: page.clone() });
        });
        Ok(page)
    }

    /// The current episode of each show of `ids` (UX-CARD, lead decision 112): one request,
    /// `["videos",[<ids>],"current",ITEM_FIELDS]`. The `current` node is read as
    /// `details` reads it (`current_episode`). A show without one is not in the result. Not
    /// cached here: the browse model keeps the result until the home loads again.
    pub fn current(&self, ids: &[u64]) -> Res<Vec<(u64, CurrentEp)>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let g = self.path_request("current", &[json!(["videos", ids, "current", ITEM_FIELDS])])?;
        Ok(ids.iter().filter_map(|&id| Some((id, parse_current(&g, id)?))).collect())
    }

    /// The postplay data of `id` (the episode that plays): Falcor call `["videos",<id>,"postplay"]`
    /// (the service does not answer a get of this path, docs/triage/DEF-NEXT-START-POS.md 8.1).
    /// None when there is none, its format is not known, or the request fails; one log line
    /// `postplay: none (<reason>)` then. The reason has no response body.
    pub fn postplay(&self, id: u64) -> Option<PostPlay> {
        let r = self
            .call_request("postplay", &json!(["videos", id, "postplay"]), &POSTPLAY_PARAMS)
            .map_err(|e| format!("request failed: {e}"))
            .and_then(|g| parse_postplay(&g, id).map_err(str::to_string));
        match r {
            Ok(p) => {
                (self.log)(&format!("[catalog] postplay id={id}: next={} seamless_ms={}", p.next_id, p.next_start_ms));
                Some(p)
            }
            Err(why) => {
                (self.log)(&format!("[catalog] postplay: none ({why})"));
                None
            }
        }
    }

    /// Up to 47 results in one page (`next` is None); an empty page means no result.
    /// Ids come from the GraphQL search (docs/catalog/api.md 2.5), titles and posters from the
    /// Falcor `videos` paths, in GraphQL order. A GraphQL failure is an error, never an empty page.
    pub fn search(&self, term: &str, from: u32) -> Res<Page<TitleRef>> {
        let term = term.trim();
        if term.is_empty() || from != 0 {
            return Ok(Page { items: Vec::new(), next: None });
        }
        let key = (term.to_string(), from);
        let epoch = {
            let st = self.lock();
            if let Some(c) = st.search.get(&key).filter(|c| self.fresh(c.at, TTL_SEARCH)) {
                return Ok(c.value.clone());
            }
            st.profile_epoch
        };
        let found = self.search_ids(term)?;
        if let Some(line) = found.skipped_log() {
            (self.log)(&line);
        }
        let mut ids = found.ids;
        ids.truncate(SEARCH_MAX as usize);
        let mut items = if ids.is_empty() { Vec::new() } else { self.search_titles(&ids)? };
        if let Some(line) = catalog_gql::keep_titles(&mut items, &found.check) {
            (self.log)(&line);
        }
        let page = Page { items, next: None };
        self.store(epoch, |st, at| {
            st.search.insert(key, Cached { at, value: page.clone() });
        });
        Ok(page)
    }

    /// GraphQL `SearchPageQueryResults`: video ids in answer order. HTTP 404 or 401 re-reads
    /// `/browse` and tries once more, as `path_request`.
    fn search_ids(&self, term: &str) -> Res<catalog_gql::SearchIds> {
        let body = catalog_gql::search_body(term);
        let mut refreshed = false;
        loop {
            let headers = catalog_gql::headers(&msl::read_site(&self.site), &self.cookies, term);
            let (code, text) = self.post_retry("search", catalog_gql::URL, &headers, &body)?;
            match code {
                200 => {
                    return catalog_gql::parse_search(&text).map_err(|e| match e {
                        GqlError::Parse(m) => CatalogError::Parse(format!("search: GraphQL {m}")),
                        GqlError::Errors(m) => CatalogError::Api(format!("search: GraphQL error: {m}")),
                    })
                }
                401 | 404 if !refreshed => {
                    (self.log)(&format!("[catalog] search: GraphQL HTTP {code}, reading /browse again"));
                    self.refresh_site()?;
                    refreshed = true;
                }
                c => return Err(CatalogError::Api(format!("search: GraphQL HTTP {c}"))),
            }
        }
    }

    /// Titles and posters of `ids` (Falcor `videos`), in the order of `ids`. Ids without a
    /// `videos` entry are dropped and logged with the graph key names only.
    fn search_titles(&self, ids: &[u64]) -> Res<Vec<TitleRef>> {
        let g = self.videos_graph("search", ids, None)?;
        Ok(self.titles_in("search", &g, ids))
    }

    /// The `continueWatching` row of the current home (fetched if needed), with its first page.
    /// None: this profile has no such row.
    pub fn continue_watching(&self) -> Res<Option<Row>> {
        let (row, fetched) = {
            let st = self.lock();
            let cached = st.home.as_ref().filter(|h| self.fresh(h.at, TTL_HOME));
            match cached {
                Some(h) => (h.rows.iter().find(|r| r.row.context == "continueWatching").map(|r| r.row.clone()), true),
                None => (None, false),
            }
        };
        let row = match (row, fetched) {
            (Some(r), _) => Some(r),
            (None, true) => None,
            (None, false) => {
                self.home(1, 1)?;
                let st = self.lock();
                st.home.as_ref().and_then(|h| h.rows.iter().find(|r| r.row.context == "continueWatching")).map(|r| r.row.clone())
            }
        };
        let Some(mut row) = row else { return Ok(None) };
        row.items = self.row(&row.id, 0)?.items;
        Ok(Some(row))
    }

    /// The 我的清單 page (UX-NAV-MY, REQ-UX-060): one row, the `queue` row of the home, with its
    /// items in the order of the home. It is the same data as the home: with a fresh home in the
    /// cache no request is sent; without one the home is fetched (`home(rows, per_row)`). A queue
    /// row past the rows with items gets its items as `home` fills rows (one "home rows" request).
    /// No `queue` row (an empty list is not in the home): a page without rows.
    pub fn my_list(&self, rows: usize, per_row: usize) -> Res<Home> {
        let index = match self.queue_index() {
            Some(i) => i,
            None => {
                self.home(rows, per_row)?;
                self.queue_index().flatten()
            }
        };
        let Some(index) = index else { return Ok(Home { generation: self.lock().generation, rows: Vec::new(), billboard: None }) };
        let home = self.home(index + 1, per_row)?;
        Ok(Home { generation: home.generation, rows: home.rows.into_iter().filter(|r| r.context == QUEUE).take(1).collect(), billboard: None })
    }

    /// The index of the `queue` row in the cached home. None: no fresh home in the cache.
    fn queue_index(&self) -> Option<Option<usize>> {
        let st = self.lock();
        let h = st.home.as_ref().filter(|h| self.fresh(h.at, TTL_HOME))?;
        Some(h.rows.iter().position(|r| r.row.context == QUEUE))
    }

    /// After playback: drop the cached details and episode pages of `id`, and the continueWatching
    /// items (the next `home` or `continue_watching` reads them again, without a new generation).
    pub fn invalidate_after_play(&self, id: u64) {
        let mut st = self.lock();
        st.details.remove(&id);
        let key = id.to_string();
        st.episodes.retain(|_, c| !c.value.items.iter().any(|e| e.id == key));
        let mut cw = Vec::new();
        if let Some(h) = st.home.as_mut() {
            for hr in h.rows.iter_mut().filter(|r| r.row.context == "continueWatching") {
                hr.row.items.clear();
                hr.fetched = 0;
                cw.push(hr.row.id.list_id.clone());
            }
        }
        if let Some(p) = st.pinot.as_mut() {
            for r in p.rows.iter_mut().filter(|(l, _)| cw.contains(l)).map(|(_, r)| r) {
                r.stale = true;
            }
        }
        st.rows.retain(|(l, _), _| !cw.contains(l));
    }

    /// POST the paths to shakti (Falcor get); returns the `jsonGraph`.
    fn path_request(&self, what: &str, paths: &[Value]) -> Res<Value> {
        let body: Vec<String> = paths.iter().map(|p| format!("path={}", form_encode(&p.to_string()))).collect();
        self.falcor_request(what, QUERY, &body)
    }

    /// POST a Falcor call to shakti: `callPath=<path>`, one `param=` per value of `params` (JSON
    /// text, sent in order). Returns the `jsonGraph`.
    fn call_request(&self, what: &str, call_path: &Value, params: &[&str]) -> Res<Value> {
        let mut body = vec![format!("callPath={}", form_encode(&call_path.to_string()))];
        body.extend(params.iter().map(|p| format!("param={}", form_encode(p))));
        self.falcor_request(what, CALL_QUERY, &body)
    }

    /// POST `body` (form fields, `authURL` is added last) to `pathEvaluator?<query>`; returns the
    /// `jsonGraph`. Connection errors are retried 3 times; HTTP 404 or 401 re-reads `/browse` and
    /// tries once more.
    fn falcor_request(&self, what: &str, query: &str, fields: &[String]) -> Res<Value> {
        let mut refreshed = false;
        loop {
            let (url, headers, body) = {
                let s = msl::read_site(&self.site);
                if s.auth_url.is_empty() || s.api_url.is_empty() {
                    return Err(CatalogError::Parse(format!(
                        "reactContext without authURL or memberapi ({})",
                        s.catalog_diag
                    )));
                }
                let mut body = fields.to_vec();
                body.push(format!("authURL={}", form_encode(&s.auth_url)));
                let headers = vec![
                    ("User-Agent", msl::UA.to_string()),
                    ("Cookie", self.cookies.header()),
                    ("Accept", "*/*".to_string()),
                    ("Content-Type", "application/x-www-form-urlencoded".to_string()),
                    ("x-netflix.nq.stack", "prod".to_string()),
                    ("x-netflix.request.client.user.guid", s.profile_guid.clone()),
                ];
                (format!("{}/pathEvaluator?{query}", s.api_url), headers, body.join("&"))
            };
            let (code, text) = self.post_retry(what, &url, &headers, &body)?;
            match code {
                200 => return parse_graph(what, &text),
                401 | 404 if !refreshed => {
                    (self.log)(&format!("[catalog] {what}: HTTP {code}, reading /browse again"));
                    self.refresh_site()?;
                    refreshed = true;
                }
                c => return Err(CatalogError::Api(format!("{what}: HTTP {c}"))),
            }
        }
    }

    fn post_retry(&self, what: &str, url: &str, headers: &[(&str, String)], body: &str) -> Res<(u16, String)> {
        self.with_retry(what, || self.http.post(url, headers, body))
    }

    /// Run `send` with the fault injection check; connection errors are retried 3 times.
    fn with_retry(&self, what: &str, send: impl Fn() -> Result<(u16, String), String>) -> Res<(u16, String)> {
        let attempts = self.retry.len() + 1;
        for i in 0..attempts {
            let r = inject_check().and_then(|()| send());
            match r {
                Ok(r) => return Ok(r),
                Err(e) if i + 1 < attempts => {
                    let d = self.retry[i];
                    (self.log)(&format!("[catalog] {what}: {e}, retry {}/{} in {} ms", i + 1, self.retry.len(), d.as_millis()));
                    std::thread::sleep(d);
                }
                Err(e) => (self.log)(&format!("[catalog] {what}: {e}, giving up after {} retries", self.retry.len())),
            }
        }
        Err(CatalogError::Network)
    }

    /// Read `/browse` again (HTTP 401/404 of a catalog request), outside the lock. The new
    /// `Site` replaces the shared one only when no switch came since the request was sent
    /// (`profile_epoch`, #205 review 3): an older answer must not overwrite the `Site` of a
    /// switch. Then the `Site` follows the session's profile, so `site_stale` is cleared, in the
    /// same state lock (lock order state, then site, as `Source::home`). A dropped answer
    /// changes nothing and gives `Ok`: the caller sends its request again once, with the `Site`
    /// of the switch.
    fn refresh_site(&self) -> Res<()> {
        let epoch = self.lock().profile_epoch;
        let site = self.read_site_page()?;
        let mut st = self.lock();
        if st.profile_epoch != epoch {
            drop(st);
            (self.log)("[catalog] service=netflix site dropped: profile changed");
            return Ok(());
        }
        *self.site.write().unwrap_or_else(|e| e.into_inner()) = site;
        st.site_stale = false;
        Ok(())
    }

    /// `/browse` of the session as a `Site` (outside the locks; nothing is replaced).
    fn read_site_page(&self) -> Res<Site> {
        self.http.fetch_site(&self.cookies).map_err(|e| match e {
            SiteError::Network(_) => CatalogError::Network,
            SiteError::NotLoggedIn(_) => CatalogError::NotLoggedIn(service::ServiceId::Netflix.name()),
            SiteError::Other(_) => CatalogError::Api("site refresh failed".into()),
        })
    }
}

/// `videos.<id>.postplay` of a `jsonGraph` (see `PostPlay`). The atom value is a list whose
/// first entry is the data (docs/qa/DEF-NEXT-START-POS.md: `postplay.value[0]`); a bare object
/// is read the same way. Err: the reason, for the log.
fn parse_postplay(g: &Value, id: u64) -> Result<PostPlay, &'static str> {
    let node = get_path(g, &["videos", &id.to_string(), "postplay"]).ok_or("no postplay")?;
    let pp = match node {
        Value::Array(a) => a.first().ok_or("empty postplay")?,
        v => v,
    };
    let item = pp.get("items").and_then(|i| i.get(0)).ok_or("no items[0]")?;
    let action = item.get("actions").and_then(|a| a.get(0)).ok_or("no items[0].actions[0]")?;
    let next_id = num(action.get("videoId")).or_else(|| num(item.get("videoId"))).ok_or("no next videoId")?;
    let ms = |v: Option<&Value>| v.and_then(|v| v.as_u64().or_else(|| v.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)));
    let next_start_ms = ms(action.get("seamlessStartMillis")).ok_or("no seamlessStartMillis")?;
    let end_ms = ms(pp.get("currentEpisodeSeamlessData").and_then(|c| c.get("seamlessEndMillis")));
    Ok(PostPlay { next_id: next_id.to_string(), next_start_ms, end_ms })
}

/// Rule 4 of docs/catalog/api.md 6.2: the row of `home` with the same context and name as `old`,
/// the one with the closest rank when there are several.
pub fn match_row(home: &Home, old: &Row) -> Option<usize> {
    home.rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.context == old.context && r.name == old.name)
        .min_by_key(|(_, r)| r.rank.abs_diff(old.rank))
        .map(|(i, _)| i)
}

fn parse_graph(what: &str, text: &str) -> Res<Value> {
    let mut v: Value = serde_json::from_str(text).map_err(|_| CatalogError::Parse(format!("{what}: response is not JSON")))?;
    if v.get("status").and_then(Value::as_str) == Some("error") {
        return Err(CatalogError::Api(format!("{what}: shakti returned an error")));
    }
    match v.get_mut("jsonGraph") {
        Some(g) => Ok(g.take()),
        None => Err(CatalogError::Parse(format!("{what}: no jsonGraph"))),
    }
}

/// The title fields path and the image path for the items under `prefix` (which ends with the item range).
fn item_paths(prefix: Value, size: &str) -> Vec<Value> {
    let with = |tail: Value| {
        let mut p = prefix.as_array().cloned().unwrap_or_default();
        p.push(json!("reference"));
        p.extend(tail.as_array().cloned().unwrap_or_default());
        Value::Array(p)
    };
    vec![with(json!([ITEM_FIELDS])), with(json!(["boxarts", size, "jpg"]))]
}

/// Form-encode one value (RFC 3986 unreserved characters stay as is). Handles `&`, `+`, `%`
/// and non-ASCII search terms (docs/catalog/api.md 1.4, Q7).
fn form_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Strip a `{"reference": ...}` wrapper.
fn unwrap_ref(v: &Value) -> &Value {
    match v.get("reference") {
        Some(r) if v.get("$type").is_none() => r,
        _ => v,
    }
}

/// The path of a ref (after `unwrap_ref`), as strings.
fn ref_path(v: &Value) -> Option<Vec<String>> {
    let v = unwrap_ref(v);
    if v.get("$type").and_then(Value::as_str) != Some("ref") {
        return None;
    }
    let p = v.get("value")?.as_array()?;
    p.iter().map(key_str).collect()
}

fn ref_id(v: &Value) -> Option<u64> {
    ref_path(v)?.last()?.parse().ok()
}

fn key_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Follow `path` from the graph root, resolving refs on the way.
fn get_path<'a, S: AsRef<str>>(graph: &'a Value, path: &[S]) -> Option<&'a Value> {
    let mut cur = graph;
    for k in path {
        cur = resolve(graph, cur)?.get(k.as_ref())?;
    }
    resolve(graph, cur)
}

/// Ref hops allowed for one `resolve` call, nested hops included (ends ref loops).
const REF_BUDGET: u32 = 16;

/// Unwrap ref (followed from the root, also chained), atom (its value) and sentinel (None).
fn resolve<'a>(graph: &'a Value, v: &'a Value) -> Option<&'a Value> {
    let mut budget = REF_BUDGET;
    resolve_in(graph, v, &mut budget)
}

/// `resolve` with a shared hop budget: refs met inside a ref path spend the same budget.
fn resolve_in<'a>(graph: &'a Value, v: &'a Value, budget: &mut u32) -> Option<&'a Value> {
    let mut cur = unwrap_ref(v);
    loop {
        match cur.get("$type").and_then(Value::as_str) {
            Some("ref") => {
                *budget = budget.checked_sub(1)?;
                let p = ref_path(cur)?;
                let mut node = graph;
                for k in &p {
                    node = unwrap_ref(node);
                    if node.get("$type").and_then(Value::as_str) == Some("ref") {
                        node = resolve_in(graph, node, budget)?;
                    }
                    node = node.get(k)?;
                }
                cur = unwrap_ref(node);
            }
            Some("atom") => return cur.get("value").filter(|v| !v.is_null()),
            Some(_) => return None,
            None => return (!cur.is_null()).then_some(cur),
        }
    }
}

/// Numeric keys of a list node in order, with their raw values, up to the first empty one.
/// Entries that point to `characters` (kids profiles) are skipped.
fn list_entries<'a>(graph: &'a Value, list: &'a Value) -> Vec<(usize, &'a Value)> {
    let Some(obj) = list.as_object() else { return Vec::new() };
    let mut keys: Vec<(usize, &Value)> = obj.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v))).collect();
    keys.sort_by_key(|(k, _)| *k);
    let mut out = Vec::new();
    for (k, v) in keys {
        if resolve(graph, v).is_none() {
            break;
        }
        if ref_path(v).is_some_and(|p| p.first().map(String::as_str) == Some("characters")) {
            continue;
        }
        out.push((k, v));
    }
    out
}

/// The resolved values of a list (see `list_entries`).
fn list_refs<'a>(graph: &'a Value, list: &'a Value) -> Vec<&'a Value> {
    list_entries(graph, list).into_iter().filter_map(|(_, v)| resolve(graph, v)).collect()
}

fn field<'a>(g: &'a Value, v: &'a Value, k: &str) -> Option<&'a Value> {
    v.get(k).and_then(|x| resolve(g, x))
}

fn str_field(g: &Value, v: &Value, k: &str) -> String {
    field(g, v, k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn num(v: Option<&Value>) -> Option<u64> {
    let v = v?;
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

/// The trailer id of a Falcor `promoVideo` value (UX-TRAILER-BTN, lead decision 119): its `id`,
/// a positive whole number. **[不確定]** The value's shape in the Falcor reply is not observed
/// yet (the field name comes from the reference add-on, `docs/catalog/api.md` 2.5); anything
/// else is no trailer.
fn promo_video_id(v: Option<&Value>) -> Option<String> {
    num(v?.get("id")).filter(|&n| n > 0).map(|n| n.to_string())
}

/// A non-negative count or time in seconds (-1 and missing: None).
fn secs(v: Option<&Value>) -> Option<u32> {
    let v = v?;
    let n = v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).or_else(|| v.as_str().and_then(|s| s.parse().ok()))?;
    u32::try_from(n).ok()
}

fn image(g: &Value, v: &Value, kind: &str, (size, width, height): (&str, u32, u32)) -> Option<Image> {
    let node = field(g, v, kind)?;
    let img = node.get(size).and_then(|s| resolve(g, s))?.get("jpg").and_then(|j| resolve(g, j))?;
    let url = img.get("url").and_then(Value::as_str)?;
    Some(Image { url: url.to_string(), width, height })
}

fn parse_title(g: &Value, entry: &Value) -> Option<TitleRef> {
    let v = resolve(g, entry)?;
    let sum = field(g, v, "summary");
    let id = num(sum.and_then(|s| s.get("id"))).or_else(|| ref_id(entry))?;
    Some(TitleRef {
        id: id.to_string(),
        kind: Kind::parse(sum.and_then(|s| s.get("type")).and_then(Value::as_str)),
        title: str_field(g, v, "title"),
        poster: image(g, v, "boxarts", POSTER),
        runtime_s: secs(field(g, v, "runtime")),
        bookmark_s: secs(field(g, v, "bookmarkPosition")),
    })
}

/// The `current` episode of show node `v`: the id of its summary (else of the ref), and the
/// summary's season number.
fn current_episode(g: &Value, v: &Value) -> Option<EpisodeRef> {
    let raw = v.get("current")?;
    let node = resolve(g, raw)?;
    let sum = field(g, node, "summary");
    let id = num(sum.and_then(|s| s.get("id"))).or_else(|| ref_id(raw))?;
    Some(EpisodeRef { id: id.to_string(), season: secs(sum.and_then(|s| s.get("season"))).filter(|&n| n > 0) })
}

/// The current episode of show `id` in graph `g` (`Catalog::current`): the node `current` refers
/// to, as `current_episode` finds it, with its title, runtime and bookmark. Missing fields are
/// None; no node is None.
fn parse_current(g: &Value, id: u64) -> Option<CurrentEp> {
    let v = g.get("videos").and_then(|vs| vs.get(id.to_string())).and_then(|v| resolve(g, v))?;
    let raw = v.get("current")?;
    let node = resolve(g, raw)?;
    let sum = field(g, node, "summary");
    let ep = num(sum.and_then(|s| s.get("id"))).or_else(|| ref_id(raw))?;
    let pos = |k: &str| secs(sum.and_then(|s| s.get(k))).filter(|&n| n > 0);
    Some(CurrentEp {
        id: ep.to_string(),
        season: pos("season"),
        number: pos("episode"),
        title: str_field(g, node, "title"),
        runtime_s: secs(field(g, node, "runtime")),
        bookmark_s: secs(field(g, node, "bookmarkPosition")),
    })
}

/// The billboard of a `billboard` list node: its first item, with synopsis and backdrop.
fn parse_billboard(g: &Value, list: &Value) -> Option<Box<Billboard>> {
    let (_, entry) = list_entries(g, list).into_iter().next()?;
    let item = parse_title(g, entry)?;
    let v = resolve(g, entry)?;
    Some(Box::new(Billboard { item, synopsis: str_field(g, v, "synopsis"), backdrop: image(g, v, "boxarts", BACKDROP) }))
}

/// Titles of a list node, and the number of list entries (for paging).
fn parse_titles(g: &Value, list: &Value) -> (Vec<TitleRef>, usize) {
    let entries = list_entries(g, list);
    let n = entries.len();
    (entries.into_iter().filter_map(|(_, e)| parse_title(g, e)).collect(), n)
}

// ---------------------------------------------------------------------------------------------
// Profiles (P1): list, PIN check, switch (docs/catalog/api.md 2.8). Profile ids and the PIN
// never go into log lines or error messages; logs say "profile #n" (REQ-PRF-017).

impl Catalog {
    /// The account's profiles in display order (api.md 2.8.1). Two pathEvaluator requests: the
    /// list length, then the summaries and avatars of profiles 0 to length - 1.
    pub fn profiles(&self) -> Res<Vec<Profile>> {
        let g = self.path_request("profiles", &[json!(["profilesList", "summary"]), json!(["profilesList", "current", "summary"])])?;
        let n = get_path(&g, &["profilesList", "summary"])
            .and_then(|s| num(s.get("length")))
            .ok_or_else(|| CatalogError::Parse("profiles: no list length".into()))? as usize;
        if n == 0 {
            return Err(CatalogError::Parse("profiles: empty list".into()));
        }
        let range = json!({"from": 0, "to": n - 1});
        let paths = [
            json!(["profilesList", range, "summary"]),
            json!(["profilesList", range, "avatar", "images", "byWidth", 320]),
        ];
        let g = self.path_request("profiles", &paths)?;
        let list = g.get("profilesList").and_then(|l| resolve(&g, l)).ok_or_else(|| CatalogError::Parse("profiles: no list".into()))?;
        let mut out = Vec::new();
        for i in 0..n {
            let Some(p) = list.get(i.to_string()).and_then(|e| resolve(&g, e)) else { continue };
            let Some(sum) = field(&g, p, "summary") else { continue };
            let Some(id) = sum.get("guid").and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue };
            let flag = |k: &str| sum.get(k).and_then(Value::as_bool).unwrap_or(false);
            out.push(Profile {
                id: id.to_string(),
                name: decode_html(sum.get("profileName").and_then(Value::as_str).unwrap_or_default()),
                kids: flag("isKids"),
                pin: flag("isPinLocked"),
                avatar: walk(&g, p, &["avatar", "images", "byWidth", "320"]).and_then(Value::as_str).map(str::to_string),
            });
        }
        if out.is_empty() {
            return Err(CatalogError::Parse("profiles: no profile in the list".into()));
        }
        self.lock().profile_ids = out.iter().map(|p| p.id.clone()).collect();
        Ok(out)
    }

    /// Make `id` the profile of the web session (api.md 2.8.2, 2.8.4). With `pin`, the PIN check
    /// comes first; the PIN goes only into that request and is zeroed after it. Then the switch
    /// request, then `/browse` again (new `authURL` and `userGuid`, shared with `Msl`), then all
    /// cached catalog data of the old profile is dropped. Manifest, license and playback events
    /// use the `NETFLIXID` cookies, so they follow the session's profile (api.md 2.8.3).
    /// The caller must not switch during a playback (api.md 2.8.2).
    pub fn switch_profile(&self, id: &str, pin: Option<Secret>) -> Result<(), ProfileError> {
        if id.is_empty() {
            return Err(CatalogError::Api("profile switch: empty profile id".into()).into());
        }
        let n = self.profile_no(id);
        if msl::read_site(&self.site).profile_guid == id {
            // No request. The cache is still dropped: the `Site` can show this profile after an
            // earlier switch that failed after its request (a later /browse re-read on HTTP
            // 401/404), and cached data may then be from the profile before it.
            self.clear_profile_data(None);
            (self.log)(&format!("[catalog] profile {n}: already current, no request"));
            return Ok(());
        }
        if let Some(pin) = pin {
            self.verify_pin(id, pin)?;
        }
        self.switch_request(id)?;
        // The session is on the new profile from here on, whatever the next steps give. Until
        // the new `Site` is read, it is of the old profile: no disk cache (`site_stale`). A
        // failed read keeps it set until a later read works.
        let epoch = self.clear_profile_data(Some(true));
        let site = self.read_site_page()?;
        {
            let mut st = self.lock();
            // Another switch since the clear above: its `Site` stays (never seen in one UI).
            if st.profile_epoch != epoch {
                drop(st);
                (self.log)("[catalog] service=netflix site dropped: profile changed");
                return Err(CatalogError::Api("profile switch: another switch came first".into()).into());
            }
            // The new `Site` and the second clear in one state lock: a fetch started between
            // the first clear and here has the new epoch but sent the old `authURL` and guid;
            // what it stored is dropped, and `site_stale` ends with the new `Site`.
            *self.site.write().unwrap_or_else(|e| e.into_inner()) = site;
            Self::clear_state(&mut st, Some(false));
        }
        if msl::read_site(&self.site).profile_guid != id {
            return Err(CatalogError::Api("profile switch: the session kept another profile".into()).into());
        }
        (self.log)(&format!("[catalog] profile {n}: switched"));
        Ok(())
    }

    /// Drop all cached catalog data. Fetches started before this store nothing (`profile_epoch`);
    /// rows of the old home answer StaleRow (`generation`, rule 1). `stale`: the new
    /// `site_stale`, in the same lock (None: unchanged).
    /// Returns the new `profile_epoch`.
    fn clear_profile_data(&self, stale: Option<bool>) -> u64 {
        let mut st = self.lock();
        Self::clear_state(&mut st, stale);
        st.profile_epoch
    }

    fn clear_state(st: &mut State, stale: Option<bool>) {
        if let Some(v) = stale {
            st.site_stale = v;
        }
        st.profile_epoch += 1;
        st.generation += 1;
        st.home = None;
        st.pinot = None;
        st.rows.clear();
        st.details.clear();
        st.seasons.clear();
        st.episodes.clear();
        st.search.clear();
    }

    /// The directory of this service's catalog cache for the current profile (see `cache_dir`).
    pub fn cache_dir(&self) -> PathBuf {
        cache_dir(&cache_base(), ServiceId::Netflix, &msl::read_site(&self.site).profile_guid)
    }

    /// "#n" (1-based place in the last profile list), or "#?" when not in it.
    fn profile_no(&self, id: &str) -> String {
        match self.lock().profile_ids.iter().position(|p| p == id) {
            Some(i) => format!("#{}", i + 1),
            None => "#?".into(),
        }
    }

    fn profile_headers(&self, s: &Site, accept: &str) -> Vec<(&'static str, String)> {
        vec![
            ("User-Agent", msl::UA.to_string()),
            ("Cookie", self.cookies.header()),
            ("Accept", accept.to_string()),
            ("x-netflix.nq.stack", "prod".to_string()),
            ("x-netflix.request.client.user.guid", s.profile_guid.clone()),
        ]
    }

    /// POST the PIN check (api.md 2.8.4). The body is built in a `Secret` with enough capacity,
    /// so no copy of the PIN is left in freed memory by a reallocation.
    fn verify_pin(&self, id: &str, pin: Secret) -> Result<(), ProfileError> {
        let (headers, body) = {
            let s = msl::read_site(&self.site);
            if s.auth_url.is_empty() {
                return Err(CatalogError::Parse(format!("reactContext without authURL ({})", s.catalog_diag)).into());
            }
            let mut body = Secret::with_capacity(6 * (pin.len() + id.len() + s.auth_url.len()) + 64);
            body.push_str("{\"pin\":");
            push_json_str(&mut body, pin.expose());
            body.push_str(",\"action\":\"verify\",\"guid\":");
            push_json_str(&mut body, id);
            body.push_str(",\"authURL\":");
            push_json_str(&mut body, &s.auth_url);
            body.push('}');
            let mut headers = self.profile_headers(&s, "application/json, text/javascript, */*");
            headers.push(("Content-Type", "application/json".to_string()));
            (headers, body)
        };
        drop(pin);
        let r = self.post_retry("profile PIN", PROFILE_LOCK_URL, &headers, body.expose());
        drop(body);
        let (code, text) = r?;
        match code {
            200 => {}
            401 => return Err(ProfileError::WrongPin),
            c => return Err(CatalogError::Api(format!("profile PIN: HTTP {c}")).into()),
        }
        let v: Value = serde_json::from_str(&text).map_err(|_| CatalogError::Parse("profile PIN: response is not JSON".into()))?;
        if v.get("status").and_then(Value::as_str) == Some("error") {
            return Err(CatalogError::Api("profile PIN: the service returned an error".into()).into());
        }
        if v.get("success") == Some(&Value::Bool(true)) { Ok(()) } else { Err(ProfileError::WrongPin) }
    }

    /// GET the switch (api.md 2.8.2). The guid header is the profile before the switch.
    fn switch_request(&self, id: &str) -> Result<(), ProfileError> {
        let (url, headers) = {
            let s = msl::read_site(&self.site);
            if s.auth_url.is_empty() {
                return Err(CatalogError::Parse(format!("reactContext without authURL ({})", s.catalog_diag)).into());
            }
            let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
            let url = format!(
                "{PROFILE_SWITCH_URL}?switchProfileGuid={}&_={ms}&authURL={}",
                form_encode(id),
                form_encode(&s.auth_url)
            );
            (url, self.profile_headers(&s, "*/*"))
        };
        let (code, text) = self.with_retry("profile switch", || self.http.get(&url, &headers))?;
        match code {
            200 => {}
            c => return Err(CatalogError::Api(format!("profile switch: HTTP {c}")).into()),
        }
        let v: Value = serde_json::from_str(&text).map_err(|_| CatalogError::Parse("profile switch: response is not JSON".into()))?;
        match v.get("status").and_then(Value::as_str) {
            Some("success") => Ok(()),
            _ => Err(CatalogError::Api("profile switch: the service refused the profile".into()).into()),
        }
    }
}

/// Base directory of the catalog cache: `$XDG_CACHE_HOME/omniplay/catalog`, else
/// `~/.cache/omniplay/catalog`.
pub fn cache_base() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"));
    base.join("omniplay").join("catalog")
}

/// Catalog cache directory of one profile (REQ-PRF-032): `<base>/<service>/<hash>`. The hash is
/// the first 16 hex characters of SHA-256 of the profile id, so the path has no plain id.
pub fn cache_dir(base: &Path, svc: ServiceId, profile_id: &str) -> PathBuf {
    base.join(svc.name()).join(profile_hash(profile_id))
}

/// First 16 hex characters of SHA-256 of `id`.
pub fn profile_hash(id: &str) -> String {
    Sha256::digest(id.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Append `s` as a JSON string literal (quotes and escapes), without a temporary copy.
fn push_json_str(out: &mut Secret, s: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                out.push_str("\\u00");
                out.push(HEX[(c as usize) >> 4] as char);
                out.push(HEX[(c as usize) & 15] as char);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Follow `keys` from `v`, resolving refs and atoms on the way.
fn walk<'a>(g: &'a Value, v: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    let mut cur = v;
    for k in keys {
        cur = resolve(g, cur)?.get(*k)?;
    }
    resolve(g, cur)
}

/// Decode the HTML entities of a profile name (api.md 2.8.1): the named ones Netflix uses and
/// numeric ones. An unknown entity stays as is.
fn decode_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|&e| e <= 10);
        let decoded = end.and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                _ => {
                    let n = if let Some(h) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                        u32::from_str_radix(h, 16).ok()
                    } else {
                        name.strip_prefix('#').and_then(|d| d.parse().ok())
                    };
                    n.and_then(char::from_u32)
                }
            };
            c.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------------------------
// Source (TD-MULTISRC): the browse pages give ids as strings; the catalog keeps its u64 ids.

fn source_id(id: &str) -> Res<u64> {
    service::netflix_id(id).ok_or_else(|| CatalogError::Api(format!("not a video id: {id}")))
}

impl service::Source for Catalog {
    /// The home, then the catalog cache of the profile is overwritten (M5, REQ-MSV-044). The
    /// profile (`profile_epoch`, `profile_guid`) is taken before the fetch; the cache is written
    /// only when no switch came during the fetch, to the directory of that profile, and only
    /// when `site_stale` is clear at the start and at the write (#205 review).
    /// The state lock is held during the write, so a switch (`clear_profile_data`) waits for it.
    fn home(&self, rows: usize, per_row: usize) -> Res<Home> {
        let (epoch, guid, stale) = {
            let st = self.lock();
            (st.profile_epoch, msl::read_site(&self.site).profile_guid.clone(), st.site_stale)
        };
        let h = Catalog::home(self, rows, per_row)?;
        let st = self.lock();
        // A switch during the fetch, or a `Site` that may be of the profile before a switch
        // (at the start or now): not written.
        if st.profile_epoch != epoch || stale || st.site_stale {
            drop(st);
            crate::catalog_cache::skip_profile_changed(ServiceId::Netflix);
            return Ok(h);
        }
        if let Some(base) = &self.cache_base {
            let dir = (!guid.is_empty()).then(|| cache_dir(base, ServiceId::Netflix, &guid));
            crate::catalog_cache::store(dir, ServiceId::Netflix, &h);
        }
        drop(st);
        Ok(h)
    }
    fn row_op(&self, old: &Row, from: u32, rows: usize, per_row: usize) -> Res<RowOutcome> {
        Catalog::row_op(self, old, from, rows, per_row)
    }
    fn details(&self, id: &str) -> Res<Details> {
        Catalog::details(self, source_id(id)?)
    }
    fn seasons(&self, show_id: &str) -> Res<Vec<Season>> {
        Catalog::seasons(self, source_id(show_id)?)
    }
    fn episodes(&self, season_id: &str, from: u32) -> Res<Page<Episode>> {
        Catalog::episodes(self, source_id(season_id)?, from)
    }
    fn search(&self, term: &str, from: u32) -> Res<Page<TitleRef>> {
        Catalog::search(self, term, from)
    }
    fn continue_watching(&self) -> Res<Option<Row>> {
        Catalog::continue_watching(self)
    }
    fn after_play(&self, id: &str) {
        if let Some(id) = service::netflix_id(id) {
            self.invalidate_after_play(id);
        }
    }
    fn profiles(&self) -> Result<Vec<Profile>, ProfileError> {
        Ok(Catalog::profiles(self)?)
    }
    fn switch_profile(&self, id: &str, pin: Option<Secret>) -> Result<(), ProfileError> {
        Catalog::switch_profile(self, id, pin)
    }
    fn postplay(&self, id: &str) -> Option<PostPlay> {
        Catalog::postplay(self, service::netflix_id(id)?)
    }
    fn current(&self, ids: &[String]) -> Res<Vec<(String, CurrentEp)>> {
        let nums: Vec<u64> = ids.iter().filter_map(|id| service::netflix_id(id)).collect();
        Ok(Catalog::current(self, &nums)?.into_iter().map(|(id, c)| (id.to_string(), c)).collect())
    }
    /// 我的清單 only (UX-NAV-MY). No request.
    fn pages(&self) -> Vec<service::NavPage> {
        PAGES.to_vec()
    }
    fn page(&self, kind: service::NavPage, rows: usize, per_row: usize) -> Result<Home, service::PageError> {
        match kind {
            service::NavPage::My => Ok(Catalog::my_list(self, rows, per_row)?),
            _ => Err(service::PageError::Unsupported),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{channel, Receiver, Sender};

    const AUTH: &str = "AUTHURL-SECRET-0123";
    const COOKIE_VAL: &str = "COOKIE-SECRET-4567";

    fn cookies() -> Cookies {
        Cookies { netflix_id: COOKIE_VAL.into(), secure_netflix_id: COOKIE_VAL.into(), nfvdid: None }
    }

    fn site(api: &str, build: &str) -> Site {
        Site {
            esn: "NFCDCH-02-TESTESN".into(),
            build_identifier: build.into(),
            locale: "zh-TW".into(),
            ui_version: String::new(),
            browser_version: String::new(),
            os_name: String::new(),
            os_version: String::new(),
            client_version: String::new(),
            auth_url: AUTH.into(),
            api_url: api.into(),
            profile_guid: "GUID1".into(),
            ads_plan: false,
            catalog_diag: String::new(),
            pinot: None,
        }
    }

    type Handler = dyn Fn(&[Value]) -> Result<(u16, String), String> + Send + Sync;
    /// GraphQL handler: the parsed JSON body and the headers.
    type GqlHandler = dyn Fn(&Value, &[(&str, String)]) -> Result<(u16, String), String> + Send + Sync;

    /// Fake HTTP layer: decodes the posted paths (or GraphQL body), counts requests and `/browse` reads.
    struct Fake {
        handler: Box<Handler>,
        gql: Box<GqlHandler>,
        posts: Arc<AtomicUsize>,
        sites: Arc<AtomicUsize>,
        bodies: Arc<Mutex<Vec<String>>>,
        /// The `/browse` HTML of `Http::browse` (None: a page without a GraphQL cache), and the reads.
        page: Arc<Mutex<Option<String>>>,
        browses: Arc<AtomicUsize>,
    }

    fn form_decode(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' {
                out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }

    impl Http for Fake {
        fn post(&self, url: &str, headers: &[(&str, String)], body: &str) -> Result<(u16, String), String> {
            self.posts.fetch_add(1, Ordering::SeqCst);
            self.bodies.lock().unwrap().push(body.to_string());
            if url == catalog_gql::URL {
                return (self.gql)(&serde_json::from_str(body).expect("GraphQL body is JSON"), headers);
            }
            assert!(headers.iter().any(|(k, v)| *k == "x-netflix.request.client.user.guid" && v == "GUID1"));
            // A Falcor call (`callPath=`) goes to `CALL_QUERY`, every get to `QUERY`.
            let query = if body.starts_with("callPath=") { CALL_QUERY } else { QUERY };
            assert!(url.ends_with(&format!("/pathEvaluator?{query}")), "{url}");
            let paths: Vec<Value> = body
                .split('&')
                .filter_map(|kv| kv.strip_prefix("path=").or_else(|| kv.strip_prefix("callPath=")))
                .map(|p| serde_json::from_str(&form_decode(p)).unwrap())
                .collect();
            assert!(body.ends_with(&format!("authURL={}", form_encode(AUTH))));
            (self.handler)(&paths)
        }
        fn get(&self, url: &str, _: &[(&str, String)]) -> Result<(u16, String), String> {
            panic!("unexpected GET {url}")
        }
        fn fetch_site(&self, _: &Cookies) -> Result<Site, SiteError> {
            self.sites.fetch_add(1, Ordering::SeqCst);
            Ok(site("https://example.invalid/api2", "v2"))
        }
        fn browse(&self, _: &Cookies) -> Result<(u16, String), String> {
            self.browses.fetch_add(1, Ordering::SeqCst);
            Ok((200, self.page.lock().unwrap().clone().unwrap_or_default()))
        }
    }

    struct T {
        cat: Catalog,
        posts: Arc<AtomicUsize>,
        sites: Arc<AtomicUsize>,
        bodies: Arc<Mutex<Vec<String>>>,
        now: Arc<Mutex<Instant>>,
        logs: Arc<Mutex<Vec<String>>>,
        shared: Arc<RwLock<Site>>,
        page: Arc<Mutex<Option<String>>>,
        browses: Arc<AtomicUsize>,
    }

    impl T {
        fn posts(&self) -> usize {
            self.posts.load(Ordering::SeqCst)
        }
        fn advance(&self, d: Duration) {
            *self.now.lock().unwrap() += d;
        }
    }

    fn fake(h: impl Fn(&[Value]) -> Result<(u16, String), String> + Send + Sync + 'static) -> T {
        fake_gql(|_, _| panic!("unexpected GraphQL request"), h)
    }

    fn fake_gql(
        gql: impl Fn(&Value, &[(&str, String)]) -> Result<(u16, String), String> + Send + Sync + 'static,
        h: impl Fn(&[Value]) -> Result<(u16, String), String> + Send + Sync + 'static,
    ) -> T {
        let posts = Arc::new(AtomicUsize::new(0));
        let sites = Arc::new(AtomicUsize::new(0));
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let now = Arc::new(Mutex::new(Instant::now()));
        let logs = Arc::new(Mutex::new(Vec::new()));
        let shared = msl::shared(site("https://example.invalid/api", "v1"));
        let page = Arc::new(Mutex::new(None));
        let browses = Arc::new(AtomicUsize::new(0));
        let http = Fake {
            handler: Box::new(h),
            gql: Box::new(gql),
            posts: posts.clone(),
            sites: sites.clone(),
            bodies: bodies.clone(),
            page: page.clone(),
            browses: browses.clone(),
        };
        let n = now.clone();
        let l = logs.clone();
        let cat = Catalog::with_parts(
            cookies(),
            shared.clone(),
            Box::new(http),
            Arc::new(move || *n.lock().unwrap()),
            Arc::new(move |m| l.lock().unwrap().push(m.to_string())),
            vec![Duration::from_millis(1); 3],
        );
        T { cat, posts, sites, bodies, now, logs, shared, page, browses }
    }

    fn ok(g: Value) -> Result<(u16, String), String> {
        Ok((200, json!({ "jsonGraph": g }).to_string()))
    }

    fn atom(v: Value) -> Value {
        json!({"$type": "atom", "value": v})
    }

    fn rf(p: Value) -> Value {
        json!({"$type": "ref", "value": p})
    }

    fn video(id: u64, kind: &str) -> Value {
        json!({
            "title": atom(json!(format!("Title {id}"))),
            "summary": atom(json!({"id": id, "type": kind})),
            "runtime": atom(json!(6000)),
            "bookmarkPosition": atom(json!(if id.is_multiple_of(2) { 1200 } else { -1 })),
            "boxarts": {"_665x375": {"jpg": atom(json!({"url": format!("https://example.invalid/b/{id}.jpg?sig=QSECRET")}))}}
        })
    }

    /// One list node with items `from..from+n` (ids base+i) plus their videos in `videos`.
    fn list_node(base: u64, from: usize, n: usize, videos: &mut serde_json::Map<String, Value>) -> serde_json::Map<String, Value> {
        let mut l = serde_json::Map::new();
        for i in from..from + n {
            let id = base + i as u64;
            l.insert(i.to_string(), json!({"reference": rf(json!(["videos", id.to_string()]))}));
            videos.insert(id.to_string(), video(id, "movie"));
        }
        l
    }

    struct L(&'static str, &'static str, &'static str, usize);

    /// A home graph; `lists` in LoCo order. Items: 2 per list, ids 1000*(rank+1)+i.
    fn home_graph(lists: &[L]) -> Value {
        let mut root = serde_json::Map::new();
        root.insert("componentSummary".into(), atom(json!({"length": lists.len()})));
        let mut ls = serde_json::Map::new();
        let mut videos = serde_json::Map::new();
        for (rank, L(id, ctx, name, len)) in lists.iter().enumerate() {
            root.insert(rank.to_string(), rf(json!(["lists", id])));
            let mut node = list_node(1000 * (rank as u64 + 1), 0, (*len).min(2), &mut videos);
            node.insert("componentSummary".into(), atom(json!({"context": ctx, "displayName": name, "length": len})));
            ls.insert(id.to_string(), Value::Object(node));
        }
        root.insert(lists.len().to_string(), json!({"$type": "sentinel"}));
        json!({"loco": rf(json!(["locos", "L-ROOT"])), "locos": {"L-ROOT": root}, "lists": ls, "videos": videos})
    }

    fn is_home(p: &[Value]) -> bool {
        p.first() == Some(&json!(["loco", "componentSummary"]))
    }

    fn first_list(p: &[Value]) -> Option<String> {
        (p.first()?.get(0)? == "lists").then(|| p[0][1].as_str().unwrap().to_string())
    }

    /// A row page answer for `list`: `n` items from `from`.
    fn row_graph(list: &str, from: usize, n: usize) -> Value {
        let mut videos = serde_json::Map::new();
        let node = list_node(5000, from, n, &mut videos);
        json!({"lists": {list: node}, "videos": videos})
    }

    const HOME1: &[L] = &[
        L("L-BB", "billboard", "Billboard", 1),
        L("L-CW", "continueWatching", "Continue", 3),
        L("L-EMPTY", "queue", "My List", 0),
        L("L-POP", "popularTitles", "Popular", 30),
        L("L-NEW", "newRelease", "New", 12),
    ];

    #[test]
    fn resolve_ref_atom_sentinel() {
        let g = json!({
            "a": rf(json!(["b", 1])),
            "b": {"1": rf(json!(["c"]))},
            "c": atom(json!("value")),
            "s": {"$type": "sentinel"},
            "e": {"$type": "atom"},
            "w": {"reference": rf(json!(["c"]))},
            "mid": rf(json!(["b"])),
        });
        assert_eq!(resolve(&g, &g["a"]), Some(&json!("value")), "chained ref");
        assert_eq!(resolve(&g, &g["c"]), Some(&json!("value")), "atom");
        assert_eq!(resolve(&g, &g["s"]), None, "sentinel");
        assert_eq!(resolve(&g, &g["e"]), None, "atom without value");
        assert_eq!(resolve(&g, &g["w"]), Some(&json!("value")), "reference wrapper");
        assert_eq!(resolve(&g, &rf(json!(["nothing", "here"]))), None, "dangling ref");
        assert_eq!(resolve(&g, &rf(json!(["mid", "1"]))), Some(&json!("value")), "ref through a ref");
        assert_eq!(get_path(&g, &["mid", "1"]), Some(&json!("value")));
        let looped = json!({"x": rf(json!(["x"]))});
        assert_eq!(resolve(&looped, &looped["x"]), None, "ref loop ends");
    }

    #[test]
    fn resolve_ref_loops_through_paths_end() {
        let g = json!({"x": rf(json!(["x", "y"]))});
        assert_eq!(resolve(&g, &g["x"]), None, "self loop inside the path");
        let g = json!({"a": rf(json!(["b", "y"])), "b": rf(json!(["a", "y"]))});
        assert_eq!(resolve(&g, &g["a"]), None, "a -> b -> a inside the paths");
        assert_eq!(get_path(&g, &["a", "y"]), None);
        // A deep but finite chain within the budget still resolves.
        let g = json!({"r0": rf(json!(["r1"])), "r1": rf(json!(["r2", "k"])), "r2": {"k": atom(json!(7))}});
        assert_eq!(resolve(&g, &g["r0"]), Some(&json!(7)));
    }

    #[test]
    fn list_refs_numeric_order_until_empty() {
        let g = json!({"v": {"a": atom(json!("A")), "b": atom(json!("B")), "c": atom(json!("C"))}});
        let list = json!({
            "10": rf(json!(["v", "a"])),
            "2": rf(json!(["v", "c"])),
            "0": rf(json!(["v", "a"])),
            "1": {"reference": rf(json!(["v", "b"]))},
            "3": {"$type": "sentinel"},
            "4": rf(json!(["v", "b"])),
            "componentSummary": atom(json!({"length": 5})),
        });
        let got: Vec<&Value> = list_refs(&g, &list);
        assert_eq!(got, vec![&json!("A"), &json!("B"), &json!("C")]);
        // "10" sorts after "2", and the empty atom ends the list.
        let list2 = json!({"10": rf(json!(["v", "a"])), "2": rf(json!(["v", "c"])), "3": {"$type": "atom"}, "11": rf(json!(["v", "b"]))});
        assert_eq!(list_refs(&g, &list2), vec![&json!("C")]);
        // Kids profile character refs are skipped, not an end.
        let g3 = json!({"v": {"a": atom(json!("A"))}, "characters": {"9": atom(json!("K"))}});
        let list3 = json!({"0": rf(json!(["characters", "9"])), "1": rf(json!(["v", "a"]))});
        assert_eq!(list_refs(&g3, &list3), vec![&json!("A")]);
    }

    #[test]
    fn home_rows_ranks_ids_items() {
        let t = fake(|p| {
            assert!(is_home(p));
            assert_eq!(p[1], json!(["loco", {"from": 0, "to": 50}, "componentSummary"]));
            assert_eq!(p[2], json!(["loco", {"from": 0, "to": 11}, {"from": 0, "to": 1}, "reference", ITEM_FIELDS]));
            assert_eq!(p[3], json!(["loco", {"from": 0, "to": 11}, {"from": 0, "to": 1}, "reference", "boxarts", "_665x375", "jpg"]));
            assert!(!p.iter().any(|p| p.to_string().contains("artWorkByType")));
            ok(home_graph(HOME1))
        });
        let h = t.cat.home(10, 2).unwrap();
        assert_eq!(h.generation, 1);
        let summary: Vec<_> = h.rows.iter().map(|r| (r.rank, r.id.list_id.as_str(), r.context.as_str(), r.name.as_str(), r.length)).collect();
        assert_eq!(
            summary,
            vec![
                (1, "L-CW", "continueWatching", "Continue", 3),
                (3, "L-POP", "popularTitles", "Popular", 30),
                (4, "L-NEW", "newRelease", "New", 12),
            ]
        );
        assert!(h.rows.iter().all(|r| r.id.generation == 1));
        let cw = &h.rows[0];
        assert_eq!(cw.items.len(), 2);
        assert_eq!(
            cw.items[0],
            TitleRef {
                id: "2000".into(),
                kind: Kind::Movie,
                title: "Title 2000".into(),
                poster: Some(Image { url: "https://example.invalid/b/2000.jpg?sig=QSECRET".into(), width: 665, height: 375 }),
                runtime_s: Some(6000),
                bookmark_s: Some(1200),
            }
        );
        assert_eq!(cw.items[1].bookmark_s, None, "bookmark -1");
        assert_eq!(cw.items[0].poster.as_ref().unwrap().display_url(), "https://example.invalid/b/2000.jpg");
        // Cached: same answer, no request, same generation.
        assert_eq!(t.cat.home(2, 2).unwrap().rows.len(), 2);
        assert_eq!(t.posts(), 1);
    }

    #[test]
    fn home_fills_rows_beyond_first_request() {
        // 3 billboards push the 2nd normal row past the ranks of the first request (rows + 2).
        let t = fake(|p| {
            if is_home(p) {
                let mut g = home_graph(&[
                    L("L-B1", "billboard", "B", 1),
                    L("L-B2", "billboard", "B", 1),
                    L("L-B3", "billboard", "B", 1),
                    L("L-A", "trendingNow", "A", 5),
                    L("L-C", "topTen", "C", 5),
                ]);
                // Rank 4 is beyond `to: 3`: the server sends only its summary.
                g["lists"]["L-C"] = json!({"componentSummary": atom(json!({"context": "topTen", "displayName": "C", "length": 5}))});
                ok(g)
            } else {
                assert_eq!(first_list(p).as_deref(), Some("L-C"));
                assert_eq!(p[0][2], json!({"from": 0, "to": 1}));
                ok(row_graph("L-C", 0, 2))
            }
        });
        let h = t.cat.home(2, 2).unwrap();
        assert_eq!(h.rows.iter().map(|r| r.id.list_id.as_str()).collect::<Vec<_>>(), ["L-A", "L-C"]);
        assert_eq!(h.rows[1].items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["5000", "5001"]);
        assert_eq!(t.posts(), 2, "home + one fill request");
        assert_eq!(h.generation, 1, "a fill does not start a new generation");
    }

    /// UX-HOME (REQ-UX-001): the billboard is item 0 of the first billboard row, with synopsis
    /// and backdrop from the same home request; billboard rows are never listed.
    #[test]
    fn home_billboard_rows() {
        fn with_art(mut g: Value, ids: &[u64]) -> Value {
            for id in ids {
                let v = &mut g["videos"][id.to_string()];
                v["synopsis"] = atom(json!(format!("Synopsis {id}")));
                v["boxarts"]["_1920x1080"] = json!({"jpg": atom(json!({"url": format!("https://example.invalid/w/{id}.jpg?sig=QSECRET")}))});
            }
            g
        }
        let cases: [(&[L], &[u64], Option<u64>); 3] = [
            // No billboard row.
            (&[L("L-CW", "continueWatching", "Continue", 3), L("L-POP", "popularTitles", "Popular", 30)], &[], None),
            // One, at rank 1.
            (&[L("L-CW", "continueWatching", "Continue", 3), L("L-BB", "billboard", "B", 1), L("L-POP", "popularTitles", "Popular", 30)], &[2000], Some(2000)),
            // Three: the first one wins.
            (
                &[L("L-B1", "billboard", "B", 2), L("L-B2", "billboard", "B", 1), L("L-CW", "continueWatching", "Continue", 3), L("L-B3", "billboard", "B", 1), L("L-POP", "popularTitles", "Popular", 30)],
                &[1000, 2000, 4000],
                Some(1000),
            ),
        ];
        for (lists, art, want) in cases {
            let g = with_art(home_graph(lists), art);
            let t = fake(move |p| {
                assert!(is_home(p));
                assert_eq!(p.len(), 6, "one request: 4 paths as before, synopsis, backdrop");
                assert_eq!(p[4], json!(["loco", {"from": 0, "to": 11}, 0, "reference", "synopsis"]));
                assert_eq!(p[5], json!(["loco", {"from": 0, "to": 11}, 0, "reference", "boxarts", "_1920x1080", "jpg"]));
                ok(g.clone())
            });
            let h = t.cat.home(10, 2).unwrap();
            assert_eq!(t.posts(), 1, "no request beyond the home request");
            assert_eq!(h.rows.iter().map(|r| r.id.list_id.as_str()).collect::<Vec<_>>(), ["L-CW", "L-POP"], "billboard rows are not listed");
            assert!(h.rows.iter().all(|r| r.context != "billboard"));
            let Some(id) = want else {
                assert_eq!(h.billboard, None);
                continue;
            };
            let b = h.billboard.clone().expect("billboard");
            assert_eq!((b.item.id.clone(), b.item.title.clone(), b.item.kind), (id.to_string(), format!("Title {id}"), Kind::Movie));
            assert_eq!(b.synopsis, format!("Synopsis {id}"));
            let bd = b.backdrop.expect("backdrop");
            assert_eq!((bd.display_url(), bd.width, bd.height), (format!("https://example.invalid/w/{id}.jpg").as_str(), 1920, 1080));
            // Cached with the rows.
            assert_eq!(t.cat.home(2, 2).unwrap().billboard, h.billboard);
            assert_eq!(t.posts(), 1);
        }
    }

    /// A billboard row beyond the ranks of the home request has no items: no billboard, no error.
    #[test]
    fn home_billboard_beyond_request() {
        let t = fake(|p| {
            assert!(is_home(p));
            let mut g = home_graph(&[
                L("L-A", "trendingNow", "A", 5),
                L("L-C", "popularTitles", "C", 5),
                L("L-D", "newRelease", "D", 5),
                L("L-E", "genre", "E", 5),
                L("L-BB", "billboard", "B", 1),
            ]);
            g["lists"]["L-BB"] = json!({"componentSummary": atom(json!({"context": "billboard", "displayName": "B", "length": 1}))});
            ok(g)
        });
        let h = t.cat.home(2, 2).unwrap();
        assert_eq!(h.billboard, None);
        assert!(h.rows.iter().all(|r| r.context != "billboard"));
    }

    #[test]
    fn row_paging_next() {
        let t = fake(|p| {
            if is_home(p) {
                return ok(home_graph(HOME1));
            }
            let from = p[0][2]["from"].as_u64().unwrap() as usize;
            assert_eq!(p[0][2]["to"].as_u64().unwrap() as usize, from + 44);
            assert_eq!(p.last().unwrap(), &json!(["lists", "L-POP", "componentSummary"]));
            ok(row_graph("L-POP", from, if from == 0 { 45 } else { 7 }))
        });
        let h = t.cat.home(5, 2).unwrap();
        let pop = &h.rows[1];
        let p0 = t.cat.row(&pop.id, 0).unwrap();
        assert_eq!((p0.items.len(), p0.next), (45, Some(45)));
        assert_eq!(p0.items[44].id, "5044");
        let p1 = t.cat.row(&pop.id, 45).unwrap();
        assert_eq!((p1.items.len(), p1.next), (7, None));
        assert_eq!(p1.items[0].id, "5045");
        t.cat.row(&pop.id, 0).unwrap();
        assert_eq!(t.posts(), 3, "second read of page 0 comes from the cache");
    }

    // ---- Pinot home (TD-NF-HOME-PINOT, issue #350). Fixtures: tests/fixtures/pinot (fake data;
    // the structure is a guess, to be checked by qa observation O6).

    /// Falcor answer for `videos` paths: every key of the first path, with synopsis and backdrop.
    /// A `loco` request gets `home_graph(HOME1)` and is counted in `locos`.
    fn pinot_falcor(locos: Arc<AtomicUsize>) -> impl Fn(&[Value]) -> Result<(u16, String), String> + Send + Sync + 'static {
        move |p| {
            if is_home(p) {
                locos.fetch_add(1, Ordering::SeqCst);
                return ok(home_graph(HOME1));
            }
            if let Some(list) = first_list(p) {
                return ok(row_graph(&list, 0, 3));
            }
            assert_eq!(p[0][0], "videos", "{p:?}");
            let mut videos = serde_json::Map::new();
            for k in p[0][1].as_array().unwrap() {
                let id: u64 = k.as_str().unwrap().parse().unwrap();
                let mut v = video(id, "movie");
                v["synopsis"] = atom(json!(format!("Synopsis {id}")));
                v["boxarts"]["_1920x1080"] = json!({"jpg": atom(json!({"url": format!("https://example.invalid/w/{id}.jpg")}))});
                videos.insert(k.as_str().unwrap().into(), v);
            }
            ok(json!({ "videos": videos }))
        }
    }

    /// A `FetchMoreSections` answer with one carousel `id` of `n` videos from `base`.
    fn one_section(id: &str, base: u64, n: u64, more: bool) -> Result<(u16, String), String> {
        let es: Vec<Value> = (0..n).map(|i| json!({"node": {"__typename": "PinotStandardBoxshotEntityTreatment", "unifiedEntity": {"__typename": "Movie", "videoId": base + i}}})).collect();
        let node = json!({"__typename": "PinotCarouselSection", "id": id, "displayString": id, "entities": {"edges": es, "pageInfo": {"hasNextPage": more}}});
        Ok((200, json!({"data": {"page": {"sections": {"edges": [{"cursor": "C-X", "node": node}], "pageInfo": {"hasNextPage": false}}}}}).to_string()))
    }

    fn vars(b: &Value) -> (Option<String>, u64, u64) {
        let v = &b["variables"];
        (v["sectionsAfterCursor"].as_str().map(str::to_string), v["sectionCount"].as_u64().unwrap(), v["carouselPageSize"].as_u64().unwrap())
    }

    /// The Pinot fake: `/browse` is the fixture, `FetchMoreSections` from C-03 is the fixture
    /// answer, other `FetchMoreSections` go to `more`.
    fn pinot_fake(more: impl Fn(&Value) -> Result<(u16, String), String> + Send + Sync + 'static) -> (T, Arc<AtomicUsize>, Arc<Mutex<Vec<Value>>>) {
        let locos = Arc::new(AtomicUsize::new(0));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let s = sent.clone();
        let t = fake_gql(
            move |b, h| {
                assert_eq!(b["operationName"], "FetchMoreSections");
                assert!(h.iter().any(|(k, v)| *k == "x-netflix.context.operation-name" && v == "FetchMoreSections"));
                s.lock().unwrap().push(b.clone());
                if b["variables"]["sectionsAfterCursor"] == "C-03" {
                    return Ok((200, crate::catalog_pinot::tests::fixture_more().to_string()));
                }
                more(b)
            },
            pinot_falcor(locos.clone()),
        );
        *t.page.lock().unwrap() = Some(crate::catalog_pinot::tests::fixture_html().to_string());
        (t, locos, sent)
    }

    fn logged(t: &T, s: &str) -> usize {
        t.logs.lock().unwrap().iter().filter(|l| l.contains(s)).count()
    }

    /// Acceptance 1 and 2: rows, order, ids and billboard from the embedded cache and one
    /// `FetchMoreSections`; one Falcor request for titles; no `loco`.
    #[test]
    fn pinot_home_rows_order_billboard() {
        let (t, locos, sent) = pinot_fake(|b| panic!("unexpected FetchMoreSections {b}"));
        let h = t.cat.home(5, 2).unwrap();
        let got: Vec<_> = h.rows.iter().map(|r| (r.rank, r.id.list_id.as_str(), r.context.as_str(), r.name.as_str(), r.length)).collect();
        assert_eq!(
            got,
            vec![
                (1, "SEC-CW", "continueWatching", "繼續觀看（假）", 2),
                (2, "SEC-TOP", "topTen", "排名（假）", 3),
                (3, "SEC-A", "", "一般排 A（假）", 30),
                (4, "SEC-LIST", "queue", "我的清單（假）", 1),
                (5, "SEC-B", "", "一般排 B（假）", 2),
            ]
        );
        let ids = |i: usize| h.rows[i].items.iter().map(|t| t.id.as_str()).collect::<Vec<_>>();
        assert_eq!(ids(0), ["90000011", "90000012"]);
        assert_eq!(ids(1), ["90000021", "90000022"], "per_row 2");
        assert_eq!(ids(2), ["90000031", "90000032"], "game skipped, id from the ref key");
        assert_eq!(ids(4), ["90000051", "90000052"]);
        assert_eq!(h.rows[0].items[1].bookmark_s, Some(1200), "bookmark from Falcor videos");
        let b = h.billboard.clone().expect("billboard");
        assert_eq!((b.item.id.as_str(), b.synopsis.as_str()), ("90000001", "Synopsis 90000001"));
        assert_eq!(b.backdrop.unwrap().display_url(), "https://example.invalid/w/90000001.jpg");
        assert_eq!(vars(&sent.lock().unwrap()[0]), (Some("C-03".into()), 8, 13), "one request for the missing rows");
        assert_eq!((t.browses.load(Ordering::SeqCst), t.posts(), locos.load(Ordering::SeqCst)), (1, 2, 0), "/browse, FetchMoreSections, videos");
        assert_eq!(logged(&t, "pinot failed"), 0);
        // My list page: the queue row.
        assert_eq!(t.cat.my_list(5, 2).unwrap().rows[0].id.list_id, "SEC-LIST");
        assert_eq!(t.posts(), 2, "cached");
    }

    /// Request counts of a home (PR text): rows within the embedded sections need no
    /// `FetchMoreSections`; the page of the shared `Site` needs no `/browse` read.
    #[test]
    fn pinot_home_request_counts() {
        let (t, _, sent) = pinot_fake(|b| panic!("unexpected FetchMoreSections {b}"));
        let ctx = msl::react_context(crate::catalog_pinot::tests::fixture_html()).unwrap().unwrap();
        t.shared.write().unwrap().pinot = Some(crate::catalog_pinot::from_context(&ctx, *t.now.lock().unwrap()));
        assert_eq!(t.cat.home(3, 2).unwrap().rows.len(), 3);
        assert_eq!((t.browses.load(Ordering::SeqCst), t.posts()), (0, 1), "first home: videos only");
        assert!(t.shared.read().unwrap().pinot.is_none(), "taken");
        t.advance(TTL_HOME + Duration::from_secs(1));
        t.cat.home(3, 2).unwrap();
        assert_eq!((t.browses.load(Ordering::SeqCst), t.posts()), (1, 2), "after the TTL: /browse again, videos");
        assert!(sent.lock().unwrap().is_empty());
    }

    /// An old page in the shared `Site` is not used.
    #[test]
    fn pinot_home_old_site_page() {
        let (t, _, _) = pinot_fake(|b| panic!("unexpected FetchMoreSections {b}"));
        let ctx = msl::react_context(crate::catalog_pinot::tests::fixture_html()).unwrap().unwrap();
        t.shared.write().unwrap().pinot = Some(crate::catalog_pinot::from_context(&ctx, *t.now.lock().unwrap()));
        t.advance(TTL_HOME + Duration::from_secs(1));
        t.cat.home(3, 2).unwrap();
        assert_eq!(t.browses.load(Ordering::SeqCst), 1);
    }

    /// DEF-NF-PINOT-NOCACHE: a Pinot error of the start `Site` does not stop the first home. It
    /// reads `/browse` once more (one log line with the kind): that page gives the Pinot home, or,
    /// when it fails too, `loco`. One `/browse` read per home at most; the error is not kept.
    #[test]
    fn pinot_start_error_reads_browse_again() {
        use crate::catalog_pinot::tests::{fixture_gate, fixture_html};
        let start = "[catalog] pinot start page: profile gate; reading /browse again";
        // Second read gives the home of a selected profile: Pinot.
        let (t, locos, _) = pinot_fake(|b| panic!("unexpected FetchMoreSections {b}"));
        t.shared.write().unwrap().pinot = Some(crate::catalog_pinot::from_html(fixture_gate(), *t.now.lock().unwrap()));
        assert_eq!(t.cat.home(3, 2).unwrap().rows[0].id.list_id, "SEC-CW");
        assert_eq!((t.browses.load(Ordering::SeqCst), t.posts(), locos.load(Ordering::SeqCst)), (1, 1, 0), "one /browse, videos, no loco");
        assert_eq!(*t.logs.lock().unwrap(), vec![start.to_string()]);
        assert!(t.shared.read().unwrap().pinot.is_none(), "taken");
        // Second read is the gate again: loco, with both kinds in the log.
        let (t, locos, _) = pinot_fake(|b| panic!("unexpected FetchMoreSections {b}"));
        t.shared.write().unwrap().pinot = Some(crate::catalog_pinot::from_html(fixture_gate(), *t.now.lock().unwrap()));
        *t.page.lock().unwrap() = Some(fixture_gate().to_string());
        assert_eq!(t.cat.home(3, 2).unwrap().rows[0].id.list_id, "L-CW");
        assert_eq!((t.browses.load(Ordering::SeqCst), locos.load(Ordering::SeqCst)), (1, 1), "one /browse, one loco");
        let gate_diag = "[catalog] pinot cache: ROOT_QUERY none, pinotBrowsePage none, script -";
        assert_eq!(
            *t.logs.lock().unwrap(),
            vec![start.to_string(), gate_diag.to_string(), "[catalog] pinot failed: profile gate; using loco".to_string()]
        );
        // The next home (after the TTL) reads `/browse` once again, without the start error.
        *t.page.lock().unwrap() = Some(fixture_html().to_string());
        t.advance(TTL_HOME + Duration::from_secs(1));
        assert_eq!(t.cat.home(3, 2).unwrap().rows[0].id.list_id, "SEC-CW");
        assert_eq!((t.browses.load(Ordering::SeqCst), locos.load(Ordering::SeqCst)), (2, 1));
        assert_eq!(t.logs.lock().unwrap().len(), 3, "no new log line");
        // Other kinds: each read logs its own kind.
        let (t, _, _) = pinot_fake(|b| panic!("unexpected FetchMoreSections {b}"));
        t.shared.write().unwrap().pinot = Some(Err(crate::catalog_pinot::PinotError::NoGraphql));
        *t.page.lock().unwrap() = Some(r#"<script>netflix.reactContext = {"models":{"graphql":{}}};</script>"#.into());
        t.cat.home(3, 2).unwrap();
        assert_eq!(
            *t.logs.lock().unwrap(),
            vec![
                "[catalog] pinot start page: no graphql; reading /browse again".to_string(),
                "[catalog] pinot cache: ROOT_QUERY none, pinotBrowsePage none, script -".to_string(),
                "[catalog] pinot failed: graphql data not object; using loco".to_string()
            ]
        );
        // DEF-NF-PINOT-GATE (issue #362, step 2, acceptance 1): the cache in the
        // `models.graphql = JSON.parse(...)` assignment gives the Pinot home, with one line on
        // where the cache was read, from the start page and from a second `/browse` read.
        let split = crate::catalog_pinot::tests::fixture_split();
        let read = "[catalog] pinot cache: read from models.graphql assignment".to_string();
        let (t, locos, _) = pinot_fake(|b| panic!("unexpected FetchMoreSections {b}"));
        t.shared.write().unwrap().pinot = Some(crate::catalog_pinot::from_html(split, *t.now.lock().unwrap()));
        assert_eq!(t.cat.home(3, 2).unwrap().rows[0].id.list_id, "SEC-CW");
        assert_eq!((t.browses.load(Ordering::SeqCst), locos.load(Ordering::SeqCst)), (0, 0));
        assert_eq!(*t.logs.lock().unwrap(), vec![read.clone()]);
        let (t, locos, _) = pinot_fake(|b| panic!("unexpected FetchMoreSections {b}"));
        t.shared.write().unwrap().pinot = Some(crate::catalog_pinot::from_html(fixture_gate(), *t.now.lock().unwrap()));
        *t.page.lock().unwrap() = Some(split.to_string());
        assert_eq!(t.cat.home(3, 2).unwrap().rows[0].id.list_id, "SEC-CW");
        assert_eq!((t.browses.load(Ordering::SeqCst), locos.load(Ordering::SeqCst)), (1, 0));
        assert_eq!(*t.logs.lock().unwrap(), vec![start.to_string(), read]);
        // Another form of that assignment (acceptance 2): `cache outside reactContext` and the
        // structure line, in the order of the reads, then `loco`.
        let (t, locos, _) = pinot_fake(|b| panic!("unexpected FetchMoreSections {b}"));
        let other = split.replace("JSON.parse(\"", "JSON.parse(x+\"");
        t.shared.write().unwrap().pinot = Some(crate::catalog_pinot::from_html(&other, *t.now.lock().unwrap()));
        *t.page.lock().unwrap() = Some(other);
        assert_eq!(t.cat.home(3, 2).unwrap().rows[0].id.list_id, "L-CW");
        assert_eq!((t.browses.load(Ordering::SeqCst), locos.load(Ordering::SeqCst)), (1, 1));
        assert_eq!(
            *t.logs.lock().unwrap(),
            vec![
                "[catalog] pinot start page: cache outside reactContext; reading /browse again".to_string(),
                "[catalog] pinot cache: ROOT_QUERY outside, pinotBrowsePage outside, script netflix.reactContext.models.graphql".to_string(),
                "[catalog] pinot failed: cache outside reactContext; using loco".to_string()
            ]
        );
    }

    /// Acceptance 2: no cache, a field mismatch, a `FetchMoreSections` error: `loco` once, one log line.
    #[test]
    fn pinot_failures_use_loco() {
        let no_root = r#"<script>netflix.reactContext = {"models":{"graphql":{"data":{"ROOT_QUERY":{}}}}};</script>"#;
        let mismatch = crate::catalog_pinot::tests::fixture_html().replace("\"entities(", "\"items(");
        let cases: Vec<(Option<String>, (u16, &str), &str)> = vec![
            (None, (200, ""), "[catalog] pinot failed: no reactContext; using loco"),
            (Some("<html>login</html>".into()), (200, ""), "[catalog] pinot failed: no reactContext; using loco"),
            (Some(r#"<script>netflix.reactContext = {"models":{}};</script>"#.into()), (200, ""), "[catalog] pinot failed: no graphql; using loco"),
            (Some(r#"<script>netflix.reactContext = {"models":{"graphql":{}}};</script>"#.into()), (200, ""), "[catalog] pinot failed: graphql data not object; using loco"),
            (Some(crate::catalog_pinot::tests::fixture_gate().into()), (200, ""), "[catalog] pinot failed: profile gate; using loco"),
            (Some(no_root.into()), (200, ""), "[catalog] pinot failed: field pinotBrowsePage; using loco"),
            (Some(mismatch), (200, ""), "[catalog] pinot failed: field entities; using loco"),
            (Some(crate::catalog_pinot::tests::fixture_html().into()), (500, ""), "[catalog] pinot failed: http 500; using loco"),
            (Some(crate::catalog_pinot::tests::fixture_html().into()), (200, r#"{"errors":[{"message":"BODY-SECRET"}]}"#), "[catalog] pinot failed: graphql error; using loco"),
            (Some(crate::catalog_pinot::tests::fixture_html().into()), (200, r#"{"data":{}}"#), "[catalog] pinot failed: field data.page; using loco"),
        ];
        for (page, answer, line) in cases {
            let locos = Arc::new(AtomicUsize::new(0));
            let answer = (answer.0, answer.1.to_string());
            let t = fake_gql(move |_, _| Ok(answer.clone()), pinot_falcor(locos.clone()));
            *t.page.lock().unwrap() = page;
            let h = t.cat.home(5, 2).unwrap();
            assert_eq!(h.rows[0].id.list_id, "L-CW", "{line}");
            assert_eq!(locos.load(Ordering::SeqCst), 1, "{line}");
            // A page without a readable cache logs its structure first (DEF-NF-PINOT-GATE); an
            // answer with `errors` logs theirs first (lead decision 122), without the message.
            let logs = t.logs.lock().unwrap().clone();
            assert_eq!(logs.last().map(String::as_str), Some(line));
            assert!(logs[..logs.len() - 1].iter().all(|l| l.starts_with("[catalog] pinot cache: ") || l == "[catalog] pinot errors: n=1 kinds=- paths=-"), "{logs:?}");
            assert!(logs.len() <= 2, "{logs:?}");
            // Rows of a loco home page with Falcor `lists`.
            assert_eq!(t.cat.row(&h.rows[0].id, 0).unwrap().items.len(), 3, "{line}");
        }
    }

    /// Acceptance 3: a row page past the known ids asks the section again with the cursor of the
    /// section before; ids already known need no Pinot request; another section: `StaleRow`.
    #[test]
    fn pinot_row_paging_cursor() {
        let (t, _, sent) = pinot_fake(|b| {
            let (after, count, carousel) = vars(b);
            assert_eq!((after.as_deref(), count), (Some("C-02"), 1), "cursor of SEC-TOP, one section");
            assert_eq!(carousel, 45);
            one_section("SEC-A", 70000, 50, false)
        });
        let h = t.cat.home(5, 2).unwrap();
        let a = h.rows.iter().find(|r| r.id.list_id == "SEC-A").unwrap().clone();
        let p0 = t.cat.row(&a.id, 0).unwrap();
        assert_eq!((p0.items.len(), p0.next, p0.items[0].id.as_str()), (45, Some(45), "70000"));
        let n = sent.lock().unwrap().len();
        let p1 = t.cat.row(&a.id, 45).unwrap();
        assert_eq!((p1.items.len(), p1.next, p1.items[0].id.as_str()), (5, None, "70045"));
        assert_eq!(sent.lock().unwrap().len(), n, "ids known: no Pinot request");
        // A row without more entities: no Pinot request.
        let cw = h.rows[0].clone();
        let p = t.cat.row(&cw.id, 0).unwrap();
        assert_eq!((p.items.len(), p.next), (2, None));
        assert_eq!(sent.lock().unwrap().len(), n);

        // The section is gone: StaleRow, the home cache dropped, the next home is a new generation.
        let (t, _, _) = pinot_fake(|_| one_section("SEC-OTHER", 1, 3, false));
        let h = t.cat.home(5, 2).unwrap();
        let a = h.rows.iter().find(|r| r.id.list_id == "SEC-A").unwrap().clone();
        assert_eq!(t.cat.row(&a.id, 0), Err(CatalogError::StaleRow));
        assert_eq!(t.cat.home(5, 2).unwrap().generation, h.generation + 1);
        // A row of an older home: StaleRow without a request.
        let posts = t.posts();
        assert_eq!(t.cat.row(&a.id, 0), Err(CatalogError::StaleRow));
        assert_eq!(t.posts(), posts);
        // A FetchMoreSections error of a row page is an API error with the kind only.
        let (t, _, _) = pinot_fake(|_| Ok((500, String::new())));
        let h = t.cat.home(5, 2).unwrap();
        let a = h.rows.iter().find(|r| r.id.list_id == "SEC-A").unwrap().clone();
        assert_eq!(t.cat.row(&a.id, 0), Err(CatalogError::Api("row: pinot http 500".into())));
    }

    /// After playback the continueWatching row is asked again with its cursor (fresh order).
    #[test]
    fn pinot_continue_watching_after_play() {
        let (t, _, sent) = pinot_fake(|b| {
            assert_eq!(vars(b), (Some("C-00".into()), 1, 13));
            let mut a: Value = serde_json::from_str(&one_section("SEC-CW", 60000, 3, false).unwrap().1).unwrap();
            a["data"]["page"]["sections"]["edges"][0]["node"]["entities"]["edges"][0]["node"]["__typename"] = json!("PinotContinueWatchingEntityTreatment");
            Ok((200, a.to_string()))
        });
        t.cat.home(5, 2).unwrap();
        let n = sent.lock().unwrap().len();
        t.cat.invalidate_after_play(90000011);
        let h = t.cat.home(5, 2).unwrap();
        assert_eq!(sent.lock().unwrap().len(), n + 1);
        assert_eq!(h.rows[0].items.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["60000", "60001"]);
        assert_eq!(t.cat.continue_watching().unwrap().unwrap().items.len(), 3);
    }

    /// A `/browse` page whose embedded sections are a billboard and `rows` carousels of 1 video,
    /// with `hasNextPage` and `endCursor` E-0.
    fn small_page(rows: u64) -> String {
        let mut edges = vec![json!({"cursor": "B-0", "node": {"__typename": "PinotSingleItemSection", "id": "BB", "entity": {"promotedEntity": {"__typename": "Show", "videoId": 1}}}})];
        for i in 0..rows {
            let es = json!({"edges": [{"node": {"unifiedEntity": {"__typename": "Movie", "videoId": 100 + i}}}], "pageInfo": {"hasNextPage": false}});
            edges.push(json!({"cursor": format!("R-{i}"), "node": {"__typename": "PinotCarouselSection", "id": format!("ROW-{i}"), "displayString": "r", "entities": es}}));
        }
        let page = json!({"__typename": "PinotDefaultBrowsePage", "id": "P", "sections": {"edges": edges, "pageInfo": {"hasNextPage": true, "endCursor": "E-0"}}});
        let ctx = json!({"models": {"graphql": {"data": {"ROOT_QUERY": {"pinotBrowsePage({})": page}}}}});
        format!("<script>netflix.reactContext = {ctx};</script>")
    }

    /// A `FetchMoreSections` answer: one carousel without videos, `hasNextPage`, `endCursor` `end`.
    fn empty_more(end: &str) -> Result<(u16, String), String> {
        let node = json!({"__typename": "PinotCarouselSection", "id": format!("EMPTY-{end}"), "entities": {"edges": []}});
        Ok((200, json!({"data": {"page": {"sections": {"edges": [{"cursor": end, "node": node}], "pageInfo": {"hasNextPage": true, "endCursor": end}}}}}).to_string()))
    }

    /// The service always says `hasNextPage` (new cursors, rows without videos): at most
    /// `FETCH_MORE_MAX` requests. No row at all: `loco`, reason `fetch-more limit`; some rows:
    /// those rows.
    #[test]
    fn pinot_fetch_more_limit() {
        for embedded in [0, 2] {
            let calls = Arc::new(AtomicUsize::new(0));
            let c = calls.clone();
            let locos = Arc::new(AtomicUsize::new(0));
            let t = fake_gql(
                move |b, _| {
                    let n = c.fetch_add(1, Ordering::SeqCst) + 1;
                    assert_eq!(vars(b).0, Some(format!("E-{}", n - 1)), "the cursor of the answer before");
                    empty_more(&format!("E-{n}"))
                },
                pinot_falcor(locos.clone()),
            );
            *t.page.lock().unwrap() = Some(small_page(embedded));
            let h = t.cat.home(20, 2).unwrap();
            assert_eq!(calls.load(Ordering::SeqCst), FETCH_MORE_MAX, "embedded {embedded}");
            if embedded == 0 {
                assert_eq!(locos.load(Ordering::SeqCst), 1);
                assert_eq!(*t.logs.lock().unwrap(), vec!["[catalog] pinot failed: fetch-more limit; using loco".to_string()]);
                assert_eq!(h.rows[0].id.list_id, "L-CW");
            } else {
                assert_eq!(locos.load(Ordering::SeqCst), 0);
                assert_eq!(h.rows.iter().map(|r| r.id.list_id.as_str()).collect::<Vec<_>>(), ["ROW-0", "ROW-1"]);
                assert!(t.logs.lock().unwrap().is_empty());
            }
        }
    }

    /// `FetchMoreSections` gives the same `endCursor` again: one request, then stop. No row:
    /// `loco`, reason `cursor stuck`; some rows: those rows.
    #[test]
    fn pinot_fetch_more_cursor_stuck() {
        for embedded in [0, 1] {
            let calls = Arc::new(AtomicUsize::new(0));
            let c = calls.clone();
            let locos = Arc::new(AtomicUsize::new(0));
            let t = fake_gql(
                move |b, _| {
                    c.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(vars(b).0.as_deref(), Some("E-0"));
                    empty_more("E-0")
                },
                pinot_falcor(locos.clone()),
            );
            *t.page.lock().unwrap() = Some(small_page(embedded));
            let h = t.cat.home(20, 2).unwrap();
            assert_eq!(calls.load(Ordering::SeqCst), 1, "embedded {embedded}");
            if embedded == 0 {
                assert_eq!(locos.load(Ordering::SeqCst), 1);
                assert_eq!(*t.logs.lock().unwrap(), vec!["[catalog] pinot failed: cursor stuck; using loco".to_string()]);
            } else {
                assert_eq!(locos.load(Ordering::SeqCst), 0);
                assert_eq!(h.rows.iter().map(|r| r.id.list_id.as_str()).collect::<Vec<_>>(), ["ROW-0"]);
            }
        }
    }

    /// The first `FetchMoreSections` of a home sends a cursor of the cache, never `null`
    /// (acceptance 1, lead decision 122): `pageInfo.endCursor`, else the cursor of the last
    /// section. The counts are the web UI ones (`sectionCount` 8, `carouselPageSize` 13).
    #[test]
    fn pinot_first_fetch_more_cursor() {
        for (end_cursor, embedded, want) in [(true, 1, "E-0"), (false, 0, "B-0"), (false, 2, "R-1")] {
            let sent = Arc::new(Mutex::new(Vec::new()));
            let s = sent.clone();
            let t = fake_gql(
                move |b, _| {
                    s.lock().unwrap().push(vars(b));
                    one_section("MORE", 500, 1, false)
                },
                pinot_falcor(Arc::new(AtomicUsize::new(0))),
            );
            let mut page = small_page(embedded);
            if !end_cursor {
                page = page.replace(r#""endCursor":"E-0","#, "").replace(r#","endCursor":"E-0""#, "");
                assert!(!page.contains("E-0"));
            }
            *t.page.lock().unwrap() = Some(page);
            t.cat.home(20, 30).unwrap();
            let sent = sent.lock().unwrap();
            assert_eq!(sent[0], (Some(want.to_string()), 8, 13), "endCursor {end_cursor}, embedded {embedded}");
        }
    }

    /// The first section is a row with more videos: its cursor would be `null`, so it is not
    /// asked again; its page ends with the known ids (lead decision 122).
    #[test]
    fn pinot_first_section_not_asked_again() {
        let t = fake_gql(|b, _| panic!("unexpected FetchMoreSections {b}"), pinot_falcor(Arc::new(AtomicUsize::new(0))));
        let es = json!({"edges": [{"node": {"unifiedEntity": {"__typename": "Movie", "videoId": 100}}}], "pageInfo": {"hasNextPage": true}});
        let edges = json!([{"cursor": "R-0", "node": {"__typename": "PinotCarouselSection", "id": "ROW-0", "displayString": "r", "entities": es}}]);
        let page = json!({"__typename": "PinotDefaultBrowsePage", "id": "P", "sections": {"edges": edges, "pageInfo": {"hasNextPage": false}}});
        let ctx = json!({"models": {"graphql": {"data": {"ROOT_QUERY": {"pinotBrowsePage({})": page}}}}});
        *t.page.lock().unwrap() = Some(format!("<script>netflix.reactContext = {ctx};</script>"));
        let h = t.cat.home(1, 2).unwrap();
        let p = t.cat.row(&h.rows[0].id, 0).unwrap();
        assert_eq!((p.items.len(), p.next), (1, None));
    }

    /// A `FetchMoreSections` answer with `errors`: one line with their structure, then the
    /// `loco` fallback. No `message` text or value in the log (acceptance 2).
    #[test]
    fn pinot_errors_logged() {
        let t = fake_gql(
            |_, _| {
                let e = json!({"message": "Variable '$imageParamsForAppIcon' has an invalid value: SECRET-VALUE-1", "path": ["page"], "extensions": {"classification": "ValidationError"}});
                Ok((200, json!({"errors": [e], "data": null}).to_string()))
            },
            pinot_falcor(Arc::new(AtomicUsize::new(0))),
        );
        *t.page.lock().unwrap() = Some(small_page(0));
        t.cat.home(20, 2).unwrap();
        assert_eq!(
            *t.logs.lock().unwrap(),
            vec![
                "[catalog] pinot errors: n=1 kinds=ValidationError paths=page vars=imageParamsForAppIcon".to_string(),
                "[catalog] pinot failed: graphql error; using loco".to_string(),
            ]
        );
    }

    /// The section asked again has fewer videos than `from` but still says `more`: an empty page
    /// with `next` None, and no Falcor request for it.
    #[test]
    fn pinot_row_empty_slice_ends() {
        let (t, _, sent) = pinot_fake(|b| {
            assert_eq!(vars(b), (Some("C-02".into()), 1, 90));
            one_section("SEC-A", 70000, 10, true)
        });
        let h = t.cat.home(5, 2).unwrap();
        let a = h.rows.iter().find(|r| r.id.list_id == "SEC-A").unwrap().clone();
        let posts = t.posts();
        assert_eq!(t.cat.row(&a.id, 45).unwrap(), Page { items: Vec::new(), next: None });
        assert_eq!(sent.lock().unwrap().len(), 2, "the home's FetchMoreSections and this one");
        assert_eq!(t.posts(), posts + 1, "FetchMoreSections only");
    }

    #[test]
    fn details_movie_and_episode() {
        let t = fake(|p| {
            let id = p[0][1][0].as_u64().unwrap();
            assert!(p[0][2].as_array().unwrap().contains(&json!("promoVideo")), "the trailer id in the same request (lead decision 119)");
            assert_eq!(p[1], json!(["videos", [id], "boxarts", "_1920x1080", "jpg"]));
            let kind = if id == 11111111 { "movie" } else { "episode" };
            ok(json!({"videos": {id.to_string(): {
                "title": atom(json!("範例電影")),
                "summary": atom(json!({"id": id, "type": kind})),
                "synopsis": atom(json!("簡介")),
                "releaseYear": atom(json!(2021)),
                "maturity": atom(json!({"rating": {"value": "16+"}})),
                "runtime": atom(json!(5400)),
                "bookmarkPosition": atom(json!(-1)),
                "creditsOffset": atom(json!(5200)),
                "requestId": atom(json!("req-1")),
                "trackIds": atom(json!({"trackId_jaw": 14170286, "trackId_jawEpisode": 14170289})),
                // UX-TRAILER-BTN: the movie has a trailer id; the episode's is not a number (no trailer).
                "promoVideo": atom(if id == 11111111 { json!({"id": 81000001, "computeId": "c-1"}) } else { json!({"id": "not-a-number"}) }),
                "boxarts": {"_1920x1080": {"jpg": atom(json!({"url": "https://example.invalid/big.jpg?x=1"}))}}
            }}}))
        });
        let d = t.cat.details(11111111).unwrap();
        assert_eq!(
            d,
            Details {
                id: "11111111".into(),
                kind: Kind::Movie,
                title: "範例電影".into(),
                synopsis: "簡介".into(),
                year: Some(2021),
                maturity: Some("16+".into()),
                runtime_s: Some(5400),
                season_count: None,
                episode_count: None,
                bookmark_s: None,
                credits_offset_s: Some(5200),
                intro_s: None,
                request_id: Some("req-1".into()),
                track_id: Some(14170286),
                backdrop: Some(Image { url: "https://example.invalid/big.jpg?x=1".into(), width: 1920, height: 1080 }),
                current_episode: None,
                trailer_id: Some("81000001".into()),
            }
        );
        let e = t.cat.details(22222301).unwrap();
        assert_eq!((e.track_id, e.trailer_id), (Some(14170289), None), "episode track id; a promoVideo id that is no number: no trailer");
        // Unknown id: no data.
        let t2 = fake(|_| ok(json!({"videos": {}})));
        assert_eq!(t2.cat.details(1), Err(CatalogError::Api("no data for video 1".into())));
    }

    /// DEF-NEXT-START-POS (REQ-UX-036): one request `["videos",<id>,"postplay"]`; only the next
    /// id, its seamless start and the seamless end of this episode are kept.
    #[test]
    fn postplay_parse() {
        const FIXTURE: &str = include_str!("../tests/fixtures/postplay/episode.json");
        let t = fake(|p| {
            assert_eq!(p, [json!(["videos", 81697779, "postplay"])]);
            Ok((200, FIXTURE.to_string()))
        });
        assert_eq!(t.cat.postplay(81697779), Some(PostPlay { next_id: "81697780".into(), next_start_ms: 5922, end_ms: Some(3_653_900) }));
        assert_eq!(t.posts(), 1);
        assert_eq!(service::Source::postplay(&t.cat, "81697779").map(|p| p.next_start_ms), Some(5922));
        assert!(t.logs.lock().unwrap().iter().any(|l| l == "[catalog] postplay id=81697779: next=81697780 seamless_ms=5922"));
    }

    /// DEF-NEXT-START-POS Redo (triage 8.4, AC 1): `postplay` is one Falcor call. The URL has
    /// `method=call`, `withSize=true`, `materialize=true` (the fake checks it ends with
    /// `CALL_QUERY`); the body is `callPath`, the 3 constant `param`s in order, then `authURL`,
    /// JSON without spaces. The log has no body, `authURL` or `param` value.
    #[test]
    fn postplay_call_request() {
        for q in ["method=call", "withSize=true", "materialize=true", "webp=true", "hasVideoMerchInBob=true", "hasVideoMerchInJaw=true"] {
            assert!(CALL_QUERY.split('&').any(|kv| kv == q), "{q}");
        }
        assert!(!QUERY.contains("method=") && QUERY.contains("withSize=false&materialize=false"), "get query unchanged");
        let t = fake(|_| ok(json!({"videos": {}})));
        assert_eq!(t.cat.postplay(81697782), None);
        let want = format!(
            "callPath={}&param={}&param={}&param={}&authURL={}",
            form_encode(r#"["videos",81697782,"postplay"]"#),
            form_encode(r#""webp""#),
            form_encode("false"),
            form_encode("false"),
            form_encode(AUTH)
        );
        assert_eq!(t.bodies.lock().unwrap().clone(), [want]);
        assert_eq!(
            form_decode(&t.bodies.lock().unwrap()[0]),
            format!(r#"callPath=["videos",81697782,"postplay"]&param="webp"&param=false&param=false&authURL={AUTH}"#)
        );
        // A get request after it still uses `path=` and `QUERY` (checked by the fake).
        assert!(t.cat.details(1).is_err());
        assert!(t.bodies.lock().unwrap()[1].starts_with("path="));
        let text = t.logs.lock().unwrap().join("\n");
        assert!(!text.contains(AUTH) && !text.contains("webp") && !text.contains("callPath"), "{text}");
    }

    /// Triage 8.4 AC 1: HTTP 401/404 of the call re-reads `/browse` once and sends the call once
    /// more, the same handling as a get; a connection error is retried 3 times.
    #[test]
    fn postplay_call_refresh_and_retry() {
        const FIXTURE: &str = include_str!("../tests/fixtures/postplay/episode.json");
        for code in [401, 404] {
            let n = Arc::new(AtomicUsize::new(0));
            let t = fake(move |p| {
                assert_eq!(p, [json!(["videos", 81697779, "postplay"])]);
                match n.fetch_add(1, Ordering::SeqCst) {
                    0 => Ok((code, String::new())),
                    _ => Ok((200, FIXTURE.to_string())),
                }
            });
            assert_eq!(t.cat.postplay(81697779).map(|p| p.next_start_ms), Some(5922));
            assert_eq!((t.posts(), t.sites.load(Ordering::SeqCst)), (2, 1));
            assert_eq!(msl::read_site(&t.shared).build_identifier, "v2", "shared Site replaced");
            assert!(t.logs.lock().unwrap().contains(&format!("[catalog] postplay: HTTP {code}, reading /browse again")));
            assert!(t.bodies.lock().unwrap().iter().all(|b| b.starts_with("callPath=")));
        }
        // 401 twice: one refresh, then None.
        let t = fake(|_| Ok((401, String::new())));
        assert_eq!(t.cat.postplay(5), None);
        assert_eq!((t.posts(), t.sites.load(Ordering::SeqCst)), (2, 1));
        assert!(t.logs.lock().unwrap().contains(&"[catalog] postplay: none (request failed: catalog: API error: postplay: HTTP 401)".to_string()));
        // Connection errors: 1 attempt + 3 retries.
        let t = fake(|_| Err("refused".into()));
        assert_eq!(t.cat.postplay(5), None);
        assert_eq!(t.posts(), 4);
    }

    /// REQ-UX-036: a bare object (no list) reads the same; `items[0].videoId` when the action has
    /// none; a missing seamless end is None.
    #[test]
    fn postplay_shapes() {
        let g = |pp: Value| json!({"videos": {"5": {"postplay": atom(pp)}}});
        let one = json!({"items": [{"videoId": "6", "actions": [{"seamlessStartMillis": 5922}]}]});
        assert_eq!(parse_postplay(&g(one.clone()), 5), Ok(PostPlay { next_id: "6".into(), next_start_ms: 5922, end_ms: None }));
        assert_eq!(parse_postplay(&g(json!([one])), 5).map(|p| p.next_id), Ok("6".into()));
        let both = json!([{"items": [{"videoId": 6, "actions": [{"videoId": 7, "seamlessStartMillis": 0.0}]}]}]);
        assert_eq!(parse_postplay(&g(both), 5), Ok(PostPlay { next_id: "7".into(), next_start_ms: 0, end_ms: None }));
    }

    /// REQ-UX-036 (2): a missing field, another format or a failed request is None with one log
    /// line `postplay: none (<reason>)`, never a panic.
    #[test]
    fn postplay_missing_fields() {
        let g = |pp: Value| json!({"videos": {"5": {"postplay": atom(pp)}}});
        let act = json!({"videoId": 6, "seamlessStartMillis": 5922});
        for (graph, why) in [
            (json!({"videos": {}}), "no postplay"),
            (json!({"videos": {"5": {"postplay": {"$type": "sentinel"}}}}), "no postplay"),
            (g(json!([])), "empty postplay"),
            (g(json!([{}])), "no items[0]"),
            (g(json!({"items": []})), "no items[0]"),
            (g(json!({"items": [{"videoId": 6}]})), "no items[0].actions[0]"),
            (g(json!({"items": [{"actions": [{"seamlessStartMillis": 5922}]}]})), "no next videoId"),
            (g(json!({"items": [{"actions": [{"videoId": 6}]}]})), "no seamlessStartMillis"),
            (g(json!({"items": [{"actions": [{"videoId": 6, "seamlessStartMillis": -1}]}]})), "no seamlessStartMillis"),
            (g(json!({"items": [{"actions": [{"videoId": 6, "seamlessStartMillis": "x"}]}]})), "no seamlessStartMillis"),
            (g(json!({"items": "x", "currentEpisodeSeamlessData": 1})), "no items[0]"),
            (g(json!(7)), "no items[0]"),
        ] {
            assert_eq!(parse_postplay(&graph, 5), Err(why), "{graph}");
        }
        assert!(parse_postplay(&g(json!({"items": [{"actions": [act]}], "currentEpisodeSeamlessData": "x"})), 5).is_ok());
        let t = fake(|_| ok(json!({"videos": {}})));
        assert_eq!(t.cat.postplay(5), None);
        let t2 = fake(|_| Err("refused".into()));
        assert_eq!(t2.cat.postplay(5), None);
        let t3 = fake(|_| Ok((500, String::new())));
        assert_eq!(t3.cat.postplay(5), None);
        let logs: Vec<String> = [&t, &t2, &t3].iter().flat_map(|t| t.logs.lock().unwrap().clone()).filter(|l| l.contains("postplay: none")).collect();
        assert_eq!(
            logs,
            [
                "[catalog] postplay: none (no postplay)",
                "[catalog] postplay: none (request failed: catalog: network error (3 retries failed))",
                "[catalog] postplay: none (request failed: catalog: API error: postplay: HTTP 500)",
            ]
        );
    }

    /// UX-DETAILS (REQ-UX-011): the details request also asks for the show's `current` episode
    /// (one request, 3 paths). A movie, or a show without it: None.
    #[test]
    fn details_current_episode() {
        let t = fake(|p| {
            assert_eq!(p.len(), 3);
            let id = p[0][1][0].as_u64().unwrap();
            assert_eq!(p[2], json!(["videos", [id], "current", "summary"]));
            let mut v = json!({"title": atom(json!("影集")), "summary": atom(json!({"id": id, "type": if id == 1 { "movie" } else { "show" }}))});
            let mut g = json!({});
            if id == 33333300 {
                v["current"] = rf(json!(["videos", "33333402"]));
                g["33333402"] = json!({"summary": atom(json!({"id": 33333402, "type": "episode", "season": 2, "episode": 2}))});
            } else if id == 33333310 {
                // Ref only, no summary: the id of the ref, no season.
                v["current"] = rf(json!(["videos", "33333411"]));
                g["33333411"] = json!({"title": atom(json!("x"))});
            } else if id == 1 {
                v["current"] = rf(json!(["videos", "1"]));
            }
            g[id.to_string()] = v;
            ok(json!({"videos": g}))
        });
        assert_eq!(t.cat.details(33333300).unwrap().current_episode, Some(EpisodeRef { id: "33333402".into(), season: Some(2) }));
        assert_eq!(t.cat.details(33333310).unwrap().current_episode, Some(EpisodeRef { id: "33333411".into(), season: None }));
        assert_eq!(t.cat.details(33333320).unwrap().current_episode, None, "no current");
        assert_eq!(t.cat.details(1).unwrap().current_episode, None, "a movie");
    }

    /// UX-CARD (lead decision 112): one request for all the shows, `current` read as `details`
    /// reads it, with the episode's title, season, number, runtime and bookmark.
    #[test]
    fn current_batch() {
        let t = fake(|p| {
            assert_eq!(p, [json!(["videos", [33333300, 33333310, 33333320], "current", ITEM_FIELDS])]);
            ok(json!({"videos": {
                "33333300": {"current": rf(json!(["videos", "33333402"]))},
                "33333402": {
                    "title": atom(json!("集名")),
                    "summary": atom(json!({"id": 33333402, "type": "episode", "season": 2, "episode": 4})),
                    "runtime": atom(json!(3540)),
                    "bookmarkPosition": atom(json!(1140)),
                },
                // Ref only: the id of the ref, the rest empty.
                "33333310": {"current": rf(json!(["videos", "33333411"]))},
                "33333411": {"bookmarkPosition": atom(json!(-1))},
                // No current.
                "33333320": {"title": atom(json!("x"))},
            }}))
        });
        let got = t.cat.current(&[33333300, 33333310, 33333320]).unwrap();
        assert_eq!(
            got,
            [
                (33333300, CurrentEp { id: "33333402".into(), season: Some(2), number: Some(4), title: "集名".into(), runtime_s: Some(3540), bookmark_s: Some(1140) }),
                (33333310, CurrentEp { id: "33333411".into(), season: None, number: None, title: String::new(), runtime_s: None, bookmark_s: None }),
            ]
        );
        assert_eq!(t.posts(), 1);
        // The `Source` call: string ids; a non-Netflix id is left out.
        let s = service::Source::current(&t.cat, &["33333300".into(), "x".into(), "33333310".into(), "33333320".into()]).unwrap();
        assert_eq!(s.iter().map(|(id, c)| (id.as_str(), c.id.as_str())).collect::<Vec<_>>(), [("33333300", "33333402"), ("33333310", "33333411")]);
    }

    /// UX-CARD: no id, no request; missing or odd fields never panic; a failed request is an
    /// error (the card shows no progress).
    #[test]
    fn current_missing_fields() {
        let t = fake(|_| panic!("no request for no id"));
        assert_eq!(t.cat.current(&[]), Ok(Vec::new()));
        for g in [
            json!({}),
            json!({"videos": {}}),
            json!({"videos": {"5": 7}}),
            json!({"videos": {"5": {"current": "x"}}}),
            json!({"videos": {"5": {"current": rf(json!(["videos", "6"]))}}}),
            json!({"videos": {"5": {"current": {"$type": "atom"}}}}),
        ] {
            assert_eq!(parse_current(&g, 5).map(|c| c.id), None, "{g}");
        }
        let odd = json!({"videos": {"5": {"current": rf(json!(["videos", "6"]))}, "6": {"summary": atom(json!({"id": "6", "season": "x", "episode": -1})), "runtime": atom(json!("z")), "title": atom(json!(3))}}});
        assert_eq!(parse_current(&odd, 5), Some(CurrentEp { id: "6".into(), season: None, number: None, title: String::new(), runtime_s: None, bookmark_s: None }));
        let t2 = fake(|_| Ok((500, String::new())));
        assert!(t2.cat.current(&[5]).is_err());
    }

    #[test]
    fn seasons_and_episodes() {
        let t = fake(|p| {
            if p[0][0] == "videos" {
                assert_eq!(p[0], json!(["videos", 22222220, "seasonList", {"from": 0, "to": 44}, "summary"]));
                ok(json!({
                    "videos": {"22222220": {"seasonList": {
                        "0": rf(json!(["seasons", "22222221"])),
                        "1": rf(json!(["seasons", "22222222"])),
                        "2": {"$type": "sentinel"}}}},
                    "seasons": {
                        "22222221": {"summary": atom(json!({"id": 22222221, "shortName": "第 1 季", "length": 8}))},
                        "22222222": {"summary": atom(json!({"id": 22222222, "shortName": "S2", "length": 10}))}}
                }))
            } else {
                assert_eq!(p[0], json!(["seasons", 22222221, "episodes", {"from": 0, "to": 44}, EPISODE_FIELDS]));
                assert_eq!(p[1], json!(["seasons", 22222221, "episodes", {"from": 0, "to": 44}, "interestingMoment", "_665x375", "jpg"]));
                ok(json!({
                    "seasons": {"22222221": {"episodes": {"0": rf(json!(["videos", "22222301"])), "1": rf(json!(["videos", "22222302"]))}}},
                    "videos": {
                        "22222301": {"title": atom(json!("Pilot")), "summary": atom(json!({"id": 22222301, "type": "episode", "season": 1, "episode": 1})),
                                     "runtime": atom(json!(3000)), "bookmarkPosition": atom(json!(600)), "creditsOffset": atom(json!(2880)), "synopsis": atom(json!("第 1 集簡介")),
                                     "interestingMoment": {"_665x375": {"jpg": atom(json!({"url": "https://example.invalid/s.jpg"}))}}},
                        "22222302": {"title": atom(json!("Two")), "summary": atom(json!({"id": 22222302, "type": "episode", "season": 1, "episode": 2})),
                                     "runtime": atom(json!(3100)), "bookmarkPosition": atom(json!(-1))}}
                }))
            }
        });
        let s = t.cat.seasons(22222220).unwrap();
        assert_eq!(
            s,
            vec![
                Season { id: "22222221".into(), number: 1, short_name: "第 1 季".into(), episode_count: 8 },
                Season { id: "22222222".into(), number: 2, short_name: "S2".into(), episode_count: 10 },
            ]
        );
        let e = t.cat.episodes(22222221, 0).unwrap();
        assert_eq!(e.next, None);
        assert_eq!(
            e.items[0],
            Episode {
                id: "22222301".into(),
                season: 1,
                number: 1,
                title: "Pilot".into(),
                runtime_s: Some(3000),
                bookmark_s: Some(600),
                credits_offset_s: Some(2880),
                intro_s: None,
                still: Some(Image { url: "https://example.invalid/s.jpg".into(), width: 665, height: 375 }),
                synopsis: Some("第 1 集簡介".into()),
            }
        );
        assert_eq!(e.items[1].synopsis, None, "no synopsis: None");
        assert_eq!((e.items[1].number, e.items[1].bookmark_s, e.items[1].credits_offset_s, e.items[1].still.clone()), (2, None, None, None));
    }

    /// A GraphQL search answer: `sections` of (typename, [(entity typename, videoId)]).
    fn gql_answer(sections: &[(&str, &[(&str, Value)])]) -> Result<(u16, String), String> {
        let edges: Vec<Value> = sections
            .iter()
            .map(|(t, es)| {
                let es: Vec<Value> = es
                    .iter()
                    .map(|(et, id)| json!({"node": {"displayString": "x", "unifiedEntity": {"__typename": et, "videoId": id}}}))
                    .collect();
                json!({"node": {"__typename": t, "entities": {"edges": es}}})
            })
            .collect();
        Ok((200, json!({"data": {"page": {"sections": {"edges": edges}}}}).to_string()))
    }

    /// Falcor answer with the `videos` asked for in the first path.
    fn videos_answer(p: &[Value]) -> Result<(u16, String), String> {
        let mut videos = serde_json::Map::new();
        for k in p[0][1].as_array().unwrap() {
            let id: u64 = k.as_str().unwrap().parse().unwrap();
            videos.insert(k.as_str().unwrap().into(), video(id, if id % 2 == 1 { "show" } else { "movie" }));
        }
        ok(json!({ "videos": videos }))
    }

    #[test]
    fn search_graphql_request_order_and_titles() {
        let term = "a&b+100% 中文";
        let t = fake_gql(
            move |b, h| {
                assert_eq!(b["operationName"], "SearchPageQueryResults");
                assert_eq!(b["extensions"]["persistedQuery"], json!({"id": "2904779b-8938-46ca-90c9-94a45527e40e", "version": 102}));
                assert_eq!(b["variables"]["searchTerm"], term, "term sent as is");
                assert_eq!(b["variables"]["pageSize"], 48);
                assert!(b["variables"]["endCursor"].is_null() && b["variables"].get("selectedSuggestionId").is_none());
                assert_eq!(b["variables"]["options"]["session"]["id"].as_str().unwrap().len(), 36);
                assert!(h.iter().any(|(k, v)| *k == "Content-Type" && v == "application/json"));
                assert!(h.iter().any(|(k, v)| *k == "Cookie" && v.contains(COOKIE_VAL)));
                assert!(!h.iter().any(|(k, _)| k.starts_with("X-Netflix.")), "no old X-Netflix.* headers");
                assert!(!h.iter().any(|(k, _)| k.contains("user.guid") || k.contains("nq.stack")), "no old headers");
                assert!(h.iter().any(|(k, v)| *k == "x-netflix.context.locales" && v == "zh-TW"));
                gql_answer(&[
                    ("PinotListSection", &[("Movie", json!(9999))]),
                    (
                        "PinotGallerySection",
                        &[
                            ("Show", json!(7003)),
                            ("Game", json!(8000)),
                            ("Movie", json!(7002)),
                            ("Show", json!(7003)),
                            ("Person", json!(8001)),
                            ("Movie", json!("7004")),
                        ],
                    ),
                ])
            },
            |p| {
                assert_eq!(p.len(), 2);
                assert_eq!(p[0], json!(["videos", ["7003", "7002", "7004"], ITEM_FIELDS]));
                assert_eq!(p[1], json!(["videos", ["7003", "7002", "7004"], "boxarts", "_665x375", "jpg"]));
                videos_answer(p)
            },
        );
        let page = t.cat.search(term, 0).unwrap();
        let got: Vec<(u64, Kind, &str)> = page.items.iter().map(|i| (i.id.parse().unwrap(), i.kind, i.title.as_str())).collect();
        assert_eq!(got, vec![(7003, Kind::Show, "Title 7003"), (7002, Kind::Movie, "Title 7002"), (7004, Kind::Movie, "Title 7004")]);
        assert!(page.items[0].poster.is_some());
        assert_eq!(page.next, None, "one page");
        assert_eq!(t.posts(), 2);
        let gql_body = t.bodies.lock().unwrap()[0].clone();
        assert!(!gql_body.contains(AUTH) && !gql_body.contains("authURL"), "{gql_body}");
        // Cached; other pages and empty terms send nothing.
        assert_eq!(t.cat.search(term, 0).unwrap(), page);
        assert!(t.cat.search(term, 45).unwrap().items.is_empty());
        assert!(t.cat.search("  ", 0).unwrap().items.is_empty());
        assert_eq!(t.posts(), 2);
    }

    #[test]
    fn search_graphql_limit_and_missing_videos() {
        let ids: Vec<(&str, Value)> = (1..=60).map(|i| ("Movie", json!(i))).collect();
        let t = fake_gql(
            move |_, _| gql_answer(&[("PinotGallerySection", &ids)]),
            |p| {
                let asked = p[0][1].as_array().unwrap();
                assert_eq!(asked.len(), 48, "SEARCH_MAX ids");
                // Netflix gives no entry for id 5.
                let mut r: Value = serde_json::from_str(&videos_answer(p).unwrap().1).unwrap();
                r["jsonGraph"]["videos"].as_object_mut().unwrap().remove("5");
                Ok((200, r.to_string()))
            },
        );
        let page = t.cat.search("many", 0).unwrap();
        assert_eq!(page.items.len(), 47);
        assert_eq!((page.items[3].id.as_str(), page.items[4].id.as_str()), ("4", "6"));
        let logs = t.logs.lock().unwrap().join("\n");
        assert!(logs.contains("[catalog] search: 1 of 48 ids without videos entry (graph keys: videos)"), "{logs}");
    }

    /// DEF-NF-WEB-ORDER-SEARCH: `Episode` entities stay in answer order when Falcor says show or
    /// movie, others are dropped; games are skipped. Logs have kind names and counts only.
    #[test]
    fn search_graphql_other_video_kinds() {
        let t = fake_gql(
            |_, _| {
                gql_answer(&[(
                    "PinotGallerySection",
                    &[
                        ("Episode", json!(7001)),
                        ("Game", json!(8000)),
                        ("Movie", json!(7002)),
                        ("Episode", json!(7003)),
                        ("Episode", json!(7005)),
                        ("Game", json!(8001)),
                        ("Episode", json!(7004)),
                    ],
                )])
            },
            |p| {
                let mut videos = serde_json::Map::new();
                for k in p[0][1].as_array().unwrap() {
                    let id: u64 = k.as_str().unwrap().parse().unwrap();
                    let kind = match id {
                        7001 => "show",
                        7003 => "movie",
                        7005 => "episode",
                        _ => "movie",
                    };
                    videos.insert(k.as_str().unwrap().into(), video(id, kind));
                }
                ok(json!({ "videos": videos }))
            },
        );
        let page = t.cat.search("ep", 0).unwrap();
        let got: Vec<(&str, Kind)> = page.items.iter().map(|i| (i.id.as_str(), i.kind)).collect();
        assert_eq!(got, vec![("7001", Kind::Show), ("7002", Kind::Movie), ("7003", Kind::Movie), ("7004", Kind::Movie)]);
        let logs = t.logs.lock().unwrap().join("\n");
        assert!(logs.contains("[catalog] search: skipped GraphQL kinds: Game=2"), "{logs}");
        assert!(logs.contains("[catalog] search: skipped Falcor kinds: episode=1"), "{logs}");
        for s in ["7005", "8000", "8001", "Title"] {
            assert!(!logs.contains(s), "{s} in {logs}");
        }
    }

    #[test]
    fn search_graphql_empty_and_errors() {
        // No sections: an empty page, no Falcor request.
        let t = fake_gql(|_, _| gql_answer(&[]), |_| panic!("no Falcor request"));
        let none = t.cat.search("zzqqxx123", 0).unwrap();
        assert!(none.items.is_empty() && none.next.is_none());
        assert_eq!(t.posts(), 1);
        // Only non-title entities: also empty.
        let t = fake_gql(|_, _| gql_answer(&[("PinotGallerySection", &[("Game", json!(1))])]), |_| panic!("no Falcor request"));
        assert!(t.cat.search("game", 0).unwrap().items.is_empty());

        // HTTP 400: an error with the code, no secret anywhere.
        let t = fake_gql(|_, _| Ok((400, format!("authURL={AUTH} NetflixId={COOKIE_VAL}"))), |_| panic!());
        let e = t.cat.search("x", 0).unwrap_err();
        assert_eq!(e, CatalogError::Api("search: GraphQL HTTP 400".into()));
        let text = format!("{e} {e:?} {}", t.logs.lock().unwrap().join("\n"));
        for s in [AUTH, COOKIE_VAL, "NetflixId", "GUID1"] {
            assert!(!text.contains(s), "{s} in {text}");
        }
        assert_eq!(t.sites.load(Ordering::SeqCst), 0);

        // GraphQL errors (for example an expired persisted query id): an error, not an empty page.
        let t = fake_gql(
            |_, _| {
                let b = json!({"errors": [{"message": format!("bad {AUTH}"), "extensions": {"code": "PERSISTED_QUERY_NOT_FOUND"}}], "data": null});
                Ok((200, b.to_string()))
            },
            |_| panic!(),
        );
        let e = t.cat.search("x", 0).unwrap_err();
        assert_eq!(e, CatalogError::Api("search: GraphQL error: PERSISTED_QUERY_NOT_FOUND".into()));
        assert!(!e.to_string().contains(AUTH));
        // Not JSON / no data.page: a parse error.
        let t = fake_gql(|_, _| Ok((200, "<html>".into())), |_| panic!());
        assert_eq!(t.cat.search("x", 0), Err(CatalogError::Parse("search: GraphQL response is not JSON".into())));
        // Nothing is cached after an error.
        assert_eq!(t.cat.search("x", 0), Err(CatalogError::Parse("search: GraphQL response is not JSON".into())));
        assert_eq!(t.posts(), 2);
    }

    #[test]
    fn search_graphql_404_refreshes_site_once() {
        let n = Arc::new(AtomicUsize::new(0));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let s = sent.clone();
        let t = fake_gql(
            move |_, h| {
                s.lock().unwrap().extend(h.iter().map(|(_, v)| v.clone()));
                match n.fetch_add(1, Ordering::SeqCst) {
                    0 => Ok((404, String::new())),
                    _ => gql_answer(&[("PinotGallerySection", &[("Show", json!(11))])]),
                }
            },
            videos_answer,
        );
        assert_eq!(t.cat.search("x", 0).unwrap().items[0].id, "11");
        assert_eq!((t.posts(), t.sites.load(Ordering::SeqCst)), (3, 1));
        // The log has no header values (DEF-NF-WEB-ORDER-SEARCH Redo acceptance 1).
        let logs = t.logs.lock().unwrap().join("\n");
        assert!(logs.contains("GraphQL HTTP 404"), "{logs}");
        let sent = sent.lock().unwrap();
        assert!(sent.len() >= 30);
        for v in sent.iter().filter(|v| v.len() >= 5) {
            assert!(!logs.contains(v.as_str()), "header value in log: {logs}");
        }
        // 401 twice: one refresh, then the error.
        let t = fake_gql(|_, _| Ok((401, String::new())), |_| panic!());
        assert_eq!(t.cat.search("x", 0), Err(CatalogError::Api("search: GraphQL HTTP 401".into())));
        assert_eq!((t.posts(), t.sites.load(Ordering::SeqCst)), (2, 1));
        // Connection errors: 3 retries, then Network.
        let t = fake_gql(|_, _| Err("catalog request failed".into()), |_| panic!());
        assert_eq!(t.cat.search("x", 0), Err(CatalogError::Network));
        assert_eq!(t.posts(), 4);
    }

    #[test]
    fn continue_watching_row() {
        let t = fake(|p| {
            if is_home(p) {
                assert_eq!(p[2][2], json!({"from": 0, "to": 0}), "structure only, 1 item per row");
                return ok(home_graph(HOME1));
            }
            assert_eq!(first_list(p).as_deref(), Some("L-CW"));
            ok(row_graph("L-CW", 0, 3))
        });
        let cw = t.cat.continue_watching().unwrap().unwrap();
        assert_eq!((cw.rank, cw.context.as_str(), cw.id.generation), (1, "continueWatching", 1));
        assert_eq!(cw.items.len(), 3);
        // It carries a RowId: paging works on it.
        assert!(t.cat.row(&cw.id, 0).is_ok());
        assert_eq!(t.posts(), 2);
        // A profile without the row.
        let t2 = fake(|_| ok(home_graph(&[L("L-POP", "popularTitles", "Popular", 3)])));
        assert_eq!(t2.cat.continue_watching().unwrap(), None);
    }

    /// UX-NAV-MY: 我的清單 is the `queue` row of the home, the same data: no request after the
    /// home, items in the home order.
    #[test]
    fn my_list_is_home_queue_row() {
        use crate::service::{NavPage, PageError, Source};
        const LISTS: &[L] = &[
            L("L-CW", "continueWatching", "Continue", 3),
            L("L-MY", "queue", "My List", 2),
            L("L-POP", "popularTitles", "Popular", 30),
        ];
        let t = fake(|p| {
            assert!(is_home(p), "only the home is asked for");
            ok(home_graph(LISTS))
        });
        assert_eq!(Source::pages(&t.cat), [NavPage::My]);
        assert_eq!(t.posts(), 0, "pages sends no request");
        let home = Source::home(&t.cat, 10, 20).unwrap();
        assert_eq!(t.posts(), 1);
        let my = Source::page(&t.cat, NavPage::My, 10, 20).unwrap();
        assert_eq!(t.posts(), 1, "the page uses the home data");
        assert_eq!(my.generation, home.generation);
        assert_eq!(my.billboard, None);
        assert_eq!(my.rows, [home.rows[1].clone()]);
        let ids: Vec<&str> = my.rows[0].items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["2000", "2001"], "the order of the home row");
        // Paging the row is paging the home row (same RowId).
        assert_eq!(my.rows[0].id, RowId { generation: 1, list_id: "L-MY".into() });
        for k in [NavPage::Shows, NavPage::Movies, NavPage::New, NavPage::Languages] {
            assert_eq!(Source::page(&t.cat, k, 10, 20), Err(PageError::Unsupported));
        }
        assert_eq!(t.posts(), 1);
    }

    /// UX-NAV-MY: no `queue` row (an empty list is left out of the home): an empty page, no error.
    #[test]
    fn my_list_without_queue_row_is_empty() {
        use crate::service::{NavPage, Source};
        let t = fake(|_| ok(home_graph(HOME1)));
        let home = t.cat.home(10, 20).unwrap();
        let my = Source::page(&t.cat, NavPage::My, 10, 20).unwrap();
        assert!(my.rows.is_empty());
        assert_eq!(my.generation, home.generation);
        assert_eq!(t.posts(), 1);
    }

    /// UX-NAV-MY: without a fresh home the page fetches the home (one request, the same kind),
    /// and the home after it comes from the cache.
    #[test]
    fn my_list_fetches_home_when_not_cached() {
        use crate::service::{NavPage, Source};
        const LISTS: &[L] = &[L("L-MY", "queue", "My List", 2), L("L-POP", "popularTitles", "Popular", 30)];
        let t = fake(|p| {
            assert!(is_home(p));
            ok(home_graph(LISTS))
        });
        let my = Source::page(&t.cat, NavPage::My, 10, 20).unwrap();
        assert_eq!(t.posts(), 1);
        assert_eq!((my.rows.len(), my.rows[0].context.as_str(), my.rows[0].items.len()), (1, "queue", 2));
        t.cat.home(10, 20).unwrap();
        assert_eq!(t.posts(), 1);
        // An old home is fetched again: a new generation.
        t.advance(TTL_HOME);
        let again = Source::page(&t.cat, NavPage::My, 10, 20).unwrap();
        assert_eq!((t.posts(), again.generation), (2, 2));
    }

    /// UX-NAV-MY: a queue row past the rows with items gets its items as `home` fills rows.
    #[test]
    fn my_list_far_row_filled_once() {
        use crate::service::{NavPage, Source};
        const LISTS: &[L] = &[
            L("L-A", "genre", "A", 5),
            L("L-B", "genre", "B", 5),
            L("L-C", "genre", "C", 5),
            L("L-MY", "queue", "My List", 5),
        ];
        let t = fake(|p| {
            if is_home(p) {
                return ok(home_graph(LISTS));
            }
            assert_eq!(first_list(p).as_deref(), Some("L-MY"), "only the queue row lacks items");
            ok(row_graph("L-MY", 0, 3))
        });
        t.cat.home(1, 3).unwrap();
        assert_eq!(t.posts(), 1);
        let my = Source::page(&t.cat, NavPage::My, 1, 3).unwrap();
        assert_eq!(t.posts(), 2);
        assert_eq!(my.rows[0].items.len(), 3);
        Source::page(&t.cat, NavPage::My, 1, 3).unwrap();
        assert_eq!(t.posts(), 2, "filled once");
    }

    /// Server whose home is regenerated on each home request (list ids "L-POP-N", "L-NEW-N").
    /// Lists of an older server home answer with a sentinel. The counter lets a test regenerate it.
    fn rotating() -> (T, Arc<AtomicUsize>) {
        let n = Arc::new(AtomicUsize::new(0));
        let server = n.clone();
        let t = fake(move |p| {
            if is_home(p) {
                let k = n.fetch_add(1, Ordering::SeqCst) + 1;
                let pop: &'static str = Box::leak(format!("L-POP-{k}").into_boxed_str());
                let new: &'static str = Box::leak(format!("L-NEW-{k}").into_boxed_str());
                return ok(home_graph(&[L(pop, "popularTitles", "Popular", 30), L(new, "newRelease", "New", 30)]));
            }
            let list = first_list(p).unwrap();
            if list.ends_with(&format!("-{}", n.load(Ordering::SeqCst))) {
                ok(row_graph(&list, p[0][2]["from"].as_u64().unwrap() as usize, 45))
            } else {
                ok(json!({"lists": {list: {"$type": "sentinel"}}}))
            }
        });
        (t, server)
    }

    #[test]
    fn stale_rule1_older_generation_no_request() {
        let (t, _) = rotating();
        let h1 = t.cat.home(2, 2).unwrap();
        t.advance(TTL_HOME);
        let h2 = t.cat.home(2, 2).unwrap();
        assert_eq!((h1.generation, h2.generation), (1, 2), "rule 3: older than 10 min -> new generation");
        let before = t.posts();
        assert_eq!(t.cat.row(&h1.rows[0].id, 0), Err(CatalogError::StaleRow));
        assert_eq!(t.posts(), before, "rule 1 sends nothing");
        assert!(t.cat.row(&h2.rows[0].id, 0).is_ok());
    }

    #[test]
    fn stale_rule2_missing_or_sentinel_drops_home() {
        for missing in [true, false] {
            let t = fake(move |p| {
                if is_home(p) {
                    return ok(home_graph(HOME1));
                }
                if missing { ok(json!({"lists": {}})) } else { ok(json!({"lists": {"L-POP": {"$type": "sentinel"}}})) }
            });
            let h = t.cat.home(3, 2).unwrap();
            t.cat.home(3, 2).unwrap();
            assert_eq!(t.posts(), 1, "rule 3: cached within 10 min");
            assert_eq!(t.cat.row(&h.rows[1].id, 0), Err(CatalogError::StaleRow), "missing={missing}");
            let h2 = t.cat.home(3, 2).unwrap();
            assert_eq!(t.posts(), 3, "rule 2: the next home sends a request");
            assert_eq!(h2.generation, 2);
        }
    }

    #[test]
    fn stale_rules4_5_6_row_op() {
        // Rule 4: same context and name in the new home, same `from`.
        let (t, server) = rotating();
        let h1 = t.cat.home(2, 2).unwrap();
        server.fetch_add(1, Ordering::SeqCst); // the server regenerates its home: our list ids expire
        let old = h1.rows[1].clone();
        let posts = t.posts();
        match t.cat.row_op(&old, 45, 2, 2).unwrap() {
            RowOutcome::Refreshed { home, index, matched, page } => {
                assert!(matched);
                assert_eq!(home.generation, 2);
                assert_eq!(home.rows[index].id.list_id, "L-NEW-3");
                assert_eq!(page.items[0].id, "5045", "same from");
            }
            o => panic!("{o:?}"),
        }
        assert_eq!(t.posts(), posts + 3, "stale row + home + row");

        // Rule 5: no match -> first row from 0.
        let gone = Row { name: "Gone".into(), id: RowId { generation: 2, list_id: "L-OLD".into() }, ..old.clone() };
        match t.cat.row_op(&gone, 45, 2, 2).unwrap() {
            RowOutcome::Refreshed { home, index, matched, page } => {
                assert!(!matched);
                assert_eq!(index, 0);
                assert_eq!(home.rows[0].id.list_id, "L-POP-4");
                assert_eq!(page.items[0].id, "5000", "from 0");
            }
            o => panic!("{o:?}"),
        }

        // Rule 6: the new home's row is stale too -> StaleRow, one home fetch only.
        let t = fake(|p| if is_home(p) { ok(home_graph(HOME1)) } else { ok(json!({"lists": {}})) });
        let h = t.cat.home(3, 2).unwrap();
        assert_eq!(t.cat.row_op(&h.rows[1], 0, 3, 2), Err(CatalogError::StaleRow));
        assert_eq!(t.posts(), 4, "home, row, home again, row: then stop");
    }

    #[test]
    fn match_row_closest_rank() {
        let row = |rank: usize, ctx: &str, name: &str| Row {
            rank,
            id: RowId { generation: 1, list_id: format!("L{rank}") },
            context: ctx.into(),
            name: name.into(),
            length: 1,
            items: Vec::new(),
        };
        let home = Home {
            generation: 2,
            rows: vec![row(0, "genre", "Drama"), row(3, "genre", "Comedy"), row(6, "genre", "Drama"), row(9, "genre", "Drama")],
            billboard: None,
        };
        assert_eq!(match_row(&home, &row(7, "genre", "Drama")), Some(2));
        assert_eq!(match_row(&home, &row(1, "genre", "Drama")), Some(0));
        assert_eq!(match_row(&home, &row(9, "genre", "Drama")), Some(3));
        assert_eq!(match_row(&home, &row(3, "topTen", "Comedy")), None);
    }

    #[test]
    fn concurrent_home_calls_share_one_fetch() {
        let t = Arc::new(fake(|p| {
            assert!(is_home(p));
            std::thread::sleep(Duration::from_millis(5));
            ok(home_graph(HOME1))
        }));
        for round in 1..=50u64 {
            // Drop the cache (as rule 2 does): the next home calls must fetch once together.
            t.cat.lock().home = None;
            let start = Arc::new(std::sync::Barrier::new(8));
            let hs: Vec<_> = (0..8)
                .map(|_| {
                    let (t, start) = (t.clone(), start.clone());
                    std::thread::spawn(move || {
                        start.wait();
                        t.cat.home(3, 2).unwrap().generation
                    })
                })
                .collect();
            let gens: Vec<u64> = hs.into_iter().map(|h| h.join().unwrap()).collect();
            assert_eq!(gens, vec![round; 8], "round {round}: generation goes up by 1");
            assert_eq!(t.posts() as u64, round, "round {round}: one home request");
        }
    }

    #[test]
    fn home_after_panic_in_fetch_does_not_hang() {
        let n = Arc::new(AtomicUsize::new(0));
        let t = Arc::new(fake(move |_| {
            if n.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("fake HTTP panic");
            }
            ok(home_graph(HOME1))
        }));
        let t1 = t.clone();
        assert!(std::thread::spawn(move || t1.cat.home(3, 2)).join().is_err(), "first fetch panics");
        assert!(!t.cat.lock().home_busy, "busy flag cleared by the guard");
        let (tx, rx) = std::sync::mpsc::channel();
        let t2 = t.clone();
        std::thread::spawn(move || tx.send(t2.cat.home(3, 2).map(|h| h.generation)).unwrap());
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).expect("home() hangs after a panic"), Ok(1));
        // A panic in the fill request (second busy section) is cleared the same way.
        let n = Arc::new(AtomicUsize::new(0));
        let t = Arc::new(fake(move |p| {
            if is_home(p) {
                return ok(home_graph(HOME1));
            }
            if n.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("fake HTTP panic in fill");
            }
            ok(row_graph(&first_list(p).unwrap(), 0, 2))
        }));
        t.cat.home(3, 2).unwrap();
        t.cat.invalidate_after_play(1);
        let t1 = t.clone();
        assert!(std::thread::spawn(move || t1.cat.home(3, 2)).join().is_err());
        let (tx, rx) = std::sync::mpsc::channel();
        let t2 = t.clone();
        std::thread::spawn(move || tx.send(t2.cat.home(3, 2).map(|h| h.rows[0].items.len())).unwrap());
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).expect("home() hangs after a fill panic"), Ok(2));
    }

    #[test]
    fn stale_answer_of_older_generation_keeps_newer_home() {
        let t = Arc::new(fake(|p| {
            if is_home(p) {
                return ok(home_graph(HOME1));
            }
            std::thread::sleep(Duration::from_millis(300));
            ok(json!({"lists": {}}))
        }));
        let h1 = t.cat.home(3, 2).unwrap();
        let t1 = t.clone();
        let id = h1.rows[1].id.clone();
        let slow = std::thread::spawn(move || t1.cat.row(&id, 0));
        std::thread::sleep(Duration::from_millis(100));
        // While the row request runs, the home is fetched again (generation 2).
        t.cat.lock().home = None;
        assert_eq!(t.cat.home(3, 2).unwrap().generation, 2);
        assert_eq!(slow.join().unwrap(), Err(CatalogError::StaleRow));
        let posts = t.posts();
        assert_eq!(posts, 3, "home, row, home");
        let h3 = t.cat.home(3, 2).unwrap();
        assert_eq!((h3.generation, t.posts()), (2, posts), "generation 2 home kept: no request");
    }

    #[test]
    fn page_from_overflow_gives_empty_page() {
        let t = fake(|p| if is_home(p) { ok(home_graph(HOME1)) } else { panic!("no request expected: {p:?}") });
        let h = t.cat.home(3, 2).unwrap();
        assert_eq!(t.cat.row(&h.rows[1].id, u32::MAX - 10), Ok(Page { items: Vec::new(), next: None }));
        assert_eq!(t.cat.episodes(22222221, u32::MAX), Ok(Page { items: Vec::new(), next: None }));
        assert_eq!(t.posts(), 1);
        // Last full page below the limit: no `next` past u32::MAX.
        let t = fake(|p| ok(row_graph("L-X", p[0][2]["from"].as_u64().unwrap() as usize, 45)));
        let from = u32::MAX - (PAGE - 1); // to = u32::MAX: a full page, but from + 45 overflows
        assert_eq!(t.cat.row(&RowId { generation: 0, list_id: "L-X".into() }, from).unwrap().next, None);
    }

    #[test]
    fn cache_ttl_with_clock() {
        let t = fake_gql(|_, _| gql_answer(&[]), |_| ok(json!({"videos": {"11111111": {"title": atom(json!("x"))}}})));
        t.cat.details(11111111).unwrap();
        t.advance(TTL_DETAILS - Duration::from_secs(1));
        t.cat.details(11111111).unwrap();
        assert_eq!(t.posts(), 1, "details cached for 60 min");
        t.advance(Duration::from_secs(1));
        t.cat.details(11111111).unwrap();
        assert_eq!(t.posts(), 2, "expired after 60 min");
        t.cat.search("abc", 0).unwrap();
        t.advance(TTL_SEARCH - Duration::from_secs(1));
        t.cat.search("abc", 0).unwrap();
        assert_eq!(t.posts(), 3, "search cached for 15 min");
        t.advance(Duration::from_secs(1));
        t.cat.search("abc", 0).unwrap();
        assert_eq!(t.posts(), 4);
        // After play: details of the title are read again.
        t.cat.invalidate_after_play(11111111);
        t.cat.details(11111111).unwrap();
        assert_eq!(t.posts(), 5);
    }

    #[test]
    fn invalidate_after_play_refills_continue_watching() {
        let t = fake(|p| if is_home(p) { ok(home_graph(HOME1)) } else { ok(row_graph(&first_list(p).unwrap(), 0, 2)) });
        let h = t.cat.home(3, 2).unwrap();
        t.cat.invalidate_after_play(2000);
        let h2 = t.cat.home(3, 2).unwrap();
        assert_eq!(h2.generation, h.generation, "same list ids stay valid");
        assert_eq!(h2.rows[0].items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["5000", "5001"]);
        assert_eq!(t.posts(), 2, "home + continueWatching refill");
    }

    /// The not-logged-in message names the login command of the service (Netflix unchanged).
    #[test]
    fn not_logged_in_message() {
        let e = CatalogError::NotLoggedIn(service::ServiceId::Netflix.name());
        assert_eq!(e.to_string(), "catalog: not logged in (run `omniplay login netflix`)");
    }

    #[test]
    fn errors_and_logs_leak_nothing() {
        let secret_body = format!(
            "{{\"status\":\"error\",\"message\":\"authURL={AUTH} NetflixId={COOKIE_VAL} SecureNetflixId={COOKIE_VAL}\"}}"
        );
        let answers: Vec<Result<(u16, String), String>> = vec![
            Ok((200, secret_body.clone())),
            Ok((200, format!("<html>NetflixId={COOKIE_VAL} {AUTH}</html>"))),
            Ok((500, String::new())),
            Ok((200, format!("{{\"value\":\"{AUTH}\"}}"))),
        ];
        for a in answers {
            let a2 = a.clone();
            let t = fake(move |_| a2.clone());
            let e = t.cat.details(1).unwrap_err();
            let text = format!("{e} {e:?} {}", t.logs.lock().unwrap().join("\n"));
            for s in [AUTH, COOKIE_VAL, "NetflixId", "QSECRET"] {
                assert!(!text.contains(s), "{s} in {text:?} for {a:?}");
            }
        }
        // Connection errors: retries are logged without values; image query strings are not printed.
        let t = fake(|_| Err("catalog request failed".into()));
        assert_eq!(t.cat.home(1, 1), Err(CatalogError::Network));
        let logs = t.logs.lock().unwrap().clone();
        assert_eq!(logs.len(), 5, "{logs:?}");
        assert_eq!(logs[0], "[catalog] pinot failed: no reactContext; using loco");
        let logs = &logs[1..];
        assert!(logs[0].contains("retry 1/3") && logs[2].contains("retry 3/3") && logs[3].contains("giving up"));
        assert_eq!(t.posts(), 4, "1 attempt + 3 retries");
        let text = logs.join("\n");
        assert!(!text.contains(AUTH) && !text.contains(COOKIE_VAL));
    }

    #[test]
    fn http_404_refreshes_site_once() {
        let n = Arc::new(AtomicUsize::new(0));
        let t = fake(move |_| match n.fetch_add(1, Ordering::SeqCst) {
            0 => Ok((404, String::new())),
            _ => ok(json!({"videos": {"1": {"title": atom(json!("x"))}}})),
        });
        assert_eq!(t.cat.details(1).unwrap().title, "x");
        assert_eq!((t.posts(), t.sites.load(Ordering::SeqCst)), (2, 1));
        assert_eq!(msl::read_site(&t.shared).build_identifier, "v2", "shared Site replaced");
        // 401 twice: one refresh, then the error.
        let t = fake(|_| Ok((401, String::new())));
        assert_eq!(t.cat.details(1), Err(CatalogError::Api("details: HTTP 401".into())));
        assert_eq!((t.posts(), t.sites.load(Ordering::SeqCst)), (2, 1));
    }

    // ---- local fake shakti over TCP ----

    fn read_request(s: &mut std::net::TcpStream) -> (String, String) {
        let mut buf = Vec::new();
        let mut b = [0u8; 1];
        while !buf.ends_with(b"\r\n\r\n") {
            if s.read(&mut b).unwrap() == 0 {
                break;
            }
            buf.push(b[0]);
        }
        let head = String::from_utf8_lossy(&buf).to_string();
        let len = head
            .lines()
            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
            .unwrap_or(0);
        let mut body = vec![0u8; len];
        s.read_exact(&mut body).unwrap();
        let line = head.lines().next().unwrap_or_default().to_string();
        (line, String::from_utf8_lossy(&body).to_string())
    }

    fn browse_html(api: &str) -> String {
        let ctx = json!({"models": {
            "userInfo": {"data": {"membershipStatus": "CURRENT_MEMBER", "authURL": AUTH, "userGuid": "GUID1"}},
            "services": {"data": {"memberapi": api}},
            "esnAccessor": {"data": {"esn": "NFCDCH-02-X"}},
            "serverDefs": {"data": {"BUILD_IDENTIFIER": "v2"}},
        }});
        format!("<html><script>netflix.reactContext = {ctx};</script></html>")
    }

    #[test]
    fn local_server_404_then_browse_then_200() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let api = format!("{base}/api");
        let api2 = api.clone();
        let server = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for i in 0..3 {
                let (mut s, _) = l.accept().unwrap();
                let (line, body) = read_request(&mut s);
                let (code, text) = match i {
                    0 => (404, "not here".to_string()),
                    1 => (200, browse_html(&api2)),
                    _ => (200, json!({"jsonGraph": {"videos": {"11111111": {"title": atom(json!("ok"))}}}}).to_string()),
                };
                write!(s, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).unwrap();
                seen.push((line.split(' ').take(2).collect::<Vec<_>>().join(" "), body.contains("authURL=")));
            }
            seen
        });
        let shared = msl::shared(site(&api, "v1"));
        let http = UreqHttp { agent: msl::http_agent(Duration::from_secs(5)), browse_url: format!("{base}/browse") };
        let logs = Arc::new(Mutex::new(Vec::new()));
        let l2 = logs.clone();
        let cat = Catalog::with_parts(
            cookies(),
            shared.clone(),
            Box::new(http),
            Arc::new(Instant::now),
            Arc::new(move |m| l2.lock().unwrap().push(m.to_string())),
            vec![Duration::from_millis(10); 3],
        );
        assert_eq!(cat.details(11111111).unwrap().title, "ok");
        let seen = server.join().unwrap();
        let q = format!("/api/pathEvaluator?{QUERY}");
        assert_eq!(
            seen,
            vec![(format!("POST {q}"), true), ("GET /browse".to_string(), false), (format!("POST {q}"), true)]
        );
        assert_eq!(msl::read_site(&shared).build_identifier, "v2");
        assert_eq!(logs.lock().unwrap().clone(), vec!["[catalog] details: HTTP 404, reading /browse again".to_string()]);
    }

    #[test]
    fn local_server_connection_errors_give_network() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}/api", l.local_addr().unwrap());
        let accepts = Arc::new(AtomicUsize::new(0));
        let a = accepts.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                a.fetch_add(1, Ordering::SeqCst);
                drop(s); // close without an answer
            }
        });
        let http = UreqHttp { agent: msl::http_agent(Duration::from_secs(2)), browse_url: "http://127.0.0.1:9/browse".into() };
        let logs = Arc::new(Mutex::new(Vec::new()));
        let l2 = logs.clone();
        let cat = Catalog::with_parts(
            cookies(),
            msl::shared(site(&api, "v1")),
            Box::new(http),
            Arc::new(Instant::now),
            Arc::new(move |m| l2.lock().unwrap().push(m.to_string())),
            vec![Duration::from_millis(20), Duration::from_millis(40), Duration::from_millis(80)],
        );
        let t0 = Instant::now();
        assert_eq!(cat.details(1), Err(CatalogError::Network));
        let dt = t0.elapsed();
        assert_eq!(accepts.load(Ordering::SeqCst), 4, "1 attempt + 3 retries");
        // The home: `/browse` (the Pinot page) is not reachable either: Network, no `loco`.
        assert_eq!(cat.home(1, 1), Err(CatalogError::Network));
        assert_eq!(accepts.load(Ordering::SeqCst), 4, "no loco request after a /browse connection error");
        assert!(dt >= Duration::from_millis(140), "waits 20+40+80 ms: {dt:?}");
        let logs = logs.lock().unwrap().clone();
        eprintln!("{logs:#?}");
        assert_eq!(logs.iter().filter(|l| l.contains("details:") && l.contains("retry")).count(), 3);
        assert_eq!(logs.iter().filter(|l| l.contains("home page:") && l.contains("retry")).count(), 3);
    }

    /// Child half of `inject_check_window`: runs only in a child process started with
    /// `INJECT_CHILD` set, because `netinject::init` sets a process-wide `OnceLock`.
    const INJECT_CHILD: &str = "NFVIEW_TEST_INJECT_CHILD";

    #[test]
    fn inject_child() {
        let Ok(expect) = std::env::var(INJECT_CHILD) else { return };
        netinject::init();
        let t = fake(|_| Err("catalog request failed".into()));
        let r = t.cat.home(1, 1);
        let logs = t.logs.lock().unwrap().clone();
        match expect.as_str() {
            "err" => {
                assert_eq!(inject_check(), Err("injected network error (catalog)".into()));
                // Same path as a real network error: 1 attempt + 3 retries, then Network.
                assert_eq!(r, Err(CatalogError::Network));
                assert_eq!(t.posts(), 0, "injected errors send no request");
                assert_eq!(logs.len(), 4, "{logs:?}");
                assert!(logs.iter().all(|l| l.contains("injected network error (catalog)")), "{logs:?}");
                assert!(logs[0].contains("retry 1/3") && logs[3].contains("giving up"), "{logs:?}");
            }
            "ok" => {
                assert_eq!(inject_check(), Ok(()));
                assert_eq!(t.posts(), 4, "requests go to the transport");
                assert!(!logs.iter().any(|l| l.contains("injected")), "{logs:?}");
            }
            x => panic!("bad {INJECT_CHILD}={x}"),
        }
        println!("inject_child {expect} done");
    }

    #[test]
    fn inject_check_window() {
        let exe = std::env::current_exe().unwrap();
        for (spec, expect) in [("0:30:catalog", "err"), ("0:30", "err"), ("0:30:media", "ok"), ("0:30:msl", "ok"), ("100:30:catalog", "ok"), ("", "ok")] {
            let out = std::process::Command::new(&exe)
                .args(["--exact", "catalog::tests::inject_child", "--nocapture", "--test-threads=1"])
                .env(netinject::ENV, spec)
                .env(INJECT_CHILD, expect)
                .output()
                .unwrap();
            let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success(), "{spec:?}: {text}");
            assert!(text.contains(&format!("inject_child {expect} done")), "{spec:?}: child test did not run: {text}");
        }
        // Without init() in this process, check never fails.
        assert_eq!(inject_check(), Ok(()));
    }

    // ---- profiles (P1) ----

    const PRF: [&str; 3] = ["FAKEPRF-AAAA-0001", "FAKEPRF-BBBB-0002", "FAKEPRF-CCCC-0003"];
    /// The fake PIN of `PRF[2]`, and a wrong one.
    const PIN: &str = "97531";
    const BAD_PIN: &str = "13579";

    fn fixture(name: &str) -> String {
        match name {
            "list" => include_str!("../tests/fixtures/profiles/list.json"),
            "switch_ok" => include_str!("../tests/fixtures/profiles/switch_ok.json"),
            "switch_error" => include_str!("../tests/fixtures/profiles/switch_error.json"),
            "pin_ok" => include_str!("../tests/fixtures/profiles/pin_ok.json"),
            "pin_bad" => include_str!("../tests/fixtures/profiles/pin_bad.json"),
            _ => unreachable!(),
        }
        .to_string()
    }

    #[derive(Clone, Debug)]
    struct Req {
        method: &'static str,
        url: String,
        headers: Vec<(String, String)>,
        body: String,
    }

    impl Req {
        fn header(&self, k: &str) -> Option<&str> {
            self.headers.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
        }
        fn guid(&self) -> &str {
            self.header("x-netflix.request.client.user.guid").unwrap()
        }
    }

    /// Fake server with a web session: the switch changes its current profile, `/browse` reports it
    /// (with a new `authURL` per profile). `pin_answer` overrides the PIN check answer.
    struct PFake {
        current: Arc<Mutex<String>>,
        reqs: Arc<Mutex<Vec<Req>>>,
        sites: Arc<AtomicUsize>,
        pin_answer: Arc<Mutex<Option<(u16, String)>>>,
        /// `/browse` reads that fail (connection error) before the next good one.
        site_fails: Arc<AtomicUsize>,
        /// pathEvaluator requests that answer HTTP 401 before the next good one.
        path_401: Arc<AtomicUsize>,
        hold_post: Hold,
        hold_site: Hold,
    }

    /// One-shot hold of the next request: it sends on the first channel when it arrives, then
    /// waits for one message on the second before it answers.
    type Hold = Arc<Mutex<Option<(Sender<()>, Receiver<()>)>>>;

    fn wait_hold(h: &Hold) {
        let held = h.lock().unwrap().take();
        if let Some((entered, release)) = held {
            entered.send(()).unwrap();
            release.recv().unwrap();
        }
    }

    /// Arm `h`: (request arrived, let it answer).
    fn arm(h: &Hold) -> (Receiver<()>, Sender<()>) {
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        *h.lock().unwrap() = Some((entered_tx, release_rx));
        (entered_rx, release_tx)
    }

    /// Take one from a fault counter; true when there was one.
    fn take_fault(n: &AtomicUsize) -> bool {
        let mut v = n.load(Ordering::SeqCst);
        while v > 0 {
            match n.compare_exchange(v, v - 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return true,
                Err(now) => v = now,
            }
        }
        false
    }

    fn auth_of(guid: &str) -> String {
        format!("{AUTH}-{}", PRF.iter().position(|p| *p == guid).unwrap())
    }

    impl Http for PFake {
        fn post(&self, url: &str, headers: &[(&str, String)], body: &str) -> Result<(u16, String), String> {
            self.reqs.lock().unwrap().push(Req {
                method: "POST",
                url: url.into(),
                headers: headers.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
                body: body.into(),
            });
            if url == PROFILE_LOCK_URL {
                if let Some(a) = self.pin_answer.lock().unwrap().clone() {
                    return Ok(a);
                }
                let v: Value = serde_json::from_str(body).unwrap();
                let ok = v["pin"] == PIN && v["guid"] == PRF[2];
                return Ok((200, fixture(if ok { "pin_ok" } else { "pin_bad" })));
            }
            assert!(url.ends_with(&format!("/pathEvaluator?{QUERY}")), "{url}");
            wait_hold(&self.hold_post);
            if take_fault(&self.path_401) {
                return Ok((401, String::new()));
            }
            let paths: Vec<Value> = body
                .split('&')
                .filter_map(|kv| kv.strip_prefix("path="))
                .map(|p| serde_json::from_str(&form_decode(p)).unwrap())
                .collect();
            if paths[0][0] == "profilesList" {
                return Ok((200, fixture("list")));
            }
            if is_home(&paths) {
                return ok(home_graph(HOME1));
            }
            if paths[0][0] == "videos" {
                return ok(json!({"videos": {"1001": {"title": atom(json!("x"))}}}));
            }
            let list = first_list(&paths).unwrap();
            ok(row_graph(&list, 0, 3))
        }
        fn get(&self, url: &str, headers: &[(&str, String)]) -> Result<(u16, String), String> {
            self.reqs.lock().unwrap().push(Req {
                method: "GET",
                url: url.into(),
                headers: headers.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
                body: String::new(),
            });
            let q = url.strip_prefix(&format!("{PROFILE_SWITCH_URL}?")).expect("switch URL");
            let guid = q.split('&').find_map(|kv| kv.strip_prefix("switchProfileGuid=")).unwrap();
            if PRF.contains(&guid) {
                *self.current.lock().unwrap() = guid.to_string();
                Ok((200, fixture("switch_ok")))
            } else {
                Ok((200, fixture("switch_error")))
            }
        }
        fn fetch_site(&self, _: &Cookies) -> Result<Site, SiteError> {
            self.sites.fetch_add(1, Ordering::SeqCst);
            // The session's profile when the request is sent: a held answer is of that profile.
            let cur = self.current.lock().unwrap().clone();
            wait_hold(&self.hold_site);
            if take_fault(&self.site_fails) {
                return Err(SiteError::Network("site request failed".into()));
            }
            let mut s = site("https://example.invalid/api", "v1");
            s.auth_url = auth_of(&cur);
            s.profile_guid = cur;
            Ok(s)
        }
        fn browse(&self, _: &Cookies) -> Result<(u16, String), String> {
            Ok((200, String::new()))
        }
    }

    struct P {
        cat: Catalog,
        reqs: Arc<Mutex<Vec<Req>>>,
        sites: Arc<AtomicUsize>,
        logs: Arc<Mutex<Vec<String>>>,
        shared: Arc<RwLock<Site>>,
        pin_answer: Arc<Mutex<Option<(u16, String)>>>,
        site_fails: Arc<AtomicUsize>,
        path_401: Arc<AtomicUsize>,
        hold_post: Hold,
        hold_site: Hold,
    }

    impl P {
        fn reqs(&self) -> Vec<Req> {
            self.reqs.lock().unwrap().clone()
        }
        fn guid(&self) -> String {
            msl::read_site(&self.shared).profile_guid.clone()
        }
    }

    fn pfake() -> P {
        let current = Arc::new(Mutex::new(PRF[0].to_string()));
        let reqs = Arc::new(Mutex::new(Vec::new()));
        let sites = Arc::new(AtomicUsize::new(0));
        let logs = Arc::new(Mutex::new(Vec::new()));
        let pin_answer = Arc::new(Mutex::new(None));
        let mut s = site("https://example.invalid/api", "v1");
        s.profile_guid = PRF[0].into();
        s.auth_url = auth_of(PRF[0]);
        let shared = msl::shared(s);
        let site_fails = Arc::new(AtomicUsize::new(0));
        let path_401 = Arc::new(AtomicUsize::new(0));
        let hold_post: Hold = Arc::default();
        let hold_site: Hold = Arc::default();
        let http = PFake {
            current,
            reqs: reqs.clone(),
            sites: sites.clone(),
            pin_answer: pin_answer.clone(),
            site_fails: site_fails.clone(),
            path_401: path_401.clone(),
            hold_post: hold_post.clone(),
            hold_site: hold_site.clone(),
        };
        let l = logs.clone();
        let cat = Catalog::with_parts(
            cookies(),
            shared.clone(),
            Box::new(http),
            Arc::new(Instant::now),
            Arc::new(move |m| l.lock().unwrap().push(m.to_string())),
            vec![Duration::from_millis(1); 3],
        );
        P { cat, reqs, sites, logs, shared, pin_answer, site_fails, path_401, hold_post, hold_site }
    }

    fn secret(s: &str) -> Option<Secret> {
        Some(Secret::new(s.to_string()))
    }

    #[test]
    fn profiles_list_matches_fixture() {
        let t = pfake();
        let list = t.cat.profiles().unwrap();
        let want = vec![
            Profile {
                id: PRF[0].into(),
                name: "Fake & Owner".into(),
                kids: false,
                pin: false,
                avatar: Some("https://example.invalid/avatar/1.png".into()),
            },
            Profile {
                id: PRF[1].into(),
                name: "Fake Kids 兒童".into(),
                kids: true,
                pin: false,
                avatar: Some("https://example.invalid/avatar/2.png".into()),
            },
            Profile { id: PRF[2].into(), name: "Fake <Locked>".into(), kids: false, pin: true, avatar: None },
        ];
        assert_eq!(list, want);
        // Through the Source trait too.
        assert_eq!(service::Source::profiles(&t.cat).unwrap(), want);
        // Two requests: the length, then the range 0..length-1 (not a fixed 0..5).
        let r = t.reqs();
        assert_eq!(r.len(), 4);
        let paths = |b: &str| -> Vec<Value> {
            b.split('&').filter_map(|kv| kv.strip_prefix("path=")).map(|p| serde_json::from_str(&form_decode(p)).unwrap()).collect()
        };
        assert_eq!(paths(&r[0].body), vec![json!(["profilesList", "summary"]), json!(["profilesList", "current", "summary"])]);
        assert_eq!(
            paths(&r[1].body),
            vec![
                json!(["profilesList", {"from": 0, "to": 2}, "summary"]),
                json!(["profilesList", {"from": 0, "to": 2}, "avatar", "images", "byWidth", 320])
            ]
        );
        assert!(r.iter().all(|q| q.guid() == PRF[0]));
    }

    #[test]
    fn profiles_empty_or_bad_list_is_error() {
        let t = fake(|_| ok(json!({"profilesList": {"summary": atom(json!({"length": 0}))}})));
        assert_eq!(t.cat.profiles(), Err(CatalogError::Parse("profiles: empty list".into())));
        let t = fake(|_| ok(json!({})));
        assert_eq!(t.cat.profiles(), Err(CatalogError::Parse("profiles: no list length".into())));
    }

    #[test]
    fn switch_without_pin_then_all_requests_use_new_profile() {
        let t = pfake();
        t.cat.profiles().unwrap();
        // Data of profile A is cached before the switch.
        let home_a = t.cat.home(3, 2).unwrap();
        let cw_a = t.cat.continue_watching().unwrap().unwrap();
        let before = t.reqs().len();
        t.cat.switch_profile(PRF[1], None).unwrap();
        let r = t.reqs();
        let sw = &r[before];
        assert_eq!(r.len(), before + 1, "only the switch request (no PIN check)");
        assert_eq!(sw.method, "GET");
        assert!(sw.url.starts_with(&format!("{PROFILE_SWITCH_URL}?switchProfileGuid={}&_=", PRF[1])), "{}", sw.url);
        assert!(sw.url.ends_with(&format!("&authURL={}", form_encode(&auth_of(PRF[0])))));
        assert_eq!(sw.guid(), PRF[0], "the guid header is the profile before the switch");
        assert_eq!(sw.header("x-netflix.nq.stack"), Some("prod"));
        assert_eq!(sw.header("Accept"), Some("*/*"));
        assert_eq!(sw.header("Cookie"), Some(cookies().header().as_str()));
        assert_eq!(t.sites.load(Ordering::SeqCst), 1, "/browse read again after the switch");
        // Shared Site (also read by Msl for manifest, license and events) has the new profile and authURL.
        assert_eq!(t.guid(), PRF[1]);
        assert_eq!(msl::read_site(&t.shared).auth_url, auth_of(PRF[1]));
        // Old rows are stale; home, continue watching and list rows are fetched again for B.
        assert_eq!(t.cat.row(&cw_a.id, 0), Err(CatalogError::StaleRow));
        let home_b = t.cat.home(3, 2).unwrap();
        assert!(home_b.generation > home_a.generation);
        let cw_b = t.cat.continue_watching().unwrap().unwrap();
        let list = home_b.rows.iter().find(|r| r.context == "popularTitles").unwrap();
        t.cat.row(&list.id, 0).unwrap();
        assert_eq!(t.cat.details(1001).unwrap().title, "x");
        let after: Vec<Req> = t.reqs().into_iter().skip(before + 1).collect();
        assert!(after.len() >= 4, "{}", after.len());
        for q in &after {
            assert_eq!(q.guid(), PRF[1], "{}", q.url);
            assert!(q.body.ends_with(&format!("authURL={}", form_encode(&auth_of(PRF[1])))));
            assert_eq!(q.header("Cookie"), Some(cookies().header().as_str()), "same web session as Msl");
        }
        assert_eq!(cw_b.context, "continueWatching");
        // Through the Source trait: back to A.
        service::Source::switch_profile(&t.cat, PRF[0], None).unwrap();
        assert_eq!(t.guid(), PRF[0]);
    }

    /// Cached data of profile A, as an old `RowId` and a details entry.
    fn cache_a(t: &P) -> RowId {
        t.cat.details(1001).unwrap();
        let cw = t.cat.continue_watching().unwrap().unwrap();
        assert_eq!(t.cat.lock().details.len(), 1);
        cw.id
    }

    fn assert_cache_dropped(t: &P, old: &RowId) {
        assert_eq!(t.cat.row(old, 0), Err(CatalogError::StaleRow));
        let st = t.cat.lock();
        assert!(st.details.is_empty() && st.home.is_none() && st.rows.is_empty());
    }

    /// F1: the switch request succeeded, the /browse read after it failed. The session is on B,
    /// so the cache of A is dropped although `switch_profile` returns an error.
    #[test]
    fn switch_then_browse_fails_still_drops_cache() {
        let t = pfake();
        let old = cache_a(&t);
        t.site_fails.store(1, Ordering::SeqCst);
        assert_eq!(t.cat.switch_profile(PRF[1], None), Err(ProfileError::Failed(CatalogError::Network)));
        assert_eq!(t.guid(), PRF[0], "Site not re-read");
        assert_cache_dropped(&t, &old);
        // Again: the switch goes through this time.
        t.cat.switch_profile(PRF[1], None).unwrap();
        assert_eq!(t.guid(), PRF[1]);
    }

    /// Case 2 of the review: after the failed switch above, an HTTP 401 re-reads /browse, so the
    /// `Site` shows B. Switching to B again sends no request and still drops the cache.
    #[test]
    fn switch_to_profile_already_in_site_drops_cache() {
        let t = pfake();
        t.site_fails.store(1, Ordering::SeqCst);
        assert!(t.cat.switch_profile(PRF[1], None).is_err());
        // A 401 on a catalog request: /browse again, the Site now shows B.
        t.path_401.store(1, Ordering::SeqCst);
        let old = cache_a(&t);
        assert_eq!(t.guid(), PRF[1]);
        let before = t.reqs().len();
        t.cat.switch_profile(PRF[1], None).unwrap();
        assert_eq!(t.reqs().len(), before, "no request");
        assert_cache_dropped(&t, &old);
    }

    #[test]
    fn switch_to_current_profile_sends_nothing() {
        let t = pfake();
        t.cat.switch_profile(PRF[0], secret(PIN)).unwrap();
        assert!(t.reqs().is_empty());
        assert_eq!(t.sites.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn switch_with_pin_right_and_wrong() {
        let t = pfake();
        t.cat.profiles().unwrap();
        let n0 = t.reqs().len();
        // Wrong PIN: WrongPin, no switch request, still A.
        assert_eq!(t.cat.switch_profile(PRF[2], secret(BAD_PIN)), Err(ProfileError::WrongPin));
        let r = t.reqs();
        assert_eq!(r.len(), n0 + 1);
        assert_eq!(r[n0].url, PROFILE_LOCK_URL);
        assert_eq!(t.guid(), PRF[0]);
        // Right PIN: the check, then the switch.
        t.cat.switch_profile(PRF[2], secret(PIN)).unwrap();
        let r = t.reqs();
        assert_eq!(r.len(), n0 + 3);
        let lock = &r[n0 + 1];
        assert_eq!((lock.method, lock.url.as_str()), ("POST", PROFILE_LOCK_URL));
        assert_eq!(lock.header("Content-Type"), Some("application/json"));
        assert_eq!(lock.header("Accept"), Some("application/json, text/javascript, */*"));
        assert_eq!(lock.guid(), PRF[0]);
        assert!(!lock.body.contains(' '), "no spaces in the JSON body");
        let v: Value = serde_json::from_str(&lock.body).unwrap();
        assert_eq!(v, json!({"pin": PIN, "action": "verify", "guid": PRF[2], "authURL": auth_of(PRF[0])}));
        assert_eq!(r[n0 + 2].method, "GET");
        assert_eq!(t.guid(), PRF[2]);
    }

    #[test]
    fn pin_check_answers() {
        let cases = [
            ((401, ""), Err(ProfileError::WrongPin)),
            ((200, r#"{"success":false,"message":"x"}"#), Err(ProfileError::WrongPin)),
            ((200, r#"{"status":"error","message":"x"}"#), Err(ProfileError::Failed(CatalogError::Api("profile PIN: the service returned an error".into())))),
            ((500, ""), Err(ProfileError::Failed(CatalogError::Api("profile PIN: HTTP 500".into())))),
            ((200, "<html>"), Err(ProfileError::Failed(CatalogError::Parse("profile PIN: response is not JSON".into())))),
        ];
        for ((code, body), want) in cases {
            let t = pfake();
            *t.pin_answer.lock().unwrap() = Some((code, body.into()));
            assert_eq!(t.cat.switch_profile(PRF[2], secret(PIN)), want, "{code} {body}");
            assert_eq!(t.guid(), PRF[0], "not switched");
            assert!(t.reqs().iter().all(|q| q.method == "POST"), "no switch request");
        }
    }

    #[test]
    fn switch_refused_is_other_error() {
        let t = pfake();
        let e = t.cat.switch_profile("FAKEPRF-GONE-9999", None).unwrap_err();
        assert_eq!(e, ProfileError::Failed(CatalogError::Api("profile switch: the service refused the profile".into())));
        assert!(!e.to_string().contains("FAKEPRF"));
        assert_eq!(t.guid(), PRF[0]);
        assert_eq!(t.sites.load(Ordering::SeqCst), 0);
        assert!(t.cat.switch_profile("", None).is_err());
    }

    #[test]
    fn fetch_started_before_switch_is_not_cached() {
        let t = pfake();
        let epoch = t.cat.lock().profile_epoch;
        t.cat.switch_profile(PRF[1], None).unwrap();
        let d = Details {
            id: "1".into(),
            kind: Kind::Movie,
            title: "old".into(),
            synopsis: String::new(),
            year: None,
            maturity: None,
            runtime_s: None,
            season_count: None,
            episode_count: None,
            bookmark_s: None,
            credits_offset_s: None,
            intro_s: None,
            request_id: None,
            track_id: None,
            backdrop: None,
            current_episode: None,
            trailer_id: None,
        };
        t.cat.store(epoch, |st, at| {
            st.details.insert(1, Cached { at, value: d.clone() });
        });
        assert!(t.cat.lock().details.is_empty());
        let now = t.cat.lock().profile_epoch;
        t.cat.store(now, |st, at| {
            st.details.insert(1, Cached { at, value: d });
        });
        assert_eq!(t.cat.lock().details.len(), 1);
    }

    /// Run `fetch` on another thread, held in its pathEvaluator request; switch to B meanwhile,
    /// then let the request answer (data of A, epoch and generation of before the switch).
    fn fetch_across_switch<R: Send>(t: &P, fetch: impl FnOnce() -> R + Send) -> R {
        let (entered, release) = arm(&t.hold_post);
        std::thread::scope(|s| {
            let h = s.spawn(fetch);
            entered.recv().unwrap();
            t.cat.switch_profile(PRF[1], None).unwrap();
            release.send(()).unwrap();
            h.join().unwrap()
        })
    }

    /// Switch to B on another thread, held in its `/browse` read (after the first cache drop);
    /// run `fetch` in that window (new epoch, old `Site`), then let `/browse` answer.
    fn fetch_in_switch_window<R>(t: &P, fetch: impl FnOnce() -> R) -> (R, Result<(), ProfileError>) {
        let (entered, release) = arm(&t.hold_site);
        std::thread::scope(|s| {
            let h = s.spawn(|| t.cat.switch_profile(PRF[1], None));
            entered.recv().unwrap();
            let r = fetch();
            release.send(()).unwrap();
            (r, h.join().unwrap())
        })
    }

    /// POST requests after index `n` all use profile B (guid and authURL).
    fn assert_posts_for_b(t: &P, n: usize) {
        let after: Vec<Req> = t.reqs().into_iter().skip(n).filter(|q| q.method == "POST").collect();
        assert!(!after.is_empty());
        for q in &after {
            assert_eq!(q.guid(), PRF[1], "{}", q.url);
            assert!(q.body.ends_with(&format!("authURL={}", form_encode(&auth_of(PRF[1])))));
        }
    }

    #[test]
    fn details_started_before_switch_not_cached() {
        let t = pfake();
        assert_eq!(fetch_across_switch(&t, || t.cat.details(1001)).unwrap().title, "x");
        assert!(t.cat.lock().details.is_empty());
        let n = t.reqs().len();
        t.cat.details(1001).unwrap();
        assert_posts_for_b(&t, n);
    }

    #[test]
    fn row_started_before_switch_not_cached() {
        let t = pfake();
        let id = t.cat.home(3, 2).unwrap().rows[0].id.clone();
        assert!(fetch_across_switch(&t, || t.cat.row(&id, 0)).is_ok());
        assert!(t.cat.lock().rows.is_empty());
        assert_eq!(t.cat.row(&id, 0), Err(CatalogError::StaleRow));
    }

    #[test]
    fn home_started_before_switch_fetched_again() {
        let t = pfake();
        let h = fetch_across_switch(&t, || t.cat.home(3, 2)).unwrap();
        let r = t.reqs();
        let posts: Vec<&Req> = r.iter().filter(|q| q.method == "POST").collect();
        assert_eq!(posts.len(), 2, "the answer of A is dropped, home fetched again");
        assert_eq!(posts[0].guid(), PRF[0]);
        assert_eq!(posts[1].guid(), PRF[1]);
        let st = t.cat.lock();
        assert_eq!(st.home.as_ref().map(|c| c.generation), Some(h.generation));
        assert_eq!(h.generation, st.generation);
    }

    /// #205 review: a switch (new `profile_epoch` and `profile_guid`) while the home request of
    /// the catalog cache waits: no `home.json` for either profile. The next home, with no switch
    /// during it, is written to the new profile's directory.
    #[test]
    fn home_across_switch_writes_no_cache() {
        let base = std::env::temp_dir().join(format!("omniplay-m5-nswitch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let file = |id: &str| cache_dir(&base, ServiceId::Netflix, id).join(crate::catalog_cache::FILE);
        let mut t = pfake();
        t.cat.cache_base = Some(base.clone());
        let h = fetch_across_switch(&t, || service::Source::home(&t.cat, 3, 2)).unwrap();
        assert!(!h.rows.is_empty());
        assert_eq!(t.guid(), PRF[1]);
        assert!(!file(PRF[0]).exists(), "profile before: no cache");
        assert!(!file(PRF[1]).exists(), "profile after: no cache");
        assert!(!base.exists());
        service::Source::home(&t.cat, 3, 2).unwrap();
        assert!(file(PRF[1]).exists());
        assert!(!file(PRF[0]).exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// #205 review 2: a home in the switch window (after the switch request, before the new
    /// `Site`: new epoch, old guid and `authURL`): no `home.json` for either profile. The next
    /// home is written to the new profile.
    #[test]
    fn home_in_switch_window_writes_no_cache() {
        let base = std::env::temp_dir().join(format!("omniplay-m5-nwindow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let file = |id: &str| cache_dir(&base, ServiceId::Netflix, id).join(crate::catalog_cache::FILE);
        let mut t = pfake();
        t.cat.cache_base = Some(base.clone());
        let (h, sw) = fetch_in_switch_window(&t, || service::Source::home(&t.cat, 3, 2));
        assert!(h.is_ok());
        assert_eq!(sw, Ok(()));
        assert_eq!(t.guid(), PRF[1]);
        assert!(!file(PRF[0]).exists(), "profile before: no cache");
        assert!(!file(PRF[1]).exists(), "profile after: no cache");
        assert!(!base.exists());
        service::Source::home(&t.cat, 3, 2).unwrap();
        assert!(file(PRF[1]).exists());
        assert!(!file(PRF[0]).exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// #205 review 2: the `/browse` read of a switch fails: the `Site` stays of the profile
    /// before, so no home goes to the disk cache until a new `Site` is read (here the next
    /// switch, which works).
    #[test]
    fn no_cache_after_failed_site_read() {
        let base = std::env::temp_dir().join(format!("omniplay-m5-nsitefail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let file = |id: &str| cache_dir(&base, ServiceId::Netflix, id).join(crate::catalog_cache::FILE);
        let mut t = pfake();
        t.cat.cache_base = Some(base.clone());
        t.site_fails.store(1, Ordering::SeqCst);
        assert!(t.cat.switch_profile(PRF[1], None).is_err());
        assert_eq!(t.guid(), PRF[0], "the old Site stays");
        let _ = service::Source::home(&t.cat, 3, 2);
        let _ = service::Source::home(&t.cat, 3, 2);
        assert!(!base.exists(), "stale Site: nothing written");
        assert_eq!(t.cat.switch_profile(PRF[1], None), Ok(()));
        service::Source::home(&t.cat, 3, 2).unwrap();
        assert!(file(PRF[1]).exists());
        assert!(!file(PRF[0]).exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// #205 review 3, case 1: a catalog request gets HTTP 401, its `/browse` read (sent before
    /// the switch request, so of profile A) answers after the first clear of a switch to B. The
    /// answer is dropped: the `Site` stays as it was and `site_stale` stays set, so a home in the
    /// rest of the switch window writes no cache. After the switch: `Site` B, no `home.json` of
    /// A or B; the next home is written to B.
    #[test]
    fn old_site_read_in_switch_window_dropped() {
        let base = std::env::temp_dir().join(format!("omniplay-m5-nsite1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let file = |id: &str| cache_dir(&base, ServiceId::Netflix, id).join(crate::catalog_cache::FILE);
        let mut t = pfake();
        t.cat.cache_base = Some(base.clone());
        t.path_401.store(1, Ordering::SeqCst);
        let (old_in, old_go) = arm(&t.hold_site);
        std::thread::scope(|s| {
            let old = s.spawn(|| service::Source::home(&t.cat, 3, 2));
            old_in.recv().unwrap();
            let (sw_in, sw_go) = arm(&t.hold_site);
            let sw = s.spawn(|| t.cat.switch_profile(PRF[1], None));
            sw_in.recv().unwrap();
            // The old /browse answers inside the switch window (after the first clear).
            old_go.send(()).unwrap();
            assert!(old.join().unwrap().is_ok());
            assert_eq!(t.guid(), PRF[0], "the switch's own Site is not there yet");
            assert!(t.cat.lock().site_stale, "the dropped answer keeps site_stale");
            // A home in the rest of the window: new epoch, old Site: not written.
            assert!(service::Source::home(&t.cat, 3, 2).is_ok());
            sw_go.send(()).unwrap();
            assert_eq!(sw.join().unwrap(), Ok(()));
        });
        assert_eq!(t.guid(), PRF[1]);
        assert!(!t.cat.lock().site_stale);
        assert!(!file(PRF[0]).exists(), "profile before: no cache");
        assert!(!file(PRF[1]).exists(), "profile after: no cache");
        assert!(t.logs.lock().unwrap().iter().any(|l| l == "[catalog] service=netflix site dropped: profile changed"));
        service::Source::home(&t.cat, 3, 2).unwrap();
        assert!(file(PRF[1]).exists());
        assert!(!file(PRF[0]).exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// #205 review 3, case 2: the old `/browse` read (of A) answers after the switch to B is
    /// done. It does not put the `Site` of A back: the `Site` stays B, and the next home is
    /// written to B.
    #[test]
    fn old_site_read_after_switch_dropped() {
        let base = std::env::temp_dir().join(format!("omniplay-m5-nsite2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let file = |id: &str| cache_dir(&base, ServiceId::Netflix, id).join(crate::catalog_cache::FILE);
        let mut t = pfake();
        t.cat.cache_base = Some(base.clone());
        t.path_401.store(1, Ordering::SeqCst);
        let (old_in, old_go) = arm(&t.hold_site);
        std::thread::scope(|s| {
            let old = s.spawn(|| service::Source::home(&t.cat, 3, 2));
            old_in.recv().unwrap();
            assert_eq!(t.cat.switch_profile(PRF[1], None), Ok(()));
            assert_eq!(t.guid(), PRF[1]);
            old_go.send(()).unwrap();
            assert!(old.join().unwrap().is_ok());
        });
        assert_eq!(t.guid(), PRF[1], "the old answer does not put the Site of A back");
        assert!(!t.cat.lock().site_stale);
        assert!(!file(PRF[0]).exists());
        service::Source::home(&t.cat, 3, 2).unwrap();
        assert!(file(PRF[1]).exists());
        assert!(!file(PRF[0]).exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn details_in_switch_window_not_cached() {
        let t = pfake();
        let (stored, sw) = fetch_in_switch_window(&t, || {
            t.cat.details(1001).unwrap();
            t.cat.lock().details.len()
        });
        assert_eq!(sw, Ok(()));
        assert_eq!(stored, 1, "stored in the window (epoch after the first drop)");
        let r = t.reqs();
        let window = r.iter().find(|q| q.method == "POST").unwrap();
        assert_eq!(window.guid(), PRF[0], "the window fetch used the old Site");
        assert!(t.cat.lock().details.is_empty(), "dropped after the new Site");
        let n = t.reqs().len();
        t.cat.details(1001).unwrap();
        assert_posts_for_b(&t, n);
    }

    #[test]
    fn home_in_switch_window_not_cached() {
        let t = pfake();
        let (h, sw) = fetch_in_switch_window(&t, || t.cat.home(3, 2).unwrap());
        assert_eq!(sw, Ok(()));
        assert!(t.cat.lock().home.is_none());
        let n = t.reqs().len();
        let h2 = t.cat.home(3, 2).unwrap();
        assert!(h2.generation > h.generation);
        assert_posts_for_b(&t, n);
    }

    #[test]
    fn row_in_switch_window_not_cached() {
        let t = pfake();
        let (id, sw) = fetch_in_switch_window(&t, || {
            let id = t.cat.home(3, 2).unwrap().rows[0].id.clone();
            t.cat.row(&id, 0).unwrap();
            assert_eq!(t.cat.lock().rows.len(), 1);
            id
        });
        assert_eq!(sw, Ok(()));
        assert!(t.cat.lock().rows.is_empty());
        assert_eq!(t.cat.row(&id, 0), Err(CatalogError::StaleRow));
    }

    #[test]
    fn catalog_cache_dir_per_profile_hashed() {
        let base = Path::new("/cache/omniplay/catalog");
        let a = cache_dir(base, ServiceId::Netflix, PRF[0]);
        let b = cache_dir(base, ServiceId::Netflix, PRF[1]);
        assert_ne!(a, b);
        for (p, id) in [(&a, PRF[0]), (&b, PRF[1])] {
            let s = p.to_str().unwrap();
            assert!(!s.contains(id) && !s.contains("FAKEPRF"), "{s}");
            let h = p.file_name().unwrap().to_str().unwrap();
            assert_eq!(h.len(), 16);
            assert!(h.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            assert_eq!(p.parent().unwrap(), base.join("netflix"));
        }
        // SHA-256("abc") = ba7816bf8f01cfea...
        assert_eq!(profile_hash("abc"), "ba7816bf8f01cfea");
        // The catalog's own directory follows the switch.
        let t = pfake();
        let before = t.cat.cache_dir();
        t.cat.switch_profile(PRF[1], None).unwrap();
        let after = t.cat.cache_dir();
        assert_ne!(before, after);
        assert_eq!(after.file_name(), b.file_name());
        assert!(after.ends_with(Path::new("omniplay/catalog/netflix").join(b.file_name().unwrap())));
    }

    #[test]
    fn decode_html_entities() {
        for (i, o) in [
            ("Tom &amp; Jerry", "Tom & Jerry"),
            ("&lt;a&gt; &quot;b&quot; &apos;c&#39;", "<a> \"b\" 'c'"),
            ("&#x5152;&#31461;", "兒童"),
            ("a & b", "a & b"),
            ("&unknown; &", "&unknown; &"),
            ("&#xZZ;&#99999999;", "&#xZZ;&#99999999;"),
            ("", ""),
        ] {
            assert_eq!(decode_html(i), o, "{i}");
        }
    }

    #[test]
    fn push_json_str_escapes() {
        let mut s = Secret::with_capacity(64);
        push_json_str(&mut s, "a\"b\\c\n\u{1}é");
        let v: Value = serde_json::from_str(s.expose()).unwrap();
        assert_eq!(v, json!("a\"b\\c\n\u{1}é"));
    }

    /// REQ-PRF-017, REQ-PRF-033: no profile id and no PIN in logs, errors or Debug output.
    #[test]
    fn profile_ids_and_pin_not_in_logs_or_errors() {
        let t = pfake();
        let mut text = Vec::new();
        let list = t.cat.profiles().unwrap();
        text.push(format!("{list:?}"));
        for r in [
            t.cat.switch_profile(PRF[2], secret(BAD_PIN)),
            t.cat.switch_profile(PRF[2], secret(PIN)),
            t.cat.switch_profile(PRF[1], None),
            t.cat.switch_profile(PRF[1], None),
            t.cat.switch_profile("FAKEPRF-GONE-9999", secret(PIN)),
            t.cat.switch_profile("FAKEPRF-GONE-9999", None),
        ] {
            text.push(format!("{r:?}"));
            if let Err(e) = r {
                text.push(e.to_string());
            }
        }
        *t.pin_answer.lock().unwrap() = Some((500, String::new()));
        let e = t.cat.switch_profile(PRF[2], secret(PIN)).unwrap_err();
        text.push(format!("{e} {e:?}"));
        let logs = t.logs.lock().unwrap().clone();
        assert!(logs.iter().any(|l| l.contains("profile #2: switched")), "{logs:?}");
        assert!(logs.iter().any(|l| l.contains("profile #3: switched")), "{logs:?}");
        text.extend(logs);
        let all = text.join("\n");
        for s in PRF.iter().chain(&["FAKEPRF", PIN, BAD_PIN, "Fake &", "Fake Kids", "Locked"]) {
            assert!(!all.contains(s), "{s} in {all}");
        }
    }
}
