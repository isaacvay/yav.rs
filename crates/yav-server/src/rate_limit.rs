//! In-memory sliding window rate limiter and brute-force protection.
//!
//! Tracks client requests per IP and path, enforcing request thresholds with standard
//! `RateLimit-*` and `Retry-After` headers and returning HTTP 429 Too Many Requests.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    http::{header, StatusCode},
    response::{Html, IntoResponse, Response},
};

/// Configuration for the rate limiter.
#[derive(Debug, Clone)]
pub struct RateLimitConfig {
    /// Default maximum requests permitted within the window (e.g. 60).
    pub default_limit: u32,
    /// Sliding window duration (defaults to 60 seconds).
    pub window: Duration,
    /// Specific override thresholds for sensitive paths (e.g. `"/login"` => 5).
    pub path_limits: HashMap<String, u32>,
    /// Whether to trust proxy headers (X-Forwarded-For, X-Real-IP). Default: false.
    pub trust_proxy: bool,
    /// Optional whitelist of trusted proxy IP addresses.
    pub trusted_proxies: Vec<String>,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            default_limit: 60,
            window: Duration::from_secs(60),
            path_limits: HashMap::new(),
            trust_proxy: false,
            trusted_proxies: Vec::new(),
        }
    }
}

impl RateLimitConfig {
    /// Create a new configuration with default 60 req/min.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set default request limit per window.
    pub fn limit_per_window(mut self, limit: u32) -> Self {
        self.default_limit = limit;
        self
    }

    /// Set window duration.
    pub fn window_duration(mut self, duration: Duration) -> Self {
        self.window = duration;
        self
    }

    /// Set a custom limit for a sensitive route (e.g. `"/api/auth/login"`, 5).
    pub fn path_limit(mut self, path: impl Into<String>, limit: u32) -> Self {
        self.path_limits.insert(path.into(), limit);
        self
    }

    /// Enable or disable trusting proxy headers (`X-Forwarded-For`, `X-Real-IP`).
    pub fn trust_proxy(mut self, trust: bool) -> Self {
        self.trust_proxy = trust;
        self
    }

    /// Set an explicit list of trusted proxy IP addresses.
    pub fn trusted_proxies(mut self, proxies: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.trusted_proxies = proxies.into_iter().map(Into::into).collect();
        self.trust_proxy = true;
        self
    }
}

/// Result of checking a client request against rate limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RateLimitStatus {
    /// Request is allowed.
    Allowed {
        limit: u32,
        remaining: u32,
        reset_secs: u64,
    },
    /// Rate limit threshold exceeded.
    Exceeded { limit: u32, retry_after_secs: u64 },
}

/// O(1)-per-client Generic Cell Rate Algorithm (GCRA) rate limiter.
///
/// Unlike sliding-window logs that store a `Vec<Instant>` per client, GCRA stores
/// only a single theoretical arrival time (`Instant`) per client/scope key, making
/// memory strictly constant per key and checks O(1) without per-request vector scans.
#[derive(Debug, Clone)]
pub struct GcraRateLimiter {
    config: RateLimitConfig,
    /// Map of `client:scope` -> theoretical arrival time (TAT).
    states: Arc<Mutex<HashMap<String, Instant>>>,
}

impl Default for GcraRateLimiter {
    fn default() -> Self {
        Self::new(RateLimitConfig::default())
    }
}

impl GcraRateLimiter {
    /// Create a new GCRA limiter from a [`RateLimitConfig`].
    ///
    /// Each bucket allows `limit` requests per `config.window` with a burst capacity
    /// equal to `limit`.
    #[must_use]
    pub fn new(config: RateLimitConfig) -> Self {
        Self {
            config,
            states: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Check and consume one request cell for `(client_id, path)`.
    pub fn check(&self, client_id: &str, path: &str) -> RateLimitStatus {
        let now = Instant::now();
        let normalized_owned = normalize_rate_limit_path(path);
        let normalized_path = normalized_owned.as_str();

        let limit = self
            .config
            .path_limits
            .get(path)
            .or_else(|| self.config.path_limits.get(normalized_path))
            .copied()
            .unwrap_or(self.config.default_limit)
            .max(1);

        let emission_interval = self.config.window / limit;
        if emission_interval.is_zero() {
            return RateLimitStatus::Allowed {
                limit,
                remaining: limit,
                reset_secs: self.config.window.as_secs(),
            };
        }
        let burst_offset = emission_interval.saturating_mul(limit);

        let sanitized_client = if client_id.len() > 64 {
            let mut end = 64;
            while end > 0 && !client_id.is_char_boundary(end) {
                end -= 1;
            }
            &client_id[..end]
        } else {
            client_id
        };
        let has_path_override = self.config.path_limits.contains_key(path)
            || self.config.path_limits.contains_key(normalized_path);
        let bucket_scope = if has_path_override {
            normalized_path
        } else {
            "*"
        };
        let key = format!("{sanitized_client}:{bucket_scope}");

        let mut lock = self.states.lock().unwrap_or_else(|e| e.into_inner());
        if lock.len() >= MAX_RATE_LIMITER_CLIENTS && !lock.contains_key(&key) {
            lock.retain(|_, &mut tat| tat > now);
            if lock.len() >= MAX_RATE_LIMITER_CLIENTS {
                if let Some(oldest) = lock
                    .iter()
                    .min_by_key(|(_, &tat)| tat)
                    .map(|(k, _)| k.clone())
                {
                    lock.remove(&oldest);
                }
            }
        }

        let tat = lock.get(&key).copied().unwrap_or(now).max(now);
        let new_tat = tat + emission_interval;
        let allow_at = new_tat.checked_sub(burst_offset).unwrap_or(now);

        if allow_at > now {
            let retry_after = allow_at.duration_since(now).as_secs().max(1);
            return RateLimitStatus::Exceeded {
                limit,
                retry_after_secs: retry_after,
            };
        }

        lock.insert(key, new_tat);
        let used_window = new_tat.saturating_duration_since(now);
        let remaining_budget = burst_offset.saturating_sub(used_window);
        let remaining = (remaining_budget.as_nanos() / emission_interval.as_nanos().max(1)) as u32;
        RateLimitStatus::Allowed {
            limit,
            remaining: remaining.min(limit),
            reset_secs: used_window.as_secs().max(1),
        }
    }

    /// Drop all entries whose theoretical arrival time has already passed.
    pub fn cleanup(&self) {
        let now = Instant::now();
        let mut lock = self.states.lock().unwrap_or_else(|e| e.into_inner());
        lock.retain(|_, &mut tat| tat > now);
    }

    /// Current number of tracked client/scope keys.
    #[must_use]
    pub fn tracked_clients(&self) -> usize {
        self.states.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// Sliding-window in-memory rate limiter.
#[derive(Debug, Clone, Default)]
pub struct RateLimiter {
    config: RateLimitConfig,
    clients: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
}

/// Maximum number of distinct client keys kept in memory to prevent memory exhaustion attacks.
pub const MAX_RATE_LIMITER_CLIENTS: usize = 10_000;

fn normalize_rate_limit_path(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut decoded_bytes = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            };
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                decoded_bytes.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        decoded_bytes.push(bytes[i]);
        i += 1;
    }
    let decoded = String::from_utf8_lossy(&decoded_bytes);
    let mut collapsed = String::with_capacity(decoded.len());
    let mut prev_slash = false;
    for ch in decoded.chars() {
        let c = if ch == '\\' { '/' } else { ch };
        if c == '/' {
            if !prev_slash {
                collapsed.push('/');
            }
            prev_slash = true;
        } else {
            collapsed.push(c);
            prev_slash = false;
        }
    }
    if collapsed.len() > 1 && collapsed.ends_with('/') {
        collapsed.truncate(collapsed.trim_end_matches('/').len());
    }
    if collapsed.is_empty() {
        "/".to_string()
    } else {
        collapsed
    }
}

impl RateLimiter {
    /// Create a rate limiter with custom configuration.
    pub fn new(config: RateLimitConfig) -> Self {
        Self {
            config,
            clients: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Check and record an incoming request for a client identifier (IP or user ID) and path.
    pub fn check(&self, client_id: &str, path: &str) -> RateLimitStatus {
        let now = Instant::now();
        let normalized_owned = normalize_rate_limit_path(path);
        let normalized_path = normalized_owned.as_str();

        let limit = self
            .config
            .path_limits
            .get(path)
            .or_else(|| self.config.path_limits.get(normalized_path))
            .copied()
            .unwrap_or(self.config.default_limit);

        let sanitized_client = if client_id.len() > 64 {
            let mut end = 64;
            while end > 0 && !client_id.is_char_boundary(end) {
                end -= 1;
            }
            &client_id[..end]
        } else {
            client_id
        };
        let has_path_override = self.config.path_limits.contains_key(path)
            || self.config.path_limits.contains_key(normalized_path);
        let bucket_scope = if has_path_override {
            normalized_path
        } else {
            "*"
        };
        let key = format!("{sanitized_client}:{bucket_scope}");
        let mut lock = self.clients.lock().unwrap_or_else(|e| e.into_inner());

        let window_start = now.checked_sub(self.config.window).unwrap_or(now);

        // Periodic cleanup across plateaus (not only powers of two)
        if lock.len() >= 256 && lock.len().is_multiple_of(128) {
            lock.retain(|_, ts| {
                ts.retain(|&t| t >= window_start);
                !ts.is_empty()
            });
        }

        // Hard capacity safety cap against memory exhaustion attacks
        if lock.len() >= MAX_RATE_LIMITER_CLIENTS && !lock.contains_key(&key) {
            lock.retain(|_, ts| {
                ts.retain(|&t| t >= window_start);
                !ts.is_empty()
            });
            if lock.len() >= MAX_RATE_LIMITER_CLIENTS {
                let oldest_key = lock
                    .iter()
                    .min_by_key(|(_, ts)| ts.first().copied())
                    .map(|(k, _)| k.clone());
                if let Some(key_to_remove) = oldest_key {
                    lock.remove(&key_to_remove);
                }
            }
        }

        let timestamps = lock.entry(key).or_default();

        // Evict expired timestamps outside the sliding window
        timestamps.retain(|&t| t >= window_start);

        let count = timestamps.len() as u32;

        if count >= limit {
            // Find when the oldest timestamp in window expires
            let oldest = timestamps.first().copied().unwrap_or(now);
            let elapsed = now.duration_since(oldest);
            let retry_after = self
                .config
                .window
                .checked_sub(elapsed)
                .unwrap_or(Duration::from_secs(1))
                .as_secs()
                .max(1);

            RateLimitStatus::Exceeded {
                limit,
                retry_after_secs: retry_after,
            }
        } else {
            timestamps.push(now);
            let remaining = limit.saturating_sub(count + 1);
            RateLimitStatus::Allowed {
                limit,
                remaining,
                reset_secs: self.config.window.as_secs(),
            }
        }
    }

    /// Prune all expired timestamps and empty client keys from memory.
    pub fn cleanup(&self) {
        let now = Instant::now();
        let window_start = now.checked_sub(self.config.window).unwrap_or(now);
        let mut lock = self.clients.lock().unwrap_or_else(|e| e.into_inner());
        lock.retain(|_, ts| {
            ts.retain(|&t| t >= window_start);
            !ts.is_empty()
        });
    }

    /// Produce an HTTP 429 Too Many Requests response tailored for JSON APIs or HTML pages.
    pub fn response_429_negotiated(
        &self,
        retry_after_secs: u64,
        limit: u32,
        wants_json: bool,
    ) -> Response {
        if wants_json {
            let body = format!(
                r#"{{"error":"too_many_requests","retry_after":{retry_after_secs},"limit":{limit}}}"#
            );
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [
                    (header::CONTENT_TYPE, "application/json"),
                    (header::RETRY_AFTER, &retry_after_secs.to_string()),
                    (
                        header::HeaderName::from_static("ratelimit-limit"),
                        &limit.to_string(),
                    ),
                    (header::HeaderName::from_static("ratelimit-remaining"), "0"),
                ],
                body,
            )
                .into_response();
        }
        self.response_429(retry_after_secs, limit)
    }

    /// Produce an HTTP 429 Too Many Requests response with standard headers and HTML alert.
    pub fn response_429(&self, retry_after_secs: u64, limit: u32) -> Response {
        let html_body = format!(
            r#"<!DOCTYPE html>
<html lang="en" class="h-full">
<head>
  <meta charset="utf-8" />
  <title>429 - Too Many Requests</title>
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <style>
    body {{ font-family: ui-sans-serif, system-ui, sans-serif; display: flex; align-items: center; justify-content: center; min-height: 100vh; margin: 0; background: #0f172a; color: #f8fafc; }}
    .card {{ background: #1e293b; padding: 2rem; border-radius: 0.75rem; max-width: 24rem; text-align: center; border: 1px solid #334155; }}
    h1 {{ font-size: 2.25rem; font-weight: 800; color: #ef4444; margin: 0 0 0.5rem; }}
    p {{ color: #94a3b8; font-size: 0.95rem; line-height: 1.5; }}
    .badge {{ display: inline-block; background: #334155; color: #cbd5e1; padding: 0.25rem 0.75rem; border-radius: 9999px; font-size: 0.85rem; margin-top: 1rem; }}
  </style>
</head>
<body>
  <div class="card">
    <h1>429</h1>
    <h2>Too Many Requests</h2>
    <p>Rate limit exceeded. Please wait before retrying.</p>
    <div class="badge">Retry after: {retry_after_secs} seconds</div>
  </div>
</body>
</html>"#
        );

        (
            StatusCode::TOO_MANY_REQUESTS,
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::RETRY_AFTER, &retry_after_secs.to_string()),
                (
                    header::HeaderName::from_static("ratelimit-limit"),
                    &limit.to_string(),
                ),
                (header::HeaderName::from_static("ratelimit-remaining"), "0"),
            ],
            Html(html_body),
        )
            .into_response()
    }
}

/// Extract the client IP address from the request, respecting `trust_proxy` and `trusted_proxies`.
pub fn extract_client_ip(req: &axum::extract::Request, config: &RateLimitConfig) -> String {
    let peer_ip = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|ci| ci.0.ip().to_string());

    let can_trust_headers = config.trust_proxy
        && if config.trusted_proxies.is_empty() {
            // In production, trusting forwarded headers without an explicit proxy allowlist
            // would allow any client to spoof X-Forwarded-For and bypass rate limits.
            !crate::session::is_production_mode()
        } else {
            peer_ip
                .as_deref()
                .is_some_and(|ip| config.trusted_proxies.iter().any(|p| p == ip))
        };

    if can_trust_headers {
        if let Some(xff) = req
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
        {
            // When trusted_proxies is specified, walk right-to-left to find the first untrusted client IP
            let extracted = if !config.trusted_proxies.is_empty() {
                xff.split(',')
                    .rev()
                    .map(str::trim)
                    .find(|ip| !ip.is_empty() && !config.trusted_proxies.iter().any(|p| p == ip))
                    .or_else(|| xff.split(',').next().map(str::trim))
            } else {
                xff.split(',').next().map(str::trim)
            };
            if let Some(ip) = extracted.filter(|s| !s.is_empty()) {
                return ip.to_string();
            }
        }
        if let Some(real_ip) = req
            .headers()
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return real_ip.to_string();
        }
    }

    peer_ip.unwrap_or_else(|| "127.0.0.1".to_string())
}

/// Axum middleware that enforces rate limits using a shared [`RateLimiter`] from request extensions.
pub async fn rate_limit_middleware(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let limiter = req.extensions().get::<RateLimiter>().cloned();

    let Some(limiter) = limiter else {
        return next.run(req).await;
    };

    let client_id = extract_client_ip(&req, &limiter.config);

    let path = req.uri().path().to_string();

    match limiter.check(&client_id, &path) {
        RateLimitStatus::Allowed {
            limit,
            remaining,
            reset_secs,
        } => {
            let mut response = next.run(req).await;
            let headers = response.headers_mut();
            if let Ok(val) = limit.to_string().parse() {
                headers.insert(header::HeaderName::from_static("ratelimit-limit"), val);
            }
            if let Ok(val) = remaining.to_string().parse() {
                headers.insert(header::HeaderName::from_static("ratelimit-remaining"), val);
            }
            if let Ok(val) = reset_secs.to_string().parse() {
                headers.insert(header::HeaderName::from_static("ratelimit-reset"), val);
            }
            response
        }
        RateLimitStatus::Exceeded {
            limit,
            retry_after_secs,
        } => {
            let wants_json = req
                .headers()
                .get(header::ACCEPT)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|a| {
                    a.to_ascii_lowercase().contains("application/json")
                        && !a.to_ascii_lowercase().contains("text/html")
                })
                || req
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|c| c.to_ascii_lowercase().contains("application/json"));
            limiter.response_429_negotiated(retry_after_secs, limit, wants_json)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rate_limiter_allows_and_exceeds() {
        let config = RateLimitConfig::new()
            .limit_per_window(2)
            .window_duration(Duration::from_secs(5));
        let limiter = RateLimiter::new(config);

        // 1st request -> OK
        let res1 = limiter.check("127.0.0.1", "/api/test");
        assert!(matches!(
            res1,
            RateLimitStatus::Allowed { remaining: 1, .. }
        ));

        // 2nd request -> OK
        let res2 = limiter.check("127.0.0.1", "/api/test");
        assert!(matches!(
            res2,
            RateLimitStatus::Allowed { remaining: 0, .. }
        ));

        // 3rd request -> Exceeded!
        let res3 = limiter.check("127.0.0.1", "/api/test");
        assert!(matches!(res3, RateLimitStatus::Exceeded { .. }));
    }

    #[test]
    fn test_path_specific_limits() {
        let config = RateLimitConfig::new()
            .limit_per_window(10)
            .path_limit("/auth/login", 1);
        let limiter = RateLimiter::new(config);

        // First login -> OK
        assert!(matches!(
            limiter.check("1.2.3.4", "/auth/login"),
            RateLimitStatus::Allowed { .. }
        ));
        // Second login -> Exceeded
        assert!(matches!(
            limiter.check("1.2.3.4", "/auth/login"),
            RateLimitStatus::Exceeded { .. }
        ));

        // Other path still allowed
        assert!(matches!(
            limiter.check("1.2.3.4", "/other"),
            RateLimitStatus::Allowed { .. }
        ));
    }

    #[test]
    fn test_rate_limiter_trailing_slash_normalization() {
        let config = RateLimitConfig::new()
            .limit_per_window(10)
            .path_limit("/auth/login", 1);
        let limiter = RateLimiter::new(config);

        // Path /auth/login/ must match the configured limit for /auth/login
        assert!(matches!(
            limiter.check("5.6.7.8", "/auth/login/"),
            RateLimitStatus::Allowed { .. }
        ));
        assert!(matches!(
            limiter.check("5.6.7.8", "/auth/login/"),
            RateLimitStatus::Exceeded { .. }
        ));
    }

    #[test]
    fn test_extract_client_ip_connect_info_and_trusted_proxies() {
        use axum::{body::Body, extract::ConnectInfo, http::Request};
        use std::net::SocketAddr;

        let peer_direct: SocketAddr = "203.0.113.42:54321".parse().unwrap();
        let peer_proxy: SocketAddr = "10.0.0.1:8080".parse().unwrap();

        // 1. Default (trust_proxy = false): uses ConnectInfo peer IP and ignores spoofed X-Forwarded-For
        let cfg_default = RateLimitConfig::new();
        let req1 = Request::builder()
            .uri("/login")
            .header("x-forwarded-for", "1.1.1.1")
            .extension(ConnectInfo(peer_direct))
            .body(Body::empty())
            .unwrap();
        assert_eq!(extract_client_ip(&req1, &cfg_default), "203.0.113.42");

        // 2. With trusted_proxies(["10.0.0.1"]): direct attacker not in trusted_proxies cannot spoof XFF
        let cfg_trusted = RateLimitConfig::new().trusted_proxies(["10.0.0.1"]);
        assert_eq!(extract_client_ip(&req1, &cfg_trusted), "203.0.113.42");

        // 3. Request coming from trusted proxy 10.0.0.1 extracts real client IP from XFF
        let req2 = Request::builder()
            .uri("/login")
            .header("x-forwarded-for", "198.51.100.77, 10.0.0.1")
            .extension(ConnectInfo(peer_proxy))
            .body(Body::empty())
            .unwrap();
        assert_eq!(extract_client_ip(&req2, &cfg_trusted), "198.51.100.77");
    }

    #[test]
    fn test_gcra_rate_limiter_burst_and_enforcement() {
        let cfg = RateLimitConfig::new()
            .limit_per_window(3)
            .window_duration(Duration::from_secs(60))
            .path_limit("/login", 2);
        let limiter = GcraRateLimiter::new(cfg);

        assert!(matches!(
            limiter.check("10.0.0.2", "/login"),
            RateLimitStatus::Allowed { remaining: 1, .. }
        ));
        assert!(matches!(
            limiter.check("10.0.0.2", "/login"),
            RateLimitStatus::Allowed { remaining: 0, .. }
        ));
        assert!(matches!(
            limiter.check("10.0.0.2", "/login"),
            RateLimitStatus::Exceeded { limit: 2, .. }
        ));
        // Unrelated route has its own bucket
        assert!(matches!(
            limiter.check("10.0.0.2", "/home"),
            RateLimitStatus::Allowed { limit: 3, .. }
        ));
    }
}
