//! Static export path sanitization, route parameter substitution, and export configuration types.

use std::{future::Future, path::PathBuf, pin::Pin, sync::Arc};

type ExportBoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Percent-decode a route path. Returns `None` on a malformed escape.
pub(crate) fn percent_decode_path(input: &str) -> Option<String> {
    yav_core::url_util::percent_decode_strict(input)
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
pub(crate) fn safe_static_output_dir(
    out_path: &std::path::Path,
    uri_path: &str,
) -> Option<PathBuf> {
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

pub(crate) fn sanitize_single_segment(raw: &str) -> Option<String> {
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

pub(crate) fn substitute_route_params(pattern: &str, params: &StaticParamsMap) -> String {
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

pub(crate) fn resolve_html_export_target(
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
    Arc<dyn Fn() -> ExportBoxFuture<'static, Vec<StaticParamsMap>> + Send + Sync>;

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
