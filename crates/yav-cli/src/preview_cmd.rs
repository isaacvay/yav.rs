//! Local static CDN preview server (`yav preview`).
//!
//! Serves a static export directory (`dist/` by default) locally with realistic
//! static hosting semantics:
//! - Clean URLs (`/about` -> `dist/about/index.html` or `dist/about.html`)
//! - Pre-compressed `.gz` negotiation when `Accept-Encoding: gzip` is present
//! - Custom `404.html` served with HTTP 404 Not Found status
//! - Evaluates `_redirects` rewrite rules and applies `_headers` rules from `dist/`

use std::path::{Path, PathBuf};
use yav_server::axum::{
    body::Body,
    extract::Request,
    http::{header, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    Router,
};
use yav_server::{mime_type_for_path, resolve_static_path};

/// Parsed rule from a `_redirects` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedirectRule {
    pub from: String,
    pub to: String,
    pub status: u16,
}

/// Parsed rule from a `_headers` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderRule {
    pub pattern: String,
    pub headers: Vec<(String, String)>,
}

/// Parse Cloudflare Pages / Netlify style `_redirects` rules.
#[must_use]
pub fn parse_redirects_file(content: &str) -> Vec<RedirectRule> {
    let mut rules = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() >= 2 {
            let status = parts
                .get(2)
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(301);
            rules.push(RedirectRule {
                from: parts[0].to_string(),
                to: parts[1].to_string(),
                status,
            });
        }
    }
    rules
}

/// Parse Cloudflare Pages / Netlify style `_headers` rules.
#[must_use]
pub fn parse_headers_file(content: &str) -> Vec<HeaderRule> {
    let mut rules: Vec<HeaderRule> = Vec::new();
    for line in content.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('\t') {
            rules.push(HeaderRule {
                pattern: line.trim().to_string(),
                headers: Vec::new(),
            });
        } else if let Some(last) = rules.last_mut() {
            if let Some((k, v)) = line.trim().split_once(':') {
                last.headers
                    .push((k.trim().to_string(), v.trim().to_string()));
            }
        }
    }
    rules
}

fn match_glob_pattern(pattern: &str, path: &str) -> Option<String> {
    if pattern == path {
        return Some(String::new());
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        if let Some(rest) = path.strip_prefix(prefix) {
            return Some(rest.to_string());
        }
    }
    None
}

fn header_pattern_matches(pattern: &str, path: &str) -> bool {
    if pattern == "/*" || pattern == path {
        return true;
    }
    if let Some(suffix) = pattern.strip_prefix("/*.") {
        return path.ends_with(&format!(".{suffix}"));
    }
    if let Some((dir_prefix, ext_glob)) = pattern.split_once("*.") {
        return path.starts_with(dir_prefix) && path.ends_with(&format!(".{ext_glob}"));
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return path.starts_with(prefix);
    }
    false
}

/// Resolve a static request path inside `dist_dir` with clean URLs (`index.html` and `.html`).
#[must_use]
pub fn resolve_preview_candidate(dist_dir: &Path, req_path: &str) -> Option<PathBuf> {
    let clean = req_path.split(['?', '#']).next().unwrap_or(req_path);
    let trimmed = clean.trim_start_matches('/');

    // 1. Exact file match
    if !trimmed.is_empty() {
        if let Ok(exact) = resolve_static_path(dist_dir, trimmed) {
            if exact.is_file() {
                return Some(exact);
            }
        }
    }

    // 2. Directory clean URL: `/about` -> `<dist>/about/index.html`
    let index_rel = if trimmed.is_empty() {
        "index.html".to_string()
    } else {
        format!("{}/index.html", trimmed.trim_end_matches('/'))
    };
    if let Ok(dir_index) = resolve_static_path(dist_dir, &index_rel) {
        if dir_index.is_file() {
            return Some(dir_index);
        }
    }

    // 3. Flat HTML fallback: `/about` -> `<dist>/about.html` (check last segment for extension)
    let last_seg = trimmed.rsplit('/').next().unwrap_or(trimmed);
    if !trimmed.is_empty() && !trimmed.ends_with('/') && !last_seg.contains('.') {
        let html_rel = format!("{trimmed}.html");
        if let Ok(flat) = resolve_static_path(dist_dir, &html_rel) {
            if flat.is_file() {
                return Some(flat);
            }
        }
    }

    None
}

async fn serve_preview_request(
    dist_dir: PathBuf,
    redirects: Vec<RedirectRule>,
    header_rules: Vec<HeaderRule>,
    req: Request,
) -> Response {
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET, HEAD")],
            "Method Not Allowed",
        )
            .into_response();
    }

    let is_head = req.method() == Method::HEAD;
    let raw_path = req.uri().path().to_string();
    let accept_enc = req
        .headers()
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let accepts_br = accept_enc.contains("br");
    let accepts_gzip = accept_enc.contains("gzip");

    let mut effective_path = raw_path.clone();
    for rule in &redirects {
        if let Some(splat) = match_glob_pattern(&rule.from, &raw_path) {
            let rewritten = rule.to.replace(":splat", &splat);
            if rule.status == 200 {
                effective_path = rewritten;
                break;
            }
            if let Ok(loc) = HeaderValue::from_str(&rewritten) {
                let code =
                    StatusCode::from_u16(rule.status).unwrap_or(StatusCode::MOVED_PERMANENTLY);
                return (code, [(header::LOCATION, loc)]).into_response();
            }
        }
    }

    let (status, target_file) = match resolve_preview_candidate(&dist_dir, &effective_path) {
        Some(f) => (StatusCode::OK, Some(f)),
        None => {
            let nf = dist_dir.join("404.html");
            (StatusCode::NOT_FOUND, nf.is_file().then_some(nf))
        }
    };

    let Some(file_path) = target_file else {
        return (StatusCode::NOT_FOUND, "404 Not Found").into_response();
    };

    let mime = mime_type_for_path(&file_path);
    let br_path = PathBuf::from(format!("{}.br", file_path.display()));
    let gz_path = PathBuf::from(format!("{}.gz", file_path.display()));
    let (bytes, content_encoding): (Vec<u8>, Option<&'static str>) = if accepts_br
        && br_path.is_file()
    {
        match tokio::fs::read(&br_path).await {
            Ok(b) => (b, Some("br")),
            Err(_) => match tokio::fs::read(&file_path).await {
                Ok(b) => (b, None),
                Err(_) => {
                    return (StatusCode::INTERNAL_SERVER_ERROR, "Failed to read file")
                        .into_response()
                }
            },
        }
    } else if accepts_gzip && gz_path.is_file() {
        match tokio::fs::read(&gz_path).await {
            Ok(b) => (b, Some("gzip")),
            Err(_) => match tokio::fs::read(&file_path).await {
                Ok(b) => (b, None),
                Err(_) => {
                    return (StatusCode::INTERNAL_SERVER_ERROR, "Failed to read file")
                        .into_response()
                }
            },
        }
    } else {
        match tokio::fs::read(&file_path).await {
            Ok(b) => (b, None),
            Err(_) => {
                return (StatusCode::INTERNAL_SERVER_ERROR, "Failed to read file").into_response()
            }
        }
    };

    let mut resp = Response::new(if is_head {
        Body::empty()
    } else {
        Body::from(bytes)
    });
    *resp.status_mut() = status;
    if let Ok(hv) = HeaderValue::from_str(mime) {
        resp.headers_mut().insert(header::CONTENT_TYPE, hv);
    }
    if let Some(enc) = content_encoding {
        resp.headers_mut()
            .insert(header::CONTENT_ENCODING, HeaderValue::from_static(enc));
        resp.headers_mut()
            .insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    }

    for rule in &header_rules {
        if header_pattern_matches(&rule.pattern, &effective_path) {
            for (k, v) in &rule.headers {
                if let (Ok(hn), Ok(hv)) = (
                    HeaderName::from_bytes(k.as_bytes()),
                    HeaderValue::from_str(v),
                ) {
                    resp.headers_mut().insert(hn, hv);
                }
            }
        }
    }

    resp
}

/// Start the static export preview HTTP server (`yav preview`).
pub async fn run(dir: &str, host: &str, port: u16) -> Result<(), Box<dyn std::error::Error>> {
    let dist_dir = PathBuf::from(dir);
    if !dist_dir.is_dir() {
        return Err(format!(
            "Static directory '{}' does not exist. Run `yav export --output {}` first.",
            dist_dir.display(),
            dir
        )
        .into());
    }

    let redirects = std::fs::read_to_string(dist_dir.join("_redirects"))
        .map(|s| parse_redirects_file(&s))
        .unwrap_or_default();
    let header_rules = std::fs::read_to_string(dist_dir.join("_headers"))
        .map(|s| parse_headers_file(&s))
        .unwrap_or_default();

    let d_clone = dist_dir.clone();
    let r_clone = redirects.clone();
    let h_clone = header_rules.clone();

    let app = Router::new().fallback(move |req: Request| {
        serve_preview_request(d_clone.clone(), r_clone.clone(), h_clone.clone(), req)
    });

    let addr = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };

    println!("\n  \x1b[1;36myav preview\x1b[0m \x1b[90m— Static Export Server\x1b[0m");
    println!("  ● Directory : {}", dist_dir.display());
    println!(
        "  ● Rules     : {} header rule(s), {} redirect rule(s)",
        header_rules.len(),
        redirects.len()
    );
    println!("  ➜  \x1b[1;32mhttp://{addr}\x1b[0m  \x1b[90m(Ctrl+C to stop)\x1b[0m\n");

    let listener = tokio::net::TcpListener::bind(&addr).await?;
    yav_server::axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use yav_server::axum::body::to_bytes;

    #[test]
    fn test_parse_headers_and_redirects() {
        let headers = parse_headers_file(
            "# comment\n/*\n  X-Frame-Options: DENY\n/*.css\n  Cache-Control: public, max-age=31536000, immutable\n",
        );
        assert_eq!(headers.len(), 2);
        assert_eq!(headers[0].pattern, "/*");
        assert!(header_pattern_matches("/*.css", "/public/styles.css"));

        let redirects = parse_redirects_file("/public/*  /:splat  200\n/old  /new  301\n");
        assert_eq!(redirects.len(), 2);
        assert_eq!(redirects[0].status, 200);
        assert_eq!(redirects[1].status, 301);
    }

    #[tokio::test]
    async fn test_preview_server_clean_urls_404_and_gzip() {
        let dir = std::env::temp_dir().join(format!("yav_preview_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("about")).unwrap();
        std::fs::write(dir.join("index.html"), "<h1>Home</h1>").unwrap();
        std::fs::write(dir.join("about/index.html"), "<h1>About</h1>").unwrap();
        std::fs::write(dir.join("404.html"), "<h1>Custom 404</h1>").unwrap();
        std::fs::write(dir.join("styles.css"), "body{color:#fff}").unwrap();

        let _ = yav_build::precompress_asset(&dir.join("styles.css"));

        let header_rules = parse_headers_file("/*\n  X-Content-Type-Options: nosniff\n");
        let redirects = parse_redirects_file("/public/*  /:splat  200\n");

        let req_about = Request::builder()
            .uri("/about")
            .body(Body::empty())
            .unwrap();
        let resp_about = serve_preview_request(
            dir.clone(),
            redirects.clone(),
            header_rules.clone(),
            req_about,
        )
        .await;
        assert_eq!(resp_about.status(), StatusCode::OK);
        assert_eq!(
            resp_about.headers().get("x-content-type-options").unwrap(),
            "nosniff"
        );
        let body = to_bytes(resp_about.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&body[..], b"<h1>About</h1>");

        let req_gz = Request::builder()
            .uri("/public/styles.css")
            .header(header::ACCEPT_ENCODING, "gzip, br")
            .body(Body::empty())
            .unwrap();
        let resp_gz =
            serve_preview_request(dir.clone(), redirects.clone(), header_rules.clone(), req_gz)
                .await;
        assert_eq!(resp_gz.status(), StatusCode::OK);
        assert_eq!(
            resp_gz.headers().get(header::CONTENT_ENCODING).unwrap(),
            "gzip"
        );

        let req_404 = Request::builder()
            .uri("/missing-page")
            .body(Body::empty())
            .unwrap();
        let resp_404 = serve_preview_request(dir.clone(), redirects, header_rules, req_404).await;
        assert_eq!(resp_404.status(), StatusCode::NOT_FOUND);
        let nf_body = to_bytes(resp_404.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&nf_body[..], b"<h1>Custom 404</h1>");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
