//! CEF custom URL schemes used with Bevy assets.
//!
//! Chromium requires **two** registrations (see [CEF scheme registration](https://cef-builds.spotifycdn.com/docs/145.0/classCefApp.html)):
//!
//! 1. **`on_register_custom_schemes`** — in **every** process (browser + render). Implemented on
//!    [`BrowserProcessAppBuilder`](crate::browser_process::app::BrowserProcessAppBuilder) and
//!    [`RenderProcessAppBuilder`](crate::render_process::app::RenderProcessAppBuilder) via
//!    [`cef_scheme_flags`].
//! 2. **Scheme handler factories** — per [`RequestContext`](cef::RequestContext) *and* process-wide via
//!    [`cef::register_scheme_handler_factory`](cef::register_scheme_handler_factory) (see
//!    [`Browsers::create_browser`](crate::browser_process::browsers::Browsers::create_browser)) so
//!    the custom embedded page scheme ([`CefEmbeddedPageConfig`]) is recognized everywhere Chromium resolves URLs.
//!
//! On macOS debug builds, install the workspace `bevy_cef_debug_render_process` **inside** the CEF
//! framework’s `Libraries/` directory (`make install-debug-render-process`). Chromium resolves GPU
//! and other dylibs relative to the helper executable; placing the helper only in `target/debug/`
//! breaks that lookup and can surface as `ERR_UNKNOWN_URL_SCHEME` for custom schemes.

pub mod v8_accessor;
mod v8_handler_wrapper;
pub mod v8_interceptor;

use crate::util::v8_accessor::V8DefaultAccessorBuilder;
use crate::util::v8_interceptor::V8DefaultInterceptorBuilder;
use cef::rc::ConvertParam;
use cef::{
    CefStringList, CefStringUserfreeUtf16, CefStringUtf16, ImplV8Value, V8Propertyattribute,
    v8_value_create_array, v8_value_create_bool, v8_value_create_double, v8_value_create_int,
    v8_value_create_null, v8_value_create_object, v8_value_create_string,
};
use cef_dll_sys::_cef_string_utf16_t;
use cef_dll_sys::cef_scheme_options_t::{
    CEF_SCHEME_OPTION_CORS_ENABLED, CEF_SCHEME_OPTION_FETCH_ENABLED, CEF_SCHEME_OPTION_LOCAL,
    CEF_SCHEME_OPTION_SECURE, CEF_SCHEME_OPTION_STANDARD,
};
use std::collections::{HashSet, VecDeque};
use std::env::home_dir;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub const EXTENSIONS_SWITCH: &str = "bevy-cef-extensions";
pub const EMBEDDED_CONFIG_SWITCH: &str = "bevy-cef-embedded-config";

pub fn compile_time_cef_embedded_scheme() -> &'static str {
    include_str!(concat!(env!("OUT_DIR"), "/cef_embedded_scheme.txt")).trim()
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CefEmbeddedHost {
    pub host: String,
    pub default_document: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CefEmbeddedHosts(pub Vec<CefEmbeddedHost>);

impl CefEmbeddedHosts {
    pub fn entry_for_host(&self, host: &str) -> Option<&CefEmbeddedHost> {
        self.0.iter().find(|e| e.host == host)
    }
}

impl From<Vec<CefEmbeddedHost>> for CefEmbeddedHosts {
    fn from(entries: Vec<CefEmbeddedHost>) -> Self {
        Self(entries)
    }
}

impl Default for CefEmbeddedHosts {
    fn default() -> Self {
        Self(Vec::new())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CefSchemeRoute {
    pub scheme: String,
    pub host: String,
    pub default_document: String,
    #[serde(default)]
    pub trusted_ipc: bool,
    #[serde(default)]
    pub extension_free: bool,
    #[serde(default)]
    pub register_handler: bool,
    #[serde(default)]
    pub strip_self_host: bool,
}

impl CefSchemeRoute {
    pub fn scheme_prefix(&self) -> String {
        format!("{}://", self.scheme)
    }

    pub fn matches(&self, url: &str) -> bool {
        !self.scheme.is_empty() && url.starts_with(&self.scheme_prefix())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "browser-process", derive(bevy::prelude::Resource))]
pub struct CefEmbeddedPageConfig {
    pub scheme: String,
    scheme_prefix: String,
    pub hosts: CefEmbeddedHosts,
    #[serde(default)]
    pub scheme_routes: Vec<CefSchemeRoute>,
    #[serde(default)]
    pub bridge_origins: Vec<String>,
}

impl CefEmbeddedPageConfig {
    pub fn new(scheme: impl Into<String>, hosts: CefEmbeddedHosts) -> Self {
        let scheme = scheme.into().trim().to_string();
        let scheme_prefix = format!("{scheme}://");
        Self {
            scheme,
            scheme_prefix,
            hosts,
            scheme_routes: Vec::new(),
            bridge_origins: Vec::new(),
        }
    }

    pub fn with_scheme_routes(mut self, scheme_routes: Vec<CefSchemeRoute>) -> Self {
        self.scheme_routes = scheme_routes;
        self
    }

    pub fn with_bridge_origins(mut self, bridge_origins: Vec<String>) -> Self {
        self.bridge_origins = bridge_origins;
        self
    }

    pub fn scheme_prefix(&self) -> &str {
        &self.scheme_prefix
    }

    pub fn scheme_route_for(&self, url: &str) -> Option<&CefSchemeRoute> {
        self.scheme_routes.iter().find(|route| route.matches(url))
    }

    pub fn requires_extension_free_context(&self, url: &str) -> bool {
        self.scheme_route_for(url)
            .is_some_and(|route| route.extension_free)
    }

    pub fn is_bridge_allowed_origin(&self, url: &str) -> bool {
        let Some(rest) = url.strip_prefix("https://") else {
            return false;
        };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        !authority.is_empty()
            && self
                .bridge_origins
                .iter()
                .any(|allowed| allowed == authority)
    }
}

impl Default for CefEmbeddedPageConfig {
    fn default() -> Self {
        Self::new(
            compile_time_cef_embedded_scheme(),
            CefEmbeddedHosts::default(),
        )
    }
}

static CEF_EMBEDDED_PAGE_OVERRIDE: std::sync::LazyLock<
    std::sync::RwLock<Option<Arc<CefEmbeddedPageConfig>>>,
> = std::sync::LazyLock::new(|| std::sync::RwLock::new(None));

pub fn try_set_cef_embedded_page_config(config: CefEmbeddedPageConfig) {
    if let Ok(mut guard) = CEF_EMBEDDED_PAGE_OVERRIDE.write() {
        *guard = Some(Arc::new(config));
    }
}

pub fn resolved_cef_embedded_page_config() -> Arc<CefEmbeddedPageConfig> {
    CEF_EMBEDDED_PAGE_OVERRIDE
        .read()
        .ok()
        .and_then(|guard| guard.clone())
        .unwrap_or_else(|| Arc::new(CefEmbeddedPageConfig::default()))
}

pub fn url_has_embedded_scheme(url: &str, scheme_prefix: &str) -> bool {
    !scheme_prefix.is_empty() && url.starts_with(scheme_prefix)
}

pub fn embedded_page_host(url: &str, scheme_prefix: &str) -> Option<String> {
    if scheme_prefix.is_empty() {
        return None;
    }
    let rest = url.strip_prefix(scheme_prefix)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

pub fn url_is_trusted_embedded_page(
    url: &str,
    scheme_prefix: &str,
    hosts: &CefEmbeddedHosts,
) -> bool {
    match embedded_page_host(url, scheme_prefix) {
        Some(host) => hosts.entry_for_host(&host).is_some(),
        None => false,
    }
}

pub fn has_embedded_scheme(url: &str) -> bool {
    if raw_media_request(url).is_some() {
        return false;
    }
    let config: Arc<CefEmbeddedPageConfig> = resolved_cef_embedded_page_config();
    url_has_embedded_scheme(url, config.scheme_prefix())
        || config
            .scheme_route_for(url)
            .is_some_and(|route| route.trusted_ipc)
}

pub fn is_trusted_embedded_page(url: &str) -> bool {
    if raw_media_request(url).is_some() {
        return false;
    }
    let config: Arc<CefEmbeddedPageConfig> = resolved_cef_embedded_page_config();
    if config
        .scheme_route_for(url)
        .is_some_and(|route| route.trusted_ipc)
    {
        return true;
    }
    url_is_trusted_embedded_page(url, config.scheme_prefix(), &config.hosts)
}

pub fn is_bridge_allowed_origin(url: &str) -> bool {
    let config: Arc<CefEmbeddedPageConfig> = resolved_cef_embedded_page_config();
    config.is_bridge_allowed_origin(url)
}

pub fn ipc_allowed_browser(url: &str) -> bool {
    is_trusted_embedded_page(url) || is_bridge_allowed_origin(url)
}

pub fn embedded_page_host_of(url: &str) -> Option<String> {
    let config: Arc<CefEmbeddedPageConfig> = resolved_cef_embedded_page_config();
    if let Some(route) = config.scheme_route_for(url) {
        return Some(route.host.clone());
    }
    embedded_page_host(url, config.scheme_prefix())
}

pub fn cef_scheme_flags() -> u32 {
    CEF_SCHEME_OPTION_STANDARD as u32
        | CEF_SCHEME_OPTION_SECURE as u32
        | CEF_SCHEME_OPTION_LOCAL as u32
        | CEF_SCHEME_OPTION_CORS_ENABLED as u32
        | CEF_SCHEME_OPTION_FETCH_ENABLED as u32
}

const MAX_MEDIA_ALLOWLIST_PATHS: usize = 4096;

#[derive(Default)]
struct MediaAllowlistRegistry {
    owner_generation: u64,
    paths: HashSet<PathBuf>,
    order: VecDeque<PathBuf>,
}

impl MediaAllowlistRegistry {
    fn acquire(&mut self, generation: u64) {
        self.owner_generation = generation;
        self.paths.clear();
        self.order.clear();
    }

    fn replace_all(&mut self, paths: HashSet<PathBuf>) {
        self.paths.clear();
        self.order.clear();
        for path in paths {
            let canon = std::fs::canonicalize(&path).unwrap_or(path);
            if self.paths.insert(canon.clone()) {
                self.order.push_back(canon);
                if self.order.len() > MAX_MEDIA_ALLOWLIST_PATHS
                    && let Some(evicted) = self.order.pop_front()
                {
                    self.paths.remove(&evicted);
                }
            }
        }
    }

    fn replace_owned(&mut self, generation: u64, paths: HashSet<PathBuf>) -> bool {
        if self.owner_generation != generation {
            return false;
        }
        self.replace_all(paths);
        true
    }

    fn release(&mut self, generation: u64) {
        if self.owner_generation == generation {
            self.paths.clear();
            self.order.clear();
        }
    }

    fn contains(&self, path: &std::path::Path) -> bool {
        let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.paths.contains(&canon)
    }
}

static NEXT_MEDIA_ALLOWLIST_OWNER: AtomicU64 = AtomicU64::new(0);
static MEDIA_ALLOWLIST: std::sync::LazyLock<std::sync::RwLock<MediaAllowlistRegistry>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(MediaAllowlistRegistry::default()));

#[derive(Debug)]
pub struct MediaAllowlistLease {
    generation: u64,
}

impl MediaAllowlistLease {
    pub fn acquire() -> Self {
        let generation = NEXT_MEDIA_ALLOWLIST_OWNER.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut registry) = MEDIA_ALLOWLIST.write() {
            registry.acquire(generation);
        }
        Self { generation }
    }

    pub fn replace(&self, paths: HashSet<PathBuf>) -> bool {
        MEDIA_ALLOWLIST
            .write()
            .map(|mut registry| registry.replace_owned(self.generation, paths))
            .unwrap_or(false)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn clear(&self) {
        if let Ok(mut registry) = MEDIA_ALLOWLIST.write() {
            registry.release(self.generation);
        }
    }

    pub fn replace_current(paths: HashSet<PathBuf>) {
        set_media_allowlist(paths);
    }

    pub fn allows(path: &std::path::Path) -> bool {
        is_media_path_allowed(path)
    }
}

impl Drop for MediaAllowlistLease {
    fn drop(&mut self) {
        if let Ok(mut registry) = MEDIA_ALLOWLIST.write() {
            registry.release(self.generation);
        }
    }
}

pub fn set_media_allowlist(paths: HashSet<PathBuf>) {
    if let Ok(mut registry) = MEDIA_ALLOWLIST.write() {
        registry.replace_all(paths);
    }
}

pub fn is_media_path_allowed(path: &std::path::Path) -> bool {
    MEDIA_ALLOWLIST
        .read()
        .map(|registry| registry.contains(path))
        .unwrap_or(false)
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_path(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(a), Some(b)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push(a * 16 + b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// If `url` is a `file://` URL carrying the `vmux-raw=1` marker, return its
/// decoded absolute path. Otherwise `None` (normal document/asset navigation).
pub fn raw_media_request(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let (path_part, query) = rest.split_once('?')?;
    let query = query.split('#').next().unwrap_or(query);
    if !query.split('&').any(|kv| kv == "vmux-raw=1") {
        return None;
    }
    let path = PathBuf::from(percent_decode_path(path_part));
    path.is_absolute().then_some(path)
}

pub fn raw_media_mime(path: &std::path::Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" | "mov" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "opus" => "audio/ogg",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Resolved raw-media response: HTTP status, the bytes to stream (already sliced
/// to the requested range), the response headers, and the MIME type.
pub struct RawMediaResponse {
    pub status: u32,
    pub headers: Vec<(String, String)>,
    pub mime: String,
    /// File handle seeked to the response start, to be streamed on demand. `None`
    /// for error responses (404/416) and empty files.
    pub file: Option<std::fs::File>,
    /// Number of bytes to stream from `file`.
    pub len: usize,
}

fn cors_headers() -> Vec<(String, String)> {
    vec![
        ("Access-Control-Allow-Origin".to_string(), "*".to_string()),
        ("Access-Control-Allow-Methods".to_string(), "*".to_string()),
        ("Access-Control-Allow-Headers".to_string(), "*".to_string()),
    ]
}

fn deny(status: u32, mime: &str) -> RawMediaResponse {
    RawMediaResponse {
        status,
        headers: cors_headers(),
        mime: mime.to_string(),
        file: None,
        len: 0,
    }
}

/// Resolve an allowlisted media file and return a file handle for streaming its
/// full contents as a single `200` response (read lazily, so memory stays bounded).
///
/// The path is canonicalized once and used for both the allowlist check and the
/// open, so a symlink swap can't redirect to a non-allowlisted file. Returns 404
/// if the path is not allowlisted or unreadable.
///
/// Range serving is intentionally not advertised. Chromium's media pipeline does
/// not consume our `file://` scheme-handler `206`/`Content-Range` responses — it
/// loops re-requesting the trailing moov atom instead of playing — so a single
/// non-seekable `200` forces its sequential progressive-download path, which plays
/// even moov-at-end recordings. (Range support can return once media is served
/// same-origin over the `vmux://` scheme.)
pub fn build_raw_media_response(
    path: &std::path::Path,
    _range: &Option<(usize, Option<usize>)>,
) -> RawMediaResponse {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path = canonical.as_path();

    if !is_media_path_allowed(path) {
        return deny(404, "text/plain");
    }
    let mime = raw_media_mime(path).to_string();
    let (file, total) =
        match std::fs::File::open(path).and_then(|f| Ok((f.metadata()?.len() as usize, f))) {
            Ok((len, f)) => (f, len),
            Err(_) => return deny(404, "text/plain"),
        };

    let mut headers = cors_headers();
    headers.push((
        "Content-Security-Policy".to_string(),
        "default-src 'none'; sandbox".to_string(),
    ));
    headers.push(("X-Content-Type-Options".to_string(), "nosniff".to_string()));
    RawMediaResponse {
        status: 200,
        headers,
        mime,
        file: Some(file),
        len: total,
    }
}

#[cfg(test)]
mod media_raw_tests {
    use super::*;

    #[test]
    fn raw_marker_detected_and_decoded() {
        assert_eq!(
            raw_media_request("file:///a/b/Screenshot%20x.png?vmux-raw=1"),
            Some(PathBuf::from("/a/b/Screenshot x.png"))
        );
        assert_eq!(
            raw_media_request("file:///a/b/c.mp4?foo=1&vmux-raw=1"),
            Some(PathBuf::from("/a/b/c.mp4"))
        );
    }

    #[test]
    fn non_raw_returns_none() {
        assert_eq!(raw_media_request("file:///a/b/c.png"), None);
        assert_eq!(raw_media_request("file:///a/b/c.png?other=1"), None);
        assert_eq!(
            raw_media_request("vmux://files/index.html?vmux-raw=1"),
            None
        );
    }

    #[test]
    fn mime_lookup() {
        assert_eq!(raw_media_mime(std::path::Path::new("a.mp4")), "video/mp4");
        assert_eq!(raw_media_mime(std::path::Path::new("a.png")), "image/png");
        assert_eq!(
            raw_media_mime(std::path::Path::new("a.bin")),
            "application/octet-stream"
        );
    }
}

#[cfg(test)]
mod raw_response_tests {
    use super::*;
    use std::collections::HashSet;

    // These tests mutate the process-global allowlist; serialize them.
    static ALLOWLIST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn denied_when_not_allowlisted() {
        let _g = ALLOWLIST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_media_allowlist(HashSet::new());
        let r = build_raw_media_response(std::path::Path::new("/no/such/file.png"), &None);
        assert_eq!(r.status, 404);
        assert!(r.file.is_none());
    }

    #[test]
    fn serves_full_file_as_200() {
        let _g = ALLOWLIST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join("vmux_raw_test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("blob.bin");
        std::fs::write(&p, (0u8..100).collect::<Vec<u8>>()).unwrap();
        let canon = std::fs::canonicalize(&p).unwrap();

        let mut set = HashSet::new();
        set.insert(canon.clone());
        set_media_allowlist(set);

        let r = build_raw_media_response(&canon, &None);
        assert_eq!(r.status, 200);
        assert_eq!(r.len, 100);
        let mut buf = vec![0u8; r.len];
        std::io::Read::read_exact(&mut r.file.expect("file"), &mut buf).unwrap();
        assert_eq!(buf, (0u8..100).collect::<Vec<u8>>());
        assert!(!r.headers.iter().any(|(k, _)| k == "Content-Range"));

        set_media_allowlist(HashSet::new());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn media_allowlist_lease_rejects_stale_owners_and_revokes_on_drop() {
        let _guard = ALLOWLIST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("vmux_lease_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("sample.bin");
        std::fs::write(&file, b"ok").unwrap();
        let canon = std::fs::canonicalize(&file).unwrap();

        let owner_a = MediaAllowlistLease::acquire();
        let owner_b = MediaAllowlistLease::acquire();
        assert!(owner_b.generation() > owner_a.generation());
        assert!(!owner_a.replace(HashSet::from([canon.clone()])));
        assert!(!is_media_path_allowed(&canon));

        assert!(owner_b.replace(HashSet::from([canon.clone()])));
        assert!(is_media_path_allowed(&canon));

        drop(owner_a);
        assert!(is_media_path_allowed(&canon));

        drop(owner_b);
        assert!(!is_media_path_allowed(&canon));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

pub fn debug_chromium_libraries_path() -> PathBuf {
    debug_chromium_embedded_framework_dir_path().join("Libraries")
}

pub fn debug_chromium_embedded_framework_dir_path() -> PathBuf {
    home_dir()
        .unwrap()
        .join(".local")
        .join("share")
        .join("Chromium Embedded Framework.framework")
}

pub fn debug_render_process_path() -> PathBuf {
    debug_chromium_libraries_path().join("bevy_cef_debug_render_process")
}

/// Returns the path to the render process binary next to the current executable.
///
/// On Windows: `<exe_dir>/bevy_cef_render_process.exe`
/// On macOS (release): `<exe_dir>/bevy_cef_render_process`
pub fn render_process_path() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    #[cfg(target_os = "windows")]
    let binary_name = "bevy_cef_render_process.exe";
    #[cfg(not(target_os = "windows"))]
    let binary_name = "bevy_cef_render_process";
    let path = exe_dir.join(binary_name);
    if path.exists() { Some(path) } else { None }
}

pub trait IntoString {
    fn into_string(self) -> String;
}

impl IntoString for CefStringUserfreeUtf16 {
    fn into_string(self) -> String {
        let ptr: *mut _cef_string_utf16_t = self.into_raw();
        let out = CefStringUtf16::from(ptr).to_string();
        if !ptr.is_null() {
            unsafe {
                cef_dll_sys::cef_string_userfree_utf16_free(ptr);
            }
        }
        out
    }
}

const MAX_V8_JSON_DEPTH: usize = 32;

pub fn v8_value_to_json(v8: &cef::V8Value) -> Option<serde_json::Value> {
    v8_value_to_json_depth(v8, 0)
}

fn v8_value_to_json_depth(v8: &cef::V8Value, depth: usize) -> Option<serde_json::Value> {
    if depth >= MAX_V8_JSON_DEPTH {
        return Some(serde_json::Value::Null);
    }
    if v8.is_bool().is_positive() {
        Some(serde_json::Value::Bool(v8.bool_value().is_positive()))
    } else if v8.is_int().is_positive() {
        Some(serde_json::Value::Number(serde_json::Number::from(
            v8.int_value(),
        )))
    } else if v8.is_double().is_positive() {
        Some(
            serde_json::Number::from_f64(v8.double_value())
                .map(serde_json::Value::Number)
                .unwrap_or(serde_json::Value::Null),
        )
    } else if v8.is_string().is_positive() {
        Some(serde_json::Value::String(v8.string_value().into_string()))
    } else if v8.is_null().is_positive() || v8.is_undefined().is_positive() {
        Some(serde_json::Value::Null)
    } else if v8.is_array().is_positive() {
        let mut array = Vec::new();
        let mut keys = CefStringList::new();
        v8.keys(Some(&mut keys));
        for key in keys.into_iter() {
            if let Some(v) = v8.value_bykey(Some(&key.as_str().into()))
                && let Some(serialized) = v8_value_to_json_depth(&v, depth + 1)
            {
                array.push(serialized);
            }
        }
        Some(serde_json::Value::Array(array))
    } else if v8.is_object().is_positive() {
        let mut object = serde_json::Map::new();
        let mut keys = CefStringList::new();
        v8.keys(Some(&mut keys));
        for key in keys.into_iter() {
            if let Some(v) = v8.value_bykey(Some(&key.as_str().into()))
                && let Some(serialized) = v8_value_to_json_depth(&v, depth + 1)
            {
                object.insert(key, serialized);
            }
        }
        Some(serde_json::Value::Object(object))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowlisted_hosts() -> CefEmbeddedHosts {
        CefEmbeddedHosts(vec![
            CefEmbeddedHost {
                host: "history".to_string(),
                default_document: "index.html".to_string(),
            },
            CefEmbeddedHost {
                host: "terminal".to_string(),
                default_document: "index.html".to_string(),
            },
        ])
    }

    #[test]
    fn embedded_scheme_matches_only_exact_scheme_prefix() {
        assert!(url_has_embedded_scheme("vmux://history/", "vmux://"));
        assert!(url_has_embedded_scheme("vmux://anything/at/all", "vmux://"));
        assert!(!url_has_embedded_scheme("https://evil.com/", "vmux://"));
        assert!(!url_has_embedded_scheme("about:blank", "vmux://"));
        assert!(!url_has_embedded_scheme("vmux:evil", "vmux://"));
        assert!(!url_has_embedded_scheme("", "vmux://"));
    }

    #[test]
    fn embedded_scheme_rejects_empty_prefix() {
        assert!(!url_has_embedded_scheme("vmux://history/", ""));
        assert!(!url_has_embedded_scheme("anything", ""));
    }

    #[test]
    fn trusted_page_requires_scheme_and_allowlisted_host() {
        let hosts = allowlisted_hosts();
        assert!(url_is_trusted_embedded_page(
            "vmux://history/",
            "vmux://",
            &hosts
        ));
        assert!(url_is_trusted_embedded_page(
            "vmux://history/sub/path?x=1",
            "vmux://",
            &hosts
        ));
        assert!(url_is_trusted_embedded_page(
            "vmux://history?x=1",
            "vmux://",
            &hosts
        ));
        assert!(url_is_trusted_embedded_page(
            "vmux://terminal/",
            "vmux://",
            &hosts
        ));
    }

    #[test]
    fn trusted_page_rejects_unknown_host_and_untrusted_origins() {
        let hosts = allowlisted_hosts();
        assert!(!url_is_trusted_embedded_page(
            "vmux://unknown/",
            "vmux://",
            &hosts
        ));
        assert!(!url_is_trusted_embedded_page("vmux://", "vmux://", &hosts));
        assert!(!url_is_trusted_embedded_page(
            "vmux:evil",
            "vmux://",
            &hosts
        ));
        assert!(!url_is_trusted_embedded_page(
            "https://evil.com/",
            "vmux://",
            &hosts
        ));
        assert!(!url_is_trusted_embedded_page(
            "about:blank",
            "vmux://",
            &hosts
        ));
        assert!(!url_is_trusted_embedded_page("", "vmux://", &hosts));
        assert!(!url_is_trusted_embedded_page("vmux://history/", "", &hosts));
    }

    #[test]
    fn embedded_page_host_parses_host_segment() {
        assert_eq!(
            embedded_page_host("vmux://history/", "vmux://").as_deref(),
            Some("history")
        );
        assert_eq!(
            embedded_page_host("vmux://agent/vibe/setup", "vmux://").as_deref(),
            Some("agent")
        );
        assert_eq!(
            embedded_page_host("vmux://command-bar?x=1", "vmux://").as_deref(),
            Some("command-bar")
        );
        assert_eq!(embedded_page_host("vmux://", "vmux://"), None);
        assert_eq!(embedded_page_host("https://evil.com/", "vmux://"), None);
        assert_eq!(embedded_page_host("vmux://history/", ""), None);
    }

    #[test]
    fn default_config_authorizes_no_hardcoded_bridge_origins_or_product_schemes() {
        let config = CefEmbeddedPageConfig::default();
        assert!(!config.is_bridge_allowed_origin("https://chat.mistral.ai/"));
        assert!(!config.is_bridge_allowed_origin("https://chromewebstore.google.com/"));
        assert!(config.scheme_route_for("file:///tmp/a.rs").is_none());
        assert!(config.scheme_route_for("git://git/").is_none());
    }

    #[test]
    fn configured_bridge_origins_and_scheme_routes_govern_authorization() {
        let config = CefEmbeddedPageConfig::new("vmux", allowlisted_hosts())
            .with_bridge_origins(vec!["chat.mistral.ai".to_string()])
            .with_scheme_routes(vec![CefSchemeRoute {
                scheme: "file".to_string(),
                host: "files".to_string(),
                default_document: "files/index.html".to_string(),
                trusted_ipc: true,
                extension_free: true,
                register_handler: true,
                strip_self_host: false,
            }]);
        assert!(config.is_bridge_allowed_origin("https://chat.mistral.ai/chat"));
        assert!(!config.is_bridge_allowed_origin("http://chat.mistral.ai/chat"));
        assert!(!config.is_bridge_allowed_origin("https://evil.example/"));
        assert!(config.requires_extension_free_context("file:///tmp/demo.rs"));
        assert!(!config.requires_extension_free_context("https://example.com/"));
        assert_eq!(
            config
                .scheme_route_for("file:///tmp/demo.rs")
                .map(|r| r.host.as_str()),
            Some("files")
        );
    }

    #[test]
    fn raw_media_request_strips_fragment_before_checking_query_marker() {
        assert_eq!(
            raw_media_request("file:///tmp/doc.pdf?vmux-raw=1#page=2"),
            Some(PathBuf::from("/tmp/doc.pdf"))
        );
        assert_eq!(
            raw_media_request("file:///tmp/my%20file.rs?foo=bar&vmux-raw=1#L3"),
            Some(PathBuf::from("/tmp/my file.rs"))
        );
        assert_eq!(raw_media_request("file:///tmp/doc.pdf#vmux-raw=1"), None);
    }
}

pub fn json_to_v8(v: serde_json::Value) -> Option<cef::V8Value> {
    match v {
        serde_json::Value::Null => v8_value_create_null(),
        serde_json::Value::Bool(b) => v8_value_create_bool(b as _),
        serde_json::Value::Number(n) => {
            if let Some(int_val) = n.as_i64().and_then(|v| i32::try_from(v).ok()) {
                v8_value_create_int(int_val)
            } else {
                v8_value_create_double(n.as_f64()?)
            }
        }
        serde_json::Value::String(s) => v8_value_create_string(Some(&s.as_str().into())),
        serde_json::Value::Array(arr) => {
            let v8_array = v8_value_create_array(arr.len() as _)?;
            for (i, item) in arr.into_iter().enumerate() {
                v8_array.set_value_byindex(i as _, json_to_v8(item).as_mut());
            }
            Some(v8_array)
        }
        serde_json::Value::Object(obj) => {
            let v8_object = v8_value_create_object(
                Some(&mut V8DefaultAccessorBuilder::build()),
                Some(&mut V8DefaultInterceptorBuilder::build()),
            )?;
            for (key, value) in obj {
                v8_object.set_value_bykey(
                    Some(&key.as_str().into()),
                    json_to_v8(value).as_mut(),
                    V8Propertyattribute::default(),
                );
            }
            Some(v8_object)
        }
    }
}
