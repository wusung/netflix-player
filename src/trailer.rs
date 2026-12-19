//! Trailer of the details page (UX-TRAILER-BTN, REQ-UX-072, lead decisions 119, 125, 126).
//!
//! - Trailer id: Netflix Falcor `promoVideo.id` of the details request (`Details::trailer_id`).
//!   The id and the title name are never logged.
//! - Netflix manifest (decisions 125, 127): the web client's plain JSON
//!   `POST /playapi/cadmium/manifest/1` (no `licensed`, no MSL). Keys of the body, `common`,
//!   `params` and the query string: only the recorded ones (`docs/qa/NF-OBS-1219.md`); values of
//!   the existing manifest code, else the recorded ones; a key with neither is not sent
//!   (`PARAMS_NOT_SENT`, `QUERY_NOT_SENT`). `params.viewableId` is the trailer id. The challenge
//!   comes from a CDM made for this request only; no license request on the clear path.
//! - Path (decisions 119, 126): no encryption signal in the manifest and in the init segments:
//!   libav decodes in this process, no license request, no release. Any one signal: the CDM path
//!   (`DecryptAndDecodeFrame`, license, release at the end); never libav then (decision 54).
//!   The manifest part is `LicenseProvider::clear_manifest` (only `TrailerLicense` says true);
//!   the engine checks the init segments itself (`decide`).
//! - Fake data (`browse --fake`): a title with `"trailer": {"id": .., "content": "clear" |
//!   "encrypted"}`. `clear` plays the clear Angel One of the public Shaka test content (60 s),
//!   `encrypted` plays Sintel (Widevine, `testcontent`).
//! - No progress reports (`playreport::Link::observer` with no sink), no next episode, no
//!   episode list, no skip button; the player closes at the end (`ui::Player::close_at_end`).

use crate::browse::{Model, Opened, PlayReq};
use crate::service::TitleKey;
use std::time::Instant;
use crate::cdm::Cdm;
use crate::nfsource::{AudioSource, LicenseProvider, Source, Track};
use crate::{playreport, testcontent, ui};
use anyhow::{anyhow, bail, Result};
use crate::msl::Msl;
use serde_json::{json, Map, Value};
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------
// Netflix manifest request (decisions 125, 126, 127)

/// Top level keys of the web client's trailer manifest body (`docs/qa/NF-OBS-1219.md` item 31).
pub const BODY_KEYS: [&str; 6] = ["version", "url", "id", "languages", "params", "common"];
/// Keys of `common` (`docs/qa/NF-OBS-1219.md`, 預告 manifest 的值 3).
pub const COMMON_KEYS: [&str; 2] = ["drmType", "challenge"];
/// The 38 `params` keys the web client sends (`docs/qa/NF-OBS-1219.md`, 預告 manifest 的值 4).
pub const PARAMS_RECORDED: [&str; 38] = [
    "clientVersion", "contentPlaygraph", "desiredSegmentVmaf", "desiredVmaf", "drmType", "drmVersion", "flavor", "imageSubtitleHeight",
    "isBranching", "isNonMember", "isUIAutoPlay", "liveAdsCapability", "liveMetadataFormat", "manifestVersion", "maxSupportedLanguages",
    "osName", "osVersion", "platform", "preferAssistiveAudio", "profiles", "requestSegmentVmaf", "scheduleEntryDirectivesCapability",
    "supportsAdBreakHydration", "supportsNetflixMediaEvents", "supportsPartialHydration", "supportsPreReleasePin",
    "supportsUnequalizedDownloadables", "supportsWatermark", "titleSpecificData", "type", "uiContext", "uiPlatform", "uiVersion",
    "useBetterTextUrls", "useHttpsStreams", "usePsshBox", "videoOutputInfo", "viewableId",
];
/// Of `PARAMS_RECORDED`, the keys with no value in the existing manifest code and none in the
/// record: not sent (decision 127, listed in the PR).
pub const PARAMS_NOT_SENT: [&str; 4] = ["liveAdsCapability", "maxSupportedLanguages", "scheduleEntryDirectivesCapability", "supportsNetflixMediaEvents"];
/// `uiContext` as recorded.
pub const UI_CONTEXT: &str = r#"{"uiFlavor":"akira","adCanvasUICapabilities":["SlotBasedUI","CAN_SKIP_AD","CAN_SKIP_AD_BREAK"]}"#;
/// Query string keys of the web client, in its order (`docs/qa/NF-OBS-1219.md`, 預告 manifest 的值 1).
pub const QUERY_KEYS: [&str; 10] = ["reqAttempt", "reqName", "reqId", "mainContentViewableId", "clienttype", "uiversion", "browsername", "browserversion", "osname", "osversion"];
/// Of `QUERY_KEYS`, not sent: no value in the existing code, none in the record.
pub const QUERY_NOT_SENT: [&str; 1] = ["reqId"];
/// Top level keys of the reply (`docs/qa/NF-OBS-1219.md`, 預告 manifest 的值 6); `result` is read.
pub const REPLY_KEYS: [&str; 6] = ["id", "version", "serverTime", "result", "common", "from"];

/// The body of the trailer manifest request for trailer `id` (decision 127). `base`: the `params`
/// of the existing manifest code (`Msl::base_params`), kept only for the recorded keys; then
/// `manifestVersion` `v4`, `isUIAutoPlay` false (lead), `uiContext` as recorded, `viewableId`
/// the trailer id. `locale`: the site locale, `id_value`: the request id (as the existing code),
/// `challenge`: base64 of the CDM challenge (never logged).
pub fn manifest_body(base: &Value, id: u64, locale: &str, id_value: u64, challenge: &str) -> Value {
    let mut params = Map::new();
    for k in PARAMS_RECORDED.iter().filter(|k| !PARAMS_NOT_SENT.contains(k)) {
        if let Some(v) = base.get(*k) {
            params.insert(k.to_string(), v.clone());
        }
    }
    params.insert("manifestVersion".into(), json!("v4"));
    params.insert("isUIAutoPlay".into(), json!(false));
    params.insert("uiContext".into(), serde_json::from_str(UI_CONTEXT).expect("UI_CONTEXT is JSON"));
    params.insert("viewableId".into(), json!(id));
    json!({
        "version": 2,
        "url": "manifest",
        "id": id_value,
        "languages": [locale],
        "params": Value::Object(params),
        "common": {"drmType": "widevine", "challenge": challenge},
    })
}

/// The query string of the trailer manifest (decision 127): `QUERY_KEYS` without
/// `QUERY_NOT_SENT`, values of the existing code (`Msl::query`); `reqName` is the existing
/// manifest's, `mainContentViewableId` the title of the details page.
pub fn query(main_id: u64, ui_version: &str, browser_version: &str, os_name: &str, os_version: &str) -> String {
    let enc = |s: &str| s.replace('/', "%2F");
    let pairs = [
        ("reqAttempt", "1".to_string()),
        ("reqName", enc("prefetch/licensedManifest")),
        ("mainContentViewableId", main_id.to_string()),
        ("clienttype", "akira".into()),
        ("uiversion", ui_version.to_string()),
        ("browsername", "chrome".into()),
        ("browserversion", browser_version.to_lowercase()),
        ("osname", os_name.to_lowercase()),
        ("osversion", os_version.to_string()),
    ];
    let q: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("?{}", q.join("&"))
}

/// The `result` of a trailer manifest reply. An error names the top keys only (no values).
pub fn read_reply(body: &str) -> Result<Value> {
    let v: Value = serde_json::from_str(body).map_err(|_| anyhow!("trailer manifest reply is not JSON ({} bytes)", body.len()))?;
    let keys = || v.as_object().map_or_else(String::new, |o| o.keys().cloned().collect::<Vec<_>>().join(","));
    if v.get("error").is_some() {
        bail!("trailer manifest reply has an error (keys {})", keys());
    }
    match v.get("result") {
        Some(r) if r.is_object() => Ok(r.clone()),
        _ => bail!("trailer manifest reply has no result (keys {})", keys()),
    }
}

/// The Netflix trailer source (decision 127): a CDM made only for the challenge (closed after
/// the request, no license request), the trailer manifest, then `nfsource` (H.264 up to
/// `netflix::MAX_HEIGHT`). The engine decides the path (`decide`); the encrypted path asks for
/// the license with `NetflixLicense` and releases it at the end.
pub fn netflix_source(msl: Arc<Msl>, trailer_id: u64, main_id: u64) -> Result<(Source, Vec<String>)> {
    let m = crate::netflix::fetch_trailer_manifest(msl.clone(), trailer_id, main_id)?;
    let clear_manifest = !manifest_drm(&m);
    let title = crate::nfsource::from_manifest(&m, Some(crate::netflix::MAX_HEIGHT))?;
    let audio = title.audio.iter().map(|a| a.name.clone()).collect();
    let license = Box::new(TrailerLicense { clear_manifest, inner: Some(Box::new(crate::netflix::NetflixLicense::new(msl, trailer_id))) });
    let mut source = Source::from_title(&title, crate::netflix::title_pssh(&m), license);
    source.name = "trailer".into();
    Ok((source, audio))
}

/// The Netflix trailer opener: `netflix_source`. Errors: logged without ids, a short message.
pub fn netflix_open(msl: Arc<Msl>, trailer: &str, title: &str, opacity: u8) -> Result<Opened> {
    let (Some(t), Some(m)) = (crate::service::netflix_id(trailer), crate::service::netflix_id(title)) else { bail!("無法播放這段預告。") };
    let (source, audio) = netflix_source(msl, t, m).map_err(|e| {
        eprintln!("[trailer] open failed: {}", crate::seek_index::redact_queries(&format!("{e:#}")));
        anyhow!("無法開始播放預告。請檢查網路後重新播放。")
    })?;
    Ok(Opened { source, cfg: config(audio, opacity, false), link: no_reports() })
}

// ---------------------------------------------------------------------------------------------
// Encryption signals (decisions 119, 126)

/// Encryption signals of a trailer. Any one: the CDM path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Signals {
    /// The manifest has a DRM header, `ContentProtection`, `isDrm` or `hasDrmStreams`
    /// (`mpd_drm`, `manifest_drm`), or a PSSH was given (`Source::pssh`).
    pub manifest: bool,
    /// Boxes of an init segment (`init_signals`).
    pub tenc: bool,
    pub pssh: bool,
    pub encv: bool,
    pub enca: bool,
}

impl Signals {
    pub fn any(&self) -> bool {
        self.manifest || self.init()
    }

    /// A signal in an init segment.
    pub fn init(&self) -> bool {
        self.tenc || self.pssh || self.encv || self.enca
    }

    fn or(self, o: Signals) -> Signals {
        Signals { manifest: self.manifest || o.manifest, tenc: self.tenc || o.tenc, pssh: self.pssh || o.pssh, encv: self.encv || o.encv, enca: self.enca || o.enca }
    }

    /// The init signals for a log line: `tenc,pssh` (`-` for none).
    pub fn init_names(&self) -> String {
        let n: Vec<&str> = [(self.tenc, "tenc"), (self.pssh, "pssh"), (self.encv, "encv"), (self.enca, "enca")].into_iter().filter(|(b, _)| *b).map(|(_, n)| n).collect();
        if n.is_empty() { "-".into() } else { n.join(",") }
    }
}

/// The decode path of a title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    /// libav in this process, no license (decision 59 supplements 3, 4).
    Clear,
    /// The CDM (`DecryptAndDecodeFrame`, license).
    Encrypted,
}

impl Path {
    /// The `[trailer]` log word.
    pub fn word(self) -> &'static str {
        match self {
            Path::Clear => "clear",
            Path::Encrypted => "encrypted",
        }
    }
}

/// The path of a title (decision 126): `Clear` only when the manifest has no signal
/// (`clear_manifest`: `LicenseProvider::clear_manifest` and an empty PSSH) and no init segment
/// of `inits` (moov boxes) has one. Also returns the signals found.
pub fn decide(clear_manifest: bool, inits: &[&[u8]]) -> (Path, Signals) {
    let s = inits.iter().fold(Signals { manifest: !clear_manifest, ..Signals::default() }, |a, m| a.or(init_signals(m)));
    (if s.any() { Path::Encrypted } else { Path::Clear }, s)
}

/// The encryption boxes in `buf` (a moov box, or an init segment): `tenc`, `pssh`, `encv`,
/// `enca`, at any depth of the boxes that hold them. A box that cannot be read ends its level.
pub fn init_signals(buf: &[u8]) -> Signals {
    let mut s = Signals::default();
    scan(buf, &mut s, 0);
    s
}

/// Child boxes start this far into the box (header 8, plus the fields before the children).
fn children_at(t: &[u8; 4]) -> Option<usize> {
    match t {
        b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"sinf" | b"schi" | b"mvex" | b"moof" | b"traf" | b"edts" | b"udta" => Some(8),
        // Full box (4) and entry count (4).
        b"stsd" => Some(16),
        // Visual sample entry: 8 + 70 bytes of fields.
        b"encv" | b"avc1" | b"avc3" | b"hvc1" | b"hev1" => Some(86),
        // Audio sample entry: 8 + 20 bytes of fields.
        b"enca" | b"mp4a" => Some(36),
        _ => None,
    }
}

fn scan(b: &[u8], s: &mut Signals, depth: u32) {
    if depth > 16 {
        return;
    }
    let mut o = 0usize;
    while o + 8 <= b.len() {
        let size = u32::from_be_bytes(b[o..o + 4].try_into().unwrap()) as usize;
        let t: [u8; 4] = b[o + 4..o + 8].try_into().unwrap();
        let (hl, size) = match size {
            0 => (8, b.len() - o),
            1 if o + 16 <= b.len() => match usize::try_from(u64::from_be_bytes(b[o + 8..o + 16].try_into().unwrap())) {
                Ok(n) => (16, n),
                Err(_) => return,
            },
            1 => return,
            n => (8, n),
        };
        let Some(end) = o.checked_add(size).filter(|&e| size >= hl && e <= b.len()) else { return };
        match &t {
            b"tenc" => s.tenc = true,
            b"pssh" => s.pssh = true,
            b"encv" => s.encv = true,
            b"enca" => s.enca = true,
            _ => {}
        }
        if let Some(at) = children_at(&t) {
            let from = o + at + (hl - 8);
            if from <= end {
                scan(&b[from..end], s, depth + 1);
            }
        }
        o = end;
    }
}

/// A DASH manifest with an encryption signal: a `ContentProtection` element or a `pssh`.
pub fn mpd_drm(mpd: &str) -> bool {
    mpd.contains("<ContentProtection") || mpd.contains(":pssh>") || mpd.contains("<pssh>")
}

/// A Netflix manifest with an encryption signal: `hasDrmStreams` true at the top; a track's
/// `hasDrmStreams` not false (a missing one counts as true, as in `nfsource`), or its
/// `drmHeader`; a stream's `isDrm` true or its `drmHeaderId`. Both key styles of the replies
/// (`video_tracks`, `videoTracks`). `links.license` is no signal: the web client's clear trailer
/// has one too (`docs/qa/NF-OBS-1219.md`, 預告 manifest 的值 7).
pub fn manifest_drm(m: &Value) -> bool {
    if m.get("hasDrmStreams").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    let tracks = ["video_tracks", "audio_tracks", "videoTracks", "audioTracks"].into_iter().flat_map(|k| m.get(k).and_then(Value::as_array).into_iter().flatten());
    let mut any = false;
    for t in tracks {
        any = true;
        if t.get("hasDrmStreams").and_then(Value::as_bool) != Some(false) || t.get("drmHeader").is_some_and(|h| !h.is_null()) {
            return true;
        }
        let streams = t.get("streams").and_then(Value::as_array).into_iter().flatten();
        if streams.into_iter().any(|s| s.get("isDrm").and_then(Value::as_bool) == Some(true) || s.get("drmHeaderId").is_some_and(|h| !h.is_null())) {
            return true;
        }
    }
    // No track: nothing to say it is clear.
    !any
}

// ---------------------------------------------------------------------------------------------
// License of a trailer

/// The license of a trailer. `clear_manifest`: the manifest has no encryption signal
/// (`LicenseProvider::clear_manifest`). `inner`: the license of an encrypted trailer; None: no
/// license source (a clear manifest whose init segment turns out to be encrypted fails).
pub struct TrailerLicense {
    pub clear_manifest: bool,
    pub inner: Option<Box<dyn LicenseProvider>>,
}

impl LicenseProvider for TrailerLicense {
    fn license(&mut self, cdm: &mut Cdm, pssh: &[u8]) -> Result<()> {
        match &mut self.inner {
            Some(l) => l.license(cdm, pssh),
            None => {
                eprintln!("[trailer] encrypted init segment, no license source: stopped (no other stream is tried, lead decision 54)");
                bail!("這段預告有加密，無法播放。")
            }
        }
    }
    fn release(&mut self) -> bool {
        self.inner.as_mut().is_none_or(|l| l.release())
    }
    fn clear_manifest(&self) -> bool {
        self.clear_manifest
    }
}

// ---------------------------------------------------------------------------------------------
// Fake trailers (public test content)

/// Clear Angel One of the Shaka demo assets (no `ContentProtection`, 60 s, H.264 and AAC fMP4).
pub const CLEAR_BASE: &str = "https://storage.googleapis.com/shaka-demo-assets/angel-one/";
pub const CLEAR_MPD: &str = "https://storage.googleapis.com/shaka-demo-assets/angel-one/dash.mpd";
const CLEAR_VIDEO: &str = "video_576p_1.5M_h264.mp4";
const CLEAR_AUDIO: &str = "audio_en_2c_128k_aac.mp4";

/// The source of a fake trailer: `clear` (Angel One without encryption; its manifest is read
/// for the signals) or `encrypted` (Sintel, with its license).
pub fn fake_source(content: &str) -> Result<Source> {
    match content {
        "clear" => {
            let mpd = testcontent::agent().get(CLEAR_MPD).call()?.into_string()?;
            if !mpd.contains(&format!("<BaseURL>{CLEAR_VIDEO}</BaseURL>")) || !mpd.contains(&format!("<BaseURL>{CLEAR_AUDIO}</BaseURL>")) {
                bail!("the clear test manifest has no {CLEAR_VIDEO} or {CLEAR_AUDIO}");
            }
            let clear_manifest = !mpd_drm(&mpd);
            let audio = vec![AudioSource { lang: "en".into(), name: "en".into(), track: Track { url: format!("{CLEAR_BASE}{CLEAR_AUDIO}"), sidx: None } }];
            let license = Box::new(TrailerLicense { clear_manifest, inner: None });
            Ok(Source { name: "trailer".into(), video: Track { url: format!("{CLEAR_BASE}{CLEAR_VIDEO}"), sidx: None }, video_alternates: Vec::new(), audio, pssh: Vec::new(), license })
        }
        "encrypted" => {
            let mut s = testcontent::sintel().source();
            s.name = "trailer".into();
            s.video_alternates = Vec::new();
            s.license = Box::new(TrailerLicense { clear_manifest: false, inner: Some(s.license) });
            Ok(s)
        }
        other => Err(anyhow!("unknown fake trailer content {other:?}")),
    }
}

/// The fake trailer opener (`browse --fake`): `content` of `FakeSource::trailer_content`.
pub fn fake_open(content: Option<&str>, opacity: u8) -> Result<Opened> {
    let content = content.ok_or_else(|| anyhow!("無法播放這段預告。"))?;
    eprintln!("[browse] fake trailer: {content}");
    let source = fake_source(content).map_err(|e| {
        eprintln!("[trailer] {}", crate::seek_index::redact_queries(&format!("{e:#}")));
        anyhow!("無法開始播放預告。請檢查網路後重新播放。")
    })?;
    let audio = source.audio.iter().map(|a| a.name.clone()).collect();
    Ok(Opened { source, cfg: config(audio, opacity, true), link: no_reports() })
}

/// The playback screen of a trailer: no subtitles, no episodes (no next episode, no list).
pub fn config(audio: Vec<String>, opacity: u8, test_content: bool) -> ui::Config {
    ui::Config {
        title: "omniplay 預告".into(),
        bar_title: ui::BarTitle::default(),
        subs: Vec::new(),
        subs_later: None,
        sub_lang: String::new(),
        audio,
        sub_bg_opacity: opacity,
        test_content,
        exit_on_error: false,
        episodes: None,
    }
}

/// No progress reports (REQ-UX-072, REQ-BRW-050): the snapshots go nowhere.
pub fn no_reports() -> playreport::Link {
    playreport::Link::observer(std::sync::Arc::new(|_| {}))
}

// ---------------------------------------------------------------------------------------------
// Browse window: the trailer item of the details page (REQ-UX-072)

/// Opens a trailer: (trailer key, key of the details page's title). The error text is the
/// message for the user.
pub type TrailerOpener = Arc<dyn Fn(&TitleKey, &TitleKey) -> Result<Opened> + Send + Sync>;

/// The `browse::Opener` of one trailer play: `t` with the title `title`.
pub fn opener(t: TrailerOpener, title: TitleKey) -> crate::browse::Opener {
    Arc::new(move |k: &TitleKey| t(k, &title))
}

/// The `[trailer] clear` or `[trailer] encrypted` line, once the engine has started
/// (`engine::View::clear`). No id, no name.
pub fn log_path(clear: bool) {
    eprintln!("[trailer] {}", if clear { Path::Clear.word() } else { Path::Encrypted.word() });
}

/// The `reason` of `[ui] trailer end` for the `via` of the player's close.
pub fn end_reason(via: &str) -> &'static str {
    match via {
        "ended" => "eof",
        "error" => "error",
        "Q" | "exit" | "Ctrl-C" => "quit",
        v if v == ui::QUIT => "quit",
        _ => "back",
    }
}

impl Model {
    /// The trailer id of the open details page (loaded data only).
    pub fn trailer_id(&self) -> Option<&str> {
        self.details.as_ref()?.data.as_ref()?.trailer_id.as_deref()
    }

    fn ui_line(&mut self, msg: impl AsRef<str>) {
        let t = self.t0.elapsed().as_secs_f64();
        self.logs.push(format!("[ui] t={t:.3} {}", msg.as_ref()));
    }

    /// `[ui] detail trailer=<yes|no>` when the details are loaded.
    pub(crate) fn trailer_detail_log(&mut self) {
        let yes = self.trailer_id().is_some();
        self.ui_line(format!("detail trailer={}", if yes { "yes" } else { "no" }));
    }

    /// Play the trailer of the details page (a click or `Enter` on the item): `[ui] trailer
    /// start`, a play request with `PlayReq::trailer`. The focus stays on the item.
    pub fn trailer_press(&mut self, now: Instant) {
        let Some(id) = self.trailer_id().map(str::to_string) else { return };
        let Some(d) = self.details.as_mut() else { return };
        d.trailer_focus = true;
        d.list_focus = false;
        let title = d.key.clone();
        self.play_unattended = 0;
        self.ui_line("trailer start");
        self.log(now, format!("play request trailer title={}", title.id));
        self.play = Some(PlayReq { id: TitleKey::new(title.service, id), title, trailer: true });
    }

    /// `[ui] trailer end reason=<eof|back|quit|error>`.
    pub(crate) fn trailer_end(&mut self, reason: &str) {
        self.ui_line(format!("trailer end reason={reason}"));
    }

    /// Back on the details page after a trailer: the page as it was, the focus on the trailer
    /// item. No request (the trailer changed no progress).
    pub(crate) fn trailer_back(&mut self, now: Instant) {
        let Some(d) = self.details.as_mut() else { return };
        d.trailer_focus = d.data.as_ref().is_some_and(|x| x.trailer_id.is_some());
        let line = format!("page=details back from trailer id={} focus={}", d.key.id, if d.trailer_focus { "trailer" } else { "play" });
        self.log(now, line);
    }

    /// `Tab` on the details page: play, 我的清單 (when the service has it), the trailer item
    /// (when the title has one), then play again (`details_tab` for the first two).
    pub fn details_tab_trailer(&mut self, now: Instant) {
        let has_trailer = self.trailer_id().is_some();
        let Some(key) = self.details.as_ref().map(|d| d.key.clone()) else { return };
        let has_list = self.list_button(&key).is_some();
        let Some(d) = self.details.as_mut() else { return };
        if d.trailer_focus {
            d.trailer_focus = false;
            self.log(now, "details focus=play");
        } else if has_trailer && (d.list_focus || !has_list) {
            d.list_focus = false;
            d.trailer_focus = true;
            self.log(now, "details focus=trailer");
        } else {
            self.details_tab(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box of type `t` with `body`.
    fn bx(t: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(t);
        v.extend_from_slice(body);
        v
    }

    /// A moov with one track whose sample entry is `entry` (with its fixed fields, `fields`
    /// bytes) holding `inner`, and `extra` boxes in the moov.
    fn moov(entry: &[u8; 4], fields: usize, inner: &[u8], extra: &[u8]) -> Vec<u8> {
        let mut e = vec![0u8; fields];
        e.extend_from_slice(inner);
        let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
        stsd.extend(bx(entry, &e));
        let stbl = bx(b"stbl", &bx(b"stsd", &stsd));
        let trak = bx(b"trak", &bx(b"mdia", &bx(b"minf", &stbl)));
        let mut m = bx(b"mvhd", &[0; 100]);
        m.extend(trak);
        m.extend_from_slice(extra);
        bx(b"moov", &m)
    }

    fn sinf() -> Vec<u8> {
        let mut b = bx(b"frma", b"avc1");
        b.extend(bx(b"schm", &[0; 12]));
        b.extend(bx(b"schi", &bx(b"tenc", &[0; 24])));
        bx(b"sinf", &b)
    }

    fn sorted<'a>(it: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
        let mut v: Vec<&str> = it.into_iter().collect();
        v.sort();
        v
    }

    /// A base like `Msl::base_params`: the existing keys, also ones the trailer does not send.
    fn base() -> Value {
        json!({
            "type": "standard", "manifestVersion": "v2", "viewableId": 1, "profiles": ["p"], "drmVersion": 25, "uiVersion": "u",
            "isUIAutoPlay": true, "showAllSubDubTracks": false, "profileGroups": [], "challenge": "old", "licenseType": "standard",
            "liveAdsCapability": "x"
        })
    }

    /// Acceptance 2 (decisions 126, 127): the key lists equal the record; `params.viewableId` is
    /// the trailer id; the recorded and the lead's values.
    #[test]
    fn manifest_body_keys() {
        let b = manifest_body(&base(), 81000001, "zh-TW", 7, "Q0hBTEw=");
        assert_eq!(sorted(b.as_object().unwrap().keys().map(String::as_str)), sorted(BODY_KEYS));
        assert_eq!(sorted(b["common"].as_object().unwrap().keys().map(String::as_str)), sorted(COMMON_KEYS));
        let p = b["params"].as_object().unwrap();
        let sent: Vec<&str> = p.keys().map(String::as_str).collect();
        for k in &sent {
            assert!(PARAMS_RECORDED.contains(k) && !PARAMS_NOT_SENT.contains(k), "{k} is not a recorded key to send");
        }
        for k in ["showAllSubDubTracks", "profileGroups", "challenge", "licenseType", "liveAdsCapability"] {
            assert!(!p.contains_key(k), "{k}");
        }
        assert_eq!(p["viewableId"], json!(81000001u64));
        assert_eq!((&p["manifestVersion"], &p["isUIAutoPlay"], &p["drmVersion"], &p["uiVersion"]), (&json!("v4"), &json!(false), &json!(25), &json!("u")));
        assert_eq!(p["uiContext"]["uiFlavor"], json!("akira"));
        assert_eq!((&b["url"], &b["version"], &b["languages"], &b["common"]["drmType"], &b["common"]["challenge"]), (&json!("manifest"), &json!(2), &json!(["zh-TW"]), &json!("widevine"), &json!("Q0hBTEw=")));
        assert_eq!(PARAMS_RECORDED.len() - PARAMS_NOT_SENT.len(), 34);
    }

    /// The lists are the recorded ones (docs/qa/NF-OBS-1219.md): every name is in the record.
    #[test]
    fn key_lists_match_the_record() {
        let rec = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/qa/NF-OBS-1219.md")).unwrap();
        let part = &rec[rec.find("## 預告 manifest 的值").expect("the trailer manifest section")..];
        let part = &part[..part[3..].find("\n## ").map_or(part.len(), |i| i + 3)];
        for k in BODY_KEYS.iter().chain(&COMMON_KEYS).chain(&PARAMS_RECORDED).chain(&QUERY_KEYS).chain(&REPLY_KEYS) {
            assert!(part.contains(&format!("`{k}`")) || rec.contains(&format!("`{k}`")), "{k} is not in the qa record");
        }
        assert!(part.contains(UI_CONTEXT), "uiContext as recorded");
        assert!(part.contains("有 38 個鍵"));
    }

    /// Decision 127: the query string keys are the recorded ones in their order, without `reqId`.
    #[test]
    fn query_keys() {
        let q = query(80000001, "shakti-v1", "108.0.0.0", "Linux", "0.0.0");
        let keys: Vec<&str> = q.trim_start_matches('?').split('&').map(|p| p.split('=').next().unwrap()).collect();
        let want: Vec<&str> = QUERY_KEYS.iter().copied().filter(|k| !QUERY_NOT_SENT.contains(k)).collect();
        assert_eq!(keys, want);
        assert!(q.contains("mainContentViewableId=80000001") && q.contains("reqName=prefetch%2FlicensedManifest") && q.contains("osname=linux"));
    }

    /// The reply: `result` is read; errors name the keys, not the values.
    #[test]
    fn reply() {
        let r = json!({"id": 1, "version": 2, "serverTime": 3, "result": {"movieId": 9}, "common": {}, "from": "x"});
        assert_eq!(read_reply(&r.to_string()).unwrap(), json!({"movieId": 9}));
        let e = read_reply(r#"{"error": {"code": "SECRET-VALUE"}, "id": 1}"#).unwrap_err().to_string();
        assert!(e.contains("error,id") && !e.contains("SECRET"), "{e}");
        assert!(read_reply("not json").is_err());
        assert!(read_reply(r#"{"result": 5}"#).is_err());
    }

    /// Decision 126: one case per signal; no signal: clear.
    #[test]
    fn signals_each_kind() {
        let clear_v = moov(b"avc1", 78, &bx(b"avcC", &[1, 2, 3]), &[]);
        let clear_a = moov(b"mp4a", 28, &bx(b"esds", &[0; 20]), &[]);
        assert_eq!(init_signals(&clear_v), Signals::default());
        assert_eq!(decide(true, &[&clear_v, &clear_a]).0, Path::Clear, "no signal: libav");
        // The manifest signal alone.
        let (p, s) = decide(false, &[&clear_v, &clear_a]);
        assert_eq!((p, s.manifest, s.init()), (Path::Encrypted, true, false));
        // encv with its tenc.
        let v = moov(b"encv", 78, &sinf(), &[]);
        let s = init_signals(&v);
        assert!(s.encv && s.tenc && !s.pssh && !s.enca, "{s:?}");
        // enca alone (no sinf).
        let a = moov(b"enca", 28, &bx(b"esds", &[0; 20]), &[]);
        let s = init_signals(&a);
        assert!(s.enca && !s.tenc && !s.encv, "{s:?}");
        // pssh in the moov.
        let p = moov(b"avc1", 78, &[], &bx(b"pssh", &[0; 32]));
        let s = init_signals(&p);
        assert!(s.pssh && !s.tenc, "{s:?}");
        // tenc alone, under sinf of a clear sample entry name.
        let t = moov(b"avc1", 78, &sinf(), &[]);
        let s = init_signals(&t);
        assert!(s.tenc && !s.encv, "{s:?}");
        // Decision 126: a clear manifest (provider true) with any init signal: the CDM path.
        for m in [&v, &a, &p, &t] {
            let (path, s) = decide(true, &[&clear_v, m]);
            assert_eq!((path, s.manifest, s.init()), (Path::Encrypted, false, true));
        }
        assert_eq!(decide(true, &[&clear_a, &v]).1.init_names(), "tenc,encv");
    }

    /// Broken box sizes end the scan, no panic; a 64-bit size is read.
    #[test]
    fn signals_bad_boxes() {
        assert_eq!(init_signals(&[0, 0, 0, 3, b'm', b'o', b'o', b'v']), Signals::default());
        assert_eq!(init_signals(&[0, 0, 0, 1, b'p', b's', b's', b'h']), Signals::default());
        let mut b = 1u32.to_be_bytes().to_vec();
        b.extend_from_slice(b"pssh");
        b.extend_from_slice(&24u64.to_be_bytes());
        b.extend_from_slice(&[0; 8]);
        assert!(init_signals(&b).pssh);
        let mut huge = bx(b"pssh", &[]);
        huge[..4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(init_signals(&huge), Signals::default());
    }

    #[test]
    fn manifest_signals() {
        assert!(mpd_drm("<AdaptationSet><ContentProtection schemeIdUri=\"x\"/></AdaptationSet>"));
        assert!(mpd_drm("<cenc:pssh>AAAA</cenc:pssh>"));
        assert!(!mpd_drm("<MPD><Period><AdaptationSet contentType=\"video\"/></Period></MPD>"));
        let clear = json!({"video_tracks": [{"hasDrmStreams": false, "streams": [{"isDrm": false}]}], "audio_tracks": [{"hasDrmStreams": false, "streams": []}]});
        assert!(!manifest_drm(&clear));
        let mut m = clear.clone();
        m["video_tracks"][0]["hasDrmStreams"] = json!(true);
        assert!(manifest_drm(&m), "hasDrmStreams");
        let mut m = clear.clone();
        m["audio_tracks"][0]["hasDrmStreams"] = Value::Null;
        assert!(manifest_drm(&m), "a missing hasDrmStreams counts as true");
        let mut m = clear.clone();
        m["video_tracks"][0]["streams"][0]["isDrm"] = json!(true);
        assert!(manifest_drm(&m), "isDrm");
        let mut m = clear.clone();
        m["video_tracks"][0]["drmHeader"] = json!({"bytes": "AAAA"});
        assert!(manifest_drm(&m), "drmHeader");
        assert!(manifest_drm(&json!({})), "no track");
    }

    /// The license of a clear trailer: `clear_manifest`, no license source; release needs nothing.
    #[test]
    fn trailer_license() {
        let mut l = TrailerLicense { clear_manifest: true, inner: None };
        assert!(l.clear_manifest() && l.release());
        assert!(!testcontent::ProxyLicense.clear_manifest(), "default: false");
    }

    // ---- browse window (REQ-UX-072 acceptance (1), (5), (6), (7) on the model) ----

    use crate::browse::{run_job, Done, FakeSource, PageKind, Source as _};
    use crate::service::ServiceId;

    fn fake() -> FakeSource {
        let mut f = FakeSource::load(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/browse")).unwrap();
        f.delay = std::time::Duration::ZERO;
        f.fail.clear();
        f
    }

    fn settle(m: &mut Model, src: &FakeSource, now: Instant) {
        while !m.out.is_empty() {
            for (job, pgen) in std::mem::take(&mut m.out) {
                let reply = run_job(src, &job);
                m.apply(Done { job, pgen, reply }, now);
            }
        }
    }

    fn open(m: &mut Model, f: &FakeSource, id: &str, t: Instant) {
        let item = f.search("預告測試", 0).unwrap().items.into_iter().find(|x| x.id == id).unwrap();
        m.open_details(ServiceId::Netflix, item, t);
        settle(m, f, t);
    }

    /// (1): `detail trailer=yes` with a trailer id, `no` without; the fake gives the content.
    /// (2) on the model: opening the details page sends the same jobs as before (one details
    /// request, no trailer request).
    #[test]
    fn details_line_and_fake_content() {
        let f = fake();
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix], t);
        settle(&mut m, &f, t);
        let item = f.search("預告測試", 0).unwrap().items.into_iter().find(|x| x.id == "89401").unwrap();
        m.open_details(ServiceId::Netflix, item, t);
        let jobs: Vec<String> = m.out.iter().map(|(j, _)| format!("{j:?}")).collect();
        assert_eq!(jobs.len(), 1, "{jobs:?}");
        assert!(jobs[0].starts_with("Details"), "{jobs:?}");
        settle(&mut m, &f, t);
        assert!(m.logs.iter().any(|l| l.starts_with("[ui] ") && l.ends_with("detail trailer=yes")), "{:?}", m.logs);
        assert_eq!(m.trailer_id(), Some("90089401"));
        assert!(!m.logs.iter().any(|l| l.contains("90089401")), "no trailer id in the log");
        m.back(t);
        open(&mut m, &f, "89403", t);
        assert!(m.logs.iter().any(|l| l.ends_with("detail trailer=no")));
        assert_eq!(m.trailer_id(), None);
        assert_eq!((f.trailer_content("90089401"), f.trailer_content("90089402"), f.trailer_content("89403")), (Some("clear"), Some("encrypted"), None));
        // Disney+ fake: no trailer section (lead decision 125).
        let d = FakeSource::load_disney(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/browse")).unwrap().unwrap();
        let (_, home) = (0, d.home(20, 20).unwrap());
        for r in home.rows {
            for it in r.items {
                assert_eq!(d.details(&it.id).unwrap().trailer_id, None);
            }
        }
    }

    /// (5): `Tab` to the trailer item and `Enter` is the same as a click: `trailer start`, a
    /// trailer play request of this title; the focus stays on the item. Back: no request.
    #[test]
    fn keys_and_press() {
        let f = fake();
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix], t);
        settle(&mut m, &f, t);
        open(&mut m, &f, "89401", t);
        // No my list: play -> trailer -> play.
        m.details_tab_trailer(t);
        assert!(m.details.as_ref().unwrap().trailer_focus);
        m.enter(t);
        let req = m.play.take().expect("Enter plays the trailer");
        assert_eq!((req.id.id.as_str(), req.title.id.as_str(), req.trailer), ("90089401", "89401", true));
        assert!(m.logs.iter().any(|l| l.starts_with("[ui] ") && l.ends_with("trailer start")));
        let start_lines = m.logs.len();
        m.trailer_end("eof");
        m.trailer_back(t);
        assert!(m.out.is_empty(), "back from a trailer: no request");
        assert!(m.logs[start_lines..].iter().any(|l| l.ends_with("trailer end reason=eof")));
        assert!(m.logs.iter().any(|l| l.ends_with("focus=trailer")));
        assert_eq!(m.page(), PageKind::Details);
        assert!(m.details.as_ref().unwrap().trailer_focus, "the focus on the trailer item");
        m.details_tab_trailer(t);
        assert!(!m.details.as_ref().unwrap().trailer_focus);
        m.enter(t);
        assert_eq!(m.play.take().map(|p| p.trailer), Some(false), "Enter on play plays the movie");
        // With a my list: play -> my list -> trailer -> play.
        m.lists.supported.insert(ServiceId::Netflix);
        for want in ["mylist", "trailer", "play"] {
            m.details_tab_trailer(t);
            let d = m.details.as_ref().unwrap();
            let got = if d.list_focus { "mylist" } else if d.trailer_focus { "trailer" } else { "play" };
            assert_eq!(got, want);
        }
        // A title without a trailer: Tab never reaches one; press does nothing.
        m.back(t);
        open(&mut m, &f, "89403", t);
        m.lists.supported.clear();
        m.details_tab_trailer(t);
        assert!(!m.details.as_ref().unwrap().trailer_focus);
        m.trailer_press(t);
        assert!(m.play.is_none());
    }

    /// (6), (7) on the request: the trailer plays with no progress data (start 0, no episode
    /// list, no intro), as its own key.
    #[test]
    fn trailer_request_has_no_episodes() {
        let f = fake();
        let t = Instant::now();
        let mut m = Model::new(&[ServiceId::Netflix], t);
        settle(&mut m, &f, t);
        open(&mut m, &f, "89404", t);
        m.trailer_press(t);
        let req = m.play.take().unwrap();
        assert_eq!(m.play_title(&req).start_s, 0);
        assert!(m.play_episodes(&req, 0).is_none(), "no episode list, no next episode");
        assert!(m.play_intro(&req).is_none(), "no skip button");
    }

    #[test]
    fn end_reasons() {
        assert_eq!(end_reason("ended"), "eof");
        assert_eq!(end_reason("Esc"), "back");
        assert_eq!(end_reason("button"), "back");
        assert_eq!(end_reason("Q"), "quit");
        assert_eq!(end_reason(ui::QUIT), "quit");
        assert_eq!(end_reason("error"), "error");
    }

    /// The `[browse]` play lines of a trailer have no trailer id (REQ-UX-072).
    #[test]
    fn play_lines_have_no_trailer_id() {
        let k = |id: &str| TitleKey::new(ServiceId::Netflix, id.to_string());
        let mut req = crate::browse::PlayReq { id: k("90089401"), title: k("89401"), trailer: true };
        assert_eq!(req.log_id(), "trailer");
        req.trailer = false;
        assert_eq!(req.log_id(), "90089401");
    }
}
