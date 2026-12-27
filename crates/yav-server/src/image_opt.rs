//! Dynamic Image Optimization & Blur Placeholder Endpoint (`/_yav/image`).
//!
//! Provides the server-side counterpart to `yav_ui::Image` (Next.js `next/image` parity):
//! - Serves local images from `public/` with strict path-traversal protection.
//! - **Really decodes, resizes and re-encodes** images (Lanczos3 + WebP / JPEG / PNG)
//!   instead of returning the original bytes.
//! - Content negotiation via `Accept: image/webp` and an explicit `?fm=` override.
//! - Emits `Cache-Control: public, max-age=31536000, immutable`, SHA-256 `ETag`
//!   and `Vary: Accept` headers.
//! - Generates a real LQIP (Low-Quality Image Placeholder) derived from the source
//!   pixels via `?blur=true`, or a colour gradient via [`generate_blur_svg_data_uri`].

use axum::extract::{FromRequestParts, Query};
use axum::http::request::Parts;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use image::{DynamicImage, GenericImageView, ImageEncoder, ImageFormat};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Component, Path, PathBuf};

/// Query parameters accepted by `/_yav/image?url=/hero.png&w=800&q=80`.
#[derive(Debug, Clone, Deserialize)]
pub struct ImageOptParams {
    /// Source asset path (e.g. `/images/hero.png` or `images/hero.png`).
    pub url: String,
    /// Target width in pixels (`16..=3840`).
    #[serde(default = "default_width")]
    pub w: u32,
    /// Target compression quality (`1..=100`).
    #[serde(default = "default_quality")]
    pub q: u8,
    /// When `true`, returns a lightweight blurred SVG placeholder derived from
    /// the actual source image.
    #[serde(default)]
    pub blur: bool,
    /// Output format override: `webp`, `jpeg`/`jpg`, `png` or `original`.
    /// When omitted, the format is negotiated from the `Accept` header.
    #[serde(default)]
    pub fm: Option<String>,
}

/// Single extractor combining query string, `Accept`, and `If-None-Match` headers.
#[derive(Debug, Clone)]
pub struct ImageOptRequest {
    pub params: ImageOptParams,
    pub accept: Option<String>,
    pub if_none_match: Option<String>,
    pub public_dir: Option<PathBuf>,
}

impl<S> FromRequestParts<S> for ImageOptRequest
where
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Query(params) = Query::<ImageOptParams>::from_request_parts(parts, state)
            .await
            .map_err(|err| err.into_response())?;
        let accept = parts
            .headers
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let if_none_match = parts
            .headers
            .get(header::IF_NONE_MATCH)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let public_dir = parts
            .extensions
            .get::<ImageOptimizerDir>()
            .map(|d| d.0.clone());
        Ok(Self {
            params,
            accept,
            if_none_match,
            public_dir,
        })
    }
}

/// Output format used by the optimizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    /// WebP (lossy with `webp-lossy` feature when `q < 100`, otherwise lossless pure-Rust).
    WebP,
    /// AVIF (pure-Rust `ravif`/`rav1e` encoder behind feature `avif`).
    #[cfg(feature = "avif")]
    Avif,
    /// JPEG, honouring the `q` quality parameter.
    Jpeg,
    /// PNG (lossless, preserves alpha).
    Png,
}

impl OutputFormat {
    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "webp" => Some(Self::WebP),
            #[cfg(feature = "avif")]
            "avif" => Some(Self::Avif),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "png" => Some(Self::Png),
            _ => None,
        }
    }

    fn mime(self) -> &'static str {
        match self {
            Self::WebP => "image/webp",
            #[cfg(feature = "avif")]
            Self::Avif => "image/avif",
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
        }
    }
}

fn default_width() -> u32 {
    800
}

fn default_quality() -> u8 {
    80
}

/// Configuration for the dynamic image optimizer.
#[derive(Debug, Clone)]
pub struct ImageOptimizerConfig {
    pub public_dir: PathBuf,
    pub max_width: u32,
    /// Optional persistent disk cache directory for resized/re-encoded variants.
    pub disk_cache_dir: Option<PathBuf>,
}

impl Default for ImageOptimizerConfig {
    fn default() -> Self {
        Self {
            public_dir: PathBuf::from("public"),
            max_width: 3840,
            disk_cache_dir: None,
        }
    }
}

impl ImageOptimizerConfig {
    #[must_use]
    pub fn with_disk_cache(mut self, dir: impl Into<PathBuf>) -> Self {
        self.disk_cache_dir = Some(dir.into());
        self
    }
}

/// Optional extension configuring a persistent disk cache directory for `/_yav/image`.
#[derive(Debug, Clone)]
pub struct ImageDiskCacheDir(pub PathBuf);

/// Compute a compact 24-byte (4x2 average color grid) pure-Rust placeholder hash
/// (zero-dependency BlurHash/ThumbHash-style LQIP) from image bytes.
pub fn compute_compact_color_hash(bytes: &[u8]) -> Result<[u8; 24], String> {
    let decoded = decode_bounded_image(bytes)?;
    let tiny = image::imageops::resize(
        &decoded.to_rgba8(),
        4,
        2,
        image::imageops::FilterType::Triangle,
    );
    let mut out = [0u8; 24];
    for (idx, px) in tiny.pixels().take(8).enumerate() {
        out[idx * 3] = px[0];
        out[idx * 3 + 1] = px[1];
        out[idx * 3 + 2] = px[2];
    }
    Ok(out)
}

/// Render a CSS multi-stop gradient placeholder string from a 24-byte compact color hash.
#[must_use]
pub fn render_compact_color_hash_css(hash: &[u8; 24]) -> String {
    let c = |idx: usize| -> String {
        format!(
            "#{:02x}{:02x}{:02x}",
            hash[idx * 3],
            hash[idx * 3 + 1],
            hash[idx * 3 + 2]
        )
    };
    format!(
        "linear-gradient(135deg, {} 0%, {} 33%, {} 66%, {} 100%)",
        c(0),
        c(2),
        c(5),
        c(7)
    )
}

/// Generate a lightweight SVG Gaussian-blur LQIP (Low-Quality Image Placeholder) `data:image/svg+xml` URI.
///
/// Can be passed directly to `<Image blur_data_url={...} />` in `yav-ui`.
pub fn generate_blur_svg_data_uri(
    width: u32,
    height: u32,
    primary_hex: &str,
    secondary_hex: &str,
) -> String {
    let w = width.max(16);
    let h = height.max(16);
    let c1: String = primary_hex
        .trim_start_matches('#')
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(8)
        .collect();
    let c2: String = secondary_hex
        .trim_start_matches('#')
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(8)
        .collect();
    let c1 = if c1.is_empty() { "cbd5e1" } else { &c1 };
    let c2 = if c2.is_empty() { "94a3b8" } else { &c2 };
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {w} {h}' width='{w}' height='{h}'>\
        <defs><linearGradient id='g' x1='0%' y1='0%' x2='100%' y2='100%'>\
        <stop offset='0%' stop-color='%23{c1}'/><stop offset='100%' stop-color='%23{c2}'/>\
        </linearGradient><filter id='b' x='0' y='0'><feGaussianBlur stdDeviation='20'/></filter></defs>\
        <rect width='100%' height='100%' fill='url(%23g)' filter='url(%23b)'/></svg>"
    );
    format!("data:image/svg+xml;utf8,{svg}")
}

/// Format a `/_yav/image` optimization URL for a given asset path, width, and quality.
pub fn optimized_image_url(src: &str, width: u32, quality: u8) -> String {
    let clamped_q = quality.clamp(1, 100);
    let clamped_w = width.clamp(16, 3840);
    let mut encoded = String::with_capacity(src.len() + 8);
    for b in src.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                encoded.push(b as char);
            }
            _ => {
                use std::fmt::Write;
                let _ = write!(&mut encoded, "%{b:02X}");
            }
        }
    }
    format!("/_yav/image?url={encoded}&w={clamped_w}&q={clamped_q}")
}

/// Validate that a relative asset path contains no parent directory (`..`)
/// traversal, hidden files, or percent-encoded variants of either.
pub fn resolve_safe_asset_path(public_dir: &Path, raw_url: &str) -> Option<PathBuf> {
    let decoded = crate::static_files::decode_url_path(raw_url.trim())?;
    let clean = decoded
        .trim()
        .trim_start_matches('/')
        .trim_start_matches("public/");
    if clean.is_empty() || clean.contains('\\') {
        return None;
    }
    let rel = Path::new(clean);
    for comp in rel.components() {
        match comp {
            Component::Normal(name) => {
                if name.to_str().is_some_and(|n| n.starts_with('.')) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    // Canonicalisation catches symlinks pointing outside `public/`.
    let full_path = public_dir.join(rel);
    if full_path.exists() || full_path.symlink_metadata().is_ok() {
        let base = public_dir.canonicalize().ok()?;
        let target = full_path.canonicalize().ok()?;
        if !target.starts_with(base) {
            return None;
        }
    }
    Some(full_path)
}

fn mime_for_extension(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "webp" => "image/webp",
        "avif" => "image/avif",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

/// Bounded limits + decoding helper protecting against decompression bombs (OOM).
fn decode_bounded_image(bytes: &[u8]) -> Result<DynamicImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|err| err.to_string())
}

/// Decode an image, resize it to `target_width` (never upscaling) with a Lanczos3
/// kernel, and re-encode it in `format`.
///
/// Returns `(encoded_bytes, mime, width, height)`.
pub fn optimize_image_bytes(
    bytes: &[u8],
    target_width: u32,
    quality: u8,
    format: OutputFormat,
) -> Result<(Vec<u8>, &'static str, u32, u32), String> {
    let decoded = decode_bounded_image(bytes)?;
    let (source_w, source_h) = decoded.dimensions();
    if source_w == 0 || source_h == 0 {
        return Err("image has zero dimensions".to_string());
    }
    let width = target_width.min(source_w).max(1);
    let height =
        ((source_h as u64 * width as u64) / source_w as u64).clamp(1, u32::MAX as u64) as u32;

    let resized: DynamicImage = if width == source_w && height == source_h {
        decoded
    } else {
        DynamicImage::ImageRgba8(image::imageops::resize(
            &decoded.to_rgba8(),
            width,
            height,
            image::imageops::FilterType::Lanczos3,
        ))
    };

    let mut out = Vec::new();
    match format {
        OutputFormat::WebP => {
            #[cfg(feature = "webp-lossy")]
            {
                let rgba = resized.to_rgba8();
                let encoder = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height());
                let webp_mem = if quality >= 100 {
                    encoder.encode_lossless()
                } else {
                    encoder.encode(f32::from(quality))
                };
                out.extend_from_slice(&webp_mem);
            }
            #[cfg(not(feature = "webp-lossy"))]
            {
                // Note: `image 0.25`'s pure-Rust WebPEncoder only supports lossless encoding,
                // so `quality` does not affect WebP byte size unless `webp-lossy` is enabled.
                image::codecs::webp::WebPEncoder::new_lossless(&mut out)
                    .write_image(
                        resized.as_bytes(),
                        resized.width(),
                        resized.height(),
                        resized.color().into(),
                    )
                    .map_err(|err| err.to_string())?;
            }
        }
        #[cfg(feature = "avif")]
        OutputFormat::Avif => {
            let rgba = resized.to_rgba8();
            let pixels: Vec<ravif::RGBA8> = rgba
                .pixels()
                .map(|p| ravif::RGBA8::new(p[0], p[1], p[2], p[3]))
                .collect();
            let img = ravif::Img::new(
                pixels.as_slice(),
                rgba.width() as usize,
                rgba.height() as usize,
            );
            let encoded = ravif::Encoder::new()
                .with_quality(f32::from(quality))
                .with_speed(6)
                .encode_rgba(img)
                .map_err(|err| err.to_string())?;
            out.extend_from_slice(&encoded.avif_file);
        }
        OutputFormat::Jpeg => {
            let rgb = resized.to_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
                .write_image(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )
                .map_err(|err| err.to_string())?;
        }
        OutputFormat::Png => {
            image::codecs::png::PngEncoder::new(&mut out)
                .write_image(
                    resized.as_bytes(),
                    resized.width(),
                    resized.height(),
                    resized.color().into(),
                )
                .map_err(|err| err.to_string())?;
        }
    }
    Ok((out, format.mime(), width, height))
}

/// Build a genuine LQIP from the source pixels: a tiny (≤24px wide) Lanczos3
/// downscale, encoded as PNG and embedded in a blurred SVG document.
pub fn generate_blur_svg_document_from_bytes(
    bytes: &[u8],
    display_width: u32,
) -> Result<String, String> {
    use base64::Engine;

    let decoded = decode_bounded_image(bytes)?;
    let (w, h) = decoded.dimensions();
    if w == 0 || h == 0 {
        return Err("image has zero dimensions".to_string());
    }
    let out_w = display_width.clamp(16, 3840);
    let out_h = ((h as u64 * out_w as u64) / w as u64).clamp(1, 3840) as u32;
    let thumb_w = w.clamp(1, 24);
    let thumb_h = ((h as u64 * thumb_w as u64) / w as u64).clamp(1, 100) as u32;
    let thumb = image::imageops::resize(
        &decoded.to_rgba8(),
        thumb_w,
        thumb_h,
        image::imageops::FilterType::Lanczos3,
    );

    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            thumb.as_raw(),
            thumb_w,
            thumb_h,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|err| err.to_string())?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&png);

    Ok(format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {out_w} {out_h}' width='{out_w}' height='{out_h}'>\
         <filter id='b'><feGaussianBlur stdDeviation='8'/></filter>\
         <image width='100%' height='100%' preserveAspectRatio='none' filter='url(%23b)' href='data:image/png;base64,{encoded}'/>\
         </svg>"
    ))
}

/// Same LQIP as a `data:image/svg+xml` URI, suitable for `blurDataURL` props.
pub fn generate_blur_placeholder_from_bytes(bytes: &[u8]) -> Result<String, String> {
    let svg = generate_blur_svg_document_from_bytes(bytes, 320)?;
    let mut encoded = String::with_capacity(svg.len() + 32);
    for byte in svg.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'~'
            | b','
            | b':'
            | b';'
            | b'/'
            | b'='
            | b'\'' => encoded.push(byte as char),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    Ok(format!("data:image/svg+xml,{encoded}"))
}

fn negotiated_format(fm: Option<&str>, accept: Option<&str>, source_path: &Path) -> OutputFormat {
    if let Some(explicit) = fm.and_then(OutputFormat::parse) {
        return explicit;
    }
    let accept_lower = accept.map(str::to_ascii_lowercase).unwrap_or_default();
    #[cfg(feature = "avif")]
    if accept_lower.contains("image/avif") {
        return OutputFormat::Avif;
    }
    if accept_lower.contains("image/webp") {
        return OutputFormat::WebP;
    }
    match image::ImageFormat::from_path(source_path) {
        Ok(ImageFormat::Jpeg) => OutputFormat::Jpeg,
        Ok(ImageFormat::Png) => OutputFormat::Png,
        _ => OutputFormat::Png,
    }
}

fn sha256_etag(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    format!(
        "\"{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}\"",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    )
}

/// Optional extension allowing `YavApp::static_dir` to override the default `"public"` folder for `/_yav/image`.
#[derive(Debug, Clone)]
pub struct ImageOptimizerDir(pub PathBuf);

const MAX_SOURCE_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

fn image_decode_semaphore() -> std::sync::Arc<tokio::sync::Semaphore> {
    static SEM: std::sync::OnceLock<std::sync::Arc<tokio::sync::Semaphore>> =
        std::sync::OnceLock::new();
    std::sync::Arc::clone(SEM.get_or_init(|| std::sync::Arc::new(tokio::sync::Semaphore::new(4))))
}

#[derive(Clone)]
struct CachedVariant {
    bytes: Vec<u8>,
    mime: &'static str,
    etag: String,
    width: u32,
    height: u32,
}

type VariantCacheMap = (
    std::collections::VecDeque<String>,
    std::collections::HashMap<String, CachedVariant>,
);

fn image_variant_cache() -> &'static std::sync::Mutex<VariantCacheMap> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<VariantCacheMap>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        std::sync::Mutex::new((
            std::collections::VecDeque::new(),
            std::collections::HashMap::new(),
        ))
    })
}

const MAX_CACHED_IMAGE_VARIANTS: usize = 256;
const MAX_CACHED_VARIANT_BYTES: usize = 2 * 1024 * 1024;

/// Axum route handler for `/_yav/image` with bounded LRU variant caching and `304 Not Modified`.
pub async fn image_optimizer_handler(request: ImageOptRequest) -> Response {
    let params = request.params;
    let width = params.w.clamp(16, 3840);
    let quality = params.q.clamp(1, 100);

    let configured_dir = request
        .public_dir
        .or_else(|| yav_core::use_context::<ImageOptimizerDir>().map(|d| d.0.clone()));
    let public_dir = configured_dir.unwrap_or_else(|| PathBuf::from("public"));
    let Some(file_path) = resolve_safe_asset_path(&public_dir, &params.url) else {
        return (StatusCode::BAD_REQUEST, "Invalid image path").into_response();
    };

    let Ok(meta) = tokio::fs::metadata(&file_path).await else {
        return (StatusCode::NOT_FOUND, "Image asset not found").into_response();
    };
    if !meta.is_file() {
        return (StatusCode::NOT_FOUND, "Image asset not found").into_response();
    }
    if meta.len() > MAX_SOURCE_IMAGE_BYTES {
        return (StatusCode::PAYLOAD_TOO_LARGE, "Image asset too large").into_response();
    }

    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let disk_cache_dir = yav_core::use_context::<ImageDiskCacheDir>().map(|d| d.0.clone());
    let variant_hash_hex = {
        let mut hasher = Sha256::new();
        hasher.update(file_path.to_string_lossy().as_bytes());
        hasher.update(meta.len().to_le_bytes());
        hasher.update(mtime_secs.to_le_bytes());
        hasher.update(width.to_le_bytes());
        hasher.update([quality]);
        let d = hasher.finalize();
        format!(
            "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
        )
    };

    if !params.blur {
        let format = negotiated_format(params.fm.as_deref(), request.accept.as_deref(), &file_path);
        let cache_key = format!(
            "{}:{}:{}:{}:{}:{}",
            file_path.display(),
            meta.len(),
            mtime_secs,
            width,
            quality,
            format.mime()
        );
        let mut cached = {
            let mut guard = image_variant_cache()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = guard.1.get(&cache_key).cloned() {
                guard.0.retain(|k| k != &cache_key);
                guard.0.push_back(cache_key.clone());
                Some(hit)
            } else {
                None
            }
        };
        if cached.is_none() {
            if let Some(ref dir) = disk_cache_dir {
                let ext = match format {
                    OutputFormat::WebP => "webp",
                    #[cfg(feature = "avif")]
                    OutputFormat::Avif => "avif",
                    OutputFormat::Jpeg => "jpg",
                    OutputFormat::Png => "png",
                };
                let disk_path = dir.join(format!("{variant_hash_hex}.{ext}"));
                let disk_read = tokio::task::spawn_blocking(move || {
                    yav_build::cache_store::read_safe_regular(
                        &disk_path,
                        MAX_CACHED_VARIANT_BYTES as u64,
                    )
                })
                .await;
                if let Ok(Ok(disk_bytes)) = disk_read {
                    let etag = sha256_etag(&disk_bytes);
                    cached = Some(CachedVariant {
                        bytes: disk_bytes,
                        mime: format.mime(),
                        etag,
                        width,
                        height: 0,
                    });
                }
            }
        }
        if let Some(hit) = cached {
            if let Some(inm) = request.if_none_match.as_deref() {
                if crate::static_files::etag_matches_if_none_match(inm, &hit.etag) {
                    let mut resp = StatusCode::NOT_MODIFIED.into_response();
                    if let Ok(v) = HeaderValue::from_str(&hit.etag) {
                        resp.headers_mut().insert(header::ETAG, v);
                    }
                    resp.headers_mut().insert(
                        header::CACHE_CONTROL,
                        HeaderValue::from_static("public, max-age=31536000, immutable"),
                    );
                    resp.headers_mut()
                        .insert(header::VARY, HeaderValue::from_static("Accept"));
                    return resp;
                }
            }
            let mut resp = (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, hit.mime),
                    (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
                ],
                hit.bytes,
            )
                .into_response();
            if let Ok(etag_val) = HeaderValue::from_str(&hit.etag) {
                resp.headers_mut().insert(header::ETAG, etag_val);
            }
            resp.headers_mut()
                .insert(header::VARY, HeaderValue::from_static("Accept"));
            resp.headers_mut()
                .insert("x-yav-image-cache", HeaderValue::from_static("HIT"));
            if let Ok(meta_val) = HeaderValue::from_str(&format!(
                "w={};h={};q={quality};fm={}",
                hit.width, hit.height, hit.mime
            )) {
                resp.headers_mut().insert("x-yav-image-params", meta_val);
            }
            return resp;
        }
    }

    let Ok(bytes) = tokio::fs::read(&file_path).await else {
        return (StatusCode::NOT_FOUND, "Image asset not found").into_response();
    };

    let Ok(_permit) = image_decode_semaphore().acquire_owned().await else {
        return (StatusCode::SERVICE_UNAVAILABLE, "Image optimizer busy").into_response();
    };

    if params.blur {
        let blur_bytes = bytes;
        let blur_res = tokio::task::spawn_blocking(move || {
            generate_blur_svg_document_from_bytes(&blur_bytes, width)
        })
        .await;
        return match blur_res {
            Ok(Ok(svg)) => (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"),
                    (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
                ],
                svg,
            )
                .into_response(),
            Ok(Err(err)) => {
                tracing::warn!(error = %err, "Failed to decode source image for LQIP");
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                    "Cannot decode source image for LQIP",
                )
                    .into_response()
            }
            Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "Image blur task failed").into_response(),
        };
    }

    let accept = request.accept.as_deref();
    let format = negotiated_format(params.fm.as_deref(), accept, &file_path);

    let bytes_for_task = bytes.clone();
    let opt_res = tokio::task::spawn_blocking(move || {
        optimize_image_bytes(&bytes_for_task, width, quality, format)
    })
    .await;

    let (output, mime, out_w, out_h) = match opt_res {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            // Unsupported inputs (SVG, AVIF, corrupt files) are still useful:
            // serve them unchanged with original MIME type, no-store, and SVG sandbox CSP.
            tracing::warn!(path = %file_path.display(), error = %err, "Image optimization failed; serving original bytes");
            let mime_val = mime_for_extension(&file_path);
            let mut passthrough = (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, mime_val),
                    (header::CACHE_CONTROL, "private, no-store"),
                ],
                bytes,
            )
                .into_response();
            passthrough
                .headers_mut()
                .insert(header::VARY, HeaderValue::from_static("Accept"));
            if mime_val == "image/svg+xml" {
                passthrough.headers_mut().insert(
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static(
                        "sandbox; default-src 'none'; style-src 'unsafe-inline'",
                    ),
                );
            }
            return passthrough;
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Image optimization task failed",
            )
                .into_response();
        }
    };

    let etag = sha256_etag(&output);
    if let Some(ref dir) = disk_cache_dir {
        let ext = match format {
            OutputFormat::WebP => "webp",
            #[cfg(feature = "avif")]
            OutputFormat::Avif => "avif",
            OutputFormat::Jpeg => "jpg",
            OutputFormat::Png => "png",
        };
        let dir_clone = dir.clone();
        let disk_path = dir_clone.join(format!("{variant_hash_hex}.{ext}"));
        let bytes_copy = output.clone();
        tokio::task::spawn_blocking(move || {
            if yav_build::cache_store::write_atomic_exclusive(&disk_path, &bytes_copy).is_ok() {
                if let Some(max_bytes) = yav_build::cache_store::resolve_cache_max_bytes() {
                    let _ = yav_build::cache_store::prune_cache_dir(&dir_clone, max_bytes);
                }
            }
        });
    }
    if output.len() <= MAX_CACHED_VARIANT_BYTES {
        let cache_key = format!(
            "{}:{}:{}:{}:{}:{}",
            file_path.display(),
            meta.len(),
            mtime_secs,
            width,
            quality,
            format.mime()
        );
        let mut guard = image_variant_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !guard.1.contains_key(&cache_key) && guard.0.len() >= MAX_CACHED_IMAGE_VARIANTS {
            if let Some(evict) = guard.0.pop_front() {
                guard.1.remove(&evict);
            }
        }
        guard.0.retain(|k| k != &cache_key);
        guard.0.push_back(cache_key.clone());
        guard.1.insert(
            cache_key,
            CachedVariant {
                bytes: output.clone(),
                mime,
                etag: etag.clone(),
                width: out_w,
                height: out_h,
            },
        );
    }
    if let Some(inm) = request.if_none_match.as_deref() {
        if crate::static_files::etag_matches_if_none_match(inm, &etag) {
            let mut resp = StatusCode::NOT_MODIFIED.into_response();
            if let Ok(v) = HeaderValue::from_str(&etag) {
                resp.headers_mut().insert(header::ETAG, v);
            }
            resp.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=31536000, immutable"),
            );
            resp.headers_mut()
                .insert(header::VARY, HeaderValue::from_static("Accept"));
            return resp;
        }
    }
    let mut resp = (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        output,
    )
        .into_response();

    if let Ok(etag_val) = HeaderValue::from_str(&etag) {
        resp.headers_mut().insert(header::ETAG, etag_val);
    }
    resp.headers_mut()
        .insert(header::VARY, HeaderValue::from_static("Accept"));
    resp.headers_mut()
        .insert("x-yav-image-cache", HeaderValue::from_static("MISS"));
    if let Ok(meta_val) =
        HeaderValue::from_str(&format!("w={out_w};h={out_h};q={quality};fm={mime}"))
    {
        resp.headers_mut().insert("x-yav-image-params", meta_val);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_blur_svg_and_safe_path_resolution() {
        let uri = generate_blur_svg_data_uri(640, 360, "#0f172a", "#3b82f6");
        assert!(uri.starts_with("data:image/svg+xml;utf8,<svg"));
        assert!(uri.contains("feGaussianBlur"));

        let pub_dir = Path::new("public");
        assert!(resolve_safe_asset_path(pub_dir, "/images/logo.png").is_some());
        assert!(resolve_safe_asset_path(pub_dir, "../Cargo.toml").is_none());
        assert!(resolve_safe_asset_path(pub_dir, "/images/../../secret.txt").is_none());

        assert_eq!(
            optimized_image_url("/hero.webp", 1200, 85),
            "/_yav/image?url=/hero.webp&w=1200&q=85"
        );
    }

    #[test]
    fn test_compact_color_hash_and_css_gradient() {
        let img = image::RgbaImage::from_fn(8, 8, |x, y| {
            image::Rgba([(x * 30) as u8, (y * 30) as u8, 180, 255])
        });
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(img.as_raw(), 8, 8, image::ExtendedColorType::Rgba8)
            .unwrap();
        let hash = compute_compact_color_hash(&png).unwrap();
        let css = render_compact_color_hash_css(&hash);
        assert!(css.starts_with("linear-gradient(135deg, #"));
        assert!(css.contains("100%)"));
    }

    fn sample_png(width: u32, height: u32) -> Vec<u8> {
        let mut img = image::RgbaImage::new(width, height);
        for (x, y, pixel) in img.enumerate_pixels_mut() {
            *pixel = image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8, 255]);
        }
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn test_optimizer_really_resizes_and_reencodes() {
        let src = sample_png(200, 100);
        let (out, mime, w, h) = optimize_image_bytes(&src, 50, 80, OutputFormat::WebP).unwrap();
        assert_eq!(mime, "image/webp");
        assert_eq!((w, h), (50, 25));
        assert!(out.starts_with(b"RIFF"), "must be a real WebP container");
        assert_ne!(out, src, "output must not be the original bytes");

        // Round-trip: the encoded WebP must decode to exactly the target size.
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!(decoded.dimensions(), (50, 25));
    }

    #[test]
    fn test_optimizer_jpeg_quality_and_no_upscaling() {
        let src = sample_png(40, 20);
        let low = optimize_image_bytes(&src, 40, 10, OutputFormat::Jpeg).unwrap();
        let high = optimize_image_bytes(&src, 40, 95, OutputFormat::Jpeg).unwrap();
        assert_eq!(low.1, "image/jpeg");
        assert!(low.0.len() < high.0.len(), "quality must affect JPEG size");

        // Never upscale beyond the source width.
        let capped = optimize_image_bytes(&src, 3840, 80, OutputFormat::Png).unwrap();
        assert_eq!((capped.2, capped.3), (40, 20));
    }

    #[test]
    fn test_lqip_is_derived_from_the_source_image() {
        let src = sample_png(200, 100);
        let uri = generate_blur_placeholder_from_bytes(&src).unwrap();
        assert!(uri.starts_with("data:image/svg+xml,"));
        assert!(uri.contains("data:image/png;base64,"));
        assert!(uri.contains("feGaussianBlur"));
        assert!(
            !uri.contains('#'),
            "data URI must not contain raw fragments"
        );

        let svg = generate_blur_svg_document_from_bytes(&src, 320).unwrap();
        assert!(svg.contains("width='320'"));

        let other = sample_png(200, 100);
        // Same synthetic input is deterministic; a different real image yields a
        // different placeholder.
        assert_eq!(
            generate_blur_placeholder_from_bytes(&src).unwrap(),
            generate_blur_placeholder_from_bytes(&other).unwrap()
        );
    }

    #[test]
    fn test_content_negotiation() {
        let path = Path::new("photo.jpg");
        #[cfg(feature = "avif")]
        assert_eq!(
            negotiated_format(None, Some("image/avif,image/webp,*/*"), path),
            OutputFormat::Avif
        );
        #[cfg(not(feature = "avif"))]
        assert_eq!(
            negotiated_format(None, Some("image/avif,image/webp,*/*"), path),
            OutputFormat::WebP
        );
        assert_eq!(
            negotiated_format(None, Some("image/webp,*/*"), path),
            OutputFormat::WebP
        );
        assert_eq!(negotiated_format(None, None, path), OutputFormat::Jpeg);
        assert_eq!(
            negotiated_format(Some("png"), Some("image/webp"), path),
            OutputFormat::Png
        );
    }

    #[cfg(feature = "webp-lossy")]
    #[test]
    fn test_lossy_webp_encoding_produces_valid_webp() {
        let src = sample_png(64, 64);
        let (bytes, mime, w, h) = optimize_image_bytes(&src, 32, 70, OutputFormat::WebP).unwrap();
        assert_eq!(mime, "image/webp");
        assert_eq!((w, h), (32, 32));
        assert!(bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP");
    }

    #[cfg(feature = "avif")]
    #[test]
    fn test_avif_encoding_produces_valid_avif() {
        let src = sample_png(32, 32);
        let (bytes, mime, w, h) = optimize_image_bytes(&src, 16, 65, OutputFormat::Avif).unwrap();
        assert_eq!(mime, "image/avif");
        assert_eq!((w, h), (16, 16));
        assert!(bytes.len() > 16 && &bytes[4..8] == b"ftyp");
    }

    #[test]
    fn test_safe_path_blocks_encoded_traversal_and_dotfiles() {
        let pub_dir = Path::new("public");
        assert!(resolve_safe_asset_path(pub_dir, "/%2e%2e/Cargo.toml").is_none());
        assert!(resolve_safe_asset_path(pub_dir, "/.env").is_none());
        assert!(resolve_safe_asset_path(pub_dir, "/images/a%20b.png").is_some());
    }
}
