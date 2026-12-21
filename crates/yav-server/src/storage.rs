//! # YAV Object Storage & Presigned Upload URLs
//!
//! S3/R2-compatible object storage abstraction and HMAC-SHA256 presigned
//! upload/download URLs (rivaling Uploadthing, AWS S3 Presigned URLs, and
//! Cloudflare R2).

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::auth::constant_time_eq;

type HmacSha256 = Hmac<Sha256>;

fn to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

/// Metadata describing a stored object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectMeta {
    pub key: String,
    pub size: usize,
    pub content_type: String,
    pub sha256: String,
    pub uploaded_at: u64,
}

/// Maximum number of objects stored in memory by default in [`ObjectStorage`].
pub const MAX_IN_MEMORY_OBJECTS: usize = 10_000;

/// Thread-safe object storage supporting in-memory objects and prefix listing.
#[derive(Debug, Clone)]
pub struct ObjectStorage {
    #[allow(clippy::type_complexity)]
    objects: Arc<RwLock<HashMap<String, (ObjectMeta, Vec<u8>)>>>,
    max_objects: usize,
}

impl Default for ObjectStorage {
    fn default() -> Self {
        Self {
            objects: Arc::new(RwLock::new(HashMap::new())),
            max_objects: MAX_IN_MEMORY_OBJECTS,
        }
    }
}

impl ObjectStorage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create an object store bounded to at most `max_objects` entries.
    pub fn with_max_objects(max_objects: usize) -> Self {
        Self {
            objects: Arc::new(RwLock::new(HashMap::new())),
            max_objects: max_objects.max(1),
        }
    }

    /// Store an object under `key` with `content_type` and compute its SHA-256 digest.
    pub fn put(
        &self,
        key: impl Into<String>,
        content_type: impl Into<String>,
        bytes: Vec<u8>,
    ) -> ObjectMeta {
        let key_str = key.into();
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let sha256 = to_hex(&hasher.finalize());
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let meta = ObjectMeta {
            key: key_str.clone(),
            size: bytes.len(),
            content_type: content_type.into(),
            sha256,
            uploaded_at: now,
        };

        if let Ok(mut guard) = self.objects.write() {
            if !guard.contains_key(&key_str) && guard.len() >= self.max_objects {
                if let Some(oldest) = guard
                    .iter()
                    .min_by_key(|(_, (m, _))| m.uploaded_at)
                    .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest);
                }
            }
            guard.insert(key_str, (meta.clone(), bytes));
        }
        meta
    }

    /// Retrieve an object's metadata and raw payload by `key`.
    pub fn get(&self, key: &str) -> Option<(ObjectMeta, Vec<u8>)> {
        self.objects.read().ok()?.get(key).cloned()
    }

    /// Delete an object by `key`. Returns `true` if it existed.
    pub fn delete(&self, key: &str) -> bool {
        self.objects
            .write()
            .ok()
            .and_then(|mut g| g.remove(key))
            .is_some()
    }

    /// List all objects matching `prefix`, sorted by key.
    pub fn list_prefix(&self, prefix: &str) -> Vec<ObjectMeta> {
        let mut list: Vec<ObjectMeta> = self
            .objects
            .read()
            .map(|g| {
                g.iter()
                    .filter(|(k, _)| k.starts_with(prefix))
                    .map(|(_, (meta, _))| meta.clone())
                    .collect()
            })
            .unwrap_or_default();
        list.sort_by(|a, b| a.key.cmp(&b.key));
        list
    }
}

/// Cryptographic presigned URL generator and verifier for direct client uploads/downloads.
#[derive(Clone)]
pub struct PresignedUrlSigner {
    secret: Vec<u8>,
    base_url: String,
}

impl std::fmt::Debug for PresignedUrlSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PresignedUrlSigner")
            .field("secret", &"[REDACTED]")
            .field("base_url", &self.base_url)
            .finish()
    }
}

impl Drop for PresignedUrlSigner {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.secret);
    }
}

fn encode_presign_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

fn is_safe_object_key(key: &str) -> bool {
    !key.is_empty()
        && !key.contains('\0')
        && !key.contains('\\')
        && !key.split('/').any(|seg| seg == "..")
}

impl PresignedUrlSigner {
    pub fn new(secret: impl Into<Vec<u8>>, base_url: impl Into<String>) -> Self {
        Self {
            secret: secret.into(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn compute_sig(
        &self,
        method: &str,
        key: &str,
        content_type: &str,
        max_bytes: usize,
        expires: u64,
    ) -> String {
        let mut mac =
            HmacSha256::new_from_slice(&self.secret).expect("HMAC accepts keys of any length");
        let canonical = format!(
            "{}:{method}\n{}:{key}\n{}:{content_type}\n{max_bytes}\n{expires}",
            method.len(),
            key.len(),
            content_type.len()
        );
        mac.update(canonical.as_bytes());
        to_hex(&mac.finalize().into_bytes())
    }

    /// Generate a time-limited, size-bounded, MIME-typed presigned `PUT` upload URL.
    pub fn sign_put_url_at(
        &self,
        key: &str,
        content_type: &str,
        max_bytes: usize,
        expires_at: u64,
    ) -> String {
        let clean_key = key.trim_start_matches('/');
        if !is_safe_object_key(clean_key) {
            return String::new();
        }
        let sig = self.compute_sig("PUT", key, content_type, max_bytes, expires_at);
        let enc_key = encode_presign_component(clean_key);
        let enc_ct = encode_presign_component(content_type);
        format!(
            "{}/{}?method=PUT&ct={}&max={}&exp={}&sig={}",
            self.base_url, enc_key, enc_ct, max_bytes, expires_at, sig
        )
    }

    /// Verify a presigned URL's signature, expiration, MIME type, and payload size.
    #[allow(clippy::too_many_arguments)]
    pub fn verify_put_at(
        &self,
        key: &str,
        content_type: &str,
        actual_bytes: usize,
        max_bytes: usize,
        expires_at: u64,
        signature: &str,
        now_epoch_secs: u64,
    ) -> Result<(), String> {
        if now_epoch_secs > expires_at {
            return Err("presigned URL has expired".to_string());
        }
        if actual_bytes > max_bytes {
            return Err(format!(
                "upload size {} exceeds maximum allowed {} bytes",
                actual_bytes, max_bytes
            ));
        }
        let expected = self.compute_sig("PUT", key, content_type, max_bytes, expires_at);
        if !constant_time_eq(signature.as_bytes(), expected.as_bytes()) {
            return Err("invalid presigned URL signature".to_string());
        }
        Ok(())
    }
}

fn hmac_sha256_raw(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&mac.finalize().into_bytes());
    out
}

fn encode_sigv4_query_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

/// Pure-Rust AWS Signature Version 4 (`AWS4-HMAC-SHA256`) query-string presigned URL
/// generator compatible with AWS S3, Cloudflare R2, MinIO, and Backblaze B2.
///
/// Secrets are zeroized automatically when dropped.
#[derive(Clone)]
pub struct AwsSigV4Signer {
    access_key_id: String,
    secret_access_key: String,
    session_token: Option<String>,
    region: String,
    service: String,
    endpoint: String,
}

impl std::fmt::Debug for AwsSigV4Signer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AwsSigV4Signer")
            .field("access_key_id", &self.access_key_id)
            .field("secret_access_key", &"[REDACTED]")
            .field(
                "session_token",
                &self.session_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("region", &self.region)
            .field("service", &self.service)
            .field("endpoint", &self.endpoint)
            .finish()
    }
}

impl Drop for AwsSigV4Signer {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.secret_access_key);
        if let Some(ref mut tok) = self.session_token {
            zeroize::Zeroize::zeroize(tok);
        }
    }
}

impl AwsSigV4Signer {
    /// Create a new SigV4 signer targeting an S3-compatible endpoint (e.g.
    /// `https://s3.eu-west-1.amazonaws.com` or `https://<account>.r2.cloudflarestorage.com`).
    pub fn new(
        access_key_id: impl Into<String>,
        secret_access_key: impl Into<String>,
        region: impl Into<String>,
        endpoint: impl Into<String>,
    ) -> Self {
        Self {
            access_key_id: access_key_id.into(),
            secret_access_key: secret_access_key.into(),
            session_token: None,
            region: region.into(),
            service: "s3".to_string(),
            endpoint: endpoint.into().trim_end_matches('/').to_string(),
        }
    }

    /// Override the SigV4 service scope (defaults to `"s3"`).
    #[must_use]
    pub fn service(mut self, service: impl Into<String>) -> Self {
        self.service = service.into();
        self
    }

    /// Attach a temporary STS `X-Amz-Security-Token`.
    #[must_use]
    pub fn session_token(mut self, token: impl Into<String>) -> Self {
        self.session_token = Some(token.into());
        self
    }

    /// Build a path-style `AWS4-HMAC-SHA256` presigned URL valid for `expires_secs`
    /// (clamped to `1..=604800` per AWS S3 rules).
    ///
    /// `amz_datetime` must be formatted as `YYYYMMDDTHHMMSSZ` (UTC).
    pub fn presign_url(
        &self,
        method: &str,
        bucket: &str,
        key: &str,
        expires_secs: u64,
        amz_datetime: &str,
    ) -> Result<String, String> {
        let clean_key = key.trim_start_matches('/');
        if bucket.is_empty() || bucket.contains('/') || bucket.contains('\0') {
            return Err("invalid bucket name".to_string());
        }
        if !is_safe_object_key(clean_key) {
            return Err("invalid object key".to_string());
        }
        if amz_datetime.len() != 16
            || !amz_datetime.ends_with('Z')
            || amz_datetime.as_bytes()[8] != b'T'
            || !amz_datetime[..8].bytes().all(|b| b.is_ascii_digit())
            || !amz_datetime[9..15].bytes().all(|b| b.is_ascii_digit())
        {
            return Err("amz_datetime must be UTC basic ISO 8601 (YYYYMMDDTHHMMSSZ)".to_string());
        }
        let date_stamp = &amz_datetime[..8];
        let clamped_expires = expires_secs.clamp(1, 604_800);
        let upper_method = method.to_ascii_uppercase();

        let (scheme, host_and_base) = self
            .endpoint
            .split_once("://")
            .ok_or_else(|| "endpoint must include http:// or https:// scheme".to_string())?;
        let (host, base_path) = match host_and_base.split_once('/') {
            Some((h, p)) => (h, format!("/{}", p.trim_matches('/'))),
            None => (host_and_base, String::new()),
        };

        let canonical_uri = if base_path.is_empty() {
            format!(
                "/{}/{}",
                encode_presign_component(bucket),
                encode_presign_component(clean_key)
            )
        } else {
            format!(
                "{}/{}/{}",
                base_path,
                encode_presign_component(bucket),
                encode_presign_component(clean_key)
            )
        };

        let credential_scope =
            format!("{date_stamp}/{}/{}/aws4_request", self.region, self.service);
        let credential = format!("{}/{credential_scope}", self.access_key_id);

        let mut params = vec![
            ("X-Amz-Algorithm", "AWS4-HMAC-SHA256".to_string()),
            ("X-Amz-Credential", credential),
            ("X-Amz-Date", amz_datetime.to_string()),
            ("X-Amz-Expires", clamped_expires.to_string()),
            ("X-Amz-SignedHeaders", "host".to_string()),
        ];
        if let Some(ref tok) = self.session_token {
            params.push(("X-Amz-Security-Token", tok.clone()));
        }
        params.sort_by(|a, b| a.0.cmp(b.0));

        let canonical_query: String = params
            .iter()
            .map(|(k, v)| {
                format!(
                    "{}={}",
                    encode_sigv4_query_value(k),
                    encode_sigv4_query_value(v)
                )
            })
            .collect::<Vec<_>>()
            .join("&");

        let canonical_headers = format!("host:{host}\n");
        let canonical_request = format!(
            "{upper_method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\nhost\nUNSIGNED-PAYLOAD"
        );
        let canonical_hash = to_hex(&Sha256::digest(canonical_request.as_bytes()));
        let string_to_sign =
            format!("AWS4-HMAC-SHA256\n{amz_datetime}\n{credential_scope}\n{canonical_hash}");

        let mut k_secret = format!("AWS4{}", self.secret_access_key).into_bytes();
        let k_date = hmac_sha256_raw(&k_secret, date_stamp.as_bytes());
        zeroize::Zeroize::zeroize(&mut k_secret);
        let k_region = hmac_sha256_raw(&k_date, self.region.as_bytes());
        let k_service = hmac_sha256_raw(&k_region, self.service.as_bytes());
        let k_signing = hmac_sha256_raw(&k_service, b"aws4_request");
        let signature = to_hex(&hmac_sha256_raw(&k_signing, string_to_sign.as_bytes()));

        Ok(format!(
            "{scheme}://{host}{canonical_uri}?{canonical_query}&X-Amz-Signature={signature}"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_object_storage_and_presigned_urls() {
        let storage = ObjectStorage::new();
        let meta = storage.put("avatars/u1.png", "image/png", vec![1, 2, 3, 4]);
        assert_eq!(meta.size, 4);
        assert_eq!(storage.list_prefix("avatars/").len(), 1);

        let signer = PresignedUrlSigner::new(b"s3_secret_key", "https://cdn.yav.rs");
        let url = signer.sign_put_url_at("avatars/u1.png", "image/png", 10_000, 2_000_000_000);
        let sig = url.split("sig=").nth(1).unwrap();

        assert!(signer
            .verify_put_at(
                "avatars/u1.png",
                "image/png",
                4096,
                10_000,
                2_000_000_000,
                sig,
                1_900_000_000
            )
            .is_ok());

        // Oversized upload rejected:
        assert!(signer
            .verify_put_at(
                "avatars/u1.png",
                "image/png",
                25_000,
                10_000,
                2_000_000_000,
                sig,
                1_900_000_000
            )
            .is_err());
    }

    #[test]
    fn test_aws_sigv4_presigned_url() {
        let signer = AwsSigV4Signer::new(
            "AKIAEXAMPLE",
            "SECRETEXAMPLEKEY",
            "eu-west-1",
            "https://s3.eu-west-1.amazonaws.com",
        );
        let url = signer
            .presign_url(
                "GET",
                "my-bucket",
                "docs/report.pdf",
                900,
                "20261221T120000Z",
            )
            .unwrap();
        assert!(url.starts_with("https://s3.eu-west-1.amazonaws.com/my-bucket/docs/report.pdf?"));
        assert!(url.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
        assert!(url.contains("X-Amz-Expires=900"));
        assert!(url.contains("X-Amz-SignedHeaders=host"));
        assert!(url.contains("X-Amz-Signature="));
        let dbg = format!("{signer:?}");
        assert!(!dbg.contains("SECRETEXAMPLEKEY"));
        assert!(signer
            .presign_url("GET", "my-bucket", "../etc/passwd", 60, "20261221T120000Z")
            .is_err());
    }
}
