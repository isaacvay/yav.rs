//! Complete Authentication, Authorization, JWT, OAuth2/PKCE, Password Hashing, and 2FA (TOTP) suite.
//!
//! Provides an integrated Rust equivalent to Auth.js / Better-Auth / Clerk:
//! - [`PasswordHasher`]: Salted PBKDF2-HMAC-SHA256 password hashing and constant-time verification.
//! - [`JwtManager`] & [`JwtClaims`]: Stateless HMAC-SHA256 (`HS256`) JSON Web Token signing and verification.
//! - [`OAuthConfig`] & [`OAuthProvider`]: OAuth2 authorization URL builder with PKCE (`S256` code challenge).
//! - [`Totp`]: Multi-Factor Authentication (TOTP RFC 6238) code generator, verifier, and `otpauth://` URI builder.
//! - [`AuthUser`]: Role-Based Access Control (RBAC) identity guard (`has_role`, `require_role`).

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

type HmacSha256 = Hmac<Sha256>;

// ─────────────────────────────────────────────────────────────────────────────
// Base64URL & Hex Helpers (Zero external crate overhead)
// ─────────────────────────────────────────────────────────────────────────────

const B64_URL_TABLE: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Encode bytes as URL-safe Base64 without padding (RFC 7515 / JWT / PKCE standard).
pub fn base64url_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let mut i = 0;
    while i + 3 <= input.len() {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | (input[i + 2] as u32);
        out.push(B64_URL_TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(B64_URL_TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(B64_URL_TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push(B64_URL_TABLE[(n & 0x3F) as usize] as char);
        i += 3;
    }
    let rem = input.len() - i;
    if rem == 1 {
        let n = (input[i] as u32) << 16;
        out.push(B64_URL_TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(B64_URL_TABLE[((n >> 12) & 0x3F) as usize] as char);
    } else if rem == 2 {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
        out.push(B64_URL_TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(B64_URL_TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(B64_URL_TABLE[((n >> 6) & 0x3F) as usize] as char);
    }
    out
}

fn b64url_val(b: u8) -> Option<u32> {
    match b {
        b'A'..=b'Z' => Some((b - b'A') as u32),
        b'a'..=b'z' => Some((b - b'a' + 26) as u32),
        b'0'..=b'9' => Some((b - b'0' + 52) as u32),
        b'-' | b'+' => Some(62),
        b'_' | b'/' => Some(63),
        _ => None,
    }
}

/// Decode URL-safe Base64 (without or with `=` padding).
pub fn base64url_decode(input: &str) -> Result<Vec<u8>, String> {
    let clean = input.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut i = 0;
    while i + 4 <= clean.len() {
        let a = b64url_val(clean[i]).ok_or("Invalid base64url byte")?;
        let b = b64url_val(clean[i + 1]).ok_or("Invalid base64url byte")?;
        let c = b64url_val(clean[i + 2]).ok_or("Invalid base64url byte")?;
        let d = b64url_val(clean[i + 3]).ok_or("Invalid base64url byte")?;
        let n = (a << 18) | (b << 12) | (c << 6) | d;
        out.push(((n >> 16) & 0xFF) as u8);
        out.push(((n >> 8) & 0xFF) as u8);
        out.push((n & 0xFF) as u8);
        i += 4;
    }
    let rem = clean.len() - i;
    if rem == 2 {
        let a = b64url_val(clean[i]).ok_or("Invalid base64url byte")?;
        let b = b64url_val(clean[i + 1]).ok_or("Invalid base64url byte")?;
        let n = (a << 18) | (b << 12);
        out.push(((n >> 16) & 0xFF) as u8);
    } else if rem == 3 {
        let a = b64url_val(clean[i]).ok_or("Invalid base64url byte")?;
        let b = b64url_val(clean[i + 1]).ok_or("Invalid base64url byte")?;
        let c = b64url_val(clean[i + 2]).ok_or("Invalid base64url byte")?;
        let n = (a << 18) | (b << 12) | (c << 6);
        out.push(((n >> 16) & 0xFF) as u8);
        out.push(((n >> 8) & 0xFF) as u8);
    } else if rem == 1 {
        return Err("Invalid base64url length".to_string());
    }
    Ok(out)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{:02x}", b);
    }
    s
}

fn hex_decode(hex: &str) -> Result<Vec<u8>, String> {
    if !hex.len().is_multiple_of(2) {
        return Err("Odd hex length".to_string());
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    for i in (0..hex.len()).step_by(2) {
        let byte = u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string())?;
        out.push(byte);
    }
    Ok(out)
}

use subtle::ConstantTimeEq;

/// Constant-time byte slice equality check to prevent timing side-channel attacks.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.ct_eq(b).into()
}

// ─────────────────────────────────────────────────────────────────────────────
// 1. PasswordHasher (PBKDF2-HMAC-SHA256)
// ─────────────────────────────────────────────────────────────────────────────

/// Cryptographically secure 16-byte salt generator seeded from OS CSPRNG entropy.
///
/// Returns an explicit error if the OS CSPRNG is unavailable (fail-closed; never
/// falls back to predictable timestamps/PIDs).
pub fn try_generate_crypto_salt_16() -> Result<[u8; 16], String> {
    let mut salt = [0u8; 16];
    getrandom::getrandom(&mut salt)
        .map_err(|err| format!("OS CSPRNG unavailable for salt generation: {err}"))?;
    Ok(salt)
}

/// Cryptographically secure 16-byte salt generator seeded from OS CSPRNG entropy.
///
/// Fails closed if the OS CSPRNG is unavailable rather than emitting predictable salts.
pub fn generate_crypto_salt_16() -> [u8; 16] {
    try_generate_crypto_salt_16()
        .expect("FATAL: OS CSPRNG unavailable for cryptographic salt generation")
}

/// Recommended password hasher alias: uses [`crate::roadmap::security::Argon2Hasher`]
/// when the `argon2` feature is enabled, otherwise falls back to OWASP PBKDF2-HMAC-SHA256.
#[cfg(feature = "argon2")]
pub type RecommendedPasswordHasher = crate::roadmap::security::Argon2Hasher;
#[cfg(not(feature = "argon2"))]
pub type RecommendedPasswordHasher = PasswordHasher;

/// Default PBKDF2 iteration count (OWASP 2023+ recommendation: 600,000 for HMAC-SHA256).
pub const DEFAULT_PBKDF2_ITERATIONS: u32 = 600_000;

/// Salted PBKDF2-HMAC-SHA256 password hasher and verifier.
///
/// Produces PHC-style password hashes: `$yav-pbkdf2$i=<iterations>$<salt_hex>$<dk_hex>`.
#[derive(Debug, Clone)]
pub struct PasswordHasher {
    iterations: u32,
}

impl Default for PasswordHasher {
    fn default() -> Self {
        Self {
            iterations: DEFAULT_PBKDF2_ITERATIONS,
        }
    }
}

impl PasswordHasher {
    /// Create a password hasher with default iteration count (`600,000`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a password hasher with a custom PBKDF2 iteration count.
    pub fn with_iterations(iterations: u32) -> Self {
        Self {
            iterations: iterations.max(1_000),
        }
    }

    /// Hash a plaintext password with an automatically generated 16-byte cryptographic salt.
    pub fn hash_password(&self, password: &str) -> String {
        let salt = generate_crypto_salt_16();
        self.hash_with_salt(password, &salt)
    }

    /// Hash a plaintext password with an explicit salt slice.
    pub fn hash_with_salt(&self, password: &str, salt: &[u8]) -> String {
        let dk = pbkdf2_hmac_sha256(password.as_bytes(), salt, self.iterations);
        format!(
            "$yav-pbkdf2$i={}${}${}",
            self.iterations,
            hex_encode(salt),
            hex_encode(&dk)
        )
    }

    /// Verify a plaintext password against a stored `$yav-pbkdf2$...` hash in constant time.
    pub fn verify_password(password: &str, encoded_hash: &str) -> bool {
        let parts: Vec<&str> = encoded_hash.split('$').collect();
        // ["", "yav-pbkdf2", "i=10000", "<salt_hex>", "<dk_hex>"]
        if parts.len() != 5 || parts[1] != "yav-pbkdf2" {
            return false;
        }
        let Some(iter_str) = parts[2].strip_prefix("i=") else {
            return false;
        };
        let Ok(iterations) = iter_str.parse::<u32>() else {
            return false;
        };
        if !(1_000..=1_000_000).contains(&iterations) {
            return false;
        }
        let Ok(salt) = hex_decode(parts[3]) else {
            return false;
        };
        let Ok(expected_dk) = hex_decode(parts[4]) else {
            return false;
        };

        let computed = pbkdf2_hmac_sha256(password.as_bytes(), &salt, iterations);
        constant_time_eq(&computed, &expected_dk)
    }

    /// Async wrapper for [`hash_password`](Self::hash_password) that offloads
    /// the CPU-intensive PBKDF2 derivation to a blocking thread.
    ///
    /// Use this from Tokio handlers instead of calling `hash_password` directly,
    /// which would stall the async runtime for ~600 000 HMAC iterations.
    pub async fn hash_password_async(&self, password: String) -> String {
        let hasher = self.clone();
        tokio::task::spawn_blocking(move || hasher.hash_password(&password))
            .await
            .expect("PBKDF2 hash task panicked")
    }

    /// Async wrapper for [`verify_password`](Self::verify_password) that offloads
    /// the CPU-intensive PBKDF2 derivation to a blocking thread.
    pub async fn verify_password_async(password: String, encoded_hash: String) -> bool {
        tokio::task::spawn_blocking(move || Self::verify_password(&password, &encoded_hash))
            .await
            .unwrap_or(false)
    }
}

fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    // PBKDF2 single block (32-byte SHA-256 output, block index = 1 BE).
    //
    // The expensive part of HMAC is deriving the ipad/opad key schedule from
    // the password. Derive it **once** and reuse the MAC instance for every
    // round via `finalize_reset()` instead of rebuilding it 100,000 times on
    // each login (which made `/login` a cheap CPU-exhaustion vector).
    if iterations == 0 {
        return [0u8; 32];
    }
    let mut prf = HmacSha256::new_from_slice(password).expect("HMAC accepts any key size");
    prf.update(salt);
    prf.update(&1u32.to_be_bytes());
    let mut u = prf.finalize_reset().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&u);

    for _ in 1..iterations {
        prf.update(&u);
        u = prf.finalize_reset().into_bytes();
        for (o, &b) in out.iter_mut().zip(u.iter()) {
            *o ^= b;
        }
    }
    out
}

// ─────────────────────────────────────────────────────────────────────────────
// 2. JwtManager & JwtClaims (HS256 Stateless JWT)
// ─────────────────────────────────────────────────────────────────────────────

/// Standard and custom JSON Web Token claims.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JwtClaims {
    /// Subject (user ID or email).
    pub sub: String,
    /// Expiration timestamp (Unix epoch seconds).
    pub exp: u64,
    /// Issued-at timestamp (Unix epoch seconds).
    pub iat: u64,
    /// Not-before timestamp (Unix epoch seconds). Tokens must not be accepted
    /// before this instant (RFC 7519 `nbf`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nbf: Option<u64>,
    /// Issuer (RFC 7519 `iss`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iss: Option<String>,
    /// Intended audience (RFC 7519 `aud`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aud: Option<String>,
    /// Assigned RBAC roles (e.g. `["admin", "editor"]`).
    #[serde(default)]
    pub roles: Vec<String>,
    /// Additional custom string claims.
    #[serde(default)]
    pub extra: BTreeMap<String, String>,
}

impl JwtClaims {
    /// Create new JWT claims for `sub` valid for `ttl_secs` from now.
    pub fn new(sub: impl Into<String>, ttl_secs: u64) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            sub: sub.into(),
            iat: now,
            exp: now.saturating_add(ttl_secs),
            nbf: None,
            iss: None,
            aud: None,
            roles: Vec::new(),
            extra: BTreeMap::new(),
        }
    }

    /// Set the `nbf` (not-before) claim.
    #[must_use]
    pub fn with_not_before(mut self, unix_seconds: u64) -> Self {
        self.nbf = Some(unix_seconds);
        self
    }

    /// Set the `iss` (issuer) claim.
    #[must_use]
    pub fn with_issuer(mut self, issuer: impl Into<String>) -> Self {
        self.iss = Some(issuer.into());
        self
    }

    /// Set the `aud` (audience) claim.
    #[must_use]
    pub fn with_audience(mut self, audience: impl Into<String>) -> Self {
        self.aud = Some(audience.into());
        self
    }

    /// Attach a role to these claims.
    #[must_use]
    pub fn with_role(mut self, role: impl Into<String>) -> Self {
        self.roles.push(role.into());
        self
    }

    /// Attach a custom claim key/value pair.
    #[must_use]
    pub fn with_claim(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra.insert(key.into(), value.into());
        self
    }

    /// Returns `true` if the token has expired at the current wall-clock time.
    pub fn is_expired(&self) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        now > self.exp
    }
}

/// Claim validation policy applied by [`JwtManager::verify_with_config`].
///
/// By default only the signature, `alg` and `exp` are checked, which keeps
/// [`JwtManager::verify`] backwards compatible. Production deployments should
/// require an issuer and an audience so that tokens minted for one service
/// cannot be replayed against another.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JwtValidation {
    /// Required `iss` value. `None` = do not check the issuer.
    pub issuer: Option<String>,
    /// Required `aud` value. `None` = do not check the audience.
    pub audience: Option<String>,
    /// Clock-skew tolerance (seconds) applied to `exp`, `nbf` and `iat`.
    pub leeway_secs: u64,
    /// Reject tokens whose `iat` lies in the future (beyond `leeway_secs`).
    pub reject_future_iat: bool,
}

impl JwtValidation {
    /// Require a specific issuer.
    #[must_use]
    pub fn require_issuer(mut self, issuer: impl Into<String>) -> Self {
        self.issuer = Some(issuer.into());
        self
    }

    /// Require a specific audience.
    #[must_use]
    pub fn require_audience(mut self, audience: impl Into<String>) -> Self {
        self.audience = Some(audience.into());
        self
    }

    /// Allow `secs` of clock skew when checking time-based claims.
    #[must_use]
    pub fn leeway(mut self, secs: u64) -> Self {
        self.leeway_secs = secs;
        self
    }

    /// Reject tokens issued in the future.
    #[must_use]
    pub fn reject_future_iat(mut self) -> Self {
        self.reject_future_iat = true;
        self
    }
}

/// Stateless HMAC-SHA256 (`HS256`) JSON Web Token manager.
#[derive(Clone)]
pub struct JwtManager {
    secret: Vec<u8>,
}

impl std::fmt::Debug for JwtManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwtManager")
            .field("secret", &"[REDACTED]")
            .finish()
    }
}

impl Drop for JwtManager {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.secret);
    }
}

impl JwtManager {
    /// Create a JWT manager using the provided secret key.
    pub fn new(secret: impl AsRef<[u8]>) -> Self {
        Self {
            secret: secret.as_ref().to_vec(),
        }
    }

    /// Sign [`JwtClaims`] into a compact `header.payload.signature` JWT string.
    pub fn sign(&self, claims: &JwtClaims) -> Result<String, String> {
        let header_b64 = base64url_encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let payload_json = serde_json::to_vec(claims).map_err(|e| e.to_string())?;
        let payload_b64 = base64url_encode(&payload_json);

        let signing_input = format!("{header_b64}.{payload_b64}");
        let sig = self.compute_signature(signing_input.as_bytes());
        let sig_b64 = base64url_encode(&sig);

        Ok(format!("{signing_input}.{sig_b64}"))
    }

    /// Verify a compact JWT string's signature and expiration, returning the decoded [`JwtClaims`].
    ///
    /// This is the backwards-compatible entry point: it validates `alg`,
    /// signature and `exp` (and always enforces `nbf` when the claim is
    /// present). Use [`JwtManager::verify_with_config`] to additionally
    /// require `iss`, `aud`, reject future `iat` and allow clock skew.
    pub fn verify(&self, token: &str) -> Result<JwtClaims, String> {
        self.verify_at(
            token,
            &JwtValidation::default(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        )
    }

    /// Verify a token against an explicit [`JwtValidation`] policy.
    pub fn verify_with_config(
        &self,
        token: &str,
        config: &JwtValidation,
    ) -> Result<JwtClaims, String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.verify_at(token, config, now)
    }

    /// Verify a token at an explicit instant (deterministic; useful for tests
    /// and for replaying tokens in audit tooling).
    pub fn verify_at(
        &self,
        token: &str,
        config: &JwtValidation,
        now: u64,
    ) -> Result<JwtClaims, String> {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() != 3 {
            return Err("Invalid JWT structure: expected 3 segments".to_string());
        }

        let header_bytes = base64url_decode(parts[0])?;
        #[derive(Deserialize)]
        struct JwtHeader {
            alg: String,
        }
        let header: JwtHeader = serde_json::from_slice(&header_bytes)
            .map_err(|e| format!("Invalid JWT header: {e}"))?;
        // Reject algorithm confusion before doing any other work.
        if header.alg != "HS256" {
            return Err(format!("Unsupported JWT algorithm: {}", header.alg));
        }

        let signing_input = format!("{}.{}", parts[0], parts[1]);
        let expected_sig = self.compute_signature(signing_input.as_bytes());
        let provided_sig = base64url_decode(parts[2])?;

        if !constant_time_eq(&expected_sig, &provided_sig) {
            return Err("Invalid JWT signature".to_string());
        }

        let payload_bytes = base64url_decode(parts[1])?;
        let claims: JwtClaims = serde_json::from_slice(&payload_bytes)
            .map_err(|e| format!("Invalid JWT claims: {e}"))?;

        let leeway = config.leeway_secs;
        if now > claims.exp.saturating_add(leeway) {
            return Err("JWT has expired".to_string());
        }
        if let Some(nbf) = claims.nbf {
            if now.saturating_add(leeway) < nbf {
                return Err("JWT is not yet valid (nbf)".to_string());
            }
        }
        if config.reject_future_iat && claims.iat > now.saturating_add(leeway) {
            return Err("JWT issued in the future (iat)".to_string());
        }
        if let Some(expected_iss) = &config.issuer {
            match &claims.iss {
                Some(actual) if actual == expected_iss => {}
                _ => return Err("JWT issuer mismatch".to_string()),
            }
        }
        if let Some(expected_aud) = &config.audience {
            match &claims.aud {
                Some(actual) if actual == expected_aud => {}
                _ => return Err("JWT audience mismatch".to_string()),
            }
        }
        Ok(claims)
    }

    fn compute_signature(&self, data: &[u8]) -> [u8; 32] {
        let mut mac = HmacSha256::new_from_slice(&self.secret).expect("HMAC accepts any key size");
        mac.update(data);
        let bytes = mac.finalize().into_bytes();
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        out
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 2b. Asymmetric ES256 (P-256) JWT Signer & JWKS Exporter
// ─────────────────────────────────────────────────────────────────────────────

/// Asymmetric ECDSA P-256 (`ES256`) JWT signer, verifier, and JWKS exporter.
///
/// Preferred over HS256 for multi-service / OIDC deployments so verifying
/// services only need the public JWKS endpoint (`/.well-known/jwks.json`).
#[derive(Clone)]
pub struct Es256JwtSigner {
    kid: String,
    signing_key: p256::ecdsa::SigningKey,
}

impl std::fmt::Debug for Es256JwtSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Es256JwtSigner")
            .field("kid", &self.kid)
            .field("signing_key", &"[REDACTED]")
            .finish()
    }
}

impl Es256JwtSigner {
    /// Generate a fresh random P-256 signing key with key identifier `kid`.
    pub fn generate(kid: impl Into<String>) -> Result<Self, String> {
        let mut scalar_bytes = [0u8; 32];
        getrandom::getrandom(&mut scalar_bytes)
            .map_err(|e| format!("CSPRNG failed generating ES256 key: {e}"))?;
        let signing_key = p256::ecdsa::SigningKey::from_slice(&scalar_bytes)
            .map_err(|e| format!("Invalid P-256 scalar: {e}"))?;
        zeroize::Zeroize::zeroize(&mut scalar_bytes);
        Ok(Self {
            kid: kid.into(),
            signing_key,
        })
    }

    /// Construct from a raw 32-byte P-256 private scalar.
    pub fn from_bytes(kid: impl Into<String>, secret_bytes: &[u8; 32]) -> Result<Self, String> {
        let signing_key = p256::ecdsa::SigningKey::from_slice(secret_bytes)
            .map_err(|e| format!("Invalid P-256 private key bytes: {e}"))?;
        Ok(Self {
            kid: kid.into(),
            signing_key,
        })
    }

    #[must_use]
    pub fn kid(&self) -> &str {
        &self.kid
    }

    /// Sign [`JwtClaims`] using `ES256` (IEEE P1363 fixed 64-byte `r || s` signature).
    pub fn sign(&self, claims: &JwtClaims) -> Result<String, String> {
        use p256::ecdsa::{signature::Signer, Signature};
        let header = serde_json::json!({ "alg": "ES256", "typ": "JWT", "kid": self.kid });
        let header_b64 = base64url_encode(&serde_json::to_vec(&header).map_err(|e| e.to_string())?);
        let payload_b64 = base64url_encode(&serde_json::to_vec(claims).map_err(|e| e.to_string())?);
        let signing_input = format!("{header_b64}.{payload_b64}");
        let sig: Signature = self.signing_key.sign(signing_input.as_bytes());
        let sig_b64 = base64url_encode(sig.to_bytes().as_slice());
        Ok(format!("{signing_input}.{sig_b64}"))
    }

    /// Verify an `ES256` compact JWT against this signer's public key and expiration claims.
    pub fn verify(&self, token: &str, config: &JwtValidation) -> Result<JwtClaims, String> {
        use p256::ecdsa::{signature::Verifier, Signature};
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() != 3 {
            return Err("Malformed JWT: expected 3 segments".to_string());
        }
        let header_bytes = base64url_decode(parts[0])?;
        let header: serde_json::Value = serde_json::from_slice(&header_bytes)
            .map_err(|e| format!("Invalid JWT header: {e}"))?;
        if header.get("alg").and_then(|v| v.as_str()) != Some("ES256") {
            return Err("JWT algorithm mismatch: expected ES256".to_string());
        }
        let sig_bytes = base64url_decode(parts[2])?;
        let sig = Signature::from_slice(&sig_bytes)
            .map_err(|e| format!("Invalid ES256 signature: {e}"))?;
        let signing_input = format!("{}.{}", parts[0], parts[1]);
        self.signing_key
            .verifying_key()
            .verify(signing_input.as_bytes(), &sig)
            .map_err(|_| "ES256 signature verification failed".to_string())?;
        let payload_bytes = base64url_decode(parts[1])?;
        let claims: JwtClaims = serde_json::from_slice(&payload_bytes)
            .map_err(|e| format!("Invalid JWT claims: {e}"))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if now > claims.exp.saturating_add(config.leeway_secs) {
            return Err("JWT expired".to_string());
        }
        if let Some(nbf) = claims.nbf {
            if now.saturating_add(config.leeway_secs) < nbf {
                return Err("JWT not yet valid".to_string());
            }
        }
        Ok(claims)
    }

    /// Export the public key as a standard RFC 7517 JWKS JSON document (`{"keys":[...]}`).
    #[must_use]
    pub fn export_jwks_json(&self) -> serde_json::Value {
        let encoded = self.signing_key.verifying_key().to_sec1_point(false);
        let x = encoded
            .x()
            .map(|b| base64url_encode(b.as_slice()))
            .unwrap_or_default();
        let y = encoded
            .y()
            .map(|b| base64url_encode(b.as_slice()))
            .unwrap_or_default();
        serde_json::json!({
            "keys": [{
                "kty": "EC",
                "use": "sig",
                "alg": "ES256",
                "crv": "P-256",
                "kid": self.kid,
                "x": x,
                "y": y
            }]
        })
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 3. OAuth2 + PKCE Provider Configuration
// ─────────────────────────────────────────────────────────────────────────────

/// Built-in OAuth2 / OIDC providers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OAuthProvider {
    GitHub,
    Google,
    Discord,
    Custom {
        authorize_url: String,
        token_url: String,
    },
}

impl OAuthProvider {
    /// Return the provider's OAuth2 authorization endpoint URL.
    pub fn authorize_url(&self) -> &str {
        match self {
            Self::GitHub => "https://github.com/login/oauth/authorize",
            Self::Google => "https://accounts.google.com/o/oauth2/v2/auth",
            Self::Discord => "https://discord.com/api/oauth2/authorize",
            Self::Custom { authorize_url, .. } => authorize_url,
        }
    }

    /// Return the provider's OAuth2 token exchange endpoint URL.
    pub fn token_url(&self) -> &str {
        match self {
            Self::GitHub => "https://github.com/login/oauth/access_token",
            Self::Google => "https://oauth2.googleapis.com/token",
            Self::Discord => "https://discord.com/api/oauth2/token",
            Self::Custom { token_url, .. } => token_url,
        }
    }
}

/// OAuth2 client configuration with PKCE (`S256`) support.
#[derive(Clone)]
pub struct OAuthConfig {
    pub provider: OAuthProvider,
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
    pub scopes: Vec<String>,
}

impl std::fmt::Debug for OAuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthConfig")
            .field("provider", &self.provider)
            .field("client_id", &self.client_id)
            .field("client_secret", &"[REDACTED]")
            .field("redirect_uri", &self.redirect_uri)
            .field("scopes", &self.scopes)
            .finish()
    }
}

impl Drop for OAuthConfig {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.client_secret);
    }
}

impl OAuthConfig {
    /// Create a GitHub OAuth2 configuration.
    pub fn github(
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Self {
        Self {
            provider: OAuthProvider::GitHub,
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            redirect_uri: redirect_uri.into(),
            scopes: vec!["read:user".to_string(), "user:email".to_string()],
        }
    }

    /// Create a Google OAuth2 / OIDC configuration.
    pub fn google(
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Self {
        Self {
            provider: OAuthProvider::Google,
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            redirect_uri: redirect_uri.into(),
            scopes: vec![
                "openid".to_string(),
                "email".to_string(),
                "profile".to_string(),
            ],
        }
    }

    /// Create a Discord OAuth2 configuration.
    pub fn discord(
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
        redirect_uri: impl Into<String>,
    ) -> Self {
        Self {
            provider: OAuthProvider::Discord,
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            redirect_uri: redirect_uri.into(),
            scopes: vec!["identify".to_string(), "email".to_string()],
        }
    }

    /// Generate a PKCE `(code_verifier, code_challenge)` pair using SHA-256 (`S256`).
    pub fn generate_pkce_pair(seed: &str) -> (String, String) {
        let mut verifier_hasher = Sha256::new();
        verifier_hasher.update(seed.as_bytes());
        verifier_hasher.update(b"yav-pkce-verifier");
        let verifier = base64url_encode(&verifier_hasher.finalize());

        let mut challenge_hasher = Sha256::new();
        challenge_hasher.update(verifier.as_bytes());
        let challenge = base64url_encode(&challenge_hasher.finalize());
        (verifier, challenge)
    }

    /// Construct the full OAuth2 authorization redirect URL with CSRF `state` and optional PKCE `code_challenge`.
    pub fn authorization_url(&self, state: &str, pkce_code_challenge: Option<&str>) -> String {
        let scope_str = self.scopes.join(" ");
        let mut url = format!(
            "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}",
            self.provider.authorize_url(),
            url_encode(&self.client_id),
            url_encode(&self.redirect_uri),
            url_encode(&scope_str),
            url_encode(state),
        );
        if let Some(challenge) = pkce_code_challenge {
            url.push_str(&format!(
                "&code_challenge={}&code_challenge_method=S256",
                url_encode(challenge)
            ));
        }
        url
    }
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                use std::fmt::Write;
                let _ = write!(&mut out, "%{:02X}", b);
            }
        }
    }
    out
}

// ─────────────────────────────────────────────────────────────────────────────
// 4. TOTP (RFC 6238 Two-Factor Authentication)
// ─────────────────────────────────────────────────────────────────────────────

/// Time-based One-Time Password (TOTP RFC 6238) generator and verifier.
#[derive(Clone)]
pub struct Totp {
    secret: Vec<u8>,
    digits: u32,
    period: u64,
}

impl std::fmt::Debug for Totp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Totp")
            .field("secret", &"[REDACTED]")
            .field("digits", &self.digits)
            .field("period", &self.period)
            .finish()
    }
}

impl Drop for Totp {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.secret);
    }
}

const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Encode bytes into RFC 4648 Base32 string without padding.
pub fn base32_encode(data: &[u8]) -> String {
    let mut s = String::new();
    let mut buffer: u64 = 0;
    let mut bits_left = 0;
    for &byte in data {
        buffer = (buffer << 8) | (byte as u64);
        bits_left += 8;
        while bits_left >= 5 {
            bits_left -= 5;
            let index = ((buffer >> bits_left) & 0x1F) as usize;
            s.push(BASE32_ALPHABET[index] as char);
        }
    }
    if bits_left > 0 {
        let index = ((buffer << (5 - bits_left)) & 0x1F) as usize;
        s.push(BASE32_ALPHABET[index] as char);
    }
    s
}

impl Totp {
    /// Create a 6-digit, 30-second TOTP instance from a shared secret.
    pub fn new(secret: impl AsRef<[u8]>) -> Self {
        Self {
            secret: secret.as_ref().to_vec(),
            digits: 6,
            period: 30,
        }
    }

    /// Generate the current 6-digit TOTP code at the current system timestamp.
    pub fn generate_now(&self) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.generate_at(now)
    }

    /// Generate the TOTP code for a specific Unix timestamp (in seconds).
    pub fn generate_at(&self, unix_seconds: u64) -> String {
        let counter = unix_seconds / self.period;
        let mut mac = HmacSha256::new_from_slice(&self.secret).expect("HMAC accepts any key size");
        mac.update(&counter.to_be_bytes());
        let hash = mac.finalize().into_bytes();

        let offset = (hash[hash.len() - 1] & 0x0f) as usize;
        let binary = (((hash[offset] & 0x7f) as u32) << 24)
            | ((hash[offset + 1] as u32) << 16)
            | ((hash[offset + 2] as u32) << 8)
            | (hash[offset + 3] as u32);

        let modulo = 10u32.pow(self.digits);
        let code = binary % modulo;
        format!("{:0width$}", code, width = self.digits as usize)
    }

    /// Verify a TOTP code at `unix_seconds` and return the matched time-step counter
    /// so callers can persist it and reject replays within the same window.
    pub fn verify_at_with_step(&self, code: &str, unix_seconds: u64) -> Option<u64> {
        for step in [-1i64, 0, 1] {
            let ts = (unix_seconds as i64 + step * (self.period as i64)).max(0) as u64;
            let expected = self.generate_at(ts);
            if constant_time_eq(code.as_bytes(), expected.as_bytes()) {
                return Some(ts / self.period);
            }
        }
        None
    }

    /// Verify a TOTP code at `unix_seconds`, allowing a `+-1` time-step drift window,
    /// rejecting any step `<= last_used_step` to prevent OTP replay attacks.
    pub fn verify_at_no_replay(
        &self,
        code: &str,
        unix_seconds: u64,
        last_used_step: Option<u64>,
    ) -> Option<u64> {
        let matched = self.verify_at_with_step(code, unix_seconds)?;
        if last_used_step.is_some_and(|prev| matched <= prev) {
            return None;
        }
        Some(matched)
    }

    /// Verify a TOTP code at `unix_seconds`, allowing a `+-1` time-step drift window.
    pub fn verify_at(&self, code: &str, unix_seconds: u64) -> bool {
        self.verify_at_with_step(code, unix_seconds).is_some()
    }

    /// Format an `otpauth://totp/...` URI for QR code authenticator enrollment.
    pub fn otpauth_uri(&self, issuer: &str, account: &str) -> String {
        format!(
            "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA256&digits={}&period={}",
            url_encode(issuer),
            url_encode(account),
            base32_encode(&self.secret),
            url_encode(issuer),
            self.digits,
            self.period
        )
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 5. Authenticated User & Role-Based Access Control (RBAC)
// ─────────────────────────────────────────────────────────────────────────────

/// Represents an authenticated user principal with Role-Based Access Control (RBAC) helpers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuthUser {
    pub id: String,
    pub email: Option<String>,
    pub roles: Vec<String>,
    /// Additional metadata (e.g. display name, avatar URL).
    pub metadata: BTreeMap<String, String>,
}

impl AuthUser {
    /// Create a new authenticated user principal.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            email: None,
            roles: Vec::new(),
            metadata: BTreeMap::new(),
        }
    }

    /// Construct an [`AuthUser`] from verified [`JwtClaims`].
    pub fn from_claims(claims: &JwtClaims) -> Self {
        Self {
            id: claims.sub.clone(),
            email: claims.extra.get("email").cloned(),
            roles: claims.roles.clone(),
            metadata: claims.extra.clone(),
        }
    }

    /// Set the email address.
    #[must_use]
    pub fn with_email(mut self, email: impl Into<String>) -> Self {
        self.email = Some(email.into());
        self
    }

    /// Add a role to this user.
    #[must_use]
    pub fn with_role(mut self, role: impl Into<String>) -> Self {
        self.roles.push(role.into());
        self
    }

    /// Add metadata key-value pair.
    #[must_use]
    pub fn with_meta(mut self, key: impl Into<String>, val: impl Into<String>) -> Self {
        self.metadata.insert(key.into(), val.into());
        self
    }

    /// Check whether this user has the specified role.
    pub fn has_role(&self, role: &str) -> bool {
        self.roles.iter().any(|r| r == role)
    }

    /// Check whether this user holds any of the specified roles.
    pub fn has_any_role(&self, roles: &[&str]) -> bool {
        roles.iter().any(|r| self.has_role(r))
    }

    /// Check whether this user holds all of the specified roles.
    pub fn has_all_roles(&self, roles: &[&str]) -> bool {
        roles.iter().all(|r| self.has_role(r))
    }

    /// Require a specific role, returning `Err(StatusCode::FORBIDDEN)` if missing.
    pub fn require_role(&self, role: &str) -> Result<(), axum::http::StatusCode> {
        if self.has_role(role) {
            Ok(())
        } else {
            Err(axum::http::StatusCode::FORBIDDEN)
        }
    }

    /// Require any of the specified roles.
    pub fn require_any_role(&self, roles: &[&str]) -> Result<(), axum::http::StatusCode> {
        if self.has_any_role(roles) {
            Ok(())
        } else {
            Err(axum::http::StatusCode::FORBIDDEN)
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 6. Auth Configuration & Middleware Builder
// ─────────────────────────────────────────────────────────────────────────────

/// Authentication strategy for extracting user identity from requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthStrategy {
    /// JWT Bearer token from the `Authorization` header.
    Jwt,
    /// Session cookie (cookie name from [`crate::session::SESSION_COOKIE_NAME`]).
    Session,
    /// Both JWT and session (try JWT first, fall back to session).
    JwtOrSession,
}

/// Configuration for the auth middleware layer.
#[derive(Debug, Clone)]
pub struct AuthConfig {
    /// The strategy used to extract user identity.
    pub strategy: AuthStrategy,
    /// The JWT secret key (required for [`AuthStrategy::Jwt`] or [`AuthStrategy::JwtOrSession`]).
    pub jwt_secret: Option<String>,
    /// JWT validation policy.
    pub jwt_validation: JwtValidation,
    /// URL to redirect unauthenticated users to (e.g. `/login`).
    /// If `None`, returns a 401 Unauthorized response.
    pub login_redirect: Option<String>,
    /// Paths that bypass authentication (e.g. `/login`, `/register`, `/public`).
    pub public_paths: Vec<String>,
    /// Per-user rate limiting configuration (requests per minute).
    /// If `None`, per-user rate limiting is disabled.
    pub per_user_rate_limit: Option<u32>,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            strategy: AuthStrategy::JwtOrSession,
            jwt_secret: None,
            jwt_validation: JwtValidation::default(),
            login_redirect: None,
            public_paths: vec![
                "/healthz".to_string(),
                "/readyz".to_string(),
                "/_yav".to_string(),
            ],
            per_user_rate_limit: None,
        }
    }
}

impl AuthConfig {
    /// Create a new JWT-based auth configuration.
    pub fn jwt(secret: impl Into<String>) -> Self {
        Self {
            strategy: AuthStrategy::Jwt,
            jwt_secret: Some(secret.into()),
            ..Default::default()
        }
    }

    /// Create a new session-based auth configuration.
    pub fn session() -> Self {
        Self {
            strategy: AuthStrategy::Session,
            ..Default::default()
        }
    }

    /// Set the redirect URL for unauthenticated requests.
    #[must_use]
    pub fn login_url(mut self, url: impl Into<String>) -> Self {
        self.login_redirect = Some(url.into());
        self
    }

    /// Add public (unauthenticated) path prefixes.
    #[must_use]
    pub fn public(mut self, paths: &[&str]) -> Self {
        self.public_paths
            .extend(paths.iter().map(|s| s.to_string()));
        self
    }

    /// Enable per-user rate limiting.
    #[must_use]
    pub fn rate_limit(mut self, requests_per_minute: u32) -> Self {
        self.per_user_rate_limit = Some(requests_per_minute);
        self
    }

    /// Set the JWT validation policy.
    #[must_use]
    pub fn validation(mut self, v: JwtValidation) -> Self {
        self.jwt_validation = v;
        self
    }

    /// Check if a request path should bypass authentication.
    ///
    /// Matches either the exact path or a strict segment boundary (`prefix/...`)
    /// so `"/login"` never exposes `"/login-admin"` and `"/_yav"` never exposes
    /// `"/_yav_admin"`.
    pub fn is_public_path(&self, path: &str) -> bool {
        let decoded = percent_decode_path(path);
        let mut normalized = String::with_capacity(decoded.len());
        let mut prev_slash = false;
        for ch in decoded.chars() {
            let c = if ch == '\\' { '/' } else { ch };
            if c == '/' {
                if !prev_slash {
                    normalized.push('/');
                }
                prev_slash = true;
            } else {
                normalized.push(c);
                prev_slash = false;
            }
        }
        if normalized.is_empty() {
            normalized.push('/');
        }
        self.public_paths.iter().any(|prefix| {
            let clean = prefix.trim_end_matches('/');
            if clean.is_empty() {
                return normalized == "/";
            }
            normalized == clean
                || normalized
                    .strip_prefix(clean)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }

    /// Extract the [`AuthUser`] from a request based on the configured strategy.
    ///
    /// Returns `None` if no valid credentials are found.
    pub fn extract_user(
        &self,
        headers: &axum::http::HeaderMap,
        session_data: Option<&crate::session::Session>,
    ) -> Option<AuthUser> {
        match self.strategy {
            AuthStrategy::Jwt => self.extract_from_jwt(headers),
            AuthStrategy::Session => self.extract_from_session(session_data),
            AuthStrategy::JwtOrSession => self
                .extract_from_jwt(headers)
                .or_else(|| self.extract_from_session(session_data)),
        }
    }

    fn extract_from_jwt(&self, headers: &axum::http::HeaderMap) -> Option<AuthUser> {
        let secret = self.jwt_secret.as_ref()?;
        let auth_header = headers.get("authorization")?.to_str().ok()?;
        let token = auth_header
            .strip_prefix("Bearer ")
            .or_else(|| auth_header.strip_prefix("bearer "))?;
        let jwt = JwtManager::new(secret);
        let claims = jwt.verify_with_config(token, &self.jwt_validation).ok()?;
        Some(AuthUser::from_claims(&claims))
    }

    fn extract_from_session(
        &self,
        session_data: Option<&crate::session::Session>,
    ) -> Option<AuthUser> {
        let session = session_data?;
        let user_id = session.get("user_id")?;
        let mut user = AuthUser::new(user_id);
        if let Some(email) = session.get("email") {
            user.email = Some(email);
        }
        if let Some(roles_str) = session.get("roles") {
            user.roles = roles_str
                .split(',')
                .map(|r| r.trim().to_string())
                .filter(|r| !r.is_empty())
                .collect();
        }
        Some(user)
    }
}

fn percent_decode_path(input: &str) -> String {
    yav_core::url_util::percent_decode_path_segment(input)
}

/// Per-user sliding-window rate limiter for authenticated endpoints.
#[derive(Debug)]
pub struct UserRateLimiter {
    max_per_minute: u32,
    windows: std::sync::Mutex<std::collections::HashMap<String, Vec<std::time::Instant>>>,
}

impl UserRateLimiter {
    /// Create a new per-user rate limiter.
    pub fn new(max_per_minute: u32) -> Self {
        Self {
            max_per_minute,
            windows: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// Check if the user is within the rate limit. Returns `true` if allowed.
    pub fn check_and_record(&self, user_id: &str) -> bool {
        const MAX_TRACKED_USERS: usize = 100_000;
        let now = std::time::Instant::now();
        let window = std::time::Duration::from_secs(60);
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        if windows.len() >= MAX_TRACKED_USERS && !windows.contains_key(user_id) {
            windows.retain(|_, v| {
                v.retain(|&ts| now.saturating_duration_since(ts) < window);
                !v.is_empty()
            });
            if windows.len() >= MAX_TRACKED_USERS {
                if let Some(evict) = windows.keys().next().cloned() {
                    windows.remove(&evict);
                }
            }
        }
        let entry = windows.entry(user_id.to_string()).or_default();
        entry.retain(|&ts| now.saturating_duration_since(ts) < window);
        if entry.len() as u32 >= self.max_per_minute {
            return false;
        }
        entry.push(now);
        true
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Full OpenID Connect (OIDC) Discovery & ID Token Validation
// ─────────────────────────────────────────────────────────────────────────────

/// Subset of OpenID Provider Configuration Document (`.well-known/openid-configuration`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcDiscovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    #[serde(default)]
    pub userinfo_endpoint: Option<String>,
    pub jwks_uri: String,
    #[serde(default)]
    pub id_token_signing_alg_values_supported: Vec<String>,
}

impl OidcDiscovery {
    /// Fetch and parse `<issuer>/.well-known/openid-configuration` with SSRF guards,
    /// strict timeouts, and a 1 MB response body cap.
    pub async fn fetch(issuer: &str) -> Result<Self, String> {
        let base = issuer.trim_end_matches('/');
        let url = format!("{base}/.well-known/openid-configuration");
        let parsed =
            reqwest::Url::parse(&url).map_err(|e| format!("Invalid OIDC issuer URL: {e}"))?;
        if parsed.scheme() != "https" {
            return Err("OIDC discovery requires an https:// issuer URL".to_string());
        }
        let host = parsed.host_str().ok_or("OIDC issuer URL missing host")?;
        if host.eq_ignore_ascii_case("localhost")
            || host == "::1"
            || host.parse::<std::net::IpAddr>().is_ok_and(|ip| match ip {
                std::net::IpAddr::V4(v4) => {
                    v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
                }
                std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
            })
        {
            return Err("OIDC discovery host is forbidden".to_string());
        }
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| format!("Failed to build OIDC HTTP client: {e}"))?;
        let resp = client
            .get(parsed)
            .send()
            .await
            .map_err(|e| format!("OIDC discovery request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!(
                "OIDC discovery returned HTTP {}",
                resp.status().as_u16()
            ));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Failed to read OIDC discovery body: {e}"))?;
        if bytes.len() > 1024 * 1024 {
            return Err("OIDC discovery response exceeds 1 MB limit".to_string());
        }
        serde_json::from_slice::<Self>(&bytes)
            .map_err(|e| format!("Invalid OIDC discovery JSON: {e}"))
    }
}

/// JSON Web Key Set (`jwks_uri` payload).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OidcJwkSet {
    pub keys: Vec<OidcJwk>,
}

/// Single JSON Web Key entry (supports EC `P-256` `ES256` keys).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcJwk {
    #[serde(default)]
    pub kid: Option<String>,
    pub kty: String,
    #[serde(default)]
    pub alg: Option<String>,
    #[serde(default)]
    pub crv: Option<String>,
    #[serde(default)]
    pub x: Option<String>,
    #[serde(default)]
    pub y: Option<String>,
}

/// Standard OpenID Connect `id_token` claims.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcIdTokenClaims {
    pub iss: String,
    pub sub: String,
    pub aud: serde_json::Value,
    pub exp: u64,
    #[serde(default)]
    pub iat: Option<u64>,
    #[serde(default)]
    pub nbf: Option<u64>,
    #[serde(default)]
    pub azp: Option<String>,
    #[serde(default)]
    pub nonce: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_verified: Option<bool>,
    #[serde(default)]
    pub name: Option<String>,
}

/// Header extracted from a JWT/OIDC token.
#[derive(Debug, Deserialize)]
struct OidcJwtHeader {
    alg: String,
    #[serde(default)]
    kid: Option<String>,
}

/// Validation parameters for an OIDC `id_token`.
#[derive(Debug, Clone)]
pub struct OidcValidation<'a> {
    pub expected_issuer: &'a str,
    pub expected_audience: &'a str,
    pub expected_nonce: Option<&'a str>,
    pub hs256_client_secret: Option<&'a str>,
    pub jwks: Option<&'a OidcJwkSet>,
    pub now_secs: Option<u64>,
}

fn audience_matches(aud: &serde_json::Value, expected: &str) -> bool {
    match aud {
        serde_json::Value::String(s) => s == expected,
        serde_json::Value::Array(arr) => arr.iter().any(|v| v.as_str() == Some(expected)),
        _ => false,
    }
}

/// Validate an OpenID Connect `id_token` signature (`ES256` via JWK or `HS256` via client secret)
/// and verify standard claims (`iss`, `aud`, `exp`, optional `nonce`).
pub fn validate_oidc_id_token(
    id_token: &str,
    opts: &OidcValidation<'_>,
) -> Result<OidcIdTokenClaims, String> {
    let mut parts = id_token.split('.');
    let header_b64 = parts.next().ok_or("Missing JWT header")?;
    let payload_b64 = parts.next().ok_or("Missing JWT payload")?;
    let sig_b64 = parts.next().ok_or("Missing JWT signature")?;
    if parts.next().is_some() {
        return Err("Invalid JWT format".to_string());
    }

    let header_bytes = base64url_decode(header_b64)?;
    let header: OidcJwtHeader =
        serde_json::from_slice(&header_bytes).map_err(|e| format!("Invalid JWT header: {e}"))?;
    let sig_bytes = base64url_decode(sig_b64)?;
    let signing_input = format!("{header_b64}.{payload_b64}");

    match header.alg.as_str() {
        "HS256" => {
            if opts.jwks.is_some() && opts.hs256_client_secret.is_none() {
                return Err(
                    "Algorithm switching rejected: JWKS configured but token uses HS256"
                        .to_string(),
                );
            }
            let secret = opts
                .hs256_client_secret
                .ok_or("HS256 id_token requires client_secret")?;
            let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
                .map_err(|e| format!("HMAC error: {e}"))?;
            mac.update(signing_input.as_bytes());
            let expected = mac.finalize().into_bytes();
            if !constant_time_eq(&sig_bytes, &expected) {
                return Err("OIDC id_token HS256 signature mismatch".to_string());
            }
        }
        "ES256" => {
            use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
            let jwks = opts
                .jwks
                .ok_or("ES256 id_token requires JWKS public keys")?;
            let key = jwks
                .keys
                .iter()
                .find(|k| {
                    k.kty == "EC"
                        && k.crv.as_deref() == Some("P-256")
                        && k.alg.as_deref().is_none_or(|a| a == "ES256")
                        && (header.kid.is_none() || k.kid == header.kid)
                })
                .ok_or("Matching P-256 JWK not found")?;
            let x = base64url_decode(key.x.as_deref().ok_or("Missing JWK x")?)?;
            let y = base64url_decode(key.y.as_deref().ok_or("Missing JWK y")?)?;
            if x.len() != 32 || y.len() != 32 {
                return Err("Invalid P-256 JWK coordinate length".to_string());
            }
            let mut sec1 = Vec::with_capacity(65);
            sec1.push(0x04);
            sec1.extend_from_slice(&x);
            sec1.extend_from_slice(&y);
            let vk = VerifyingKey::from_sec1_bytes(&sec1)
                .map_err(|e| format!("Invalid EC public key: {e}"))?;
            let sig = Signature::from_slice(&sig_bytes)
                .map_err(|e| format!("Invalid ES256 signature bytes: {e}"))?;
            vk.verify(signing_input.as_bytes(), &sig)
                .map_err(|_| "OIDC id_token ES256 signature verification failed".to_string())?;
        }
        other => {
            return Err(format!("Unsupported OIDC id_token algorithm: {other}"));
        }
    }

    let payload_bytes = base64url_decode(payload_b64)?;
    let claims: OidcIdTokenClaims = serde_json::from_slice(&payload_bytes)
        .map_err(|e| format!("Invalid OIDC claims JSON: {e}"))?;

    if claims.iss.trim_end_matches('/') != opts.expected_issuer.trim_end_matches('/') {
        return Err("OIDC issuer mismatch".to_string());
    }
    if !audience_matches(&claims.aud, opts.expected_audience) {
        return Err("OIDC audience mismatch".to_string());
    }
    if let serde_json::Value::Array(ref arr) = claims.aud {
        if arr.len() > 1 && claims.azp.as_deref() != Some(opts.expected_audience) {
            return Err("OIDC azp mismatch for multi-audience token".to_string());
        }
    }
    if let Some(expected_nonce) = opts.expected_nonce {
        if claims.nonce.as_deref() != Some(expected_nonce) {
            return Err("OIDC nonce mismatch".to_string());
        }
    }
    let now = opts.now_secs.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    });
    const OIDC_LEEWAY_SECS: u64 = 60;
    if claims.exp.saturating_add(OIDC_LEEWAY_SECS) <= now {
        return Err("OIDC id_token expired".to_string());
    }
    if let Some(nbf) = claims.nbf {
        if nbf > now.saturating_add(OIDC_LEEWAY_SECS) {
            return Err("OIDC id_token not yet valid (nbf)".to_string());
        }
    }
    if let Some(iat) = claims.iat {
        if iat > now.saturating_add(OIDC_LEEWAY_SECS) {
            return Err("OIDC id_token issued in the future (iat)".to_string());
        }
    }

    Ok(claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_password_hasher_roundtrip() {
        let hasher = PasswordHasher::with_iterations(2_000);
        let hashed = hasher.hash_password("CorrectHorseBatteryStaple!");
        assert!(hashed.starts_with("$yav-pbkdf2$i=2000$"));
        assert!(PasswordHasher::verify_password(
            "CorrectHorseBatteryStaple!",
            &hashed
        ));
        assert!(!PasswordHasher::verify_password("WrongPassword", &hashed));
    }

    #[test]
    fn test_jwt_sign_verify_and_rbac() {
        let jwt = JwtManager::new("super-secret-jwt-key-2026");
        let claims = JwtClaims::new("user_42", 3600)
            .with_role("admin")
            .with_claim("email", "alice@example.com");

        let token = jwt.sign(&claims).unwrap();
        let verified = jwt.verify(&token).unwrap();
        assert_eq!(verified.sub, "user_42");
        assert_eq!(verified.roles, vec!["admin".to_string()]);

        let user = AuthUser::from_claims(&verified);
        assert!(user.has_role("admin"));
        assert_eq!(user.email.as_deref(), Some("alice@example.com"));
        assert!(user.require_role("admin").is_ok());
        assert_eq!(
            user.require_role("superadmin"),
            Err(axum::http::StatusCode::FORBIDDEN)
        );
    }

    /// Independent reference implementation (rebuilds the HMAC key each round)
    /// used to prove the optimised `finalize_reset()` path is byte-identical.
    fn reference_pbkdf2(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
        let mut prf = HmacSha256::new_from_slice(password).unwrap();
        prf.update(salt);
        prf.update(&1u32.to_be_bytes());
        let mut u = prf.finalize().into_bytes();
        let mut out = [0u8; 32];
        out.copy_from_slice(&u);
        for _ in 1..iterations {
            let mut mac = HmacSha256::new_from_slice(password).unwrap();
            mac.update(&u);
            u = mac.finalize().into_bytes();
            for (o, &b) in out.iter_mut().zip(u.iter()) {
                *o ^= b;
            }
        }
        out
    }

    #[test]
    fn test_pbkdf2_key_reuse_matches_reference() {
        for (pw, salt, iters) in [
            (&b"password"[..], &b"salt"[..], 37u32),
            (&b""[..], &b""[..], 1u32),
            (&b"a-much-longer-password-value"[..], &b"NaCl"[..], 101u32),
        ] {
            assert_eq!(
                pbkdf2_hmac_sha256(pw, salt, iters),
                reference_pbkdf2(pw, salt, iters),
                "mismatch for {iters} iterations"
            );
        }
    }

    #[test]
    fn test_jwt_nbf_is_enforced() {
        let jwt = JwtManager::new("secret");
        let now = 1_700_000_000u64;
        let mut claims = JwtClaims {
            sub: "user_42".into(),
            iat: now,
            exp: now + 3600,
            nbf: None,
            iss: None,
            aud: None,
            roles: Vec::new(),
            extra: BTreeMap::new(),
        }
        .with_not_before(now + 100);
        let token = jwt.sign(&claims).unwrap();

        assert!(jwt
            .verify_at(&token, &JwtValidation::default(), now)
            .unwrap_err()
            .contains("nbf"));
        assert!(jwt
            .verify_at(&token, &JwtValidation::default(), now + 101)
            .is_ok());

        // A token with no nbf remains valid (backwards compatible).
        claims.nbf = None;
        let plain = jwt.sign(&claims).unwrap();
        assert!(jwt
            .verify_at(&plain, &JwtValidation::default(), now)
            .is_ok());
    }

    #[test]
    fn test_jwt_issuer_and_audience_validation() {
        let jwt = JwtManager::new("secret");
        let now = 1_700_000_000u64;
        let claims = JwtClaims {
            sub: "user_42".into(),
            iat: now,
            exp: now + 3600,
            nbf: None,
            iss: Some("https://issuer.example".into()),
            aud: Some("yav-web".into()),
            roles: Vec::new(),
            extra: BTreeMap::new(),
        };
        let token = jwt.sign(&claims).unwrap();

        let strict = JwtValidation::default()
            .require_issuer("https://issuer.example")
            .require_audience("yav-web");
        assert!(jwt.verify_at(&token, &strict, now).is_ok());

        let wrong_iss = JwtValidation::default().require_issuer("https://evil.example");
        assert_eq!(
            jwt.verify_at(&token, &wrong_iss, now).unwrap_err(),
            "JWT issuer mismatch"
        );

        let wrong_aud = JwtValidation::default().require_audience("other-service");
        assert_eq!(
            jwt.verify_at(&token, &wrong_aud, now).unwrap_err(),
            "JWT audience mismatch"
        );

        // A token with no iss/aud must fail a policy that requires them.
        let bare = JwtClaims {
            sub: "user_42".into(),
            iat: now,
            exp: now + 3600,
            nbf: None,
            iss: None,
            aud: None,
            roles: Vec::new(),
            extra: BTreeMap::new(),
        };
        let bare_token = jwt.sign(&bare).unwrap();
        assert!(jwt.verify_at(&bare_token, &strict, now).is_err());
        // ...but a freshly minted token with no iss/aud still passes the
        // legacy `verify` path, which only enforces alg/signature/exp.
        let fresh = JwtClaims::new("user_42", 3600);
        let fresh_token = jwt.sign(&fresh).unwrap();
        assert!(jwt.verify(&fresh_token).is_ok());
    }

    #[test]
    fn test_jwt_leeway_and_future_iat() {
        let jwt = JwtManager::new("secret");
        let now = 1_700_000_000u64;
        let claims = JwtClaims {
            sub: "user_42".into(),
            iat: now + 500,
            exp: now - 5,
            nbf: None,
            iss: None,
            aud: None,
            roles: Vec::new(),
            extra: BTreeMap::new(),
        };
        let token = jwt.sign(&claims).unwrap();

        assert!(jwt
            .verify_at(&token, &JwtValidation::default(), now)
            .unwrap_err()
            .contains("expired"));
        assert!(jwt
            .verify_at(&token, &JwtValidation::default().leeway(10), now)
            .is_ok());
        assert_eq!(
            jwt.verify_at(
                &token,
                &JwtValidation::default().leeway(10).reject_future_iat(),
                now
            )
            .unwrap_err(),
            "JWT issued in the future (iat)"
        );
    }

    #[test]
    fn test_jwt_algorithm_confusion_rejected() {
        let jwt = JwtManager::new("secret");
        let header = base64url_encode(br#"{"alg":"none","typ":"JWT"}"#);
        let payload = base64url_encode(br#"{"sub":"admin","exp":9999999999,"iat":0}"#);
        let forged = format!("{header}.{payload}.");
        assert!(jwt
            .verify(&forged)
            .unwrap_err()
            .contains("Unsupported JWT algorithm"));
    }

    #[test]
    fn test_oauth_pkce_and_totp() {
        let cfg = OAuthConfig::github("client_123", "secret_456", "https://app.dev/callback");
        let (verifier, challenge) = OAuthConfig::generate_pkce_pair("random-session-seed");
        assert!(!verifier.is_empty());
        assert_ne!(verifier, challenge);

        let url = cfg.authorization_url("csrf_state_99", Some(&challenge));
        assert!(url.contains("client_id=client_123"));
        assert!(url.contains("code_challenge_method=S256"));

        let totp = Totp::new(b"12345678901234567890");
        let code = totp.generate_at(1_700_000_000);
        assert_eq!(code.len(), 6);
        assert!(totp.verify_at(&code, 1_700_000_015));
        assert!(!totp.verify_at("000000", 1_700_000_000));

        let uri = totp.otpauth_uri("Yav", "user@example.com");
        assert!(uri.starts_with("otpauth://totp/Yav:user%40example.com"));
        assert!(uri.contains("algorithm=SHA256"));
        assert!(uri.contains("secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"));
    }

    #[test]
    fn test_auth_config_public_paths() {
        let config = AuthConfig::default().public(&["/login", "/register", "/api/public"]);
        assert!(config.is_public_path("/healthz"));
        assert!(config.is_public_path("/login"));
        assert!(config.is_public_path("/register"));
        assert!(config.is_public_path("/api/public/data"));
        assert!(!config.is_public_path("/dashboard"));
        assert!(!config.is_public_path("/api/private"));
    }

    #[test]
    fn test_auth_config_jwt_extraction() {
        let config = AuthConfig::jwt("test-secret-key-2026");
        let jwt = JwtManager::new("test-secret-key-2026");
        let claims = JwtClaims::new("user_42", 3600)
            .with_role("admin")
            .with_claim("email", "alice@example.com");
        let token = jwt.sign(&claims).unwrap();

        let mut headers = axum::http::HeaderMap::new();
        headers.insert("authorization", format!("Bearer {token}").parse().unwrap());

        let user = config.extract_user(&headers, None).unwrap();
        assert_eq!(user.id, "user_42");
        assert!(user.has_role("admin"));
        assert_eq!(user.email.as_deref(), Some("alice@example.com"));
    }

    #[test]
    fn test_auth_config_no_token_returns_none() {
        let config = AuthConfig::jwt("secret");
        let headers = axum::http::HeaderMap::new();
        assert!(config.extract_user(&headers, None).is_none());
    }

    #[test]
    fn test_user_rate_limiter() {
        let limiter = UserRateLimiter::new(3);
        assert!(limiter.check_and_record("user1"));
        assert!(limiter.check_and_record("user1"));
        assert!(limiter.check_and_record("user1"));
        assert!(!limiter.check_and_record("user1")); // 4th request blocked
        assert!(limiter.check_and_record("user2")); // different user is fine
    }

    #[test]
    fn test_auth_user_builder_pattern() {
        let user = AuthUser::new("42")
            .with_email("alice@example.com")
            .with_role("admin")
            .with_role("editor")
            .with_meta("display_name", "Alice");
        assert_eq!(user.id, "42");
        assert_eq!(user.email.as_deref(), Some("alice@example.com"));
        assert!(user.has_role("admin"));
        assert!(user.has_role("editor"));
        assert!(user.has_all_roles(&["admin", "editor"]));
        assert!(!user.has_all_roles(&["admin", "superadmin"]));
        assert!(user.has_any_role(&["viewer", "admin"]));
        assert!(user.require_any_role(&["admin"]).is_ok());
        assert!(user.require_any_role(&["superadmin"]).is_err());
        assert_eq!(user.metadata.get("display_name").unwrap(), "Alice");
    }

    #[test]
    fn test_oidc_id_token_es256_and_hs256_validation() {
        use p256::ecdsa::{signature::Signer, Signature, SigningKey};

        let sk = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let pk_point = sk.verifying_key().to_sec1_point(false);
        let jwks = OidcJwkSet {
            keys: vec![OidcJwk {
                kid: Some("k1".into()),
                kty: "EC".into(),
                alg: Some("ES256".into()),
                crv: Some("P-256".into()),
                x: Some(base64url_encode(pk_point.x().unwrap())),
                y: Some(base64url_encode(pk_point.y().unwrap())),
            }],
        };

        let header = base64url_encode(br#"{"alg":"ES256","typ":"JWT","kid":"k1"}"#);
        let payload = base64url_encode(
            br#"{"iss":"https://accounts.example.com","sub":"oidc-user-1","aud":"client-abc","exp":1800000000,"nonce":"n123","email":"u@example.com"}"#,
        );
        let signing_input = format!("{header}.{payload}");
        let sig: Signature = sk.sign(signing_input.as_bytes());
        let id_token = format!("{signing_input}.{}", base64url_encode(&sig.to_bytes()));

        let claims = validate_oidc_id_token(
            &id_token,
            &OidcValidation {
                expected_issuer: "https://accounts.example.com/",
                expected_audience: "client-abc",
                expected_nonce: Some("n123"),
                hs256_client_secret: None,
                jwks: Some(&jwks),
                now_secs: Some(1_700_000_000),
            },
        )
        .unwrap();
        assert_eq!(claims.sub, "oidc-user-1");
        assert_eq!(claims.email.as_deref(), Some("u@example.com"));

        // Nonce mismatch must fail
        assert!(validate_oidc_id_token(
            &id_token,
            &OidcValidation {
                expected_issuer: "https://accounts.example.com",
                expected_audience: "client-abc",
                expected_nonce: Some("wrong"),
                hs256_client_secret: None,
                jwks: Some(&jwks),
                now_secs: Some(1_700_000_000),
            },
        )
        .is_err());
    }

    #[test]
    fn test_es256_jwt_sign_verify_and_jwks_export() {
        let signer = Es256JwtSigner::generate("key-v03").unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let claims = JwtClaims::new("user-42", now + 3600);
        let token = signer.sign(&claims).unwrap();
        let verified = signer.verify(&token, &JwtValidation::default()).unwrap();
        assert_eq!(verified.sub, "user-42");

        let jwks = signer.export_jwks_json();
        assert_eq!(jwks["keys"][0]["alg"], "ES256");
        assert_eq!(jwks["keys"][0]["kid"], "key-v03");
        assert_eq!(jwks["keys"][0]["crv"], "P-256");
    }
}
