//! Static asset serving with automatic MIME detection and path traversal protection.
//!
//! Provides utilities to safely resolve paths inside a static asset root
//! directory, detect MIME types, and serve static assets over HTTP.

use crate::error::YavError;
use axum::{
    body::Body,
    http::{header, Method, StatusCode},
    response::{IntoResponse, Response},
};
use std::path::{Component, Path, PathBuf};

/// Determine the MIME `Content-Type` for a file based on its file extension.
///
/// Returns standard MIME types with charset attributes for text files.
/// Falls back to `application/octet-stream` for unrecognized extensions.
pub fn mime_type_for_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());

    match ext.as_deref() {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("wasm") => "application/wasm",
        Some("txt") => "text/plain; charset=utf-8",
        Some("pdf") => "application/pdf",
        Some("xml") => "application/xml",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        _ => "application/octet-stream",
    }
}

/// Decode `%XX` escapes in a URL path before any security check.
///
/// `Uri::path()` exposes the *encoded* path. Without decoding, `%2e%2e/secret`,
/// `%2f`, `%00` and similar encodings bypass the parent-directory, dotfile and
/// NUL-byte checks entirely. A stray `%` that is not a valid escape is kept
/// literally so unusual (but legitimate) filenames still resolve.
///
/// Returns `None` when decoding produces invalid UTF-8 or control characters.
pub fn decode_url_path(path: &str) -> Option<String> {
    yav_core::url_util::decode_url_path_safe(path)
}

/// Returns `true` when a path component is a hidden file/directory that must
/// never be served (`.env`, `.git`, `.htaccess`, …).
///
/// `/.well-known/` is intentionally allowed: it is required for ACME HTTP-01
/// challenges, OAuth metadata and other standard discovery endpoints.
fn is_forbidden_dot_component(component: &std::ffi::OsStr) -> bool {
    let Some(name) = component.to_str() else {
        return true;
    };
    if name.contains(':') {
        // Block Windows Alternate Data Streams (`secret.txt::$DATA`) and drive prefixes.
        return true;
    }
    if name.starts_with('.') && name != "." && name != ".." && name != ".well-known" {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    const FORBIDDEN_EXTS: &[&str] = &[
        ".db", ".sqlite", ".sqlite3", ".wal", ".shm", ".pem", ".key", ".p12", ".pfx", ".env",
    ];
    FORBIDDEN_EXTS.iter().any(|ext| lower.ends_with(ext))
}

/// Safely resolve a request path relative to a base directory, preventing path traversal attacks.
///
/// Rejects:
/// - Paths containing null bytes (`\0`), including percent-encoded ones
/// - Hidden files/dot-directories (except `.well-known`)
/// - Directory traversal components (`..`), including percent-encoded ones
/// - Absolute paths or drive prefixes
/// - Symlinks escaping the base directory
///
/// # Errors
/// Returns [`YavError::BadRequest`] if any traversal attempt is detected.
pub fn resolve_static_path(base_dir: &Path, request_path: &str) -> Result<PathBuf, YavError> {
    // Decode first, then validate: encoded traversal must not slip through.
    let decoded = decode_url_path(request_path).ok_or_else(|| {
        YavError::BadRequest("Invalid static file path: malformed percent-encoding".to_string())
    })?;

    if decoded.contains('\0') {
        return Err(YavError::BadRequest(
            "Invalid static file path: contains null byte".to_string(),
        ));
    }

    // Normalize Windows backslashes and strip leading forward slashes
    let normalized = decoded.replace('\\', "/");
    let trimmed = normalized.trim_start_matches('/');

    let rel_path = Path::new(trimmed);

    // Inspect individual path components
    for comp in rel_path.components() {
        match comp {
            Component::ParentDir => {
                return Err(YavError::BadRequest(
                    "Path traversal detected: parent directory references ('..') are forbidden"
                        .to_string(),
                ));
            }
            Component::Prefix(_) | Component::RootDir => {
                return Err(YavError::BadRequest(
                    "Path traversal detected: absolute paths are forbidden".to_string(),
                ));
            }
            Component::Normal(name) if is_forbidden_dot_component(name) => {
                return Err(YavError::BadRequest(
                    "Access denied: hidden files and directories are not served".to_string(),
                ));
            }
            _ => {}
        }
    }

    let full_path = base_dir.join(rel_path);

    // Strict canonicalization check when target exists on disk (including symlinks)
    if full_path.exists() || full_path.symlink_metadata().is_ok() {
        let canonical_base = base_dir
            .canonicalize()
            .map_err(|_| YavError::BadRequest("Invalid static base directory".to_string()))?;
        match full_path.canonicalize() {
            Ok(canonical_full) => {
                if !canonical_full.starts_with(&canonical_base) {
                    return Err(YavError::BadRequest(
                        "Path traversal detected: target path escapes base directory".to_string(),
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                // Broken symlink inside `base_dir`: verify parent resolves inside `base_dir`, then return 404.
                if let Some(parent) = full_path.parent() {
                    if let Ok(canonical_parent) = parent.canonicalize() {
                        if !canonical_parent.starts_with(&canonical_base) {
                            return Err(YavError::BadRequest(
                                "Path traversal detected: target path escapes base directory"
                                    .to_string(),
                            ));
                        }
                    }
                }
                return Err(YavError::NotFound);
            }
            Err(_) => {
                return Err(YavError::BadRequest(
                    "Invalid or unresolvable static file path".to_string(),
                ));
            }
        }
    }

    Ok(full_path)
}

/// Asynchronously serve a static file from `base_dir` given a relative `request_path`.
/// Parse an HTTP `Range: bytes=start-end` header.
pub fn parse_range_header(range: &str, total_len: usize) -> Option<(usize, usize)> {
    if total_len == 0 {
        return None;
    }
    let trimmed = range.trim();
    let bytes_part = trimmed.strip_prefix("bytes=")?;
    // Only support single range
    let first_range = bytes_part.split(',').next()?.trim();
    let (start_str, end_str) = first_range.split_once('-')?;
    if start_str.is_empty() {
        // Suffix range: -500 (last 500 bytes)
        let suffix_len: usize = end_str.parse().ok()?;
        if suffix_len == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix_len);
        let end = total_len - 1;
        Some((start, end))
    } else if end_str.is_empty() {
        // Range: 500-
        let start: usize = start_str.parse().ok()?;
        if start >= total_len {
            return None;
        }
        Some((start, total_len - 1))
    } else {
        // Range: 0-499
        let start: usize = start_str.parse().ok()?;
        let end: usize = end_str.parse().ok()?;
        if start > end || start >= total_len {
            return None;
        }
        let clamped_end = end.min(total_len - 1);
        Some((start, clamped_end))
    }
}

/// Asynchronously serve a static file from disk.
///
/// Checks path traversal, verifies file existence, reads content asynchronously,
/// sets `Content-Type`, `Content-Length`, `Accept-Ranges: bytes`, and handles partial content
/// if a valid `Range` header is present.
///
/// # Errors
/// Returns [`YavError::BadRequest`] if traversal is attempted.
/// Returns [`YavError::NotFound`] if the file does not exist or is a directory.
/// Returns [`YavError::Internal`] if an I/O error occurs.
pub async fn serve_static_file(base_dir: &Path, request_path: &str) -> Result<Response, YavError> {
    serve_static_file_with_range(base_dir, request_path, None).await
}

/// Asynchronously serve a static file with optional HTTP `Range` header support.
pub async fn serve_static_file_with_range(
    base_dir: &Path,
    request_path: &str,
    range_header: Option<&str>,
) -> Result<Response, YavError> {
    serve_static_file_with_encoding(base_dir, request_path, range_header, None).await
}

fn client_accepts_encoding(accept_encoding: &str, encoding: &str) -> bool {
    for part in accept_encoding.split(',') {
        let mut subparts = part.split(';');
        let enc_name = subparts.next().unwrap_or("").trim();
        if enc_name.eq_ignore_ascii_case(encoding) || enc_name == "*" {
            if let Some(param) = subparts.next() {
                let trimmed = param.trim();
                if let Some(val) = trimmed.strip_prefix("q=") {
                    if let Ok(q) = val.trim().parse::<f32>() {
                        if q <= 0.0 {
                            return false;
                        }
                    }
                }
            }
            return true;
        }
    }
    false
}

async fn is_safe_precompressed_path(base_dir: &Path, candidate: &Path) -> bool {
    if !tokio::fs::metadata(candidate)
        .await
        .is_ok_and(|m| m.is_file())
    {
        return false;
    }
    match (
        tokio::fs::canonicalize(base_dir).await,
        tokio::fs::canonicalize(candidate).await,
    ) {
        (Ok(cb), Ok(cf)) => cf.starts_with(&cb),
        _ => false,
    }
}

/// Returns `true` if `If-None-Match` matches `etag` (handles weak ETags `W/"..."`, comma lists, and `*`).
pub fn etag_matches_if_none_match(if_none_match: &str, etag: &str) -> bool {
    let target = etag.strip_prefix("W/").unwrap_or(etag).trim();
    for part in if_none_match.split(',') {
        let candidate = part.trim();
        if candidate == "*" {
            return true;
        }
        let norm = candidate.strip_prefix("W/").unwrap_or(candidate).trim();
        if norm == target {
            return true;
        }
    }
    false
}

/// Asynchronously serve a static file with optional HTTP `Range` header and `Accept-Encoding` pre-compressed support.
///
/// If the client accepts `br` or `gzip` encoding and a corresponding `.br` or `.gz` pre-compressed file exists,
/// it is served directly with `Content-Encoding`.
pub async fn serve_static_file_with_encoding(
    base_dir: &Path,
    request_path: &str,
    range_header: Option<&str>,
    accept_encoding: Option<&str>,
) -> Result<Response, YavError> {
    serve_static_file_full(base_dir, request_path, range_header, accept_encoding, None).await
}

/// Asynchronously serve a static file with `Range`, pre-compressed `Accept-Encoding`, and
/// `If-None-Match` (`304 Not Modified`) support.
pub async fn serve_static_file_full(
    base_dir: &Path,
    request_path: &str,
    range_header: Option<&str>,
    accept_encoding: Option<&str>,
    if_none_match: Option<&str>,
) -> Result<Response, YavError> {
    let file_path = resolve_static_path(base_dir, request_path)?;

    if !tokio::fs::metadata(&file_path)
        .await
        .is_ok_and(|m| m.is_file())
    {
        return Err(YavError::NotFound);
    }

    let mime = mime_type_for_path(&file_path);

    // Check for pre-compressed assets (.br or .gz) if no byte-range is requested
    let (actual_file, content_encoding) = if range_header.is_none() {
        if let Some(enc) = accept_encoding {
            let mut br_os = file_path.as_os_str().to_os_string();
            br_os.push(".br");
            let br_path = PathBuf::from(br_os);

            let mut gz_os = file_path.as_os_str().to_os_string();
            gz_os.push(".gz");
            let gz_path = PathBuf::from(gz_os);

            if client_accepts_encoding(enc, "br")
                && is_safe_precompressed_path(base_dir, &br_path).await
            {
                (br_path, Some("br"))
            } else if client_accepts_encoding(enc, "gzip")
                && is_safe_precompressed_path(base_dir, &gz_path).await
            {
                (gz_path, Some("gzip"))
            } else {
                (file_path.clone(), None)
            }
        } else {
            (file_path.clone(), None)
        }
    } else {
        (file_path.clone(), None)
    };

    let meta = tokio::fs::metadata(&actual_file)
        .await
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => YavError::NotFound,
            std::io::ErrorKind::PermissionDenied => {
                YavError::Internal("Permission denied reading static file".to_string())
            }
            _ => YavError::Internal(format!("Failed to stat static file: {}", err)),
        })?;

    /// Threshold above which full-file responses are streamed in 64 KB chunks instead of read into RAM.
    const STREAM_THRESHOLD_BYTES: usize = 1024 * 1024;
    /// Maximum byte-range slice read into RAM at once (16 MB) to prevent OOM DoS.
    const MAX_RANGE_READ_BYTES: usize = 16 * 1024 * 1024;
    let total_len = usize::try_from(meta.len()).unwrap_or(usize::MAX);

    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let enc_tag = content_encoding.unwrap_or("id");
    let file_etag = format!("W/\"{:x}-{:x}-{enc_tag}\"", meta.len(), mtime_secs);

    let is_fingerprinted = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|name| {
            // Zero-allocation check for `name.<6..32 hex>.ext` or `name-<6..32 hex>.ext`
            if let Some((stem, _ext)) = name.rsplit_once('.') {
                if let Some((_, hash)) = stem.rsplit_once(['.', '-']) {
                    if (6..=32).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_hexdigit())
                    {
                        return true;
                    }
                }
            }
            false
        })
        .unwrap_or(false);

    let cache_control = if is_fingerprinted {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=3600"
    };

    // Short-circuit conditional GET with 304 Not Modified before reading file bytes.
    if range_header.is_none() {
        if let Some(inm) = if_none_match {
            if etag_matches_if_none_match(inm, &file_etag) {
                let mut builder = Response::builder()
                    .status(StatusCode::NOT_MODIFIED)
                    .header(header::ETAG, file_etag)
                    .header(header::CACHE_CONTROL, cache_control)
                    .header(header::VARY, "Accept-Encoding");
                if let Some(enc) = content_encoding {
                    builder = builder.header(header::CONTENT_ENCODING, enc);
                }
                return builder
                    .body(Body::empty())
                    .map_err(|e| YavError::Internal(format!("Failed to build 304 response: {e}")));
            }
        }
    }

    let range_bounds = range_header.and_then(|r| parse_range_header(r, total_len));

    let (status, response_body, content_len, content_range_val) =
        if let Some((start, end)) = range_bounds {
            use tokio::io::{AsyncReadExt, AsyncSeekExt};
            let slice_len = (end - start + 1).min(MAX_RANGE_READ_BYTES);
            let actual_end = start + slice_len - 1;
            let mut file = tokio::fs::File::open(&actual_file)
                .await
                .map_err(|e| YavError::Internal(format!("Failed to open static file: {e}")))?;
            file.seek(std::io::SeekFrom::Start(start as u64))
                .await
                .map_err(|e| YavError::Internal(format!("Failed to seek static file: {e}")))?;
            let mut buf = vec![0u8; slice_len];
            file.read_exact(&mut buf)
                .await
                .map_err(|e| YavError::Internal(format!("Failed to read static range: {e}")))?;
            let len = buf.len();
            (
                StatusCode::PARTIAL_CONTENT,
                Body::from(buf),
                len,
                Some(format!("bytes {start}-{actual_end}/{total_len}")),
            )
        } else if total_len > STREAM_THRESHOLD_BYTES {
            let file = tokio::fs::File::open(&actual_file)
                .await
                .map_err(|e| YavError::Internal(format!("Failed to open static file: {e}")))?;
            let stream = futures_util::stream::unfold(file, |mut f| async move {
                use tokio::io::AsyncReadExt;
                let mut buf = vec![0u8; 64 * 1024];
                match f.read(&mut buf).await {
                    Ok(0) => None,
                    Ok(n) => {
                        buf.truncate(n);
                        Some((Ok::<Vec<u8>, std::io::Error>(buf), f))
                    }
                    Err(e) => Some((Err(e), f)),
                }
            });
            (StatusCode::OK, Body::from_stream(stream), total_len, None)
        } else {
            let contents = tokio::fs::read(&actual_file)
                .await
                .map_err(|err| match err.kind() {
                    std::io::ErrorKind::NotFound => YavError::NotFound,
                    std::io::ErrorKind::PermissionDenied => {
                        YavError::Internal("Permission denied reading static file".to_string())
                    }
                    _ => YavError::Internal(format!("Failed to read static file: {}", err)),
                })?;
            let len = contents.len();
            (StatusCode::OK, Body::from(contents), len, None)
        };

    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, content_len.to_string())
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, cache_control)
        .header(header::ETAG, file_etag)
        .header(header::VARY, "Accept-Encoding");

    // Prevent stored XSS in user-supplied or static SVG files when navigated to directly
    if mime == "image/svg+xml" {
        builder = builder.header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; sandbox",
        );
    }

    if let Some(enc) = content_encoding {
        builder = builder.header(header::CONTENT_ENCODING, enc);
    }

    if let Some(range_val) = content_range_val {
        builder = builder.header(header::CONTENT_RANGE, range_val);
    }

    let response = builder
        .body(response_body)
        .map_err(|e| YavError::Internal(format!("Failed to build response: {}", e)))?;

    Ok(response)
}

/// Create an Axum [`Router`](axum::Router) that serves files from the specified directory.
pub fn static_router(base_dir: PathBuf) -> axum::Router {
    axum::Router::new().fallback(
        move |method: Method, headers: axum::http::HeaderMap, uri: axum::http::Uri| {
            let base = base_dir.clone();
            async move {
                if method == Method::OPTIONS {
                    // Never emit `Access-Control-Allow-Origin: *` from a static
                    // file server: it lets any site read private assets. CORS is
                    // configured explicitly at the application layer instead.
                    return (
                        StatusCode::NO_CONTENT,
                        [
                            (header::ALLOW, "GET, HEAD, OPTIONS"),
                            (header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, OPTIONS"),
                        ],
                        "",
                    )
                        .into_response();
                }
                if method != Method::GET && method != Method::HEAD {
                    return (
                        StatusCode::METHOD_NOT_ALLOWED,
                        [(header::ALLOW, "GET, HEAD")],
                        "Method Not Allowed",
                    )
                        .into_response();
                }
                let path = uri.path();
                let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
                let encoding = headers
                    .get(header::ACCEPT_ENCODING)
                    .and_then(|v| v.to_str().ok());
                let if_none_match = headers
                    .get(header::IF_NONE_MATCH)
                    .and_then(|v| v.to_str().ok());
                match serve_static_file_full(&base, path, range, encoding, if_none_match).await {
                    Ok(mut resp) => {
                        if method == Method::HEAD {
                            *resp.body_mut() = Body::empty();
                        }
                        resp
                    }
                    Err(err) => err.into_response(),
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mime_type_resolution() {
        assert_eq!(
            mime_type_for_path(Path::new("index.html")),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            mime_type_for_path(Path::new("styles/app.css")),
            "text/css; charset=utf-8"
        );
        assert_eq!(
            mime_type_for_path(Path::new("scripts/bundle.js")),
            "application/javascript; charset=utf-8"
        );
        assert_eq!(
            mime_type_for_path(Path::new("data/info.json")),
            "application/json"
        );
        assert_eq!(mime_type_for_path(Path::new("logo.png")), "image/png");
        assert_eq!(mime_type_for_path(Path::new("photo.jpg")), "image/jpeg");
        assert_eq!(mime_type_for_path(Path::new("vector.svg")), "image/svg+xml");
        assert_eq!(mime_type_for_path(Path::new("icon.ico")), "image/x-icon");
        assert_eq!(mime_type_for_path(Path::new("font.woff2")), "font/woff2");
        assert_eq!(
            mime_type_for_path(Path::new("program.wasm")),
            "application/wasm"
        );
        assert_eq!(
            mime_type_for_path(Path::new("unknown.xyz123")),
            "application/octet-stream"
        );
    }

    #[test]
    fn test_static_route_resolution_valid() {
        let base = Path::new("/var/www/public");
        let resolved = resolve_static_path(base, "css/main.css").expect("valid path");
        assert_eq!(resolved, base.join("css/main.css"));

        let leading = resolve_static_path(base, "/js/app.js").expect("leading slash trimmed");
        assert_eq!(leading, base.join("js/app.js"));
    }

    #[test]
    fn test_static_route_resolution_traversal_parent() {
        let base = Path::new("/var/www/public");
        let result = resolve_static_path(base, "../secret.txt");
        assert!(matches!(result, Err(YavError::BadRequest(_))));
    }

    #[test]
    fn test_static_route_resolution_traversal_nested() {
        let base = Path::new("/var/www/public");
        let result = resolve_static_path(base, "images/../../etc/passwd");
        assert!(matches!(result, Err(YavError::BadRequest(_))));
    }

    #[test]
    fn test_static_route_resolution_traversal_windows_backslash() {
        let base = Path::new("C:\\www\\public");
        let result = resolve_static_path(base, r"images\..\..\secret.txt");
        assert!(matches!(result, Err(YavError::BadRequest(_))));
    }

    #[test]
    fn test_static_route_resolution_null_byte() {
        let base = Path::new("/var/www/public");
        let result = resolve_static_path(base, "app\0.js");
        assert!(matches!(result, Err(YavError::BadRequest(_))));
    }

    #[test]
    fn test_static_route_resolution_percent_encoded_traversal() {
        let base = Path::new("/var/www/public");
        for attack in [
            "%2e%2e/secret.txt",
            "images/%2e%2e/%2e%2e/etc/passwd",
            "css%2f..%2f.env",
            "app%00.js",
            "%2e%2e%2F.env",
        ] {
            let result = resolve_static_path(base, attack);
            assert!(
                matches!(result, Err(YavError::BadRequest(_))),
                "encoded attack must be rejected: {attack}"
            );
        }
    }

    #[test]
    fn test_static_route_resolution_percent_decodes_legitimate_paths() {
        let base = Path::new("/var/www/public");
        let resolved = resolve_static_path(base, "/assets/my%20file.png").unwrap();
        assert_eq!(resolved, base.join("assets/my file.png"));
    }

    #[test]
    fn test_static_route_resolution_blocks_dotfiles() {
        let base = Path::new("/var/www/public");
        for hidden in [".env", ".git/config", "assets/.htaccess", ".env.local"] {
            let result = resolve_static_path(base, hidden);
            assert!(
                matches!(result, Err(YavError::BadRequest(_))),
                "hidden path must be rejected: {hidden}"
            );
        }
        // ACME / OAuth discovery must remain reachable.
        assert!(resolve_static_path(base, ".well-known/acme-challenge/token").is_ok());
    }

    #[tokio::test]
    async fn test_serve_static_file_real_file() {
        let temp_dir = std::env::temp_dir().join(format!("yav_test_{}", std::process::id()));
        let _ = tokio::fs::create_dir_all(&temp_dir).await;

        let test_file = temp_dir.join("test.css");
        tokio::fs::write(&test_file, b"body { color: red; }")
            .await
            .expect("write test file");

        let response = serve_static_file(&temp_dir, "test.css")
            .await
            .expect("serve static file");

        assert_eq!(response.status(), StatusCode::OK);
        let ct = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        assert_eq!(ct, "text/css; charset=utf-8");

        let body_bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("read body");
        assert_eq!(body_bytes.as_ref(), b"body { color: red; }");

        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
    }

    #[tokio::test]
    async fn test_serve_static_file_not_found() {
        let temp_dir = std::env::temp_dir();
        let result = serve_static_file(&temp_dir, "non_existent_file_987654.txt").await;
        assert!(matches!(result, Err(YavError::NotFound)));
    }

    #[test]
    fn test_parse_range_header() {
        assert_eq!(parse_range_header("bytes=0-499", 1000), Some((0, 499)));
        assert_eq!(parse_range_header("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_range_header("bytes=-200", 1000), Some((800, 999)));
        assert_eq!(parse_range_header("bytes=0-1500", 1000), Some((0, 999))); // clamped
        assert_eq!(parse_range_header("bytes=1200-", 1000), None); // start >= len
        assert_eq!(parse_range_header("invalid", 1000), None);
    }

    #[tokio::test]
    async fn test_serve_static_file_range_request() {
        let temp_dir = std::env::temp_dir().join(format!("yav_range_test_{}", std::process::id()));
        let _ = tokio::fs::create_dir_all(&temp_dir).await;

        let test_file = temp_dir.join("media.dat");
        tokio::fs::write(&test_file, b"0123456789")
            .await
            .expect("write test file");

        let response = serve_static_file_with_range(&temp_dir, "media.dat", Some("bytes=2-6"))
            .await
            .expect("serve range");

        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok()),
            Some("bytes 2-6/10")
        );
        assert_eq!(
            response
                .headers()
                .get(header::ACCEPT_RANGES)
                .and_then(|v| v.to_str().ok()),
            Some("bytes")
        );

        let body_bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("read body");
        assert_eq!(body_bytes.as_ref(), b"23456");

        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
    }

    #[tokio::test]
    async fn test_static_router_head_and_method_not_allowed() {
        use tower::ServiceExt;
        let temp_dir = std::env::temp_dir().join(format!("yav_head_test_{}", std::process::id()));
        let _ = tokio::fs::create_dir_all(&temp_dir).await;
        let test_file = temp_dir.join("asset.txt");
        tokio::fs::write(&test_file, b"Hello Static File")
            .await
            .expect("write test file");

        let app = static_router(temp_dir.clone());

        // Test HEAD request: headers present, empty body
        let req = axum::http::Request::builder()
            .method("HEAD")
            .uri("/asset.txt")
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers().get(header::CONTENT_LENGTH).unwrap(), "17");
        let body_bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        assert!(body_bytes.is_empty(), "HEAD request must have empty body");

        // Test POST request: 405 Method Not Allowed with Allow header
        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/asset.txt")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(resp.headers().get(header::ALLOW).unwrap(), "GET, HEAD");

        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
    }
}
