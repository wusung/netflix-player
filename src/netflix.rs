//! Netflix web client: login (`nfview login netflix`), manifest and license through MSL,
//! the engine's license provider (`NetflixLicense`), and `nfpoc probe`.

use crate::cdm::{self, Cdm};
use crate::msl::{self, Cookies, Msl, Site};
use crate::nfsource;
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};

// Netflix Widevine service certificate (privacy mode), from plugin.video.netflix.
const SERVICE_CERT: &str = concat!(
    "Cr0CCAMSEOVEukALwQ8307Y2+LVP+0MYh/HPkwUijgIwggEKAoIBAQDm875btoWUbGqQD8eA",
    "GuBlGY+Pxo8YF1LQR+Ex0pDONMet8EHslcZRBKNQ/09RZFTP0vrYimyYiBmk9GG+S0wB3CRI",
    "TgweNE15cD33MQYyS3zpBd4z+sCJam2+jj1ZA4uijE2dxGC+gRBRnw9WoPyw7D8RuhGSJ95O",
    "Etzg3Ho+mEsxuE5xg9LM4+Zuro/9msz2bFgJUjQUVHo5j+k4qLWu4ObugFmc9DLIAohL58UR",
    "5k0XnvizulOHbMMxdzna9lwTw/4SALadEV/CZXBmswUtBgATDKNqjXwokohncpdsWSauH6vf",
    "S6FXwizQoZJ9TdjSGC60rUB2t+aYDm74cIuxAgMBAAE6EHRlc3QubmV0ZmxpeC5jb20SgAOE",
    "0y8yWw2Win6M2/bw7+aqVuQPwzS/YG5ySYvwCGQd0Dltr3hpik98WijUODUr6PxMn1ZYXOLo",
    "3eED6xYGM7Riza8XskRdCfF8xjj7L7/THPbixyn4mULsttSmWFhexzXnSeKqQHuoKmerqu0n",
    "u39iW3pcxDV/K7E6aaSr5ID0SCi7KRcL9BCUCz1g9c43sNj46BhMCWJSm0mx1XFDcoKZWhpj",
    "5FAgU4Q4e6f+S8eX39nf6D6SJRb4ap7Znzn7preIvmS93xWjm75I6UBVQGo6pn4qWNCgLYlG",
    "GCQCUm5tg566j+/g5jvYZkTJvbiZFwtjMW5njbSRwB3W4CrKoyxw4qsJNSaZRTKAvSjTKdqV",
    "DXV/U5HK7SaBA6iJ981/aforXbd2vZlRXO/2S+Maa2mHULzsD+S5l4/YGpSt7PnkCe25F+nA",
    "ovtl/ogZgjMeEdFyd/9YMYjOS4krYmwp3yJ7m9ZzYCQ6I8RQN4x/yLlHG5RH/+WNLNUs6JAZ",
    "0fFdCmw="
);
// Fixed pre-init PSSH (KID 0000000003d267490000000000000000) used before the manifest.
const PREINIT_PSSH: &str = "AAAANHBzc2gAAAAA7e+LqXnWSs6jyCfc1R0h7QAAABQIARIQAAAAAAPSZ0kAAAAAAAAAAA==";

pub fn login() -> Result<()> {
    eprintln!("Paste cookie values from Chrome (DevTools > Application > Cookies > https://www.netflix.com).");
    let cookies = msl::config_dir().join("cookies.json");
    eprintln!("Input is hidden. Values are stored only in {} (mode 600).", cookies.display());
    let a = rpassword::prompt_password("NetflixId: ")?;
    let b = rpassword::prompt_password("SecureNetflixId: ")?;
    let c = rpassword::prompt_password("nfvdid (optional, Enter to skip): ")?;
    if a.trim().is_empty() || b.trim().is_empty() {
        bail!("NetflixId and SecureNetflixId are required");
    }
    let mut v = json!({"NetflixId": a.trim(), "SecureNetflixId": b.trim()});
    if !c.trim().is_empty() {
        v["nfvdid"] = json!(c.trim());
    }
    msl::write_private(&cookies, v.to_string().as_bytes())?;
    // Verify the cookies against the website (no MSL yet).
    let site = Site::fetch(&Cookies::load()?)?;
    eprintln!("OK: cookies accepted by netflix.com (ESN prefix {}).", site.esn.split('-').take(2).collect::<Vec<_>>().join("-"));
    Ok(())
}

/// Title id from a number or a `/watch/<id>` URL.
pub fn parse_id(arg: &str) -> Result<u64> {
    if let Some(c) = regex::Regex::new(r"/watch/(\d+)").unwrap().captures(arg) {
        return Ok(c[1].parse()?);
    }
    let digits: String = arg
        .rsplit(['/', '='])
        .find(|s| !s.is_empty() && s.chars().next().unwrap().is_ascii_digit())
        .unwrap_or(arg)
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().with_context(|| format!("no numeric title id in {arg:?}"))
}

/// Pick the streams for `probe` from the parsed manifest (`nfsource`): the video URL, and the
/// two stderr lines qa compares: `video ... | audio ...` and `subtitles <lang>: found|not available`.
fn prepare(m: &Value, max_h: Option<u32>, want: &str) -> Result<(String, [String; 2])> {
    let t = nfsource::from_manifest(m, max_h)?;
    let (v, a) = (&t.video, &t.audio[t.default_audio]);
    let l1 = format!(
        "video {} {}x{} {} kbps | audio {} {} {} kbps",
        v.stream.profile, v.width, v.height, v.stream.bitrate_kbps, a.lang, a.stream.profile, a.stream.bitrate_kbps
    );
    // Subtitles: WebVTT (not encrypted), first non-forced track in the wanted language.
    let subs = t.texts.iter().any(|x| !x.forced && x.lang == want);
    let l2 = format!("subtitles {want}: {}", if subs { "found" } else { "not available" });
    Ok((v.stream.url.clone(), [l1, l2]))
}

/// URL of the highest-resolution H.264 video (at most NFPLAY_MAX_HEIGHT). Prints the chosen
/// video and native audio, and whether subtitles in NFPLAY_SUB_LANG (default zh-Hant) exist.
fn pick_streams(m: &Value) -> Result<String> {
    let max_h = std::env::var("NFPLAY_MAX_HEIGHT").ok().and_then(|v| v.parse().ok());
    let want = std::env::var("NFPLAY_SUB_LANG").unwrap_or_else(|_| "zh-Hant".into());
    let (video, lines) = prepare(m, max_h, &want)?;
    for l in lines {
        eprintln!("{l}");
    }
    Ok(video)
}

struct Release {
    href: String,
    sid: String,
}

/// Result of `negotiate`. `xid` is set even when the license has no release link
/// (B4 playback events use it).
struct Negotiated {
    manifest: Value,
    release: Option<Release>,
    xid: String,
}

/// An error for the log, URL queries cut (`seek_index::redact_queries`, G7-PLAY review N3).
fn log_err(e: &anyhow::Error) -> String {
    crate::seek_index::redact_queries(&format!("{e:#}"))
}

/// Log the result of a release. `after_error`: sent on an error path (G7-NET3).
fn report_release(res: Result<()>, after_error: bool) {
    match (res, after_error) {
        (Ok(()), false) => eprintln!("license released"),
        (Err(e), false) => eprintln!("license release failed: {}", log_err(&e)),
        (Ok(()), true) => eprintln!("license released after error"),
        (Err(e), true) => eprintln!("license release after error failed: {}", log_err(&e)),
    }
}

/// A license the server has issued, from `msl.license` until it is handed on (`keep`) or
/// released (`release`). Dropped in any other way (an error path), it sends the release.
/// Each way takes the link out first, so one license is released at most once (E123).
struct PendingRelease<F: Fn(&Release) -> Result<()>> {
    link: Option<Release>,
    send: F,
}

impl<F: Fn(&Release) -> Result<()>> PendingRelease<F> {
    fn new(link: Option<Release>, send: F) -> Self {
        PendingRelease { link, send }
    }

    /// Hand the license on; the caller releases it after playback.
    fn keep(mut self) -> Option<Release> {
        self.link.take()
    }

    /// Release now. `None`: the license has no release link.
    fn release(mut self) -> Option<Result<()>> {
        let r = self.link.take()?;
        Some((self.send)(&r))
    }
}

impl<F: Fn(&Release) -> Result<()>> Drop for PendingRelease<F> {
    fn drop(&mut self) {
        if let Some(r) = self.link.take() {
            report_release((self.send)(&r), true);
        }
    }
}

/// The network and CDM steps of the license exchange, replaceable in tests.
trait LicenseSteps {
    /// License request. The first try (`retry` false) uses the manifest's session and
    /// challenge; the retry asks for a new challenge with the title PSSH.
    fn request(&mut self, retry: bool) -> Result<(Vec<u8>, Option<Release>)>;
    /// Apply the license to the CDM; returns the number of usable keys.
    fn update(&mut self, lic: &[u8]) -> Result<usize>;
}

/// License retry policy. When the first license has no usable key, it is released (when it
/// has a link) before the retry, so it does not hold a stream slot (E123). Every license
/// the server issued and that is not returned is released before the error is (G7-NET3):
/// `update` failed, or no usable key after the retry. A failed request has no license and
/// no release.
fn license_flow(s: &mut impl LicenseSteps, release: impl Fn(&Release) -> Result<()>) -> Result<Option<Release>> {
    match s.request(false) {
        Ok((lic, link)) => {
            let first = PendingRelease::new(link, &release);
            match s.update(&lic) {
                Ok(n) if n > 0 => {
                    eprintln!("license ok: {n} usable key(s)");
                    return Ok(first.keep());
                }
                Ok(_) => match first.release() {
                    Some(Ok(())) => eprintln!("first license had no usable key; released before retry"),
                    Some(Err(e)) => eprintln!("release before retry failed: {}", log_err(&e)),
                    None => eprintln!("first license had no usable key and no release link"),
                },
                Err(e) => {
                    eprintln!("license with pre-init session failed ({})", log_err(&e));
                    drop(first);
                }
            }
        }
        Err(e) => eprintln!("license with pre-init session failed ({})", log_err(&e)),
    }
    eprintln!("retrying with title PSSH");
    let (lic, link) = s.request(true).context("license request")?;
    let second = PendingRelease::new(link, &release);
    let n = s.update(&lic)?;
    if n == 0 {
        bail!("license applied but no usable keys");
    }
    eprintln!("license ok: {n} usable key(s)");
    Ok(second.keep())
}

/// `LicenseSteps` with the real CDM and MSL.
struct CdmLicense<'a> {
    c: &'a mut Cdm,
    msl: &'a Msl,
    manifest: &'a Value,
    href: &'a str,
    challenge: &'a [u8],
    sid: &'a str,
    xid: &'a str,
}

impl LicenseSteps for CdmLicense<'_> {
    fn request(&mut self, retry: bool) -> Result<(Vec<u8>, Option<Release>)> {
        let (ch, sid) = if retry {
            let pssh = B64.decode(self.manifest["video_tracks"][0]["drmHeader"]["bytes"].as_str().ok_or_else(|| anyhow!("no drmHeader"))?)?;
            let ch = self.c.license_challenge(&pssh)?;
            (ch, self.c.session_id().unwrap_or("session").to_string())
        } else {
            (self.challenge.to_vec(), self.sid.to_string())
        };
        let (lic, href) = self.msl.license(self.href, &ch, &sid, self.xid)?;
        Ok((lic, href.map(|href| Release { href, sid })))
    }

    fn update(&mut self, lic: &[u8]) -> Result<usize> {
        self.c.update(lic)?;
        let keys = self.c.keys();
        let n = keys.iter().filter(|(_, s)| *s == cdm::KEY_USABLE).count();
        if n > 0 {
            for (k, st) in keys { eprintln!("  key {} status {st}", k.iter().map(|b| format!("{b:02x}")).collect::<String>()); }
            for t in self.manifest["video_tracks"].as_array().into_iter().flatten() {
                eprintln!("  video drmHeader keyId {}", t["drmHeader"]["keyId"].as_str().and_then(|k| B64.decode(k).ok()).map(|k| k.iter().map(|b| format!("{b:02x}")).collect::<String>()).unwrap_or_default());
            }
        }
        Ok(n)
    }
}

/// Runs on the CDM thread: challenge -> manifest -> license.
fn negotiate(c: &mut Cdm, msl: &Msl, id: u64) -> Result<Negotiated> {
    c.set_server_certificate(&B64.decode(SERVICE_CERT)?)?;
    let challenge = c.license_challenge(&B64.decode(PREINIT_PSSH)?)?;
    let sid = c.session_id().unwrap_or("session").to_string();
    let xid = msl::new_xid();
    let manifest = msl.manifest(id, &challenge, &sid, &xid).context("manifest request")?;
    eprintln!("manifest ok: movieId {} duration {} ms", manifest["movieId"], manifest["duration"]);
    let href = manifest["links"]["license"]["href"].as_str().ok_or_else(|| anyhow!("no license href"))?.to_string();
    let mut steps = CdmLicense { c, msl, manifest: &manifest, href: &href, challenge: &challenge, sid: &sid, xid: &xid };
    let release = license_flow(&mut steps, |r| msl.release(&r.href, &r.sid, &xid))?;
    Ok(Negotiated { manifest, release, xid })
}

/// Debug: manifest only (no license, no stream slot), then print the box layout
/// of the chosen video stream's first fragment.
pub fn probe(arg: &str, cdm_path: &str, storage: std::path::PathBuf) -> Result<()> {
    let id = parse_id(arg)?;
    let msl = Msl::handshake(Cookies::load()?, msl::shared(Site::fetch(&Cookies::load()?)?))?;
    let manifest = fetch_manifest(std::sync::Arc::new(msl), id, cdm_path, storage)?;
    eprintln!("movieId {} duration {}", manifest["movieId"], manifest["duration"]);
    let video = pick_streams(&manifest)?;
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(ureq::get(&video).call()?.into_reader(), 4 << 20), &mut buf)?;
    crate::mp4::dump(&buf, 0, buf.len(), 0);
    Ok(())
}

/// Manifest only (no license, no stream slot), from a CDM that lives only for this request.
/// The CDM is created and destroyed on its own thread, which has ended when this returns:
/// a CDM destroyed while `exit()` runs the library's static destructors crashes (DEF-EXIT-SEGV).
pub fn fetch_manifest(msl: std::sync::Arc<Msl>, id: u64, cdm_path: &str, storage: std::path::PathBuf) -> Result<Value> {
    let cdm_path = cdm_path.to_string();
    std::thread::spawn(move || {
        let mut c = Cdm::load(&cdm_path, &storage)?;
        c.set_server_certificate(&B64.decode(SERVICE_CERT)?)?;
        let ch = c.license_challenge(&B64.decode(PREINIT_PSSH)?)?;
        let sid = c.session_id().unwrap_or("session").to_string();
        msl.manifest(id, &ch, &sid, &msl::new_xid())
    })
    .join()
    .map_err(|_| anyhow!("CDM thread panicked"))?
}

/// The trailer manifest (UX-TRAILER-BTN, lead decision 127) from a CDM that lives only for the
/// challenge, as `fetch_manifest`: no license request, the CDM (and its session) is closed when
/// this returns. `main_id`: the title of the details page.
pub fn fetch_trailer_manifest(msl: std::sync::Arc<Msl>, trailer_id: u64, main_id: u64) -> Result<Value> {
    let storage = crate::storage_dir();
    std::thread::spawn(move || {
        let mut c = Cdm::load(crate::DEFAULT_CDM, &storage)?;
        c.set_server_certificate(&B64.decode(SERVICE_CERT)?)?;
        let ch = c.license_challenge(&B64.decode(PREINIT_PSSH)?)?;
        msl.trailer_manifest(trailer_id, main_id, &ch)
    })
    .join()
    .map_err(|_| anyhow!("CDM thread panicked"))?
}

/// Highest video resolution asked for by `open_title`.
pub const MAX_HEIGHT: u32 = 1080;

/// An `open_title` step failed: the detail for the log, the message for the user.
#[derive(Debug)]
pub struct OpenError {
    pub detail: anyhow::Error,
    pub message: &'static str,
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for OpenError {}

/// Open a title for the engine (G7-PLAY, B3-PLAY): manifest (from a CDM used only for that
/// request) -> `nfsource::from_manifest` (H.264 up to `MAX_HEIGHT`) -> `Source::from_title` with
/// `NetflixLicense`. No license is asked for here: the engine's CDM asks for it.
/// `nfview play` and `nfview browse` share one `Msl` per program (no second handshake).
/// The third value carries what the B4 progress reports need (B4-WIRE).
pub fn open_title(msl: std::sync::Arc<Msl>, id: u64) -> std::result::Result<(nfsource::Source, nfsource::NfTitle, EventIds), OpenError> {
    let m = fetch_manifest(msl.clone(), id, crate::DEFAULT_CDM, crate::storage_dir())
        .map_err(|detail| OpenError { detail, message: "無法取得影片資訊。請確認影片 id 正確，並檢查網路後重新播放。" })?;
    eprintln!("manifest ok: movieId {} duration {} ms", m["movieId"], m["duration"]);
    let title = nfsource::from_manifest(&m, Some(MAX_HEIGHT))
        .map_err(|detail| OpenError { detail, message: "這部影片沒有可以播放的串流（需要 H.264 影片與 AAC 音訊）。" })?;
    let (v, a) = (&title.video, &title.audio[title.default_audio]);
    eprintln!(
        "video {} {}x{} {} kbps | audio {} {} {} kbps | {} audio tracks, {} subtitle tracks",
        v.stream.profile,
        v.width,
        v.height,
        v.stream.bitrate_kbps,
        a.lang,
        a.stream.profile,
        a.stream.bitrate_kbps,
        title.audio.len(),
        title.texts.len()
    );
    let license = NetflixLicense::new(msl, id);
    let ids = EventIds { live: license.live.clone(), streams: event_streams(&m, &title) };
    let source = nfsource::Source::from_title(&title, title_pssh(&m), Box::new(license));
    Ok((source, title, ids))
}

/// The ids of one playback that only the license step knows (B4-WIRE). Never logged.
#[derive(Clone)]
pub struct LiveIds {
    /// xid of the manifest and license requests on the engine's CDM.
    pub xid: String,
    /// That manifest's `links.events.href`.
    pub events_href: String,
}

/// Set by `NetflixLicense::license` once the license is in; `None` before, or when the
/// manifest has no events link.
pub type LiveSlot = std::sync::Arc<std::sync::Mutex<Option<LiveIds>>>;

/// What the progress reports (`playreport`) need from an opened title.
pub struct EventIds {
    pub live: LiveSlot,
    /// Track and downloadable ids, one entry per engine audio track (`View::audio_track`
    /// index: the default track first, as `Source::from_title`).
    pub streams: Vec<crate::events::Streams>,
}

/// An id field of the manifest as a string (`downloadable_id` can be a number or a string).
fn id_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// `new_track_id` of the track, and `downloadable_id` of its stream whose first URL is `url`.
fn track_ids(tracks: &Value, url: &str) -> (Option<String>, Option<String>) {
    for t in tracks.as_array().into_iter().flatten() {
        for s in t["streams"].as_array().into_iter().flatten() {
            if s["urls"][0]["url"].as_str() == Some(url) {
                return (id_str(&t["new_track_id"]), id_str(&s["downloadable_id"]));
            }
        }
    }
    (None, None)
}

/// `events::Streams` of the chosen streams (B0 3.3), found by stream URL in the manifest the
/// title was parsed from. Engine audio order: the default track first, then the others.
fn event_streams(m: &Value, t: &nfsource::NfTitle) -> Vec<crate::events::Streams> {
    let (video_track_id, video_downloadable_id) = track_ids(&m["video_tracks"], &t.video.stream.url);
    let text_track_id = m["timedtexttracks"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["isNoneTrack"].as_bool() == Some(true))
        .and_then(|x| id_str(&x["new_track_id"]));
    let mut order: Vec<usize> = (0..t.audio.len()).collect();
    if t.default_audio < order.len() {
        order.remove(t.default_audio);
        order.insert(0, t.default_audio);
    }
    order
        .into_iter()
        .map(|i| {
            let (audio_track_id, audio_downloadable_id) = track_ids(&m["audio_tracks"], &t.audio[i].stream.url);
            crate::events::Streams {
                video_track_id: video_track_id.clone(),
                video_downloadable_id: video_downloadable_id.clone(),
                audio_track_id,
                audio_downloadable_id,
                text_track_id: text_track_id.clone(),
            }
        })
        .collect()
}

/// The title PSSH of a manifest (`video_tracks[0].drmHeader.bytes`), empty when missing.
pub fn title_pssh(m: &Value) -> Vec<u8> {
    m["video_tracks"][0]["drmHeader"]["bytes"].as_str().and_then(|b| B64.decode(b).ok()).unwrap_or_default()
}

// ---- engine license provider (G7-PLAY) --------------------------------------

/// Sends a release request.
type SendRelease = Box<dyn Fn(&Release) -> Result<()> + Send>;

/// A license handed on by `license_flow`, released once: by `release`, or on drop.
struct Held {
    link: Option<Release>,
    send: SendRelease,
}

impl Held {
    /// False: the release request failed. True: released, or no link left (tried before).
    fn release(&mut self) -> bool {
        let Some(r) = self.link.take() else { return true };
        let res = (self.send)(&r);
        let ok = res.is_ok();
        report_release(res, false);
        ok
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.release();
    }
}

/// `nfsource::LicenseProvider` for a Netflix title. `license` runs these steps on the
/// engine's CDM: service certificate, pre-init challenge, manifest,
/// `license_flow` (retry, release of unused licenses). The `pssh` argument is not used:
/// the retry takes the PSSH of that manifest.
/// `release` sends the release once and prints `license released`. Dropped
/// with a license still held, it releases too.
pub struct NetflixLicense {
    msl: std::sync::Arc<Msl>,
    id: u64,
    held: Option<Held>,
    /// xid and events link of the licensed manifest, for the progress reports (B4-WIRE).
    live: LiveSlot,
}

impl NetflixLicense {
    pub fn new(msl: std::sync::Arc<Msl>, id: u64) -> Self {
        NetflixLicense { msl, id, held: None, live: LiveSlot::default() }
    }
}

impl nfsource::LicenseProvider for NetflixLicense {
    fn license(&mut self, c: &mut Cdm, _pssh: &[u8]) -> Result<()> {
        let n = negotiate(c, &self.msl, self.id).map_err(license_error)?;
        let href = n.manifest["links"]["events"]["href"].as_str().filter(|h| !h.is_empty());
        if href.is_none() {
            eprintln!("manifest has no events link: no progress reports");
        }
        *self.live.lock().unwrap_or_else(|e| e.into_inner()) = href.map(|h| LiveIds { xid: n.xid.clone(), events_href: h.to_string() });
        if let Some(r) = n.release {
            let (msl, xid) = (self.msl.clone(), n.xid);
            self.held = Some(Held { link: Some(r), send: Box::new(move |r| msl.release(&r.href, &r.sid, &xid)) });
        } else {
            eprintln!("license has no release link");
        }
        Ok(())
    }

    fn release(&mut self) -> bool {
        self.held.as_mut().is_none_or(Held::release)
    }
}

/// E123: the account's concurrent stream limit (`CONCURRENT_STREAM_QUOTA_EXCEEDED_FAULT`).
fn is_e123(full: &str) -> bool {
    full.contains("CONCURRENT_STREAM_QUOTA_EXCEEDED") || full.contains("E123")
}

/// Message for the user when the manifest or license request on the engine's CDM failed.
/// The full error goes to the log only: the screen shows no server text (REQ-PLAY-084).
fn license_error(e: anyhow::Error) -> anyhow::Error {
    let full = format!("{e:#}");
    eprintln!("[netflix] license failed: {}", crate::seek_index::redact_queries(&full));
    anyhow!(license_message(&full))
}

/// Message on the playback screen for E123. The screen shows the retry button only with it
/// (G7-RETRY): see `is_e123_message`.
pub const E123_MESSAGE: &str = "同時播放的名額已滿（E123），無法播放。請停止其他裝置上的播放，再按「重試」。名額可能要幾分鐘才會釋放。仍然顯示這則訊息時，請再按一次「重試」。";

/// The message shown on the playback screen (`View::error`) is the E123 one.
pub fn is_e123_message(shown: &str) -> bool {
    shown == E123_MESSAGE
}

fn license_message(full: &str) -> &'static str {
    if is_e123(full) {
        E123_MESSAGE
    } else if full.contains("timed out") {
        "取得播放授權逾時，無法播放。請檢查網路連線，關閉視窗後重新播放。"
    } else {
        "無法取得播放授權，無法播放。請確認已登入（omniplay login netflix）並檢查網路，關閉視窗後重新播放。"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_license_is_released_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let n = std::sync::Arc::new(AtomicUsize::new(0));
        let counter = |ok: bool| {
            let n = n.clone();
            Box::new(move |_: &Release| {
                n.fetch_add(1, Ordering::SeqCst);
                if ok { Ok(()) } else { Err(anyhow!("HTTP 500")) }
            })
        };
        let mut h = Held { link: rel("/r"), send: counter(true) };
        assert!(h.release());
        assert!(h.release(), "released before: nothing to send");
        drop(h);
        assert_eq!(n.load(Ordering::SeqCst), 1);
        // A failed release request returns false (DEF-RELEASE-LOG).
        let mut h = Held { link: rel("/r"), send: counter(false) };
        assert!(!h.release());
        drop(h);
        assert_eq!(n.load(Ordering::SeqCst), 2);
        // Never released by hand: the drop releases it, once, also when the release fails.
        drop(Held { link: rel("/r"), send: counter(false) });
        assert_eq!(n.load(Ordering::SeqCst), 3);
        // No release link: nothing is sent.
        drop(Held { link: None, send: counter(true) });
        assert_eq!(n.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn event_streams_follow_engine_audio_order() {
        let mut m = nfsource::fake::manifest();
        m["video_tracks"][0]["new_track_id"] = json!("V1");
        for (i, s) in m["video_tracks"][0]["streams"].as_array_mut().unwrap().iter_mut().enumerate() {
            s["downloadable_id"] = json!(100 + i);
        }
        for (i, t) in m["audio_tracks"].as_array_mut().unwrap().iter_mut().enumerate() {
            t["new_track_id"] = json!(format!("A{i}"));
            for (j, s) in t["streams"].as_array_mut().unwrap().iter_mut().enumerate() {
                s["downloadable_id"] = json!(format!("d{i}{j}"));
            }
        }
        m["timedtexttracks"][0]["new_track_id"] = json!("T0");
        let t = nfsource::from_manifest(&m, Some(MAX_HEIGHT)).unwrap();
        let s = event_streams(&m, &t);
        assert_eq!(s.len(), t.audio.len());
        // 1080p stream (index 2). Audio: "fr" (track 2) and "en [Original]" (track 3, heaac-2hq
        // stream 1, the default) are usable; the default comes first.
        assert_eq!(s[0].video_track_id.as_deref(), Some("V1"));
        assert_eq!(s[0].video_downloadable_id.as_deref(), Some("102"));
        assert_eq!((s[0].audio_track_id.as_deref(), s[0].audio_downloadable_id.as_deref()), (Some("A3"), Some("d31")));
        assert_eq!((s[1].audio_track_id.as_deref(), s[1].audio_downloadable_id.as_deref()), (Some("A2"), Some("d20")));
        assert!(s.iter().all(|x| x.text_track_id.as_deref() == Some("T0")));
        // Without ids in the manifest: every field is None, no panic.
        let m = nfsource::fake::manifest();
        let s = event_streams(&m, &nfsource::from_manifest(&m, Some(MAX_HEIGHT)).unwrap());
        assert!(s.iter().all(|x| *x == crate::events::Streams::default()));
    }

    #[test]
    fn license_messages() {
        let e123 = r#"license request: Netflix error: {"code":"CONCURRENT_STREAM_QUOTA_EXCEEDED_FAULT","displayCode":"E123"}"#;
        assert!(license_message(e123).contains("E123"));
        assert!(is_e123_message(license_message(e123)));
        // DEF-E123-MSG: the action points to the retry button, no service name, and
        // docs/usage.md quotes the message verbatim.
        assert!(E123_MESSAGE.contains("再按「重試」") && !E123_MESSAGE.contains("Netflix"));
        assert!(include_str!("../docs/usage.md").contains(E123_MESSAGE));
        assert!(!is_e123_message(license_message("license request timed out: io")));
        assert!(!is_e123_message(license_message("x")));
        assert!(license_message("license request timed out: io").contains("逾時"));
        assert!(license_message("manifest request: HTTP 401").contains("無法取得播放授權"));
        for m in [license_message(e123), license_message("timed out"), license_message("x")] {
            assert!(!m.contains("Netflix error") && !m.contains("http"), "{m}");
        }
    }

    /// `pick_streams` as of main 958706d (before G7-NET), with the two stderr lines
    /// returned instead of printed and the env vars passed in.
    fn old_pick_streams(m: &Value, max_h: u64, want: &str) -> Result<(String, [String; 2])> {
        let vt = m["video_tracks"].get(0).ok_or_else(|| anyhow!("no video_tracks"))?;
        let drm = vt["hasDrmStreams"].as_bool().unwrap_or(true);
        let video = vt["streams"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| s["isDrm"].as_bool().unwrap_or(drm) == drm)
            .filter(|s| s["content_profile"].as_str().is_some_and(|p| p.contains("h264")))
            .filter(|s| s["res_h"].as_u64().unwrap_or(0) <= max_h)
            .max_by_key(|s| (s["res_h"].as_u64().unwrap_or(0), s["bitrate"].as_u64().unwrap_or(0)))
            .ok_or_else(|| anyhow!("no H.264 video stream"))?;
        let audio_tracks = m["audio_tracks"].as_array().ok_or_else(|| anyhow!("no audio_tracks"))?;
        let at = audio_tracks
            .iter()
            .find(|t| t["isNative"].as_bool() == Some(true) && t["trackType"].as_str() != Some("ASSISTIVE"))
            .or_else(|| audio_tracks.first())
            .ok_or_else(|| anyhow!("no audio track"))?;
        let audio = at["streams"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| s["content_profile"].as_str().is_some_and(|p| p.starts_with("heaac")))
            .max_by_key(|s| s["bitrate"].as_u64().unwrap_or(0))
            .ok_or_else(|| anyhow!("no heaac audio stream"))?;
        let url = |s: &Value| s["urls"][0]["url"].as_str().map(str::to_string).ok_or_else(|| anyhow!("stream without url"));
        let l1 = format!(
            "video {} {}x{} {} kbps | audio {} {} {} kbps",
            video["content_profile"].as_str().unwrap_or("?"),
            video["res_w"], video["res_h"], video["bitrate"],
            at["language"].as_str().unwrap_or("?"),
            audio["content_profile"].as_str().unwrap_or("?"),
            audio["bitrate"]
        );
        let subs = m["timedtexttracks"].as_array().into_iter().flatten()
            .filter(|t| t["isNoneTrack"].as_bool() != Some(true) && t["isForcedNarrative"].as_bool() != Some(true))
            .find(|t| t["language"].as_str() == Some(want))
            .and_then(|t| t["ttDownloadables"]["webvtt-lssdh-ios8"]["urls"][0]["url"].as_str())
            .map(str::to_string);
        let l2 = format!("subtitles {want}: {}", if subs.is_some() { "found" } else { "not available" });
        Ok((url(video)?, [l1, l2]))
    }

    fn rel(href: &str) -> Option<Release> {
        Some(Release { href: href.into(), sid: "s1".into() })
    }

    /// One scripted license try: (request result, `update` result).
    type Try = (Result<Option<Release>>, Result<usize>);

    /// `LicenseSteps` that plays back scripted tries.
    struct Fake {
        tries: std::collections::VecDeque<Try>,
        update: Option<Result<usize>>,
        retries: u32,
    }

    impl LicenseSteps for Fake {
        fn request(&mut self, retry: bool) -> Result<(Vec<u8>, Option<Release>)> {
            self.retries += u32::from(retry);
            let (req, upd) = self.tries.pop_front().expect("unexpected license request");
            self.update = Some(upd);
            req.map(|link| (vec![], link))
        }
        fn update(&mut self, _: &[u8]) -> Result<usize> {
            self.update.take().expect("update without request")
        }
    }

    /// Runs `license_flow`; returns (result href, released hrefs, retry calls).
    fn run_flow(tries: Vec<Try>, release_ok: bool) -> (Result<Option<String>>, Vec<String>, u32) {
        let released = std::cell::RefCell::new(Vec::new());
        let mut s = Fake { tries: tries.into(), update: None, retries: 0 };
        let r = license_flow(&mut s, |r| {
            released.borrow_mut().push(r.href.clone());
            if release_ok { Ok(()) } else { Err(anyhow!("HTTP 500")) }
        });
        assert!(s.tries.is_empty(), "scripted tries left over");
        (r.map(|r| r.map(|r| r.href)), released.into_inner(), s.retries)
    }

    /// G7-NET2 helper: first try as given, the retry gets "/release2" with 1 usable key.
    fn flow(first: Result<(Option<Release>, usize)>, release_ok: bool) -> (Vec<String>, u32, Option<String>) {
        let first: Try = match first {
            Ok((r, n)) => (Ok(r), Ok(n)),
            Err(e) => (Err(e), Ok(0)),
        };
        let mut tries = vec![first];
        if !matches!(tries[0], (Ok(_), Ok(n)) if n > 0) {
            tries.push((Ok(rel("/release2")), Ok(1)));
        }
        let (r, released, retries) = run_flow(tries, release_ok);
        (released, retries, r.unwrap())
    }

    #[test]
    fn first_license_without_key_is_released_before_retry() {
        // Usable key: no release, no retry.
        assert_eq!(flow(Ok((rel("/release1"), 2)), true), (vec![], 0, Some("/release1".into())));
        // No usable key: release the first, then retry.
        assert_eq!(flow(Ok((rel("/release1"), 0)), true), (vec!["/release1".into()], 1, Some("/release2".into())));
        // Release fails: still retry.
        assert_eq!(flow(Ok((rel("/release1"), 0)), false), (vec!["/release1".into()], 1, Some("/release2".into())));
        // No release link: nothing to release, retry.
        assert_eq!(flow(Ok((None, 0)), true), (vec![], 1, Some("/release2".into())));
        // First request failed (no license): no release, retry.
        assert_eq!(flow(Err(anyhow!("license request: HTTP 400")), true), (vec![], 1, Some("/release2".into())));
    }

    #[test]
    fn retry_error_is_returned() {
        // Second license issued but no usable key: error, and that license is released once.
        let (r, released, retries) = run_flow(vec![(Ok(rel("/release1")), Ok(0)), (Ok(rel("/release2")), Ok(0))], true);
        assert!(r.is_err());
        assert_eq!((released, retries), (vec!["/release1".into(), "/release2".into()], 1));
    }

    #[test]
    fn first_update_failed_is_released_once() {
        let (r, released, retries) =
            run_flow(vec![(Ok(rel("/release1")), Err(anyhow!("update failed"))), (Ok(rel("/release2")), Ok(1))], true);
        assert_eq!((r.unwrap(), released, retries), (Some("/release2".into()), vec!["/release1".into()], 1));
        // Release fails: logged, still retried, not sent again.
        let (r, released, _) =
            run_flow(vec![(Ok(rel("/release1")), Err(anyhow!("update failed"))), (Ok(rel("/release2")), Ok(1))], false);
        assert_eq!((r.unwrap(), released), (Some("/release2".into()), vec!["/release1".into()]));
    }

    #[test]
    fn second_update_failed_is_released_once() {
        let (r, released, _) = run_flow(vec![(Err(anyhow!("HTTP 400")), Ok(0)), (Ok(rel("/release2")), Err(anyhow!("update failed")))], true);
        assert!(r.is_err());
        assert_eq!(released, vec!["/release2".to_string()]);
    }

    #[test]
    fn second_license_without_key_is_released_once() {
        let (r, released, _) = run_flow(vec![(Err(anyhow!("HTTP 400")), Ok(0)), (Ok(rel("/release2")), Ok(0))], true);
        assert_eq!(r.unwrap_err().to_string(), "license applied but no usable keys");
        assert_eq!(released, vec!["/release2".to_string()]);
    }

    #[test]
    fn failed_license_request_is_not_released() {
        let (r, released, retries) = run_flow(vec![(Err(anyhow!("HTTP 400")), Ok(0)), (Err(anyhow!("HTTP 400")), Ok(0))], true);
        assert!(r.is_err());
        assert_eq!((released, retries), (vec![], 1));
        // The retry's PSSH or challenge failed before any request: nothing to release either.
        let (r, released, _) = run_flow(vec![(Ok(None), Ok(0)), (Err(anyhow!("no drmHeader")), Ok(0))], true);
        assert!(r.is_err());
        assert!(released.is_empty());
    }

    #[test]
    fn pick_streams_regression() {
        let m = nfsource::fake::manifest();
        for (max_h, want) in [(None, "zh-Hant"), (Some(720), "zh-Hant"), (Some(540), "de"), (None, "fr")] {
            let old = old_pick_streams(&m, max_h.map_or(u64::MAX, u64::from), want).unwrap();
            let new = prepare(&m, max_h, want).unwrap();
            eprintln!("{max_h:?} {want}: {} / {}", new.1[0], new.1[1]);
            assert_eq!(new, old, "max_h {max_h:?} want {want}");
        }
    }
}
