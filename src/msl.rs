//! Netflix MSL client (non-Android path). See docs/player/msl.md.
//! Session keys and cookies are kept in ~/.config/omniplay/netflix (mode 600), never logged.

use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64URL};
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::{Rng, RngCore};
use regex::Regex;
use rsa::{pkcs8::EncodePublicKey, Oaep, RsaPrivateKey};
use serde_json::{json, Value};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, RwLock, RwLockReadGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/108.0.0.0 Safari/537.36";
/// The `profiles` of the manifest request (also the trailer manifest, `trailer::manifest_body`).
pub const MANIFEST_PROFILES: [&str; 19] = [
    "heaac-2-dash", "heaac-2hq-dash", "BIF240", "BIF320",
    "playready-h264mpl30-dash", "playready-h264mpl31-dash", "playready-h264mpl40-dash",
    "playready-h264hpl22-dash", "playready-h264hpl30-dash", "playready-h264hpl31-dash", "playready-h264hpl40-dash",
    "h264mpl30-dash-playready-prk-qc", "h264mpl31-dash-playready-prk-qc", "h264mpl40-dash-playready-prk-qc",
    "webvtt-lssdh-ios8",
    "vp9-profile0-L21-dash-cenc", "vp9-profile0-L30-dash-cenc", "vp9-profile0-L31-dash-cenc", "vp9-profile0-L40-dash-cenc",
];

/// The trailer manifest (lead decision 127): plain JSON, no MSL.
const EP_TRAILER_MANIFEST: &str = "https://www.netflix.com/playapi/cadmium/manifest/1";
const EP_MANIFEST: &str = "https://www.netflix.com/msl/playapi/cadmium/licensedmanifest/1";
pub const BROWSE_URL: &str = "https://www.netflix.com/browse";
const EP_LICENSE: &str = "https://www.netflix.com/nq/msl_v1/cadmium/pbo_licenses/%5E1.0.0/router";
/// Playback events (B4, B0 `docs/catalog/api.md` 3.1).
const EP_EVENTS: &str = "https://www.netflix.com/msl/playapi/cadmium/event/1";
/// HTTP timeouts for the site and MSL requests. Writes use the read timeout.
pub const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(20);

pub(crate) fn http_agent(read: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(HTTP_CONNECT_TIMEOUT).timeout_read(read).timeout_write(read).build()
}

pub(crate) fn is_timeout(e: &(dyn std::error::Error + 'static)) -> bool {
    let mut cur = Some(e);
    while let Some(e) = cur {
        if let Some(io) = e.downcast_ref::<std::io::Error>()
            && matches!(io.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)
        {
            return true;
        }
        cur = e.source();
    }
    false
}

/// Name the request (`what`) in transport and body-read errors, and say when it timed out.
fn net_err(what: &str, e: impl std::error::Error + Send + Sync + 'static) -> anyhow::Error {
    if is_timeout(&e) {
        anyhow!("{what} request timed out: {e}")
    } else {
        anyhow!("{what} request failed: {e}")
    }
}

/// `$XDG_CONFIG_HOME/omniplay/netflix`; the first call may move the old directory (see `migrate`).
pub fn config_dir() -> PathBuf {
    crate::migrate::paths().netflix.clone()
}

pub fn write_private(path: &PathBuf, data: &[u8]) -> Result<()> {
    std::fs::create_dir_all(path.parent().unwrap())?;
    let mut f = crate::fsperm::open(std::fs::OpenOptions::new().write(true).create(true).truncate(true), 0o600).open(path)?;
    std::io::Write::write_all(&mut f, data)?;
    Ok(())
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

#[derive(Clone)]
pub struct Cookies {
    pub netflix_id: String,
    pub secure_netflix_id: String,
    pub nfvdid: Option<String>,
}

impl Cookies {
    pub fn load() -> Result<Self> {
        let p = config_dir().join("cookies.json");
        let v: Value = serde_json::from_slice(&std::fs::read(&p).with_context(|| format!("read {} (run `omniplay login netflix`)", p.display()))?)?;
        let g = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        Ok(Cookies {
            netflix_id: g("NetflixId").ok_or_else(|| anyhow!("NetflixId missing"))?,
            secure_netflix_id: g("SecureNetflixId").ok_or_else(|| anyhow!("SecureNetflixId missing"))?,
            nfvdid: g("nfvdid"),
        })
    }
    /// `Cookie` header value. Never log it.
    pub fn header(&self) -> String {
        let mut s = format!("NetflixId={}; SecureNetflixId={}", self.netflix_id, self.secure_netflix_id);
        if let Some(n) = &self.nfvdid {
            s += &format!("; nfvdid={n}");
        }
        s
    }
}

/// Values scraped from netflix.com/browse reactContext.
pub struct Site {
    pub esn: String,
    pub build_identifier: String,
    pub locale: String,
    pub ui_version: String,
    pub browser_version: String,
    pub os_name: String,
    pub os_version: String,
    pub client_version: String,
    /// `authURL`: session credential sent with every shakti request. Never log it.
    pub auth_url: String,
    /// shakti API prefix (`memberapi`); the catalog endpoint is `<api_url>/pathEvaluator`.
    pub api_url: String,
    /// Current profile guid (`x-netflix.request.client.user.guid`).
    pub profile_guid: String,
    pub ads_plan: bool,
    /// Shape of `authURL` and `memberapi` when either is unusable, e.g.
    /// `authURL=missing memberapi=object[path,protocol]`. Names, JSON types, lengths and object
    /// keys (sorted) only, never values. Empty when both fields are usable.
    pub catalog_diag: String,
    /// The Pinot home sections of the GraphQL cache in this page (TD-NF-HOME-PINOT), kept in
    /// memory only, never written or logged. The catalog takes it for its first home, so that home
    /// needs no second `/browse` read. None: not read or already taken.
    pub pinot: Option<std::result::Result<crate::catalog_pinot::PinotPage, crate::catalog_pinot::PinotError>>,
}

/// `Site::fetch` failure. The catalog maps `Network` and `NotLoggedIn` to its own errors.
#[derive(Debug)]
pub enum SiteError {
    Network(String),
    NotLoggedIn(String),
    Other(String),
}

impl std::fmt::Display for SiteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SiteError::Network(m) | SiteError::NotLoggedIn(m) | SiteError::Other(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for SiteError {}

fn unescape_js(s: &str) -> String {
    // reactContext is a JS literal: \xNN escapes are not valid JSON; turn them into \u00NN.
    let re = Regex::new(r"\\x([0-9A-Fa-f]{2})").unwrap();
    re.replace_all(s, "\\u00$1").into_owned()
}

/// The JS string literal (`"..."` or `'...'`) at the start of `s`: its value and the byte length
/// of the literal. Escapes are those of JSON, plus `\'` and `\xNN` (as `unescape_js`, but only
/// where the backslash starts an escape). None: `s` does not start with a quote, the literal has
/// no end, or an escape or character is not valid (DEF-NF-PINOT-GATE, lead decision 120).
pub(crate) fn js_string_literal(s: &str) -> Option<(String, usize)> {
    let quote = s.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    // The literal as a JSON string, then decoded by serde_json.
    let mut json = String::from('"');
    let mut chars = s.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => match chars.next()?.1 {
                '\'' => json.push('\''),
                'x' => {
                    json.push_str("\\u00");
                    for _ in 0..2 {
                        json.push(chars.next().map(|(_, h)| h).filter(char::is_ascii_hexdigit)?);
                    }
                }
                e => {
                    json.push('\\');
                    json.push(e);
                }
            },
            c if c == quote => {
                json.push('"');
                return serde_json::from_str::<String>(&json).ok().map(|v| (v, i + 1));
            }
            '"' => json.push_str("\\\""),
            c => json.push(c),
        }
    }
    None
}

/// The `netflix.reactContext` object of a `/browse` page. None: the page has none (not logged in).
pub(crate) fn react_context(html: &str) -> Option<std::result::Result<Value, serde_json::Error>> {
    react_context_span(html).map(|r| serde_json::from_str(&unescape_js(&html[r])))
}

/// Byte range in `html` of the text that `react_context` parses: the first
/// `netflix.reactContext = ...;</script>` only (DEF-NF-PINOT-GATE diagnosis).
pub(crate) fn react_context_span(html: &str) -> Option<std::ops::Range<usize>> {
    let re = Regex::new(r"(?s)netflix\.reactContext\s*=\s*(.*?);\s*</script>").unwrap();
    re.captures(html).and_then(|m| m.get(1)).map(|g| g.range())
}

fn jget<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('/').try_fold(v, |v, k| v.get(k))
}

impl Site {
    pub fn fetch(c: &Cookies) -> Result<Site> {
        Ok(Self::fetch_from(&http_agent(HTTP_READ_TIMEOUT), BROWSE_URL, c)?)
    }

    /// GET `url` (the `/browse` page) and parse its reactContext.
    pub fn fetch_from(agent: &ureq::Agent, url: &str, c: &Cookies) -> std::result::Result<Site, SiteError> {
        let resp = agent.get(url).set("User-Agent", UA).set("Cookie", &c.header()).call().map_err(|e| match e {
            ureq::Error::Status(..) => SiteError::Other(format!("site request: {e}")),
            e => SiteError::Network(net_err("site", e).to_string()),
        })?;
        let final_url = resp.get_url().to_string();
        let html = resp.into_string().map_err(|e| SiteError::Network(net_err("site", e).to_string()))?;
        Self::parse(&html, &final_url)
    }

    /// Parse the reactContext of a `/browse` page. `final_url` only names the page in errors.
    pub fn parse(html: &str, final_url: &str) -> std::result::Result<Site, SiteError> {
        let other = SiteError::Other;
        let Some(ctx) = react_context(html) else {
            return Err(SiteError::NotLoggedIn(format!(
                "reactContext not found (final URL {final_url}); cookies likely invalid or expired"
            )));
        };
        let ctx: Value = ctx.map_err(|e| other(format!("parse reactContext: {e}")))?;
        let models = ctx.get("models").ok_or_else(|| other("no models".into()))?;
        let s = |p: &str| jget(models, p).and_then(Value::as_str).map(str::to_string);
        if let Some(st) = s("userInfo/data/membershipStatus")
            && st != "CURRENT_MEMBER"
        {
            return Err(SiteError::NotLoggedIn(format!("membershipStatus = {st}")));
        }
        let core = s("playerModel/data/config/core/assets/core").unwrap_or_default();
        let client_version = Regex::new(r"-([0-9.]+)\.js")
            .unwrap()
            .captures(&core)
            .map(|c| c[1].to_string())
            .unwrap_or_else(|| "6.0049.787.911".into());
        let bi = "playerModel/data/config/core/initParams/browserInfo";
        let auth_v = jget(models, "userInfo/data/authURL");
        let api_v = jget(models, "services/data/memberapi");
        let auth_url = auth_v.and_then(Value::as_str).unwrap_or_default().to_string();
        let api_url = api_v.map(memberapi_url).unwrap_or_default();
        let catalog_diag = if auth_url.is_empty() || api_url.is_empty() {
            format!("authURL={} memberapi={}", json_shape(auth_v), json_shape(api_v))
        } else {
            String::new()
        };
        Ok(Site {
            esn: s("esnAccessor/data/esn").ok_or_else(|| other("no esn in reactContext".into()))?,
            build_identifier: s("serverDefs/data/BUILD_IDENTIFIER").unwrap_or_default(),
            locale: jget(models, "geo/data/preferredLocale/id").and_then(Value::as_str).unwrap_or("en-US").into(),
            ui_version: s("playerModel/data/config/ui/initParams/uiVersion").unwrap_or_default(),
            browser_version: s(&format!("{bi}/version")).unwrap_or_default(),
            os_name: s(&format!("{bi}/os/name")).unwrap_or_default(),
            os_version: s(&format!("{bi}/os/version")).unwrap_or_default(),
            client_version,
            auth_url,
            api_url,
            profile_guid: s("userInfo/data/userGuid").unwrap_or_default(),
            ads_plan: jget(models, "truths/data/isAdsPlan").and_then(Value::as_bool).unwrap_or(false),
            catalog_diag,
            pinot: Some(crate::catalog_pinot::from_page(html, &ctx, std::time::Instant::now())),
        })
    }
}

/// `memberapi` is a URL or path string, or an object `{protocol, hostname, path: [..]}`.
/// Returns an absolute URL without a trailing slash, or "" when unusable.
fn memberapi_url(v: &Value) -> String {
    if let Some(u) = v.as_str() {
        return absolute_url(u);
    }
    let host = v.get("hostname").and_then(Value::as_str).unwrap_or_default();
    let path = v.get("path").and_then(|p| p.get(0)).and_then(Value::as_str).unwrap_or_default();
    if host.is_empty() || path.is_empty() {
        return String::new();
    }
    let proto = v.get("protocol").and_then(Value::as_str).unwrap_or("https");
    format!("{proto}://{host}{path}").trim_end_matches('/').to_string()
}

/// JSON type of `v` with a length or the key names, never the value itself.
fn json_shape(v: Option<&Value>) -> String {
    match v {
        None => "missing".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::Bool(_)) => "bool".into(),
        Some(Value::Number(_)) => "number".into(),
        Some(Value::String(s)) => format!("string({})", s.len()),
        Some(Value::Array(a)) => format!("array({})", a.len()),
        Some(Value::Object(o)) => format!("object[{}]", o.keys().cloned().collect::<Vec<_>>().join(",")),
    }
}

/// `memberapi` may be a path on www.netflix.com: make it absolute, without a trailing slash.
fn absolute_url(u: &str) -> String {
    let u = u.trim_end_matches('/');
    if u.starts_with('/') { format!("https://www.netflix.com{u}") } else { u.to_string() }
}

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;
type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

pub struct Msl {
    esn: String,
    enc_key: Vec<u8>,
    sign_key: Vec<u8>,
    mastertoken: Value,
    mt_seq: u64,
    cookies: Cookies,
    /// Shared with `catalog::Catalog`, which replaces it after re-reading `/browse`.
    site: Arc<RwLock<Site>>,
    agent: ureq::Agent,
}

fn concat_json(body: &str) -> Result<Vec<Value>> {
    serde_json::Deserializer::from_str(body)
        .into_iter::<Value>()
        .collect::<std::result::Result<Vec<_>, _>>()
        .context("parse MSL response")
}

fn msg_id() -> u64 {
    rand::thread_rng().gen_range(0..(1u64 << 52))
}

/// POST one MSL message. `what` (handshake, manifest, license, release) names the request in errors.
fn http_post(agent: &ureq::Agent, what: &str, url: &str, body: &str, c: &Cookies) -> Result<String> {
    // Test-only fault injection (`NFVIEW_INJECT_NET_ERR=..:msl`, REQ-PLAY-092): every MSL
    // request (handshake, manifest, license, release) fails like a network error, before sending.
    crate::netinject::check(crate::netinject::Scope::Msl).map_err(|e| anyhow!("{what} request failed: {e}"))?;
    let resp = agent
        .post(url)
        .set("User-Agent", UA)
        .set("Content-Type", "text/plain")
        .set("Accept", "*/*")
        .set("Cookie", &c.header())
        .send_string(body);
    match resp {
        Ok(r) => r.into_string().map_err(|e| net_err(what, e)),
        Err(ureq::Error::Status(code, r)) => bail!("{what} request: HTTP {code}: {}", r.into_string().unwrap_or_default().chars().take(300).collect::<String>()),
        Err(e) => Err(net_err(what, e)),
    }
}

impl Msl {
    /// Fresh handshake: new RSA keypair, NONE entity auth with a new ESN.
    pub fn handshake(cookies: Cookies, site: Arc<RwLock<Site>>) -> Result<Msl> {
        let (site_esn, locale) = {
            let s = read_site(&site);
            (s.esn.clone(), s.locale.clone())
        };
        // ESN: keep the site prefix (first 2 dash parts), random 30-char tail.
        let parts: Vec<&str> = site_esn.split('-').collect();
        let prefix = if parts.len() >= 2 { format!("{}-{}-", parts[0], parts[1]) } else { site_esn.clone() };
        const AL: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
        let mut rng = rand::thread_rng();
        let tail: String = (0..30).map(|_| AL[rng.gen_range(0..AL.len())] as char).collect();
        let esn = format!("{prefix}{tail}");

        let key = RsaPrivateKey::new(&mut rng, 2048)?;
        let spki = key.to_public_key().to_public_key_der()?;
        let mid = msg_id();
        let headerdata = json!({
            "messageid": mid,
            "renewable": true,
            "capabilities": {"languages": [locale], "compressionalgos": []},
            "keyrequestdata": [{
                "scheme": "ASYMMETRIC_WRAPPED",
                "keydata": {"publickey": B64.encode(spki.as_bytes()), "mechanism": "JWK_RSA", "keypairid": "rsaKeypairId"}
            }]
        });
        let header = json!({
            "entityauthdata": {"authdata": {"identity": esn}, "scheme": "NONE"},
            "headerdata": B64.encode(headerdata.to_string()),
            "signature": ""
        });
        let payload = json!({
            "payload": B64.encode(json!({"messageid": mid, "data": "", "sequencenumber": 1, "endofmsg": true}).to_string()),
            "signature": ""
        });
        let body = format!("{header}{payload}");
        let agent = http_agent(HTTP_READ_TIMEOUT);
        let resp = http_post(&agent, "handshake", EP_MANIFEST, &body, &cookies)?;
        let objs = concat_json(&resp)?;
        let first = objs.first().ok_or_else(|| anyhow!("empty handshake response"))?;
        if let Some(e) = first.get("errordata").and_then(Value::as_str) {
            let e = String::from_utf8_lossy(&B64.decode(e)?).into_owned();
            bail!("MSL handshake error: {e}");
        }
        let hd: Value = serde_json::from_slice(&B64.decode(first["headerdata"].as_str().ok_or_else(|| anyhow!("no headerdata"))?)?)?;
        let kr = &hd["keyresponsedata"];
        let unwrap = |field: &str| -> Result<Vec<u8>> {
            let ct = B64.decode(kr["keydata"][field].as_str().ok_or_else(|| anyhow!("no {field}"))?)?;
            let jwk: Value = serde_json::from_slice(&key.decrypt(Oaep::new::<sha1::Sha1>(), &ct)?)?;
            let k = jwk["k"].as_str().ok_or_else(|| anyhow!("jwk without k"))?.trim_end_matches('=');
            Ok(B64URL.decode(k)?)
        };
        let enc_key = unwrap("encryptionkey")?;
        let sign_key = unwrap("hmackey")?;
        let mastertoken = kr["mastertoken"].clone();
        let td: Value = serde_json::from_slice(&B64.decode(mastertoken["tokendata"].as_str().unwrap_or_default())?)?;
        let mt_seq = td["sequencenumber"].as_u64().unwrap_or(0);
        Ok(Msl { esn, enc_key, sign_key, mastertoken, mt_seq, cookies, site, agent })
    }

    /// Read lock on the shared site values. Do not hold it across a network request.
    fn site(&self) -> RwLockReadGuard<'_, Site> {
        read_site(&self.site)
    }

    fn envelope(&self, plain: &[u8]) -> String {
        let mut iv = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut iv);
        let ct = Aes128CbcEnc::new_from_slices(&self.enc_key, &iv).unwrap().encrypt_padded_vec_mut::<Pkcs7>(plain);
        json!({
            "ciphertext": B64.encode(ct),
            "keyid": format!("{}_{}", self.esn, self.mt_seq),
            "sha256": "AA==",
            "iv": B64.encode(iv)
        })
        .to_string()
    }

    fn sign(&self, s: &str) -> String {
        let mut m = Hmac::<sha2::Sha256>::new_from_slice(&self.sign_key).unwrap();
        m.update(s.as_bytes());
        B64.encode(m.finalize().into_bytes())
    }

    fn open(&self, env_b64: &str) -> Result<Value> {
        let env: Value = serde_json::from_slice(&B64.decode(env_b64)?)?;
        let iv = B64.decode(env["iv"].as_str().unwrap_or_default())?;
        let ct = B64.decode(env["ciphertext"].as_str().unwrap_or_default())?;
        let pt = Aes128CbcDec::new_from_slices(&self.enc_key, &iv)
            .map_err(|e| anyhow!("{e}"))?
            .decrypt_padded_vec_mut::<Pkcs7>(&ct)
            .map_err(|e| anyhow!("MSL decrypt: {e}"))?;
        Ok(serde_json::from_slice(&pt)?)
    }

    fn query(&self, req_name: &str) -> String {
        let enc = |s: &str| s.replace('/', "%2F");
        let site = self.site();
        format!(
            "?reqAttempt=1&reqName={}&clienttype=akira&uiversion={}&browsername=chrome&browserversion={}&osname={}&osversion={}",
            enc(req_name),
            site.build_identifier,
            site.browser_version.to_lowercase(),
            site.os_name.to_lowercase(),
            site.os_version
        )
    }

    /// Send one MSL request; returns the decoded `result` value.
    /// `what` names the request in HTTP errors (manifest, license, release).
    fn request(&self, what: &str, endpoint: &str, req_name: &str, url: &str, params: Value, echo: &str) -> Result<Value> {
        let mid = msg_id();
        let locale = self.site().locale.clone();
        let data = json!({
            "version": 2,
            "url": url,
            "id": (SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() / 10) as u64,
            "languages": [locale],
            "params": params,
            "echo": echo
        });
        let hd = json!({
            "messageid": mid,
            "renewable": true,
            "capabilities": {"languages": [locale], "compressionalgos": []},
            "sender": self.esn,
            "userauthdata": {
                "scheme": "NETFLIXID",
                "authdata": {"netflixid": self.cookies.netflix_id, "securenetflixid": self.cookies.secure_netflix_id}
            }
        });
        let henv = self.envelope(hd.to_string().as_bytes());
        let header = json!({"headerdata": B64.encode(&henv), "signature": self.sign(&henv), "mastertoken": self.mastertoken});
        let penv = self.envelope(
            json!({"messageid": mid, "data": B64.encode(data.to_string()), "sequencenumber": 1, "endofmsg": true})
                .to_string()
                .as_bytes(),
        );
        let payload = json!({"payload": B64.encode(&penv), "signature": self.sign(&penv)});
        let body = format!("{header}{payload}");
        let resp = http_post(&self.agent, what, &format!("{endpoint}{}", self.query(req_name)), &body, &self.cookies)?;
        let objs = concat_json(&resp)?;
        let first = objs.first().ok_or_else(|| anyhow!("empty MSL response"))?;
        if let Some(e) = first.get("errordata").and_then(Value::as_str) {
            let e = String::from_utf8_lossy(&B64.decode(e)?).into_owned();
            bail!("MSL error: {e}");
        }
        let mut out = Vec::new();
        for o in objs.iter().filter(|o| o.get("payload").is_some()) {
            let p = self.open(o["payload"].as_str().unwrap())?;
            let mut d = B64.decode(p["data"].as_str().unwrap_or_default())?;
            if p.get("compressionalgo").and_then(Value::as_str) == Some("GZIP") {
                let mut z = Vec::new();
                flate2::read::GzDecoder::new(&d[..]).read_to_end(&mut z)?;
                d = z;
            }
            out.extend_from_slice(&d);
        }
        let v: Value = serde_json::from_slice(&out).context("parse MSL payload")?;
        if let Some(e) = v.get("error") {
            bail!("Netflix error: {e}");
        }
        let result = v.get("result").cloned().ok_or_else(|| anyhow!("no result: {}", v.to_string().chars().take(300).collect::<String>()))?;
        if let Some(e) = result.get(0).and_then(|r| r.get("error")) {
            bail!("Netflix error: {e}");
        }
        Ok(result)
    }

    /// The `params` of the manifest request without its license parts (`challenge`,
    /// `challenges`, `licenseType`): shared with the trailer manifest (`trailer::manifest_body`).
    fn base_params(&self, viewable_id: u64) -> Value {
        let profiles = MANIFEST_PROFILES;
        let s = self.site();
        json!({
            "type": "standard",
            "manifestVersion": "v2",
            "viewableId": viewable_id,
            "profiles": profiles,
            "flavor": "PRE_FETCH",
            "drmType": "widevine",
            "drmVersion": 25,
            "usePsshBox": true,
            "isBranching": false,
            "useHttpsStreams": true,
            "supportsUnequalizedDownloadables": true,
            "imageSubtitleHeight": 1080,
            "uiVersion": s.ui_version,
            "uiPlatform": "SHAKTI",
            "clientVersion": s.client_version,
            "platform": s.browser_version,
            "osVersion": s.os_version,
            "osName": s.os_name,
            "supportsPreReleasePin": true,
            "supportsWatermark": true,
            "showAllSubDubTracks": false,
            "videoOutputInfo": [{"type": "DigitalVideoOutputDescriptor", "outputType": "unknown", "supportedHdcpVersions": [], "isHdcpEngaged": false}],
            "titleSpecificData": {viewable_id.to_string(): {"unletterboxed": true}},
            "preferAssistiveAudio": false,
            "isUIAutoPlay": false,
            "isNonMember": false,
            "desiredVmaf": "plus_lts",
            "desiredSegmentVmaf": "plus_lts",
            "requestSegmentVmaf": false,
            "supportsPartialHydration": false,
            "contentPlaygraph": ["start"],
            "supportsAdBreakHydration": true,
            "liveMetadataFormat": "INDEXED_SEGMENT_TEMPLATE",
            "useBetterTextUrls": true,
            "profileGroups": [{"name": "default", "profiles": profiles}]
        })
    }

    pub fn manifest(&self, viewable_id: u64, challenge: &[u8], session_id: &str, xid: &str) -> Result<Value> {
        let ch = B64.encode(challenge);
        let mut params = self.base_params(viewable_id);
        params["challenge"] = json!(ch);
        params["challenges"] = json!({"default": [{"drmSessionId": session_id, "clientTime": now(), "challengeBase64": ch, "xid": xid}]});
        params["licenseType"] = json!("standard");
        self.request("manifest", EP_MANIFEST, "prefetch/licensedManifest", "licensedManifest", params, "")
    }

    /// The trailer manifest (UX-TRAILER-BTN, lead decision 127): the web client's plain JSON
    /// `POST /playapi/cadmium/manifest/1` (no MSL, no `licensed`). Body and query string:
    /// `trailer::manifest_body`, `trailer::query`. Returns the `result` of the reply. The
    /// challenge is not logged; an error names the status and the reply's top keys only.
    pub fn trailer_manifest(&self, trailer_id: u64, main_id: u64, challenge: &[u8]) -> Result<Value> {
        let (locale, q) = {
            let s = self.site();
            (s.locale.clone(), crate::trailer::query(main_id, &s.build_identifier, &s.browser_version, &s.os_name, &s.os_version))
        };
        let id = (SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() / 10) as u64;
        let body = crate::trailer::manifest_body(&self.base_params(trailer_id), trailer_id, &locale, id, &B64.encode(challenge));
        let agent = http_agent(HTTP_READ_TIMEOUT);
        let resp = match http_post(&agent, "trailer manifest", &format!("{EP_TRAILER_MANIFEST}{q}"), &body.to_string(), &self.cookies) {
            Ok(r) => r,
            // The status only: the reply body is not logged.
            Err(e) => bail!("{}", e.to_string().split(':').take(2).collect::<Vec<_>>().join(":")),
        };
        crate::trailer::read_reply(&resp)
    }

    /// Returns (license bytes, releaseLicense href).
    pub fn license(&self, href: &str, challenge: &[u8], session_id: &str, xid: &str) -> Result<(Vec<u8>, Option<String>)> {
        let s = self.site();
        let params = json!([{
            "drmSessionId": session_id,
            "clientTime": now(),
            "challengeBase64": B64.encode(challenge),
            "xid": xid,
            "clientVersion": s.client_version,
            "platform": s.browser_version,
            "osVersion": s.os_version,
            "osName": s.os_name
        }]);
        drop(s);
        let r = self.request("license", EP_LICENSE, "license", href, params, "drmSessionId")?;
        let lic = r[0]["licenseResponseBase64"].as_str().ok_or_else(|| anyhow!("no licenseResponseBase64"))?;
        let rel = r[0]["links"]["releaseLicense"]["href"].as_str().map(str::to_string);
        Ok((B64.decode(lic)?, rel))
    }

    /// Send one playback event (B4): `kind` is start, keepAlive, engage or stop; `href` is the
    /// manifest `links.events.href`; `params` come from `events::Reporter` (they carry the xid).
    /// Same envelope, signature and query string as the manifest request.
    pub fn event(&self, kind: &str, href: &str, params: Value) -> Result<()> {
        self.event_to(EP_EVENTS, kind, href, params)
    }

    fn event_to(&self, endpoint: &str, kind: &str, href: &str, params: Value) -> Result<()> {
        self.request("event", endpoint, &format!("events/{kind}"), href, params, "").map(|_| ())
    }

    /// Release the license so the account's concurrent-stream slot is freed.
    pub fn release(&self, href: &str, session_id: &str, xid: &str) -> Result<()> {
        let params = json!([{"url": href, "params": {"drmSessionId": session_id, "xid": xid}, "echo": "drmSessionId"}]);
        self.request("release", EP_LICENSE, "release/license", "/bundle", params, "").map(|_| ())
    }
}

/// Wrap a fetched `Site` for sharing between `Msl` and `catalog::Catalog`.
pub fn shared(site: Site) -> Arc<RwLock<Site>> {
    Arc::new(RwLock::new(site))
}

/// Read lock that survives a panic in another holder (the values stay usable).
pub fn read_site(site: &RwLock<Site>) -> RwLockReadGuard<'_, Site> {
    site.read().unwrap_or_else(|e| e.into_inner())
}

pub fn new_xid() -> String {
    let ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos().to_string();
    ns[..18.min(ns.len())].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A local server that accepts the connection and never answers.
    #[test]
    fn http_post_read_timeout_names_request() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let hold = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            std::thread::sleep(Duration::from_secs(4));
            drop(s);
        });
        let c = Cookies { netflix_id: "x".into(), secure_netflix_id: "y".into(), nfvdid: None };
        let t0 = std::time::Instant::now();
        let r = http_post(&http_agent(Duration::from_secs(1)), "manifest", &format!("http://{addr}/msl"), "{}", &c);
        let dt = t0.elapsed();
        let e = format!("{:#}", r.unwrap_err());
        eprintln!("elapsed {dt:?}: {e}");
        assert!(dt >= Duration::from_millis(500) && dt <= Duration::from_millis(1500), "elapsed {dt:?}");
        assert!(e.contains("manifest request timed out"), "{e}");
        hold.join().unwrap();
    }

    fn fake_browse(models: Value) -> String {
        // reactContext is a JS literal: also check the \xNN unescape.
        let ctx = json!({ "models": models }).to_string().replace("example.invalid", "example\\x2Einvalid");
        format!("<html><script>netflix.reactContext = {ctx};</script></html>")
    }

    #[test]
    fn site_parse_catalog_fields() {
        let html = fake_browse(json!({
            "userInfo": {"data": {"membershipStatus": "CURRENT_MEMBER", "authURL": "AUTH-1", "userGuid": "GUID-1"}},
            "services": {"data": {"memberapi": "https://example.invalid/nq/website/memberapi/v1/"}},
            "esnAccessor": {"data": {"esn": "NFCDCH-02-ABC"}},
            "serverDefs": {"data": {"BUILD_IDENTIFIER": "vabc"}},
            "truths": {"data": {"isAdsPlan": true}},
        }));
        let s = Site::parse(&html, "https://example.invalid/browse").unwrap();
        assert_eq!(s.auth_url, "AUTH-1");
        assert_eq!(s.api_url, "https://example.invalid/nq/website/memberapi/v1");
        assert_eq!(s.catalog_diag, "");
        assert_eq!(s.profile_guid, "GUID-1");
        assert!(s.ads_plan);
        assert_eq!((s.esn.as_str(), s.build_identifier.as_str()), ("NFCDCH-02-ABC", "vabc"));
        // Relative memberapi, missing optional fields.
        let html = fake_browse(json!({
            "services": {"data": {"memberapi": "/nq/website/memberapi/v2"}},
            "esnAccessor": {"data": {"esn": "E"}},
        }));
        let s = Site::parse(&html, "u").unwrap();
        assert_eq!(s.api_url, "https://www.netflix.com/nq/website/memberapi/v2");
        assert_eq!((s.auth_url.as_str(), s.profile_guid.as_str(), s.ads_plan), ("", "", false));
        // Not logged in.
        assert!(matches!(Site::parse("<html>login</html>", "u"), Err(SiteError::NotLoggedIn(_))));
        let html = fake_browse(json!({"userInfo": {"data": {"membershipStatus": "ANONYMOUS"}}}));
        assert!(matches!(Site::parse(&html, "u"), Err(SiteError::NotLoggedIn(_))));
    }

    #[test]
    fn site_parse_memberapi_object() {
        let html = fake_browse(json!({
            "userInfo": {"data": {"authURL": "AUTH-1"}},
            "services": {"data": {"memberapi": {
                "protocol": "https", "hostname": "example.invalid", "path": ["/nq/website/memberapi/release"]}}},
            "esnAccessor": {"data": {"esn": "E"}},
        }));
        let s = Site::parse(&html, "u").unwrap();
        assert_eq!(s.api_url, "https://example.invalid/nq/website/memberapi/release");
        assert_eq!(s.catalog_diag, "");
    }

    #[test]
    fn site_parse_memberapi_object_without_hostname() {
        let html = fake_browse(json!({
            "userInfo": {"data": {"authURL": "AUTH-1"}},
            "services": {"data": {"memberapi": {"protocol": "https", "path": ["/nq/website/memberapi/release"]}}},
            "esnAccessor": {"data": {"esn": "E"}},
        }));
        let s = Site::parse(&html, "u").unwrap();
        assert_eq!(s.api_url, "");
        assert!(s.catalog_diag.contains("memberapi=object[path,protocol]"), "{}", s.catalog_diag);
        assert!(s.catalog_diag.contains("authURL=string(6)"), "{}", s.catalog_diag);
    }

    #[test]
    fn site_parse_diag_without_values() {
        let html = fake_browse(json!({
            "services": {"data": {"memberapi": "https://example.invalid/nq/website/memberapi/v1"}},
            "esnAccessor": {"data": {"esn": "E"}},
        }));
        let s = Site::parse(&html, "u").unwrap();
        assert_eq!(s.catalog_diag, "authURL=missing memberapi=string(47)");
        // Values never appear, only shapes.
        let html = fake_browse(json!({
            "userInfo": {"data": {"authURL": "AUTH-1"}},
            "services": {"data": {"memberapi": ""}},
            "esnAccessor": {"data": {"esn": "E"}},
        }));
        let s = Site::parse(&html, "u").unwrap();
        assert_eq!(s.catalog_diag, "authURL=string(6) memberapi=string(0)");
        assert!(!s.catalog_diag.contains("AUTH-1"));
    }

    #[test]
    fn msl_reads_replaced_site() {
        let html = fake_browse(json!({"esnAccessor": {"data": {"esn": "E"}}, "serverDefs": {"data": {"BUILD_IDENTIFIER": "v1"}}}));
        let shared = shared(Site::parse(&html, "u").unwrap());
        let m = Msl {
            esn: "E".into(),
            enc_key: vec![0; 16],
            sign_key: vec![0; 32],
            mastertoken: Value::Null,
            mt_seq: 0,
            cookies: Cookies { netflix_id: "x".into(), secure_netflix_id: "y".into(), nfvdid: None },
            site: shared.clone(),
            agent: http_agent(HTTP_READ_TIMEOUT),
        };
        assert!(m.query("manifest").contains("&uiversion=v1&"), "{}", m.query("manifest"));
        // What catalog::Catalog does after a 404: replace the shared Site under the write lock.
        let html = fake_browse(json!({"esnAccessor": {"data": {"esn": "E"}}, "serverDefs": {"data": {"BUILD_IDENTIFIER": "v2"}}}));
        *shared.write().unwrap() = Site::parse(&html, "u").unwrap();
        assert!(m.query("manifest").contains("&uiversion=v2&"), "{}", m.query("manifest"));
    }

    fn fake_msl(site: Arc<RwLock<Site>>) -> Msl {
        Msl {
            esn: "E".into(),
            enc_key: vec![0; 16],
            sign_key: vec![0; 32],
            mastertoken: Value::Null,
            mt_seq: 0,
            cookies: Cookies { netflix_id: "x".into(), secure_netflix_id: "y".into(), nfvdid: None },
            site,
            agent: http_agent(Duration::from_secs(5)),
        }
    }

    /// One HTTP request on a local server: returns (request line, body). Answers `{}`.
    fn capture_one(l: std::net::TcpListener) -> (String, String) {
        use std::io::{BufRead, BufReader, Write};
        let (s, _) = l.accept().unwrap();
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        let mut len = 0usize;
        loop {
            let mut h = String::new();
            r.read_line(&mut h).unwrap();
            if h.trim().is_empty() {
                break;
            }
            if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap();
            }
        }
        let mut body = vec![0u8; len];
        std::io::Read::read_exact(&mut r, &mut body).unwrap();
        let mut s = s;
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
        (line, String::from_utf8(body).unwrap())
    }

    #[test]
    fn event_request_fields() {
        let html = fake_browse(json!({"esnAccessor": {"data": {"esn": "E"}}, "serverDefs": {"data": {"BUILD_IDENTIFIER": "v1"}}}));
        let m = fake_msl(shared(Site::parse(&html, "u").unwrap()));
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ep = format!("http://{}/msl/playapi/cadmium/event/1", l.local_addr().unwrap());
        let srv = std::thread::spawn(move || capture_one(l));
        let href = "/events?position=0000&action=start";
        // The `{}` answer has no payload: the call fails after the request was sent.
        let r = m.event_to(&ep, "keepAlive", href, json!({"event": "keepAlive", "xid": "123456789012345678"}));
        assert!(r.is_err());
        let (line, body) = srv.join().unwrap();
        assert!(line.starts_with("POST /msl/playapi/cadmium/event/1?reqAttempt=1&reqName=events%2FkeepAlive&clienttype=akira&uiversion=v1&"), "{line}");
        let objs = concat_json(&body).unwrap();
        assert_eq!(objs.len(), 2);
        assert!(objs[0]["mastertoken"].is_null() && objs[0]["headerdata"].is_string());
        let p = m.open(objs[1]["payload"].as_str().unwrap()).unwrap();
        let data: Value = serde_json::from_slice(&B64.decode(p["data"].as_str().unwrap()).unwrap()).unwrap();
        assert_eq!(data["url"], href);
        assert_eq!(data["params"]["xid"], "123456789012345678");
        assert_eq!(data["params"]["event"], "keepAlive");
        assert_eq!(data["echo"], "");
        assert_eq!(EP_EVENTS, "https://www.netflix.com/msl/playapi/cadmium/event/1");
    }

    #[test]
    fn production_timeouts() {
        assert_eq!(HTTP_CONNECT_TIMEOUT, Duration::from_secs(10));
        assert_eq!(HTTP_READ_TIMEOUT, Duration::from_secs(20));
    }
}
