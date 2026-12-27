//! Tailwind CSS standalone CLI binary management and compilation.
//!
//! Downloads and executes the standalone Tailwind CLI without requiring Node.js or npm.

use std::path::{Path, PathBuf};

/// Error types related to Tailwind CLI management and execution.
#[derive(Debug)]
pub enum TailwindError {
    /// Failed to download the binary.
    DownloadFailed(String),
    /// The standalone binary was not found locally.
    BinaryNotFound(String),
    /// Compilation exited with a non-zero exit code.
    BuildFailed(String),
    /// The current OS or architecture is not supported by standalone Tailwind CLI.
    UnsupportedPlatform(String),
    /// Downloaded binary SHA256 checksum did not match the expected value.
    ChecksumMismatch {
        /// Expected SHA256 hex string.
        expected: String,
        /// Actual computed SHA256 hex string.
        actual: String,
    },
    /// An I/O error occurred.
    Io(std::io::Error),
    /// A network error occurred while downloading the binary.
    Network(reqwest::Error),
}

impl std::fmt::Display for TailwindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DownloadFailed(msg) => write!(f, "Tailwind CLI download failed: {msg}"),
            Self::BinaryNotFound(msg) => write!(f, "Tailwind binary not found: {msg}"),
            Self::BuildFailed(msg) => write!(f, "Tailwind build failed: {msg}"),
            Self::UnsupportedPlatform(msg) => write!(f, "Unsupported platform for Tailwind: {msg}"),
            Self::ChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    "Tailwind binary SHA256 mismatch: expected {expected}, got {actual}"
                )
            }
            Self::Io(err) => write!(f, "I/O error during Tailwind operation: {err}"),
            Self::Network(err) => write!(f, "Network error during Tailwind operation: {err}"),
        }
    }
}

impl std::error::Error for TailwindError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Network(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for TailwindError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<reqwest::Error> for TailwindError {
    fn from(err: reqwest::Error) -> Self {
        Self::Network(err)
    }
}

/// Detects the Tailwind standalone release platform target for a given OS and architecture.
pub fn detect_platform(os: &str, arch: &str) -> Result<String, TailwindError> {
    let os_name = match os {
        "windows" => "windows",
        "macos" | "darwin" => "macos",
        "linux" => "linux",
        other => {
            return Err(TailwindError::UnsupportedPlatform(format!(
                "Unsupported operating system: {other}"
            )))
        }
    };

    let arch_name = match arch {
        "x86_64" | "x64" | "amd64" => "x64",
        "aarch64" | "arm64" => "arm64",
        "arm" | "armv7" if os_name == "linux" => "armv7",
        other => {
            return Err(TailwindError::UnsupportedPlatform(format!(
                "Unsupported CPU architecture '{other}' for {os_name}"
            )))
        }
    };

    if os_name == "windows" {
        Ok(format!("{os_name}-{arch_name}.exe"))
    } else {
        Ok(format!("{os_name}-{arch_name}"))
    }
}

/// Detects the platform identifier for the current runtime host.
pub fn current_platform() -> Result<String, TailwindError> {
    detect_platform(std::env::consts::OS, std::env::consts::ARCH)
}

/// Constructs the GitHub release download URL for the standalone Tailwind CLI.
pub fn construct_download_url(version: &str, platform: &str) -> String {
    let clean_version = version.trim_start_matches('v');
    format!(
        "https://github.com/tailwindlabs/tailwindcss/releases/download/v{clean_version}/tailwindcss-{platform}"
    )
}

/// Validates that a version string matches the strict `MAJOR.MINOR.PATCH` format
/// (with optional leading `v`). Rejects path traversal characters, whitespace,
/// and pre-release/build metadata to prevent cache path injection.
pub fn validate_version(version: &str) -> Result<(), TailwindError> {
    let clean = version.trim().trim_start_matches('v');
    if clean.is_empty() {
        return Err(TailwindError::DownloadFailed(
            "Tailwind version string is empty".to_string(),
        ));
    }
    let mut parts = clean.split('.');
    let major = parts.next().and_then(|p| p.parse::<u32>().ok());
    let minor = parts.next().and_then(|p| p.parse::<u32>().ok());
    let patch = parts.next().and_then(|p| p.parse::<u32>().ok());
    let no_extra = parts.next().is_none();
    if let (Some(_), Some(_), Some(_), true) = (major, minor, patch, no_extra) {
        // Ensure no extra components or path characters
        if !clean.contains('/') && !clean.contains('\\') && !clean.contains("..") {
            return Ok(());
        }
    }
    Err(TailwindError::DownloadFailed(format!(
        "Invalid Tailwind version '{version}': expected format MAJOR.MINOR.PATCH (e.g. 3.4.17)"
    )))
}

/// Returns `true` when the input CSS uses Tailwind CSS v4 CSS-first syntax (`@import "tailwindcss"` or `@theme`).
#[must_use]
pub fn is_tailwind_v4_css(css: &str) -> bool {
    let lower = css.to_ascii_lowercase();
    lower.contains("@import \"tailwindcss\"")
        || lower.contains("@import 'tailwindcss'")
        || lower.contains("@import url(\"tailwindcss\")")
        || lower.contains("@theme ")
        || lower.contains("@theme{")
}

/// Returns the official pinned SHA-256 checksum for a known Tailwind standalone release and platform.
pub fn known_sha256_for_binary(version: &str, platform: &str) -> Option<&'static str> {
    let clean_version = version.trim_start_matches('v');
    match (clean_version, platform) {
        // Tailwind CSS v3.4.17 official SHA-256 checksums
        ("3.4.17", "linux-arm64") => {
            Some("69b1378b8133192d7d2feb12a116fa12d035594f58db3eff215879e4ad8cf39b")
        }
        ("3.4.17", "linux-x64") => {
            Some("7d24f7fa191d2193b78cd5f5a42a6093e14409521908529f42d80b11fde1f1d4")
        }
        ("3.4.17", "macos-arm64") => {
            Some("a1d0c7985759accca0bf12e51ac1dcbf0f6cf2fffb62e6e0f62d091c477a10a3")
        }
        ("3.4.17", "macos-x64") => {
            Some("6cbdad74be776c087ffa5e9a057512c54898f9fe8828d3362212dfe32fc933a3")
        }
        ("3.4.17", "windows-arm64.exe") => {
            Some("76f516476784c00f1562160b5758e3d8f0e6c48957efb26b5b50fbdfd76aa382")
        }
        ("3.4.17", "windows-x64.exe") => {
            Some("67f1c5e3f5a03406a7bf5badf5ada09b79f3ae78ec43450c15f7e983068da346")
        }
        // Tailwind CSS v4.3.5 official SHA-256 checksums
        // Source: https://github.com/tailwindlabs/tailwindcss/releases/download/v4.3.5/sha256sums.txt
        ("4.3.5", "linux-arm64") => {
            Some("ffcd0d21dbd7c605dc12743ff0c0b47debc963c86b399674084c1c8f2c96ecad")
        }
        ("4.3.5", "linux-arm64-musl") => {
            Some("564dad3028c029b0c69042c66a7a79873ed7289b73fcb7b37973fbf79cb9a32f")
        }
        ("4.3.5", "linux-x64") => {
            Some("e47695cee3f0d90623a91f3939b08bdee610eb5ad99340adff9d4145b284d6cc")
        }
        ("4.3.5", "linux-x64-musl") => {
            Some("bb050edd13f15006d872a9bb1772b908618a8df6806d30bf095cba26a09e640b")
        }
        ("4.3.5", "macos-arm64") => {
            Some("f3f4f5d1727e2b693b8f1c9a1492b5dd87008c86ea286bee1589cb458e6235fc")
        }
        ("4.3.5", "macos-x64") => {
            Some("a63702686a3ed048b3135d84a73be49ea9d47f880c9b20e54b3ef60934ad8cdf")
        }
        ("4.3.5", "windows-x64.exe") => {
            Some("2803583268c53f4713e89943e211081fddb186c0a4a7d07b5c342c6ae853ec95")
        }
        _ => None,
    }
}

/// Manages fetching, caching, and running the standalone Tailwind CSS CLI.
#[derive(Debug, Clone)]
pub struct TailwindManager {
    version: String,
    cache_dir: PathBuf,
}

impl TailwindManager {
    /// Returns the global cache directory for Tailwind standalone binaries
    /// (`$YAV_CACHE_DIR/tailwind` or OS cache default via [`crate::cache_store::resolve_cache_dir`]).
    pub fn default_cache_dir() -> PathBuf {
        crate::cache_store::resolve_cache_dir().join("tailwind")
    }

    /// Creates a new `TailwindManager` with the specified version string.
    pub fn new(version: impl Into<String>) -> Self {
        Self {
            version: version.into(),
            cache_dir: Self::default_cache_dir(),
        }
    }

    /// Overrides the default cache directory (`.yav/cache/tailwind`).
    pub fn with_cache_dir(mut self, cache_dir: impl Into<PathBuf>) -> Self {
        self.cache_dir = cache_dir.into();
        self
    }

    /// Returns the configured version string.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Returns the cache directory.
    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Computes the expected binary file name for the current platform.
    pub fn binary_filename(&self) -> Result<String, TailwindError> {
        let platform = current_platform()?;
        Ok(format!("tailwindcss-{platform}"))
    }

    /// Returns the full cached path for the current platform's binary.
    pub fn binary_path(&self) -> Result<PathBuf, TailwindError> {
        validate_version(&self.version)?;
        let filename = self.binary_filename()?;
        let clean_version = self.version.trim_start_matches('v');
        Ok(self.cache_dir.join(clean_version).join(filename))
    }

    /// Returns true if the binary already exists in the cache (checking both global and local fallback).
    pub fn is_cached(&self) -> bool {
        if let Ok(p) = self.binary_path() {
            if p.is_file() {
                return true;
            }
        }
        let local_fallback = PathBuf::from(".yav/cache/tailwind")
            .join(self.version.trim_start_matches('v'))
            .join(self.binary_filename().unwrap_or_default());
        local_fallback.is_file()
    }

    async fn verify_or_prepare_cached_binary(
        &self,
        candidate: &Path,
        delete_on_mismatch: bool,
    ) -> Result<bool, TailwindError> {
        if !candidate.is_file() {
            return Ok(false);
        }
        let platform = current_platform()?;
        if let Some(expected_hash) = known_sha256_for_binary(&self.version, &platform) {
            const MAX_CACHED_BINARY_BYTES: u64 = 150 * 1024 * 1024;
            let cand_buf = candidate.to_path_buf();
            let hash_res = tokio::task::spawn_blocking(move || {
                crate::cache_store::sha256_file_hex(&cand_buf, MAX_CACHED_BINARY_BYTES)
            })
            .await
            .map_err(|e| TailwindError::DownloadFailed(format!("Hash task failed: {e}")))?;
            match hash_res {
                Ok(actual) => {
                    if !crate::cache_store::verify_digest_hex_constant_time(&actual, expected_hash)
                    {
                        tracing::warn!(
                            "Cached Tailwind binary checksum mismatch at {} (expected {}, got {})",
                            candidate.display(),
                            expected_hash,
                            actual
                        );
                        if delete_on_mismatch {
                            let _ = tokio::fs::remove_file(candidate).await;
                        }
                        return Ok(false);
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        "Refusing cached Tailwind binary at {}: {err}",
                        candidate.display()
                    );
                    if delete_on_mismatch {
                        let _ = tokio::fs::remove_file(candidate).await;
                    }
                    return Ok(false);
                }
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(metadata) = tokio::fs::metadata(candidate).await {
                let mut perms = metadata.permissions();
                if perms.mode() & 0o111 == 0 {
                    perms.set_mode(0o755);
                    let _ = tokio::fs::set_permissions(candidate, perms).await;
                }
            }
        }
        tracing::debug!(
            "Using cached Tailwind CLI binary at {}",
            candidate.display()
        );
        Ok(true)
    }

    /// Ensures the Tailwind CLI binary is available locally, downloading if necessary.
    /// Validates the version string and re-verifies checksums for cached binaries.
    pub async fn ensure_binary(&self) -> Result<PathBuf, TailwindError> {
        validate_version(&self.version)?;
        let bin_path = self.binary_path()?;
        if self
            .verify_or_prepare_cached_binary(&bin_path, true)
            .await?
        {
            return Ok(bin_path);
        }

        let local_fallback = PathBuf::from(".yav/cache/tailwind")
            .join(self.version.trim_start_matches('v'))
            .join(self.binary_filename().unwrap_or_default());
        if self
            .verify_or_prepare_cached_binary(&local_fallback, false)
            .await?
        {
            return Ok(local_fallback);
        }

        self.download_binary(&bin_path, None).await?;
        Ok(bin_path)
    }

    /// Downloads the standalone Tailwind CLI binary from GitHub releases.
    pub async fn download_binary(
        &self,
        dest_path: &Path,
        expected_sha256: Option<&str>,
    ) -> Result<(), TailwindError> {
        self.download_binary_with_progress(dest_path, expected_sha256, |_, _| {})
            .await
    }

    /// Downloads the standalone Tailwind CLI binary with a progress callback `(downloaded_bytes, total_bytes)`.
    pub async fn download_binary_with_progress<F>(
        &self,
        dest_path: &Path,
        expected_sha256: Option<&str>,
        mut on_progress: F,
    ) -> Result<(), TailwindError>
    where
        F: FnMut(u64, Option<u64>),
    {
        if let Some(parent) = dest_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        let platform = current_platform()?;
        let url = construct_download_url(&self.version, &platform);
        tracing::info!("Downloading Tailwind standalone CLI from {}", url);

        static TW_HTTP_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
        let client = TW_HTTP_CLIENT.get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(15))
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        });

        let response = client.get(&url).send().await?;
        if !response.status().is_success() {
            return Err(TailwindError::DownloadFailed(format!(
                "Failed to download Tailwind CLI from {url}: HTTP status {}",
                response.status()
            )));
        }

        // Require a pinned or explicitly provided SHA-256 checksum before downloading so we
        // never write unverified executables to disk (even temporarily).
        let resolved_expected =
            expected_sha256.or_else(|| known_sha256_for_binary(&self.version, &platform));
        let Some(expected) = resolved_expected else {
            return Err(TailwindError::ChecksumMismatch {
                expected: "N/A (no pinned checksum for this version)".to_string(),
                actual: format!(
                    "No SHA-256 checksum available for Tailwind v{} ({}). \
                     Refusing to execute unverified binary. \
                     Use a pinned version (e.g. 3.4.17 or 4.3.5) or provide an explicit checksum.",
                    self.version, platform
                ),
            });
        };

        if let Ok(meta) = std::fs::symlink_metadata(dest_path) {
            if meta.file_type().is_symlink() {
                return Err(TailwindError::DownloadFailed(format!(
                    "Refusing to overwrite symlink Tailwind target '{}'",
                    dest_path.display()
                )));
            }
        }

        const MAX_BINARY_BYTES: u64 = 150 * 1024 * 1024;
        let total_size = response.content_length();
        if let Some(len) = total_size {
            if len > MAX_BINARY_BYTES {
                return Err(TailwindError::DownloadFailed(format!(
                    "Tailwind binary exceeds maximum allowed size ({len} bytes)"
                )));
            }
        }

        static TW_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let seq = TW_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temp_dest =
            dest_path.with_extension(format!("tmp.{}.{}.{}", std::process::id(), nanos, seq));

        let mut temp_file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_dest)?;
        let mut downloaded: u64 = 0;
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();

        let mut response = response;
        while let Some(chunk) = response.chunk().await? {
            downloaded += chunk.len() as u64;
            if downloaded > MAX_BINARY_BYTES {
                drop(temp_file);
                let _ = tokio::fs::remove_file(&temp_dest).await;
                return Err(TailwindError::DownloadFailed(
                    "Tailwind binary stream exceeded maximum allowed size (150 MB)".into(),
                ));
            }
            use std::io::Write;
            if let Err(err) = temp_file.write_all(&chunk) {
                drop(temp_file);
                let _ = tokio::fs::remove_file(&temp_dest).await;
                return Err(err.into());
            }
            hasher.update(&chunk);
            on_progress(downloaded, total_size);
        }
        if let Err(err) = temp_file.sync_all() {
            drop(temp_file);
            let _ = tokio::fs::remove_file(&temp_dest).await;
            return Err(err.into());
        }
        drop(temp_file);

        let actual = format!("{:x}", hasher.finalize());
        if !crate::cache_store::verify_digest_hex_constant_time(&actual, expected) {
            let _ = tokio::fs::remove_file(&temp_dest).await;
            return Err(TailwindError::ChecksumMismatch {
                expected: expected.to_string(),
                actual,
            });
        }
        tracing::info!("Verified SHA-256 checksum for tailwindcss-{platform}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(0o755);
            if let Err(err) = std::fs::set_permissions(&temp_dest, perms) {
                let _ = tokio::fs::remove_file(&temp_dest).await;
                return Err(err.into());
            }
        }

        tokio::fs::rename(&temp_dest, dest_path).await?;
        if let Some(max_bytes) = crate::cache_store::resolve_cache_max_bytes() {
            let cache_root = self.cache_dir.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = crate::cache_store::prune_cache_dir(&cache_root, max_bytes);
            })
            .await;
        }

        tracing::info!("Tailwind standalone CLI saved to {}", dest_path.display());
        Ok(())
    }

    /// Builds the command line argument list for running Tailwind CLI.
    pub fn build_args(
        &self,
        input_css: &Path,
        output_css: &Path,
        content_paths: &[impl AsRef<Path>],
        minify: bool,
    ) -> Vec<String> {
        let mut args = vec![
            "-i".to_string(),
            input_css.to_string_lossy().to_string(),
            "-o".to_string(),
            output_css.to_string_lossy().to_string(),
        ];

        if !content_paths.is_empty() {
            let patterns: Vec<String> = content_paths
                .iter()
                .map(|p| {
                    let s = p.as_ref().to_string_lossy().replace('\\', "/");
                    if s == "src" || s == "./src" {
                        "./src/**/*.{rs,html,yav,rsx,yavml}".to_string()
                    } else if s == "public" || s == "./public" {
                        "./public/**/*.{html,js}".to_string()
                    } else if s.ends_with("/src") {
                        format!("{s}/**/*.{{rs,html,yav,rsx,yavml}}")
                    } else if s.ends_with("/public") {
                        format!("{s}/**/*.{{html,js}}")
                    } else {
                        s
                    }
                })
                .collect();
            args.push("--content".to_string());
            args.push(patterns.join(","));
        }

        if minify {
            args.push("--minify".to_string());
        }

        args
    }

    /// Executes a Tailwind CSS build.
    pub async fn run_build(
        &self,
        input_css: impl AsRef<Path>,
        output_css: impl AsRef<Path>,
        content_paths: &[impl AsRef<Path>],
        minify: bool,
    ) -> Result<(), TailwindError> {
        let bin_path = self.ensure_binary().await?;
        let mut effective_paths: Vec<PathBuf> = content_paths
            .iter()
            .map(|p| p.as_ref().to_path_buf())
            .collect();
        if let Some(safelist) = ensure_yav_ui_safelist(&self.cache_dir) {
            effective_paths.push(safelist);
        }
        let args = self.build_args(
            input_css.as_ref(),
            output_css.as_ref(),
            &effective_paths,
            minify,
        );

        tracing::info!("Compiling Tailwind CSS with binary {}", bin_path.display());
        let status = tokio::process::Command::new(&bin_path)
            .args(&args)
            .status()
            .await?;

        if !status.success() {
            return Err(TailwindError::BuildFailed(format!(
                "Tailwind build process exited with status: {}",
                status
            )));
        }

        Ok(())
    }

    /// Starts Tailwind CSS in watch mode, returning the spawned child process.
    pub fn run_watch(
        &self,
        input_css: impl AsRef<Path>,
        output_css: impl AsRef<Path>,
        content_paths: &[impl AsRef<Path>],
    ) -> Result<tokio::process::Child, TailwindError> {
        let mut bin_path = self.binary_path()?;
        if !bin_path.is_file() {
            let local_fallback = PathBuf::from(".yav/cache/tailwind")
                .join(self.version.trim_start_matches('v'))
                .join(self.binary_filename().unwrap_or_default());
            if local_fallback.is_file() {
                bin_path = local_fallback;
            } else {
                return Err(TailwindError::BinaryNotFound(format!(
                    "Tailwind binary not found at '{}'. Call ensure_binary() first.",
                    bin_path.display()
                )));
            }
        }

        let mut effective_paths: Vec<PathBuf> = content_paths
            .iter()
            .map(|p| p.as_ref().to_path_buf())
            .collect();
        if let Some(safelist) = ensure_yav_ui_safelist(&self.cache_dir) {
            effective_paths.push(safelist);
        }
        let mut args = self.build_args(
            input_css.as_ref(),
            output_css.as_ref(),
            &effective_paths,
            false,
        );
        args.push("--watch".to_string());

        let child = tokio::process::Command::new(&bin_path)
            .args(&args)
            .spawn()?;

        Ok(child)
    }
}

const YAV_UI_SAFELIST_HTML: &str = r#"<!-- Auto-generated by yav-build: preserves yav-ui component utility classes -->
<div class="hidden sr-only block inline-block flex inline-flex grid inline-grid flex-col flex-row flex-wrap items-center items-start items-end justify-between justify-center justify-end gap-1 gap-1.5 gap-2 gap-3 gap-4 gap-6 gap-8 space-y-1 space-y-2 space-y-3 space-y-4 space-y-6"></div>
<div class="grid-cols-1 grid-cols-2 grid-cols-3 grid-cols-4 md:grid-cols-2 md:grid-cols-3 lg:grid-cols-3 lg:grid-cols-4 col-span-full"></div>
<div class="p-1 p-1.5 p-2 p-3 p-4 p-5 p-6 px-2 px-2.5 px-3 px-4 px-5 px-6 py-0.5 py-1 py-1.5 py-2 py-2.5 py-3 py-4 py-8 pt-2 pt-3 pb-2 pb-4 mt-1 mt-2 mt-4 mb-2 mb-4 ml-auto mr-auto mx-auto"></div>
<div class="w-full w-4 w-5 w-6 w-8 w-9 w-10 w-12 w-64 h-4 h-5 h-6 h-8 h-9 h-10 h-12 h-screen min-h-screen max-w-md max-w-lg max-w-xl max-w-2xl max-w-4xl max-w-6xl max-w-7xl"></div>
<div class="relative fixed sticky inset-0 top-0 right-0 bottom-0 left-0 z-10 z-20 z-30 z-40 z-50 overflow-hidden overflow-x-auto overflow-y-auto"></div>
<div class="rounded rounded-md rounded-lg rounded-xl rounded-2xl rounded-full border border-b border-t border-l border-r border-slate-200 border-slate-300 border-slate-700 border-slate-800 border-zinc-200 border-zinc-800 border-indigo-500 border-emerald-500 border-rose-500 border-amber-500"></div>
<div class="bg-white bg-slate-50 bg-slate-100 bg-slate-800 bg-slate-900 bg-slate-950 bg-zinc-50 bg-zinc-900 bg-zinc-950 bg-indigo-50 bg-indigo-500 bg-indigo-600 bg-emerald-50 bg-emerald-500 bg-rose-50 bg-rose-500 bg-amber-50 bg-amber-500 bg-black/50 backdrop-blur-sm"></div>
<div class="text-xs text-sm text-base text-lg text-xl text-2xl text-3xl font-medium font-semibold font-bold font-mono tracking-tight leading-tight text-left text-center text-right truncate"></div>
<div class="text-slate-400 text-slate-500 text-slate-600 text-slate-700 text-slate-900 text-zinc-400 text-zinc-500 text-zinc-900 text-white text-indigo-600 text-emerald-600 text-rose-600 text-amber-600"></div>
<div class="dark:bg-slate-800 dark:bg-slate-900 dark:bg-slate-950 dark:bg-zinc-900 dark:bg-zinc-950 dark:border-slate-700 dark:border-slate-800 dark:border-zinc-800 dark:text-white dark:text-slate-100 dark:text-slate-300 dark:text-slate-400"></div>
<div class="shadow-sm shadow-md shadow-lg shadow-xl shadow-2xl ring-1 ring-2 ring-indigo-500/20 focus:outline-none focus:ring-2 focus:ring-indigo-500 hover:bg-slate-100 hover:bg-slate-800 hover:bg-indigo-700 transition transition-colors transition-all duration-150 duration-200 cursor-pointer disabled:opacity-50"></div>
"#;

/// Writes the auto-generated `yav-ui` Tailwind safelist HTML file inside `cache_dir`
/// so downstream `yav new` apps retain all `yav-ui` component utility classes.
pub fn ensure_yav_ui_safelist(cache_dir: &Path) -> Option<PathBuf> {
    if std::fs::create_dir_all(cache_dir).is_err() {
        return None;
    }
    let path = cache_dir.join("yav-ui-safelist.html");
    let up_to_date = std::fs::read_to_string(&path)
        .map(|existing| existing == YAV_UI_SAFELIST_HTML)
        .unwrap_or(false);
    if !up_to_date && std::fs::write(&path, YAV_UI_SAFELIST_HTML).is_err() {
        return None;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_platform_known() {
        assert_eq!(detect_platform("linux", "x86_64").unwrap(), "linux-x64");
        assert_eq!(detect_platform("linux", "aarch64").unwrap(), "linux-arm64");
        assert_eq!(detect_platform("linux", "armv7").unwrap(), "linux-armv7");
        assert_eq!(detect_platform("macos", "arm64").unwrap(), "macos-arm64");
        assert_eq!(detect_platform("darwin", "x86_64").unwrap(), "macos-x64");
        assert_eq!(
            detect_platform("windows", "x86_64").unwrap(),
            "windows-x64.exe"
        );
        assert_eq!(
            detect_platform("windows", "arm64").unwrap(),
            "windows-arm64.exe"
        );
    }

    #[test]
    fn test_detect_platform_unsupported() {
        assert!(matches!(
            detect_platform("freebsd", "x86_64"),
            Err(TailwindError::UnsupportedPlatform(_))
        ));
        assert!(matches!(
            detect_platform("linux", "mips"),
            Err(TailwindError::UnsupportedPlatform(_))
        ));
    }

    #[test]
    fn test_construct_download_url() {
        let url1 = construct_download_url("3.4.17", "linux-x64");
        assert_eq!(
            url1,
            "https://github.com/tailwindlabs/tailwindcss/releases/download/v3.4.17/tailwindcss-linux-x64"
        );

        let url2 = construct_download_url("v3.4.17", "windows-x64.exe");
        assert_eq!(
            url2,
            "https://github.com/tailwindlabs/tailwindcss/releases/download/v3.4.17/tailwindcss-windows-x64.exe"
        );
    }

    #[test]
    fn test_build_args() {
        let manager = TailwindManager::new("3.4.17");
        let input = Path::new("src/app.css");
        let output = Path::new("dist/app.css");
        let content = vec![Path::new("src/**/*.rs")];

        let args = manager.build_args(input, output, &content, true);
        assert_eq!(
            args,
            vec![
                "-i",
                "src/app.css",
                "-o",
                "dist/app.css",
                "--content",
                "src/**/*.rs",
                "--minify"
            ]
        );

        let dev_args = manager.build_args(input, output, &content, false);
        assert!(!dev_args.contains(&"--minify".to_string()));
    }

    #[test]
    fn test_ensure_yav_ui_safelist_writes_file() {
        let dir = std::env::temp_dir().join(format!(
            "yav_build_safelist_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let path = ensure_yav_ui_safelist(&dir).expect("safelist should be created");
        assert!(path.exists());
        let content = std::fs::read_to_string(&path).expect("safelist should be readable");
        assert!(content.contains("dark:bg-slate-900"));
        assert!(content.contains("backdrop-blur-sm"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_known_sha256_pins_v3_and_v4() {
        assert_eq!(
            known_sha256_for_binary("v4.3.5", "windows-x64.exe"),
            Some("2803583268c53f4713e89943e211081fddb186c0a4a7d07b5c342c6ae853ec95")
        );
        assert_eq!(
            known_sha256_for_binary("4.3.5", "linux-x64"),
            Some("e47695cee3f0d90623a91f3939b08bdee610eb5ad99340adff9d4145b284d6cc")
        );
        assert_eq!(
            known_sha256_for_binary("4.3.5", "macos-arm64"),
            Some("f3f4f5d1727e2b693b8f1c9a1492b5dd87008c86ea286bee1589cb458e6235fc")
        );
        assert!(is_tailwind_v4_css("@import \"tailwindcss\";"));
        assert!(!is_tailwind_v4_css("@tailwind base;"));
        assert!(known_sha256_for_binary("3.4.17", "linux-x64").is_some());
    }
}
