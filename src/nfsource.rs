//! Netflix stream source: parse the MSL manifest into playable stream references (G7-NET).
//!
//! Field sources (read only, no code copied):
//! - `msl.md` = `docs/player/msl.md` (section 8.3, manifest layout).
//! - `converter.py` = plugin.video.netflix `resources/lib/services/nfsession/msl/converter.py`
//!   at commit 7accc24cfbf2bf798c037996119e08e6334d64cb (same commit as `msl.md`).
//!
//! Stream URLs stay inside these structs. Error messages name the field, never the URL.
//! No `Debug` derive on purpose: a `{:?}` would print the URLs.

use crate::cdm::Cdm;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

/// One downloadable (fMP4 file on the CDN).
#[derive(Clone, PartialEq)]
pub struct NfStream {
    /// `urls[0].url`: first CDN in priority order (`msl.md:626`, `converter.py:262`, `:322`).
    pub url: String,
    /// `content_profile` (`msl.md:621`, `converter.py:257`, `:308`).
    pub profile: String,
    /// `bitrate`, kbps (`msl.md:623`; the add-on multiplies by 1024 in `converter.py:256`, `:315`).
    pub bitrate_kbps: u32,
    /// `sidx.offset`, `sidx.size`: byte offset and byte size of the sidx box
    /// (`msl.md:627`, `converter.py:129-146`). Same layout as `seek_index::load(sidx_range)`.
    /// `None` when the manifest has no `sidx` object.
    pub sidx: Option<(u64, u32)>,
}

#[derive(Clone, PartialEq)]
pub struct NfVideo {
    pub stream: NfStream,
    /// `res_w`, `res_h` (`msl.md:622`, `converter.py:254-255`).
    pub width: u32,
    pub height: u32,
    /// `framerate_value`, `framerate_scale` (`msl.md:624`, `converter.py:259-260`).
    /// Missing fields give 24000/1001 (the default `netflix::pick_streams` used before G7-NET).
    pub fps: (u32, u32),
}

#[derive(Clone, PartialEq)]
pub struct NfAudio {
    /// `audio_tracks[].language` (`msl.md:629`, `converter.py:289`).
    pub lang: String,
    /// `audio_tracks[].languageDescription` when present, else `lang`.
    /// [Not verified] the field is not in `msl.md` or the add-on source.
    pub name: String,
    pub stream: NfStream,
}

#[derive(Clone, PartialEq)]
pub struct NfText {
    /// `timedtexttracks[].language` (`msl.md:631`, `converter.py:340`).
    pub lang: String,
    /// `timedtexttracks[].languageDescription` when present, else `lang` (not verified, see `NfAudio::name`).
    pub name: String,
    /// `ttDownloadables["webvtt-lssdh-ios8"].urls[0].url` (`msl.md:631`, `converter.py:328-332`, `:357-359`).
    pub url: String,
    /// `isForcedNarrative` (`msl.md:631`, `converter.py:334`).
    pub forced: bool,
}

#[derive(Clone, PartialEq)]
pub struct NfTitle {
    /// `movieId` (`msl.md:594`, `converter.py:71`).
    pub movie_id: u64,
    /// `duration`, milliseconds (`msl.md:595`, `converter.py:70`).
    pub duration_ms: u64,
    pub video: NfVideo,
    /// Lower H.264 streams of `video_tracks[0]` for the seek plan A (G6-SEEK-NFLOW): same
    /// `isDrm` as `video`, `res_h` below it, one per height (the highest bitrate, last one on
    /// ties), lowest first. A stream with a broken field is skipped.
    pub video_alternates: Vec<NfVideo>,
    /// Heights of every H.264 stream with the chosen `isDrm` (also above `max_height`),
    /// lowest first, no duplicates. Only for the `[nfsource] video streams:` log line.
    pub video_heights: Vec<u32>,
    /// One entry per non-ASSISTIVE audio track that has a `heaac*` stream.
    pub audio: Vec<NfAudio>,
    /// Index in `audio` of the `isNative` track, else 0.
    pub default_audio: usize,
    /// Non-`isNoneTrack` text tracks that have a `webvtt-lssdh-ios8` downloadable.
    pub texts: Vec<NfText>,
}

/// Subtitle profile requested in `msl::Msl::manifest` (`msl.md:565`).
const WEBVTT: &str = "webvtt-lssdh-ios8";

fn opt<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    v.get(k).filter(|x| !x.is_null())
}

fn req<'a>(v: &'a Value, k: &str, at: &str) -> Result<&'a Value> {
    opt(v, k).ok_or_else(|| anyhow!("{at}: {k} missing"))
}

fn as_u64(v: &Value, k: &str, at: &str) -> Result<u64> {
    v.as_u64().ok_or_else(|| anyhow!("{at}: {k} is not an unsigned integer"))
}

fn req_u64(v: &Value, k: &str, at: &str) -> Result<u64> {
    as_u64(req(v, k, at)?, k, at)
}

fn req_u32(v: &Value, k: &str, at: &str) -> Result<u32> {
    u32::try_from(req_u64(v, k, at)?).map_err(|_| anyhow!("{at}: {k} out of range"))
}

fn opt_u32(v: &Value, k: &str, at: &str) -> Result<Option<u32>> {
    opt(v, k)
        .map(|x| as_u64(x, k, at).and_then(|n| u32::try_from(n).map_err(|_| anyhow!("{at}: {k} out of range"))))
        .transpose()
}

fn opt_bool(v: &Value, k: &str, at: &str) -> Result<Option<bool>> {
    opt(v, k).map(|x| x.as_bool().ok_or_else(|| anyhow!("{at}: {k} is not a boolean"))).transpose()
}

fn opt_str<'a>(v: &'a Value, k: &str, at: &str) -> Result<Option<&'a str>> {
    opt(v, k).map(|x| x.as_str().ok_or_else(|| anyhow!("{at}: {k} is not a string"))).transpose()
}

fn req_str<'a>(v: &'a Value, k: &str, at: &str) -> Result<&'a str> {
    opt_str(v, k, at)?.ok_or_else(|| anyhow!("{at}: {k} missing"))
}

fn req_arr<'a>(v: &'a Value, k: &str, at: &str) -> Result<&'a [Value]> {
    req(v, k, at)?.as_array().map(Vec::as_slice).ok_or_else(|| anyhow!("{at}: {k} is not an array"))
}

/// A skipped track or stream: `[nfsource] skip <kind> <index>: <field location>`.
/// The error text names fields only, never values or URLs.
fn skip(skips: &mut Vec<String>, kind: &str, i: usize, e: &anyhow::Error) {
    skips.push(format!("[nfsource] skip {kind} {i}: {e:#}"));
}

/// `urls[0].url`; an empty `urls` array is an error.
fn first_url(v: &Value, at: &str) -> Result<String> {
    let urls = req_arr(v, "urls", at)?;
    let u = urls.first().ok_or_else(|| anyhow!("{at}: urls is empty"))?;
    Ok(req_str(u, "url", &format!("{at}.urls[0]"))?.to_string())
}

fn stream(s: &Value, at: &str) -> Result<NfStream> {
    let sidx = match opt(s, "sidx") {
        None => None,
        Some(x) => {
            let at = format!("{at}.sidx");
            Some((req_u64(x, "offset", &at)?, req_u32(x, "size", &at)?))
        }
    };
    Ok(NfStream {
        url: first_url(s, at)?,
        profile: req_str(s, "content_profile", at)?.to_string(),
        bitrate_kbps: req_u32(s, "bitrate", at)?,
        sidx,
    })
}

/// Same choice as `netflix::pick_streams` before G7-NET: `video_tracks[0]`, streams whose
/// `isDrm` equals the track's `hasDrmStreams` (`converter.py:85`, `:203-205`; a missing
/// `hasDrmStreams` counts as true, a missing `isDrm` as equal), `content_profile` containing
/// `h264`, `res_h <= max_height`, then the highest `(res_h, bitrate)` (last one on ties).
/// A stream whose selection fields (`isDrm`, `content_profile`, `res_h`, `bitrate`) are
/// broken is skipped. A broken field in the chosen stream is an error.
/// Also returns the lower alternates and all heights (`NfTitle::video_alternates`,
/// `NfTitle::video_heights`).
fn video(m: &Value, max_height: Option<u32>, skips: &mut Vec<String>) -> Result<(NfVideo, Vec<NfVideo>, Vec<u32>)> {
    let tracks = req_arr(m, "video_tracks", "manifest")?;
    let vt = tracks.first().ok_or_else(|| anyhow!("manifest: video_tracks is empty"))?;
    let drm = opt_bool(vt, "hasDrmStreams", "video_tracks[0]")?.unwrap_or(true);
    let mut best: Option<(u32, u32, usize)> = None;
    // Every usable stream: (res_h, bitrate, index).
    let mut all: Vec<(u32, u32, usize)> = Vec::new();
    let streams = req_arr(vt, "streams", "video_tracks[0]")?;
    for (i, s) in streams.iter().enumerate() {
        let at = format!("video stream {i}");
        let keys = || -> Result<Option<(u32, u32)>> {
            if opt_bool(s, "isDrm", &at)?.unwrap_or(drm) != drm || !req_str(s, "content_profile", &at)?.contains("h264") {
                return Ok(None);
            }
            Ok(Some((req_u32(s, "res_h", &at)?, req_u32(s, "bitrate", &at)?)))
        };
        let (h, b) = match keys() {
            Ok(Some(k)) => k,
            Ok(None) => continue,
            Err(e) => {
                skip(skips, "video", i, &e);
                continue;
            }
        };
        all.push((h, b, i));
        if max_height.is_some_and(|max| h > max) {
            continue;
        }
        if best.is_none_or(|(bh, bb, _)| (h, b) >= (bh, bb)) {
            best = Some((h, b, i));
        }
    }
    let (main_h, _, i) = best.ok_or_else(|| anyhow!("no H.264 video stream"))?;
    let main = nf_video(&streams[i], &format!("video stream {i}"))?;
    // Per height below the main one: the highest bitrate (last one on ties).
    let mut low: Vec<(u32, u32, usize)> = Vec::new();
    for &(h, b, i) in all.iter().filter(|(h, _, _)| *h < main_h) {
        match low.iter_mut().find(|(lh, _, _)| *lh == h) {
            Some(x) if (b, i) >= (x.1, x.2) => *x = (h, b, i),
            Some(_) => {}
            None => low.push((h, b, i)),
        }
    }
    low.sort_unstable();
    let mut alternates = Vec::new();
    for (_, _, i) in low {
        match nf_video(&streams[i], &format!("video stream {i}")) {
            Ok(v) => alternates.push(v),
            Err(e) => skip(skips, "video", i, &e),
        }
    }
    let mut heights: Vec<u32> = all.iter().map(|x| x.0).collect();
    heights.sort_unstable();
    heights.dedup();
    Ok((main, alternates, heights))
}

fn nf_video(s: &Value, at: &str) -> Result<NfVideo> {
    Ok(NfVideo {
        stream: stream(s, at)?,
        width: req_u32(s, "res_w", at)?,
        height: req_u32(s, "res_h", at)?,
        fps: (
            opt_u32(s, "framerate_value", at)?.unwrap_or(24000),
            opt_u32(s, "framerate_scale", at)?.unwrap_or(1001),
        ),
    })
}

/// One audio track: `None` for ASSISTIVE or without a `heaac*` stream, else the track
/// and its `isNative` (`msl.md:629`, `converter.py:282`, `:393-395`).
fn audio_track(t: &Value, at: &str) -> Result<Option<(NfAudio, bool)>> {
    if opt_str(t, "trackType", at)? == Some("ASSISTIVE") {
        return Ok(None);
    }
    let mut best: Option<(u32, &Value)> = None;
    for (si, s) in req_arr(t, "streams", at)?.iter().enumerate() {
        let sat = format!("{at} stream {si}");
        if !req_str(s, "content_profile", &sat)?.starts_with("heaac") {
            continue;
        }
        let b = req_u32(s, "bitrate", &sat)?;
        if best.is_none_or(|(bb, _)| b >= bb) {
            best = Some((b, s));
        }
    }
    let Some((_, s)) = best else { return Ok(None) };
    let lang = req_str(t, "language", at)?.to_string();
    let name = opt_str(t, "languageDescription", at)?.map_or_else(|| lang.clone(), str::to_string);
    let native = opt_bool(t, "isNative", at)? == Some(true);
    Ok(Some((NfAudio { lang, name, stream: stream(s, &format!("{at} heaac stream"))? }, native)))
}

/// Every audio track except `trackType == "ASSISTIVE"` (`msl.md:629`, `converter.py:281`):
/// its highest-bitrate `heaac*` stream (last one on ties). Tracks without one are skipped.
/// A broken track is skipped, except the default one (the first `isNative` track that is
/// not ASSISTIVE): that is an error.
fn audio(m: &Value, skips: &mut Vec<String>) -> Result<(Vec<NfAudio>, usize)> {
    let mut out = Vec::new();
    let mut native = None;
    for (ti, t) in req_arr(m, "audio_tracks", "manifest")?.iter().enumerate() {
        match audio_track(t, &format!("audio track {ti}")) {
            Ok(None) => {}
            Ok(Some((a, is_native))) => {
                if native.is_none() && is_native {
                    native = Some(out.len());
                }
                out.push(a);
            }
            Err(e) => {
                let default = native.is_none()
                    && t["isNative"].as_bool() == Some(true)
                    && t["trackType"].as_str() != Some("ASSISTIVE");
                if default {
                    return Err(e);
                }
                skip(skips, "audio", ti, &e);
            }
        }
    }
    if out.is_empty() {
        bail!("no usable audio track (heaac, not ASSISTIVE)");
    }
    Ok((out, native.unwrap_or(0)))
}

/// `timedtexttracks` (optional): skip `isNoneTrack` (`msl.md:631`, `converter.py:104-106`)
/// and tracks without a `webvtt-lssdh-ios8` downloadable. A broken track is skipped.
fn texts(m: &Value, skips: &mut Vec<String>) -> Result<Vec<NfText>> {
    let Some(tracks) = opt(m, "timedtexttracks") else { return Ok(Vec::new()) };
    let tracks = tracks.as_array().ok_or_else(|| anyhow!("manifest: timedtexttracks is not an array"))?;
    let mut out = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        match text_track(t, &format!("text track {i}")) {
            Ok(Some(x)) => out.push(x),
            Ok(None) => {}
            Err(e) => skip(skips, "text", i, &e),
        }
    }
    Ok(out)
}

fn text_track(t: &Value, at: &str) -> Result<Option<NfText>> {
    if opt_bool(t, "isNoneTrack", at)? == Some(true) {
        return Ok(None);
    }
    let Some(d) = opt(t, "ttDownloadables").and_then(|d| opt(d, WEBVTT)) else { return Ok(None) };
    let lang = req_str(t, "language", at)?.to_string();
    let name = opt_str(t, "languageDescription", at)?.map_or_else(|| lang.clone(), str::to_string);
    Ok(Some(NfText {
        url: first_url(d, &format!("{at}.{WEBVTT}"))?,
        forced: opt_bool(t, "isForcedNarrative", at)?.unwrap_or(false),
        lang,
        name,
    }))
}

/// Parse a licensed manifest (the `result` of `msl::Msl::manifest`).
/// Missing or mistyped fields give an error, never a panic. Broken tracks and streams that
/// are not needed are skipped with one stderr line each (see `parse`).
pub fn from_manifest(m: &Value, max_height: Option<u32>) -> Result<NfTitle> {
    let (t, skips) = parse(m, max_height)?;
    for l in skips {
        eprintln!("{l}");
    }
    eprintln!("{}", streams_line(&t));
    Ok(t)
}

/// `[nfsource] video streams: h264 heights [540, 720, 1080], chosen 1080` (no URL, no id).
fn streams_line(t: &NfTitle) -> String {
    let h: Vec<String> = t.video_heights.iter().map(u32::to_string).collect();
    format!("[nfsource] video streams: h264 heights [{}], chosen {}", h.join(", "), t.video.height)
}

/// `from_manifest`, with the skip lines returned instead of printed.
fn parse(m: &Value, max_height: Option<u32>) -> Result<(NfTitle, Vec<String>)> {
    if !m.is_object() {
        bail!("manifest is not an object");
    }
    let mut skips = Vec::new();
    let (video, video_alternates, video_heights) = video(m, max_height, &mut skips).context("manifest video")?;
    let (audio, default_audio) = audio(m, &mut skips).context("manifest audio")?;
    let t = NfTitle {
        movie_id: req_u64(m, "movieId", "manifest")?,
        duration_ms: req_u64(m, "duration", "manifest")?,
        video,
        video_alternates,
        video_heights,
        audio,
        default_audio,
        texts: texts(m, &mut skips).context("manifest subtitles")?,
    };
    Ok((t, skips))
}

// ---- engine content source (G7-PLAY) ---------------------------------------

/// Gets the license for the engine's CDM and releases it at the end.
/// The engine calls `license` once on its CDM thread before the first decrypt. When it
/// returns `Ok`, the engine calls `release` exactly once when playback ends (window closed,
/// `Q`, end of play, error, Ctrl-C). When it returns an error, the engine shows the error
/// and does not call `release`.
pub trait LicenseProvider: Send {
    /// Request and install the license. `pssh` is `Source::pssh`.
    /// The error text (`{:#}`) is shown to the user: write it in Chinese, say the cause and
    /// what the user can do, and leave out keys, cookies and tokens (REQ-PLAY-084).
    fn license(&mut self, cdm: &mut Cdm, pssh: &[u8]) -> Result<()>;
    /// Release the license and log the result. Returns false when the release request
    /// failed; true when it was released or needs no release (no release link).
    fn release(&mut self) -> bool;
    /// The manifest of the title has no encryption signal (UX-TRAILER-BTN, lead decision 126).
    /// Only this: the engine still checks the init segments (`trailer::decide`) and decodes with
    /// libav, without `license` and `release`, only when they have none either. Default: false
    /// (the CDM path, as before).
    fn clear_manifest(&self) -> bool {
        false
    }
}

/// One fMP4 stream file: its URL and, when known, the sidx byte range
/// (`offset`, `size`, as `seek_index::load`). `None`: the engine finds the sidx itself.
#[derive(Clone, PartialEq)]
pub struct Track {
    pub url: String,
    pub sidx: Option<(u64, u32)>,
}

/// One audio language.
#[derive(Clone, PartialEq)]
pub struct AudioSource {
    /// Language code (`en`).
    pub lang: String,
    /// Name in the audio menu (`English [Original]`; the language code when unknown).
    pub name: String,
    pub track: Track,
}

/// What the engine plays: one H.264 video file, AAC audio files, and the license.
/// No `Debug` on purpose (URLs).
pub struct Source {
    /// Name in the engine log (`sintel`, `angel`, or the Netflix title id).
    pub name: String,
    pub video: Track,
    /// Lower-resolution video files of the same title (height, file), for the seek plan A
    /// (`engine`, G6-SEEK-NFLOW). Empty: plan A is off (`reason=notrack`).
    pub video_alternates: Vec<(u32, Track)>,
    /// Never empty. The engine starts with `audio[0]`.
    pub audio: Vec<AudioSource>,
    /// Widevine PSSH box, passed to `LicenseProvider::license`.
    pub pssh: Vec<u8>,
    pub license: Box<dyn LicenseProvider>,
}

impl Track {
    fn of(s: &NfStream) -> Track {
        Track { url: s.url.clone(), sidx: s.sidx }
    }
}

impl Source {
    /// The engine source of a Netflix title: its video stream and the lower ones (plan A),
    /// the default audio track first
    /// and then the others in manifest order, with their sidx ranges from the manifest.
    pub fn from_title(t: &NfTitle, pssh: Vec<u8>, license: Box<dyn LicenseProvider>) -> Source {
        let mut order: Vec<usize> = (0..t.audio.len()).collect();
        if t.default_audio < order.len() {
            order.remove(t.default_audio);
            order.insert(0, t.default_audio);
        }
        let audio = order
            .into_iter()
            .map(|i| AudioSource { lang: t.audio[i].lang.clone(), name: t.audio[i].name.clone(), track: Track::of(&t.audio[i].stream) })
            .collect();
        let video_alternates = t.video_alternates.iter().map(|v| (v.height, Track::of(&v.stream))).collect();
        Source { name: t.movie_id.to_string(), video: Track::of(&t.video.stream), video_alternates, audio, pssh, license }
    }
}

/// Fake manifests for tests (made-up ids, `example.invalid` URLs).
#[cfg(test)]
pub(crate) mod fake {
    use serde_json::{json, Value};

    pub fn manifest() -> Value {
        let u = |n: &str| json!([{"url": format!("https://example.invalid/{n}")}, {"url": format!("https://example.invalid/b/{n}")}]);
        json!({
            "movieId": 90000001u64,
            "duration": 5_400_000u64,
            "links": {"license": {"href": "/license"}},
            "video_tracks": [{
                "hasDrmStreams": true,
                "streams": [
                    {"content_profile": "playready-h264mpl30-dash", "res_w": 960, "res_h": 540, "bitrate": 1000,
                     "framerate_value": 24000, "framerate_scale": 1001, "isDrm": true, "urls": u("v540"),
                     "sidx": {"offset": 1200, "size": 3400}},
                    {"content_profile": "playready-h264mpl31-dash", "res_w": 1280, "res_h": 720, "bitrate": 2500,
                     "framerate_value": 24000, "framerate_scale": 1001, "isDrm": true, "urls": u("v720"),
                     "sidx": {"offset": 1300, "size": 5600}},
                    {"content_profile": "playready-h264hpl40-dash", "res_w": 1920, "res_h": 1080, "bitrate": 4500,
                     "framerate_value": 25, "framerate_scale": 1, "isDrm": true, "urls": u("v1080")},
                    {"content_profile": "vp9-profile0-L40-dash-cenc", "res_w": 3840, "res_h": 2160, "bitrate": 9000,
                     "isDrm": true, "urls": u("vp9")},
                    {"content_profile": "playready-h264hpl40-dash", "res_w": 1920, "res_h": 1440, "bitrate": 9000,
                     "isDrm": false, "urls": u("clear")}
                ]
            }],
            "audio_tracks": [
                {"language": "en", "languageDescription": "English (Audio Description)", "trackType": "ASSISTIVE", "isNative": true,
                 "streams": [{"content_profile": "heaac-2-dash", "bitrate": 96, "urls": u("a-ad")}]},
                {"language": "ja", "trackType": "PRIMARY", "isNative": false,
                 "streams": [{"content_profile": "ddplus-5.1-dash", "bitrate": 640, "urls": u("a-ja")}]},
                {"language": "fr", "languageDescription": "French", "trackType": "PRIMARY", "isNative": false,
                 "streams": [{"content_profile": "heaac-2-dash", "bitrate": 96, "urls": u("a-fr")}]},
                {"language": "en", "languageDescription": "English [Original]", "trackType": "PRIMARY", "isNative": true,
                 "streams": [
                    {"content_profile": "heaac-2-dash", "bitrate": 64, "urls": u("a-en64")},
                    {"content_profile": "heaac-2hq-dash", "bitrate": 128, "urls": u("a-en128"), "sidx": {"offset": 800, "size": 2000}},
                    {"content_profile": "ddplus-2.0-dash", "bitrate": 256, "urls": u("a-endd")}
                 ]}
            ],
            "timedtexttracks": [
                {"isNoneTrack": true, "language": "", "isForcedNarrative": false, "ttDownloadables": {}},
                {"isNoneTrack": false, "language": "zh-Hant", "languageDescription": "Chinese (Traditional)", "isForcedNarrative": false,
                 "ttDownloadables": {"webvtt-lssdh-ios8": {"urls": u("t-zh")}}},
                {"isNoneTrack": false, "language": "zh-Hant", "isForcedNarrative": true,
                 "ttDownloadables": {"webvtt-lssdh-ios8": {"urls": u("t-zh-forced")}}},
                {"isNoneTrack": false, "language": "de", "isForcedNarrative": false,
                 "ttDownloadables": {"dfxp-ls-sdh": {"urls": u("t-de-dfxp")}}}
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::fake::manifest;
    use super::*;
    use serde_json::json;

    fn err(m: &Value) -> String {
        match from_manifest(m, None) {
            Ok(_) => panic!("expected an error"),
            Err(e) => format!("{e:#}"),
        }
    }

    #[test]
    fn picks_highest_h264_matching_drm() {
        let t = from_manifest(&manifest(), None).unwrap();
        assert_eq!(t.movie_id, 90000001);
        assert_eq!(t.duration_ms, 5_400_000);
        assert_eq!((t.video.width, t.video.height, t.video.fps), (1920, 1080, (25, 1)));
        assert_eq!(t.video.stream.url, "https://example.invalid/v1080");
        assert_eq!(t.video.stream.profile, "playready-h264hpl40-dash");
        assert_eq!(t.video.stream.bitrate_kbps, 4500);
        assert_eq!(t.video.stream.sidx, None);
    }

    #[test]
    fn max_height_720() {
        let t = from_manifest(&manifest(), Some(720)).unwrap();
        assert_eq!((t.video.width, t.video.height, t.video.fps), (1280, 720, (24000, 1001)));
        assert_eq!(t.video.stream.url, "https://example.invalid/v720");
        assert_eq!(t.video.stream.sidx, Some((1300, 5600)));
    }

    #[test]
    fn audio_tracks_and_default() {
        let t = from_manifest(&manifest(), None).unwrap();
        // ASSISTIVE excluded, ja (no heaac) skipped: fr, en remain.
        let langs: Vec<_> = t.audio.iter().map(|a| (a.lang.as_str(), a.name.as_str())).collect();
        assert_eq!(langs, [("fr", "French"), ("en", "English [Original]")]);
        assert_eq!(t.default_audio, 1);
        let en = &t.audio[1].stream;
        assert_eq!((en.url.as_str(), en.profile.as_str(), en.bitrate_kbps), ("https://example.invalid/a-en128", "heaac-2hq-dash", 128));
        assert_eq!(en.sidx, Some((800, 2000)));
        assert_eq!(t.audio[0].stream.sidx, None);
    }

    #[test]
    fn default_audio_without_native_is_first() {
        let mut m = manifest();
        m["audio_tracks"][3]["isNative"] = json!(false);
        assert_eq!(from_manifest(&m, None).unwrap().default_audio, 0);
    }

    #[test]
    fn subtitles() {
        let t = from_manifest(&manifest(), None).unwrap();
        let s: Vec<_> = t.texts.iter().map(|x| (x.lang.as_str(), x.name.as_str(), x.url.as_str(), x.forced)).collect();
        assert_eq!(
            s,
            [
                ("zh-Hant", "Chinese (Traditional)", "https://example.invalid/t-zh", false),
                ("zh-Hant", "zh-Hant", "https://example.invalid/t-zh-forced", true),
            ]
        );
        let mut m = manifest();
        m.as_object_mut().unwrap().remove("timedtexttracks");
        assert!(from_manifest(&m, None).unwrap().texts.is_empty());
    }

    #[test]
    fn error_no_video_tracks() {
        let mut m = manifest();
        m.as_object_mut().unwrap().remove("video_tracks");
        assert!(err(&m).contains("video_tracks missing"), "{}", err(&m));
        m["video_tracks"] = json!([]);
        assert!(err(&m).contains("video_tracks is empty"));
    }

    #[test]
    fn error_no_h264() {
        let mut m = manifest();
        for s in m["video_tracks"][0]["streams"].as_array_mut().unwrap() {
            s["content_profile"] = json!("vp9-profile0-L31-dash-cenc");
        }
        assert!(err(&m).contains("no H.264 video stream"));
    }

    #[test]
    fn error_no_usable_audio() {
        let mut m = manifest();
        m["audio_tracks"] = json!([m["audio_tracks"][0].clone(), m["audio_tracks"][1].clone()]);
        assert!(err(&m).contains("no usable audio track"));
    }

    #[test]
    fn error_empty_urls() {
        let mut m = manifest();
        m["video_tracks"][0]["streams"][2]["urls"] = json!([]);
        let e = err(&m);
        assert!(e.contains("video stream 2: urls is empty"), "{e}");
        let mut m = manifest();
        m["audio_tracks"][3]["streams"][1]["urls"] = json!([]);
        assert!(err(&m).contains("urls is empty"));
    }

    #[test]
    fn error_number_as_string() {
        for (path, k) in [
            (&["video_tracks", "0", "streams", "2"][..], "res_w"),
            (&["video_tracks", "0", "streams", "2"][..], "framerate_value"),
            (&["audio_tracks", "3", "streams", "1"][..], "bitrate"),
            (&[][..], "movieId"),
            (&[][..], "duration"),
        ] {
            let mut m = manifest();
            let mut v = &mut m;
            for p in path {
                v = match p.parse::<usize>() {
                    Ok(i) => &mut v[i],
                    Err(_) => &mut v[*p],
                };
            }
            v[k] = json!("123");
            let e = err(&m);
            assert!(e.contains(&format!("{k} is not an unsigned integer")), "{k}: {e}");
            assert!(!e.contains("example.invalid"), "url leaked: {e}");
        }
        let mut m = manifest();
        m["video_tracks"][0]["streams"][2]["sidx"] = json!({"offset": "1300", "size": 10});
        assert!(err(&m).contains("sidx: offset is not an unsigned integer"));
    }

    /// Parse, check that no skip line has a URL, return the title and skip lines.
    fn parse_ok(m: &Value) -> (NfTitle, Vec<String>) {
        let (t, skips) = parse(m, None).unwrap_or_else(|e| panic!("{e:#}"));
        for l in &skips {
            assert!(!l.contains("example.invalid") && !l.contains("http"), "url leaked: {l}");
        }
        (t, skips)
    }

    #[test]
    fn skip_broken_unselected_audio() {
        let mut m = manifest();
        // fr (not default): bitrate as string, then language missing.
        m["audio_tracks"][2]["streams"][0]["bitrate"] = json!("96");
        let (t, skips) = parse_ok(&m);
        assert_eq!(skips, ["[nfsource] skip audio 2: audio track 2 stream 0: bitrate is not an unsigned integer"]);
        assert_eq!(t.audio.len(), 1);
        assert_eq!((t.audio[0].lang.as_str(), t.default_audio), ("en", 0));
        let mut m = manifest();
        m["audio_tracks"][2].as_object_mut().unwrap().remove("language");
        assert_eq!(parse_ok(&m).1, ["[nfsource] skip audio 2: audio track 2: language missing"]);
        // A broken ASSISTIVE track is skipped silently (never parsed).
        let mut m = manifest();
        m["audio_tracks"][0]["streams"] = json!("x");
        assert!(parse_ok(&m).1.is_empty());
    }

    #[test]
    fn broken_default_audio_is_error() {
        let mut m = manifest();
        m["audio_tracks"][3]["streams"][1]["urls"] = json!([]);
        let e = err(&m);
        assert!(e.contains("audio track 3 heaac stream: urls is empty"), "{e}");
        let mut m = manifest();
        m["audio_tracks"][3].as_object_mut().unwrap().remove("language");
        assert!(err(&m).contains("audio track 3: language missing"));
    }

    #[test]
    fn skip_broken_text_tracks() {
        let mut m = manifest();
        m["timedtexttracks"][1]["ttDownloadables"]["webvtt-lssdh-ios8"]["urls"] = json!([]);
        m["timedtexttracks"][2]["isForcedNarrative"] = json!("yes");
        let (t, skips) = parse_ok(&m);
        assert_eq!(
            skips,
            [
                "[nfsource] skip text 1: text track 1.webvtt-lssdh-ios8: urls is empty",
                "[nfsource] skip text 2: text track 2: isForcedNarrative is not a boolean",
            ]
        );
        assert!(t.texts.is_empty());
        assert_eq!(t.audio.len(), 2);
    }

    #[test]
    fn skip_broken_unselected_video() {
        let mut m = manifest();
        // Streams 0 (540p) and 3 (vp9) are not chosen; 2 (1080p) is.
        m["video_tracks"][0]["streams"][0]["res_h"] = json!("540");
        m["video_tracks"][0]["streams"][3].as_object_mut().unwrap().remove("content_profile");
        let (t, skips) = parse_ok(&m);
        assert_eq!(
            skips,
            [
                "[nfsource] skip video 0: video stream 0: res_h is not an unsigned integer",
                "[nfsource] skip video 3: video stream 3: content_profile missing",
            ]
        );
        assert_eq!(t.video.stream.url, "https://example.invalid/v1080");
        // A stream whose selection fields are broken cannot be chosen: the next best is.
        let mut m = manifest();
        m["video_tracks"][0]["streams"][2]["bitrate"] = json!("4500");
        let (t, skips) = parse_ok(&m);
        assert_eq!(skips, ["[nfsource] skip video 2: video stream 2: bitrate is not an unsigned integer"]);
        assert_eq!(t.video.stream.url, "https://example.invalid/v720");
    }

    #[test]
    fn broken_selected_video_is_error() {
        let mut m = manifest();
        m["video_tracks"][0]["streams"][2].as_object_mut().unwrap().remove("urls");
        let e = err(&m);
        assert!(e.contains("video stream 2: urls missing"), "{e}");
        let mut m = manifest();
        m["video_tracks"][0]["streams"][2]["sidx"] = json!({"offset": 1});
        assert!(err(&m).contains("video stream 2.sidx: size missing"));
    }

    struct NoLicense;
    impl LicenseProvider for NoLicense {
        fn license(&mut self, _: &mut Cdm, _: &[u8]) -> Result<()> {
            unreachable!()
        }
        fn release(&mut self) -> bool {
            true
        }
    }

    #[test]
    fn source_from_title() {
        let t = from_manifest(&manifest(), None).unwrap();
        let s = Source::from_title(&t, vec![1, 2], Box::new(NoLicense));
        assert_eq!(s.name, "90000001");
        assert_eq!((s.video.url.as_str(), s.video.sidx), ("https://example.invalid/v1080", None));
        // Default audio (en, manifest index 1 of the usable tracks) first, then fr.
        let a: Vec<_> = s.audio.iter().map(|a| (a.lang.as_str(), a.name.as_str(), a.track.url.as_str(), a.track.sidx)).collect();
        assert_eq!(
            a,
            [
                ("en", "English [Original]", "https://example.invalid/a-en128", Some((800, 2000))),
                ("fr", "French", "https://example.invalid/a-fr", None),
            ]
        );
        assert_eq!(s.pssh, [1, 2]);
        let alts: Vec<_> = s.video_alternates.iter().map(|(h, t)| (*h, t.url.as_str(), t.sidx)).collect();
        assert_eq!(alts, [(540, "https://example.invalid/v540", Some((1200, 3400))), (720, "https://example.invalid/v720", Some((1300, 5600)))]);
        let t = from_manifest(&manifest(), Some(720)).unwrap();
        let s = Source::from_title(&t, vec![], Box::new(NoLicense));
        assert_eq!((s.video.url.as_str(), s.video.sidx), ("https://example.invalid/v720", Some((1300, 5600))));
        // No native track: manifest order.
        let mut m = manifest();
        m["audio_tracks"][3]["isNative"] = json!(false);
        let s = Source::from_title(&from_manifest(&m, None).unwrap(), vec![], Box::new(NoLicense));
        assert_eq!(s.audio.iter().map(|a| a.lang.as_str()).collect::<Vec<_>>(), ["fr", "en"]);
    }

    #[test]
    fn video_alternates_lower_h264_same_drm() {
        let t = from_manifest(&manifest(), None).unwrap();
        // Main 1080 (the 1440 stream is clear, vp9 is not H.264): 540 and 720 remain.
        let alts: Vec<_> = t.video_alternates.iter().map(|v| (v.height, v.stream.url.as_str(), v.stream.sidx)).collect();
        assert_eq!(alts, [(540, "https://example.invalid/v540", Some((1200, 3400))), (720, "https://example.invalid/v720", Some((1300, 5600)))]);
        assert_eq!(t.video_heights, [540, 720, 1080]);
        assert_eq!(streams_line(&t), "[nfsource] video streams: h264 heights [540, 720, 1080], chosen 1080");
        // Capped at 720: only 540 is lower; the heights still list 1080.
        let t = from_manifest(&manifest(), Some(720)).unwrap();
        assert_eq!(t.video_alternates.iter().map(|v| v.height).collect::<Vec<_>>(), [540]);
        assert_eq!(streams_line(&t), "[nfsource] video streams: h264 heights [540, 720, 1080], chosen 720");
        // One per height, the highest bitrate; a broken alternate is skipped with a line.
        let mut m = manifest();
        let streams = m["video_tracks"][0]["streams"].as_array_mut().unwrap();
        let mut hi = streams[0].clone();
        hi["bitrate"] = json!(1500);
        hi["urls"] = json!([{"url": "https://example.invalid/v540hi"}]);
        streams.push(hi);
        streams[1].as_object_mut().unwrap().remove("res_w");
        let (t, skips) = parse_ok(&m);
        assert_eq!(skips, ["[nfsource] skip video 1: video stream 1: res_w missing"]);
        let alts: Vec<_> = t.video_alternates.iter().map(|v| (v.height, v.stream.url.as_str())).collect();
        assert_eq!(alts, [(540, "https://example.invalid/v540hi")]);
        // Only one H.264 stream: no alternate.
        let mut m = manifest();
        let streams = m["video_tracks"][0]["streams"].as_array_mut().unwrap();
        streams.drain(0..2);
        let t = from_manifest(&m, None).unwrap();
        assert!(t.video_alternates.is_empty());
        assert_eq!(t.video_heights, [1080]);
    }

    #[test]
    fn error_not_object() {
        assert!(from_manifest(&json!([]), None).is_err());
        assert!(from_manifest(&json!(null), None).is_err());
    }
}
