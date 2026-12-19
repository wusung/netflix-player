//! Disney+ catalog through the `Source` trait (D1-CATALOG, REQ-DSN-040, REQ-MSV-060, 061, 064).
//! Protocol: docs/disney/research.md section 6 (BAM SDK "explore" endpoints).
//!
//! - Login is not here (lead decision, D1-CATALOG point 1): the catalog gets an endpoint table
//!   (endpoint name to URL template, from the SDK config `services.explore.client.endpoints`)
//!   and an `AccessToken` that gives the current access token.
//! - Identity (lead decision 56, REQ-MSV-064): the web client, Chrome on Linux. No other device
//!   type, no app identity of research section 0.2.
//! - All calls are blocking GETs (`ureq`). Responses stay in memory. Errors and log lines carry
//!   only request names, HTTP status codes and error codes: never the token, URLs or bodies
//!   (REQ-MSV-061).
//! - Ids: titles are page ids `entity-<id>` (`getPage` takes them as `pageId`), seasons are
//!   season ids (`getSeason`), home rows are set ids (`getSet`).
//! - A show's details page asks `details` and `seasons` of the same entity at the same time:
//!   the entity page is kept `PAGE_TTL` (30 s), so the two give one `getPage` (M1, review N2).
//! - `Row.rank` is the position on the service's page, hidden rows included (gaps such as 1, 2,
//!   5; review N4). The browse window orders rows by it and never uses it as an index.
//! - Profiles (D1-PROFILE, research 8): `EntitledGraphMeQuery` lists them, `switchProfile`
//!   switches. The tokens belong to the profile: after a switch, the login data file has the new
//!   profile's tokens (`LoginToken`), and every later request (catalog, playback, license) uses
//!   them. Log lines name a profile only as "profile #n" (REQ-PRF-017).
//! - `kidsModeEnabled` and `impliedMaturityRating` of the URLs are those of the profile of the
//!   token (TD-DSN-KIDS): from the `EntitledGraphMeQuery` of `profiles`, else one lookup before
//!   the first catalog request, and again after each switch.
//! - Top bar pages (UX-NAV-DSN, REQ-UX-060, docs/ux-flow/research-nav.md section 5): 節目,
//!   電影 and 我的清單 (the watchlist only), each the home's `getDeeplink` and `getPage` with its
//!   own `refId` (`page_ref`). Their rows page with `getSet` as the home rows. Each page has its
//!   own catalog cache file (`page_cache_sub`), written as the home's.

use crate::catalog::{self, CatalogError, Details, Episode, Home, Image, Kind, Page, Row, RowId, RowOutcome, Season, TitleRef};
use crate::disney_auth::{self, DisneyError};
use crate::service::{NavPage, PageError, Profile, ProfileError, Res, Secret, Source};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// `{version}` of the explore endpoints (research 6.2). [不確定] the web client's version (T1).
pub const EXPLORE_VERSION: &str = "v1.10";
/// `{apiVersion}` (research 6.2, fixed).
const API_VERSION: &str = "5.1";
/// `{partner}` (research 6.2, fixed).
const PARTNER: &str = "disney";
/// Set id of the "continue watching" row (research 6.2). [不確定] the web client may use another
/// id (research T9); qa checks it with a real account.
pub const CONTINUE_WATCHING_SET: &str = "76aed686-1837-49bd-b4f5-5d2a27c0c8d4";
/// Defaults when the `Session` has no value (research 6.2). The research gives no region default;
/// D1-LOGIN gives the account's region.
pub const DEFAULT_REGION: &str = "US";
pub const DEFAULT_MATURITY: u32 = 1850;
pub const DEFAULT_LANGUAGE: &str = "en-US";
/// `omniplay login` argument of this service (in the not-logged-in message).
const LOGIN: &str = "disney";
/// `x-bamsdk-platform` of the web SDK: the one value of `disney_auth` (PR #147 nit).
/// [不確定] the exact value (research T1).
pub const SDK_PLATFORM: &str = crate::disney_auth::PLATFORM;
/// Image host and path (research 6.2). The URL has the image id and size only, no token.
const IMAGE_BASE: &str = "https://disney.images.edge.bamgrid.com/ripcut-delivery/v2/variant/disney/";
/// Poster and episode still size, as the Netflix tile (`catalog::POSTER`, 16:9).
const POSTER: (u32, u32) = (665, 374);
const BACKDROP: (u32, u32) = (1920, 1080);
/// Items per `getSet` and `getSeason` request.
pub const PAGE: u32 = catalog::PAGE;
/// Waits between the attempts after a connection error (3 retries), as `catalog`.
const RETRY_DELAYS: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)];
/// Characters of a service error code kept in an error.
const CODE_CHARS: usize = 60;
/// How long an entity page (`getPage` of a title) is kept (review N2).
pub const PAGE_TTL: Duration = Duration::from_secs(30);

/// The account query of the profile list (research 8.2). [不確定] the web client's query text
/// (research T1): the operation and field names are those of research 8.2. The same response
/// gives the catalog values of the profile of the token (TD-DSN-KIDS, research 6.2): the active
/// profile's `kidsModeEnabled`, and `activeSession.preferredMaturityRating.impliedMaturityRating`.
/// [不確定] `activeSession` as a field of `me` (as `disney_play::Q_ENTITLEMENTS`) and the names
/// under it are research 6.2's reading of the reference implementation; qa checks them.
pub const Q_PROFILES: &str = "query EntitledGraphMeQuery { me { account { activeProfile { id } profiles { id name attributes { kidsModeEnabled parentalControls { isPinProtected } } } } activeSession { preferredMaturityRating { impliedMaturityRating } } } }";

/// The `Session` values of the profile of the token in an `EntitledGraphMeQuery` response
/// (research 6.2): the `kidsModeEnabled` of the profile `active`, and the implied maturity
/// rating of the active session. `None`: not in the response.
fn profile_values(v: &Value, active: Option<&str>) -> (Option<bool>, Option<u32>) {
    let kids = active.and_then(|id| {
        v.pointer("/data/me/account/profiles")
            .and_then(Value::as_array)?
            .iter()
            .find(|p| str_at(p, "/id") == Some(id))?
            .pointer("/attributes/kidsModeEnabled")?
            .as_bool()
    });
    let maturity = v.pointer("/data/me/activeSession/preferredMaturityRating/impliedMaturityRating").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
    (kids, maturity)
}

/// The login of the account: the access token for each request, and the account calls of the
/// profiles. `LoginToken` implements it (the login data file, refreshed when expired).
pub trait AccessToken: Send + Sync {
    fn access_token(&self) -> Res<String>;
    /// One account GraphQL query without variables; returns the whole response. A refused
    /// access token is refreshed once and the query sent again.
    fn account_query(&self, _op: &str, _query: &str) -> Res<Value> {
        Err(CatalogError::Api("account query: not supported".into()))
    }
    /// `switchProfile`. On success `access_token` gives the new profile's token. `pin` is
    /// dropped (zeroed) after the request.
    fn switch_profile(&self, _id: &str, _pin: Option<Secret>) -> Result<(), ProfileError> {
        Err(ProfileError::Unsupported)
    }
}

/// The login data file (`disney_auth::login_file`) as the catalog's `AccessToken`. Each call
/// opens a `disney_auth::Session` of the file, so a token written by a refresh, a profile switch
/// or the playback is used at the next request. One call at a time: a refresh and a switch
/// rewrite the file.
pub struct LoginToken {
    http: Box<dyn disney_auth::Http + Send + Sync>,
    web: disney_auth::WebClient,
    auth: disney_auth::Endpoints,
    login: PathBuf,
    now: fn() -> u64,
    lock: Mutex<()>,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl LoginToken {
    pub fn new(http: Box<dyn disney_auth::Http + Send + Sync>, web: disney_auth::WebClient, auth: disney_auth::Endpoints, login: PathBuf) -> Self {
        Self::with_clock(http, web, auth, login, unix_now)
    }

    fn with_clock(http: Box<dyn disney_auth::Http + Send + Sync>, web: disney_auth::WebClient, auth: disney_auth::Endpoints, login: PathBuf, now: fn() -> u64) -> Self {
        LoginToken { http, web, auth, login, now, lock: Mutex::new(()) }
    }

    fn with_session<T>(&self, f: impl FnOnce(&mut disney_auth::Session) -> anyhow::Result<T>) -> anyhow::Result<T> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let api = disney_auth::Api::from_parts(&*self.http, self.web.clone(), self.auth.clone(), self.now);
        disney_auth::Session::open(api, &self.login).and_then(|mut s| f(&mut s))
    }

    /// A valid access token of the login data file (refreshed when it expires soon).
    pub fn access(&self) -> anyhow::Result<disney_auth::Secret> {
        self.with_session(|s| s.access_token())
    }
}

impl AccessToken for LoginToken {
    fn access_token(&self) -> Res<String> {
        match self.access() {
            Ok(t) => Ok(t.expose().to_string()),
            Err(e) if disney_auth::is_login_expired(&e) => Err(CatalogError::NotLoggedIn(LOGIN)),
            Err(e) => {
                eprintln!("[disney] access token: {e:#}");
                Err(CatalogError::Network)
            }
        }
    }

    fn account_query(&self, op: &str, query: &str) -> Res<Value> {
        self.with_session(|s| s.query(op, query, json!({}))).map_err(|e| login_error(op, &e))
    }

    fn switch_profile(&self, id: &str, pin: Option<Secret>) -> Result<(), ProfileError> {
        self.with_session(|s| s.switch_profile(id, pin)).map_err(|e| match e.downcast_ref::<DisneyError>() {
            Some(DisneyError::WrongPin) => ProfileError::WrongPin,
            _ => ProfileError::Failed(login_error("switchProfile", &e)),
        })
    }
}

/// An account call error as a `CatalogError`: the operation and an HTTP status or a service
/// error code only (the errors of `disney_auth` carry no token; the message text of the service
/// is not kept). A network failure or the service not answering is `Network`.
fn login_error(op: &str, e: &anyhow::Error) -> CatalogError {
    if disney_auth::is_login_expired(e) {
        return CatalogError::NotLoggedIn(LOGIN);
    }
    match e.downcast_ref::<DisneyError>() {
        Some(DisneyError::Service { code, .. }) => CatalogError::Api(format!("{op}: error {}", clean_code(code))),
        Some(DisneyError::Http { status, .. }) => CatalogError::Api(format!("{op}: HTTP {status}")),
        Some(DisneyError::NeedsWebLogin) => CatalogError::Api(format!("{op}: {}", DisneyError::NeedsWebLogin)),
        Some(DisneyError::Unavailable) => CatalogError::Network,
        _ => {
            eprintln!("[disney] {op}: {e:#}");
            CatalogError::Api(format!("{op}: failed"))
        }
    }
}

/// A service error code as kept in an error: letters, digits and `._-`, at most `CODE_CHARS`.
fn clean_code(code: &str) -> String {
    code.chars().filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).take(CODE_CHARS).collect()
}

/// The profiles of an `EntitledGraphMeQuery` response (research 8.2) and the active profile id.
/// Entries without an id are left out. The name is shown as the service gives it.
fn parse_profiles(v: &Value) -> Res<(Vec<Profile>, Option<String>)> {
    let account = v.pointer("/data/me/account").ok_or_else(|| CatalogError::Parse("EntitledGraphMeQuery: no account".into()))?;
    let flag = |p: &Value, ptr: &str| p.pointer(ptr).and_then(Value::as_bool).unwrap_or(false);
    let list: Vec<Profile> = account
        .get("profiles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let id = str_at(p, "/id").filter(|s| !s.is_empty())?;
            Some(Profile {
                id: id.to_string(),
                name: str_at(p, "/name").unwrap_or_default().to_string(),
                kids: flag(p, "/attributes/kidsModeEnabled"),
                pin: flag(p, "/attributes/parentalControls/isPinProtected"),
                avatar: None,
            })
        })
        .collect();
    if list.is_empty() {
        return Err(CatalogError::Parse("EntitledGraphMeQuery: no profile in the list".into()));
    }
    let active = str_at(account, "/activeProfile/id").filter(|s| !s.is_empty()).map(str::to_string);
    Ok((list, active))
}

/// The profile ids of the last list (for "profile #n" in log lines), the profile of the token,
/// and the URL template values (`Session`).
#[derive(Default)]
struct ProfileState {
    ids: Vec<String>,
    active: Option<String>,
    session: Session,
    /// `session.kids_mode` and `session.implied_maturity_rating` are those of the profile of the
    /// token (or its defaults after a lookup). False at the start and after a switch: the next
    /// catalog request looks them up first (`DisneyCatalog::session`).
    known: bool,
    /// Switches (and failed switches) so far. A lookup started before a switch does not store
    /// the old profile's values.
    switches: u64,
}

/// Account values for the URL templates (research 6.2). `None`: the default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    /// `activeSession.portabilityLocation.countryCode`, else `location.countryCode`.
    pub region: Option<String>,
    /// `activeSession.preferredMaturityRating.impliedMaturityRating` of the profile of the token
    /// (TD-DSN-KIDS). The catalog sets it from the `EntitledGraphMeQuery` response; the value
    /// given to `DisneyCatalog::new` is not used.
    pub implied_maturity_rating: Option<u32>,
    /// The `kidsModeEnabled` of the profile of the token, set as `implied_maturity_rating`.
    pub kids_mode: Option<bool>,
    /// The profile's `appLanguage`.
    pub app_language: Option<String>,
}

/// Where the region may be in the claims of the access token (a JWT), in this order: the
/// portability location first, then the location, as the account query (research 6.2).
/// [不確定] the claim names of the web client's token: qa checks them with a real account.
pub const TOKEN_REGION_PATHS: [&str; 5] = [
    "/context/active_session/portability_location/country_code",
    "/context/portability_location/country_code",
    "/context/active_session/location/country_code",
    "/context/location/country_code",
    "/region",
];

impl Session {
    /// The session of an access token (M3): `region` from the token's claims
    /// (`TOKEN_REGION_PATHS`, 2 letters, upper case). Not a JWT, or no region: the defaults
    /// (`DEFAULT_REGION`). The token is only read here; it is not logged.
    pub fn from_token(access: &str) -> Session {
        Session { region: token_region(access), ..Session::default() }
    }
}

/// The region claim of a JWT access token: the payload (2nd part, base64url) as JSON.
fn token_region(access: &str) -> Option<String> {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    let payload = access.split('.').nth(1)?;
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?).ok()?;
    TOKEN_REGION_PATHS
        .iter()
        .filter_map(|p| claims.pointer(p).and_then(Value::as_str))
        .find(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(str::to_ascii_uppercase)
}

/// One HTTP GET. `Err` is a connection error (retried); the string is safe to log.
trait Http: Send + Sync {
    /// Returns the status code and, for 200, the body.
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<(u16, String), String>;
}

struct UreqHttp(ureq::Agent);

impl Http for UreqHttp {
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<(u16, String), String> {
        let mut req = self.0.get(url);
        for (k, v) in headers {
            req = req.set(k, v);
        }
        let msg = |e: &(dyn std::error::Error + 'static)| {
            if crate::msl::is_timeout(e) { "request timed out".to_string() } else { "request failed".to_string() }
        };
        match req.call() {
            Ok(r) => {
                let code = r.status();
                r.into_string().map(|b| (code, b)).map_err(|e| msg(&e))
            }
            Err(ureq::Error::Status(code, _)) => Ok((code, String::new())),
            Err(e) => Err(msg(&e)),
        }
    }
}

type Log = Arc<dyn Fn(&str) + Send + Sync>;

pub struct DisneyCatalog {
    endpoints: HashMap<String, String>,
    token: Box<dyn AccessToken>,
    http: Box<dyn Http>,
    log: Log,
    retry: Vec<Duration>,
    generation: AtomicU64,
    /// Entity pages of the last `PAGE_TTL`. The lock is held during the request, so a second
    /// caller of the same entity waits and takes the kept page.
    pages: Mutex<HashMap<String, (Instant, Value)>>,
    /// The profile list ids and the profile of the token. `active` is also the profile of the
    /// catalog cache path (M5, `cache_dir`).
    profiles: Mutex<ProfileState>,
    /// Base directory of the catalog cache (`catalog::cache_base`). None: no cache is written
    /// (the parts of the unit tests, so they never write the user's cache).
    cache_base: Option<std::path::PathBuf>,
    /// Held during a lookup of the profile values, so parallel first requests send one query.
    lookup: Mutex<()>,
}

impl DisneyCatalog {
    /// `endpoints`: endpoint name (`getPage`, `getSet`, ...) to URL template.
    pub fn new(endpoints: HashMap<String, String>, session: Session, token: Box<dyn AccessToken>) -> Self {
        let http = UreqHttp(crate::msl::http_agent(crate::msl::HTTP_READ_TIMEOUT));
        let mut c = Self::with_parts(endpoints, session, token, Box::new(http), Arc::new(|m| eprintln!("{m}")), RETRY_DELAYS.to_vec());
        c.cache_base = Some(catalog::cache_base());
        c
    }

    fn with_parts(endpoints: HashMap<String, String>, session: Session, token: Box<dyn AccessToken>, http: Box<dyn Http>, log: Log, retry: Vec<Duration>) -> Self {
        let profiles = Mutex::new(ProfileState { session, ..ProfileState::default() });
        DisneyCatalog { endpoints, token, http, log, retry, generation: AtomicU64::new(0), pages: Mutex::new(HashMap::new()), profiles, lookup: Mutex::new(()), cache_base: None }
    }

    /// The profile of the token (M5, #205): the catalog cache goes to its directory
    /// (`cache_dir`). Called by `switch_profile` after a switch (also when already current), and
    /// with None after a failed switch, so no cache goes to a wrong profile. A wrong PIN keeps
    /// it. `profiles` and the profile values lookup (`session`) set the same field in their own
    /// lock, only when no switch came during their query.
    pub fn set_profile_id(&self, id: Option<String>) {
        self.profile_state().active = id;
    }

    /// Write the catalog cache of `home` (M5): only when no switch came since `switches`, to the
    /// directory of `active` (both taken at the start of the home fetch). The profile lock is
    /// held during the write, so a switch waits for it. `nav`: a top bar page, written to its
    /// own subdirectory of the profile directory (`page_cache_sub`); None: the home.
    fn store_cache(&self, switches: u64, active: Option<String>, home: &Home, nav: Option<NavPage>) {
        let st = self.profile_state();
        if st.switches != switches {
            drop(st);
            crate::catalog_cache::skip_profile_changed(crate::service::ServiceId::Disney);
            return;
        }
        let dir = self.cache_base.as_ref().and_then(|b| Some(catalog::cache_dir(b, crate::service::ServiceId::Disney, &active?)));
        let dir = dir.map(|d| match nav {
            Some(k) => d.join(page_cache_sub(k)),
            None => d,
        });
        crate::catalog_cache::store_page(dir, crate::service::ServiceId::Disney, nav.map_or("home", NavPage::name), home);
        drop(st);
    }

    /// The catalog cache directory of the profile of the token (`set_profile_id`,
    /// `catalog::cache_dir`). None: not known, no cache.
    pub fn cache_dir(&self) -> Option<std::path::PathBuf> {
        let base = self.cache_base.as_ref()?;
        let id = self.profile_state().active.clone()?;
        Some(catalog::cache_dir(base, crate::service::ServiceId::Disney, &id))
    }

    /// The URL of endpoint `name`: template parameters `{x}` from the session and `args`, then
    /// `query` appended. A parameter without a value is an error (the URL would be wrong).
    fn url(&self, name: &str, args: &[(&str, &str)], query: &[(&str, String)]) -> Res<String> {
        let href = self.endpoints.get(name).ok_or_else(|| CatalogError::Api(format!("{name}: endpoint not configured")))?;
        let s = &self.session();
        let maturity = s.implied_maturity_rating.unwrap_or(DEFAULT_MATURITY).to_string();
        let fixed = [
            ("version", EXPLORE_VERSION),
            ("apiVersion", API_VERSION),
            ("region", s.region.as_deref().unwrap_or(DEFAULT_REGION)),
            ("impliedMaturityRating", maturity.as_str()),
            ("kidsModeEnabled", if s.kids_mode.unwrap_or(false) { "true" } else { "false" }),
            ("appLanguage", s.app_language.as_deref().unwrap_or(DEFAULT_LANGUAGE)),
            ("partner", PARTNER),
        ];
        let mut url = href.clone();
        for (k, v) in fixed.iter().chain(args) {
            url = url.replace(&format!("{{{k}}}"), &encode(v));
        }
        if url.contains('{') {
            return Err(CatalogError::Api(format!("{name}: endpoint template has an unknown parameter")));
        }
        for (i, (k, v)) in query.iter().enumerate() {
            let sep = if i == 0 && !url.contains('?') { '?' } else { '&' };
            url.push(sep);
            url.push_str(&format!("{k}={}", encode(v)));
        }
        Ok(url)
    }

    /// GET `url`; returns the `data` object. Connection errors are retried 3 times.
    fn get(&self, what: &str, url: &str) -> Res<Value> {
        let token = self.token.access_token()?;
        let headers = headers(&token);
        let attempts = self.retry.len() + 1;
        let mut got = None;
        for i in 0..attempts {
            match catalog::inject_check().and_then(|()| self.http.get(url, &headers)) {
                Ok(r) => {
                    got = Some(r);
                    break;
                }
                Err(e) if i + 1 < attempts => {
                    let d = self.retry[i];
                    (self.log)(&format!("[disney] {what}: {e}, retry {}/{} in {} ms", i + 1, self.retry.len(), d.as_millis()));
                    std::thread::sleep(d);
                }
                Err(e) => (self.log)(&format!("[disney] {what}: {e}, giving up after {} retries", self.retry.len())),
            }
        }
        let (code, body) = got.ok_or(CatalogError::Network)?;
        match code {
            200 => parse_data(what, &body),
            401 => Err(CatalogError::NotLoggedIn(LOGIN)),
            c => Err(CatalogError::Api(format!("{what}: HTTP {c}"))),
        }
    }

    /// Drop all cached catalog data of the profile after a switch (lead decision 3): the entity
    /// pages, the generation of the rows, and the profile values of the `Session` (TD-DSN-KIDS
    /// decision 3): the next catalog request looks them up with the new token, and uses the
    /// defaults when that fails, never the old profile's values. A page request running now
    /// holds the `pages` lock, so its page is stored before this and dropped here; a request
    /// after this reads the token of the new profile.
    fn clear_profile_data(&self) {
        {
            let mut st = self.profile_state();
            st.switches += 1;
            st.known = false;
            st.session.kids_mode = None;
            st.session.implied_maturity_rating = None;
        }
        self.clear_pages();
    }

    fn clear_pages(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.pages.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// The URL template values. The profile values come from the last `EntitledGraphMeQuery` of
    /// the token (`profiles`, or the lookup here). Not known yet (start, after a switch): one
    /// lookup first (TD-DSN-KIDS decision 2). A failed lookup gives the defaults and is not
    /// sent again until the next switch or profile list (decision 4).
    fn session(&self) -> Session {
        let _g = self.lookup.lock().unwrap_or_else(|e| e.into_inner());
        let switches = {
            let st = self.profile_state();
            if st.known {
                return st.session.clone();
            }
            st.switches
        };
        match self.token.account_query("EntitledGraphMeQuery", Q_PROFILES) {
            Ok(v) => {
                let active = parse_profiles(&v).ok().and_then(|(list, active)| {
                    let mut st = self.profile_state();
                    if st.switches == switches {
                        st.ids = list.iter().map(|p| p.id.clone()).collect();
                        st.active.clone_from(&active);
                    }
                    active
                });
                self.store_values(Some(&v), active.as_deref(), switches)
            }
            Err(e) => {
                (self.log)(&format!("[disney] session lookup: {e}"));
                self.store_values(None, None, switches)
            }
        }
    }

    /// Store the profile values of `v` (an `EntitledGraphMeQuery` response of the token; `None`:
    /// no response) unless a switch came after `switches`. A value not in the response is the
    /// default, with one log line. Returns the session to use now.
    fn store_values(&self, v: Option<&Value>, active: Option<&str>, switches: u64) -> Session {
        let (kids, maturity) = v.map_or((None, None), |v| profile_values(v, active));
        for (name, got) in [("kidsModeEnabled", kids.is_some()), ("impliedMaturityRating", maturity.is_some())] {
            if !got {
                (self.log)(&format!("service=disney session default: {name}"));
            }
        }
        let mut st = self.profile_state();
        if st.switches == switches {
            st.session.kids_mode = kids;
            st.session.implied_maturity_rating = maturity;
            st.known = true;
        }
        st.session.clone()
    }

    fn profile_state(&self) -> std::sync::MutexGuard<'_, ProfileState> {
        self.profiles.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// "#n" (1-based place in the last profile list), or "#?" when not in it.
    fn profile_no(&self, id: &str) -> String {
        match self.profile_state().ids.iter().position(|p| p == id) {
            Some(i) => format!("#{}", i + 1),
            None => "#?".into(),
        }
    }

    fn set_page(&self, set_id: &str, from: u32) -> Res<(Value, Page<TitleRef>)> {
        let url = self.url("getSet", &[("setId", set_id)], &[("limit", PAGE.to_string()), ("offset", from.to_string())])?;
        let set = self.get("getSet", &url)?.get("set").cloned().ok_or_else(|| CatalogError::Parse("getSet: no data.set".into()))?;
        let page = titles_page(&set, from);
        Ok((set, page))
    }

    /// A browse page by its deeplink `ref_id` (the home: `home`; the top bar pages:
    /// `page_ref`): `getDeeplink` gives the page id, `getPage` its rows. Hero and brand rows are
    /// left out (as the reference implementation), and so are empty rows. The rows are those of
    /// the page as the service gives them (not flattened, lead decision 6 of #259). The result
    /// goes to the catalog cache: the home to the profile directory, top bar page `nav` to its own
    /// subdirectory.
    fn browse_page(&self, ref_id: &str, nav: Option<NavPage>, rows: usize, per_row: usize) -> Res<Home> {
        let (rows, per_row) = (rows.max(1), per_row.clamp(1, PAGE as usize));
        // The profile of this page (M5, #205 review): the profile values first (their lookup
        // also gives the active profile; no extra request, the first `url` does it anyway), then
        // the switch count and the profile, checked again before the cache write.
        let _ = self.session();
        let (switches, active) = {
            let st = self.profile_state();
            (st.switches, st.active.clone())
        };
        let q = [("refId", ref_id.to_string()), ("refIdType", "deeplinkId".to_string()), ("action", "browse".to_string())];
        let link = self.get("getDeeplink", &self.url("getDeeplink", &[], &q)?)?;
        let page_id = link
            .pointer("/deeplink/actions")
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|x| str_at(x, "/type") == Some("browse")))
            .and_then(|x| str_at(x, "/pageId"))
            .ok_or_else(|| CatalogError::Parse("getDeeplink: no browse pageId".into()))?
            .to_string();
        let q = [
            ("disableSmartFocus", "true".to_string()),
            ("limit", per_row.to_string()),
            ("enhancedContainersLimit", rows.to_string()),
        ];
        let page = self.get("getPage", &self.url("getPage", &[("pageId", &page_id)], &q)?)?;
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let mut out = Vec::new();
        for (rank, c) in page.pointer("/page/containers").and_then(Value::as_array).into_iter().flatten().enumerate() {
            if out.len() >= rows {
                break;
            }
            let style = str_at(c, "/style/name").unwrap_or_default().to_ascii_lowercase();
            if str_at(c, "/type") != Some("set") || style.contains("hero") || style.contains("brand") {
                continue;
            }
            let Some(id) = str_at(c, "/id") else { continue };
            let mut p = titles_page(c, 0);
            if p.items.is_empty() {
                continue;
            }
            let length = row_length(c, 0, p.items.len());
            p.items.truncate(per_row);
            let context = if style.contains("continue_watching") { "continueWatching".to_string() } else { style.clone() };
            out.push(Row { rank, id: RowId { generation, list_id: id.to_string() }, context, name: name_of(c), length, items: p.items });
        }
        let home = Home { generation, rows: out, billboard: None };
        self.store_cache(switches, active, &home, nav);
        Ok(home)
    }
}

/// The top bar pages of Disney+ (UX-NAV-DSN, docs/ux-flow/research-nav.md section 5). The other
/// pages are Netflix only.
pub const PAGES: [NavPage; 3] = [NavPage::Shows, NavPage::Movies, NavPage::My];

/// The `getDeeplink` `refId` of top bar page `kind` (research-nav section 5, lead decision 7 of
/// #259): 節目 the series page, 電影 the movies page, 我的清單 the watchlist only. None: no page.
pub fn page_ref(kind: NavPage) -> Option<&'static str> {
    match kind {
        NavPage::Shows => Some("series"),
        NavPage::Movies => Some("movies"),
        NavPage::My => Some("watchlist"),
        NavPage::New | NavPage::Languages => None,
    }
}

/// The subdirectory of the profile's catalog cache directory for top bar page `kind`: each page
/// has its own cache file (lead decision 4 of #259), the home keeps `catalog_cache::FILE` in the
/// profile directory.
pub fn page_cache_sub(kind: NavPage) -> String {
    format!("page-{}", kind.name())
}

impl Source for DisneyCatalog {
    /// `getDeeplink` (`refId=home`), then `getPage` (`browse_page`).
    fn home(&self, rows: usize, per_row: usize) -> Res<Home> {
        self.browse_page("home", None, rows, per_row)
    }

    /// `getSet` with `offset = from`, for the rows of the home and of the top bar pages. Set ids
    /// do not expire, so this is never `StaleRow` nor `Refreshed`: a page row never fetches the
    /// home or its page again (lead decision 5 of #259).
    fn row_op(&self, old: &Row, from: u32, _rows: usize, _per_row: usize) -> Res<RowOutcome> {
        Ok(RowOutcome::Page(self.set_page(&old.id.list_id, from)?.1))
    }

    fn details(&self, id: &str) -> Res<Details> {
        let page = entity_page(self, id)?;
        let v = page.get("visuals").unwrap_or(&Value::Null);
        let meta = v.get("metastringParts").unwrap_or(&Value::Null);
        let seasons = parse_seasons(&page);
        let show = page_kind(&page) == Kind::Show;
        let details_box = containers(&page).find(|c| str_at(c, "/type") == Some("details"));
        let synopsis = details_box.and_then(|c| description(c.get("visuals"))).or_else(|| description(Some(v))).unwrap_or_default();
        Ok(Details {
            id: id.to_string(),
            kind: page_kind(&page),
            title: details_box.and_then(|c| str_at(c, "/visuals/title")).or_else(|| str_at(v, "/title")).unwrap_or_default().to_string(),
            synopsis,
            year: meta.pointer("/releaseYearRange/startYear").and_then(Value::as_u64).and_then(|y| u16::try_from(y).ok()),
            // [不確定] the rating path (research T9 compares the page with the web client).
            maturity: str_at(meta, "/ratingInfo/rating/text").map(str::to_string),
            runtime_s: ms_to_s(meta.pointer("/runtime/runtimeMs")),
            season_count: show.then_some(seasons.len() as u32),
            episode_count: show.then(|| seasons.iter().map(|s| s.episode_count).sum()),
            bookmark_s: None,
            credits_offset_s: None,
            intro_s: None,
            request_id: None,
            track_id: None,
            backdrop: image(v, &["background", "hero", "tile"], "1.78", BACKDROP),
            // No current-episode data (UX-DETAILS): the play button uses the episode list.
            current_episode: None,
            // UX-TRAILER-BTN first version: no trailer section for Disney+ (lead decision 125).
            trailer_id: None,
        })
    }

    /// The seasons of the `episodes` container of the show page.
    fn seasons(&self, show_id: &str) -> Res<Vec<Season>> {
        Ok(parse_seasons(&entity_page(self, show_id)?))
    }

    fn episodes(&self, season_id: &str, from: u32) -> Res<Page<Episode>> {
        let url = self.url("getSeason", &[("seasonId", season_id)], &[("limit", PAGE.to_string()), ("offset", from.to_string())])?;
        let data = self.get("getSeason", &url)?;
        let season = data.get("season").ok_or_else(|| CatalogError::Parse("getSeason: no data.season".into()))?;
        let raw = season.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        // DEF-DSN-EPNUM: the season of the season name when no episode has a season field, as
        // `parse_seasons`.
        let season_no = str_at(season, "/visuals/name").and_then(first_number).unwrap_or(0);
        let mut by_position: Vec<&Value> = Vec::new();
        let mut string_number = false;
        let items: Vec<Episode> = raw
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let v = e.get("visuals")?;
                let id = episode_id(e)?;
                let number = match first_field(e, EPISODE_FIELDS) {
                    Some((n, is_str)) => {
                        string_number |= is_str;
                        n
                    }
                    None => {
                        // The index in the raw `items`, so a skipped item does not move the
                        // later numbers (lead decision 2).
                        by_position.push(v);
                        u32::try_from(i).ok().and_then(|i| from.checked_add(i)).and_then(|n| n.checked_add(1)).unwrap_or(0)
                    }
                };
                Some(Episode {
                    id,
                    season: first_field(e, SEASON_FIELDS).map_or(season_no, |(n, _)| n),
                    number,
                    title: str_at(v, "/episodeTitle").unwrap_or_default().to_string(),
                    runtime_s: ms_to_s(v.get("durationMs")),
                    bookmark_s: None,
                    credits_offset_s: None,
                    intro_s: None,
                    still: image(v, &["thumbnail", "tile"], "1.78", POSTER),
                    // **[不確定]** the episode's `visuals.description`, as for a title (UX-DETAILS).
                    synopsis: description(Some(v)),
                })
            })
            .collect();
        // Field names only, never values (lead decision 3): the names are the API structure.
        if let Some(first) = by_position.first() {
            let mut keys: Vec<&str> = first.as_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default();
            keys.sort_unstable();
            (self.log)(&format!("[disney] getSeason: episode number by position ({}/{}), visuals keys: {}", by_position.len(), items.len(), keys.join(",")));
        }
        if string_number && !STRING_NUMBER_LOGGED.swap(true, Ordering::Relaxed) {
            (self.log)("[disney] getSeason: episode number is a string");
        }
        Ok(Page { items, next: next_from(season, from, raw.len()) })
    }

    /// One page of results (`next` is None): the first container of the search page.
    fn search(&self, term: &str, from: u32) -> Res<Page<TitleRef>> {
        let term = term.trim();
        if term.is_empty() || from != 0 {
            return Ok(Page { items: Vec::new(), next: None });
        }
        let data = self.get("search", &self.url("search", &[], &[("query", term.to_string())])?)?;
        let items = data.pointer("/page/containers/0").map(|c| titles_page(c, 0).items).unwrap_or_default();
        Ok(Page { items, next: None })
    }

    /// `getSet` of `CONTINUE_WATCHING_SET`. None: the set is empty.
    fn continue_watching(&self) -> Res<Option<Row>> {
        let (set, page) = self.set_page(CONTINUE_WATCHING_SET, 0)?;
        if page.items.is_empty() {
            return Ok(None);
        }
        let generation = self.generation.load(Ordering::Relaxed);
        Ok(Some(Row {
            rank: 0,
            id: RowId { generation, list_id: CONTINUE_WATCHING_SET.to_string() },
            context: "continueWatching".to_string(),
            name: name_of(&set),
            length: row_length(&set, 0, page.items.len()),
            items: page.items,
        }))
    }

    /// `EntitledGraphMeQuery` (research 8.2): `me.account.profiles` in the service's order.
    fn profiles(&self) -> Result<Vec<Profile>, ProfileError> {
        let switches = self.profile_state().switches;
        let v = self.token.account_query("EntitledGraphMeQuery", Q_PROFILES)?;
        let (list, active) = parse_profiles(&v)?;
        {
            let mut st = self.profile_state();
            st.ids = list.iter().map(|p| p.id.clone()).collect();
            // As `session`: a switch during the query keeps its profile (`set_profile_id`), so
            // the cache does not go back to the profile of this older answer (#205 review 2).
            if st.switches == switches {
                st.active.clone_from(&active);
            }
        }
        // The same response updates the `Session` (TD-DSN-KIDS decision 4: no other request).
        self.store_values(Some(&v), active.as_deref(), switches);
        Ok(list)
    }

    /// `switchProfile` (research 8.2), through the login (`AccessToken::switch_profile`): the new
    /// tokens replace the login data file. The cached data is dropped after every result but a
    /// wrong PIN (lead decision 3, as P1 F1): the service may have switched even when a later
    /// step (the new tokens, the file) failed. The profile of the token (from the last list or
    /// the last switch) needs no request; its cache is dropped too, as P1.
    fn switch_profile(&self, id: &str, pin: Option<Secret>) -> Result<(), ProfileError> {
        if id.is_empty() {
            return Err(CatalogError::Api("switchProfile: empty profile id".into()).into());
        }
        let n = self.profile_no(id);
        if self.profile_state().active.as_deref() == Some(id) {
            drop(pin);
            self.set_profile_id(Some(id.to_string()));
            // The profile values stay: they are those of this profile (decision 4).
            self.clear_pages();
            (self.log)(&format!("[disney] profile {n}: already current, no request"));
            return Ok(());
        }
        let r = self.token.switch_profile(id, pin);
        // The cache profile is set before the switch count goes up (`clear_profile_data`): a
        // home that starts in between takes the new profile with the old count, and its cache
        // write is then skipped (M5, `store_cache`).
        match &r {
            Ok(()) => self.set_profile_id(Some(id.to_string())),
            Err(ProfileError::WrongPin) => {}
            Err(_) => self.set_profile_id(None),
        }
        if r != Err(ProfileError::WrongPin) {
            self.clear_profile_data();
        }
        match &r {
            Ok(()) => (self.log)(&format!("[disney] profile {n}: switched")),
            Err(ProfileError::WrongPin) => (self.log)(&format!("[disney] profile {n}: wrong PIN")),
            Err(e) => (self.log)(&format!("[disney] profile {n}: switch failed: {e}")),
        }
        r
    }

    /// `PAGES`: no request (lead decision 1 of #259).
    fn pages(&self) -> Vec<NavPage> {
        PAGES.to_vec()
    }

    /// The page of `page_ref(kind)` as the home (`browse_page`), cached apart from the home.
    /// No hero and no brand row (lead decision 3). An empty watchlist is a page with no rows,
    /// not an error (lead decision 6). Another `kind`: `Unsupported`, no request.
    fn page(&self, kind: NavPage, rows: usize, per_row: usize) -> Result<Home, PageError> {
        let ref_id = page_ref(kind).ok_or(PageError::Unsupported)?;
        Ok(self.browse_page(ref_id, Some(kind), rows, per_row)?)
    }
}

/// Request headers: the web client headers of `disney_auth::request_headers` (Chrome on Linux,
/// lead decision 56), with the `X-Request-Yp-Id` of the home page (issue #188, lead decision 3).
/// The token goes only into `Authorization`.
fn headers(token: &str) -> Vec<(String, String)> {
    crate::disney_auth::request_headers(None, token, "application/json", None, crate::disney_auth::YP_SERVICE_ID_HOME, &[])
}

/// The `data` object of a response. A response with `errors` is an API error with the code only
/// (`extensions.code`, else `code`); the message text is not kept.
fn parse_data(what: &str, body: &str) -> Res<Value> {
    let mut v: Value = serde_json::from_str(body).map_err(|_| CatalogError::Parse(format!("{what}: response is not JSON")))?;
    if let Some(e) = v.get("errors").and_then(Value::as_array).and_then(|a| a.first()) {
        let code = clean_code(str_at(e, "/extensions/code").or_else(|| str_at(e, "/code")).unwrap_or("unknown"));
        return Err(CatalogError::Api(format!("{what}: error {code}")));
    }
    match v.get_mut("data").map(Value::take) {
        Some(d) if d.is_object() => Ok(d),
        _ => Err(CatalogError::Parse(format!("{what}: no data"))),
    }
}

/// The query of `getPage` of a title id (also `disney_play`, DEF-DSN-DEEPLINK). The values need
/// no URL encoding.
pub fn entity_page_query() -> [(&'static str, String); 3] {
    [("disableSmartFocus", "true".to_string()), ("limit", PAGE.to_string()), ("enhancedContainersLimit", "0".to_string())]
}

/// `getPage` of a title id (`entity-<id>`); returns `data.page`. A page fetched in the last
/// `PAGE_TTL` is taken from `DisneyCatalog::pages` (review N2); errors are not kept.
fn entity_page(c: &DisneyCatalog, id: &str) -> Res<Value> {
    let mut pages = c.pages.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    pages.retain(|_, (at, _)| now.duration_since(*at) < PAGE_TTL);
    if let Some((_, page)) = pages.get(id) {
        return Ok(page.clone());
    }
    let data = c.get("getPage", &c.url("getPage", &[("pageId", id)], &entity_page_query())?)?;
    let page = data.get("page").cloned().ok_or_else(|| CatalogError::Parse("getPage: no data.page".into()))?;
    pages.insert(id.to_string(), (Instant::now(), page.clone()));
    Ok(page)
}

fn containers(page: &Value) -> impl Iterator<Item = &Value> {
    page.get("containers").and_then(Value::as_array).into_iter().flatten()
}

/// Show: the page has an `episodes` container. Movie: a runtime. Else unknown.
fn page_kind(page: &Value) -> Kind {
    if containers(page).any(|c| str_at(c, "/type") == Some("episodes")) {
        Kind::Show
    } else if page.pointer("/visuals/metastringParts/runtime").is_some() {
        Kind::Movie
    } else {
        Kind::Unknown
    }
}

fn parse_seasons(page: &Value) -> Vec<Season> {
    let list = containers(page).find(|c| str_at(c, "/type") == Some("episodes")).and_then(|c| c.get("seasons")).and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, s)| {
            let short_name = str_at(s, "/visuals/name").unwrap_or_default().to_string();
            Some(Season {
                id: str_at(s, "/id")?.to_string(),
                number: first_number(&short_name).unwrap_or(i as u32 + 1),
                // [不確定] the only count in the page is this display text ("5 Episodes").
                episode_count: str_at(s, "/visuals/episodeCountDisplayText").and_then(first_number).unwrap_or(0),
                short_name,
            })
        })
        .collect()
}

/// The titles of a set (`items`), and the next `from` when `pagination.hasMore`.
fn titles_page(set: &Value, from: u32) -> Page<TitleRef> {
    let raw = set.get("items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    Page { items: raw.iter().filter_map(title_ref).collect(), next: next_from(set, from, raw.len()) }
}

fn next_from(set: &Value, from: u32, count: usize) -> Option<u32> {
    let more = set.pointer("/pagination/hasMore").and_then(Value::as_bool).unwrap_or(false);
    let count = u32::try_from(count).ok().filter(|n| *n > 0)?;
    more.then(|| from.checked_add(count)).flatten()
}

/// `pagination.totalCount` when the response has it. Else the items so far, plus one page when
/// `hasMore` (so a caller asks for the next page). [不確定] whether the service sends totalCount.
fn row_length(set: &Value, from: u32, count: usize) -> usize {
    if let Some(n) = set.pointer("/pagination/totalCount").and_then(Value::as_u64) {
        return n as usize;
    }
    let seen = from as usize + count;
    if next_from(set, from, count).is_some() { seen + PAGE as usize } else { seen }
}

fn title_ref(v: &Value) -> Option<TitleRef> {
    let vis = v.get("visuals")?;
    let meta = vis.get("metastringParts").filter(|m| m.as_object().is_some_and(|o| !o.is_empty()));
    let kind = if vis.get("episodeTitle").is_some() {
        Kind::Episode
    } else if meta.is_some_and(|m| m.get("runtime").is_some()) {
        Kind::Movie
    } else if meta.is_some() {
        Kind::Show
    } else {
        Kind::Unknown
    };
    let title = str_at(vis, "/title").or_else(|| str_at(vis, "/episodeTitle"))?.to_string();
    Some(TitleRef {
        id: entity_id(v)?,
        kind,
        title,
        poster: image(vis, &["tile", "thumbnail"], "1.78", POSTER),
        runtime_s: ms_to_s(vis.get("durationMs")).or_else(|| ms_to_s(meta.and_then(|m| m.pointer("/runtime/runtimeMs")))),
        bookmark_s: None,
    })
}

/// The page id of an item: the `browse` action's `pageId`, else `entity-` and the `playback`
/// action's `deeplinkId`, else `entity-` and the item id.
fn entity_id(v: &Value) -> Option<String> {
    let actions = v.get("actions").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let action = |t: &str, k: &str| actions.iter().find(|a| str_at(a, "/type") == Some(t)).and_then(|a| str_at(a, &format!("/{k}")));
    let raw = action("browse", "pageId").or_else(|| action("playback", "deeplinkId")).or_else(|| str_at(v, "/id"))?;
    let bare = raw.strip_prefix("entity-").unwrap_or(raw);
    (!bare.is_empty()).then(|| format!("entity-{bare}"))
}

/// The id of an episode (DEF-DSN-DEEPLINK 7.3): with only a `playback` action (no `browse`),
/// its `deeplinkId` as it is (no `entity-`), played with `getDeeplink` directly
/// (`disney_play::TitleRef::from_catalog_id`). Else `entity_id`.
fn episode_id(v: &Value) -> Option<String> {
    let actions = v.get("actions").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let has = |t: &str| actions.iter().any(|a| str_at(a, "/type") == Some(t));
    let deeplink = actions.iter().find(|a| str_at(a, "/type") == Some("playback")).and_then(|a| str_at(a, "/deeplinkId")).filter(|s| !s.is_empty());
    match deeplink {
        Some(d) if !has("browse") => Some(d.to_string()),
        _ => entity_id(v),
    }
}

/// Image of the first `kinds` entry in `visuals.artwork.standard` with `ratio` (research 6.2).
/// The image id must be letters, digits and `-` only, so the URL has nothing else in it.
fn image(visuals: &Value, kinds: &[&str], ratio: &str, (width, height): (u32, u32)) -> Option<Image> {
    let art = visuals.pointer("/artwork/standard")?;
    let id = kinds.iter().find_map(|k| art.get(*k).and_then(|a| a.get(ratio)).and_then(|a| str_at(a, "/imageId")))?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let url = format!("{IMAGE_BASE}{id}/scale?width={width}&aspectRatio={ratio}&format=jpeg");
    Some(Image { url, width, height })
}

fn description(visuals: Option<&Value>) -> Option<String> {
    let d = visuals?.get("description")?;
    ["medium", "brief", "full"].iter().find_map(|k| str_at(d, &format!("/{k}")).filter(|s| !s.is_empty())).map(str::to_string)
}

fn name_of(set: &Value) -> String {
    str_at(set, "/visuals/name").unwrap_or_default().to_string()
}

fn str_at<'a>(v: &'a Value, ptr: &str) -> Option<&'a str> {
    v.pointer(ptr).and_then(Value::as_str)
}

fn num_u32(v: Option<&Value>) -> Option<u32> {
    v.and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok())
}

/// A JSON number, or a string of digits only (`"3"`), as u32 (DEF-DSN-EPNUM). The bool is true
/// for a string. Any other type: None.
fn num_or_str_u32(v: Option<&Value>) -> Option<(u32, bool)> {
    match v? {
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok().map(|n| (n, true)),
        n => num_u32(Some(n)).map(|n| (n, false)),
    }
}

/// The episode number fields of a `getSeason` item, in order (DEF-DSN-EPNUM). [不確定] which
/// one the service sends: `episodeNumber` is the field of SG, the `SequenceNumber` names are
/// those of the older content API.
const EPISODE_FIELDS: [&str; 3] = ["/visuals/episodeNumber", "/visuals/episodeSequenceNumber", "/episodeSequenceNumber"];
/// The season number fields of a `getSeason` item, as `EPISODE_FIELDS`.
const SEASON_FIELDS: [&str; 3] = ["/visuals/seasonNumber", "/visuals/seasonSequenceNumber", "/seasonSequenceNumber"];

/// The first of `fields` (JSON pointers) with a number (`num_or_str_u32`).
fn first_field(item: &Value, fields: [&str; 3]) -> Option<(u32, bool)> {
    fields.iter().find_map(|f| num_or_str_u32(item.pointer(f)))
}

/// The string log line of `episodes` is written once per process (DEF-DSN-EPNUM step 5).
static STRING_NUMBER_LOGGED: AtomicBool = AtomicBool::new(false);

fn ms_to_s(v: Option<&Value>) -> Option<u32> {
    v.and_then(Value::as_u64).and_then(|ms| u32::try_from(ms / 1000).ok())
}

fn first_number(s: &str) -> Option<u32> {
    let digits: String = s.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Percent-encoding of a URL parameter (RFC 3986 unreserved characters stay).
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Mutex;

    /// A made-up token. It must never be in a URL, an error or a log line.
    const TOKEN: &str = "FAKE-TOKEN-9f8e7d6c5b4a";
    const U: &str = "00000000-0000-4000-8000-0000000000";

    fn fixture(name: &str) -> String {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/disney").join(name);
        std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
    }

    /// Endpoint table of the tests: some parameters in the path, some in the query (both forms
    /// exist in BAM SDK configs).
    fn endpoints() -> HashMap<String, String> {
        let base = "https://explore.test/explore/{version}";
        let common = "apiVersion={apiVersion}&region={region}&impliedMaturityRating={impliedMaturityRating}&kidsModeEnabled={kidsModeEnabled}&appLanguage={appLanguage}&partner={partner}";
        [
            ("getDeeplink", format!("{base}/getDeeplink?{common}")),
            ("getPage", format!("{base}/getPage/{{pageId}}?{common}")),
            ("getSet", format!("{base}/getSet/{{setId}}?{common}")),
            ("getSeason", format!("{base}/getSeason/{{seasonId}}?{common}")),
            ("search", format!("{base}/search?{common}")),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
    }

    struct Token(Res<String>);
    impl AccessToken for Token {
        fn access_token(&self) -> Res<String> {
            self.0.clone()
        }
    }

    type Reply = Result<(u16, String), String>;
    type Route = Box<dyn Fn(&str) -> Reply + Send + Sync>;
    type Seen = Arc<Mutex<Vec<(String, Vec<(String, String)>)>>>;

    /// Fake HTTP: `route` gives the reply for a URL; every request is recorded.
    struct Fake {
        route: Route,
        seen: Seen,
    }

    impl Http for Fake {
        fn get(&self, url: &str, headers: &[(String, String)]) -> Reply {
            self.seen.lock().unwrap().push((url.to_string(), headers.to_vec()));
            (self.route)(url)
        }
    }

    /// The fixture for a URL of `endpoints()`.
    fn fixtures(url: &str) -> Reply {
        let path = url.split('?').next().unwrap();
        let offset = url.split(['?', '&']).find_map(|p| p.strip_prefix("offset=")).unwrap_or("0");
        let ref_id = url.split(['?', '&']).find_map(|p| p.strip_prefix("refId=")).unwrap_or("");
        let name = if path.ends_with("/getDeeplink") {
            format!("deeplink_{ref_id}.json")
        } else if path.ends_with("/getPage/fake-home-page") {
            "page_home.json".into()
        } else if path.ends_with("/getPage/fake-series-page") {
            "page_shows.json".into()
        } else if path.ends_with("/getPage/fake-movies-page") {
            "page_movies.json".into()
        } else if path.ends_with("/getPage/fake-watchlist-page") {
            "page_watchlist.json".into()
        } else if path.ends_with("/getSet/set-series-popular") {
            format!("set_series_popular_{offset}.json")
        } else if path.ends_with(&format!("/getPage/entity-{U}12")) {
            "page_movie.json".into()
        } else if path.ends_with(&format!("/getPage/entity-{U}11")) {
            "page_series.json".into()
        } else if path.ends_with("/getSet/set-trending") {
            format!("set_trending_{offset}.json")
        } else if path.ends_with(&format!("/getSet/{CONTINUE_WATCHING_SET}")) {
            "set_continue_watching.json".into()
        } else if let Some(n) = path.split("/getSeason/season-fake-000").nth(1) {
            format!("season_{n}_{offset}.json")
        } else if path.ends_with("/search") {
            if url.contains("query=nothing") { "search_empty.json".into() } else { "search.json".into() }
        } else {
            return Ok((404, String::new()));
        };
        Ok((200, fixture(&name)))
    }

    struct T {
        cat: DisneyCatalog,
        seen: Seen,
        logs: Arc<Mutex<Vec<String>>>,
    }

    impl T {
        fn urls(&self) -> Vec<String> {
            self.seen.lock().unwrap().iter().map(|(u, _)| u.clone()).collect()
        }
        fn last_url(&self) -> String {
            self.urls().pop().unwrap()
        }
        fn count(&self) -> usize {
            self.seen.lock().unwrap().len()
        }
    }

    fn make(route: impl Fn(&str) -> Reply + Send + Sync + 'static, session: Session, token: Res<String>) -> T {
        let seen: Seen = Arc::default();
        let logs: Arc<Mutex<Vec<String>>> = Arc::default();
        let l = logs.clone();
        let http = Fake { route: Box::new(route), seen: seen.clone() };
        let cat = DisneyCatalog::with_parts(
            endpoints(),
            session,
            Box::new(Token(token)),
            Box::new(http),
            Arc::new(move |m| l.lock().unwrap().push(m.to_string())),
            vec![Duration::ZERO; 3],
        );
        T { cat, seen, logs }
    }

    fn t() -> T {
        make(fixtures, Session::default(), Ok(TOKEN.into()))
    }

    fn ids(items: &[TitleRef]) -> Vec<String> {
        items.iter().map(|i| i.id.clone()).collect()
    }

    fn e(n: u32) -> String {
        format!("entity-{U}{n:02}")
    }

    #[test]
    fn home_rows_names_ranks_ids() {
        let t = t();
        let h = t.cat.home(10, 20).unwrap();
        assert_eq!(h.generation, 1);
        let got: Vec<(usize, &str, &str, usize)> = h.rows.iter().map(|r| (r.rank, r.context.as_str(), r.name.as_str(), r.length)).collect();
        // Hero (rank 0), the empty row (3) and the brand row (4) are left out.
        assert_eq!(
            got,
            [
                (1, "continueWatching", "Continue Watching", 2),
                (2, "standard_compact_list", "Trending", 5),
                (5, "standard_compact_list", "New Movies", 2 + PAGE as usize),
            ]
        );
        assert_eq!(h.rows[0].id, RowId { generation: 1, list_id: CONTINUE_WATCHING_SET.into() });
        assert_eq!(h.rows[1].id.list_id, "set-trending");
        assert_eq!(ids(&h.rows[0].items), [e(11), e(12)]);
        assert_eq!(ids(&h.rows[1].items), [e(21), e(22), e(23)]);
        let titles: Vec<&str> = h.rows[1].items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Fake Trending 1", "Fake Trending 2", "Fake Trending 3"]);
        let kinds: Vec<Kind> = h.rows[1].items.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, [Kind::Movie, Kind::Show, Kind::Movie]);
        assert_eq!(h.rows[1].items[0].runtime_s, Some(6000));
        // 2 requests: deeplink, then the home page with the limits.
        let urls = t.urls();
        assert_eq!(urls.len(), 2);
        assert!(urls[0].starts_with("https://explore.test/explore/v1.10/getDeeplink?"), "{}", urls[0]);
        assert!(urls[0].ends_with("&refId=home&refIdType=deeplinkId&action=browse"), "{}", urls[0]);
        assert!(urls[1].contains("/getPage/fake-home-page?"), "{}", urls[1]);
        assert!(urls[1].ends_with("&disableSmartFocus=true&limit=20&enhancedContainersLimit=10"), "{}", urls[1]);
        // A second home is a new generation.
        assert_eq!(t.cat.home(10, 20).unwrap().generation, 2);
    }

    #[test]
    fn home_limits_rows_and_items() {
        let h = t().cat.home(2, 2).unwrap();
        assert_eq!(h.rows.len(), 2);
        assert_eq!(ids(&h.rows[1].items), [e(21), e(22)]);
        assert_eq!(h.rows[1].length, 5, "length is the whole row");
    }

    #[test]
    fn row_paging_has_more_and_offset() {
        let t = t();
        let h = t.cat.home(10, 20).unwrap();
        let row = &h.rows[1];
        let RowOutcome::Page(p0) = t.cat.row_op(row, 0, 10, 20).unwrap() else { panic!("not a page") };
        assert_eq!((ids(&p0.items), p0.next), (vec![e(21), e(22), e(23)], Some(3)));
        assert!(t.last_url().contains("/getSet/set-trending?"));
        assert!(t.last_url().ends_with(&format!("&limit={PAGE}&offset=0")), "{}", t.last_url());
        let RowOutcome::Page(p1) = t.cat.row_op(row, 3, 10, 20).unwrap() else { panic!("not a page") };
        assert_eq!((ids(&p1.items), p1.next), (vec![e(24), e(25)], None));
        assert!(t.last_url().ends_with("&offset=3"), "{}", t.last_url());
        let titles: Vec<&str> = p1.items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Fake Trending 4", "Fake Trending 5"]);
    }

    #[test]
    fn details_movie() {
        let t = t();
        let d = t.cat.details(&e(12)).unwrap();
        assert_eq!((d.id.as_str(), d.kind, d.title.as_str()), (e(12).as_str(), Kind::Movie, "Fake Movie Two"));
        assert_eq!(d.synopsis, "Medium fake synopsis of the movie.");
        assert_eq!((d.year, d.maturity.as_deref(), d.runtime_s), (Some(2021), Some("PG-13"), Some(6000)));
        assert_eq!((d.season_count, d.episode_count), (None, None));
        let bd = d.backdrop.unwrap();
        assert_eq!((bd.width, bd.height), BACKDROP);
        assert!(bd.url.contains("/FAKEBG12/scale?"), "{}", bd.url);
        assert!(t.last_url().contains(&format!("/getPage/entity-{U}12?")), "{}", t.last_url());
    }

    #[test]
    fn details_show_and_seasons() {
        let t = t();
        let d = t.cat.details(&e(11)).unwrap();
        assert_eq!((d.kind, d.title.as_str(), d.year, d.runtime_s), (Kind::Show, "Fake Series One", Some(2019), None));
        assert_eq!((d.season_count, d.episode_count), (Some(2), Some(7)));
        let s = t.cat.seasons(&e(11)).unwrap();
        let got: Vec<(&str, u32, &str, u32)> = s.iter().map(|s| (s.id.as_str(), s.number, s.short_name.as_str(), s.episode_count)).collect();
        assert_eq!(got, [("season-fake-0001", 1, "Season 1", 5), ("season-fake-0002", 2, "Season 2", 2)]);
        // A movie has no seasons.
        assert!(t.cat.seasons(&e(12)).unwrap().is_empty());
    }

    /// DEF-DSN-SHOWKIND T7: a show page whose `metastringParts` also has `runtime` is a show
    /// (the `episodes` container wins over `runtime`).
    #[test]
    fn details_show_with_runtime_is_show() {
        let mut page: Value = serde_json::from_str(&fixture("page_series.json")).unwrap();
        page.pointer_mut("/data/page/visuals/metastringParts").unwrap().as_object_mut().unwrap().insert("runtime".into(), serde_json::json!({ "runtimeMs": 4061000 }));
        let body = page.to_string();
        let series = format!("/getPage/entity-{U}11");
        let t = make(move |url| if url.split('?').next().unwrap().ends_with(&series) { Ok((200, body.clone())) } else { fixtures(url) }, Session::default(), Ok(TOKEN.into()));
        let d = t.cat.details(&e(11)).unwrap();
        assert_eq!((d.kind, d.season_count, d.runtime_s), (Kind::Show, Some(2), Some(4061)));
        assert_eq!(t.cat.seasons(&e(11)).unwrap().len(), 2);
    }

    /// Review N2: the details page of a show asks `details` and `seasons` of the same entity at
    /// the same time; that is one `getPage`. Another entity, or the same one after `PAGE_TTL`, is
    /// a new request.
    #[test]
    fn entity_page_kept_30_s() {
        let t = t();
        std::thread::scope(|s| {
            let a = s.spawn(|| t.cat.details(&e(11)).unwrap());
            let b = s.spawn(|| t.cat.seasons(&e(11)).unwrap());
            assert_eq!(a.join().unwrap().season_count, Some(2));
            assert_eq!(b.join().unwrap().len(), 2);
        });
        assert_eq!(t.count(), 1, "one getPage for details and seasons");
        t.cat.details(&e(11)).unwrap();
        assert_eq!(t.count(), 1);
        t.cat.details(&e(12)).unwrap();
        assert_eq!(t.count(), 2, "another entity");
        // Older than PAGE_TTL: asked again.
        for (at, _) in t.cat.pages.lock().unwrap().values_mut() {
            *at = Instant::now().checked_sub(PAGE_TTL).unwrap();
        }
        t.cat.seasons(&e(11)).unwrap();
        assert_eq!(t.count(), 3);
        // An error is not kept.
        let f = make(|_| Err("request failed".into()), Session::default(), Ok(TOKEN.into()));
        assert!(f.cat.details(&e(11)).is_err());
        assert!(f.cat.pages.lock().unwrap().is_empty());
    }

    /// M3: the region of the session comes from the access token's claims; none: US.
    #[test]
    fn session_region_from_token() {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine;
        let jwt = |claims: serde_json::Value| format!("eyJhbGciOiJub25lIn0.{}.sig", URL_SAFE_NO_PAD.encode(claims.to_string()));
        let both = serde_json::json!({"context": {"active_session": {"portability_location": {"country_code": "tw"}, "location": {"country_code": "JP"}}}});
        assert_eq!(Session::from_token(&jwt(both)).region.as_deref(), Some("TW"));
        let loc = serde_json::json!({"context": {"location": {"country_code": "JP"}}});
        assert_eq!(Session::from_token(&jwt(loc)).region.as_deref(), Some("JP"));
        assert_eq!(Session::from_token(&jwt(serde_json::json!({"region": "SG"}))).region.as_deref(), Some("SG"));
        for bad in [jwt(serde_json::json!({"region": "USA"})), jwt(serde_json::json!({"sub": "x"})), "not-a-jwt".into(), "a.%%%.b".into()] {
            assert_eq!(Session::from_token(&bad), Session::default(), "{bad}");
        }
        // The URL uses the token's region.
        let s = Session::from_token(&jwt(serde_json::json!({"region": "TW"})));
        let c = DisneyCatalog::new(HashMap::from([("getSet".into(), "https://x/{region}/".into())]), s, Box::new(NoToken));
        assert_eq!(c.url("getSet", &[], &[]).unwrap(), "https://x/TW/");
    }

    struct NoToken;
    impl AccessToken for NoToken {
        fn access_token(&self) -> Res<String> {
            Err(CatalogError::Network)
        }
    }

    #[test]
    fn episodes_paging() {
        let t = t();
        let p0 = t.cat.episodes("season-fake-0001", 0).unwrap();
        assert_eq!(p0.items.len(), 3);
        assert_eq!(p0.next, Some(3));
        assert!(t.last_url().contains("/getSeason/season-fake-0001?"));
        assert!(t.last_url().ends_with(&format!("&limit={PAGE}&offset=0")), "{}", t.last_url());
        let p1 = t.cat.episodes("season-fake-0001", 3).unwrap();
        assert_eq!((p1.items.len(), p1.next), (2, None));
        let all: Vec<(String, u32, u32, &str)> = p0.items.iter().chain(&p1.items).map(|e| (e.id.clone(), e.season, e.number, e.title.as_str())).collect();
        assert_eq!(
            all,
            [
                (e(51), 1, 1, "Fake Episode 1"),
                (e(52), 1, 2, "Fake Episode 2"),
                (e(53), 1, 3, "Fake Episode 3"),
                (e(54), 1, 4, "Fake Episode 4"),
                (e(55), 1, 5, "Fake Episode 5"),
            ]
        );
        // The count equals the season's episode count.
        let s = t.cat.seasons(&e(11)).unwrap();
        assert_eq!(all.len() as u32, s[0].episode_count);
        let s2 = t.cat.episodes("season-fake-0002", 0).unwrap();
        assert_eq!((s2.items.len() as u32, s2.next), (s[1].episode_count, None));
        assert_eq!(p0.items[0].runtime_s, Some(2700));
        assert!(p0.items[0].still.as_ref().unwrap().url.contains("/FAKEEP51/"));
        // UX-DETAILS: no description in the fixture: no synopsis; no progress data.
        assert!(p0.items.iter().all(|e| e.synopsis.is_none() && e.bookmark_s.is_none()));
    }

    /// DEF-DSN-EPNUM: number fields of other names and types (triage 5, acceptance 1).
    #[test]
    fn episode_number_fields() {
        let t = t();
        let p = t.cat.episodes("season-fake-0003", 0).unwrap();
        let got: Vec<(u32, u32)> = p.items.iter().map(|e| (e.season, e.number)).collect();
        // A string "2"; `visuals.episodeSequenceNumber`; the item's `episodeSequenceNumber`;
        // a bool `episodeNumber` is not a number, the next field (a string "9") is used.
        assert_eq!(got, [(1, 2), (1, 7), (1, 8), (1, 9)]);
        let logs = t.logs.lock().unwrap();
        assert!(!logs.iter().any(|l| l.contains("by position")), "{logs:?}");
        // Once per process (a static flag): this holds only while no other test reads a
        // string episode number. A new test with one must change this assertion.
        assert_eq!(logs.iter().filter(|l| *l == "[disney] getSeason: episode number is a string").count(), 1, "{logs:?}");
        drop(logs);
        t.cat.episodes("season-fake-0003", 0).unwrap();
        assert_eq!(t.logs.lock().unwrap().iter().filter(|l| l.contains("is a string")).count(), 1);
    }

    /// DEF-DSN-EPNUM: no number fields: the position in the season (`from` + raw index + 1) and
    /// the season of the season name. The log line has field names only.
    #[test]
    fn episode_number_by_position() {
        let t = t();
        let p = t.cat.episodes("season-fake-0004", 3).unwrap();
        let got: Vec<(u32, u32)> = p.items.iter().map(|e| (e.season, e.number)).collect();
        assert_eq!(got, [(2, 4), (2, 5), (2, 6)]);
        let logs = t.logs.lock().unwrap();
        let line = logs.iter().find(|l| l.contains("by position")).expect("by position line");
        assert_eq!(line, "[disney] getSeason: episode number by position (3/3), visuals keys: durationMs,episodeTitle,title");
        assert!(!line.contains("Fake") && !line.contains("1800000"), "no values: {line}");
        assert!(!logs.iter().any(|l| l.contains("is a string")), "{logs:?}");
    }

    /// DEF-DSN-EPNUM: a skipped item (no id) still counts, so the third item is episode 3.
    #[test]
    fn episode_number_position_counts_skipped() {
        let t = t();
        let p = t.cat.episodes("season-fake-0005", 0).unwrap();
        let got: Vec<(String, u32, u32)> = p.items.iter().map(|e| (e.id.clone(), e.season, e.number)).collect();
        assert_eq!(got, [(e(91), 1, 1), (e(93), 1, 3)]);
        assert!(t.logs.lock().unwrap().iter().any(|l| l.contains("episode number by position (2/2)")));
    }

    #[test]
    fn number_or_string() {
        let n = |j: Value| num_or_str_u32(Some(&j));
        assert_eq!(n(serde_json::json!(3)), Some((3, false)));
        assert_eq!(n(serde_json::json!("3")), Some((3, true)));
        for bad in [serde_json::json!(""), serde_json::json!("3a"), serde_json::json!("-1"), serde_json::json!(" 3"), serde_json::json!(-1), serde_json::json!(1.5), serde_json::json!(true), Value::Null, serde_json::json!("99999999999")] {
            assert_eq!(n(bad.clone()), None, "{bad}");
        }
        assert_eq!(num_or_str_u32(None), None);
    }

    #[test]
    fn search_results() {
        let t = t();
        let p = t.cat.search("  fake title ", 0).unwrap();
        assert_eq!((ids(&p.items), p.next), (vec![e(22), e(12), e(41)], None));
        let titles: Vec<&str> = p.items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Fake Trending 2", "Fake Movie Two", "Fake New 1"]);
        assert!(t.last_url().ends_with("&query=fake%20title"), "{}", t.last_url());
        assert!(t.cat.search("nothing", 0).unwrap().items.is_empty());
        let n = t.count();
        assert!(t.cat.search("  ", 0).unwrap().items.is_empty());
        assert!(t.cat.search("fake", 1).unwrap().items.is_empty());
        assert_eq!(t.count(), n, "no request for an empty term or a later page");
    }

    #[test]
    fn continue_watching_row() {
        let t = t();
        let r = t.cat.continue_watching().unwrap().unwrap();
        assert_eq!((r.context.as_str(), r.name.as_str(), r.length), ("continueWatching", "Continue Watching", 2));
        assert_eq!(r.id.list_id, CONTINUE_WATCHING_SET);
        assert_eq!(ids(&r.items), [e(11), e(12)]);
        assert!(t.last_url().contains(&format!("/getSet/{CONTINUE_WATCHING_SET}?")), "{}", t.last_url());
        let empty = make(|_| Ok((200, fixture("set_empty.json"))), Session::default(), Ok(TOKEN.into()));
        assert_eq!(empty.cat.continue_watching().unwrap(), None);
    }

    #[test]
    fn session_values_and_defaults_in_urls() {
        let t = t();
        t.cat.search("x", 0).unwrap();
        let u = t.last_url();
        assert!(u.contains("apiVersion=5.1&region=US&impliedMaturityRating=1850&kidsModeEnabled=false&appLanguage=en-US&partner=disney"), "{u}");
        // The profile values come from the account query of the token, not from `new` (TD-DSN-KIDS).
        struct Me;
        impl AccessToken for Me {
            fn access_token(&self) -> Res<String> {
                Ok(TOKEN.into())
            }
            fn account_query(&self, _op: &str, _query: &str) -> Res<Value> {
                Ok(serde_json::from_str(&fixture("profile_me_kids.json")).unwrap())
            }
        }
        let s = Session { region: Some("TW".into()), implied_maturity_rating: Some(1), kids_mode: Some(false), app_language: Some("zh-Hant".into()) };
        let seen: Seen = Arc::default();
        let c = DisneyCatalog::with_parts(endpoints(), s, Box::new(Me), Box::new(Fake { route: Box::new(fixtures), seen: seen.clone() }), Arc::new(|_| {}), vec![]);
        c.search("x", 0).unwrap();
        let u = seen.lock().unwrap().last().unwrap().0.clone();
        assert!(u.contains("region=TW&impliedMaturityRating=1050&kidsModeEnabled=true&appLanguage=zh-Hant&"), "{u}");
    }

    #[test]
    fn endpoint_errors() {
        let t = t();
        let mut eps = endpoints();
        eps.insert("getSet".into(), "https://explore.test/{version}/getSet/{setId}/{unknownParam}".into());
        eps.remove("search");
        let c = DisneyCatalog::with_parts(eps, Session::default(), Box::new(Token(Ok(TOKEN.into()))), Box::new(Fake { route: Box::new(fixtures), seen: t.seen.clone() }), Arc::new(|_| {}), vec![]);
        assert_eq!(c.continue_watching(), Err(CatalogError::Api("getSet: endpoint template has an unknown parameter".into())));
        assert_eq!(c.search("x", 0), Err(CatalogError::Api("search: endpoint not configured".into())));
        assert_eq!(t.count(), 0, "no request with a bad URL");
    }

    #[test]
    fn posters_have_no_token() {
        let t = t();
        let h = t.cat.home(10, 20).unwrap();
        let mut urls: Vec<String> = h.rows.iter().flat_map(|r| &r.items).filter_map(|i| i.poster.as_ref()).map(|p| p.url.clone()).collect();
        urls.extend(t.cat.details(&e(12)).unwrap().backdrop.map(|b| b.url));
        urls.extend(t.cat.episodes("season-fake-0001", 0).unwrap().items.into_iter().filter_map(|e| e.still).map(|s| s.url));
        assert_eq!(urls.len(), 7 + 1 + 3);
        for u in &urls {
            assert!(u.starts_with(IMAGE_BASE), "{u}");
            assert!(!u.contains(TOKEN) && !u.to_ascii_lowercase().contains("token") && !u.contains("Bearer"), "{u}");
        }
        assert_eq!(
            h.rows[1].items[0].poster.as_ref().unwrap().url,
            format!("{IMAGE_BASE}FAKEIMG21/scale?width=665&aspectRatio=1.78&format=jpeg")
        );
        // An image id with other characters gives no image.
        let v: Value = serde_json::json!({"artwork": {"standard": {"tile": {"1.78": {"imageId": "x?token=1"}}}}});
        assert_eq!(image(&v, &["tile"], "1.78", POSTER), None);
    }

    /// REQ-MSV-064: Chrome on Linux, no other device identity.
    #[test]
    fn request_headers_chrome_linux() {
        let t = t();
        t.cat.home(10, 20).unwrap();
        let seen = t.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        let other_os = ["andr", "oid"].concat();
        for (_, h) in seen.iter() {
            let get = |k: &str| h.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str()).unwrap();
            let ua = get("User-Agent");
            assert_eq!(ua, crate::disney_auth::USER_AGENT, "same UA as the login requests");
            assert!(ua.contains("Linux") && ua.contains("Chrome"), "{ua}");
            assert!(!ua.to_ascii_lowercase().contains(&other_os), "{ua}");
            assert!(!get("x-bamsdk-platform").contains(&other_os));
            assert_eq!(get("x-bamsdk-platform"), SDK_PLATFORM);
            assert_eq!(get("Authorization"), format!("Bearer {TOKEN}"));
            // Issue #188 acceptance 2: after the login, the home page's `X-Request-Yp-Id`.
            assert_eq!(get("X-Request-Yp-Id"), crate::disney_auth::YP_SERVICE_ID_HOME);
            assert_ne!(get("X-Request-Yp-Id"), crate::disney_auth::YP_SERVICE_ID);
            assert_eq!(get("X-Request-ID").len(), 36);
            for (k, v) in h.iter().filter(|(k, _)| k != "Authorization") {
                assert!(!v.contains(TOKEN), "token in header {k}");
            }
        }
    }

    /// REQ-MSV-061: errors and log lines never have the token (network errors, HTTP errors,
    /// service errors, bad JSON).
    #[test]
    fn token_not_in_errors_or_logs() {
        let mut errors = Vec::new();
        let routes: Vec<Route> = vec![
            Box::new(|_| Err("request failed".into())),
            Box::new(|_| Ok((401, String::new()))),
            Box::new(|_| Ok((500, String::new()))),
            Box::new(|_| Ok((200, fixture("error.json")))),
            Box::new(|_| Ok((200, format!("not json {TOKEN}")))),
        ];
        let mut logs = Vec::new();
        for r in routes {
            let t = make(r, Session::default(), Ok(TOKEN.into()));
            errors.push(t.cat.home(5, 5).unwrap_err());
            errors.push(t.cat.details(&e(12)).unwrap_err());
            // The lookup of the profile values (not supported by `Token`) is tested apart.
            logs.extend(t.logs.lock().unwrap().iter().filter(|l| !l.contains("session")).cloned());
        }
        assert_eq!(errors[0], CatalogError::Network);
        assert_eq!(errors[2], CatalogError::NotLoggedIn(LOGIN));
        assert_eq!(errors[2].to_string(), "catalog: not logged in (run `omniplay login disney`)");
        assert_eq!(errors[4], CatalogError::Api("getDeeplink: HTTP 500".into()));
        assert_eq!(errors[6], CatalogError::Api("getDeeplink: error fake.error.code".into()));
        assert_eq!(errors[8], CatalogError::Parse("getDeeplink: response is not JSON".into()));
        assert_eq!(logs.len(), 2 * 4, "3 retries and a give-up line, for 2 calls");
        assert!(logs[0].starts_with("[disney] getDeeplink: request failed, retry 1/3"), "{}", logs[0]);
        let text = format!("{errors:?} {}", errors.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ")) + &logs.join("\n");
        assert!(!text.contains(TOKEN), "{text}");
        assert!(!text.contains("fake failure message"), "service message text is not kept");
    }

    #[test]
    fn token_error_sends_nothing() {
        let t = make(fixtures, Session::default(), Err(CatalogError::NotLoggedIn(LOGIN)));
        assert_eq!(t.cat.home(5, 5), Err(CatalogError::NotLoggedIn(LOGIN)));
        assert_eq!(t.cat.search("x", 0), Err(CatalogError::NotLoggedIn(LOGIN)));
        assert_eq!(t.count(), 0);
    }

    #[test]
    fn entity_ids() {
        let v = |j: Value| entity_id(&j);
        assert_eq!(v(serde_json::json!({"id": "x", "actions": [{"type": "browse", "pageId": "entity-a"}]})), Some("entity-a".into()));
        assert_eq!(v(serde_json::json!({"id": "x", "actions": [{"type": "playback", "deeplinkId": "b"}]})), Some("entity-b".into()));
        assert_eq!(v(serde_json::json!({"id": "c"})), Some("entity-c".into()));
        assert_eq!(v(serde_json::json!({"id": "entity-"})), None);
        assert_eq!(v(serde_json::json!({})), None);
        // DEF-DSN-DEEPLINK 7.5 case 5: an episode with only a playback action keeps the bare
        // deeplinkId; with a browse action, the page id.
        let e = |j: Value| episode_id(&j);
        assert_eq!(e(serde_json::json!({"id": "x", "actions": [{"type": "playback", "deeplinkId": "d1"}]})), Some("d1".into()));
        assert_eq!(e(serde_json::json!({"id": "x", "actions": [{"type": "browse", "pageId": "entity-a"}, {"type": "playback", "deeplinkId": "d1"}]})), Some("entity-a".into()));
        assert_eq!(e(serde_json::json!({"id": "c"})), Some("entity-c".into()));
    }

    // ---- top bar pages (UX-NAV-DSN)

    fn rows_of(h: &Home) -> Vec<(usize, &str, &str, usize, Vec<String>)> {
        h.rows.iter().map(|r| (r.rank, r.context.as_str(), r.name.as_str(), r.length, ids(&r.items))).collect()
    }

    /// Lead decision 1: the 3 pages, no request (no lookup either: `Token` has none).
    #[test]
    fn pages_sends_no_request() {
        let t = t();
        assert_eq!(t.cat.pages(), [NavPage::Shows, NavPage::Movies, NavPage::My]);
        assert_eq!(t.count(), 0);
        assert!(t.logs.lock().unwrap().is_empty());
    }

    /// Lead decision 2: the other pages are `Unsupported`, with no request.
    #[test]
    fn other_pages_unsupported() {
        let t = t();
        for k in [NavPage::New, NavPage::Languages] {
            assert_eq!(t.cat.page(k, 10, 20), Err(PageError::Unsupported), "{k:?}");
            assert_eq!(page_ref(k), None);
        }
        assert_eq!(t.count(), 0);
    }

    /// The 3 pages: the `refId` of each, the rows and titles of the fake pages. Hero, brand and
    /// empty rows are left out (lead decision 3); the home URLs do not change.
    #[test]
    fn page_urls_rows_and_titles() {
        let t = t();
        let deeplink = |n: usize| t.urls()[n].clone();
        let shows = t.cat.page(NavPage::Shows, 10, 20).unwrap();
        assert_eq!(shows.billboard, None);
        assert_eq!(
            rows_of(&shows),
            [
                (1, "standard_compact_list", "Fake Popular Series", 2 + PAGE as usize, vec![e(61), e(62)]),
                (3, "standard_compact_list", "Fake Drama Series", 1, vec![e(63)]),
            ]
        );
        assert!(shows.rows.iter().flat_map(|r| &r.items).all(|i| i.kind == Kind::Show && i.poster.is_some()));
        assert_eq!(shows.rows[0].items[0].title, "Fake Series 1");
        assert_eq!(shows.rows[0].id.list_id, "set-series-popular");
        assert!(deeplink(0).starts_with("https://explore.test/explore/v1.10/getDeeplink?"), "{}", deeplink(0));
        assert!(deeplink(0).ends_with("&refId=series&refIdType=deeplinkId&action=browse"), "{}", deeplink(0));
        assert!(t.urls()[1].contains("/getPage/fake-series-page?"), "{}", t.urls()[1]);
        assert!(t.urls()[1].ends_with("&disableSmartFocus=true&limit=20&enhancedContainersLimit=10"), "{}", t.urls()[1]);

        let movies = t.cat.page(NavPage::Movies, 10, 20).unwrap();
        assert_eq!(rows_of(&movies), [(1, "standard_compact_list", "Fake New Movies", 2, vec![e(71), e(72)])]);
        assert!(movies.rows[0].items.iter().all(|i| i.kind == Kind::Movie && i.runtime_s == Some(5400)));
        assert!(deeplink(2).ends_with("&refId=movies&refIdType=deeplinkId&action=browse"), "{}", deeplink(2));
        assert!(t.urls()[3].contains("/getPage/fake-movies-page?"), "{}", t.urls()[3]);

        // Lead decision 6: the watchlist rows as the service gives them (one row here).
        let my = t.cat.page(NavPage::My, 10, 20).unwrap();
        assert_eq!(rows_of(&my), [(0, "watchlist", "Fake Watchlist", 3, vec![e(11), e(12), e(22)])]);
        let kinds: Vec<Kind> = my.rows[0].items.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, [Kind::Show, Kind::Movie, Kind::Show]);
        assert!(deeplink(4).ends_with("&refId=watchlist&refIdType=deeplinkId&action=browse"), "{}", deeplink(4));
        assert!(t.urls()[5].contains("/getPage/fake-watchlist-page?"), "{}", t.urls()[5]);
        assert_eq!(t.count(), 6, "2 requests per page");

        // Each page is a new generation; the home after the pages has its own URLs.
        assert!(shows.generation < movies.generation && movies.generation < my.generation);
        t.cat.home(10, 20).unwrap();
        let urls = t.urls();
        assert!(urls[6].ends_with("&refId=home&refIdType=deeplinkId&action=browse"), "{}", urls[6]);
        assert!(urls[7].contains("/getPage/fake-home-page?"), "{}", urls[7]);
        // The limits apply to a page as to the home.
        let small = t.cat.page(NavPage::Shows, 1, 1).unwrap();
        assert_eq!(rows_of(&small), [(1, "standard_compact_list", "Fake Popular Series", 2 + PAGE as usize, vec![e(61)])]);
        assert!(t.last_url().ends_with("&limit=1&enhancedContainersLimit=1"), "{}", t.last_url());
    }

    /// Lead decision 6: an empty watchlist is a page with no rows, not an error.
    #[test]
    fn empty_watchlist_is_no_rows() {
        let t = make(
            |u| if u.split('?').next().unwrap().ends_with("/getPage/fake-watchlist-page") { Ok((200, fixture("page_watchlist_empty.json"))) } else { fixtures(u) },
            Session::default(),
            Ok(TOKEN.into()),
        );
        let my = t.cat.page(NavPage::My, 10, 20).unwrap();
        assert!(my.rows.is_empty());
        assert_eq!(t.count(), 2);
    }

    /// Errors of a page are `Failed` with the catalog error; a token error sends nothing.
    #[test]
    fn page_errors() {
        let t = make(|_| Ok((500, String::new())), Session::default(), Ok(TOKEN.into()));
        assert_eq!(t.cat.page(NavPage::Shows, 10, 20), Err(PageError::Failed(CatalogError::Api("getDeeplink: HTTP 500".into()))));
        let t = make(fixtures, Session::default(), Err(CatalogError::NotLoggedIn(LOGIN)));
        assert_eq!(t.cat.page(NavPage::My, 10, 20), Err(PageError::Failed(CatalogError::NotLoggedIn(LOGIN))));
        assert_eq!(t.count(), 0);
    }

    /// Lead decision 5: a row of a page pages with `getSet` of its set only. Set ids do not
    /// expire: never `StaleRow` or `Refreshed`, and neither the home nor the page is fetched
    /// again; an error comes back as it is.
    #[test]
    fn page_row_pages_with_its_set_only() {
        let t = t();
        let shows = t.cat.page(NavPage::Shows, 10, 20).unwrap();
        let n = t.count();
        let RowOutcome::Page(p) = t.cat.row_op(&shows.rows[0], 2, 10, 20).unwrap() else { panic!("not a page") };
        assert_eq!((ids(&p.items), p.next), (vec![e(64)], None));
        let urls = t.urls();
        assert_eq!(urls.len(), n + 1, "one request");
        assert!(urls[n].contains("/getSet/set-series-popular?") && urls[n].ends_with(&format!("&limit={PAGE}&offset=2")), "{}", urls[n]);
        // A row of an older page (a later page or home came since) still pages with its set.
        t.cat.page(NavPage::Shows, 10, 20).unwrap();
        t.cat.home(10, 20).unwrap();
        let n = t.count();
        assert!(matches!(t.cat.row_op(&shows.rows[0], 2, 10, 20), Ok(RowOutcome::Page(_))));
        assert_eq!(t.count(), n + 1);
        assert!(t.last_url().contains("/getSet/set-series-popular?"));
        // An error of the set: returned, no other request.
        let down = make(|u| if u.contains("/getSet/") { Ok((500, String::new())) } else { fixtures(u) }, Session::default(), Ok(TOKEN.into()));
        let shows = down.cat.page(NavPage::Shows, 10, 20).unwrap();
        let n = down.count();
        assert_eq!(down.cat.row_op(&shows.rows[0], 2, 10, 20), Err(CatalogError::Api("getSet: HTTP 500".into())));
        assert_eq!(down.count(), n + 1);
        assert!(down.urls()[n..].iter().all(|u| u.contains("/getSet/set-series-popular?")));
    }

    // ---- profiles (D1-PROFILE)

    const PIN: &str = "4719";
    const BAD_PIN: &str = "8302";
    const ACCESS1: &str = "FAKE-PRF-ACCESS-1";
    const REFRESH1: &str = "FAKE-PRF-REFRESH-1";
    const ACCESS_R: &str = "FAKE-PRF-ACCESS-R";
    const REFRESH_R: &str = "FAKE-PRF-REFRESH-R";
    const NEW_ACCESS: &str = "FAKE-SWITCH-ACCESS-D2";
    const NEW_REFRESH: &str = "FAKE-SWITCH-REFRESH-D2";
    const API_KEY: &str = "FAKE-PRF-APIKEY";
    const PRF: [&str; 4] = ["FAKEPRF-D-0001", "FAKEPRF-D-0002", "FAKEPRF-D-0003", "FAKEPRF-D-0004"];
    const NAMES: [&str; 4] = ["Fake Adult", "Fake Locked", "Fake Kid", "Fake No Attributes"];
    const NOW: u64 = 1_800_000_000;

    fn now() -> u64 {
        NOW
    }

    /// Fake GraphQL transport of the login: answers in order from a script of (operation,
    /// status, body); records the URL, the `Authorization` header and the body of each request.
    #[derive(Default)]
    struct Gql {
        script: Mutex<std::collections::VecDeque<(&'static str, u16, String)>>,
        seen: Mutex<Vec<(String, String, String)>>,
    }

    impl Gql {
        fn left(&self) -> usize {
            self.script.lock().unwrap().len()
        }
        fn bodies(&self, op: &str) -> Vec<Value> {
            let seen = self.seen.lock().unwrap();
            seen.iter().filter(|(u, _, _)| u.ends_with(&format!("operationName={op}"))).map(|(_, _, b)| serde_json::from_str(b).unwrap()).collect()
        }
        fn auth(&self, op: &str) -> Vec<String> {
            let seen = self.seen.lock().unwrap();
            seen.iter().filter(|(u, _, _)| u.ends_with(&format!("operationName={op}"))).map(|(_, a, _)| a.clone()).collect()
        }
    }

    impl disney_auth::Http for Arc<Gql> {
        fn send(&self, req: &disney_auth::Req) -> anyhow::Result<disney_auth::Resp> {
            let auth = req.header("Authorization").unwrap_or_default().to_string();
            self.seen.lock().unwrap().push((req.url.clone(), auth, req.body.clone().unwrap_or_default()));
            let (op, status, body) = self.script.lock().unwrap().pop_front().unwrap_or(("(none)", 500, String::new()));
            assert!(req.url.ends_with(&format!("?operationName={op}")), "unexpected request {} (want {op})", req.url);
            Ok(disney_auth::Resp { status, body })
        }
    }

    fn web() -> disney_auth::WebClient {
        disney_auth::WebClient { client_id: "fake-client".into(), app_version: "1.0.0".into(), api_key: disney_auth::Secret::new(API_KEY) }
    }

    fn auth_endpoints() -> disney_auth::Endpoints {
        let e = |n: &str| disney_auth::Endpoint { href: format!("https://orchestration.test/{n}"), headers: Vec::new() };
        disney_auth::Endpoints { register: e("register"), exchange: e("exchange"), refresh: e("refresh"), query: e("graphql") }
    }

    fn refresh_ok() -> String {
        json!({"data": {"refreshToken": {"activeSession": {"sessionId": "s"}}}, "extensions": {"sdk": {"token": {"accessToken": ACCESS_R, "refreshToken": REFRESH_R, "expiresIn": 3600}}}}).to_string()
    }

    struct P {
        cat: DisneyCatalog,
        gql: Arc<Gql>,
        seen: Seen,
        logs: Arc<Mutex<Vec<String>>>,
        path: PathBuf,
        /// Catalog requests answer a connection error while true.
        down: Arc<std::sync::atomic::AtomicBool>,
        /// Set: the next home `getPage` says so on the first sender, then waits for the second.
        page_hold: PageHold,
    }

    type PageHold = Arc<Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>>;

    impl P {
        fn tokens(&self) -> (String, String) {
            let t = disney_auth::load_tokens(&self.path).unwrap();
            (t.access.expose().to_string(), t.refresh.expose().to_string())
        }
        fn catalog_auth(&self) -> Vec<String> {
            let seen = self.seen.lock().unwrap();
            seen.iter().map(|(_, h)| h.iter().find(|(k, _)| k == "Authorization").unwrap().1.clone()).collect()
        }
        fn gets(&self) -> usize {
            self.seen.lock().unwrap().len()
        }
    }

    /// A catalog with `LoginToken` on a login data file (`ACCESS1`, valid 1 hour) and the fake
    /// GraphQL `script`.
    fn pfake(name: &str, script: Vec<(&'static str, u16, String)>) -> P {
        let dir = std::env::temp_dir().join(format!("omniplay-dprf-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("login.json");
        let t = disney_auth::Tokens { access: disney_auth::Secret::new(ACCESS1), refresh: disney_auth::Secret::new(REFRESH1), expires_at: NOW + 3600 };
        disney_auth::save_tokens(&path, &t).unwrap();
        let gql = Arc::new(Gql::default());
        gql.script.lock().unwrap().extend(script);
        let token = LoginToken::with_clock(Box::new(gql.clone()), web(), auth_endpoints(), path.clone(), now);
        let seen: Seen = Arc::default();
        let logs: Arc<Mutex<Vec<String>>> = Arc::default();
        let down = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let page_hold: PageHold = Arc::default();
        let (l, d, ph) = (logs.clone(), down.clone(), page_hold.clone());
        let route = move |u: &str| {
            if u.contains("/getPage/fake-")
                && let Some((entered, release)) = ph.lock().unwrap().take()
            {
                entered.send(()).unwrap();
                release.recv().unwrap();
            }
            if d.load(Ordering::Relaxed) { Err("request failed".to_string()) } else { fixtures(u) }
        };
        let http = Fake { route: Box::new(route), seen: seen.clone() };
        let cat = DisneyCatalog::with_parts(endpoints(), Session::default(), Box::new(token), Box::new(http), Arc::new(move |m| l.lock().unwrap().push(m.to_string())), vec![Duration::ZERO; 3]);
        P { cat, gql, seen, logs, path, down, page_hold }
    }

    fn list() -> (&'static str, u16, String) {
        ("EntitledGraphMeQuery", 200, fixture("profile_list.json"))
    }

    fn me(name: &str) -> (&'static str, u16, String) {
        ("EntitledGraphMeQuery", 200, fixture(name))
    }

    fn switched() -> (&'static str, u16, String) {
        ("switchProfile", 200, fixture("profile_switch.json"))
    }

    fn pin_invalid() -> (&'static str, u16, String) {
        ("switchProfile", 200, fixture("profile_pin_invalid.json"))
    }

    fn secret(s: &str) -> Option<Secret> {
        Some(Secret::new(s.to_string()))
    }

    /// REQ-PRF-030: the fields of each profile (id, name, PIN, kids); entries without an id are
    /// left out. The list query uses the token of the login data file.
    #[test]
    fn profiles_list_fields() {
        let t = pfake("list", vec![list()]);
        let got = t.cat.profiles().unwrap();
        let ids: Vec<&str> = got.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, PRF);
        let names: Vec<&str> = got.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, NAMES);
        assert_eq!(got.iter().map(|p| p.pin).collect::<Vec<_>>(), [false, true, false, false]);
        assert_eq!(got.iter().map(|p| p.kids).collect::<Vec<_>>(), [false, false, true, false]);
        assert!(got.iter().all(|p| p.avatar.is_none()));
        let body = &t.gql.bodies("EntitledGraphMeQuery")[0];
        assert_eq!(body["operationName"], "EntitledGraphMeQuery");
        assert_eq!(body["query"], Q_PROFILES);
        assert_eq!(t.gql.auth("EntitledGraphMeQuery"), [format!("Bearer {ACCESS1}")]);
        let text = format!("{got:?}");
        assert!(PRF.iter().chain(NAMES.iter()).all(|x| !text.contains(x)), "{text}");
    }

    #[test]
    fn profiles_list_errors() {
        let empty = json!({"data": {"me": {"account": {"profiles": [{"name": "x"}]}}}}).to_string();
        let t = pfake("list-err", vec![("EntitledGraphMeQuery", 200, empty), ("EntitledGraphMeQuery", 200, fixture("error.json")), ("EntitledGraphMeQuery", 500, String::new())]);
        assert_eq!(t.cat.profiles(), Err(ProfileError::Failed(CatalogError::Parse("EntitledGraphMeQuery: no profile in the list".into()))));
        assert_eq!(t.cat.profiles(), Err(ProfileError::Failed(CatalogError::Api("EntitledGraphMeQuery: error fake.error.code".into()))));
        assert_eq!(t.cat.profiles(), Err(ProfileError::Failed(CatalogError::Api("EntitledGraphMeQuery: HTTP 500".into()))));
        assert_eq!(t.gql.left(), 0);
    }

    /// After a switch, the login data file has the new tokens and the next catalog request uses
    /// the new access token. Without a PIN, the request has no `entryPin`.
    #[test]
    fn switch_saves_tokens_and_catalog_uses_them() {
        let t = pfake("switch", vec![list(), switched(), me("profile_me_kids.json")]);
        t.cat.profiles().unwrap();
        t.cat.home(5, 5).unwrap();
        assert_eq!(t.cat.switch_profile(PRF[2], None), Ok(()));
        assert_eq!(t.tokens(), (NEW_ACCESS.to_string(), NEW_REFRESH.to_string()));
        let body = &t.gql.bodies("switchProfile")[0];
        assert_eq!(body["operationName"], "switchProfile");
        assert_eq!(body["query"], disney_auth::Q_SWITCH_PROFILE);
        assert_eq!(body["variables"], json!({"input": {"profileId": PRF[2]}}));
        assert_eq!(t.gql.auth("switchProfile"), [format!("Bearer {ACCESS1}")]);
        let before = t.gets();
        t.cat.home(5, 5).unwrap();
        let auth = t.catalog_auth();
        assert!(auth[..before].iter().all(|a| *a == format!("Bearer {ACCESS1}")));
        assert!(auth.len() > before && auth[before..].iter().all(|a| *a == format!("Bearer {NEW_ACCESS}")), "{auth:?}");
        assert_eq!(t.logs.lock().unwrap().last().unwrap(), "[disney] profile #3: switched");
        assert_eq!(t.gql.left(), 0);
    }

    /// With a PIN, the request has `entryPin`.
    #[test]
    fn switch_with_pin_sends_entry_pin() {
        let t = pfake("pin", vec![list(), switched()]);
        t.cat.profiles().unwrap();
        assert_eq!(t.cat.switch_profile(PRF[1], secret(PIN)), Ok(()));
        assert_eq!(t.gql.bodies("switchProfile")[0]["variables"], json!({"input": {"profileId": PRF[1], "entryPin": PIN}}));
    }

    /// The cache is dropped after a switch, also when the first catalog request after it fails.
    #[test]
    fn switch_clears_cache() {
        let t = pfake("cache", vec![me("profile_me_adult.json"), switched(), me("profile_me_kids.json")]);
        t.cat.details(&e(12)).unwrap();
        t.cat.details(&e(12)).unwrap();
        assert_eq!(t.gets(), 1, "kept page");
        let generation = t.cat.home(5, 5).unwrap().generation;
        assert_eq!(t.cat.switch_profile(PRF[1], secret(PIN)), Ok(()));
        let n = t.gets();
        t.down.store(true, Ordering::Relaxed);
        assert_eq!(t.cat.details(&e(12)), Err(CatalogError::Network), "not the page of the old profile");
        assert_eq!(t.gets(), n + 4, "1 request and 3 retries");
        t.down.store(false, Ordering::Relaxed);
        t.cat.details(&e(12)).unwrap();
        assert_eq!(t.catalog_auth().last().unwrap(), &format!("Bearer {NEW_ACCESS}"));
        assert_eq!(t.cat.home(5, 5).unwrap().generation, generation + 2, "switch and home");
        assert_eq!(t.gql.left(), 0);
    }

    /// A wrong PIN: `WrongPin`; the login data file and the cache stay as they were.
    #[test]
    fn wrong_pin_keeps_login_and_cache() {
        let t = pfake("badpin", vec![list(), pin_invalid(), switched()]);
        t.cat.profiles().unwrap();
        t.cat.details(&e(12)).unwrap();
        let file = std::fs::read(&t.path).unwrap();
        assert_eq!(t.cat.switch_profile(PRF[1], secret(BAD_PIN)), Err(ProfileError::WrongPin));
        assert_eq!(std::fs::read(&t.path).unwrap(), file);
        assert_eq!(t.gql.bodies("switchProfile")[0]["variables"]["input"]["entryPin"], BAD_PIN);
        t.cat.details(&e(12)).unwrap();
        assert_eq!(t.gets(), 1, "kept page");
        assert_eq!(t.logs.lock().unwrap().last().unwrap(), "[disney] profile #2: wrong PIN");
        // Try again with the right PIN.
        assert_eq!(t.cat.switch_profile(PRF[1], secret(PIN)), Ok(()));
        assert_eq!(t.tokens().0, NEW_ACCESS);
        assert_eq!(t.gql.left(), 0);
    }

    /// HTTP 401: one refresh (the login data file gets the refreshed tokens), then the same body
    /// again with the refreshed token; then the switch's tokens.
    #[test]
    fn switch_401_refreshes_once() {
        let t = pfake("401", vec![("switchProfile", 401, String::new()), ("refreshToken", 200, refresh_ok()), switched()]);
        assert_eq!(t.cat.switch_profile(PRF[1], secret(PIN)), Ok(()));
        let bodies = t.gql.bodies("switchProfile");
        assert_eq!(bodies.len(), 2);
        assert_eq!(bodies[0], bodies[1]);
        assert_eq!(bodies[1]["variables"]["input"]["entryPin"], PIN);
        assert_eq!(t.gql.auth("switchProfile"), [format!("Bearer {ACCESS1}"), format!("Bearer {ACCESS_R}")]);
        assert_eq!(t.gql.bodies("refreshToken")[0]["variables"]["input"]["refreshToken"], REFRESH1);
        assert_eq!(t.tokens(), (NEW_ACCESS.to_string(), NEW_REFRESH.to_string()));
        // A second 401 after the refresh is an error; the file has the refreshed tokens.
        let t = pfake("401-twice", vec![("switchProfile", 401, String::new()), ("refreshToken", 200, refresh_ok()), ("switchProfile", 401, String::new())]);
        assert_eq!(t.cat.switch_profile(PRF[1], None), Err(ProfileError::Failed(CatalogError::Api("switchProfile: HTTP 401".into()))));
        assert_eq!(t.tokens(), (ACCESS_R.to_string(), REFRESH_R.to_string()));
        // A refused refresh: not logged in.
        let t = pfake("401-expired", vec![("switchProfile", 401, String::new()), ("refreshToken", 400, String::new())]);
        assert_eq!(t.cat.switch_profile(PRF[1], None), Err(ProfileError::Failed(CatalogError::NotLoggedIn(LOGIN))));
        assert_eq!(t.gql.left(), 0);
    }

    /// A switch whose response has no token: failure, the file is unchanged, the cache dropped
    /// (the service may have switched).
    #[test]
    fn switch_without_token_fails_and_clears() {
        let t = pfake("notoken", vec![me("profile_me_adult.json"), ("switchProfile", 200, fixture("profile_switch_no_token.json")), me("profile_me_adult.json")]);
        t.cat.details(&e(12)).unwrap();
        let file = std::fs::read(&t.path).unwrap();
        assert_eq!(t.cat.switch_profile(PRF[1], None), Err(ProfileError::Failed(CatalogError::Api("switchProfile: failed".into()))));
        assert_eq!(std::fs::read(&t.path).unwrap(), file);
        t.cat.details(&e(12)).unwrap();
        assert_eq!(t.gets(), 2, "page fetched again");
        assert_eq!(t.gql.left(), 0, "profile values looked up again");
    }

    /// The profile of the token (the list's `activeProfile`) needs no request.
    #[test]
    fn switch_to_active_profile_sends_nothing() {
        let t = pfake("active", vec![list()]);
        t.cat.profiles().unwrap();
        assert_eq!(t.cat.switch_profile(PRF[0], secret(PIN)), Ok(()));
        assert_eq!(t.gql.seen.lock().unwrap().len(), 1);
        assert_eq!(t.logs.lock().unwrap().last().unwrap(), "[disney] profile #1: already current, no request");
        t.cat.home(5, 5).unwrap();
        assert_eq!(t.gql.seen.lock().unwrap().len(), 1, "the profile values stay (TD-DSN-KIDS decision 4)");
        assert!(t.cat.switch_profile("", None).is_err());
        let d = pfake("default", vec![]);
        struct Plain;
        impl AccessToken for Plain {
            fn access_token(&self) -> Res<String> {
                Ok(TOKEN.into())
            }
        }
        let c = DisneyCatalog::with_parts(endpoints(), Session::default(), Box::new(Plain), Box::new(Fake { route: Box::new(fixtures), seen: Seen::default() }), Arc::new(|_| {}), Vec::new());
        assert_eq!(c.switch_profile(PRF[1], None), Err(ProfileError::Unsupported));
        assert!(matches!(c.profiles(), Err(ProfileError::Failed(CatalogError::Api(_)))));
        assert_eq!(d.gql.left(), 0);
    }

    /// M5: the catalog cache directory follows the profile of the token (`set_profile_id`):
    /// none before it is known, the list's `activeProfile`, the new profile after a switch (also
    /// when already current), none after a failed switch. With TD-DSN-KIDS the first catalog
    /// request after a start or a switch looks up the profile values (`session`); that answer
    /// also gives the active profile. A failed lookup gives no profile: no Disney+ cache.
    #[test]
    fn cache_dir_follows_profile() {
        let base = std::env::temp_dir().join(format!("omniplay-m5-dcache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = |id: &str| catalog::cache_dir(&base, crate::service::ServiceId::Disney, id);
        let file = |id: &str| dir(id).join(crate::catalog_cache::FILE);
        let fail = |op: &'static str| (op, 500, String::new());
        let mut t = pfake(
            "cachedir",
            vec![fail("EntitledGraphMeQuery"), list(), switched(), me("profile_me_kids.json"), fail("switchProfile"), fail("EntitledGraphMeQuery")],
        );
        // The test parts write no cache.
        assert_eq!(t.cat.cache_dir(), None);
        t.cat.cache_base = Some(base.clone());
        assert_eq!(t.cat.cache_dir(), None);
        // The start lookup fails: no profile, nothing written.
        t.cat.home(5, 5).unwrap();
        assert_eq!(t.cat.cache_dir(), None);
        assert!(!base.exists(), "no profile: nothing written");
        // The list: its `activeProfile`.
        t.cat.profiles().unwrap();
        assert_eq!(t.cat.cache_dir(), Some(dir(PRF[0])));
        t.cat.home(5, 5).unwrap();
        assert!(file(PRF[0]).exists());
        assert_eq!(t.cat.switch_profile(PRF[0], None), Ok(()));
        assert_eq!(t.cat.cache_dir(), Some(dir(PRF[0])));
        // After a switch: the home goes to the new profile's directory only.
        std::fs::remove_dir_all(&base).unwrap();
        assert_eq!(t.cat.switch_profile(PRF[2], None), Ok(()));
        assert_eq!(t.cat.cache_dir(), Some(dir(PRF[2])));
        t.cat.home(5, 5).unwrap();
        assert_eq!(t.cat.cache_dir(), Some(dir(PRF[2])), "the lookup after the switch agrees");
        assert!(file(PRF[2]).exists());
        assert!(!file(PRF[0]).exists());
        // A failed switch: no profile; its lookup fails too, so no Disney+ cache is written.
        std::fs::remove_dir_all(&base).unwrap();
        assert!(t.cat.switch_profile(PRF[1], None).is_err());
        assert_eq!(t.cat.cache_dir(), None);
        t.cat.home(5, 5).unwrap();
        assert_eq!(t.cat.cache_dir(), None);
        assert!(!base.exists(), "failed switch: nothing written");
        t.cat.set_profile_id(Some(PRF[0].to_string()));
        assert_eq!(t.cat.cache_dir(), Some(dir(PRF[0])));
        t.cat.set_profile_id(None);
        assert_eq!(t.cat.cache_dir(), None);
        assert_eq!(t.gql.left(), 0);
    }

    /// #205 review: a switch while the home waits for `getPage` (profile #1 before, #3 after):
    /// the home is not written to the cache of either profile. The next home, with no switch
    /// during it, is written to the new profile's directory.
    #[test]
    fn home_across_switch_writes_no_cache() {
        let base = std::env::temp_dir().join(format!("omniplay-m5-dswitch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let file = |id: &str| catalog::cache_dir(&base, crate::service::ServiceId::Disney, id).join(crate::catalog_cache::FILE);
        let mut t = pfake("cacheswitch", vec![list(), switched(), me("profile_me_kids.json")]);
        t.cat.cache_base = Some(base.clone());
        t.cat.profiles().unwrap();
        let (entered_tx, entered) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        *t.page_hold.lock().unwrap() = Some((entered_tx, release_rx));
        std::thread::scope(|s| {
            let h = s.spawn(|| t.cat.home(5, 5));
            entered.recv().unwrap();
            assert_eq!(t.cat.switch_profile(PRF[2], None), Ok(()));
            release.send(()).unwrap();
            assert!(!h.join().unwrap().unwrap().rows.is_empty());
        });
        assert!(!file(PRF[0]).exists(), "profile before: no cache");
        assert!(!file(PRF[2]).exists(), "profile after: no cache");
        assert!(!base.exists());
        // No switch during the home: written to the new profile.
        t.cat.home(5, 5).unwrap();
        assert!(file(PRF[2]).exists());
        assert!(!file(PRF[0]).exists());
        assert_eq!(t.gql.left(), 0);
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Lead decision 4 of #259: each page has its own cache file, written as the home's: a page
    /// fetched across a profile switch is written to no profile (as
    /// `home_across_switch_writes_no_cache`); the next one goes to the new profile, in the
    /// page's own subdirectory, and does not touch the home file.
    #[test]
    fn page_across_switch_writes_no_cache() {
        let base = std::env::temp_dir().join(format!("omniplay-dsn-pswitch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = |id: &str| catalog::cache_dir(&base, crate::service::ServiceId::Disney, id);
        let page_file = |id: &str, k: NavPage| dir(id).join(page_cache_sub(k)).join(crate::catalog_cache::FILE);
        let mut t = pfake("pageswitch", vec![list(), switched(), me("profile_me_kids.json")]);
        t.cat.cache_base = Some(base.clone());
        t.cat.profiles().unwrap();
        let (entered_tx, entered) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        *t.page_hold.lock().unwrap() = Some((entered_tx, release_rx));
        std::thread::scope(|s| {
            let h = s.spawn(|| t.cat.page(NavPage::Shows, 5, 5));
            entered.recv().unwrap();
            assert_eq!(t.cat.switch_profile(PRF[2], None), Ok(()));
            release.send(()).unwrap();
            assert_eq!(h.join().unwrap().unwrap().rows.len(), 2);
        });
        assert!(!base.exists(), "a page across a switch: no cache");
        // No switch during it: the new profile, the page's own file.
        t.cat.page(NavPage::Shows, 5, 5).unwrap();
        assert!(page_file(PRF[2], NavPage::Shows).exists());
        assert!(!dir(PRF[2]).join(crate::catalog_cache::FILE).exists(), "the home file is not written by a page");
        assert!(!dir(PRF[0]).exists());
        let cached = crate::catalog_cache::read(&page_file(PRF[2], NavPage::Shows)).unwrap();
        let titles: Vec<&str> = cached.home.rows.iter().flat_map(|r| &r.items).map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Fake Series 1", "Fake Series 2", "Fake Series 3"]);
        // The other pages and the home: each its own file.
        t.cat.page(NavPage::Movies, 5, 5).unwrap();
        t.cat.page(NavPage::My, 5, 5).unwrap();
        t.cat.home(5, 5).unwrap();
        for k in PAGES {
            assert!(page_file(PRF[2], k).exists(), "{k:?}");
        }
        assert!(dir(PRF[2]).join(crate::catalog_cache::FILE).exists());
        let home = crate::catalog_cache::read(&dir(PRF[2]).join(crate::catalog_cache::FILE)).unwrap();
        assert!(home.home.rows.iter().flat_map(|r| &r.items).all(|i| i.title != "Fake Series 1"), "the home file has the home only");
        assert_eq!(t.gql.left(), 0);
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// #205 review 2: a switch while the profile list query waits. The older list answer (its
    /// `activeProfile` is #1) does not take the cache profile back from the switch (#2).
    #[test]
    fn profile_list_during_switch_keeps_switched_profile() {
        type Hold = Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>;
        struct HoldToken(Hold);
        impl AccessToken for HoldToken {
            fn access_token(&self) -> Res<String> {
                Ok(TOKEN.into())
            }
            fn account_query(&self, _op: &str, _query: &str) -> Res<Value> {
                let hold = self.0.lock().unwrap().take();
                if let Some((entered, release)) = hold {
                    entered.send(()).unwrap();
                    release.recv().unwrap();
                }
                Ok(serde_json::from_str(&fixture("profile_list.json")).unwrap())
            }
            fn switch_profile(&self, _id: &str, _pin: Option<Secret>) -> Result<(), ProfileError> {
                Ok(())
            }
        }
        let base = std::env::temp_dir().join(format!("omniplay-m5-dlist-{}", std::process::id()));
        let dir = |id: &str| catalog::cache_dir(&base, crate::service::ServiceId::Disney, id);
        let (entered_tx, entered) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        let token = HoldToken(Mutex::new(Some((entered_tx, release_rx))));
        let mut c = DisneyCatalog::with_parts(endpoints(), Session::default(), Box::new(token), Box::new(Fake { route: Box::new(fixtures), seen: Seen::default() }), Arc::new(|_| {}), Vec::new());
        c.cache_base = Some(base.clone());
        std::thread::scope(|s| {
            let h = s.spawn(|| c.profiles());
            entered.recv().unwrap();
            assert_eq!(c.switch_profile(PRF[1], None), Ok(()));
            assert_eq!(c.cache_dir(), Some(dir(PRF[1])));
            release.send(()).unwrap();
            assert_eq!(h.join().unwrap().unwrap().len(), 4);
        });
        assert_eq!(c.cache_dir(), Some(dir(PRF[1])), "the older list does not set #1");
        // A list with no switch during it sets its active profile.
        assert_eq!(c.profiles().unwrap().len(), 4);
        assert_eq!(c.cache_dir(), Some(dir(PRF[0])));
    }

    /// REQ-PRF-016, 017, REQ-MSV-061: no PIN, profile id, profile name or token in log lines,
    /// errors or `Debug` output.
    #[test]
    fn no_pin_id_or_token_in_logs_or_errors() {
        let t = pfake(
            "secrets",
            vec![
                list(),
                pin_invalid(),
                ("switchProfile", 500, String::new()),
                ("switchProfile", 401, String::new()),
                ("refreshToken", 200, refresh_ok()),
                ("switchProfile", 200, fixture("profile_switch_no_token.json")),
                switched(),
                pin_invalid(),
            ],
        );
        let mut text = vec![format!("{:?}", t.cat.profiles().unwrap())];
        for r in [
            t.cat.switch_profile(PRF[1], secret(BAD_PIN)),
            t.cat.switch_profile(PRF[1], secret(PIN)),
            t.cat.switch_profile(PRF[1], secret(PIN)),
            t.cat.switch_profile(PRF[2], None),
            t.cat.switch_profile(PRF[2], None),
            t.cat.switch_profile("FAKEPRF-D-GONE", secret(PIN)),
        ] {
            if let Err(e) = &r {
                text.push(format!("{e} {e:?}"));
            }
            text.push(format!("{r:?}"));
        }
        text.extend(t.logs.lock().unwrap().iter().cloned());
        let text = text.join("\n");
        assert!(text.contains("profile #2: wrong PIN") && text.contains("profile #3: switched") && text.contains("profile #?"), "{text}");
        let bad = [PIN, BAD_PIN, ACCESS1, REFRESH1, ACCESS_R, REFRESH_R, NEW_ACCESS, NEW_REFRESH, API_KEY, "FAKEPRF", "fake failure message"];
        for b in bad.iter().chain(NAMES.iter()) {
            assert!(!text.contains(b), "{b} in:\n{text}");
        }
    }

    // ---- profile values in the URLs (TD-DSN-KIDS)

    /// The `impliedMaturityRating` and `kidsModeEnabled` of each catalog request so far.
    fn values(t: &P) -> Vec<(String, String)> {
        let seen = t.seen.lock().unwrap();
        let param = |u: &str, k: &str| u.split(['?', '&']).find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap().to_string();
        seen.iter().map(|(u, _)| (param(u, "impliedMaturityRating"), param(u, "kidsModeEnabled"))).collect()
    }

    fn pair(maturity: &str, kids: &str) -> (String, String) {
        (maturity.to_string(), kids.to_string())
    }

    fn defaults_logged(t: &P) -> Vec<String> {
        t.logs.lock().unwrap().iter().filter(|l| l.contains("session default")).cloned().collect()
    }

    /// The profile of the token is a kids profile at the start: one account query before the
    /// first catalog request, then `kidsModeEnabled=true` and the session's rating in every URL.
    #[test]
    fn kids_profile_at_connect() {
        let t = pfake("kids-connect", vec![me("profile_me_kids.json")]);
        t.cat.home(5, 5).unwrap();
        t.cat.details(&e(12)).unwrap();
        t.cat.home(5, 5).unwrap();
        let v = values(&t);
        assert_eq!(v.len(), 5);
        assert!(v.iter().all(|x| *x == pair("1050", "true")), "{v:?}");
        let bodies = t.gql.bodies("EntitledGraphMeQuery");
        assert_eq!(bodies.len(), 1, "one lookup");
        assert_eq!(bodies[0]["query"], Q_PROFILES);
        assert!(defaults_logged(&t).is_empty());
        assert_eq!(t.gql.left(), 0);
    }

    /// Adult, switch to the kids profile, switch back: the URLs follow. The list's query gives
    /// the values (no other query); after each switch one lookup with the new token.
    #[test]
    fn values_follow_switches() {
        let t = pfake("kids-switch", vec![me("profile_me_adult.json"), switched(), me("profile_me_kids.json"), switched(), me("profile_me_adult.json")]);
        t.cat.profiles().unwrap();
        t.cat.home(5, 5).unwrap();
        assert_eq!(t.gql.bodies("EntitledGraphMeQuery").len(), 1, "the list's response is used");
        assert_eq!(t.cat.switch_profile(PRF[2], None), Ok(()));
        t.cat.home(5, 5).unwrap();
        assert_eq!(t.cat.switch_profile(PRF[0], None), Ok(()));
        t.cat.home(5, 5).unwrap();
        let v = values(&t);
        assert_eq!(v, [pair("1450", "false"), pair("1450", "false"), pair("1050", "true"), pair("1050", "true"), pair("1450", "false"), pair("1450", "false")]);
        assert_eq!(t.gql.auth("EntitledGraphMeQuery"), [format!("Bearer {ACCESS1}"), format!("Bearer {NEW_ACCESS}"), format!("Bearer {NEW_ACCESS}")]);
        assert!(defaults_logged(&t).is_empty());
        assert_eq!(t.gql.left(), 0);
    }

    /// A value not in the response: the default, with one log line for that field.
    #[test]
    fn missing_values_are_defaults_with_a_log_line() {
        let t = pfake("kids-nomaturity", vec![list()]);
        t.cat.home(5, 5).unwrap();
        t.cat.home(5, 5).unwrap();
        assert!(values(&t).iter().all(|x| *x == pair("1850", "false")));
        assert_eq!(defaults_logged(&t), ["service=disney session default: impliedMaturityRating"]);
        // The profile of the token has no `kidsModeEnabled`.
        let mut v: Value = serde_json::from_str(&fixture("profile_me_kids.json")).unwrap();
        v["data"]["me"]["account"]["activeProfile"]["id"] = json!(PRF[3]);
        let t = pfake("kids-noflag", vec![("EntitledGraphMeQuery", 200, v.to_string())]);
        t.cat.home(5, 5).unwrap();
        assert!(values(&t).iter().all(|x| *x == pair("1050", "false")));
        assert_eq!(defaults_logged(&t), ["service=disney session default: kidsModeEnabled"]);
    }

    /// Switch from the kids profile succeeds, the lookup after it fails: the next catalog request
    /// uses the defaults, not the kids profile's values; the failed lookup is not sent again.
    /// No profile id, name or token in the log lines.
    #[test]
    fn failed_lookup_after_switch_uses_defaults() {
        let t = pfake("kids-fail", vec![me("profile_me_kids.json"), switched(), ("EntitledGraphMeQuery", 500, String::new())]);
        t.cat.home(5, 5).unwrap();
        assert_eq!(t.cat.switch_profile(PRF[0], None), Ok(()));
        t.cat.home(5, 5).unwrap();
        t.cat.home(5, 5).unwrap();
        let v = values(&t);
        assert_eq!(v[..2], [pair("1050", "true"), pair("1050", "true")]);
        assert!(v[2..].iter().all(|x| *x == pair("1850", "false")), "{v:?}");
        assert_eq!(t.gql.left(), 0);
        assert_eq!(t.gql.bodies("EntitledGraphMeQuery").len(), 2);
        let logs = t.logs.lock().unwrap().clone();
        let tail: Vec<&str> = logs.iter().map(String::as_str).skip_while(|l| !l.contains("switched")).collect();
        assert_eq!(
            tail,
            [
                "[disney] profile #1: switched",
                "[disney] session lookup: catalog: API error: EntitledGraphMeQuery: HTTP 500",
                "service=disney session default: kidsModeEnabled",
                "service=disney session default: impliedMaturityRating",
            ]
        );
        let text = logs.join("\n");
        for b in PRF.iter().chain(NAMES.iter()).chain([ACCESS1, REFRESH1, NEW_ACCESS, NEW_REFRESH, API_KEY].iter()) {
            assert!(!text.contains(b), "{b} in:\n{text}");
        }
    }

    #[test]
    fn encode_params() {
        assert_eq!(encode("a b/c?d&e=f%"), "a%20b%2Fc%3Fd%26e%3Df%25");
        assert_eq!(encode("山"), "%E5%B1%B1");
        assert_eq!(encode("A-z_0.9~"), "A-z_0.9~");
    }
}
