//! Pure-Rust asynchronous Redis RESP2 client and distributed infrastructure helpers.
//!
//! Zero extra external crates required (built directly on `tokio::net::TcpStream`
//! and `zeroize`). Supports:
//! - [`RedisClient`]: RESP2 protocol client (`PING`, `GET`, `SET EX`, `SET NX PX`,
//!   `DEL`, `EXISTS`, `INCR`, `EXPIRE`, `SADD`, `SMEMBERS`, `PUBLISH`, `EVAL`)
//!   with connection timeouts, automatic single reconnect, and bounded frame decoding.
//! - [`RedisCacheAdapter`]: Multi-node tagged SSR/fragment cache.
//! - [`RedisRevocationList`]: Shared session/token revocation across server nodes.
//! - [`RedisDistributedLock`]: Lease lock with atomic token-checked Lua release.
//! - [`RedisRateLimiter`]: Atomic sliding-window/fixed-window rate limiter via Lua.
//!
//! For native TLS (`rediss://`), enable the `redis-tls` Cargo feature (uses
//! `tokio-rustls` + `rustls` + `webpki-roots`), or terminate TLS in a local
//! sidecar or reverse proxy (e.g. stunnel/Envoy).

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf,
    ReadHalf, WriteHalf,
};
use tokio::net::TcpStream;
use tokio::sync::Mutex;

use crate::rate_limit::RateLimitStatus;

/// Maximum allowed RESP2 bulk string payload size (16 MiB).
pub const MAX_RESP_BULK_BYTES: usize = 16 * 1024 * 1024;
/// Maximum allowed RESP2 array length.
pub const MAX_RESP_ARRAY_LEN: usize = 16_384;
/// Maximum RESP2 nesting depth to prevent stack exhaustion on hostile frames.
const MAX_RESP_DEPTH: usize = 8;

/// Connection settings for [`RedisClient`].
///
/// The password buffer is wiped from memory on drop via `zeroize`.
#[derive(Clone)]
pub struct RedisConfig {
    pub host: String,
    pub port: u16,
    pub password: Option<String>,
    pub db: u8,
    pub timeout: Duration,
    /// Enable TLS (`rediss://`, requires feature `redis-tls`).
    pub tls: bool,
}

impl std::fmt::Debug for RedisConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedisConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("db", &self.db)
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl Drop for RedisConfig {
    fn drop(&mut self) {
        if let Some(ref mut pw) = self.password {
            zeroize::Zeroize::zeroize(pw);
        }
    }
}

impl Default for RedisConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 6379,
            password: None,
            db: 0,
            timeout: Duration::from_secs(5),
            tls: false,
        }
    }
}

impl RedisConfig {
    /// Parse a `redis://[:password@]host[:port][/db]` or `rediss://...` URL.
    ///
    /// Native TLS (`rediss://`) requires the `redis-tls` Cargo feature.
    pub fn parse_url(url: &str) -> Result<Self, String> {
        let (tls, rest) = if let Some(stripped) = url.strip_prefix("redis://") {
            (false, stripped)
        } else if let Some(stripped) = url.strip_prefix("rediss://") {
            #[cfg(not(feature = "redis-tls"))]
            {
                let _ = stripped;
                return Err(
                    "rediss:// TLS URLs require enabling the `redis-tls` Cargo feature (or terminating TLS via a proxy/sidecar)"
                        .to_string(),
                );
            }
            #[cfg(feature = "redis-tls")]
            {
                (true, stripped)
            }
        } else {
            return Err("Redis URL must start with redis:// or rediss://".to_string());
        };

        let (authority, db_part) = match rest.split_once('/') {
            Some((a, d)) => (a, Some(d)),
            None => (rest, None),
        };

        let (auth, host_port) = match authority.rsplit_once('@') {
            Some((a, hp)) => (Some(a), hp),
            None => (None, authority),
        };

        let password = auth.and_then(|a| {
            let raw = match a.split_once(':') {
                Some((_, p)) => p,
                None => a,
            };
            if raw.is_empty() {
                None
            } else {
                Some(raw.to_string())
            }
        });

        let (host, port) = if host_port.starts_with('[') {
            // IPv6 literal: [::1]:6379
            let end = host_port
                .find(']')
                .ok_or_else(|| "Malformed IPv6 host in Redis URL".to_string())?;
            let h = host_port[1..end].to_string();
            let after = &host_port[end + 1..];
            let p = if let Some(port_str) = after.strip_prefix(':') {
                port_str
                    .parse::<u16>()
                    .map_err(|_| "Invalid port in Redis URL".to_string())?
            } else if after.is_empty() {
                6379
            } else {
                return Err("Malformed port after IPv6 literal in Redis URL".to_string());
            };
            (h, p)
        } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
            let p = p_str
                .parse::<u16>()
                .map_err(|_| "Invalid port in Redis URL".to_string())?;
            (h.to_string(), p)
        } else {
            (host_port.to_string(), 6379)
        };

        if host.is_empty() {
            return Err("Redis host cannot be empty".to_string());
        }

        let db = match db_part {
            Some(d) if !d.is_empty() => d
                .parse::<u8>()
                .map_err(|_| "Invalid Redis database index".to_string())?,
            _ => 0,
        };

        Ok(Self {
            host,
            port,
            password,
            db,
            timeout: Duration::from_secs(5),
            tls,
        })
    }

    /// Override per-command and connect timeout.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout.max(Duration::from_millis(50));
        self
    }
}

/// Decoded RESP2 protocol value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RespValue {
    SimpleString(String),
    Error(String),
    Integer(i64),
    BulkString(Option<Vec<u8>>),
    Array(Option<Vec<RespValue>>),
}

impl RespValue {
    /// Convert a `BulkString` or `SimpleString` to UTF-8 text if present.
    pub fn as_string(&self) -> Option<String> {
        match self {
            Self::SimpleString(s) => Some(s.clone()),
            Self::BulkString(Some(bytes)) => String::from_utf8(bytes.clone()).ok(),
            _ => None,
        }
    }

    /// Convert an `Integer` response into `i64`.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Integer(n) => Some(*n),
            _ => None,
        }
    }
}

/// Encode a Redis command as a RESP2 array of bulk strings.
#[must_use]
pub fn encode_resp_command(args: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(args.iter().map(|a| a.len() + 12).sum::<usize>() + 16);
    out.extend_from_slice(format!("*{}\r\n", args.len()).as_bytes());
    for arg in args {
        out.extend_from_slice(format!("${}\r\n", arg.len()).as_bytes());
        out.extend_from_slice(arg);
        out.extend_from_slice(b"\r\n");
    }
    out
}

async fn read_crlf_line<R: AsyncBufReadExt + Unpin>(reader: &mut R) -> Result<String, String> {
    let mut line = String::new();
    let n = reader
        .read_line(&mut line)
        .await
        .map_err(|e| format!("Redis read error: {e}"))?;
    if n == 0 {
        return Err("Redis connection closed by peer".to_string());
    }
    if line.len() > 65_536 {
        return Err("RESP2 header line exceeds limit".to_string());
    }
    Ok(line.trim_end_matches(&['\r', '\n'][..]).to_string())
}

/// Decode a single RESP2 value with strict size and recursion caps.
pub async fn read_resp_value<R: AsyncBufReadExt + Unpin + Send>(
    reader: &mut R,
) -> Result<RespValue, String> {
    read_resp_value_inner(reader, 0).await
}

fn read_resp_value_inner<'a, R: AsyncBufReadExt + Unpin + Send>(
    reader: &'a mut R,
    depth: usize,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<RespValue, String>> + Send + 'a>> {
    Box::pin(async move {
        if depth > MAX_RESP_DEPTH {
            return Err("RESP2 array nesting exceeds limit".to_string());
        }
        let line = read_crlf_line(reader).await?;
        let mut chars = line.chars();
        let prefix = chars
            .next()
            .ok_or_else(|| "Empty RESP2 response line".to_string())?;
        let payload = &line[prefix.len_utf8()..];

        match prefix {
            '+' => Ok(RespValue::SimpleString(payload.to_string())),
            '-' => Ok(RespValue::Error(payload.to_string())),
            ':' => payload
                .parse::<i64>()
                .map(RespValue::Integer)
                .map_err(|_| "Invalid RESP2 integer".to_string()),
            '$' => {
                let len = payload
                    .parse::<i64>()
                    .map_err(|_| "Invalid RESP2 bulk length".to_string())?;
                if len < 0 {
                    return Ok(RespValue::BulkString(None));
                }
                let len_usize = len as usize;
                if len_usize > MAX_RESP_BULK_BYTES {
                    return Err("RESP2 bulk string exceeds 16 MiB cap".to_string());
                }
                let mut buf = vec![0u8; len_usize];
                reader
                    .read_exact(&mut buf)
                    .await
                    .map_err(|e| format!("Redis bulk read error: {e}"))?;
                let mut crlf = [0u8; 2];
                reader
                    .read_exact(&mut crlf)
                    .await
                    .map_err(|e| format!("Redis CRLF read error: {e}"))?;
                if crlf != *b"\r\n" {
                    return Err("Missing CRLF terminator after RESP2 bulk string".to_string());
                }
                Ok(RespValue::BulkString(Some(buf)))
            }
            '*' => {
                let len = payload
                    .parse::<i64>()
                    .map_err(|_| "Invalid RESP2 array length".to_string())?;
                if len < 0 {
                    return Ok(RespValue::Array(None));
                }
                let count = len as usize;
                if count > MAX_RESP_ARRAY_LEN {
                    return Err("RESP2 array exceeds length cap".to_string());
                }
                let mut items = Vec::with_capacity(count.min(256));
                for _ in 0..count {
                    items.push(read_resp_value_inner(reader, depth + 1).await?);
                }
                Ok(RespValue::Array(Some(items)))
            }
            other => Err(format!("Unknown RESP2 type prefix '{other}'")),
        }
    })
}

enum RedisStream {
    Tcp(TcpStream),
    #[cfg(feature = "redis-tls")]
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
}

impl AsyncRead for RedisStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_read(cx, buf),
            #[cfg(feature = "redis-tls")]
            Self::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for RedisStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_write(cx, buf),
            #[cfg(feature = "redis-tls")]
            Self::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_flush(cx),
            #[cfg(feature = "redis-tls")]
            Self::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Tcp(s) => Pin::new(s).poll_shutdown(cx),
            #[cfg(feature = "redis-tls")]
            Self::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

struct RedisConn {
    reader: BufReader<ReadHalf<RedisStream>>,
    writer: WriteHalf<RedisStream>,
}

impl RedisConn {
    async fn send_command(&mut self, args: &[&[u8]]) -> Result<RespValue, String> {
        let encoded = encode_resp_command(args);
        self.writer
            .write_all(&encoded)
            .await
            .map_err(|e| format!("Redis write error: {e}"))?;
        self.writer
            .flush()
            .await
            .map_err(|e| format!("Redis flush error: {e}"))?;
        read_resp_value(&mut self.reader).await
    }
}

/// Shareable asynchronous Redis RESP2 client with automatic reconnect on broken pipe.
#[derive(Clone)]
pub struct RedisClient {
    config: Arc<RedisConfig>,
    conn: Arc<Mutex<Option<RedisConn>>>,
}

impl std::fmt::Debug for RedisClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedisClient")
            .field("config", &self.config)
            .finish()
    }
}

impl RedisClient {
    /// Parse `url` and open an authenticated TCP connection to Redis.
    pub async fn connect(url: &str) -> Result<Self, String> {
        let cfg = RedisConfig::parse_url(url)?;
        Self::from_config(cfg).await
    }

    /// Connect using an explicit [`RedisConfig`].
    pub async fn from_config(config: RedisConfig) -> Result<Self, String> {
        let client = Self {
            config: Arc::new(config),
            conn: Arc::new(Mutex::new(None)),
        };
        client.ensure_connected().await?;
        Ok(client)
    }

    /// Create a lazy client without connecting until the first command executes.
    #[must_use]
    pub fn lazy(config: RedisConfig) -> Self {
        Self {
            config: Arc::new(config),
            conn: Arc::new(Mutex::new(None)),
        }
    }

    async fn open_conn(&self) -> Result<RedisConn, String> {
        let addr = format!("{}:{}", self.config.host, self.config.port);
        let stream = tokio::time::timeout(self.config.timeout, TcpStream::connect(&addr))
            .await
            .map_err(|_| format!("Timed out connecting to Redis at {addr}"))?
            .map_err(|e| format!("Failed to connect to Redis at {addr}: {e}"))?;
        let _ = stream.set_nodelay(true);
        let transport = if self.config.tls {
            #[cfg(feature = "redis-tls")]
            {
                let mut root_store = rustls::RootCertStore::empty();
                root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
                #[allow(deprecated)]
                let provider = Arc::new(rustls::crypto::ring::default_provider());
                let tls_cfg = rustls::ClientConfig::builder_with_provider(provider)
                    .with_safe_default_protocol_versions()
                    .map_err(|e| format!("Failed to build Redis TLS config: {e}"))?
                    .with_root_certificates(root_store)
                    .with_no_client_auth();
                let connector = tokio_rustls::TlsConnector::from(Arc::new(tls_cfg));
                let server_name = rustls_pki_types::ServerName::try_from(self.config.host.clone())
                    .map_err(|e| format!("Invalid Redis TLS server name: {e}"))?;
                let tls_stream = tokio::time::timeout(
                    self.config.timeout,
                    connector.connect(server_name, stream),
                )
                .await
                .map_err(|_| "Redis TLS handshake timed out".to_string())?
                .map_err(|e| format!("Redis TLS handshake failed: {e}"))?;
                RedisStream::Tls(Box::new(tls_stream))
            }
            #[cfg(not(feature = "redis-tls"))]
            {
                return Err(
                    "RedisConfig::tls = true requires enabling the `redis-tls` Cargo feature"
                        .to_string(),
                );
            }
        } else {
            RedisStream::Tcp(stream)
        };
        let (read_half, write_half) = tokio::io::split(transport);
        let mut conn = RedisConn {
            reader: BufReader::new(read_half),
            writer: write_half,
        };

        if let Some(ref pw) = self.config.password {
            if let RespValue::Error(e) = tokio::time::timeout(
                self.config.timeout,
                conn.send_command(&[b"AUTH", pw.as_bytes()]),
            )
            .await
            .map_err(|_| "Redis AUTH timed out".to_string())??
            {
                return Err(format!("Redis AUTH failed: {e}"));
            }
        }
        if self.config.db != 0 {
            let db_str = self.config.db.to_string();
            if let RespValue::Error(e) = tokio::time::timeout(
                self.config.timeout,
                conn.send_command(&[b"SELECT", db_str.as_bytes()]),
            )
            .await
            .map_err(|_| "Redis SELECT timed out".to_string())??
            {
                return Err(format!("Redis SELECT failed: {e}"));
            }
        }
        Ok(conn)
    }

    async fn ensure_connected(&self) -> Result<(), String> {
        let mut guard = self.conn.lock().await;
        if guard.is_none() {
            *guard = Some(self.open_conn().await?);
        }
        Ok(())
    }

    /// Execute an arbitrary RESP2 command, retrying once if the cached socket died.
    pub async fn command(&self, args: &[&[u8]]) -> Result<RespValue, String> {
        let mut guard = self.conn.lock().await;
        for attempt in 0..2 {
            if guard.is_none() {
                *guard = Some(self.open_conn().await?);
            }
            if let Some(conn) = guard.as_mut() {
                let res = tokio::time::timeout(self.config.timeout, conn.send_command(args))
                    .await
                    .map_err(|_| "Redis command timed out".to_string());
                match res {
                    Ok(Ok(RespValue::Error(err))) => {
                        return Err(format!("Redis error: {err}"));
                    }
                    Ok(Ok(val)) => return Ok(val),
                    Ok(Err(e)) | Err(e) => {
                        *guard = None;
                        if attempt == 1 {
                            return Err(e);
                        }
                    }
                }
            }
        }
        Err("Redis command failed after reconnect".to_string())
    }

    pub async fn ping(&self) -> Result<String, String> {
        self.command(&[b"PING"])
            .await?
            .as_string()
            .ok_or_else(|| "Unexpected PING response".to_string())
    }

    pub async fn get(&self, key: &str) -> Result<Option<String>, String> {
        match self.command(&[b"GET", key.as_bytes()]).await? {
            RespValue::BulkString(Some(bytes)) => {
                Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
            }
            RespValue::BulkString(None) => Ok(None),
            other => Err(format!("Unexpected GET response: {other:?}")),
        }
    }

    pub async fn set_ex(&self, key: &str, value: &str, ttl_secs: u64) -> Result<(), String> {
        if ttl_secs == 0 {
            self.command(&[b"SET", key.as_bytes(), value.as_bytes()])
                .await?;
        } else {
            let ttl = ttl_secs.to_string();
            self.command(&[
                b"SET",
                key.as_bytes(),
                value.as_bytes(),
                b"EX",
                ttl.as_bytes(),
            ])
            .await?;
        }
        Ok(())
    }

    /// Atomically set `key` if it does not exist, expiring in `ttl_ms` milliseconds.
    pub async fn set_nx_px(&self, key: &str, value: &str, ttl_ms: u64) -> Result<bool, String> {
        let ttl = ttl_ms.max(1).to_string();
        match self
            .command(&[
                b"SET",
                key.as_bytes(),
                value.as_bytes(),
                b"NX",
                b"PX",
                ttl.as_bytes(),
            ])
            .await?
        {
            RespValue::SimpleString(s) => Ok(s == "OK"),
            RespValue::BulkString(None) => Ok(false),
            _ => Ok(false),
        }
    }

    pub async fn del(&self, keys: &[&str]) -> Result<u64, String> {
        if keys.is_empty() {
            return Ok(0);
        }
        let mut args: Vec<&[u8]> = Vec::with_capacity(keys.len() + 1);
        args.push(b"DEL");
        for k in keys {
            args.push(k.as_bytes());
        }
        Ok(self.command(&args).await?.as_i64().unwrap_or(0).max(0) as u64)
    }

    pub async fn exists(&self, key: &str) -> Result<bool, String> {
        Ok(self
            .command(&[b"EXISTS", key.as_bytes()])
            .await?
            .as_i64()
            .unwrap_or(0)
            > 0)
    }

    pub async fn incr(&self, key: &str) -> Result<i64, String> {
        self.command(&[b"INCR", key.as_bytes()])
            .await?
            .as_i64()
            .ok_or_else(|| "Unexpected INCR response".to_string())
    }

    pub async fn expire(&self, key: &str, ttl_secs: u64) -> Result<bool, String> {
        let ttl = ttl_secs.to_string();
        Ok(self
            .command(&[b"EXPIRE", key.as_bytes(), ttl.as_bytes()])
            .await?
            .as_i64()
            .unwrap_or(0)
            > 0)
    }

    pub async fn sadd(&self, set_key: &str, member: &str) -> Result<u64, String> {
        Ok(self
            .command(&[b"SADD", set_key.as_bytes(), member.as_bytes()])
            .await?
            .as_i64()
            .unwrap_or(0)
            .max(0) as u64)
    }

    pub async fn smembers(&self, set_key: &str) -> Result<Vec<String>, String> {
        match self.command(&[b"SMEMBERS", set_key.as_bytes()]).await? {
            RespValue::Array(Some(items)) => {
                Ok(items.into_iter().filter_map(|v| v.as_string()).collect())
            }
            RespValue::Array(None) => Ok(Vec::new()),
            other => Err(format!("Unexpected SMEMBERS response: {other:?}")),
        }
    }

    pub async fn publish(&self, channel: &str, message: &str) -> Result<u64, String> {
        Ok(self
            .command(&[b"PUBLISH", channel.as_bytes(), message.as_bytes()])
            .await?
            .as_i64()
            .unwrap_or(0)
            .max(0) as u64)
    }

    pub async fn eval(
        &self,
        script: &str,
        keys: &[&str],
        args: &[&str],
    ) -> Result<RespValue, String> {
        let nkeys = keys.len().to_string();
        let mut cmd: Vec<&[u8]> = Vec::with_capacity(3 + keys.len() + args.len());
        cmd.push(b"EVAL");
        cmd.push(script.as_bytes());
        cmd.push(nkeys.as_bytes());
        for k in keys {
            cmd.push(k.as_bytes());
        }
        for a in args {
            cmd.push(a.as_bytes());
        }
        self.command(&cmd).await
    }
}

/// Async multi-node tagged cache backed by Redis (`SETEX` + tag `SET` index).
///
/// Exposed as explicit `async` methods rather than implementing the sync
/// `CacheAdapter` trait to avoid calling `block_on` inside a Tokio runtime.
#[derive(Clone, Debug)]
pub struct RedisCacheAdapter {
    client: RedisClient,
    namespace: String,
}

impl RedisCacheAdapter {
    #[must_use]
    pub fn new(client: RedisClient, namespace: impl Into<String>) -> Self {
        Self {
            client,
            namespace: namespace.into(),
        }
    }

    fn key(&self, raw: &str) -> String {
        format!("{}:cache:{raw}", self.namespace)
    }

    fn tag_key(&self, tag: &str) -> String {
        format!("{}:tag:{tag}", self.namespace)
    }

    pub async fn get_async(&self, key: &str) -> Result<Option<String>, String> {
        self.client.get(&self.key(key)).await
    }

    pub async fn set_async(
        &self,
        key: &str,
        value: &str,
        ttl_secs: u64,
        tags: &[&str],
    ) -> Result<(), String> {
        let full_key = self.key(key);
        self.client.set_ex(&full_key, value, ttl_secs).await?;
        for tag in tags {
            let tkey = self.tag_key(tag);
            self.client.sadd(&tkey, &full_key).await?;
            if ttl_secs > 0 {
                let _ = self.client.expire(&tkey, ttl_secs.max(60)).await;
            }
        }
        Ok(())
    }

    pub async fn invalidate_key_async(&self, key: &str) -> Result<bool, String> {
        Ok(self.client.del(&[&self.key(key)]).await? > 0)
    }

    pub async fn invalidate_tag_async(&self, tag: &str) -> Result<usize, String> {
        let tkey = self.tag_key(tag);
        let members = self.client.smembers(&tkey).await?;
        let count = members.len();
        if !members.is_empty() {
            let refs: Vec<&str> = members.iter().map(String::as_str).collect();
            self.client.del(&refs).await?;
        }
        self.client.del(&[&tkey]).await?;
        Ok(count)
    }
}

/// Shared session/token revocation list backed by Redis keys with automatic TTL expiration.
#[derive(Clone, Debug)]
pub struct RedisRevocationList {
    client: RedisClient,
    namespace: String,
}

impl RedisRevocationList {
    #[must_use]
    pub fn new(client: RedisClient, namespace: impl Into<String>) -> Self {
        Self {
            client,
            namespace: namespace.into(),
        }
    }

    fn key(&self, id: &str) -> String {
        format!("{}:revoked:{id}", self.namespace)
    }

    pub async fn revoke(&self, id: &str, ttl_secs: u64) -> Result<(), String> {
        self.client.set_ex(&self.key(id), "1", ttl_secs).await
    }

    pub async fn is_revoked(&self, id: &str) -> Result<bool, String> {
        self.client.exists(&self.key(id)).await
    }

    pub async fn unrevoke(&self, id: &str) -> Result<bool, String> {
        Ok(self.client.del(&[&self.key(id)]).await? > 0)
    }
}

/// Distributed mutual-exclusion lock using `SET NX PX` and atomic Lua token release.
#[derive(Clone, Debug)]
pub struct RedisDistributedLock {
    client: RedisClient,
    namespace: String,
}

impl RedisDistributedLock {
    const RELEASE_LUA: &'static str =
        "if redis.call('GET', KEYS[1]) == ARGV[1] then return redis.call('DEL', KEYS[1]) else return 0 end";

    #[must_use]
    pub fn new(client: RedisClient, namespace: impl Into<String>) -> Self {
        Self {
            client,
            namespace: namespace.into(),
        }
    }

    fn key(&self, resource: &str) -> String {
        format!("{}:lock:{resource}", self.namespace)
    }

    pub async fn try_acquire(
        &self,
        resource: &str,
        owner_token: &str,
        ttl_ms: u64,
    ) -> Result<bool, String> {
        self.client
            .set_nx_px(&self.key(resource), owner_token, ttl_ms)
            .await
    }

    pub async fn release(&self, resource: &str, owner_token: &str) -> Result<bool, String> {
        let key = self.key(resource);
        Ok(self
            .client
            .eval(Self::RELEASE_LUA, &[&key], &[owner_token])
            .await?
            .as_i64()
            .unwrap_or(0)
            > 0)
    }
}

/// Multi-node atomic rate limiter backed by Redis Lua scripting.
#[derive(Clone, Debug)]
pub struct RedisRateLimiter {
    client: RedisClient,
    namespace: String,
}

impl RedisRateLimiter {
    const CHECK_LUA: &'static str = "\
local current = redis.call('INCR', KEYS[1])
if current == 1 then
  redis.call('PEXPIRE', KEYS[1], ARGV[1])
end
local pttl = redis.call('PTTL', KEYS[1])
if pttl < 0 then
  pttl = tonumber(ARGV[1])
  redis.call('PEXPIRE', KEYS[1], pttl)
end
return {current, pttl}";

    #[must_use]
    pub fn new(client: RedisClient, namespace: impl Into<String>) -> Self {
        Self {
            client,
            namespace: namespace.into(),
        }
    }

    /// Increment the counter for `bucket_key` and return a [`RateLimitStatus`].
    pub async fn check(
        &self,
        bucket_key: &str,
        limit: u32,
        window: Duration,
    ) -> Result<RateLimitStatus, String> {
        let limit = limit.max(1);
        let key = format!("{}:rl:{bucket_key}", self.namespace);
        let window_ms = window.as_millis().max(1000).to_string();
        match self
            .client
            .eval(Self::CHECK_LUA, &[&key], &[&window_ms])
            .await?
        {
            RespValue::Array(Some(items)) if items.len() == 2 => {
                let count = items[0].as_i64().unwrap_or(0).max(0) as u64;
                let pttl_ms = items[1].as_i64().unwrap_or(0).max(0) as u64;
                let secs = pttl_ms.div_ceil(1000).max(1);
                if count > u64::from(limit) {
                    Ok(RateLimitStatus::Exceeded {
                        limit,
                        retry_after_secs: secs,
                    })
                } else {
                    Ok(RateLimitStatus::Allowed {
                        limit,
                        remaining: limit.saturating_sub(count as u32),
                        reset_secs: secs,
                    })
                }
            }
            other => Err(format!(
                "Unexpected Redis rate-limit Lua response: {other:?}"
            )),
        }
    }
}

/// Multi-connection asynchronous Redis pool using a bounded semaphore so
/// concurrent HTTP requests never serialize on a single mutex.
///
/// Implements [`crate::async_adapters::AsyncCacheAdapter`] and
/// [`crate::async_adapters::AsyncLockBackend`].
#[derive(Clone)]
pub struct RedisPool {
    config: Arc<RedisConfig>,
    idle: Arc<Mutex<Vec<RedisConn>>>,
    permits: Arc<tokio::sync::Semaphore>,
    max_size: usize,
    use_resp3: bool,
}

impl std::fmt::Debug for RedisPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedisPool")
            .field("config", &self.config)
            .field("max_size", &self.max_size)
            .field("use_resp3", &self.use_resp3)
            .finish()
    }
}

impl RedisPool {
    /// Create a lazy pool of up to `max_size` concurrent Redis connections.
    #[must_use]
    pub fn new(config: RedisConfig, max_size: usize) -> Self {
        let cap = max_size.max(1);
        Self {
            config: Arc::new(config),
            idle: Arc::new(Mutex::new(Vec::new())),
            permits: Arc::new(tokio::sync::Semaphore::new(cap)),
            max_size: cap,
            use_resp3: false,
        }
    }

    /// Enable RESP3 protocol negotiation via `HELLO 3` on newly opened connections.
    #[must_use]
    pub fn with_resp3(mut self, enabled: bool) -> Self {
        self.use_resp3 = enabled;
        self
    }

    /// Build a pool from a `redis://` URL.
    pub fn from_url(url: &str, max_size: usize) -> Result<Self, String> {
        Ok(Self::new(RedisConfig::parse_url(url)?, max_size))
    }

    async fn open_one(&self) -> Result<RedisConn, String> {
        let helper = RedisClient {
            config: self.config.clone(),
            conn: Arc::new(Mutex::new(None)),
        };
        let mut conn = helper.open_conn().await?;
        if self.use_resp3 {
            // Best-effort RESP3 negotiation; fallback silently on older Redis < 6 servers.
            let _ = tokio::time::timeout(self.config.timeout, conn.send_command(&[b"HELLO", b"3"]))
                .await;
        }
        Ok(conn)
    }

    /// Execute any Redis command on a pooled connection with automatic single reconnect.
    pub async fn command(&self, args: &[&[u8]]) -> Result<RespValue, String> {
        let _permit = self
            .permits
            .acquire()
            .await
            .map_err(|_| "RedisPool closed".to_string())?;
        let mut conn_opt = self.idle.lock().await.pop();
        for attempt in 0..2 {
            let mut conn = match conn_opt.take() {
                Some(c) => c,
                None => self.open_one().await?,
            };
            let res = tokio::time::timeout(self.config.timeout, conn.send_command(args))
                .await
                .map_err(|_| "Redis command timed out".to_string());
            match res {
                Ok(Ok(RespValue::Error(err))) => {
                    self.idle.lock().await.push(conn);
                    return Err(format!("Redis error: {err}"));
                }
                Ok(Ok(val)) => {
                    let mut idle = self.idle.lock().await;
                    if idle.len() < self.max_size {
                        idle.push(conn);
                    }
                    return Ok(val);
                }
                Ok(Err(e)) | Err(e) => {
                    if attempt == 1 {
                        return Err(e);
                    }
                }
            }
        }
        Err("RedisPool command failed after reconnect".to_string())
    }

    /// Subscribe to one or more Pub/Sub channels on a dedicated TCP connection.
    pub async fn subscribe(&self, channels: &[&str]) -> Result<RedisPubSub, String> {
        let mut conn = self.open_one().await?;
        let mut cmd: Vec<&[u8]> = Vec::with_capacity(channels.len() + 1);
        cmd.push(b"SUBSCRIBE");
        for ch in channels {
            cmd.push(ch.as_bytes());
        }
        let encoded = encode_resp_command(&cmd);
        conn.writer
            .write_all(&encoded)
            .await
            .map_err(|e| format!("Redis SUBSCRIBE write error: {e}"))?;
        conn.writer
            .flush()
            .await
            .map_err(|e| format!("Redis SUBSCRIBE flush error: {e}"))?;
        Ok(RedisPubSub { conn })
    }
}

/// Active dedicated Redis Pub/Sub subscriber stream.
pub struct RedisPubSub {
    conn: RedisConn,
}

impl RedisPubSub {
    /// Wait for the next `(channel, payload)` published message.
    pub async fn next_message(&mut self) -> Result<(String, String), String> {
        loop {
            match read_resp_value(&mut self.conn.reader).await? {
                RespValue::Array(Some(items)) if items.len() >= 3 => {
                    let kind = items[0].as_string().unwrap_or_default();
                    if kind == "message" {
                        let ch = items[1].as_string().unwrap_or_default();
                        let payload = items[2].as_string().unwrap_or_default();
                        return Ok((ch, payload));
                    }
                }
                _ => {}
            }
        }
    }
}

impl crate::async_adapters::AsyncCacheAdapter for RedisPool {
    fn get<'a>(
        &'a self,
        key: &'a str,
    ) -> crate::async_adapters::BoxAsync<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            match self.command(&[b"GET", key.as_bytes()]).await? {
                RespValue::BulkString(Some(bytes)) => {
                    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
                }
                RespValue::BulkString(None) => Ok(None),
                other => Err(format!("Unexpected GET response: {other:?}")),
            }
        })
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: &'a str,
        ttl: Duration,
        tags: &'a [&'a str],
    ) -> crate::async_adapters::BoxAsync<'a, Result<(), String>> {
        Box::pin(async move {
            let secs = ttl.as_secs();
            if secs == 0 {
                self.command(&[b"SET", key.as_bytes(), value.as_bytes()])
                    .await?;
            } else {
                let s = secs.to_string();
                self.command(&[
                    b"SET",
                    key.as_bytes(),
                    value.as_bytes(),
                    b"EX",
                    s.as_bytes(),
                ])
                .await?;
            }
            for tag in tags {
                let tkey = format!("tag:{tag}");
                self.command(&[b"SADD", tkey.as_bytes(), key.as_bytes()])
                    .await?;
                if secs > 0 {
                    let exp = secs.max(60).to_string();
                    let _ = self
                        .command(&[b"EXPIRE", tkey.as_bytes(), exp.as_bytes()])
                        .await;
                }
            }
            Ok(())
        })
    }

    fn invalidate_key<'a>(
        &'a self,
        key: &'a str,
    ) -> crate::async_adapters::BoxAsync<'a, Result<bool, String>> {
        Box::pin(async move {
            Ok(self
                .command(&[b"DEL", key.as_bytes()])
                .await?
                .as_i64()
                .unwrap_or(0)
                > 0)
        })
    }

    fn invalidate_tag<'a>(
        &'a self,
        tag: &'a str,
    ) -> crate::async_adapters::BoxAsync<'a, Result<usize, String>> {
        Box::pin(async move {
            let tkey = format!("tag:{tag}");
            let members = match self.command(&[b"SMEMBERS", tkey.as_bytes()]).await? {
                RespValue::Array(Some(items)) => items
                    .into_iter()
                    .filter_map(|v| v.as_string())
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            };
            let count = members.len();
            if !members.is_empty() {
                let mut cmd: Vec<&[u8]> = Vec::with_capacity(members.len() + 1);
                cmd.push(b"DEL");
                for m in &members {
                    cmd.push(m.as_bytes());
                }
                self.command(&cmd).await?;
            }
            self.command(&[b"DEL", tkey.as_bytes()]).await?;
            Ok(count)
        })
    }
}

impl crate::async_adapters::AsyncLockBackend for RedisPool {
    fn try_acquire<'a>(
        &'a self,
        resource: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> crate::async_adapters::BoxAsync<
        'a,
        Result<Option<crate::distributed_lock::DistributedLock>, String>,
    > {
        Box::pin(async move {
            let ms = ttl.as_millis().max(1) as u64;
            let ms_str = ms.to_string();
            let mut rnd = [0u8; 8];
            let _ = getrandom::getrandom(&mut rnd);
            let mut token = String::with_capacity(16);
            for b in rnd {
                use std::fmt::Write;
                let _ = write!(&mut token, "{b:02x}");
            }
            let ok = matches!(
                self.command(&[
                    b"SET",
                    resource.as_bytes(),
                    token.as_bytes(),
                    b"NX",
                    b"PX",
                    ms_str.as_bytes(),
                ])
                .await?,
                RespValue::SimpleString(s) if s == "OK"
            );
            if ok {
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                Ok(Some(crate::distributed_lock::DistributedLock {
                    resource: resource.to_string(),
                    owner: owner.to_string(),
                    token,
                    expires_at_ms: now_ms.saturating_add(ms),
                }))
            } else {
                Ok(None)
            }
        })
    }

    fn release<'a>(
        &'a self,
        resource: &'a str,
        token: &'a str,
    ) -> crate::async_adapters::BoxAsync<'a, Result<bool, String>> {
        Box::pin(async move {
            let res = self
                .command(&[
                    b"EVAL",
                    RedisDistributedLock::RELEASE_LUA.as_bytes(),
                    b"1",
                    resource.as_bytes(),
                    token.as_bytes(),
                ])
                .await?;
            Ok(res.as_i64().unwrap_or(0) > 0)
        })
    }

    fn renew<'a>(
        &'a self,
        resource: &'a str,
        token: &'a str,
        ttl: Duration,
    ) -> crate::async_adapters::BoxAsync<'a, Result<bool, String>> {
        const RENEW_LUA: &str =
            "if redis.call('GET', KEYS[1]) == ARGV[1] then return redis.call('PEXPIRE', KEYS[1], ARGV[2]) else return 0 end";
        Box::pin(async move {
            let ms = ttl.as_millis().max(1).to_string();
            let res = self
                .command(&[
                    b"EVAL",
                    RENEW_LUA.as_bytes(),
                    b"1",
                    resource.as_bytes(),
                    token.as_bytes(),
                    ms.as_bytes(),
                ])
                .await?;
            Ok(res.as_i64().unwrap_or(0) > 0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redis_config_parse_and_redaction() {
        let cfg = RedisConfig::parse_url("redis://:s3cr3t@127.0.0.1:6380/2").unwrap();
        assert_eq!(cfg.host, "127.0.0.1");
        assert_eq!(cfg.port, 6380);
        assert_eq!(cfg.password.as_deref(), Some("s3cr3t"));
        assert_eq!(cfg.db, 2);
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("s3cr3t"));
        assert!(dbg.contains("[REDACTED]"));

        let ipv6 = RedisConfig::parse_url("redis://[::1]:6379/0").unwrap();
        assert_eq!(ipv6.host, "::1");
        assert_eq!(ipv6.port, 6379);

        #[cfg(not(feature = "redis-tls"))]
        assert!(RedisConfig::parse_url("rediss://cache.example.com").is_err());
        #[cfg(feature = "redis-tls")]
        {
            let tls_cfg = RedisConfig::parse_url("rediss://cache.example.com:6380/1").unwrap();
            assert!(tls_cfg.tls);
            assert_eq!(tls_cfg.host, "cache.example.com");
            assert_eq!(tls_cfg.port, 6380);
            assert_eq!(tls_cfg.db, 1);
        }
        assert!(RedisConfig::parse_url("http://localhost:6379").is_err());
    }

    #[test]
    fn test_resp2_encode_command() {
        let encoded = encode_resp_command(&[b"SET", b"greeting", b"hello"]);
        assert_eq!(
            encoded,
            b"*3\r\n$3\r\nSET\r\n$8\r\ngreeting\r\n$5\r\nhello\r\n"
        );
    }

    #[tokio::test]
    async fn test_resp2_decode_values() {
        let mut ok_reader = BufReader::new(&b"+PONG\r\n"[..]);
        assert_eq!(
            read_resp_value(&mut ok_reader).await.unwrap(),
            RespValue::SimpleString("PONG".to_string())
        );

        let mut int_reader = BufReader::new(&b":42\r\n"[..]);
        assert_eq!(
            read_resp_value(&mut int_reader).await.unwrap(),
            RespValue::Integer(42)
        );

        let mut null_reader = BufReader::new(&b"$-1\r\n"[..]);
        assert_eq!(
            read_resp_value(&mut null_reader).await.unwrap(),
            RespValue::BulkString(None)
        );

        let mut arr_reader = BufReader::new(&b"*2\r\n$3\r\nfoo\r\n:7\r\n"[..]);
        assert_eq!(
            read_resp_value(&mut arr_reader).await.unwrap(),
            RespValue::Array(Some(vec![
                RespValue::BulkString(Some(b"foo".to_vec())),
                RespValue::Integer(7),
            ]))
        );

        let mut huge_reader = BufReader::new(&b"$999999999\r\n"[..]);
        assert!(read_resp_value(&mut huge_reader).await.is_err());
    }
}
