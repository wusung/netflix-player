//! browse: home, details, seasons and episodes, search in a window (B3), and playback from the
//! details page in the same window (B3-PLAY).
//! Services (M1): the home page has one section per service. Netflix is always there. Disney+
//! is there when its login data file exists (only its presence is checked; `disney_auth` reads
//! the tokens). A title plays with the opener of its service (M3, REQ-MSV-020): Netflix
//! `netflix_opener`, Disney+ `disney_opener`; the log line `play service=<name>` names it.
//! `--fake <dir>` reads a fake catalog (tests/fixtures/browse) and sends nothing to any service;
//! both services are there when `dir` has the Disney+ fake (`disney-home.json`), whatever the
//! login data. Every fake Netflix title plays the public Sintel test content with its subtitle
//! tracks; every fake Disney+ title plays the public Axinom cbcs HLS test content
//! (`disney_open::open_test`).
//! Without `--fake`, the real catalogs with the logged-in accounts (qa only). Netflix playback
//! then uses one `Msl` for the whole program (handshake at the first playback, on the catalog's
//! `Site`); Disney+ playback one `disney_play::Account` (made at the first Disney+ playback).
//! `--sub-bg-opacity <0-100>`: subtitle box opacity in percent (default OMNIPLAY_SUB_BG_OPACITY, else 0).
//! Env: OMNIPLAY_SUB_LANG, OMNIPLAY_SUB_BG_OPACITY, OMNIPLAY_NO_AUDIO=1 (the old NFVIEW_ names
//! still work, see `userenv`); development: NFVIEW_UI_SCRIPT (see `browse::parse_script`),
//! NFVIEW_INJECT_NET_ERR (see `netinject`), NFVIEW_INJECT_NET_DELAY (see `netdelay`),
//! NFVIEW_FAKE_AUTH_EXPIRED (see `parse_expired`).
//! Login expired (M5): each service has login hooks (`browse_relogin::Auth`): its login data
//! file (only the modification time is read), a reload of the login data, and the catalog cache
//! directory. A Netflix login that is expired at the start (`Site::fetch` not logged in) no
//! longer ends the program: the Netflix section shows its catalog cache and the re-login screen.
//! Exit code: 0 after the window closes, 1 on an error, 130 after Ctrl-C or SIGTERM.
use super::disney_open;
use super::play::{fake_config, ui_config, user_error};
use anyhow::{anyhow, bail, Context, Result};
use omniplay::browse::{self, FakeFail, FakeSource, Opened, Opener, Options, Service, Services, Source};
use omniplay::browse_relogin::{self, Auth, Auths};
use omniplay::catalog::{self as cat, Catalog, CatalogError};
use omniplay::disney_auth::{self, Http as _};
use omniplay::disney_catalog::{self, DisneyCatalog};
use omniplay::disney_play::{self, Account};
use omniplay::msl::{self, Cookies, Msl, Site};
use omniplay::service::{NavPage, PageError, Profile, ProfileError, Res, Secret, ServiceId, TitleKey};
use omniplay::trailer::{self, TrailerOpener};
use omniplay::{events, netdelay, netflix, playreport, poster, testcontent};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

const USAGE: &str = "usage: omniplay browse [--fake <dir> [--fake-delay-ms <n>] [--fake-fail [<service>.]<op>:<from_s>:<to_s>]...] [--cache-dir <dir>] [--sub-bg-opacity <0-100>]\n\
  --fake-fail ops: home row details seasons episodes search continue all; services: netflix (default) disney";

pub fn run(args: &[String]) -> Result<()> {
    omniplay::netinject::init();
    let t0 = Instant::now();
    let delay = netdelay::from_env();
    let mut fake: Option<PathBuf> = None;
    let mut fake_delay: Option<u64> = None;
    let mut fails = Vec::new();
    let mut cache_dir: Option<PathBuf> = None;
    let mut opacity: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or_else(|| anyhow!("{a} needs a value\n{USAGE}"));
        match a.as_str() {
            "--fake" => fake = Some(PathBuf::from(val()?)),
            "--fake-delay-ms" => fake_delay = Some(val()?.parse().context("--fake-delay-ms")?),
            "--fake-fail" => fails.push(FakeFail::parse(val()?)?),
            "--cache-dir" => cache_dir = Some(PathBuf::from(val()?)),
            "--sub-bg-opacity" => opacity = Some(val()?.clone()),
            _ => bail!("unknown option {a}\n{USAGE}"),
        }
    }
    let opacity = omniplay::subs_render::bg_opacity(opacity.as_deref());
    // Fake data mode (REQ-CLI-063): catalog and poster caches under `omniplay/fake/`.
    let fake_cache = omniplay::userenv::state_dirs().cache;
    let mut posters = poster::Config::default();
    if let Some(c) = &fake_cache {
        posters.cache_dir = c.join("posters");
    }
    if let Some(d) = cache_dir {
        posters.cache_dir = d;
    }
    let expired = parse_expired(&std::env::var("NFVIEW_FAKE_AUTH_EXPIRED").unwrap_or_default());
    let mut services = Services::new();
    let mut auth = Auths::new();
    let base = fake_cache.map_or_else(cat::cache_base, |c| c.join("catalog"));
    match fake {
        Some(dir) => {
            let mut f = FakeSource::load(&dir)?;
            f.cache_base = Some(base.clone());
            if let Some(ms) = fake_delay {
                f.delay = Duration::from_millis(ms);
            }
            f.fail.extend(FakeFail::of(&fails, ServiceId::Netflix));
            eprintln!("[browse] fake catalog {} rows={} delay_ms={} fail={:?}", dir.display(), f.row_count(), f.delay.as_millis(), f.fail);
            // Fake posters are local files or a local test server.
            posters.allow_files = true;
            posters.allow_http = true;
            let f = Arc::new(f);
            let fc = f.clone();
            let opener: Opener = Arc::new(move |key: &TitleKey| fake_open(key, fc.content(&key.id) == Some("angel"), opacity));
            // UX-TRAILER-BTN: the fake trailers play public test content (`trailer::fake_open`).
            let ft = f.clone();
            let trailer: TrailerOpener = Arc::new(move |key: &TitleKey, _title: &TitleKey| trailer::fake_open(ft.trailer_content(&key.id), opacity));
            services.insert(ServiceId::Netflix, Service { source: f, opener: Some(opener), trailer: Some(trailer) });
            auth.insert(ServiceId::Netflix, fake_auth(netflix_login_file(), &base, ServiceId::Netflix));
            // `--fake-delay-ms` is for the Netflix fake only; `--fake-fail disney.<op>:..` for the Disney+ fake.
            if let Some(mut d) = FakeSource::load_disney(&dir)? {
                d.fail.extend(FakeFail::of(&fails, ServiceId::Disney));
                d.cache_base = Some(base.clone());
                eprintln!("[browse] fake catalog service=disney rows={} fail={:?}", d.row_count(), d.fail);
                let opener: Opener = Arc::new(move |key: &TitleKey| {
                    eprintln!("[browse] fake play service=disney id={}: {}", key.id, omniplay::testcontent::HLS_CBCS.name);
                    disney_open::open_test(&key.id, opacity)
                });
                // No trailer section for Disney+ in the first version (lead decision 125).
                services.insert(ServiceId::Disney, Service { source: Arc::new(d), opener: Some(opener), trailer: None });
                auth.insert(ServiceId::Disney, fake_auth(disney_auth::login_file(), &base, ServiceId::Disney));
            }
        }
        None => {
            if fake_delay.is_some() || !fails.is_empty() {
                bail!("--fake-delay-ms and --fake-fail need --fake\n{USAGE}");
            }
            let nf = Arc::new(NetflixLogin::start()?);
            let opener = netflix_opener(nf.clone(), opacity);
            let trailer = netflix_trailer(nf.clone(), opacity);
            services.insert(ServiceId::Netflix, Service { source: nf.clone(), opener: Some(opener), trailer: Some(trailer) });
            auth.insert(ServiceId::Netflix, Auth { file: netflix_login_file(), reload: Arc::new(move || nf.reload()), cache_dir: remembered_cache(&base, ServiceId::Netflix) });
            // Disney+: only whether the login data file is there (its content is read by
            // `disney_auth` at the first catalog request).
            let login = disney_auth::login_file();
            if login.exists() {
                eprintln!("[browse] service=disney logged in: added");
                let net: Arc<dyn disney_play::Net> = Arc::new(disney_play::UreqNet::new());
                let opener = disney_opener(net, login.clone(), opacity, disney_open::playlists());
                let lazy = Arc::new(DisneyLazy::new(login.clone()));
                services.insert(ServiceId::Disney, Service { source: lazy.clone(), opener: Some(opener), trailer: None });
                // The playback `Account` reads the login data file for each request: only the
                // catalog is made again.
                auth.insert(ServiceId::Disney, Auth { file: login, reload: Arc::new(move || lazy.reload()), cache_dir: remembered_cache(&base, ServiceId::Disney) });
            }
        }
    }
    for id in expired {
        let (Some(svc), Some(a)) = (services.get_mut(&id), auth.get_mut(&id)) else {
            eprintln!("[browse] NFVIEW_FAKE_AUTH_EXPIRED: service={} is not in this window, ignored", id.name());
            continue;
        };
        let gate = Arc::new(AuthExpired::new(id, svc.source.clone(), a.file.clone()));
        svc.source = gate.clone();
        let real = a.reload.clone();
        a.reload = Arc::new(move || {
            gate.lift_if_changed();
            real();
        });
        eprintln!("[browse] service={} fake auth expired (injected)", id.name());
    }
    for (id, svc) in services.iter_mut() {
        // NFVIEW_INJECT_NET_ERR `catalog.<service id>` (M2), then the delay of NFVIEW_INJECT_NET_DELAY.
        svc.source = netdelay::wrap(*id, browse::inject(*id, svc.source.clone()), delay.as_ref(), t0);
        svc.opener = svc.opener.take().map(wait_then_open);
        svc.trailer = svc.trailer.take().map(|t| -> TrailerOpener {
            Arc::new(move |key: &TitleKey, title: &TitleKey| {
                disney_play::wait_sent();
                events::wait_sent();
                t(key, title)
            })
        });
    }
    let names: Vec<&str> = services.keys().map(|s| s.name()).collect();
    eprintln!("[browse] services {}", names.join(","));
    eprintln!("[browse] poster cache {}", posters.cache_dir.display());
    let res = browse::run(services, Options { posters, title: "omniplay 瀏覽".into(), auth });
    // The last Disney+ and Netflix end events go out before the program ends (at most 3 s
    // each, TD-NF-FINISH-WAIT).
    disney_play::wait_sent();
    events::wait_sent();
    if browse::interrupt::interrupted() {
        // The window has closed and every engine is finished (CDM threads joined), so exit() is safe.
        eprintln!("interrupted");
        std::process::exit(browse::interrupt::EXIT);
    }
    res
}

/// `opener` after `disney_play::wait_sent` and `events::wait_sent`: the end events of the last
/// Disney+ and Netflix playback go out before the next playback starts (TD-DSN-PLAY-NITS, lead
/// decision 4; TD-NF-FINISH-WAIT). The opener runs on the start worker, not on the UI thread.
fn wait_then_open(opener: Opener) -> Opener {
    Arc::new(move |key: &TitleKey| {
        disney_play::wait_sent();
        events::wait_sent();
        opener(key)
    })
}

/// `--fake`: every title plays Sintel (public test content, no Netflix request) with its
/// subtitle tracks. Progress reports are only written to the log. `angel`: the title has
/// `"content": "angel"` (`FakeSource::content`, PLAY-NEXT-AUDIO): it plays Angel One (5 audio
/// languages), with the Sintel subtitle tracks.
fn fake_open(key: &TitleKey, angel: bool, opacity: u8) -> Result<Opened> {
    let id = &key.id;
    eprintln!("[browse] fake play id={id}: {}", if angel { "angel" } else { "sintel" });
    let content = if angel { testcontent::angel().map_err(|e| user_error(e, "無法開始播放。請檢查網路後重新播放。"))? } else { testcontent::sintel() };
    let source = content.source();
    let audio = source.audio.iter().map(|a| a.name.clone()).collect();
    let cfg = fake_config(format!("omniplay browse {id}"), audio, opacity);
    Ok(Opened { source, cfg, link: playreport::Link::fake() })
}

/// Real account: `netflix::open_title` with one `Msl` per login (`NetflixLogin`), made at the
/// first playback on the catalog's shared `Site`. Errors as the play command.
fn netflix_opener(login: Arc<NetflixLogin>, opacity: u8) -> Opener {
    Arc::new(move |key: &TitleKey| {
        let id = key.netflix_id().ok_or_else(|| anyhow!("無法播放這部影片。"))?;
        let (msl, site) = live_msl(&login)?;
        let (source, title, ids) = netflix::open_title(msl.clone(), id).map_err(|e| user_error(e.detail, e.message))?;
        let audio = source.audio.iter().map(|a| a.name.clone()).collect();
        let cfg = ui_config(&title, audio, opacity);
        let ui_version = msl::read_site(&site).ui_version.clone();
        Ok(Opened { source, cfg, link: playreport::Link::netflix(msl, ids, ui_version) })
    })
}

/// The `Msl` of the login (one per login, made at the first playback) and the shared `Site`.
fn live_msl(login: &NetflixLogin) -> Result<(Arc<Msl>, Arc<RwLock<Site>>)> {
    let live = login.live().map_err(|_| anyhow!("登入已失效。請執行 {} 重新登入。", browse_relogin::login_command(ServiceId::Netflix)))?;
    let (cookies, site) = (&live.cookies, &live.site);
    let mut g = live.msl.lock().unwrap_or_else(|e| e.into_inner());
    let msl = match &*g {
        Some(m) => m.clone(),
        None => {
            eprintln!("site ok; MSL handshake...");
            let m = Arc::new(Msl::handshake(cookies.clone(), site.clone()).map_err(|e| user_error(e, "無法建立播放連線。請檢查網路後重新播放。"))?);
            eprintln!("handshake ok");
            *g = Some(m.clone());
            m
        }
    };
    Ok((msl, site.clone()))
}

/// Real account, UX-TRAILER-BTN: `trailer::netflix_open` with the `Msl` of the login (the
/// trailer manifest needs its cookies and site values, not its MSL keys).
fn netflix_trailer(login: Arc<NetflixLogin>, opacity: u8) -> TrailerOpener {
    Arc::new(move |key: &TitleKey, title: &TitleKey| {
        let (msl, _) = live_msl(&login)?;
        trailer::netflix_open(msl, &key.id, &title.id, opacity)
    })
}

/// Real account: `disney_open::open` with one `Account` for the whole program, made at the
/// first Disney+ playback (`disney_open::connect`: public login page and SDK configuration). A
/// failed connect is tried again at the next playback. Errors as the play command: the message
/// on the details page.
fn disney_opener(net: Arc<dyn disney_play::Net>, login: PathBuf, opacity: u8, playlists: disney_open::Playlists) -> Opener {
    let shared: Mutex<Option<Arc<Account>>> = Mutex::new(None);
    Arc::new(move |key: &TitleKey| {
        let t = disney_open::title_ref(&key.id).ok_or_else(|| anyhow!("無法播放這部影片。"))?;
        let account = {
            let mut g = shared.lock().unwrap_or_else(|e| e.into_inner());
            match &*g {
                Some(a) => a.clone(),
                None => {
                    let a = disney_open::connect(net.clone(), &login)?;
                    eprintln!("[browse] service=disney account ready");
                    *g = Some(a.clone());
                    a
                }
            }
        };
        disney_open::open(&account, &t, opacity, &playlists)
    })
}

/// The Disney+ catalog, made at its first request (on a request thread): the public login page
/// (client id), the SDK configuration (endpoints), then `DisneyCatalog` with the tokens of the
/// login data file. A failed start is tried again at the next request.
struct DisneyLazy {
    login: PathBuf,
    catalog: Mutex<Option<Arc<DisneyCatalog>>>,
}

impl DisneyLazy {
    fn new(login: PathBuf) -> DisneyLazy {
        DisneyLazy { login, catalog: Mutex::new(None) }
    }

    /// Re-login (M5): make the catalog again at the next request (it reads the login data file).
    fn reload(&self) {
        *self.catalog.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn catalog(&self) -> Res<Arc<DisneyCatalog>> {
        let mut g = self.catalog.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = &*g {
            return Ok(c.clone());
        }
        let c = Arc::new(disney_connect(&self.login).map_err(|e| {
            // Names and statuses only (the errors of `disney_auth` carry no token).
            eprintln!("[disney] catalog start failed: {e:#}");
            if disney_auth::is_login_expired(&e) { CatalogError::NotLoggedIn("disney") } else { CatalogError::Network }
        })?);
        *g = Some(c.clone());
        Ok(c)
    }
}

impl Source for DisneyLazy {
    fn home(&self, rows: usize, per_row: usize) -> Res<cat::Home> {
        self.catalog()?.home(rows, per_row)
    }
    fn row_op(&self, old: &cat::Row, from: u32, rows: usize, per_row: usize) -> Res<cat::RowOutcome> {
        self.catalog()?.row_op(old, from, rows, per_row)
    }
    fn details(&self, id: &str) -> Res<cat::Details> {
        self.catalog()?.details(id)
    }
    fn seasons(&self, show_id: &str) -> Res<Vec<cat::Season>> {
        self.catalog()?.seasons(show_id)
    }
    fn episodes(&self, season_id: &str, from: u32) -> Res<cat::Page<cat::Episode>> {
        self.catalog()?.episodes(season_id, from)
    }
    fn search(&self, term: &str, from: u32) -> Res<cat::Page<cat::TitleRef>> {
        self.catalog()?.search(term, from)
    }
    fn continue_watching(&self) -> Res<Option<cat::Row>> {
        self.catalog()?.continue_watching()
    }
    fn profiles(&self) -> Result<Vec<Profile>, ProfileError> {
        self.catalog()?.profiles()
    }
    /// `pin` is moved on; when the catalog cannot start, it is dropped (zeroed) here.
    fn switch_profile(&self, id: &str, pin: Option<Secret>) -> Result<(), ProfileError> {
        self.catalog()?.switch_profile(id, pin)
    }
    /// The fixed list: the catalog is not made, no request (UX-NAV-DSN lead decision 1).
    fn pages(&self) -> Vec<NavPage> {
        disney_catalog::PAGES.to_vec()
    }
    fn page(&self, kind: NavPage, rows: usize, per_row: usize) -> std::result::Result<cat::Home, PageError> {
        self.catalog()?.page(kind, rows, per_row)
    }
}

/// `NFVIEW_FAKE_AUTH_EXPIRED=<service id>[,<service id>]` (M5, docs/multiservice/plan.md 9):
/// the services whose login counts as expired. An unknown id prints one warning and is ignored.
fn parse_expired(s: &str) -> Vec<ServiceId> {
    let mut out = Vec::new();
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match [ServiceId::Netflix, ServiceId::Disney].into_iter().find(|id| id.name() == part) {
            Some(id) if !out.contains(&id) => out.push(id),
            Some(_) => {}
            None => eprintln!("[browse] NFVIEW_FAKE_AUTH_EXPIRED: unknown service id, ignored"),
        }
    }
    out
}

/// The Netflix login data file (`Cookies::load` reads it). Only its modification time is used
/// here. Fake data mode: `omniplay/fake/netflix/cookies.json` (REQ-CLI-063).
fn netflix_login_file() -> PathBuf {
    omniplay::userenv::netflix_dir().join("cookies.json")
}

/// The catalog cache to read when the login of `id` expired: the profile remembered in
/// `services.json` (lead #205 point 4), read at each use. None: no remembered profile.
fn remembered_cache(base: &Path, id: ServiceId) -> Arc<dyn Fn() -> Option<PathBuf> + Send + Sync> {
    let base = base.to_path_buf();
    Arc::new(move || omniplay::catalog_cache::remembered_dir(&base, id, &omniplay::userenv::services_file()))
}

/// Login hooks of a `--fake` service: the login data file path under `omniplay/fake/`
/// (REQ-CLI-063), nothing to reload. The fakes write their cache as `browse::FAKE_PROFILE`;
/// it is read when `services.json` remembers that profile.
fn fake_auth(file: PathBuf, base: &Path, id: ServiceId) -> Auth {
    Auth { file, reload: Arc::new(|| {}), cache_dir: remembered_cache(base, id) }
}

/// `NFVIEW_FAKE_AUTH_EXPIRED` of one service: every call fails as "not logged in" without
/// reaching the catalog. The login data file is not changed. The injection ends at the first
/// reload after the file's modification time changed (`lift_if_changed`), so a re-login can be
/// tested with `touch` (REQ-MSV-042, 043).
struct AuthExpired {
    service: ServiceId,
    inner: Arc<dyn Source>,
    file: PathBuf,
    on: AtomicBool,
    /// Modification time at the start (None: no file).
    seen: Mutex<Option<SystemTime>>,
}

impl AuthExpired {
    fn new(service: ServiceId, inner: Arc<dyn Source>, file: PathBuf) -> AuthExpired {
        let seen = Mutex::new(browse_relogin::mtime(&file));
        AuthExpired { service, inner, file, on: AtomicBool::new(true), seen }
    }

    /// End the injection when the login data file changed since the start.
    fn lift_if_changed(&self) {
        let now = browse_relogin::mtime(&self.file);
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if now != *seen {
            *seen = now;
            if self.on.swap(false, Ordering::SeqCst) {
                eprintln!("[browse] service={} fake auth expired: lifted (login file changed)", self.service.name());
            }
        }
    }

    fn gate(&self) -> Res<()> {
        if self.on.load(Ordering::SeqCst) { Err(CatalogError::NotLoggedIn(self.service.name())) } else { Ok(()) }
    }
}

impl Source for AuthExpired {
    fn home(&self, rows: usize, per_row: usize) -> Res<cat::Home> {
        self.gate()?;
        self.inner.home(rows, per_row)
    }
    fn row_op(&self, old: &cat::Row, from: u32, rows: usize, per_row: usize) -> Res<cat::RowOutcome> {
        self.gate()?;
        self.inner.row_op(old, from, rows, per_row)
    }
    fn details(&self, id: &str) -> Res<cat::Details> {
        self.gate()?;
        self.inner.details(id)
    }
    fn seasons(&self, show_id: &str) -> Res<Vec<cat::Season>> {
        self.gate()?;
        self.inner.seasons(show_id)
    }
    fn episodes(&self, season_id: &str, from: u32) -> Res<cat::Page<cat::Episode>> {
        self.gate()?;
        self.inner.episodes(season_id, from)
    }
    fn search(&self, term: &str, from: u32) -> Res<cat::Page<cat::TitleRef>> {
        self.gate()?;
        self.inner.search(term, from)
    }
    fn continue_watching(&self) -> Res<Option<cat::Row>> {
        self.gate()?;
        self.inner.continue_watching()
    }
    fn after_play(&self, id: &str) {
        self.inner.after_play(id)
    }
    fn profiles(&self) -> std::result::Result<Vec<Profile>, ProfileError> {
        self.gate()?;
        self.inner.profiles()
    }
    fn switch_profile(&self, id: &str, pin: Option<Secret>) -> std::result::Result<(), ProfileError> {
        self.gate()?;
        self.inner.switch_profile(id, pin)
    }
    /// No request: the top bar shows the pages of the fake also while its login is expired.
    fn pages(&self) -> Vec<NavPage> {
        self.inner.pages()
    }
    fn page(&self, kind: NavPage, rows: usize, per_row: usize) -> std::result::Result<cat::Home, PageError> {
        self.gate()?;
        self.inner.page(kind, rows, per_row)
    }
}

/// One Netflix login: the cookies, the `Site`, the catalog and the playback `Msl` (made at the
/// first playback).
struct NetflixLive {
    cookies: Cookies,
    site: Arc<RwLock<Site>>,
    catalog: Arc<Catalog>,
    msl: Mutex<Option<Arc<Msl>>>,
}

/// The connect function of `NetflixLogin` (tests replace it).
type Connect = fn() -> Result<Arc<NetflixLive>>;

/// The Netflix login of the real account (M5). `reload` reads the login data file and `/browse`
/// again (after `omniplay login netflix` in a terminal); until then every call is "not logged in".
/// Netflix removed at the start (M6, `services.json`): not started, no request. The first call
/// after it is added back connects through `reload` (TD-MSV-LAZY).
struct NetflixLogin {
    /// None: not started.
    live: Mutex<Option<Res<Arc<NetflixLive>>>>,
    connect: Connect,
}

impl NetflixLogin {
    /// The login at the start. Not logged in (`Site::fetch`) is a state, not an error; other
    /// errors end the program, as before M5. Netflix removed: no connect.
    fn start() -> Result<NetflixLogin> {
        // A file that cannot be read: every service is in (as `ServiceSet::load`).
        let enabled = omniplay::svcconfig::ServicesConfig::load(&omniplay::userenv::services_file()).map_or(true, |c| c.enabled(ServiceId::Netflix));
        Self::start_with(enabled, Self::connect)
    }

    fn start_with(enabled: bool, connect: Connect) -> Result<NetflixLogin> {
        if !enabled {
            eprintln!("[browse] service=netflix removed: not started");
            return Ok(NetflixLogin { live: Mutex::new(None), connect });
        }
        let live = match connect() {
            Ok(l) => Ok(l),
            Err(e) if Self::not_logged_in(&e) => {
                eprintln!("[browse] service=netflix login expired at the start");
                Err(CatalogError::NotLoggedIn(ServiceId::Netflix.name()))
            }
            Err(e) => return Err(e),
        };
        Ok(NetflixLogin { live: Mutex::new(Some(live)), connect })
    }

    fn connect() -> Result<Arc<NetflixLive>> {
        let cookies = Cookies::load()?;
        let site = msl::shared(Site::fetch(&cookies)?);
        let catalog = Arc::new(Catalog::new(cookies.clone(), site.clone()));
        Ok(Arc::new(NetflixLive { cookies, site, catalog, msl: Mutex::new(None) }))
    }

    fn not_logged_in(e: &anyhow::Error) -> bool {
        matches!(e.downcast_ref::<msl::SiteError>(), Some(msl::SiteError::NotLoggedIn(_)))
    }

    /// Re-login: a new login from the login data file. A failure keeps no old login.
    fn reload(&self) {
        let live = self.reconnect();
        *self.live.lock().unwrap_or_else(|e| e.into_inner()) = Some(live);
    }

    fn reconnect(&self) -> Res<Arc<NetflixLive>> {
        let live = (self.connect)().map_err(|e| {
            let expired = Self::not_logged_in(&e) || e.downcast_ref::<msl::SiteError>().is_none();
            // Not the message: it may name the file path.
            eprintln!("[browse] service=netflix reload failed not_logged_in={expired}");
            if expired { CatalogError::NotLoggedIn(ServiceId::Netflix.name()) } else { CatalogError::Network }
        });
        if live.is_ok() {
            eprintln!("[browse] service=netflix reload ok");
        }
        live
    }

    /// Not started: the first call (after Netflix is added back) connects through `reload`,
    /// under the lock, so one connect only. A network failure stays not started (the next call
    /// connects again); "not logged in" is kept until the re-login (M5).
    fn live(&self) -> Res<Arc<NetflixLive>> {
        let mut g = self.live.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(l) = &*g {
            return l.clone();
        }
        eprintln!("[browse] service=netflix first use: start");
        let l = self.reconnect();
        if !matches!(l, Err(CatalogError::Network)) {
            *g = Some(l.clone());
        }
        l
    }

    fn catalog(&self) -> Res<Arc<Catalog>> {
        Ok(self.live()?.catalog.clone())
    }
}

impl Source for NetflixLogin {
    fn home(&self, rows: usize, per_row: usize) -> Res<cat::Home> {
        Source::home(self.catalog()?.as_ref(), rows, per_row)
    }
    fn row_op(&self, old: &cat::Row, from: u32, rows: usize, per_row: usize) -> Res<cat::RowOutcome> {
        Source::row_op(self.catalog()?.as_ref(), old, from, rows, per_row)
    }
    fn details(&self, id: &str) -> Res<cat::Details> {
        Source::details(self.catalog()?.as_ref(), id)
    }
    fn seasons(&self, show_id: &str) -> Res<Vec<cat::Season>> {
        Source::seasons(self.catalog()?.as_ref(), show_id)
    }
    fn episodes(&self, season_id: &str, from: u32) -> Res<cat::Page<cat::Episode>> {
        Source::episodes(self.catalog()?.as_ref(), season_id, from)
    }
    fn search(&self, term: &str, from: u32) -> Res<cat::Page<cat::TitleRef>> {
        Source::search(self.catalog()?.as_ref(), term, from)
    }
    fn continue_watching(&self) -> Res<Option<cat::Row>> {
        Source::continue_watching(self.catalog()?.as_ref())
    }
    fn after_play(&self, id: &str) {
        if let Ok(c) = self.catalog() {
            Source::after_play(c.as_ref(), id)
        }
    }
    fn profiles(&self) -> std::result::Result<Vec<Profile>, ProfileError> {
        Source::profiles(self.catalog()?.as_ref())
    }
    fn switch_profile(&self, id: &str, pin: Option<Secret>) -> std::result::Result<(), ProfileError> {
        Source::switch_profile(self.catalog()?.as_ref(), id, pin)
    }
    fn postplay(&self, id: &str) -> Option<cat::PostPlay> {
        Source::postplay(self.catalog().ok()?.as_ref(), id)
    }
    fn current(&self, ids: &[String]) -> Res<Vec<(String, cat::CurrentEp)>> {
        Source::current(self.catalog()?.as_ref(), ids)
    }
    /// UX-NAV-MY: no connect, no request (as `AuthExpired::pages`): the top bar shows 我的清單
    /// also before the first use and while the login is expired.
    fn pages(&self) -> Vec<NavPage> {
        cat::PAGES.to_vec()
    }
    fn page(&self, kind: NavPage, rows: usize, per_row: usize) -> std::result::Result<cat::Home, PageError> {
        Source::page(self.catalog()?.as_ref(), kind, rows, per_row)
    }
}

/// One GET of a public Disney+ page with the web client's User-Agent.
fn disney_get(http: &disney_auth::NetHttp, url: &str, what: &str) -> Result<String> {
    let req = disney_auth::Req {
        method: "GET",
        url: url.into(),
        headers: vec![("User-Agent".into(), disney_auth::USER_AGENT.into()), ("Accept-Language".into(), "en-US".into())],
        body: None,
    };
    let r = http.send(&req)?;
    if r.status != 200 {
        bail!("Disney+ {what}: HTTP {}", r.status);
    }
    Ok(r.body)
}

/// The explore endpoints of the SDK configuration (`services.explore.client.endpoints`): name
/// to URL template. Only https URLs.
fn explore_endpoints(cfg: &Value) -> Result<HashMap<String, String>> {
    let list = cfg.pointer("/services/explore/client/endpoints").and_then(Value::as_object).ok_or_else(|| anyhow!("Disney+ SDK config: no explore endpoints"))?;
    Ok(list
        .iter()
        .filter_map(|(k, v)| Some((k.clone(), v.get("href")?.as_str()?.to_string())))
        .filter(|(_, h)| h.starts_with("https://"))
        .collect())
}

/// The catalog: public login page, SDK configuration, then the session values from the
/// access token (`disney_catalog::Session::from_token`: the region, else US).
fn disney_connect(login: &Path) -> Result<DisneyCatalog> {
    let http = disney_auth::NetHttp::new();
    let web = disney_auth::parse_web_client(&disney_get(&http, disney_auth::LOGIN_PAGE, "login page")?)?;
    let cfg: Value = serde_json::from_str(&disney_get(&http, &disney_auth::config_url(&web.client_id), "SDK config")?).map_err(|_| anyhow!("Disney+ SDK config is not JSON"))?;
    let auth = disney_auth::parse_endpoints(&cfg)?;
    let explore = explore_endpoints(&cfg)?;
    let token = disney_catalog::LoginToken::new(Box::new(http), web, auth, login.to_path_buf());
    let session = disney_catalog::Session::from_token(token.access()?.expose());
    let region = session.region.as_deref().unwrap_or("default");
    eprintln!("[disney] catalog ready endpoints={} region={region}", explore.len());
    Ok(DisneyCatalog::new(explore, session, Box::new(token)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use omniplay::disney_auth::{Secret, Tokens};
    use omniplay::disney_play::{PlayError, Request};
    use omniplay::hls;
    use std::collections::VecDeque;

    fn unix_now() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }

    macro_rules! fixture {
        ($f:literal) => {
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/disney/", $f)).to_vec()
        };
    }

    /// Fake values: the tests check that no message shows them.
    const ACCESS: &str = "FAKE-ACCESS-TOKEN-M3";
    const REFRESH: &str = "FAKE-REFRESH-TOKEN-M3";
    const ENTITY: &str = "entity-00000000-0000-4000-8000-000000000001";
    const MASTER: &str = "https://cdn.example.invalid/ps01/disney/fake/ctr-all.m3u8";

    /// Fake transport: answers in order from a script of (part of the URL, status, body).
    struct FakeNet {
        script: Mutex<VecDeque<(&'static str, u16, Vec<u8>)>>,
        seen: Mutex<Vec<String>>,
    }

    impl FakeNet {
        fn new() -> Arc<FakeNet> {
            Arc::new(FakeNet { script: Mutex::default(), seen: Mutex::default() })
        }
        fn push(&self, script: Vec<(&'static str, u16, Vec<u8>)>) {
            self.script.lock().unwrap().extend(script);
        }
        fn left(&self) -> usize {
            self.script.lock().unwrap().len()
        }
    }

    impl disney_play::Net for FakeNet {
        fn send(&self, req: &Request) -> Result<(u16, Vec<u8>)> {
            self.seen.lock().unwrap().push(req.url.clone());
            let (want, status, body) = self.script.lock().unwrap().pop_front().unwrap_or(("(none)", 500, Vec::new()));
            assert!(req.url.contains(want), "unexpected request {} (want {want})", req.url);
            Ok((status, body))
        }
    }

    /// The fixture playlists in place of `hls::open` (no request).
    fn playlists() -> disney_open::Playlists {
        Arc::new(|url: &str| {
            assert_eq!(url, MASTER);
            let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
            let m = hls::parse_master(&text(fixture!("play_master.m3u8")), url)?;
            let selection = hls::select(&m, disney_play::MAX_RESOLUTION)?;
            let v = hls::parse_media(&text(fixture!("play_video.m3u8")), &selection.video.uri)?;
            Ok(hls::Title { protection: hls::title_protection(&m, &[&v]), pssh: hls::widevine_pssh(&m, &[&v]), selection })
        })
    }

    /// A login data file with a token that does not need a refresh.
    fn login_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("omniplay-m3-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("login.json");
        let t = Tokens { access: Secret::new(ACCESS), refresh: Secret::new(REFRESH), expires_at: unix_now() + 3600 };
        disney_auth::save_tokens(&path, &t).unwrap();
        path
    }

    fn connect_script() -> Vec<(&'static str, u16, Vec<u8>)> {
        vec![("/identity/login", 200, fixture!("play_login_page.html")), ("client-sdk-configs", 200, fixture!("play_sdk_config.json"))]
    }

    fn me(ads: bool) -> (&'static str, u16, Vec<u8>) {
        ("operationName=EntitledGraphMeQuery", 200, if ads { fixture!("play_me_ads.json") } else { fixture!("play_me_no_ads.json") })
    }

    /// `getPage` of the title (DEF-DSN-DEEPLINK): its playback action's deeplinkId.
    fn page() -> (&'static str, u16, Vec<u8>) {
        ("/page/entity-", 200, br#"{"data":{"page":{"actions":[{"type":"playback","deeplinkId":"d1"}]}}}"#.to_vec())
    }

    fn key() -> TitleKey {
        TitleKey::new(ServiceId::Disney, ENTITY)
    }

    fn open_err(opener: &Opener) -> String {
        match opener(&key()) {
            Ok(_) => panic!("opened"),
            Err(e) => e.to_string(),
        }
    }

    /// The opener: one connect (login page, SDK configuration), then the playback requests and
    /// the fixture playlists. The second playback reuses the account (no second connect).
    #[test]
    fn disney_opener_opens() {
        let net = FakeNet::new();
        let path = login_file("ok");
        let opener = disney_opener(net.clone(), path, 0, playlists());
        for first in [true, false] {
            if first {
                net.push(connect_script());
            }
            net.push(vec![me(false), page(), ("/deeplink?refId=d1&", 200, fixture!("play_deeplink.json")), ("/playback/ctr-regular", 200, fixture!("play_media_payload.json"))]);
            let o = opener(&key()).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(net.left(), 0);
            assert_eq!(o.source.name, ENTITY);
            assert!(o.source.video.url.ends_with("/play_video.m3u8"), "{}", o.source.video.url);
            assert!(!o.source.pssh.is_empty());
            assert_eq!(o.cfg.audio, vec!["English".to_string()]);
            assert!(!o.cfg.test_content);
        }
        let seen = net.seen.lock().unwrap().clone();
        assert_eq!(seen.iter().filter(|u| u.contains("/identity/login")).count(), 1, "{seen:?}");
        assert_eq!(seen.len(), 2 + 4 * 2);
    }

    /// The 4 errors of lead decision 5: the `disney_play` message, no service name, no token.
    #[test]
    fn disney_opener_errors() {
        let quota = ("/playback/ctr-regular", 403, fixture!("play_error_quota.json"));
        let region = ("/playback/ctr-regular", 403, fixture!("play_error_region.json"));
        let deeplink = ("/deeplink", 200, fixture!("play_deeplink.json"));
        let cases = [
            ("ads", vec![me(true)], PlayError::AdPlan),
            ("quota", vec![me(false), page(), deeplink.clone(), quota], PlayError::Quota),
            ("region", vec![me(false), page(), deeplink.clone(), region], PlayError::Region),
            ("auth", vec![me(false), page(), ("/deeplink", 401, fixture!("play_error_auth.json"))], PlayError::Auth),
        ];
        for (name, script, want) in cases {
            let net = FakeNet::new();
            let opener = disney_opener(net.clone(), login_file(name), 0, playlists());
            net.push(connect_script());
            net.push(script);
            let msg = open_err(&opener);
            assert_eq!(msg, want.to_string(), "{name}");
            assert_eq!(net.left(), 0, "{name}");
            for bad in ["Disney", ACCESS, REFRESH] {
                assert!(!msg.contains(bad), "{name}: {msg}");
            }
        }
        // Login expired: the message names the login command.
        assert!(PlayError::Auth.to_string().contains("omniplay login disney"));
        // No login data file: the same message, before any playback request.
        let net = FakeNet::new();
        let opener = disney_opener(net.clone(), std::env::temp_dir().join("omniplay-m3-none/login.json"), 0, playlists());
        net.push(connect_script());
        assert_eq!(open_err(&opener), PlayError::Auth.to_string());
        assert_eq!(net.left(), 0);
    }

    /// A failed connect: the general message; the next playback connects again.
    #[test]
    fn disney_opener_connect_failure() {
        let net = FakeNet::new();
        let opener = disney_opener(net.clone(), login_file("connect"), 0, playlists());
        net.push(vec![("/identity/login", 503, Vec::new())]);
        assert_eq!(open_err(&opener), "無法連線到服務。請檢查網路後重新播放。");
        net.push(connect_script());
        net.push(vec![me(true)]);
        assert_eq!(open_err(&opener), PlayError::AdPlan.to_string());
        assert_eq!(net.left(), 0);
        // A key that is not a Disney+ page id: no request.
        let k = TitleKey::new(ServiceId::Disney, "season-1");
        assert!(opener(&k).is_err());
        assert_eq!(net.left(), 0);
    }

    /// `NFVIEW_FAKE_AUTH_EXPIRED`: service ids separated by commas; unknown ids and repeats are
    /// left out.
    #[test]
    fn fake_auth_expired_parse() {
        assert_eq!(parse_expired(""), Vec::<ServiceId>::new());
        assert_eq!(parse_expired("disney"), [ServiceId::Disney]);
        assert_eq!(parse_expired("netflix,disney"), [ServiceId::Netflix, ServiceId::Disney]);
        assert_eq!(parse_expired(" disney , hulu,,disney "), [ServiceId::Disney]);
        assert_eq!(parse_expired("Disney"), Vec::<ServiceId>::new());
    }

    /// The injection: every call is "not logged in", the inner source is not asked. A reload
    /// with the same modification time keeps it; after the time changed, the calls go through.
    #[test]
    fn fake_auth_expired_lifts_after_mtime_change() {
        let dir = std::env::temp_dir().join(format!("omniplay-m5-inject-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("login.json");
        std::fs::write(&file, b"{\"test\":true}").unwrap();
        let fixtures = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/browse");
        let mut f = FakeSource::load_disney(&fixtures).unwrap().unwrap();
        f.delay = Duration::ZERO;
        let g = AuthExpired::new(ServiceId::Disney, Arc::new(f), file.clone());
        assert_eq!(g.home(5, 5), Err(CatalogError::NotLoggedIn("disney")));
        assert_eq!(g.search("x", 0), Err(CatalogError::NotLoggedIn("disney")));
        assert!(g.profiles().is_err());
        g.lift_if_changed();
        assert_eq!(g.home(5, 5), Err(CatalogError::NotLoggedIn("disney")));
        let t = SystemTime::now() + Duration::from_secs(10);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(t).unwrap();
        // Not lifted before a reload.
        assert!(g.home(5, 5).is_err());
        g.lift_if_changed();
        assert!(g.home(5, 5).is_ok());
        // The login data file is not changed by the injection.
        assert_eq!(std::fs::read(&file).unwrap(), b"{\"test\":true}");
        // No file at the start, made later: a change too.
        let g = AuthExpired::new(ServiceId::Disney, Arc::new(FakeSource::load_disney(&fixtures).unwrap().unwrap()), dir.join("new.json"));
        std::fs::write(dir.join("new.json"), b"{}").unwrap();
        g.lift_if_changed();
        assert!(g.home(1, 1).is_ok());
    }

    static EXPIRED_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static NET_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static ON_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// No login data file: not a `SiteError` (as `Cookies::load`).
    fn connect_expired() -> Result<Arc<NetflixLive>> {
        EXPIRED_CALLS.fetch_add(1, Ordering::SeqCst);
        bail!("no login data")
    }
    fn connect_net() -> Result<Arc<NetflixLive>> {
        NET_CALLS.fetch_add(1, Ordering::SeqCst);
        Err(msl::SiteError::Network("test".into()).into())
    }
    fn connect_on() -> Result<Arc<NetflixLive>> {
        ON_CALLS.fetch_add(1, Ordering::SeqCst);
        Err(msl::SiteError::NotLoggedIn("test".into()).into())
    }

    /// TD-MSV-LAZY: Netflix removed at the start, no connect. Added back: the first call
    /// connects once; "not logged in" is kept (re-login screen, M5) until a reload.
    #[test]
    fn netflix_removed_no_connect_until_used() {
        let n = || EXPIRED_CALLS.load(Ordering::SeqCst);
        let nf = NetflixLogin::start_with(false, connect_expired).unwrap();
        assert_eq!(n(), 0);
        assert!(nf.live.lock().unwrap().is_none());
        // Added back: the profile flow asks first.
        assert!(matches!(nf.profiles(), Err(ProfileError::Failed(CatalogError::NotLoggedIn("netflix")))));
        assert_eq!(n(), 1);
        assert_eq!(nf.home(5, 5).err(), Some(CatalogError::NotLoggedIn("netflix")));
        assert_eq!(n(), 1);
        // UX-NAV-MY: the pages need no login; the page gives the login error, no panic.
        assert_eq!(nf.pages(), [NavPage::My]);
        assert_eq!(nf.page(NavPage::My, 5, 5), Err(PageError::Failed(CatalogError::NotLoggedIn("netflix"))));
        assert_eq!(n(), 1);
        nf.reload();
        assert_eq!(n(), 2);
    }

    /// A network failure at the first use stays not started: the next call connects again.
    #[test]
    fn netflix_first_use_network_failure_retries() {
        let n = || NET_CALLS.load(Ordering::SeqCst);
        let nf = NetflixLogin::start_with(false, connect_net).unwrap();
        assert_eq!(n(), 0);
        assert_eq!(nf.pages(), [NavPage::My], "UX-NAV-MY: no connect for the pages");
        assert_eq!(n(), 0);
        assert_eq!(nf.home(5, 5).err(), Some(CatalogError::Network));
        assert_eq!(n(), 1);
        assert_eq!(nf.search("x", 0).err(), Some(CatalogError::Network));
        assert_eq!(n(), 2);
    }

    /// Netflix in: connect at the start, as before (not logged in is a state).
    #[test]
    fn netflix_enabled_connects_at_start() {
        let nf = NetflixLogin::start_with(true, connect_on).unwrap();
        assert_eq!(ON_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(nf.home(5, 5).err(), Some(CatalogError::NotLoggedIn("netflix")));
        assert_eq!(ON_CALLS.load(Ordering::SeqCst), 1);
        // Other errors end the program.
        assert!(NetflixLogin::start_with(true, || Err(msl::SiteError::Network("test".into()).into())).is_err());
    }

    /// UX-NAV-DSN lead decision 1: the pages of Disney+ come without making the catalog (no
    /// request, no login data file read).
    #[test]
    fn disney_lazy_pages_make_no_catalog() {
        let lazy = DisneyLazy::new(PathBuf::from("/nonexistent/omniplay-test/login.json"));
        assert_eq!(lazy.pages(), [NavPage::Shows, NavPage::Movies, NavPage::My]);
        assert!(lazy.catalog.lock().unwrap().is_none());
    }
}
