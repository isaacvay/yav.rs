//! Application builder and HTTP server configuration.
//!
//! Provides the primary [`YavApp`] struct for defining routes, configuring
//! static asset directories, applying middleware, and launching the Axum server.

use crate::middleware::{etag_middleware, request_logger_middleware, security_headers_middleware};
use axum::{
    extract::Request,
    http::Method,
    response::{IntoResponse, Response},
    routing::{MethodFilter, MethodRouter},
    Router,
};
use std::{collections::BTreeMap, future::Future, path::PathBuf, pin::Pin, sync::Arc};
use yav_build::manifest::PackageYav;

/// Percent-decode a route path. Returns `None` on a malformed escape.
fn percent_decode_path(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Windows reserved device names that must never be used as a path component.
const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Build a filesystem directory for a static route, guaranteed to stay inside
/// `out_path`.
///
/// Unlike the old `replace("..", "")` approach this rejects (rather than
/// rewrites) traversal attempts, decodes percent-escapes before validating,
/// handles Windows backslashes and drive-letter prefixes, and filters
/// characters/reserved names that are invalid in Windows filenames.
fn safe_static_output_dir(out_path: &std::path::Path, uri_path: &str) -> Option<PathBuf> {
    let decoded = percent_decode_path(uri_path)?;
    let mut target = out_path.to_path_buf();

    for raw in decoded.split(['/', '\\']) {
        if raw.is_empty() || raw == "." {
            continue;
        }
        // `..` after decoding is a traversal attempt — reject the whole route.
        if raw == ".." {
            return None;
        }
        // Drive letters, NUL and control characters are never valid here.
        if raw.contains(':') || raw.contains('\0') || raw.chars().any(char::is_control) {
            return None;
        }
        let safe: String = raw
            .chars()
            .map(|c| match c {
                '<' | '>' | '"' | '|' | '?' | '*' => '_',
                _ => c,
            })
            .collect();
        // Windows silently strips trailing dots/spaces and treats some names as devices.
        let trimmed = safe.trim_end_matches(['.', ' ']);
        if trimmed.is_empty()
            || WINDOWS_RESERVED_NAMES.contains(&trimmed.to_ascii_lowercase().as_str())
        {
            return None;
        }
        target.push(trimmed);
    }

    if !target.starts_with(out_path) {
        return None;
    }
    Some(target)
}

fn sanitize_single_segment(raw: &str) -> Option<String> {
    if raw.is_empty() || raw == "." || raw == ".." || raw.contains(':') || raw.contains('\0') {
        return None;
    }
    if raw.chars().any(char::is_control) {
        return None;
    }
    let safe: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | '"' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect();
    let trimmed = safe.trim_end_matches(['.', ' ']);
    if trimmed.is_empty() || WINDOWS_RESERVED_NAMES.contains(&trimmed.to_ascii_lowercase().as_str())
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn substitute_route_params(pattern: &str, params: &StaticParamsMap) -> String {
    let mut out = String::new();
    for seg in pattern.trim_start_matches('/').split('/') {
        if seg.is_empty() {
            continue;
        }
        out.push('/');
        if let Some(name) = seg
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .map(|s| s.trim_start_matches('*'))
        {
            let val = params.get(name).map(|s| s.as_str()).unwrap_or(name);
            out.push_str(val.trim_matches('/'));
        } else if let Some(name) = seg.strip_prefix(':').or_else(|| seg.strip_prefix('*')) {
            let val = params.get(name).map(|s| s.as_str()).unwrap_or(name);
            out.push_str(val.trim_matches('/'));
        } else {
            out.push_str(seg);
        }
    }
    if out.is_empty() {
        "/".to_string()
    } else {
        out
    }
}

fn resolve_html_export_target(
    out_path: &std::path::Path,
    uri_path: &str,
    mode: TrailingSlashMode,
) -> Option<PathBuf> {
    if uri_path == "/" || uri_path.is_empty() {
        return Some(out_path.join("index.html"));
    }
    match mode {
        TrailingSlashMode::Directory => {
            safe_static_output_dir(out_path, uri_path).map(|d| d.join("index.html"))
        }
        TrailingSlashMode::File => {
            let decoded = percent_decode_path(uri_path)?;
            let segments: Vec<&str> = decoded
                .split(['/', '\\'])
                .filter(|s| !s.is_empty() && *s != ".")
                .collect();
            let (last, parents) = segments.split_last()?;
            let mut dir = out_path.to_path_buf();
            for p in parents {
                if *p == ".." {
                    return None;
                }
                dir.push(sanitize_single_segment(p)?);
            }
            if *last == ".." {
                return None;
            }
            let safe_last = sanitize_single_segment(last)?;
            let file_name = if safe_last.ends_with(".html") {
                safe_last
            } else {
                format!("{safe_last}.html")
            };
            let target = dir.join(file_name);
            if !target.starts_with(out_path) {
                return None;
            }
            Some(target)
        }
    }
}

/// Request extension inserter hook shared between `into_router()` and `export_static`.
pub type ExtensionInserter = Arc<dyn Fn(&mut axum::http::Extensions) + Send + Sync>;

/// Static path parameter sets returned by `.static_paths(...)` for dynamic SSG routes.
pub type StaticParamsMap = std::collections::HashMap<String, String>;

/// Asynchronous factory yielding dynamic route parameter combinations for SSG export.
pub type StaticPathsProvider =
    Arc<dyn Fn() -> BoxFuture<'static, Vec<StaticParamsMap>> + Send + Sync>;

/// Helper to construct a single route parameter map cleanly (e.g. `static_param("slug", "hello")`).
#[must_use]
pub fn static_param(key: impl Into<String>, value: impl Into<String>) -> StaticParamsMap {
    let mut map = std::collections::HashMap::new();
    map.insert(key.into(), value.into());
    map
}

/// URL file layout produced by [`YavApp::export_static_with_options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum TrailingSlashMode {
    /// Emit `/about` -> `dist/about/index.html` (default for Netlify, Cloudflare Pages, GitHub Pages, Vercel).
    #[default]
    Directory,
    /// Emit `/about` -> `dist/about.html` (flat file layout for S3 / Nginx without directory rewrites).
    File,
}

/// Configuration for [`YavApp::export_static_with_options`].
#[derive(Debug, Clone)]
pub struct ExportOptions {
    /// Canonical production base URL (e.g. `"https://yav.rs"` or `"https://user.github.io/repo"`).
    pub base_url: String,
    /// Minify exported HTML documents via `yav_build::minify_html` (default: `true`).
    pub minify: bool,
    /// Output path layout (`Directory` vs `File`).
    pub trailing_slash: TrailingSlashMode,
    /// Maximum concurrent route renders during export (default: `8`).
    pub concurrency: usize,
    /// Generate default `sitemap.xml` when the app has no custom `/sitemap.xml` handler (default: `true`).
    pub generate_sitemap: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self::new("https://example.com")
    }
}

impl ExportOptions {
    /// Create export options targeting `base_url` with production defaults.
    #[must_use]
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            minify: true,
            trailing_slash: TrailingSlashMode::Directory,
            concurrency: 8,
            generate_sitemap: true,
        }
    }
}

/// Structured summary of an SSG run returned by [`YavApp::export_static_with_options`].
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ExportReport {
    /// Total concrete HTML/asset routes successfully written.
    pub exported_count: usize,
    /// List of exported route URI paths (e.g. `"/"`, `"/about"`, `"/blog/intro"`).
    pub exported_routes: Vec<String>,
    /// Routes skipped during export along with human-readable reasons.
    pub skipped_routes: Vec<(String, String)>,
    /// Dynamic routes expanded via `.static_paths(...)`.
    pub expanded_dynamic_routes: Vec<String>,
    /// Whether `404.html` was generated.
    pub wrote_404: bool,
    /// Whether a custom `/sitemap.xml` route handler generated `sitemap.xml`.
    pub custom_sitemap_written: bool,
    /// Whether `sitemap.xml` exists in output.
    pub wrote_sitemap: bool,
    /// Whether a custom `/robots.txt` route handler generated `robots.txt`.
    pub custom_robots_written: bool,
    /// Non-fatal warnings encountered during export.
    pub warnings: Vec<String>,
}

/// A pinned, boxed future yielding a [`Response`].
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A boxed, thread-safe asynchronous HTTP handler function.
#[derive(Clone)]
pub struct BoxedHandler(Arc<dyn Fn(Request) -> BoxFuture<'static, Response> + Send + Sync>);

impl BoxedHandler {
    /// Create a new boxed handler from an async function or closure taking [`Request`] and returning an [`IntoResponse`].
    pub fn new<F, Fut, R>(f: F) -> Self
    where
        F: Fn(Request) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
    {
        BoxedHandler(Arc::new(move |req| {
            let mut ctx_map = crate::action::RouteContext::from_request(&req).ssr_context_map();
            if let Some(chain) = req.extensions().get::<yav_core::SsrLayoutChain>() {
                ctx_map.insert(chain.clone());
            }
            let fut = yav_core::with_context_map(ctx_map.clone(), || f(req));
            Box::pin(async move {
                yav_core::with_context_map_async(ctx_map, fut)
                    .await
                    .into_response()
            })
        }))
    }

    /// Create a handler from a function taking no arguments.
    pub fn from_zero_arg<F, Fut, R>(f: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
    {
        BoxedHandler(Arc::new(move |req| {
            let mut ctx_map = crate::action::RouteContext::from_request(&req).ssr_context_map();
            if let Some(chain) = req.extensions().get::<yav_core::SsrLayoutChain>() {
                ctx_map.insert(chain.clone());
            }
            let fut = yav_core::with_context_map(ctx_map.clone(), &f);
            Box::pin(async move {
                yav_core::with_context_map_async(ctx_map, fut)
                    .await
                    .into_response()
            })
        }))
    }

    /// Create a handler from an async function or closure taking [`RouteContext`](crate::action::RouteContext).
    pub fn from_ctx<F, Fut, R>(f: F) -> Self
    where
        F: Fn(crate::action::RouteContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
    {
        BoxedHandler(Arc::new(move |req| {
            let ctx = crate::action::RouteContext::from_request(&req);
            let mut ctx_map = ctx.ssr_context_map();
            if let Some(chain) = req.extensions().get::<yav_core::SsrLayoutChain>() {
                ctx_map.insert(chain.clone());
            }
            let fut = yav_core::with_context_map(ctx_map.clone(), || f(ctx));
            Box::pin(async move {
                yav_core::with_context_map_async(ctx_map, fut)
                    .await
                    .into_response()
            })
        }))
    }

    /// Wrap this handler with an SSR layout transformation chain.
    pub fn with_layout<L>(self, layout_fn: L) -> Self
    where
        L: Fn(yav_core::Node) -> yav_core::Node + Send + Sync + 'static,
    {
        let inner = self.0;
        let chain = yav_core::SsrLayoutChain(Arc::new(layout_fn));
        BoxedHandler(Arc::new(move |mut req| {
            req.extensions_mut().insert(chain.clone());
            let mut ctx_map = crate::action::RouteContext::from_request(&req).ssr_context_map();
            ctx_map.insert(chain.clone());
            let fut = yav_core::with_context_map(ctx_map.clone(), || inner(req));
            Box::pin(async move { yav_core::with_context_map_async(ctx_map, fut).await })
        }))
    }

    /// Create a handler from an async function accepting 1 Axum extractor (`Path<T>`, `Query<T>`, `Session`, `RouteContext`, `FormData`, etc.).
    pub fn from_extractor1<F, Fut, R, T1, M1>(f: F) -> Self
    where
        F: Fn(T1) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
        T1: axum::extract::FromRequest<(), M1> + Send + 'static,
        M1: 'static,
    {
        BoxedHandler(Arc::new(move |req| {
            let f = f.clone();
            let mut ctx_map = crate::action::RouteContext::from_request(&req).ssr_context_map();
            if let Some(chain) = req.extensions().get::<yav_core::SsrLayoutChain>() {
                ctx_map.insert(chain.clone());
            }
            Box::pin(async move {
                let t1 = match T1::from_request(req, &()).await {
                    Ok(v) => v,
                    Err(rej) => return rej.into_response(),
                };
                let fut = yav_core::with_context_map(ctx_map.clone(), || f(t1));
                yav_core::with_context_map_async(ctx_map, fut)
                    .await
                    .into_response()
            })
        }))
    }

    /// Create a handler from an async function accepting 2 Axum extractors (`T1` from request parts, `T2` from request).
    pub fn from_extractor2<F, Fut, R, T1, T2, M2>(f: F) -> Self
    where
        F: Fn(T1, T2) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
        T1: axum::extract::FromRequestParts<()> + Send + 'static,
        T2: axum::extract::FromRequest<(), M2> + Send + 'static,
        M2: 'static,
    {
        BoxedHandler(Arc::new(move |req| {
            let f = f.clone();
            let mut ctx_map = crate::action::RouteContext::from_request(&req).ssr_context_map();
            if let Some(chain) = req.extensions().get::<yav_core::SsrLayoutChain>() {
                ctx_map.insert(chain.clone());
            }
            Box::pin(async move {
                let (mut parts, body) = req.into_parts();
                let t1 = match T1::from_request_parts(&mut parts, &()).await {
                    Ok(v) => v,
                    Err(rej) => return rej.into_response(),
                };
                let req = Request::from_parts(parts, body);
                let t2 = match T2::from_request(req, &()).await {
                    Ok(v) => v,
                    Err(rej) => return rej.into_response(),
                };
                let fut = yav_core::with_context_map(ctx_map.clone(), || f(t1, t2));
                yav_core::with_context_map_async(ctx_map, fut)
                    .await
                    .into_response()
            })
        }))
    }

    /// Wrap this handler with a scoped route/directory middleware (`_middleware.rs`).
    pub fn with_middleware<M, Fut>(self, mw: M) -> Self
    where
        M: Fn(Request, BoxedHandler) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Response> + Send + 'static,
    {
        let next = self.clone();
        BoxedHandler(Arc::new(move |req| {
            let mw = mw.clone();
            let next = next.clone();
            Box::pin(async move { mw(req, next).await })
        }))
    }

    /// Wrap this handler with a scoped route/directory error boundary (`error.rs`).
    /// If the downstream handler responds with an HTTP 5xx server error status,
    /// renders the error boundary response instead.
    pub fn with_error_boundary<E, R>(self, boundary: E) -> Self
    where
        E: Fn(axum::http::StatusCode) -> R + Clone + Send + Sync + 'static,
        R: IntoResponse + 'static,
    {
        let next = self.clone();
        BoxedHandler(Arc::new(move |req| {
            let boundary = boundary.clone();
            let next = next.clone();
            Box::pin(async move {
                let resp = next.call(req).await;
                if resp.status().is_server_error() {
                    let status = resp.status();
                    let mut err_resp = boundary(status).into_response();
                    if err_resp.status().is_success() {
                        *err_resp.status_mut() = status;
                    }
                    err_resp
                } else {
                    resp
                }
            })
        }))
    }

    /// Wrap a `GET` handler with an instant streaming fallback (`loading.rs` / `loading.yav`).
    ///
    /// Flushes `loading_fn()` immediately inside `<div id="yav-loading-root">` while
    /// resolving `self` asynchronously, then swaps the placeholder via [`StreamingHtml`](crate::streaming::StreamingHtml).
    pub fn with_streaming_loading<L>(self, loading_fn: L) -> Self
    where
        L: Fn() -> yav_core::Node + Clone + Send + Sync + 'static,
    {
        let next = self.clone();
        BoxedHandler(Arc::new(move |req| {
            let loading_fn = loading_fn.clone();
            let next = next.clone();
            Box::pin(async move {
                if req.method() != Method::GET {
                    return next.call(req).await;
                }
                let loading_html = yav_core::render_to_string(&loading_fn());
                let initial_shell = format!(
                    "<!DOCTYPE html><html><body><div id=\"yav-loading-root\">{loading_html}</div>"
                );
                let (tx, rx) = tokio::sync::mpsc::channel(1);
                tokio::spawn(async move {
                    let resp = next.call(req).await;
                    let resolved_html =
                        match axum::body::to_bytes(resp.into_body(), 8 * 1024 * 1024).await {
                            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                            Err(_) => String::new(),
                        };
                    let swap_chunk = crate::streaming::StreamingHtml::swap_placeholder(
                        "yav-loading-root",
                        &resolved_html,
                    );
                    let _ = tx.send(swap_chunk).await;
                });
                crate::streaming::StreamingHtml::new(initial_shell, rx, "</body></html>")
                    .into_response()
            })
        }))
    }

    /// Execute the handler for an incoming request.
    pub async fn call(&self, req: Request) -> Response {
        (self.0)(req).await
    }
}

impl std::fmt::Debug for BoxedHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoxedHandler").finish()
    }
}

/// Marker type for [`IntoBoxedHandler`] implementations taking a [`Request`].
pub struct RequestHandlerMarker;

/// Marker type for [`IntoBoxedHandler`] implementations taking zero arguments.
pub struct ZeroArgHandlerMarker;

/// Trait for types convertible into a [`BoxedHandler`].
pub trait IntoBoxedHandler<M = RequestHandlerMarker>: Send + Sync + 'static {
    /// Convert `self` into a [`BoxedHandler`].
    fn into_boxed_handler(self) -> BoxedHandler;
}

impl IntoBoxedHandler<RequestHandlerMarker> for BoxedHandler {
    fn into_boxed_handler(self) -> BoxedHandler {
        self
    }
}

impl<F, Fut, R> IntoBoxedHandler<RequestHandlerMarker> for F
where
    F: Fn(Request) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: IntoResponse + 'static,
{
    fn into_boxed_handler(self) -> BoxedHandler {
        BoxedHandler::new(self)
    }
}

impl<F, Fut, R> IntoBoxedHandler<ZeroArgHandlerMarker> for F
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: IntoResponse + 'static,
{
    fn into_boxed_handler(self) -> BoxedHandler {
        BoxedHandler::from_zero_arg(self)
    }
}

/// Represents a route definition within the application.
pub struct AppRoute {
    /// The URL pattern for this route (e.g., `"/users"` or `"/users/{id}"`).
    pub path: String,
    /// The HTTP method for this route (e.g., `GET`, `POST`).
    pub method: Method,
    /// The boxed handler responsible for processing requests to this route.
    pub handler: BoxedHandler,
}

impl AppRoute {
    /// Create a new application route, automatically normalizing `:param` and `*wildcard` to Axum syntax.
    pub fn new<M>(
        path: impl Into<String>,
        method: Method,
        handler: impl IntoBoxedHandler<M>,
    ) -> Self {
        let raw_path: String = path.into();
        let normalized = yav_router::route::to_axum_pattern(&raw_path);
        Self {
            path: normalized,
            method,
            handler: handler.into_boxed_handler(),
        }
    }
}

impl std::fmt::Debug for AppRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppRoute")
            .field("path", &self.path)
            .field("method", &self.method)
            .finish()
    }
}

/// The core application builder and server for the Yav web framework.
///
/// Follows the builder pattern to configure routes, static file serving,
/// host, and port settings.
///
/// # Examples
/// ```rust,no_run
/// use yav_server::{YavApp, html_response, StatusCode};
///
/// let app = YavApp::new()
///     .port(3000)
///     .static_dir("public")
///     .get("/", |_req| async {
///         html_response(StatusCode::OK, "<h1>Hello, Yav!</h1>")
///     });
///
/// let router = app.into_router();
/// ```
pub struct YavApp {
    /// Registered application routes.
    pub routes: Vec<AppRoute>,
    /// Optional directory path from which static files are served at `/public`.
    pub static_dir: Option<PathBuf>,
    /// Port number the HTTP server will bind to.
    pub port: u16,
    /// Host IP address or hostname the server will bind to.
    pub host: String,
    /// Whether automatic HTTP ETag and 304 Not Modified caching is enabled.
    pub etag: bool,
    /// Whether CORS is enabled.
    pub cors: bool,
    /// Optional explicit list of allowed CORS origins (e.g. `["https://example.com"]`).
    pub cors_origins: Vec<String>,
    /// Session signing secret key.
    pub session_secret: Option<crate::session::SessionSecret>,
    /// Session cookie and lifecycle configuration.
    pub session_config: crate::session::SessionConfig,
    /// Optional rate limiter configuration.
    pub rate_limiter: Option<crate::rate_limit::RateLimiter>,
    /// Server metrics collector.
    pub metrics: crate::health::ServerMetrics,
    /// Discovered file-system routes.
    pub fs_router: Option<yav_router::fs_router::FileSystemRouter>,
    /// Custom state and layer transformers.
    pub extensions: Vec<Arc<dyn Fn(Router) -> Router + Send + Sync>>,
    /// Request extension inserters so `export_static` injects `.state(T)` / `.extension(T)` identically to `into_router()`.
    pub extension_inserters: Vec<ExtensionInserter>,
    /// Internationalization dictionary catalog.
    pub i18n: Option<Arc<yav_core::I18n>>,
    /// Custom 404 Not Found fallback handler.
    pub not_found_handler: Option<BoxedHandler>,
    /// Whether HTTP response compression (gzip, brotli) is enabled.
    pub compression: bool,
    /// Shared SSR state context map populated by `.state(T)` and accessible via `use_state::<T>()`.
    pub state_context: yav_core::ContextMap,
    /// In-memory SSR & ISR response cache.
    pub ssr_cache: crate::cache::SsrCache,
    /// CSRF protection policy. **Enabled by default** since v0.1.5; disable it
    /// explicitly with [`CsrfConfig::disabled`](crate::middleware::CsrfConfig::disabled)
    /// via [`YavApp::csrf_protection`].
    pub csrf: crate::middleware::CsrfConfig,
    /// Whether to install the automatic per-request OpenTelemetry span layer.
    /// Off by default; enable with [`YavApp::otel`].
    pub otel: bool,
    /// Optional plug-and-play authentication middleware configuration.
    pub auth_config: Option<crate::auth::AuthConfig>,
    /// Registered framework plugins.
    pub plugins: crate::plugin::PluginRegistry,
    /// Optional site-wide SEO policy ([`crate::seo::SiteSeo`]).
    pub site_seo: Option<crate::seo::SiteSeo>,
    /// Registered dynamic route parameter providers for static export (`.static_paths(...)`).
    pub static_paths: BTreeMap<String, StaticPathsProvider>,
}

impl Default for YavApp {
    fn default() -> Self {
        Self::new()
    }
}

impl YavApp {
    /// Create a new `YavApp` instance.
    ///
    /// Automatically loads `package.yavml` (or `yav.toml`) from the current directory if it exists,
    /// respecting environment overrides (`PORT`, `HOST`, `SESSION_SECRET`).
    /// Automatically defaults `static_dir` to `manifest.build.public_dir` (e.g. `"public"`) if that
    /// directory exists on disk.
    /// Falls back to default settings (host: `127.0.0.1`, port: `3000`) if
    /// no config file is found.
    /// Create a new `YavApp` instance, returning an explicit error instead of panicking
    /// if `package.yavml` / `yav.toml` exists on disk and fails to parse.
    pub fn try_new() -> Result<Self, String> {
        let manifest = match PackageYav::discover() {
            Ok(m) => m,
            Err(e) => {
                let path_yavml = std::path::Path::new("package.yavml");
                let path_yav = std::path::Path::new("package.yav");
                let path_toml = std::path::Path::new("yav.toml");
                if !path_yavml.exists() && !path_yav.exists() && !path_toml.exists() {
                    PackageYav::default()
                } else {
                    return Err(format!(
                        "Failed to initialize YavApp: error in package.yavml: {e}"
                    ));
                }
            }
        };

        let port = std::env::var("PORT")
            .ok()
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(manifest.server.port);

        let host = std::env::var("HOST").unwrap_or(manifest.server.host);

        let cors = manifest.server.cors;

        let session_secret = std::env::var("SESSION_SECRET")
            .or_else(|_| std::env::var("YAV_SECRET"))
            .ok()
            .filter(|s| !s.is_empty())
            .map(crate::session::SessionSecret::new);

        let default_public = std::path::Path::new(&manifest.build.public_dir);
        let static_dir = if default_public.is_dir() {
            Some(default_public.to_path_buf())
        } else {
            None
        };

        Ok(Self {
            routes: Vec::new(),
            static_dir,
            port,
            host,
            etag: true,
            cors,
            cors_origins: Vec::new(),
            session_secret,
            session_config: crate::session::SessionConfig::default(),
            rate_limiter: None,
            metrics: crate::health::ServerMetrics::new(),
            fs_router: None,
            extensions: Vec::new(),
            extension_inserters: Vec::new(),
            i18n: None,
            not_found_handler: None,
            compression: manifest.server.compression,
            state_context: yav_core::ContextMap::new(),
            ssr_cache: crate::cache::SsrCache::new(),
            csrf: crate::middleware::CsrfConfig::default(),
            otel: false,
            auth_config: None,
            plugins: crate::plugin::PluginRegistry::new(),
            site_seo: None,
            static_paths: BTreeMap::new(),
        })
    }

    #[must_use]
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|e| {
            eprintln!("\n\x1b[1;31m❌ [YavApp] Fatal configuration error:\x1b[0m\n  {e}\n");
            panic!("{e}");
        })
    }

    /// Configure application-wide SEO defaults (`canonical`, OpenGraph, Twitter Cards, Schema.org, verification).
    #[must_use]
    pub fn seo(mut self, seo: crate::seo::SiteSeo) -> Self {
        self.site_seo = Some(seo.clone());
        self.state(seo)
    }

    /// Register dynamic route parameter combinations for static export (`yav export` / `export_static`).
    ///
    /// For example, `.static_paths("/blog/:slug", || async { vec![static_param("slug", "hello-rust")] })`
    /// expands `/blog/{slug}` into `/blog/hello-rust/index.html` and includes it in `sitemap.xml`.
    #[must_use]
    pub fn static_paths<F, Fut>(mut self, pattern: impl Into<String>, provider: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Vec<StaticParamsMap>> + Send + 'static,
    {
        let normalized = yav_router::route::to_axum_pattern(&pattern.into());
        let boxed: StaticPathsProvider = Arc::new(move || Box::pin(provider()));
        self.static_paths.insert(normalized, boxed);
        self
    }

    /// Enable CSRF protection for state-changing requests.
    ///
    /// Once enabled, every POST/PUT/PATCH/DELETE must carry the session's CSRF
    /// token either in the `x-csrf-token` header or in the `_csrf` form field.
    /// Render the token into forms with
    /// [`crate::forms::CsrfToken::from_session`] / `hidden_input()`.
    /// Use [`crate::middleware::CsrfConfig::exempt`] for webhook endpoints.
    #[must_use]
    pub fn csrf_protection(mut self, config: crate::middleware::CsrfConfig) -> Self {
        self.csrf = config;
        self
    }

    /// Set whether automatic HTTP response compression (gzip, brotli) is enabled.
    #[must_use]
    pub fn compression(mut self, enabled: bool) -> Self {
        self.compression = enabled;
        self
    }

    /// Set whether automatic ETag generation and 304 Not Modified caching is enabled.
    #[must_use]
    pub fn etag(mut self, enabled: bool) -> Self {
        self.etag = enabled;
        self
    }

    /// Enable or disable CORS headers.
    #[must_use]
    pub fn cors(mut self, enabled: bool) -> Self {
        self.cors = enabled;
        self
    }

    /// Enable CORS and restrict allowed origins to an explicit allowlist (e.g. `["https://app.example.com"]`).
    #[must_use]
    pub fn cors_origins(mut self, origins: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.cors = true;
        self.cors_origins = origins.into_iter().map(Into::into).collect();
        self
    }

    /// Set custom session signing secret key.
    #[must_use]
    pub fn session_secret(mut self, secret: impl Into<Vec<u8>>) -> Self {
        self.session_secret = Some(crate::session::SessionSecret::new(secret));
        self
    }

    /// Configure session settings (cookie name, TTL, path, SameSite, etc.).
    #[must_use]
    pub fn session(mut self, config: crate::session::SessionConfig) -> Self {
        self.session_config = config;
        self
    }

    /// Set the port number.
    #[must_use]
    pub fn port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    /// Set the host address.
    #[must_use]
    pub fn host(mut self, host: impl Into<String>) -> Self {
        self.host = host.into();
        self
    }

    /// Configure the directory to serve static files from at `/public`.
    #[must_use]
    pub fn static_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.static_dir = Some(dir.into());
        self
    }

    /// Configure in-memory sliding window rate limiting.
    #[must_use]
    pub fn rate_limit(mut self, config: crate::rate_limit::RateLimitConfig) -> Self {
        self.rate_limiter = Some(crate::rate_limit::RateLimiter::new(config));
        self
    }

    /// Attach an existing [`RateLimiter`](crate::rate_limit::RateLimiter) instance.
    #[must_use]
    pub fn rate_limiter(mut self, limiter: crate::rate_limit::RateLimiter) -> Self {
        self.rate_limiter = Some(limiter);
        self
    }

    /// Provide a custom [`ServerMetrics`](crate::health::ServerMetrics) telemetry tracker.
    #[must_use]
    pub fn metrics(mut self, metrics: crate::health::ServerMetrics) -> Self {
        self.metrics = metrics;
        self
    }

    /// Install automatic OpenTelemetry instrumentation for every HTTP request.
    ///
    /// When enabled, [`crate::otel::otel_tracing_middleware`] is layered onto the
    /// router. It reads or creates a W3C `traceparent`, echoes it on the
    /// response, and records exactly one `SERVER` span per request in
    /// [`crate::otel::global_tracer()`] with method, path, status and duration.
    /// This is per-request HTTP instrumentation only: database calls, AI helpers
    /// and outbound HTTP requests still need explicit spans, and exporting
    /// remains a manual `export_otlp_http` / `export_prometheus` call.
    ///
    /// Off by default so existing applications keep their exact header set.
    #[must_use]
    pub fn otel(mut self, enabled: bool) -> Self {
        self.otel = enabled;
        self
    }

    /// Register shared application state or database pool accessible to all handlers via `axum::extract::Extension<T>`
    /// as well as inside any SSR component via [`yav_core::use_state`] / [`yav_core::use_context`].
    #[must_use]
    pub fn state<T: Clone + Send + Sync + 'static>(mut self, state: T) -> Self {
        self.state_context.insert(state.clone());
        let ext_state = state.clone();
        self.extension_inserters.push(Arc::new(move |ext| {
            ext.insert(ext_state.clone());
        }));
        self.extensions.push(Arc::new(move |router| {
            router.layer(axum::Extension(state.clone()))
        }));
        self
    }

    /// Register a custom extension or service layer on the router.
    #[must_use]
    pub fn extension<T: Clone + Send + Sync + 'static>(self, ext: T) -> Self {
        self.state(ext)
    }

    /// Register a custom middleware function (e.g. `|req, next| async { next.run(req).await }`).
    #[must_use]
    pub fn middleware<F, Fut>(mut self, middleware_fn: F) -> Self
    where
        F: Fn(axum::extract::Request, axum::middleware::Next) -> Fut
            + Clone
            + Send
            + Sync
            + 'static,
        Fut: Future<Output = axum::response::Response> + Send + 'static,
    {
        self.extensions.push(Arc::new(move |router| {
            router.layer(axum::middleware::from_fn(middleware_fn.clone()))
        }));
        self
    }

    /// Configure custom HTTP security headers and Content-Security-Policy (CSP).
    #[must_use]
    pub fn security_headers(self, config: crate::middleware::SecurityHeadersConfig) -> Self {
        self.state(config)
    }

    /// Configure a custom 404 Not Found fallback handler.
    #[must_use]
    pub fn not_found_handler<M>(mut self, handler: impl IntoBoxedHandler<M>) -> Self {
        self.not_found_handler = Some(handler.into_boxed_handler());
        self
    }

    /// Configure a custom 404 Not Found fallback handler wrapped with an SSR layout hierarchy.
    #[must_use]
    pub fn not_found_handler_with_layout<M, L>(
        mut self,
        handler: impl IntoBoxedHandler<M>,
        layout_fn: L,
    ) -> Self
    where
        L: Fn(yav_core::Node) -> yav_core::Node + Send + Sync + 'static,
    {
        self.not_found_handler = Some(handler.into_boxed_handler().with_layout(layout_fn));
        self
    }

    /// Attach a [`FileSystemRouter`](yav_router::fs_router::FileSystemRouter) to the application for route reflection and discovery.
    #[must_use]
    pub fn with_fs_router(mut self, fs_router: yav_router::fs_router::FileSystemRouter) -> Self {
        self.fs_router = Some(fs_router);
        self
    }

    /// Attach an [`I18n`](yav_core::I18n) catalog for request locale resolution and translations.
    #[must_use]
    pub fn i18n(mut self, i18n: yav_core::I18n) -> Self {
        self.i18n = Some(Arc::new(i18n));
        self
    }

    /// Automatically discover routes from the file system (e.g. `"src/routes"`).
    pub fn discover_routes(
        mut self,
        routes_dir: impl AsRef<std::path::Path>,
    ) -> std::io::Result<Self> {
        let router = yav_router::fs_router::FileSystemRouter::scan_dir(routes_dir)?;
        self.fs_router = Some(router);
        Ok(self)
    }

    /// Get all discovered file-system routes if a FileSystemRouter is attached.
    pub fn discovered_routes(&self) -> Option<&[yav_router::fs_router::DiscoveredRoute]> {
        self.fs_router.as_ref().map(|r| r.routes())
    }

    /// Check if a path pattern is already registered in the application routes.
    pub fn has_route(&self, pattern: &str) -> bool {
        let normalized = yav_router::route::to_axum_pattern(pattern);
        self.routes
            .iter()
            .any(|r| r.path == normalized || r.path == pattern)
    }

    /// Register a scoped group of routes sharing a common URL path prefix and shared settings.
    ///
    /// # Example
    /// ```rust,no_run
    /// use yav_server::{YavApp, html_response, StatusCode};
    ///
    /// let app = YavApp::new()
    ///     .group("/admin", |admin| {
    ///         admin
    ///             .get("/", |_req| async { html_response(StatusCode::OK, "Admin Dashboard") })
    ///             .get("/users", |_req| async { html_response(StatusCode::OK, "User Management") })
    ///     });
    /// ```
    pub fn group<F>(mut self, prefix: impl AsRef<str>, configure: F) -> Self
    where
        F: FnOnce(YavApp) -> YavApp,
    {
        let raw_prefix = prefix.as_ref().trim_matches('/');
        let sub = YavApp {
            routes: Vec::new(),
            static_dir: None,
            port: self.port,
            host: self.host.clone(),
            etag: self.etag,
            cors: self.cors,
            cors_origins: self.cors_origins.clone(),
            session_secret: self.session_secret.clone(),
            session_config: self.session_config.clone(),
            rate_limiter: self.rate_limiter.clone(),
            metrics: self.metrics.clone(),
            fs_router: self.fs_router.clone(),
            extensions: Vec::new(),
            extension_inserters: Vec::new(),
            i18n: self.i18n.clone(),
            not_found_handler: self.not_found_handler.clone(),
            compression: self.compression,
            state_context: self.state_context.clone(),
            ssr_cache: self.ssr_cache.clone(),
            csrf: self.csrf.clone(),
            otel: self.otel,
            auth_config: None,
            plugins: crate::plugin::PluginRegistry::new(),
            site_seo: self.site_seo.clone(),
            static_paths: BTreeMap::new(),
        };
        let configured = configure(sub);
        let group_auth = configured.auth_config.map(Arc::new);
        let group_limiter = group_auth.as_ref().and_then(|cfg| {
            cfg.per_user_rate_limit
                .map(|limit| Arc::new(crate::auth::UserRateLimiter::new(limit)))
        });
        for mut r in configured.routes {
            let clean_path = r.path.trim_start_matches('/');
            r.path = if clean_path.is_empty() {
                format!("/{raw_prefix}")
            } else {
                format!("/{raw_prefix}/{clean_path}")
            };
            if let Some(ref auth_cfg) = group_auth {
                let auth_cfg = Arc::clone(auth_cfg);
                let user_limiter = group_limiter.clone();
                let inner_handler = r.handler;
                r.handler = BoxedHandler(Arc::new(move |mut req: Request| {
                    let auth_cfg = Arc::clone(&auth_cfg);
                    let user_limiter = user_limiter.clone();
                    let inner_handler = inner_handler.clone();
                    Box::pin(async move {
                        let path = req.uri().path().to_string();
                        if !auth_cfg.is_public_path(&path) {
                            let session_opt =
                                req.extensions().get::<crate::session::Session>().cloned();
                            match auth_cfg.extract_user(req.headers(), session_opt.as_ref()) {
                                Some(user) => {
                                    if let Some(ref limiter) = user_limiter {
                                        if !limiter.check_and_record(&user.id) {
                                            return axum::http::StatusCode::TOO_MANY_REQUESTS
                                                .into_response();
                                        }
                                    }
                                    req.extensions_mut().insert(user);
                                }
                                None => {
                                    return if let Some(ref login_url) = auth_cfg.login_redirect {
                                        axum::response::Redirect::to(login_url).into_response()
                                    } else {
                                        axum::http::StatusCode::UNAUTHORIZED.into_response()
                                    };
                                }
                            }
                        }
                        inner_handler.call(req).await
                    })
                }));
            }
            self.routes.push(r);
        }
        for (pat, provider) in configured.static_paths {
            let clean_pat = pat.trim_start_matches('/');
            let full_pat = if clean_pat.is_empty() {
                format!("/{raw_prefix}")
            } else {
                format!("/{raw_prefix}/{clean_pat}")
            };
            self.static_paths.insert(full_pat, provider);
        }
        self.state_context.extend(&configured.state_context);
        self.extensions.extend(configured.extensions);
        self.extension_inserters
            .extend(configured.extension_inserters);
        self
    }

    /// Add a route with a custom path, HTTP method, and asynchronous handler.
    #[must_use]
    pub fn route<M>(
        mut self,
        path: impl Into<String>,
        method: Method,
        handler: impl IntoBoxedHandler<M>,
    ) -> Self {
        self.routes.push(AppRoute::new(path, method, handler));
        self
    }

    /// Add a route wrapped with an SSR layout transformation hierarchy.
    #[must_use]
    pub fn route_with_layout<M, L>(
        mut self,
        path: impl Into<String>,
        method: Method,
        handler: impl IntoBoxedHandler<M>,
        layout_fn: L,
    ) -> Self
    where
        L: Fn(yav_core::Node) -> yav_core::Node + Send + Sync + 'static,
    {
        let boxed = handler.into_boxed_handler().with_layout(layout_fn);
        self.routes.push(AppRoute::new(path, method, boxed));
        self
    }

    /// Register a `GET` route.
    #[must_use]
    pub fn get<M>(self, path: impl Into<String>, handler: impl IntoBoxedHandler<M>) -> Self {
        self.route(path, Method::GET, handler)
    }

    /// Register a `POST` route.
    #[must_use]
    pub fn post<M>(self, path: impl Into<String>, handler: impl IntoBoxedHandler<M>) -> Self {
        self.route(path, Method::POST, handler)
    }

    /// Register a `PUT` route.
    #[must_use]
    pub fn put<M>(self, path: impl Into<String>, handler: impl IntoBoxedHandler<M>) -> Self {
        self.route(path, Method::PUT, handler)
    }

    /// Register a `DELETE` route.
    #[must_use]
    pub fn delete<M>(self, path: impl Into<String>, handler: impl IntoBoxedHandler<M>) -> Self {
        self.route(path, Method::DELETE, handler)
    }

    /// Register a `PATCH` route.
    #[must_use]
    pub fn patch<M>(self, path: impl Into<String>, handler: impl IntoBoxedHandler<M>) -> Self {
        self.route(path, Method::PATCH, handler)
    }

    /// Configure integrated authentication middleware (`AuthConfig`).
    #[must_use]
    pub fn auth(mut self, config: crate::auth::AuthConfig) -> Self {
        self.auth_config = Some(config);
        self
    }

    /// Register a [`YavPlugin`](crate::plugin::YavPlugin) with lifecycle hooks (`on_startup`, `on_request`, `on_response`, `on_error`).
    #[must_use]
    pub fn plugin(mut self, plugin: impl crate::plugin::YavPlugin) -> Self {
        if let Err(err) = self.plugins.register(plugin) {
            tracing::warn!("Skipping duplicate plugin registration: {err}");
        }
        self
    }

    /// Push configuration key-value pairs to all registered plugins (`YavPlugin::on_config`).
    #[must_use]
    pub fn with_plugin_config(self, config: &std::collections::HashMap<String, String>) -> Self {
        self.plugins.configure_all(config);
        self
    }

    /// Register a lazily initialized `GET` route whose handler factory is only
    /// executed once upon the first incoming request (`OnceLock`).
    #[must_use]
    pub fn lazy_get<F>(self, path: impl Into<String>, init_fn: F) -> Self
    where
        F: Fn() -> BoxedHandler + Send + Sync + 'static,
    {
        let cell: Arc<std::sync::OnceLock<BoxedHandler>> = Arc::new(std::sync::OnceLock::new());
        let init_arc = Arc::new(init_fn);
        self.route(path, Method::GET, move |req: Request| {
            let cell = Arc::clone(&cell);
            let init_arc = Arc::clone(&init_arc);
            async move {
                let handler = cell.get_or_init(|| init_arc());
                handler.call(req).await
            }
        })
    }

    /// Register a `GET` route handler that receives [`RouteContext`](crate::action::RouteContext) directly.
    #[must_use]
    pub fn get_ctx<F, Fut, R>(self, path: impl Into<String>, handler: F) -> Self
    where
        F: Fn(crate::action::RouteContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
    {
        self.route(path, Method::GET, BoxedHandler::from_ctx(handler))
    }

    /// Register a `POST` route handler that receives [`RouteContext`](crate::action::RouteContext) directly.
    #[must_use]
    pub fn post_ctx<F, Fut, R>(self, path: impl Into<String>, handler: F) -> Self
    where
        F: Fn(crate::action::RouteContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
    {
        self.route(path, Method::POST, BoxedHandler::from_ctx(handler))
    }

    /// Register a `PUT` route handler that receives [`RouteContext`](crate::action::RouteContext) directly.
    #[must_use]
    pub fn put_ctx<F, Fut, R>(self, path: impl Into<String>, handler: F) -> Self
    where
        F: Fn(crate::action::RouteContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
    {
        self.route(path, Method::PUT, BoxedHandler::from_ctx(handler))
    }

    /// Register a `DELETE` route handler that receives [`RouteContext`](crate::action::RouteContext) directly.
    #[must_use]
    pub fn delete_ctx<F, Fut, R>(self, path: impl Into<String>, handler: F) -> Self
    where
        F: Fn(crate::action::RouteContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
    {
        self.route(path, Method::DELETE, BoxedHandler::from_ctx(handler))
    }

    /// Register a `PATCH` route handler that receives [`RouteContext`](crate::action::RouteContext) directly.
    #[must_use]
    pub fn patch_ctx<F, Fut, R>(self, path: impl Into<String>, handler: F) -> Self
    where
        F: Fn(crate::action::RouteContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
    {
        self.route(path, Method::PATCH, BoxedHandler::from_ctx(handler))
    }

    /// Register a `GET` route accepting any single Axum extractor (`Path<T>`, `Query<T>`, `Session`, `RouteContext`).
    #[must_use]
    pub fn get_with<F, Fut, R, T1, M1>(self, path: impl Into<String>, handler: F) -> Self
    where
        F: Fn(T1) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
        T1: axum::extract::FromRequest<(), M1> + Send + 'static,
        M1: 'static,
    {
        self.route(path, Method::GET, BoxedHandler::from_extractor1(handler))
    }

    /// Register a `POST` route accepting any single Axum extractor (`FormData`, `Session`, `RouteContext`, `Path<T>`).
    #[must_use]
    pub fn post_with<F, Fut, R, T1, M1>(self, path: impl Into<String>, handler: F) -> Self
    where
        F: Fn(T1) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = R> + Send + 'static,
        R: IntoResponse + 'static,
        T1: axum::extract::FromRequest<(), M1> + Send + 'static,
        M1: 'static,
    {
        self.route(path, Method::POST, BoxedHandler::from_extractor1(handler))
    }

    /// Mount the built-in `/_yav/image` dynamic image optimization & blur placeholder endpoint.
    #[must_use]
    pub fn with_image_optimizer(self) -> Self {
        self.get_with("/_yav/image", crate::image_opt::image_optimizer_handler)
    }

    /// Register a cached `GET` route with Incremental Static Regeneration (`stale-while-revalidate`) and TTL.
    ///
    /// Responses are cached in memory for `ttl`. Subsequent requests within `ttl` receive an instant
    /// response with `X-Yav-Cache: HIT`. Expired entries are served immediately with `X-Yav-Cache: STALE`
    /// while a background task regenerates the fresh SSR response.
    #[must_use]
    pub fn get_cached<M>(
        self,
        path: impl Into<String>,
        ttl: std::time::Duration,
        handler: impl IntoBoxedHandler<M>,
    ) -> Self {
        self.get_cached_with_policy(path, crate::cache::CachePolicy::new(ttl), handler)
    }

    /// Register a cached GET route with an explicit [`crate::cache::CachePolicy`] (TTL + SWR toggle).
    pub fn get_cached_with_policy<M>(
        self,
        path: impl Into<String>,
        policy: crate::cache::CachePolicy,
        handler: impl IntoBoxedHandler<M>,
    ) -> Self {
        self.get_cached_with_policy_and_tags(path, policy, Vec::<String>::new(), handler)
    }

    /// Register a cached GET route whose entry can be invalidated by cache tags.
    pub fn get_cached_with_tags<M>(
        self,
        path: impl Into<String>,
        ttl: std::time::Duration,
        tags: Vec<String>,
        handler: impl IntoBoxedHandler<M>,
    ) -> Self {
        self.get_cached_with_policy_and_tags(
            path,
            crate::cache::CachePolicy::new(ttl),
            tags,
            handler,
        )
    }

    /// Core cached-route implementation. Caches are always private, are bypassed for
    /// any request carrying credentials, and never store responses that set cookies.
    pub fn get_cached_with_policy_and_tags<M>(
        self,
        path: impl Into<String>,
        policy: crate::cache::CachePolicy,
        tags: Vec<String>,
        handler: impl IntoBoxedHandler<M>,
    ) -> Self {
        let inner = handler.into_boxed_handler();
        let cache = self.ssr_cache.clone();
        let revalidate_sem = Arc::new(tokio::sync::Semaphore::new(32));
        let cached_handler = BoxedHandler(Arc::new(move |req: Request| {
            let inner = inner.clone();
            let cache = cache.clone();
            let revalidate_sem = Arc::clone(&revalidate_sem);
            let tags = tags.clone();
            let ttl = policy.ttl;
            let stale_while_revalidate = policy.stale_while_revalidate;
            let bg_tags = tags.clone();
            Box::pin(async move {
                // Any credential — not just the default `_yav_session` cookie name —
                // makes a response user-specific. Custom cookie names must not leak
                // authenticated SSR pages into a shared cache.
                let has_auth = req
                    .headers()
                    .contains_key(axum::http::header::AUTHORIZATION)
                    || req.headers().contains_key(axum::http::header::COOKIE);
                if has_auth {
                    return inner.call(req).await;
                }

                let session_ref = req.extensions().get::<crate::session::Session>().cloned();
                // Normalize Accept-Language to primary subtag (bounded) to avoid cache-key DoS.
                let lang = req
                    .headers()
                    .get(axum::http::header::ACCEPT_LANGUAGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|raw| raw.split(',').next())
                    .and_then(|tok| tok.split(';').next())
                    .map(|s| {
                        s.trim()
                            .chars()
                            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                            .take(16)
                            .collect::<String>()
                            .to_ascii_lowercase()
                    })
                    .unwrap_or_default();
                let is_hx = req.headers().get("HX-Request").is_some();
                let path_and_query = match req.uri().query() {
                    Some(q) if !q.is_empty() => format!("{}?{}", req.uri().path(), q),
                    _ => req.uri().path().to_string(),
                };
                let cache_key = format!(
                    "{}|{}|{}",
                    path_and_query,
                    lang,
                    if is_hx { "hx" } else { "full" }
                );

                if let Some(entry) = cache.get(&cache_key) {
                    if entry.is_fresh(ttl) {
                        return entry.into_response_with_status("HIT", ttl);
                    }
                    if stale_while_revalidate && cache.try_begin_revalidation(&cache_key) {
                        if let Ok(permit) = Arc::clone(&revalidate_sem).try_acquire_owned() {
                            struct RevalidationGuard {
                                cache: crate::cache::SsrCache,
                                key: String,
                                committed: bool,
                            }
                            impl Drop for RevalidationGuard {
                                fn drop(&mut self) {
                                    if !self.committed {
                                        self.cache.cancel_revalidation(&self.key);
                                    }
                                }
                            }

                            let bg_cache = cache.clone();
                            let bg_inner = inner.clone();
                            let bg_key = cache_key.clone();
                            let bg_tags = bg_tags.clone();
                            let mut bg_req = Request::builder()
                                .method(Method::GET)
                                .uri(req.uri().clone())
                                .body(axum::body::Body::empty())
                                .unwrap_or_else(|_| Request::new(axum::body::Body::empty()));
                            *bg_req.headers_mut() = req.headers().clone();
                            let mut bg_ext = req.extensions().clone();
                            bg_ext.remove::<crate::session::Session>();
                            *bg_req.extensions_mut() = bg_ext;
                            tokio::spawn(async move {
                                let _permit = permit;
                                let mut guard = RevalidationGuard {
                                    cache: bg_cache.clone(),
                                    key: bg_key.clone(),
                                    committed: false,
                                };
                                let resp = bg_inner.call(bg_req).await;
                                let status = resp.status();
                                if status.is_success()
                                    && !resp.headers().contains_key(axum::http::header::SET_COOKIE)
                                {
                                    let headers = resp.headers().clone();
                                    if let Ok(bytes) =
                                        axum::body::to_bytes(resp.into_body(), 16 * 1024 * 1024)
                                            .await
                                    {
                                        let entry = crate::cache::CacheEntry::from_response(
                                            status, &headers, bytes,
                                        );
                                        bg_cache.insert_with_tags(bg_key, entry, bg_tags);
                                        guard.committed = true;
                                    }
                                }
                            });
                        } else {
                            cache.cancel_revalidation(&cache_key);
                        }
                        return entry.into_response_with_status("STALE", ttl);
                    }
                }

                let resp = inner.call(req).await;
                let status = resp.status();
                let session_touched = session_ref
                    .as_ref()
                    .is_some_and(|s| s.is_modified() || s.get("_csrf_token").is_some());
                // Never cache a response that touched session/CSRF state or sets cookies:
                // otherwise an anonymous visitor's CSRF token or session could leak to others.
                if !status.is_success()
                    || session_touched
                    || resp.headers().contains_key(axum::http::header::SET_COOKIE)
                {
                    return resp;
                }
                let headers = resp.headers().clone();
                match axum::body::to_bytes(resp.into_body(), 16 * 1024 * 1024).await {
                    Ok(bytes) => {
                        let entry =
                            crate::cache::CacheEntry::from_response(status, &headers, bytes);
                        let out = entry.into_response_with_status("MISS", ttl);
                        cache.insert_with_tags(cache_key, entry, tags);
                        out
                    }
                    Err(_) => (
                        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                        "Cache buffer error",
                    )
                        .into_response(),
                }
            })
        }));

        self.route(path, Method::GET, cached_handler)
    }

    /// Register an OpenAPI 3.1 specification and automatically mount interactive Scalar and Swagger API documentation.
    ///
    /// Exposes:
    /// - `GET {path}/openapi.json` — raw OpenAPI 3.1 JSON specification
    /// - `GET {path}` — modern Scalar API reference viewer
    /// - `GET {path}/swagger` — classic Swagger UI viewer
    ///
    /// # Example
    /// ```rust,no_run
    /// use yav_server::{YavApp, OpenApiSpec};
    ///
    /// let spec = OpenApiSpec::new("My API", "1.0.0")
    ///     .endpoint("/api/users", "GET", "List all users", "users");
    ///
    /// let app = YavApp::new().openapi("/docs", spec);
    /// ```
    #[must_use]
    pub fn openapi(mut self, path: impl AsRef<str>, spec: crate::openapi::OpenApiSpec) -> Self {
        let base_path = path.as_ref().trim_end_matches('/').to_string();
        let json_path = format!("{base_path}/openapi.json");
        let spec_json = spec.to_json();
        let title = spec.title.clone();

        // 1. JSON spec endpoint
        let json_data = spec_json;
        self = self.get(&json_path, move |_req| {
            let data = json_data.clone();
            async move {
                (
                    axum::http::StatusCode::OK,
                    [(
                        axum::http::header::CONTENT_TYPE,
                        "application/json; charset=utf-8",
                    )],
                    data,
                )
            }
        });

        // 2. Scalar UI at {base_path}
        let scalar_json_path = json_path.clone();
        let scalar_title = title.clone();
        self = self.get(&base_path, move |_req| {
            let p = scalar_json_path.clone();
            let t = scalar_title.clone();
            async move { crate::openapi::scalar_ui_handler(&t, &p) }
        });

        // 3. Swagger UI at {base_path}/swagger
        let swagger_path = format!("{base_path}/swagger");
        let swagger_json_path = json_path;
        let swagger_title = title;
        self = self.get(&swagger_path, move |_req| {
            let p = swagger_json_path.clone();
            let t = swagger_title.clone();
            async move { crate::openapi::swagger_ui_handler(&t, &p) }
        });

        self
    }

    /// Mount a [`GraphQlSchema`](crate::graphql::GraphQlSchema) on `{path}` (`GET` Playground + `POST` JSON execution).
    #[must_use]
    pub fn mount_graphql(
        mut self,
        path: impl AsRef<str>,
        schema: Arc<crate::graphql::GraphQlSchema>,
    ) -> Self {
        let endpoint = path.as_ref().to_string();
        let get_schema = Arc::clone(&schema);
        let get_ep = endpoint.clone();
        self = self.get(&endpoint, move |req| {
            let s = Arc::clone(&get_schema);
            let ep = get_ep.clone();
            async move { crate::graphql::graphql_handler_at(s, &ep, req).await }
        });
        let post_schema = schema;
        let post_ep = endpoint.clone();
        self.post(&endpoint, move |req| {
            let s = Arc::clone(&post_schema);
            let ep = post_ep.clone();
            async move { crate::graphql::graphql_handler_at(s, &ep, req).await }
        })
    }

    /// Mount an [`McpServer`](crate::mcp::McpServer) JSON-RPC endpoint on `{path}` (`POST`).
    #[must_use]
    pub fn mount_mcp(self, path: impl AsRef<str>, server: crate::mcp::McpServer) -> Self {
        let handler = server.into_axum_handler();
        self.post(path.as_ref(), handler)
    }

    /// Mount the live HTML metrics dashboard handler at `{path}` (`GET`, e.g. `"/metrics/dashboard"`).
    #[must_use]
    pub fn mount_metrics_dashboard(self, path: impl AsRef<str>) -> Self {
        self.get(path.as_ref(), |_req| async {
            crate::metrics_dashboard::metrics_dashboard_handler().await
        })
    }

    /// Mount a `Content-Security-Policy` violation reporting endpoint at `{path}` (`POST`).
    #[must_use]
    pub fn mount_csp_report(self, path: impl AsRef<str>) -> Self {
        self.post(path.as_ref(), |req| async move {
            crate::security_audit::csp_report_handler(req).await
        })
    }

    /// Convert the configured `YavApp` into an Axum [`Router`].
    ///
    /// Useful for testing, embedding in other applications, or applying custom layers.
    pub fn into_router(self) -> Router {
        let mut routes_by_path: BTreeMap<String, Vec<(Method, BoxedHandler)>> = BTreeMap::new();

        for route in self.routes {
            routes_by_path
                .entry(route.path)
                .or_default()
                .push((route.method, route.handler));
        }

        let mut router = Router::new();

        // Built-in health checks (/health, /healthz, /readyz, and /metrics) if not overridden
        if !routes_by_path.contains_key("/health") {
            router = router.route("/health", axum::routing::get(crate::health::healthz));
        }
        if !routes_by_path.contains_key("/healthz") {
            router = router.route("/healthz", axum::routing::get(crate::health::healthz));
        }
        if !routes_by_path.contains_key("/readyz") {
            router = router.route("/readyz", axum::routing::get(crate::health::readyz));
        }
        if !routes_by_path.contains_key("/metrics") {
            router = router.route(
                "/metrics",
                axum::routing::get(crate::health::metrics_handler),
            );
        }
        if !routes_by_path.contains_key("/_yav/image") {
            router = router.route(
                "/_yav/image",
                axum::routing::get(crate::image_opt::image_optimizer_handler),
            );
        }
        if !routes_by_path.contains_key("/_yav/og") {
            router = router.route("/_yav/og", axum::routing::get(crate::og::og_image_handler));
        }
        if !routes_by_path.contains_key("/_yav/vitals") {
            router = router.route(
                "/_yav/vitals",
                axum::routing::post(crate::telemetry::vitals_handler)
                    .get(crate::telemetry::vitals_summary_handler),
            );
        }

        for (path, method_handlers) in routes_by_path {
            let mut method_router = MethodRouter::new();
            let has_override_target = method_handlers
                .iter()
                .any(|(m, _)| matches!(*m, Method::PUT | Method::DELETE | Method::PATCH));
            let handlers_arc = Arc::new(method_handlers);

            for (method, handler) in handlers_arc.iter() {
                if *method == Method::POST && has_override_target {
                    continue;
                }
                let filter = method_to_filter(method);
                let h = handler.clone();
                method_router = method_router.on(
                    filter,
                    move |raw_params: axum::extract::RawPathParams, mut req: Request| {
                        let h = h.clone();
                        async move {
                            let mut params_map = std::collections::HashMap::new();
                            for (k, v) in raw_params.iter() {
                                params_map.insert(
                                    k.to_string(),
                                    yav_router::matcher::percent_decode_path_segment(v),
                                );
                            }
                            req.extensions_mut()
                                .insert(crate::action::RouteParams(params_map));
                            h.call(req).await
                        }
                    },
                );
            }

            // Support HTML Form method spoofing (`_method=PUT|DELETE|PATCH` or `X-HTTP-Method-Override`) on POST requests
            if has_override_target {
                let all_handlers = handlers_arc.clone();
                method_router = method_router.on(
                    MethodFilter::POST,
                    move |raw_params: axum::extract::RawPathParams, mut req: Request| {
                        let all_handlers = all_handlers.clone();
                        async move {
                            let mut params_map = std::collections::HashMap::new();
                            for (k, v) in raw_params.iter() {
                                params_map.insert(
                                    k.to_string(),
                                    yav_router::matcher::percent_decode_path_segment(v),
                                );
                            }
                            req.extensions_mut()
                                .insert(crate::action::RouteParams(params_map));

                            let (effective_method, mut req) =
                                resolve_post_method_override(req).await;
                            if effective_method != Method::POST {
                                *req.method_mut() = effective_method.clone();
                            }

                            if let Some((_, h)) =
                                all_handlers.iter().find(|(m, _)| *m == effective_method)
                            {
                                return h.call(req).await;
                            }

                            // Method not allowed on this route
                            let allow_list = all_handlers
                                .iter()
                                .map(|(m, _)| m.as_str())
                                .collect::<Vec<_>>()
                                .join(", ");
                            (
                                axum::http::StatusCode::METHOD_NOT_ALLOWED,
                                [(axum::http::header::ALLOW, allow_list)],
                                "Method Not Allowed",
                            )
                                .into_response()
                        }
                    },
                );
            }

            router = router.route(&path, method_router);
        }

        // Mount static files under /public if configured
        if let Some(ref static_dir) = self.static_dir {
            router = router.nest(
                "/public",
                crate::static_files::static_router(static_dir.clone()),
            );
        }

        // Fallback for unmatched routes: check if it matches a static asset in static_dir (e.g. /favicon.ico, /robots.txt), otherwise call custom not_found_handler or return standard 404 HTML error page
        let static_dir_fallback = self.static_dir.clone();
        let not_found_handler = self.not_found_handler.clone();
        router = router.fallback(move |req: axum::extract::Request| {
            let static_dir = static_dir_fallback.clone();
            let not_found = not_found_handler.clone();
            async move {
                if let Some(ref dir) = static_dir {
                    let path = req.uri().path();
                    if let Ok(file_path) = crate::static_files::resolve_static_path(dir, path) {
                        if tokio::fs::metadata(&file_path)
                            .await
                            .is_ok_and(|m| m.is_file())
                        {
                            if req.method() != axum::http::Method::GET
                                && req.method() != axum::http::Method::HEAD
                            {
                                return (
                                    axum::http::StatusCode::METHOD_NOT_ALLOWED,
                                    [(axum::http::header::ALLOW, "GET, HEAD")],
                                    "Method Not Allowed",
                                )
                                    .into_response();
                            }
                            let range = req
                                .headers()
                                .get(axum::http::header::RANGE)
                                .and_then(|v| v.to_str().ok());
                            let encoding = req
                                .headers()
                                .get(axum::http::header::ACCEPT_ENCODING)
                                .and_then(|v| v.to_str().ok());
                            if let Ok(mut resp) =
                                crate::static_files::serve_static_file_with_encoding(
                                    dir, path, range, encoding,
                                )
                                .await
                            {
                                if req.method() == axum::http::Method::HEAD {
                                    *resp.body_mut() = axum::body::Body::empty();
                                }
                                return resp;
                            }
                        }
                    }
                }
                if let Some(ref h) = not_found {
                    return h.call(req).await;
                }
                crate::error::YavError::NotFound.into_response()
            }
        });

        // Layer ordering in Axum wraps bottom-to-top (last added runs outermost).
        // Order from innermost (closest to handlers) -> outermost:
        //   csrf -> auth -> plugins -> session -> etag -> security_headers -> body_limit
        //   -> compression -> rate_limit -> request_logger -> cors
        //   -> custom extensions -> global state extensions -> otel.
        let secret = self
            .session_secret
            .filter(|s| !s.as_bytes().is_empty())
            .unwrap_or_else(|| {
                crate::session::SessionSecret::new(crate::session::fallback_secret_bytes())
            });

        if self.csrf.enabled {
            router = router
                .layer(axum::middleware::from_fn(
                    crate::middleware::csrf_middleware,
                ))
                .layer(axum::Extension(self.csrf.clone()));
        }

        if let Some(auth_cfg) = self.auth_config {
            let auth_cfg = Arc::new(auth_cfg);
            let user_limiter = auth_cfg
                .per_user_rate_limit
                .map(|limit| Arc::new(crate::auth::UserRateLimiter::new(limit)));
            router = router.layer(axum::middleware::from_fn(
                move |mut req: Request, next: axum::middleware::Next| {
                    let auth_cfg = Arc::clone(&auth_cfg);
                    let user_limiter = user_limiter.clone();
                    async move {
                        let path = req.uri().path().to_string();
                        if auth_cfg.is_public_path(&path) {
                            return next.run(req).await;
                        }
                        let session_opt =
                            req.extensions().get::<crate::session::Session>().cloned();
                        match auth_cfg.extract_user(req.headers(), session_opt.as_ref()) {
                            Some(user) => {
                                if let Some(ref limiter) = user_limiter {
                                    if !limiter.check_and_record(&user.id) {
                                        return axum::http::StatusCode::TOO_MANY_REQUESTS
                                            .into_response();
                                    }
                                }
                                req.extensions_mut().insert(user);
                                next.run(req).await
                            }
                            None => {
                                if let Some(ref login_url) = auth_cfg.login_redirect {
                                    axum::response::Redirect::to(login_url).into_response()
                                } else {
                                    axum::http::StatusCode::UNAUTHORIZED.into_response()
                                }
                            }
                        }
                    }
                },
            ));
        }

        if !self.plugins.is_empty() {
            self.plugins.startup();
            let plugins = Arc::new(self.plugins);
            router = router.layer(axum::middleware::from_fn(
                move |req: Request, next: axum::middleware::Next| {
                    let plugins = Arc::clone(&plugins);
                    async move {
                        if let Some(short) = plugins.on_request(&req) {
                            return plugins.on_response(short);
                        }
                        let resp = next.run(req).await;
                        if resp.status().is_server_error() {
                            let err = std::io::Error::other(format!(
                                "HTTP {} server error response",
                                resp.status().as_u16()
                            ));
                            plugins.on_error(&err);
                        }
                        plugins.on_response(resp)
                    }
                },
            ));
        }

        router = router
            .layer(axum::middleware::from_fn(
                crate::session::session_middleware,
            ))
            .layer(axum::Extension(self.session_config))
            .layer(axum::Extension(secret));

        if self.etag {
            router = router.layer(axum::middleware::from_fn(etag_middleware));
        }

        router = router
            .layer(axum::middleware::from_fn(security_headers_middleware))
            .layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024));

        if self.compression {
            use tower_http::compression::predicate::{
                DefaultPredicate, NotForContentType, Predicate,
            };
            // Skip compressing text/html responses to mitigate BREACH side-channel
            // leaks when HTML pages embed per-session CSRF tokens.
            let predicate = DefaultPredicate::new().and(NotForContentType::const_new("text/html"));
            router = router
                .layer(tower_http::compression::CompressionLayer::new().compress_when(predicate));
        }

        if let Some(ref limiter) = self.rate_limiter {
            router = router
                .layer(axum::middleware::from_fn(
                    crate::rate_limit::rate_limit_middleware,
                ))
                .layer(axum::Extension(limiter.clone()));
        }

        router = router.layer(axum::middleware::from_fn(request_logger_middleware));

        if self.cors {
            let allowed_headers = [
                axum::http::header::CONTENT_TYPE,
                axum::http::header::AUTHORIZATION,
                axum::http::header::ACCEPT,
                axum::http::header::HeaderName::from_static("x-csrf-token"),
                axum::http::header::HeaderName::from_static("x-yav-request"),
            ];
            if self.cors_origins.is_empty() {
                if crate::session::is_production_mode() {
                    tracing::warn!(
                        "CORS is enabled without an origin allowlist in production; cross-origin requests are rejected. Configure .cors_origins([...]) to allow specific origins."
                    );
                    router = router.layer(
                        tower_http::cors::CorsLayer::new()
                            .allow_methods([
                                Method::GET,
                                Method::POST,
                                Method::PUT,
                                Method::DELETE,
                                Method::PATCH,
                                Method::OPTIONS,
                            ])
                            .allow_headers(allowed_headers),
                    );
                } else {
                    router = router.layer(tower_http::cors::CorsLayer::permissive());
                }
            } else {
                let parsed_origins: Vec<axum::http::HeaderValue> = self
                    .cors_origins
                    .iter()
                    .filter_map(|o| axum::http::HeaderValue::from_str(o).ok())
                    .collect();
                let cors_layer = tower_http::cors::CorsLayer::new()
                    .allow_origin(parsed_origins)
                    .allow_methods([
                        Method::GET,
                        Method::POST,
                        Method::PUT,
                        Method::DELETE,
                        Method::PATCH,
                        Method::OPTIONS,
                    ])
                    .allow_headers(allowed_headers);
                router = router.layer(cors_layer);
            }
        }

        // Apply custom state layers and extensions
        for ext in self.extensions {
            router = ext(router);
        }

        router = router
            .layer(axum::Extension(self.metrics.clone()))
            .layer(axum::Extension(self.state_context.clone()))
            .layer(axum::Extension(self.ssr_cache.clone()));

        if let Some(ref dir) = self.static_dir {
            router = router.layer(axum::Extension(crate::image_opt::ImageOptimizerDir(
                dir.clone(),
            )));
        }

        if let Some(ref i18n) = self.i18n {
            router = router.layer(axum::Extension(i18n.clone()));
        }

        // Keep tracing outermost so it observes every request, including 429/403/404s,
        // and echoes `traceparent` after all inner layers have run.
        if self.otel {
            router = router.layer(axum::middleware::from_fn(
                crate::otel::otel_tracing_middleware,
            ));
        }

        router
    }

    /// Build an internal synthetic request for static export with full state, session, CSRF, SEO, and i18n context.
    fn prepare_export_request(&self, uri_path: &str, params: StaticParamsMap) -> Request {
        let mut req = Request::builder()
            .method(Method::GET)
            .uri(uri_path)
            .body(axum::body::Body::empty())
            .unwrap_or_else(|_| Request::new(axum::body::Body::empty()));

        for inserter in &self.extension_inserters {
            inserter(req.extensions_mut());
        }
        req.extensions_mut().insert(self.state_context.clone());
        req.extensions_mut().insert(self.ssr_cache.clone());
        req.extensions_mut()
            .insert(crate::action::RouteParams(params));
        if let Some(ref i18n) = self.i18n {
            req.extensions_mut().insert(i18n.clone());
        }
        if let Some(ref seo) = self.site_seo {
            req.extensions_mut().insert(seo.clone());
        }

        let secret = self.session_secret.clone().unwrap_or_else(|| {
            crate::session::SessionSecret::new(crate::session::fallback_secret_bytes())
        });
        let session = crate::session::Session::new();
        // Mint the export CsrfToken on a separate transient session so `session` remains
        // untouched (`!is_modified()` and no `_csrf_token`), allowing cached routes (`get_cached`)
        // to populate `ssr_cache` cleanly during export.
        let csrf_seed_session = crate::session::Session::new();
        let csrf = crate::forms::CsrfToken::from_session_with_secret(
            &csrf_seed_session,
            secret.as_bytes(),
        );
        req.extensions_mut().insert(self.session_config.clone());
        req.extensions_mut().insert(secret);
        req.extensions_mut().insert(session);
        req.extensions_mut().insert(csrf);
        req
    }

    /// Prerender all static (and `.static_paths(...)`-expanded dynamic) `GET` routes registered in this
    /// application into standalone HTML/asset files inside `output_dir`, along with `404.html` and `sitemap.xml`.
    pub async fn export_static(
        &self,
        output_dir: impl AsRef<std::path::Path>,
        base_url: &str,
    ) -> std::io::Result<usize> {
        let report = self
            .export_static_with_options(output_dir, &ExportOptions::new(base_url))
            .await?;
        Ok(report.exported_count)
    }

    /// Prerender routes into static files with full control over minification, trailing slashes,
    /// concurrency, and structured [`ExportReport`] diagnostics.
    pub async fn export_static_with_options(
        &self,
        output_dir: impl AsRef<std::path::Path>,
        options: &ExportOptions,
    ) -> std::io::Result<ExportReport> {
        use futures_util::stream::{FuturesUnordered, StreamExt};

        let out_path = output_dir.as_ref();
        std::fs::create_dir_all(out_path)?;

        let mut report = ExportReport::default();
        let effective_base = self
            .site_seo
            .as_ref()
            .map(|s| s.base_url.as_str())
            .filter(|b| !b.is_empty() && options.base_url == "https://example.com")
            .unwrap_or(options.base_url.as_str())
            .to_string();
        let subpath = crate::seo::extract_base_subpath(&effective_base);

        // 1. Collect deduplicated GET routes, separating `/sitemap.xml` and `/robots.txt` from page routes.
        let mut get_routes: BTreeMap<String, BoxedHandler> = BTreeMap::new();
        let mut sitemap_handler: Option<BoxedHandler> = None;
        let mut robots_handler: Option<BoxedHandler> = None;

        for route in &self.routes {
            if route.method != Method::GET {
                continue;
            }
            let path = if route.path.is_empty() {
                "/".to_string()
            } else {
                route.path.clone()
            };
            if matches!(
                path.as_str(),
                "/health"
                    | "/healthz"
                    | "/readyz"
                    | "/metrics"
                    | "/_yav/image"
                    | "/_yav/og"
                    | "/_yav/vitals"
            ) {
                continue;
            }
            if path == "/sitemap.xml" {
                sitemap_handler = Some(route.handler.clone());
                continue;
            }
            if path == "/robots.txt" {
                robots_handler = Some(route.handler.clone());
                continue;
            }
            if get_routes
                .insert(path.clone(), route.handler.clone())
                .is_some()
            {
                report.warnings.push(format!(
                    "Duplicate GET route detected for '{path}'; using the latest handler"
                ));
            }
        }

        // 2. Render custom `/sitemap.xml` and `/robots.txt` handlers directly to root files (never `*/index.html`).
        if let Some(handler) = sitemap_handler {
            let req = self.prepare_export_request("/sitemap.xml", StaticParamsMap::new());
            let resp = handler.call(req).await;
            if resp.status().is_success() {
                if let Ok(bytes) = axum::body::to_bytes(resp.into_body(), 16 * 1024 * 1024).await {
                    let target = out_path.join("sitemap.xml");
                    if target.is_dir() {
                        let _ = std::fs::remove_dir_all(&target);
                    }
                    std::fs::write(&target, &bytes)?;
                    report.custom_sitemap_written = true;
                    report.wrote_sitemap = true;
                }
            }
        }

        if let Some(handler) = robots_handler {
            let req = self.prepare_export_request("/robots.txt", StaticParamsMap::new());
            let resp = handler.call(req).await;
            if resp.status().is_success() {
                if let Ok(bytes) = axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024).await {
                    let target = out_path.join("robots.txt");
                    if target.is_dir() {
                        let _ = std::fs::remove_dir_all(&target);
                    }
                    std::fs::write(&target, &bytes)?;
                    report.custom_robots_written = true;
                }
            }
        }

        // 3. Expand static and `.static_paths(...)`-backed dynamic render jobs.
        struct RenderJob {
            uri_path: String,
            params: StaticParamsMap,
            handler: BoxedHandler,
        }
        let mut jobs: Vec<RenderJob> = Vec::new();

        for (pattern, handler) in get_routes {
            let is_dynamic =
                pattern.contains('{') || pattern.contains(':') || pattern.contains('*');
            if !is_dynamic {
                jobs.push(RenderJob {
                    uri_path: pattern,
                    params: StaticParamsMap::new(),
                    handler,
                });
                continue;
            }

            let Some(provider) = self.static_paths.get(&pattern) else {
                report.skipped_routes.push((
                    pattern,
                    "dynamic route without .static_paths(...) provider".to_string(),
                ));
                continue;
            };

            let param_sets = provider().await;
            if param_sets.is_empty() {
                report.skipped_routes.push((
                    pattern,
                    ".static_paths(...) returned zero parameter combinations".to_string(),
                ));
                continue;
            }
            report.expanded_dynamic_routes.push(pattern.clone());
            for pmap in param_sets {
                let concrete = substitute_route_params(&pattern, &pmap);
                jobs.push(RenderJob {
                    uri_path: concrete,
                    params: pmap,
                    handler: handler.clone(),
                });
            }
        }

        // 4. Execute route renders with bounded concurrency.
        let sem = Arc::new(tokio::sync::Semaphore::new(
            options.concurrency.clamp(1, 64),
        ));
        let mut futs = FuturesUnordered::new();

        for job in jobs {
            let permit_sem = Arc::clone(&sem);
            let req = self.prepare_export_request(&job.uri_path, job.params);
            futs.push(async move {
                let _permit = permit_sem.acquire_owned().await.ok();
                let resp = job.handler.call(req).await;
                let status = resp.status();
                let ct = resp
                    .headers()
                    .get(axum::http::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let bytes = axum::body::to_bytes(resp.into_body(), 16 * 1024 * 1024)
                    .await
                    .ok();
                (job.uri_path, status, ct, bytes)
            });
        }

        let mut sitemap_paths = Vec::new();
        while let Some((uri_path, status, content_type, body_opt)) = futs.next().await {
            if !status.is_success() {
                report
                    .skipped_routes
                    .push((uri_path, format!("HTTP {} response", status.as_u16())));
                continue;
            }
            let Some(bytes) = body_opt else {
                report
                    .skipped_routes
                    .push((uri_path, "response body exceeded buffer limit".to_string()));
                continue;
            };

            let is_html = content_type.is_empty() || content_type.contains("text/html");
            if !is_html {
                // Only write non-HTML responses directly when their URL carries an explicit file extension.
                let last_seg = uri_path.rsplit('/').next().unwrap_or("");
                if last_seg.contains('.') && !last_seg.starts_with('.') {
                    let Some(parent_dir) = uri_path
                        .rsplit_once('/')
                        .and_then(|(parent, _)| safe_static_output_dir(out_path, parent))
                    else {
                        continue;
                    };
                    std::fs::create_dir_all(&parent_dir)?;
                    let Some(safe_name) = sanitize_single_segment(last_seg) else {
                        continue;
                    };
                    std::fs::write(parent_dir.join(safe_name), &bytes)?;
                    report.exported_routes.push(uri_path);
                    report.exported_count += 1;
                } else {
                    report
                        .skipped_routes
                        .push((uri_path, format!("non-HTML Content-Type '{content_type}'")));
                }
                continue;
            }

            let html_raw = String::from_utf8_lossy(&bytes);
            let mut html = crate::seo::enrich_seo_head_tags(
                &html_raw,
                &uri_path,
                &effective_base,
                self.site_seo.as_ref(),
            );
            if let Some(ref sub) = subpath {
                html = crate::seo::rewrite_subpath_urls(&html, sub);
            }
            if options.minify {
                html = yav_build::minify_html(&html);
            }

            let target_file =
                match resolve_html_export_target(out_path, &uri_path, options.trailing_slash) {
                    Some(p) => p,
                    None => {
                        report
                            .skipped_routes
                            .push((uri_path, "unsafe route path rejected".to_string()));
                        continue;
                    }
                };
            if let Some(parent) = target_file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&target_file, html.as_bytes())?;

            let is_noindex = html.to_ascii_lowercase().contains("noindex");
            let is_excluded_sitemap = self
                .site_seo
                .as_ref()
                .is_some_and(|s| s.sitemap_excludes.iter().any(|ex| uri_path.starts_with(ex)));
            if !is_noindex && !is_excluded_sitemap {
                sitemap_paths.push(uri_path.clone());
            }

            report.exported_routes.push(uri_path);
            report.exported_count += 1;
        }

        report.exported_routes.sort();

        // 5. Render 404.html with full application state, i18n, SEO, and optional minification.
        if let Some(ref nf) = self.not_found_handler {
            let req = self.prepare_export_request("/404", StaticParamsMap::new());
            let resp = nf.call(req).await;
            if let Ok(bytes) = axum::body::to_bytes(resp.into_body(), 16 * 1024 * 1024).await {
                let raw = String::from_utf8_lossy(&bytes);
                let mut html = crate::seo::enrich_seo_head_tags(
                    &raw,
                    "/404",
                    &effective_base,
                    self.site_seo.as_ref(),
                );
                if let Some(ref sub) = subpath {
                    html = crate::seo::rewrite_subpath_urls(&html, sub);
                }
                if options.minify {
                    html = yav_build::minify_html(&html);
                }
                std::fs::write(out_path.join("404.html"), html.as_bytes())?;
                report.wrote_404 = true;
            }
        }

        // 6. Write default sitemap.xml only if a custom `/sitemap.xml` route didn't already produce one.
        if options.generate_sitemap && !report.custom_sitemap_written && !sitemap_paths.is_empty() {
            sitemap_paths.sort();
            sitemap_paths.dedup();
            let mut sitemap = crate::seo::Sitemap::new();
            for r in &sitemap_paths {
                let full = crate::seo::normalize_canonical_url(&effective_base, r);
                let priority = if r == "/" { 1.0 } else { 0.8 };
                sitemap = sitemap.add(
                    crate::seo::SitemapEntry::new(full)
                        .changefreq("weekly")
                        .priority(priority),
                );
            }
            std::fs::write(out_path.join("sitemap.xml"), sitemap.to_xml())?;
            report.wrote_sitemap = true;
        }

        Ok(report)
    }

    /// Start listening on the configured host and port with a custom shutdown signal.
    pub async fn serve_with_shutdown<F>(self, shutdown_signal: F) -> std::io::Result<()>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        if let Ok(export_dir) = std::env::var("YAV_EXPORT_DIR") {
            let base_url = std::env::var("YAV_EXPORT_BASE_URL")
                .unwrap_or_else(|_| "https://example.com".to_string());
            let minify = std::env::var("YAV_EXPORT_MINIFY")
                .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
                .unwrap_or(true);
            let trailing_slash = match std::env::var("YAV_EXPORT_TRAILING_SLASH")
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "file" => TrailingSlashMode::File,
                _ => TrailingSlashMode::Directory,
            };
            let concurrency = std::env::var("YAV_EXPORT_JOBS")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(8);
            let generate_sitemap = std::env::var("YAV_EXPORT_NO_SITEMAP")
                .map(|v| v != "1" && !v.eq_ignore_ascii_case("true"))
                .unwrap_or(true);

            let opts = ExportOptions {
                base_url,
                minify,
                trailing_slash,
                concurrency,
                generate_sitemap,
            };
            let report = self.export_static_with_options(&export_dir, &opts).await?;
            if let Ok(report_path) = std::env::var("YAV_EXPORT_REPORT") {
                if let Ok(json) = serde_json::to_string_pretty(&report) {
                    let _ = std::fs::write(report_path, json);
                }
            }
            return Ok(());
        }

        let addr = if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        };
        let app = self.into_router();

        tracing::info!("Starting Yav server on http://{}", addr);

        let listener = tokio::net::TcpListener::bind(&addr).await?;
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .with_graceful_shutdown(shutdown_signal)
        .await?;

        tracing::info!("Yav server shut down gracefully");
        Ok(())
    }

    /// Start listening on the configured host and port, running the server until SIGINT/SIGTERM or termination.
    ///
    /// # Errors
    /// Returns [`std::io::Error`] if binding to the TCP address fails or if an error occurs during serving.
    pub async fn serve(self) -> std::io::Result<()> {
        let shutdown_signal = default_shutdown_signal();
        self.serve_with_shutdown(shutdown_signal).await
    }

    /// Execute a single HTTP request directly against this [`YavApp`] in memory
    /// without binding a TCP listener or opening a network socket.
    pub async fn dispatch_in_process(
        self,
        method: Method,
        uri: &str,
        headers: &[(String, String)],
        body: Vec<u8>,
    ) -> Result<InProcessResponse, String> {
        let router = self.into_router();
        dispatch_router(&router, method, uri, headers, body).await
    }
}

/// Transport-agnostic HTTP response returned by [`YavApp::dispatch_in_process`] and [`dispatch_router`].
#[derive(Debug, Clone)]
pub struct InProcessResponse {
    pub status: axum::http::StatusCode,
    pub headers: axum::http::HeaderMap,
    pub body: Vec<u8>,
}

/// Execute an in-memory HTTP request against a built Axum [`Router`] without opening a TCP socket.
pub async fn dispatch_router(
    router: &Router,
    method: Method,
    uri: &str,
    headers: &[(String, String)],
    body: Vec<u8>,
) -> Result<InProcessResponse, String> {
    use tower::ServiceExt as _;

    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    let req = builder
        .body(axum::body::Body::from(body))
        .map_err(|e| format!("Failed to build in-process request: {e}"))?;

    let resp = router
        .clone()
        .oneshot(req)
        .await
        .map_err(|e| format!("In-process dispatch error: {e}"))?;
    let status = resp.status();
    let resp_headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), 16 * 1024 * 1024)
        .await
        .map_err(|e| format!("Failed to read in-process response body: {e}"))?;

    Ok(InProcessResponse {
        status,
        headers: resp_headers,
        body: bytes.to_vec(),
    })
}

async fn default_shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut stream) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            stream.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

/// Convert an [`axum::http::Method`] to an [`axum::routing::MethodFilter`].
pub fn method_to_filter(method: &Method) -> MethodFilter {
    match *method {
        Method::GET => MethodFilter::GET,
        Method::POST => MethodFilter::POST,
        Method::PUT => MethodFilter::PUT,
        Method::DELETE => MethodFilter::DELETE,
        Method::PATCH => MethodFilter::PATCH,
        Method::HEAD => MethodFilter::HEAD,
        Method::OPTIONS => MethodFilter::OPTIONS,
        Method::TRACE => MethodFilter::TRACE,
        // Unreachable for standard methods; fallback safely to GET
        _ => MethodFilter::GET,
    }
}

fn parse_override_method(raw: &str) -> Option<Method> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "PUT" => Some(Method::PUT),
        "DELETE" => Some(Method::DELETE),
        "PATCH" => Some(Method::PATCH),
        _ => None,
    }
}

/// Inspects an incoming `POST` request for HTTP method spoofing via:
/// 1. `X-HTTP-Method-Override` header
/// 2. `?_method=PUT|DELETE|PATCH` query parameter
/// 3. `_method=PUT|DELETE|PATCH` field in an `application/x-www-form-urlencoded` form body
async fn resolve_post_method_override(req: Request) -> (Method, Request) {
    // 1. Check X-HTTP-Method-Override header
    if let Some(hdr) = req
        .headers()
        .get("x-http-method-override")
        .and_then(|v| v.to_str().ok())
    {
        if let Some(m) = parse_override_method(hdr) {
            return (m, req);
        }
    }

    // 2. Check ?_method=... in query string
    if let Some(q) = req.uri().query() {
        let query_map = yav_router::parse_query_string(q);
        if let Some(val) = query_map.get("_method") {
            if let Some(m) = parse_override_method(val) {
                return (m, req);
            }
        }
    }

    // 3. Check application/x-www-form-urlencoded body for _method=...
    let is_form = req
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| {
            ct.to_ascii_lowercase()
                .starts_with("application/x-www-form-urlencoded")
        })
        .unwrap_or(false);

    if is_form {
        let (parts, body) = req.into_parts();
        if let Ok(bytes) = axum::body::to_bytes(body, 2 * 1024 * 1024).await {
            let mut detected = Method::POST;
            if let Ok(body_str) = std::str::from_utf8(&bytes) {
                let form_map = yav_router::parse_query_string(body_str);
                if let Some(val) = form_map.get("_method") {
                    if let Some(m) = parse_override_method(val) {
                        detected = m;
                    }
                }
            }
            let rebuilt = Request::from_parts(parts, axum::body::Body::from(bytes));
            return (detected, rebuilt);
        } else {
            let rebuilt = Request::from_parts(parts, axum::body::Body::empty());
            return (Method::POST, rebuilt);
        }
    }

    (Method::POST, req)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handler::html_response;
    use axum::http::StatusCode;
    use tower::ServiceExt;

    #[test]
    fn test_safe_static_output_dir_normal_routes() {
        let root = PathBuf::from("dist");
        assert_eq!(
            safe_static_output_dir(&root, "/about"),
            Some(root.join("about"))
        );
        assert_eq!(
            safe_static_output_dir(&root, "/docs/getting-started"),
            Some(root.join("docs").join("getting-started"))
        );
        assert_eq!(safe_static_output_dir(&root, "/"), Some(root.clone()));
    }

    #[test]
    fn test_safe_static_output_dir_rejects_traversal() {
        let root = PathBuf::from("dist");
        for attack in [
            "/../outside",
            "/docs/../../etc/passwd",
            "/%2e%2e/outside",
            "/%2e%2e%2foutside",
            "/..\\outside",
            "/C:Windows/System32",
            "/foo\\..\\..\\bar",
        ] {
            assert!(
                safe_static_output_dir(&root, attack).is_none(),
                "traversal payload was accepted: {attack}"
            );
        }
    }

    #[test]
    fn test_safe_static_output_dir_rejects_invalid_windows_names() {
        let root = PathBuf::from("dist");
        for bad in ["/con", "/NUL", "/aux", "/%00", "/bad%ZZ", "/%2e%2e"] {
            assert!(
                safe_static_output_dir(&root, bad).is_none(),
                "invalid component was accepted: {bad}"
            );
        }
        // Invalid filename characters are neutralised, trailing dots trimmed.
        assert_eq!(
            safe_static_output_dir(&root, "/file?"),
            Some(root.join("file_"))
        );
        assert_eq!(
            safe_static_output_dir(&root, "/hello.world."),
            Some(root.join("hello.world"))
        );
    }

    #[test]
    fn test_yav_app_builder_defaults() {
        let app = YavApp::new();
        assert_eq!(app.port, 3000);
        assert_eq!(app.host, "127.0.0.1");
        assert!(app.static_dir.is_none());
        assert!(app.routes.is_empty());
    }

    #[test]
    fn test_yav_app_builder_custom() {
        let app = YavApp::new()
            .port(8080)
            .host("0.0.0.0")
            .static_dir("public_assets");

        assert_eq!(app.port, 8080);
        assert_eq!(app.host, "0.0.0.0");
        assert_eq!(app.static_dir, Some(PathBuf::from("public_assets")));
    }

    #[test]
    fn test_app_route_registration() {
        let app = YavApp::new()
            .get("/", |_req| async { html_response(StatusCode::OK, "Home") })
            .post("/submit", |_req| async {
                html_response(StatusCode::CREATED, "Done")
            })
            .put("/update", |_req| async {
                html_response(StatusCode::OK, "Updated")
            })
            .delete("/item", |_req| async {
                html_response(StatusCode::NO_CONTENT, "")
            })
            .patch("/patch", |_req| async {
                html_response(StatusCode::OK, "Patched")
            });

        assert_eq!(app.routes.len(), 5);
        assert_eq!(app.routes[0].path, "/");
        assert_eq!(app.routes[0].method, Method::GET);
        assert_eq!(app.routes[1].path, "/submit");
        assert_eq!(app.routes[1].method, Method::POST);
    }

    #[test]
    fn test_into_router_creates_router() {
        let app = YavApp::new()
            .static_dir("public")
            .get("/", |_req| async { html_response(StatusCode::OK, "Index") })
            .post("/items", |_req| async {
                html_response(StatusCode::CREATED, "Created")
            });

        // into_router must successfully build the router without panicking
        let _router = app.into_router();
    }

    #[test]
    fn test_multiple_methods_on_same_path() {
        let app = YavApp::new()
            .get("/users", |_req| async {
                html_response(StatusCode::OK, "List")
            })
            .post("/users", |_req| async {
                html_response(StatusCode::CREATED, "Create")
            });

        // Must successfully merge multiple methods for the same path
        let _router = app.into_router();
    }

    #[tokio::test]
    async fn test_boxed_handler_execution() {
        let handler =
            BoxedHandler::new(|_req| async { html_response(StatusCode::OK, "hello from handler") });

        let req = Request::builder()
            .uri("/test")
            .body(axum::body::Body::empty())
            .expect("build request");

        let response = handler.call(req).await;
        assert_eq!(response.status(), StatusCode::OK);

        let body_bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("read body");
        assert_eq!(body_bytes.as_ref(), b"hello from handler");
    }

    #[tokio::test]
    async fn test_boxed_handler_from_zero_arg() {
        let handler = BoxedHandler::from_zero_arg(|| async {
            html_response(StatusCode::ACCEPTED, "zero args")
        });

        let req = Request::builder()
            .uri("/zero")
            .body(axum::body::Body::empty())
            .expect("build request");

        let response = handler.call(req).await;
        assert_eq!(response.status(), StatusCode::ACCEPTED);
    }

    #[test]
    fn test_route_normalization_colon_to_curly() {
        let route = AppRoute::new("/users/:id/posts/*slug", Method::GET, |_req| async {
            html_response(StatusCode::OK, "ok")
        });
        assert_eq!(route.path, "/users/{id}/posts/{*slug}");
    }

    #[tokio::test]
    async fn test_built_in_healthz_routes() {
        use tower::ServiceExt;
        let app = YavApp::new();
        let router = app.into_router();

        let req = Request::builder()
            .uri("/health")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp = router.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let req_z = Request::builder()
            .uri("/healthz")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp_z = router.clone().oneshot(req_z).await.unwrap();
        assert_eq!(resp_z.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_rate_limiter_middleware_in_app() {
        use tower::ServiceExt;
        let config = crate::rate_limit::RateLimitConfig::new()
            .limit_per_window(1)
            .window_duration(std::time::Duration::from_secs(60));

        let app = YavApp::new().rate_limit(config).get("/test", |_req| async {
            html_response(StatusCode::OK, "allowed")
        });

        let router = app.into_router();

        // 1st request -> 200 OK
        let req1 = Request::builder()
            .uri("/test")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp1 = router.clone().oneshot(req1).await.unwrap();
        assert_eq!(resp1.status(), StatusCode::OK);

        // 2nd request -> 429 Too Many Requests
        let req2 = Request::builder()
            .uri("/test")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp2 = router.oneshot(req2).await.unwrap();
        assert_eq!(resp2.status(), StatusCode::TOO_MANY_REQUESTS);
    }

    #[tokio::test]
    async fn test_built_in_metrics_endpoint() {
        use tower::ServiceExt;
        let app = YavApp::new().get("/ping", |_req| async {
            html_response(StatusCode::OK, "pong")
        });
        let router = app.into_router();

        // Call /ping
        let req_ping = Request::builder()
            .uri("/ping")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp_ping = router.clone().oneshot(req_ping).await.unwrap();
        assert_eq!(resp_ping.status(), StatusCode::OK);

        // Call /metrics
        let req_metrics = Request::builder()
            .uri("/metrics")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp_metrics = router.oneshot(req_metrics).await.unwrap();
        assert_eq!(resp_metrics.status(), StatusCode::OK);

        let body_bytes = axum::body::to_bytes(resp_metrics.into_body(), usize::MAX)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
        assert!(json["total_requests"].as_u64().unwrap() >= 1);
    }

    #[tokio::test]
    async fn test_app_state_and_extension() {
        use tower::ServiceExt;

        #[derive(Clone)]
        struct DbConfig {
            connection_string: String,
        }

        let app = YavApp::new()
            .state(DbConfig {
                connection_string: "postgres://localhost/test".into(),
            })
            .get("/db", |req: Request| async move {
                let db = req
                    .extensions()
                    .get::<DbConfig>()
                    .expect("DbConfig must be in extensions");
                html_response(StatusCode::OK, db.connection_string.clone())
            });

        let router = app.into_router();
        let req = Request::builder()
            .uri("/db")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp = router.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), b"postgres://localhost/test");
    }

    #[test]
    fn test_app_route_groups() {
        let app = YavApp::new()
            .get("/", |_req| async { html_response(StatusCode::OK, "Home") })
            .group("/api/v1", |api| {
                api.get("/users", |_req| async {
                    html_response(StatusCode::OK, "Users")
                })
                .post("/users", |_req| async {
                    html_response(StatusCode::CREATED, "Create User")
                })
            })
            .group("admin", |admin| {
                admin.get("/", |_req| async {
                    html_response(StatusCode::OK, "Admin Dashboard")
                })
            });

        let paths: Vec<&str> = app.routes.iter().map(|r| r.path.as_str()).collect();
        assert!(paths.contains(&"/"));
        assert!(paths.contains(&"/api/v1/users"));
        assert!(paths.contains(&"/admin"));
    }

    #[tokio::test]
    async fn test_app_openapi_helper() {
        let spec = crate::openapi::OpenApiSpec::new("Test API", "1.0.0").endpoint(
            "/items",
            "GET",
            "List items",
            "items",
        );

        let app = YavApp::new().openapi("/docs", spec);
        let router = app.into_router();

        // 1. Check openapi.json
        let req_json = Request::builder()
            .uri("/docs/openapi.json")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp_json = router.clone().oneshot(req_json).await.unwrap();
        assert_eq!(resp_json.status(), StatusCode::OK);
        let body_json = axum::body::to_bytes(resp_json.into_body(), usize::MAX)
            .await
            .unwrap();
        assert!(std::str::from_utf8(&body_json)
            .unwrap()
            .contains("Test API"));

        // 2. Check Scalar viewer
        let req_scalar = Request::builder()
            .uri("/docs")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp_scalar = router.clone().oneshot(req_scalar).await.unwrap();
        assert_eq!(resp_scalar.status(), StatusCode::OK);

        // 3. Check Swagger viewer
        let req_swagger = Request::builder()
            .uri("/docs/swagger")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp_swagger = router.oneshot(req_swagger).await.unwrap();
        assert_eq!(resp_swagger.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_app_i18n_integration() {
        let i18n = yav_core::I18n::new("en")
            .supported_locales(["en", "es"])
            .add_translation("en", "hello", "Hello!")
            .add_translation("es", "hello", "¡Hola!");

        let app = YavApp::new()
            .i18n(i18n)
            .get("/greeting", |req: Request| async move {
                let ctx = crate::action::RouteContext::from_request(&req);
                html_response(StatusCode::OK, ctx.t("hello"))
            });

        let router = app.into_router();

        let req_es = Request::builder()
            .uri("/greeting")
            .header("accept-language", "es-ES,es;q=0.9")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp_es = router.oneshot(req_es).await.unwrap();
        assert_eq!(resp_es.status(), StatusCode::OK);
        let body_es = axum::body::to_bytes(resp_es.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(std::str::from_utf8(&body_es).unwrap(), "¡Hola!");
    }

    #[tokio::test]
    async fn test_app_session_auto_commit_and_route_context() {
        let app = YavApp::new()
            .csrf_protection(crate::middleware::CsrfConfig::disabled())
            .session(crate::session::SessionConfig::new().cookie_name("_my_sid"))
            .session_secret(b"yav_app_test_secret_32_bytes_long!".to_vec())
            .post("/api/login", |req: Request| async move {
                let ctx = crate::action::RouteContext::from_request(&req);
                let session = ctx.session().expect("session must be initialized");
                session.set("user", "charlie");
                html_response(StatusCode::OK, "logged in")
            })
            .get("/api/me", |req: Request| async move {
                let ctx = crate::action::RouteContext::from_request(&req);
                let username = ctx
                    .session()
                    .and_then(|s| s.get("user"))
                    .unwrap_or_else(|| "guest".to_string());
                html_response(StatusCode::OK, username)
            });

        let router = app.into_router();

        // 1. Post to login
        let req1 = Request::builder()
            .method("POST")
            .uri("/api/login")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp1 = router.clone().oneshot(req1).await.unwrap();
        assert_eq!(resp1.status(), StatusCode::OK);

        let set_cookie = resp1
            .headers()
            .get(axum::http::header::SET_COOKIE)
            .expect("Session must auto-commit Set-Cookie header");
        let cookie_str = set_cookie.to_str().unwrap();
        assert!(cookie_str.starts_with("_my_sid="));

        // 2. Query /api/me with cookie
        let cookie_val = cookie_str.split(';').next().unwrap();
        let req2 = Request::builder()
            .uri("/api/me")
            .header(axum::http::header::COOKIE, cookie_val)
            .body(axum::body::Body::empty())
            .unwrap();
        let resp2 = router.oneshot(req2).await.unwrap();
        assert_eq!(resp2.status(), StatusCode::OK);
        let body2 = axum::body::to_bytes(resp2.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(std::str::from_utf8(&body2).unwrap(), "charlie");
    }

    #[tokio::test]
    async fn test_app_custom_middleware_and_not_found_handler() {
        let app = YavApp::new()
            .middleware(
                |req: axum::extract::Request, next: axum::middleware::Next| async move {
                    let mut resp = next.run(req).await;
                    resp.headers_mut().insert(
                        axum::http::HeaderName::from_static("x-custom-mw"),
                        axum::http::HeaderValue::from_static("applied"),
                    );
                    resp
                },
            )
            .not_found_handler(|_req| async {
                html_response(StatusCode::NOT_FOUND, "<h1>Custom 404</h1>")
            })
            .get("/ok", |_req| async {
                html_response(StatusCode::OK, "all good")
            });

        let router = app.into_router();

        // Check normal route has custom middleware
        let req1 = Request::builder()
            .uri("/ok")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp1 = router.clone().oneshot(req1).await.unwrap();
        assert_eq!(resp1.status(), StatusCode::OK);
        assert_eq!(
            resp1
                .headers()
                .get("x-custom-mw")
                .unwrap()
                .to_str()
                .unwrap(),
            "applied"
        );

        // Check 404 route uses custom not_found_handler and has middleware
        let req2 = Request::builder()
            .uri("/does-not-exist")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp2 = router.oneshot(req2).await.unwrap();
        assert_eq!(resp2.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            resp2
                .headers()
                .get("x-custom-mw")
                .unwrap()
                .to_str()
                .unwrap(),
            "applied"
        );
        let body2 = axum::body::to_bytes(resp2.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(std::str::from_utf8(&body2).unwrap(), "<h1>Custom 404</h1>");
    }

    #[tokio::test]
    async fn test_http_method_override_and_ctx_handlers() {
        let app = YavApp::new()
            .csrf_protection(crate::middleware::CsrfConfig::disabled())
            .get("/zero", || async {
                html_response(StatusCode::OK, "zero-arg")
            })
            .get_ctx("/users/:id", |ctx| async move {
                let id = ctx.param("id").unwrap_or("0");
                html_response(StatusCode::OK, format!("user:{id}"))
            })
            .delete_ctx("/items/:id", |ctx| async move {
                let id = ctx.param("id").unwrap_or("0");
                html_response(StatusCode::OK, format!("deleted:{id}"))
            })
            .put_ctx("/items/:id", |ctx| async move {
                let id = ctx.param("id").unwrap_or("0");
                html_response(StatusCode::OK, format!("updated:{id}"))
            });

        let router = app.into_router();

        // 1. Zero-arg handler
        let req_zero = Request::builder()
            .uri("/zero")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp_zero = router.clone().oneshot(req_zero).await.unwrap();
        assert_eq!(resp_zero.status(), StatusCode::OK);

        // 2. Context handler
        let req_ctx = Request::builder()
            .uri("/users/42")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp_ctx = router.clone().oneshot(req_ctx).await.unwrap();
        let body_ctx = axum::body::to_bytes(resp_ctx.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(&body_ctx[..], b"user:42");

        // 3. Form POST with _method=DELETE
        let req_del = Request::builder()
            .method("POST")
            .uri("/items/99")
            .header(
                axum::http::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(axum::body::Body::from("_method=DELETE&confirm=yes"))
            .unwrap();
        let resp_del = router.clone().oneshot(req_del).await.unwrap();
        assert_eq!(resp_del.status(), StatusCode::OK);
        let body_del = axum::body::to_bytes(resp_del.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(&body_del[..], b"deleted:99");

        // 4. POST with X-HTTP-Method-Override: PUT
        let req_put = Request::builder()
            .method("POST")
            .uri("/items/77")
            .header("x-http-method-override", "PUT")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp_put = router.oneshot(req_put).await.unwrap();
        assert_eq!(resp_put.status(), StatusCode::OK);
        let body_put = axum::body::to_bytes(resp_put.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(&body_put[..], b"updated:77");
    }

    #[tokio::test]
    async fn test_dispatch_in_process_and_error_boundary() {
        let app = YavApp::new()
            .get("/hello", || async {
                html_response(StatusCode::OK, "<h1>Hello in-process</h1>")
            })
            .route(
                "/boom",
                Method::GET,
                BoxedHandler::from_zero_arg(|| async {
                    html_response(StatusCode::INTERNAL_SERVER_ERROR, "raw panic")
                })
                .with_error_boundary(|status| {
                    html_response(status, format!("Handled error: {}", status.as_u16()))
                }),
            );

        let router = app.into_router();
        let ok = dispatch_router(&router, Method::GET, "/hello", &[], Vec::new())
            .await
            .unwrap();
        assert_eq!(ok.status, StatusCode::OK);
        assert_eq!(
            std::str::from_utf8(&ok.body).unwrap(),
            "<h1>Hello in-process</h1>"
        );

        let boom = dispatch_router(&router, Method::GET, "/boom", &[], Vec::new())
            .await
            .unwrap();
        assert_eq!(boom.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            std::str::from_utf8(&boom.body).unwrap(),
            "Handled error: 500"
        );
    }

    #[tokio::test]
    async fn test_with_streaming_loading_emits_shell_and_resolved_chunk() {
        let handler = BoxedHandler::from_zero_arg(|| async {
            html_response(StatusCode::OK, "<main>Loaded Data</main>")
        })
        .with_streaming_loading(|| {
            yav_core::Node::Element(
                yav_core::Element::new("div").child(yav_core::Node::text("Loading skeleton...")),
            )
        });

        let req = Request::builder()
            .method(Method::GET)
            .uri("/slow")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp = handler.call(req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = std::str::from_utf8(&bytes).unwrap();
        assert!(body.contains("Loading skeleton..."));
        assert!(body.contains("<main>Loaded Data</main>"));
        assert!(body.contains("yav-loading-root"));
    }

    #[tokio::test]
    async fn test_export_static_with_csrf_dynamic_paths_custom_seo_and_skip_non_html() {
        #[derive(Clone)]
        struct SiteTitle(String);

        let dir = std::env::temp_dir().join(format!("yav_ssg_adv_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let app = YavApp::new()
            .state(SiteTitle("Yav Native SEO".to_string()))
            .seo(
                crate::seo::SiteSeo::new("https://yav.rs")
                    .site_name("Yav Studio")
                    .title_template("%s | Yav Studio")
                    .default_description("Fast Rust SSR & SSG"),
            )
            .get("/", || async {
                let st = yav_core::use_state::<SiteTitle>().unwrap();
                crate::handler::HtmlPage::new(yav_core::Node::Element(
                    yav_core::Element::new("h1").child(yav_core::Node::text(st.0)),
                ))
                .title("Home")
            })
            .get_with("/dashboard", |csrf: crate::forms::CsrfToken| async move {
                crate::handler::HtmlPage::new(yav_core::Node::text(csrf.as_str()))
                    .title("Dashboard")
                    .noindex()
            })
            .get("/blog/:slug", |req: Request| async move {
                let ctx = crate::action::RouteContext::from_request(&req);
                let slug = ctx.param("slug").unwrap_or("unknown").to_string();
                crate::handler::HtmlPage::new(yav_core::Node::text(format!("Post: {slug}")))
                    .title(format!("Post {slug}"))
            })
            .static_paths("/blog/:slug", || async {
                vec![static_param("slug", "rust-ssg")]
            })
            .get("/redirect-me", || async { crate::handler::redirect("/") })
            .get("/api/raw", || async {
                crate::handler::json_response(StatusCode::OK, &serde_json::json!({"ok": true}))
            })
            .get("/sitemap.xml", || async {
                crate::seo::Sitemap::new()
                    .add(crate::seo::SitemapEntry::new("https://yav.rs/custom"))
            })
            .get("/robots.txt", || async {
                crate::seo::RobotsTxt::new()
                    .user_agent("*", ["/"], ["/dashboard"])
                    .sitemap("https://yav.rs/sitemap.xml")
            })
            .not_found_handler(|| async {
                let st = yav_core::use_state::<SiteTitle>().unwrap();
                crate::handler::HtmlPage::new(yav_core::Node::text(format!("404 on {}", st.0)))
                    .status(StatusCode::NOT_FOUND)
                    .title("Not Found")
            });

        let report = app
            .export_static_with_options(&dir, &ExportOptions::new("https://yav.rs"))
            .await
            .expect("export_static_with_options succeeds");

        assert!(report.exported_routes.contains(&"/".to_string()));
        assert!(report.exported_routes.contains(&"/dashboard".to_string()));
        assert!(report
            .exported_routes
            .contains(&"/blog/rust-ssg".to_string()));
        assert!(!report.exported_routes.contains(&"/redirect-me".to_string()));
        assert!(!report.exported_routes.contains(&"/api/raw".to_string()));
        assert!(report.wrote_404);
        assert!(report.custom_sitemap_written);
        assert!(report.custom_robots_written);

        // Home page has auto-injected canonical, title template, OG tags
        let index_html = std::fs::read_to_string(dir.join("index.html")).unwrap();
        assert!(index_html.contains("<title>Home | Yav Studio</title>"));
        assert!(index_html.contains(r#"<link rel="canonical" href="https://yav.rs/" />"#));
        assert!(index_html.contains(r#"<meta property="og:site_name" content="Yav Studio" />"#));

        // CsrfToken extractor succeeded without 500 error
        let dash_html = std::fs::read_to_string(dir.join("dashboard/index.html")).unwrap();
        assert!(!dash_html.contains("Session middleware missing"));
        assert!(dash_html.contains("noindex"));

        // Dynamic route was rendered with RouteParams
        let blog_html = std::fs::read_to_string(dir.join("blog/rust-ssg/index.html")).unwrap();
        assert!(blog_html.contains("Post: rust-ssg"));

        // Custom sitemap.xml and robots.txt were written as files, NOT directories!
        assert!(dir.join("sitemap.xml").is_file());
        assert!(dir.join("robots.txt").is_file());
        assert!(std::fs::read_to_string(dir.join("sitemap.xml"))
            .unwrap()
            .contains("https://yav.rs/custom"));

        // Redirect and non-HTML JSON endpoint were cleanly skipped
        assert!(!dir.join("redirect-me/index.html").exists());
        assert!(!dir.join("api/raw/index.html").exists());

        // 404 had state injected
        let nf_html = std::fs::read_to_string(dir.join("404.html")).unwrap();
        assert!(nf_html.contains("404 on Yav Native SEO"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
