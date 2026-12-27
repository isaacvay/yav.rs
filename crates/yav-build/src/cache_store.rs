//! Hardened bounded local cache helpers (`YAV_CACHE_DIR`, `YAV_CACHE_MAX_GB`).
//!
//! Provides symlink-refusing reads, exclusive atomic temp-file writes (`create_new`),
//! constant-time SHA-256 verification, and oldest-first size-cap pruning for build
//! artifacts (Tailwind standalone binary, asset caches, image disk caches).

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

/// Default maximum local cache footprint (2 GiB) when `YAV_CACHE_MAX_GB` is unset.
pub const DEFAULT_CACHE_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Resolve the Yav global cache root, preferring `YAV_CACHE_DIR` over OS defaults.
#[must_use]
pub fn resolve_cache_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("YAV_CACHE_DIR") {
        if !custom.is_empty() {
            return PathBuf::from(custom);
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("yav");
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        if !local.is_empty() {
            return PathBuf::from(local).join("yav").join("cache");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".cache").join("yav");
        }
    }
    std::env::temp_dir().join("yav-cache")
}

/// Resolve the configured cache byte ceiling from `YAV_CACHE_MAX_GB`.
/// Returns `None` when set to `0`, `off`, or `none` (disables auto-pruning).
#[must_use]
pub fn resolve_cache_max_bytes() -> Option<u64> {
    let Ok(raw) = std::env::var("YAV_CACHE_MAX_GB") else {
        return Some(DEFAULT_CACHE_MAX_BYTES);
    };
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed == "0" || trimmed == "off" || trimmed == "none" {
        return None;
    }
    trimmed
        .parse::<u64>()
        .ok()
        .map(|gb| gb.saturating_mul(1024 * 1024 * 1024))
        .or(Some(DEFAULT_CACHE_MAX_BYTES))
}

/// Compute lowercase hex SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Compare two SHA-256 hex strings in constant time (case-insensitive on ASCII hex).
#[must_use]
pub fn verify_digest_hex_constant_time(actual_hex: &str, expected_hex: &str) -> bool {
    let actual = actual_hex.trim().to_ascii_lowercase();
    let expected = expected_hex.trim().to_ascii_lowercase();
    if actual.len() != expected.len() || actual.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in actual.bytes().zip(expected.bytes()) {
        diff |= a ^ b;
    }
    diff == 0
}

/// Stream-hash a regular non-symlink file capped at `max_bytes` without buffering it in RAM.
pub fn sha256_file_hex(path: &Path, max_bytes: u64) -> Result<String, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!(
            "Refusing to hash non-regular or symlink file '{}'",
            path.display()
        ));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "Cache file '{}' exceeds max size ({} > {})",
            path.display(),
            meta.len(),
            max_bytes
        ));
    }
    let mut file = File::open(path).map_err(|e| format!("Failed opening cache file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed reading cache file: {e}"))?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > max_bytes {
            return Err("Cache file grew past size limit during hash".to_string());
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(out)
}

/// Verify that `bytes` match `expected_hex` (SHA-256) using constant-time byte comparison.
#[must_use]
pub fn verify_sha256_hex(bytes: &[u8], expected_hex: &str) -> bool {
    verify_digest_hex_constant_time(&sha256_hex(bytes), expected_hex)
}

/// Atomically write `bytes` to `path` using an exclusive `create_new` temp file
/// in the same directory so pre-existing symlinks or races cannot redirect writes.
pub fn write_atomic_exclusive(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(format!(
                "Refusing to overwrite symlink cache target '{}'",
                path.display()
            ));
        }
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("Failed creating cache directory: {e}"))?;

    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("cache-entry");
    let tmp_path = parent.join(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_path)
        .map_err(|e| format!("Failed creating exclusive temp file: {e}"))?;
    let write_res = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("Failed writing temp cache file: {e}"));
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Failed committing atomic cache file: {e}", e = err));
    }
    Ok(())
}

/// Read a regular non-symlink file capped at `max_bytes`.
pub fn read_safe_regular(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!(
            "Refusing to read non-regular or symlink file '{}'",
            path.display()
        ));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "Cache file '{}' exceeds max size ({} > {})",
            path.display(),
            meta.len(),
            max_bytes
        ));
    }
    let mut file = File::open(path).map_err(|e| format!("Failed opening cache file: {e}"))?;
    let mut buf = Vec::with_capacity(meta.len() as usize);
    Read::by_ref(&mut file)
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading cache file: {e}"))?;
    if (buf.len() as u64) > max_bytes {
        return Err("Cache file grew past size limit during read".to_string());
    }
    Ok(buf)
}

/// Prune oldest regular files inside `dir` until total byte size is at or below
/// `max_bytes`. Returns the number of removed files.
pub fn prune_cache_dir(dir: &Path, max_bytes: u64) -> Result<usize, String> {
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                files.push((path, meta.len(), mtime));
            }
        }
    }
    let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
    if total <= max_bytes {
        return Ok(0);
    }
    files.sort_by_key(|(_, _, mtime)| *mtime);
    let mut removed = 0usize;
    for (path, len, _) in files {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_safe_read_verify_and_prune() {
        let dir = std::env::temp_dir().join(format!(
            "yav_cache_store_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        let f1 = dir.join("old.bin");
        let f2 = dir.join("new.bin");

        write_atomic_exclusive(&f1, b"1234567890").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_atomic_exclusive(&f2, b"abcdefghij").unwrap();

        let bytes = read_safe_regular(&f2, 64).unwrap();
        assert_eq!(bytes, b"abcdefghij");
        let digest = sha256_hex(&bytes);
        assert!(verify_sha256_hex(&bytes, &digest));
        assert!(!verify_sha256_hex(b"tampered", &digest));

        let removed = prune_cache_dir(&dir, 12).unwrap();
        assert_eq!(removed, 1);
        assert!(!f1.exists());
        assert!(f2.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
