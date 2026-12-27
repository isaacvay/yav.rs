//! # YAV Resumable Chunked Upload Server (Tus Protocol v1.0.0)
//!
//! Provides chunked and resumable file uploads with offset validation,
//! metadata decoding, and zero-exhaustion chunk streaming.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Standard Tus protocol version supported.
pub const TUS_RESUMABLE_VERSION: &str = "1.0.0";

/// Maximum allowed buffer size (64 MB) for in-memory upload sessions to prevent memory exhaustion (DoS).
/// For uploads exceeding this threshold, specify a dedicated spool directory with [`ChunkedUploader::with_spool_dir`].
pub const MAX_IN_MEMORY_UPLOAD_BYTES: u64 = 64 * 1024 * 1024;

/// Error outcomes for Tus protocol operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TusError {
    SessionNotFound(String),
    OffsetMismatch { expected: u64, received: u64 },
    ExceedsTotalSize { total: u64, attempted: u64 },
    ExceedsMemoryLimit { max_allowed: u64 },
    SessionAlreadyCompleted(String),
    InvalidMetadata,
    IoError(String),
}

impl std::fmt::Display for TusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SessionNotFound(id) => write!(f, "Tus upload session '{id}' not found"),
            Self::OffsetMismatch { expected, received } => {
                write!(
                    f,
                    "Offset mismatch: expected {expected}, received {received}"
                )
            }
            Self::ExceedsTotalSize { total, attempted } => write!(
                f,
                "Uploaded data exceeds declared total size: {attempted} > {total}"
            ),
            Self::ExceedsMemoryLimit { max_allowed } => write!(
                f,
                "In-memory upload size limit exceeded: {max_allowed} bytes (use spool_dir for larger uploads)"
            ),
            Self::SessionAlreadyCompleted(id) => {
                write!(f, "Upload session '{id}' is already completed")
            }
            Self::InvalidMetadata => write!(f, "Malformed Upload-Metadata header"),
            Self::IoError(err) => write!(f, "I/O error during chunk persistence: {err}"),
        }
    }
}

impl std::error::Error for TusError {}

/// Represents an ongoing or completed resumable upload session.
#[derive(Debug, Clone, PartialEq)]
pub struct UploadSession {
    pub id: String,
    pub total_size: u64,
    pub current_offset: u64,
    pub metadata: HashMap<String, String>,
    pub created_at_secs: u64,
    pub is_completed: bool,
    pub data: Vec<u8>,
}

impl UploadSession {
    #[must_use]
    pub fn new(id: impl Into<String>, total_size: u64, metadata: HashMap<String, String>) -> Self {
        let created_at_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        Self {
            id: id.into(),
            total_size,
            current_offset: 0,
            metadata,
            created_at_secs,
            is_completed: false,
            data: Vec::with_capacity(total_size.min(1024 * 1024) as usize),
        }
    }

    /// Check if the session is fully uploaded.
    #[must_use]
    pub fn progress_pct(&self) -> f64 {
        if self.total_size == 0 {
            100.0
        } else {
            (self.current_offset as f64 / self.total_size as f64) * 100.0
        }
    }
}

/// Central coordinator managing Tus upload sessions in memory or spooled to disk.
#[derive(Debug, Clone, Default)]
pub struct ChunkedUploader {
    sessions: Arc<RwLock<HashMap<String, UploadSession>>>,
    spool_dir: Option<PathBuf>,
    spool_write_lock: Arc<std::sync::Mutex<()>>,
}

impl ChunkedUploader {
    #[must_use]
    pub fn new() -> Self {
        Self {
            sessions: Arc::new(RwLock::new(HashMap::new())),
            spool_dir: None,
            spool_write_lock: Arc::new(std::sync::Mutex::new(())),
        }
    }

    /// Create an uploader with a dedicated disk spool directory to prevent memory exhaustion (OOM).
    pub fn with_spool_dir(spool_dir: impl Into<PathBuf>) -> Self {
        let dir = spool_dir.into();
        let _ = std::fs::create_dir_all(&dir);
        Self {
            sessions: Arc::new(RwLock::new(HashMap::new())),
            spool_dir: Some(dir),
            spool_write_lock: Arc::new(std::sync::Mutex::new(())),
        }
    }

    /// Initiate a new upload session (Tus POST).
    pub fn create_session(
        &self,
        session_id: impl Into<String>,
        total_size: u64,
        metadata: HashMap<String, String>,
    ) -> UploadSession {
        let session = UploadSession::new(session_id, total_size, metadata);
        let mut map = self.sessions.write().unwrap_or_else(|e| e.into_inner());
        map.insert(session.id.clone(), session.clone());
        session
    }

    /// Retrieve the current upload offset (Tus HEAD).
    pub fn get_offset(&self, session_id: &str) -> Option<u64> {
        let map = self.sessions.read().unwrap_or_else(|e| e.into_inner());
        map.get(session_id).map(|s| s.current_offset)
    }

    /// Append a chunk of bytes to an active session (Tus PATCH).
    pub fn append_chunk(
        &self,
        session_id: &str,
        upload_offset: u64,
        chunk: &[u8],
    ) -> Result<u64, TusError> {
        let (spool_dir, total_size) = {
            let mut map = self.sessions.write().unwrap_or_else(|e| e.into_inner());
            let session = map
                .get_mut(session_id)
                .ok_or_else(|| TusError::SessionNotFound(session_id.to_string()))?;

            if session.is_completed {
                return Err(TusError::SessionAlreadyCompleted(session_id.to_string()));
            }
            if upload_offset != session.current_offset {
                return Err(TusError::OffsetMismatch {
                    expected: session.current_offset,
                    received: upload_offset,
                });
            }
            let new_offset = session
                .current_offset
                .checked_add(chunk.len() as u64)
                .ok_or(TusError::ExceedsTotalSize {
                    total: session.total_size,
                    attempted: u64::MAX,
                })?;

            if self.spool_dir.is_none() && new_offset > MAX_IN_MEMORY_UPLOAD_BYTES {
                return Err(TusError::ExceedsMemoryLimit {
                    max_allowed: MAX_IN_MEMORY_UPLOAD_BYTES,
                });
            }
            if new_offset > session.total_size {
                return Err(TusError::ExceedsTotalSize {
                    total: session.total_size,
                    attempted: new_offset,
                });
            }

            if self.spool_dir.is_none() {
                session.data.extend_from_slice(chunk);
                session.current_offset = new_offset;
                if session.current_offset == session.total_size {
                    session.is_completed = true;
                }
                return Ok(session.current_offset);
            }
            (self.spool_dir.clone(), session.total_size)
        };

        // Serialize spooled writes and verify the on-disk offset under the write mutex
        // to eliminate concurrent PATCH TOCTOU races without holding `sessions` during I/O.
        let _spool_guard = self
            .spool_write_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(ref dir) = spool_dir {
            let file_path = safe_spool_path(dir, session_id)?;
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&file_path)
                .map_err(|e| TusError::IoError(e.to_string()))?;
            let actual_len = file
                .metadata()
                .map_err(|e| TusError::IoError(e.to_string()))?
                .len();
            if actual_len != upload_offset {
                return Err(TusError::OffsetMismatch {
                    expected: actual_len,
                    received: upload_offset,
                });
            }
            file.write_all(chunk)
                .map_err(|e| TusError::IoError(e.to_string()))?;
        }

        let mut map = self.sessions.write().unwrap_or_else(|e| e.into_inner());
        let session = map
            .get_mut(session_id)
            .ok_or_else(|| TusError::SessionNotFound(session_id.to_string()))?;
        if session.current_offset != upload_offset {
            return Err(TusError::OffsetMismatch {
                expected: session.current_offset,
                received: upload_offset,
            });
        }
        let new_offset = upload_offset.saturating_add(chunk.len() as u64);
        session.current_offset = new_offset.min(total_size);
        if session.current_offset == session.total_size {
            session.is_completed = true;
        }
        Ok(session.current_offset)
    }

    /// Terminate and remove an upload session (Tus DELETE).
    pub fn delete_session(&self, session_id: &str) -> bool {
        if let Some(ref dir) = self.spool_dir {
            if let Ok(file_path) = safe_spool_path(dir, session_id) {
                let _ = std::fs::remove_file(file_path);
            }
        }
        let mut map = self.sessions.write().unwrap_or_else(|e| e.into_inner());
        map.remove(session_id).is_some()
    }

    /// Consume completed uploaded data.
    pub fn take_completed_data(&self, session_id: &str) -> Option<Vec<u8>> {
        let is_spooled_done = {
            let map = self.sessions.read().unwrap_or_else(|e| e.into_inner());
            map.get(session_id).is_some_and(|s| s.is_completed)
        };
        if !is_spooled_done {
            return None;
        }

        if let Some(ref dir) = self.spool_dir {
            if let Ok(file_path) = safe_spool_path(dir, session_id) {
                if let Ok(bytes) = std::fs::read(&file_path) {
                    let _ = std::fs::remove_file(file_path);
                    return Some(bytes);
                }
            }
        }
        let mut map = self.sessions.write().unwrap_or_else(|e| e.into_inner());
        let session = map.get_mut(session_id)?;
        if session.is_completed {
            Some(std::mem::take(&mut session.data))
        } else {
            None
        }
    }
}

fn safe_spool_path(dir: &std::path::Path, session_id: &str) -> Result<PathBuf, TusError> {
    if session_id.is_empty()
        || session_id.contains("..")
        || session_id.contains('/')
        || session_id.contains('\\')
    {
        return Err(TusError::SessionNotFound("Invalid session ID".into()));
    }
    // Collision-free lowercase hex encoding preserves distinct session IDs without stripping characters
    let mut hex_name = String::with_capacity(session_id.len() * 2 + 4);
    hex_name.push_str("tus_");
    for &b in session_id.as_bytes() {
        use std::fmt::Write;
        let _ = write!(&mut hex_name, "{b:02x}");
    }
    Ok(dir.join(hex_name))
}

/// Helper parsing standard Tus `Upload-Metadata` header (decoding base64 values per Tus 1.0).
#[must_use]
pub fn parse_tus_metadata(header: &str) -> HashMap<String, String> {
    use base64::Engine;
    let mut map = HashMap::new();
    for pair in header.split(',') {
        let mut parts = pair.trim().splitn(2, ' ');
        if let Some(key) = parts.next() {
            if !key.is_empty() {
                let raw_val = parts.next().unwrap_or("").trim();
                let decoded = if raw_val.is_empty() {
                    String::new()
                } else {
                    base64::engine::general_purpose::STANDARD
                        .decode(raw_val.as_bytes())
                        .ok()
                        .and_then(|bytes| String::from_utf8(bytes).ok())
                        .unwrap_or_else(|| raw_val.to_string())
                };
                map.insert(key.to_string(), decoded);
            }
        }
    }
    map
}

// ---------------------------------------------------------------------------
//  Upload Progress Tracking
// ---------------------------------------------------------------------------

/// Real-time upload progress information.
#[derive(Debug, Clone, PartialEq)]
pub struct UploadProgress {
    pub session_id: String,
    pub filename: String,
    pub total_bytes: u64,
    pub uploaded_bytes: u64,
    pub percent: f64,
    pub bytes_per_sec: f64,
    pub eta_secs: Option<f64>,
    pub is_completed: bool,
}

impl ChunkedUploader {
    /// Get detailed progress for a specific upload session.
    pub fn get_progress(&self, session_id: &str) -> Option<UploadProgress> {
        let sessions = self.sessions.read().unwrap_or_else(|e| e.into_inner());
        let sess = sessions.get(session_id)?;
        let filename = sess.metadata.get("filename").cloned().unwrap_or_default();
        let percent = sess.progress_pct();
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .saturating_sub(sess.created_at_secs);
        let bps = if elapsed > 0 {
            sess.current_offset as f64 / elapsed as f64
        } else {
            0.0
        };
        let eta = if bps > 0.0 && !sess.is_completed {
            Some((sess.total_size - sess.current_offset) as f64 / bps)
        } else {
            None
        };
        Some(UploadProgress {
            session_id: sess.id.clone(),
            filename,
            total_bytes: sess.total_size,
            uploaded_bytes: sess.current_offset,
            percent,
            bytes_per_sec: bps,
            eta_secs: eta,
            is_completed: sess.is_completed,
        })
    }

    /// Get progress for all active sessions.
    pub fn all_progress(&self) -> Vec<UploadProgress> {
        let sessions = self.sessions.read().unwrap_or_else(|e| e.into_inner());
        sessions
            .keys()
            .filter_map(|id| {
                let sess = sessions.get(id)?;
                let filename = sess.metadata.get("filename").cloned().unwrap_or_default();
                Some(UploadProgress {
                    session_id: id.clone(),
                    filename,
                    total_bytes: sess.total_size,
                    uploaded_bytes: sess.current_offset,
                    percent: sess.progress_pct(),
                    bytes_per_sec: 0.0,
                    eta_secs: None,
                    is_completed: sess.is_completed,
                })
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
//  Storage Backend Abstraction (S3/GCS adapter pattern)
// ---------------------------------------------------------------------------

/// Storage backend for completed uploads.
///
/// Implementors can persist uploaded file data to local disk, S3, GCS, or any
/// other object store. The default `LocalStorageBackend` saves to a directory.
pub trait UploadStorageBackend: Send + Sync {
    /// Store the completed upload data, returning the final storage path/URL.
    fn store(
        &self,
        session_id: &str,
        filename: &str,
        data: &[u8],
        content_type: Option<&str>,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>>;

    /// Delete a previously stored file.
    fn delete(&self, path: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;

    /// Generate a publicly accessible URL (or presigned URL) for the file.
    fn public_url(&self, path: &str) -> String;
}

/// Local filesystem storage backend.
pub struct LocalStorageBackend {
    pub base_dir: PathBuf,
    pub url_prefix: String,
}

impl LocalStorageBackend {
    pub fn new(base_dir: impl Into<PathBuf>, url_prefix: impl Into<String>) -> Self {
        Self {
            base_dir: base_dir.into(),
            url_prefix: url_prefix.into(),
        }
    }
}

/// Validate a single storage path segment (no separators, traversal, NUL, drive letters, or control chars).
fn validate_storage_segment(seg: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use std::path::{Component, Path};
    if seg.is_empty()
        || seg == "."
        || seg == ".."
        || seg.contains('/')
        || seg.contains('\\')
        || seg.contains('\0')
        || seg.contains(':')
        || seg.chars().any(|c| c.is_control())
    {
        return Err("Invalid storage path segment".into());
    }
    let mut comps = Path::new(seg).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err("Invalid storage path segment".into()),
    }
}

impl UploadStorageBackend for LocalStorageBackend {
    fn store(
        &self,
        session_id: &str,
        filename: &str,
        data: &[u8],
        _content_type: Option<&str>,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        validate_storage_segment(session_id)?;
        validate_storage_segment(filename)?;
        std::fs::create_dir_all(&self.base_dir)?;
        let canonical_base = std::fs::canonicalize(&self.base_dir)?;
        let dir = canonical_base.join(session_id);
        std::fs::create_dir_all(&dir)?;
        let canonical_dir = std::fs::canonicalize(&dir)?;
        if !canonical_dir.starts_with(&canonical_base) {
            return Err("Storage directory escapes base_dir".into());
        }
        let path = canonical_dir.join(filename);
        if !path.starts_with(&canonical_base) {
            return Err("Storage path escapes base_dir".into());
        }
        if let Ok(meta) = std::fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() {
                return Err("Refusing to overwrite symlink in storage backend".into());
            }
        }
        std::fs::write(&path, data)?;
        Ok(format!("{session_id}/{filename}"))
    }

    fn delete(&self, path: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let trimmed = path.trim_start_matches(['/', '\\']);
        if trimmed.is_empty() || trimmed.contains('\0') {
            return Err("Invalid storage path".into());
        }
        let canonical_base = std::fs::canonicalize(&self.base_dir)?;
        let candidate = if std::path::Path::new(path).is_absolute() {
            PathBuf::from(path)
        } else {
            canonical_base.join(trimmed)
        };
        let canonical_target = match std::fs::canonicalize(&candidate) {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        if !canonical_target.starts_with(&canonical_base) || !canonical_target.is_file() {
            return Err("Refusing to delete path outside base_dir".into());
        }
        std::fs::remove_file(canonical_target)?;
        Ok(())
    }

    fn public_url(&self, path: &str) -> String {
        format!(
            "{}/{}",
            self.url_prefix.trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }
}

// ---------------------------------------------------------------------------
//  Image Transform Pipeline
// ---------------------------------------------------------------------------

/// Describes an image transformation operation to apply after upload.
#[derive(Debug, Clone)]
pub enum ImageTransform {
    /// Resize to fit within max width × height, preserving aspect ratio.
    Resize { max_width: u32, max_height: u32 },
    /// Crop to exact dimensions from center.
    CropCenter { width: u32, height: u32 },
    /// Generate a thumbnail at the given size.
    Thumbnail(u32),
    /// Apply a text watermark.
    Watermark { text: String, opacity: f32 },
    /// Convert to a specific format.
    ConvertFormat(String),
}

/// A pipeline of image transformations to apply after upload completion.
#[derive(Debug, Clone, Default)]
pub struct ImageTransformPipeline {
    pub transforms: Vec<ImageTransform>,
}

impl ImageTransformPipeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a resize step.
    #[must_use]
    pub fn resize(mut self, max_width: u32, max_height: u32) -> Self {
        self.transforms.push(ImageTransform::Resize {
            max_width,
            max_height,
        });
        self
    }

    /// Add a center-crop step.
    #[must_use]
    pub fn crop_center(mut self, width: u32, height: u32) -> Self {
        self.transforms
            .push(ImageTransform::CropCenter { width, height });
        self
    }

    /// Add a thumbnail generation step.
    #[must_use]
    pub fn thumbnail(mut self, size: u32) -> Self {
        self.transforms.push(ImageTransform::Thumbnail(size));
        self
    }

    /// Add a watermark step.
    #[must_use]
    pub fn watermark(mut self, text: impl Into<String>, opacity: f32) -> Self {
        self.transforms.push(ImageTransform::Watermark {
            text: text.into(),
            opacity,
        });
        self
    }

    /// Add a format conversion step.
    #[must_use]
    pub fn convert(mut self, format: impl Into<String>) -> Self {
        self.transforms
            .push(ImageTransform::ConvertFormat(format.into()));
        self
    }

    /// Returns true if this pipeline has no steps.
    pub fn is_empty(&self) -> bool {
        self.transforms.is_empty()
    }

    /// Describe the pipeline as a human-readable summary.
    pub fn describe(&self) -> String {
        self.transforms
            .iter()
            .map(|t| match t {
                ImageTransform::Resize {
                    max_width,
                    max_height,
                } => {
                    format!("resize({max_width}×{max_height})")
                }
                ImageTransform::CropCenter { width, height } => {
                    format!("crop({width}×{height})")
                }
                ImageTransform::Thumbnail(s) => format!("thumb({s})"),
                ImageTransform::Watermark { text, opacity } => {
                    format!("watermark(\"{text}\",{opacity})")
                }
                ImageTransform::ConvertFormat(f) => format!("convert({f})"),
            })
            .collect::<Vec<_>>()
            .join(" → ")
    }

    /// Execute the full transformation pipeline on raw uploaded image bytes.
    ///
    /// Decodes the image, applies every [`ImageTransform`] step in order
    /// (resizing, center-cropping, thumbnailing, translucent badge/glyph
    /// watermarking, and format conversion), and returns the encoded output
    /// bytes along with the resulting MIME content-type.
    pub fn apply(&self, input_bytes: &[u8]) -> Result<(Vec<u8>, &'static str), String> {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(input_bytes))
            .with_guessed_format()
            .map_err(|e| format!("Failed to inspect image format: {e}"))?;
        let detected = reader.format();
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8_192);
        limits.max_image_height = Some(8_192);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let mut img = reader
            .decode()
            .map_err(|e| format!("Failed to decode image payload: {e}"))?;

        let mut target_format = match detected {
            Some(image::ImageFormat::WebP) => image::ImageFormat::WebP,
            Some(image::ImageFormat::Jpeg) => image::ImageFormat::Jpeg,
            _ => image::ImageFormat::Png,
        };

        for step in &self.transforms {
            match step {
                ImageTransform::Resize {
                    max_width,
                    max_height,
                } => {
                    let w = (*max_width).max(1);
                    let h = (*max_height).max(1);
                    img = img.resize(w, h, image::imageops::FilterType::Lanczos3);
                }
                ImageTransform::CropCenter { width, height } => {
                    let iw = img.width();
                    let ih = img.height();
                    if iw > 0 && ih > 0 {
                        let cw = (*width).max(1).min(iw);
                        let ch = (*height).max(1).min(ih);
                        let x = (iw - cw) / 2;
                        let y = (ih - ch) / 2;
                        img = img.crop_imm(x, y, cw, ch);
                    }
                }
                ImageTransform::Thumbnail(size) => {
                    let s = (*size).max(1);
                    img = img.thumbnail(s, s);
                }
                ImageTransform::Watermark { text, opacity } => {
                    img = apply_text_watermark(img, text, *opacity);
                }
                ImageTransform::ConvertFormat(fmt) => {
                    target_format = match fmt.trim().to_ascii_lowercase().as_str() {
                        "webp" => image::ImageFormat::WebP,
                        "jpeg" | "jpg" => image::ImageFormat::Jpeg,
                        "png" => image::ImageFormat::Png,
                        other => {
                            return Err(format!("Unsupported output image format: '{other}'"));
                        }
                    };
                }
            }
        }

        let mut out = std::io::Cursor::new(Vec::new());
        let mime = match target_format {
            image::ImageFormat::WebP => {
                img.write_to(&mut out, image::ImageFormat::WebP)
                    .map_err(|e| format!("WebP encode failed: {e}"))?;
                "image/webp"
            }
            image::ImageFormat::Jpeg => {
                img.to_rgb8()
                    .write_to(&mut out, image::ImageFormat::Jpeg)
                    .map_err(|e| format!("JPEG encode failed: {e}"))?;
                "image/jpeg"
            }
            _ => {
                img.write_to(&mut out, image::ImageFormat::Png)
                    .map_err(|e| format!("PNG encode failed: {e}"))?;
                "image/png"
            }
        };

        Ok((out.into_inner(), mime))
    }
}

fn glyph_3x5(ch: char) -> [u8; 5] {
    match ch.to_ascii_uppercase() {
        'A' => [0b010, 0b101, 0b111, 0b101, 0b101],
        'B' => [0b110, 0b101, 0b110, 0b101, 0b110],
        'C' => [0b011, 0b100, 0b100, 0b100, 0b011],
        'D' => [0b110, 0b101, 0b101, 0b101, 0b110],
        'E' => [0b111, 0b100, 0b110, 0b100, 0b111],
        'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
        'G' => [0b011, 0b100, 0b101, 0b101, 0b011],
        'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        'I' => [0b111, 0b010, 0b010, 0b010, 0b111],
        'J' => [0b001, 0b001, 0b001, 0b101, 0b010],
        'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
        'L' => [0b100, 0b100, 0b100, 0b100, 0b111],
        'M' => [0b101, 0b111, 0b101, 0b101, 0b101],
        'N' => [0b111, 0b101, 0b101, 0b101, 0b101],
        'O' => [0b010, 0b101, 0b101, 0b101, 0b010],
        'P' => [0b110, 0b101, 0b110, 0b100, 0b100],
        'Q' => [0b010, 0b101, 0b101, 0b111, 0b011],
        'R' => [0b110, 0b101, 0b110, 0b101, 0b101],
        'S' => [0b011, 0b100, 0b010, 0b001, 0b110],
        'T' => [0b111, 0b010, 0b010, 0b010, 0b010],
        'U' => [0b101, 0b101, 0b101, 0b101, 0b111],
        'V' => [0b101, 0b101, 0b101, 0b101, 0b010],
        'W' => [0b101, 0b101, 0b111, 0b111, 0b101],
        'X' => [0b101, 0b101, 0b010, 0b101, 0b101],
        'Y' => [0b101, 0b101, 0b010, 0b010, 0b010],
        'Z' => [0b111, 0b001, 0b010, 0b100, 0b111],
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b110, 0b001, 0b010, 0b100, 0b111],
        '3' => [0b110, 0b001, 0b110, 0b001, 0b110],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b110, 0b001, 0b110],
        '6' => [0b011, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b110],
        '.' => [0b000, 0b000, 0b000, 0b000, 0b010],
        '-' => [0b000, 0b000, 0b111, 0b000, 0b000],
        ' ' => [0b000, 0b000, 0b000, 0b000, 0b000],
        _ => [0b111, 0b101, 0b111, 0b101, 0b111],
    }
}

fn apply_text_watermark(img: image::DynamicImage, text: &str, opacity: f32) -> image::DynamicImage {
    let mut rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 || text.is_empty() {
        return image::DynamicImage::ImageRgba8(rgba);
    }

    let alpha = opacity.clamp(0.05, 1.0);
    let chars: Vec<char> = text.chars().take(24).collect();
    let scale = if w >= 400 { 2u32 } else { 1u32 };
    let text_w = (chars.len() as u32) * (4 * scale);
    let text_h = 5 * scale;
    let pad = 4 * scale;

    let box_w = (text_w + pad * 2).min(w);
    let box_h = (text_h + pad * 2).min(h);
    let start_x = w.saturating_sub(box_w + pad);
    let start_y = h.saturating_sub(box_h + pad);

    // Subtle dark backing pill for readability
    let bg_alpha = alpha * 0.45;
    for py in start_y..(start_y + box_h).min(h) {
        for px in start_x..(start_x + box_w).min(w) {
            let p = rgba.get_pixel_mut(px, py);
            p[0] = ((p[0] as f32) * (1.0 - bg_alpha)) as u8;
            p[1] = ((p[1] as f32) * (1.0 - bg_alpha)) as u8;
            p[2] = ((p[2] as f32) * (1.0 - bg_alpha)) as u8;
        }
    }

    // Crisp white glyph overlay
    for (idx, ch) in chars.iter().enumerate() {
        let rows = glyph_3x5(*ch);
        let gx = start_x + pad + (idx as u32) * (4 * scale);
        let gy = start_y + pad;
        for (ry, row_bits) in rows.iter().enumerate() {
            for rx in 0..3u32 {
                if (row_bits & (1 << (2 - rx))) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = gx + rx * scale + sx;
                            let py = gy + (ry as u32) * scale + sy;
                            if px < w && py < h {
                                let p = rgba.get_pixel_mut(px, py);
                                p[0] = ((p[0] as f32) * (1.0 - alpha) + 255.0 * alpha) as u8;
                                p[1] = ((p[1] as f32) * (1.0 - alpha) + 255.0 * alpha) as u8;
                                p[2] = ((p[2] as f32) * (1.0 - alpha) + 255.0 * alpha) as u8;
                            }
                        }
                    }
                }
            }
        }
    }

    image::DynamicImage::ImageRgba8(rgba)
}

/// Client-side upload progress bar script (embeddable in RSX templates).
///
/// Returns a `<script>` snippet that:
/// - Shows a progress bar with percentage
/// - Updates in real-time via XMLHttpRequest `progress` events
/// - Supports file preview for images
pub const UPLOAD_PROGRESS_SCRIPT: &str = r#"
<script>
(function() {
    document.querySelectorAll('[data-yav-upload]').forEach(function(form) {
        var input = form.querySelector('input[type=file]');
        var bar = form.querySelector('.yav-upload-bar');
        var pct = form.querySelector('.yav-upload-pct');
        var preview = form.querySelector('.yav-upload-preview');
        if (input && preview) {
            input.addEventListener('change', function() {
                if (input.files[0] && input.files[0].type.startsWith('image/')) {
                    var reader = new FileReader();
                    reader.onload = function(e) {
                        preview.src = e.target.result;
                        preview.style.display = 'block';
                    };
                    reader.readAsDataURL(input.files[0]);
                }
            });
        }
        form.addEventListener('submit', function(e) {
            e.preventDefault();
            var fd = new FormData(form);
            var xhr = new XMLHttpRequest();
            xhr.open(form.method || 'POST', form.action);
            var csrfMeta = document.querySelector('meta[name="csrf-token"]');
            var csrfInput = form.querySelector('input[name="_csrf"]');
            var csrfToken = csrfInput ? csrfInput.value : (csrfMeta ? csrfMeta.content : '');
            if (csrfToken) {
                try {
                    var target = new URL(form.action || window.location.href, window.location.href);
                    if (target.origin === window.location.origin) {
                        xhr.setRequestHeader('X-CSRF-Token', csrfToken);
                    }
                } catch (_) {}
            }
            xhr.upload.addEventListener('progress', function(ev) {
                if (ev.lengthComputable && bar && pct) {
                    var p = Math.round((ev.loaded / ev.total) * 100);
                    bar.style.width = p + '%';
                    pct.textContent = p + '%';
                }
            });
            xhr.onload = function() {
                if (xhr.status >= 200 && xhr.status < 300) {
                    if (bar) bar.style.width = '100%';
                    if (pct) pct.textContent = 'Done!';
                } else {
                    if (pct) pct.textContent = 'Upload failed (' + xhr.status + ')';
                }
            };
            xhr.onerror = function() {
                if (pct) pct.textContent = 'Network error';
            };
            xhr.send(fd);
        });
    });
})();
</script>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_chunked_uploader_session_lifecycle() {
        let uploader = ChunkedUploader::new();

        let mut meta = HashMap::new();
        meta.insert("filename".to_string(), "invoice.pdf".to_string());

        let session = uploader.create_session("sess_001", 10, meta);
        assert_eq!(session.current_offset, 0);
        assert_eq!(session.total_size, 10);
        assert_eq!(uploader.get_offset("sess_001"), Some(0));

        // Append 4 bytes at offset 0
        let off1 = uploader
            .append_chunk("sess_001", 0, b"1234")
            .expect("First chunk should succeed");
        assert_eq!(off1, 4);

        // Attempting to append at wrong offset 2 -> OffsetMismatch
        let err = uploader.append_chunk("sess_001", 2, b"5678").unwrap_err();
        assert_eq!(
            err,
            TusError::OffsetMismatch {
                expected: 4,
                received: 2
            }
        );

        // Append remaining 6 bytes at offset 4
        let off2 = uploader
            .append_chunk("sess_001", 4, b"567890")
            .expect("Second chunk should succeed");
        assert_eq!(off2, 10);

        let data = uploader
            .take_completed_data("sess_001")
            .expect("Data should be completed");
        assert_eq!(data, b"1234567890");

        assert!(uploader.delete_session("sess_001"));
        assert_eq!(uploader.get_offset("sess_001"), None);
    }

    #[test]
    fn test_chunked_uploader_disk_spooling() {
        let temp_dir = std::env::temp_dir().join(format!("yav_test_tus_{}", std::process::id()));
        let uploader = ChunkedUploader::with_spool_dir(&temp_dir);

        let session = uploader.create_session("sess_spool", 6, HashMap::new());
        assert_eq!(session.current_offset, 0);

        let off1 = uploader.append_chunk("sess_spool", 0, b"abc").unwrap();
        assert_eq!(off1, 3);

        let off2 = uploader.append_chunk("sess_spool", 3, b"def").unwrap();
        assert_eq!(off2, 6);

        let data = uploader.take_completed_data("sess_spool").unwrap();
        assert_eq!(data, b"abcdef");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_chunked_uploader_in_memory_size_limit() {
        let uploader = ChunkedUploader::new();
        let oversized = MAX_IN_MEMORY_UPLOAD_BYTES + 4096;
        let _ = uploader.create_session("sess_large", oversized, HashMap::new());

        // In-memory appending exceeding MAX_IN_MEMORY_UPLOAD_BYTES is rejected
        let chunk = vec![0u8; 1024];
        // Pretend session already at MAX_IN_MEMORY_UPLOAD_BYTES
        {
            let mut map = uploader.sessions.write().unwrap();
            let sess = map.get_mut("sess_large").unwrap();
            sess.current_offset = MAX_IN_MEMORY_UPLOAD_BYTES;
        }

        let err = uploader
            .append_chunk("sess_large", MAX_IN_MEMORY_UPLOAD_BYTES, &chunk)
            .unwrap_err();
        assert_eq!(
            err,
            TusError::ExceedsMemoryLimit {
                max_allowed: MAX_IN_MEMORY_UPLOAD_BYTES
            }
        );
    }

    #[test]
    fn test_image_transform_pipeline_apply_real_image() {
        let img = image::RgbaImage::from_pixel(120, 80, image::Rgba([20, 80, 200, 255]));
        let mut raw = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut raw, image::ImageFormat::Png)
            .unwrap();

        let pipeline = ImageTransformPipeline::new()
            .resize(64, 64)
            .crop_center(40, 30)
            .watermark("YAV", 0.7)
            .convert("webp");

        let (out_bytes, mime) = pipeline
            .apply(&raw.into_inner())
            .expect("pipeline apply must succeed");
        assert_eq!(mime, "image/webp");
        let decoded = image::load_from_memory(&out_bytes).expect("output webp must decode");
        assert_eq!(decoded.width(), 40);
        assert_eq!(decoded.height(), 30);
    }
}
