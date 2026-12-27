//! Real-time RSX fragment broadcasting and WebSocket / live DOM swap helpers.
//!
//! Allows broadcasting rendered [`yav_core::Node`] fragments across connected clients
//! with declarative target and swap instructions (`innerHTML`, `outerHTML`, `beforeend`, `afterbegin`).
//!
//! ## Channels & Pub/Sub
//!
//! [`WsChannels`] provides named topic channels for pub/sub messaging:
//! ```rust,ignore
//! let channels = WsChannels::new();
//! let rx = channels.subscribe("chat:room-42");
//! channels.publish("chat:room-42", "Hello!");
//! ```

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;
use yav_core::{render_to_string, Node};

/// Validate an incoming WebSocket upgrade handshake against Cross-Site WebSocket Hijacking (CSWSH).
///
/// Checks the HTTP `Origin` header against `allowed_origins` (case-insensitive origin match)
/// and optionally verifies a constant-time Bearer token from `Authorization` when
/// `expected_bearer_token` is supplied.
pub fn validate_ws_handshake(
    headers: &axum::http::HeaderMap,
    allowed_origins: &[&str],
    expected_bearer_token: Option<&str>,
) -> Result<(), &'static str> {
    if !allowed_origins.is_empty() {
        let origin = headers
            .get(axum::http::header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .ok_or("Missing Origin header on WebSocket upgrade")?;
        let allowed = allowed_origins
            .iter()
            .any(|cand| cand.trim().eq_ignore_ascii_case(origin));
        if !allowed {
            return Err("Disallowed Origin on WebSocket upgrade");
        }
    }
    if let Some(expected) = expected_bearer_token {
        let auth_hdr = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or("Missing Authorization header on WebSocket upgrade")?;
        let token = auth_hdr
            .strip_prefix("Bearer ")
            .or_else(|| auth_hdr.strip_prefix("bearer "))
            .ok_or("Invalid Authorization scheme on WebSocket upgrade")?;
        if !crate::session::constant_time_eq(token.as_bytes(), expected.as_bytes()) {
            return Err("Invalid bearer token on WebSocket upgrade");
        }
    }
    Ok(())
}

/// Format a [`Node`] as a JSON envelope for real-time DOM fragment swapping over WebSockets or SSE.
///
/// Produces `{"target":"#id","swap":"innerHTML","html":"..."}`.
pub fn ws_swap_frame(target: &str, swap: &str, node: &Node) -> String {
    let html = render_to_string(node);
    serde_json::json!({
        "target": target,
        "swap": swap,
        "html": html,
    })
    .to_string()
}

/// Render a [`Node`] directly into a string frame for real-time transport.
pub fn ws_node_frame(node: &Node) -> String {
    render_to_string(node)
}

/// Multi-producer, multi-consumer real-time broadcaster for RSX [`Node`] fragments and messages.
#[derive(Clone, Debug)]
pub struct WsBroadcast {
    tx: broadcast::Sender<String>,
}

impl Default for WsBroadcast {
    fn default() -> Self {
        Self::new(256)
    }
}

impl WsBroadcast {
    /// Create a new [`WsBroadcast`] channel with the specified ring-buffer capacity.
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        Self { tx }
    }

    /// Subscribe to receive real-time frames.
    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.tx.subscribe()
    }

    /// Broadcast a raw string message to all active subscribers.
    pub fn send_raw(&self, msg: impl Into<String>) -> usize {
        self.tx.send(msg.into()).unwrap_or(0)
    }

    /// Render and broadcast an RSX [`Node`] to all active subscribers.
    pub fn send_node(&self, node: &Node) -> usize {
        self.send_raw(ws_node_frame(node))
    }

    /// Render and broadcast a targeted DOM swap instruction (`target`, `swap`, `node`) to all subscribers.
    pub fn send_swap(&self, target: &str, swap: &str, node: &Node) -> usize {
        self.send_raw(ws_swap_frame(target, swap, node))
    }

    /// Returns the number of active subscribers.
    pub fn receiver_count(&self) -> usize {
        self.tx.receiver_count()
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Named Channel Pub/Sub System
// ─────────────────────────────────────────────────────────────────────────────

/// Named-channel pub/sub hub for WebSocket and SSE real-time messaging.
///
/// Each channel is identified by a topic string (e.g. `"chat:room-42"`,
/// `"notifications:user-7"`). Subscribers receive messages published to their
/// subscribed channels. Channels are created lazily on first subscribe/publish.
///
/// # Example
/// ```rust
/// use yav_server::ws::WsChannels;
///
/// let hub = WsChannels::new();
/// let mut rx = hub.subscribe("chat:lobby");
/// hub.publish("chat:lobby", "Hello, lobby!");
/// let msg = rx.try_recv().unwrap();
/// assert_eq!(msg, "Hello, lobby!");
/// ```
#[derive(Clone, Debug)]
pub struct WsChannels {
    channels: Arc<RwLock<HashMap<String, broadcast::Sender<String>>>>,
    capacity: usize,
}

impl Default for WsChannels {
    fn default() -> Self {
        Self::new()
    }
}

impl WsChannels {
    /// Create a new channel hub with the default capacity (256 messages per channel).
    pub fn new() -> Self {
        Self {
            channels: Arc::new(RwLock::new(HashMap::new())),
            capacity: 256,
        }
    }

    /// Create a new channel hub with custom per-channel capacity.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            channels: Arc::new(RwLock::new(HashMap::new())),
            capacity: capacity.max(1),
        }
    }

    /// Subscribe to a named channel. The channel is created if it doesn't exist.
    pub fn subscribe(&self, channel: &str) -> broadcast::Receiver<String> {
        let channels = self.channels.read().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = channels.get(channel) {
            return tx.subscribe();
        }
        drop(channels);

        let mut channels = self.channels.write().unwrap_or_else(|e| e.into_inner());
        if channels.len() >= 4096 && !channels.contains_key(channel) {
            channels.retain(|_, tx| tx.receiver_count() > 0);
        }
        let tx = channels
            .entry(channel.to_string())
            .or_insert_with(|| broadcast::channel(self.capacity).0);
        tx.subscribe()
    }

    /// Publish a message to a named channel. Returns the number of receivers that got it.
    pub fn publish(&self, channel: &str, msg: impl Into<String>) -> usize {
        let channels = self.channels.read().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = channels.get(channel) {
            tx.send(msg.into()).unwrap_or(0)
        } else {
            drop(channels);
            // Lazily create channel on publish only if under soft cap after pruning idle ones
            let mut channels = self.channels.write().unwrap_or_else(|e| e.into_inner());
            if channels.len() >= 4096 && !channels.contains_key(channel) {
                channels.retain(|_, tx| tx.receiver_count() > 0);
                if channels.len() >= 4096 {
                    return 0;
                }
            }
            let (tx, _) = broadcast::channel(self.capacity);
            let sent = tx.send(msg.into()).unwrap_or(0);
            channels.insert(channel.to_string(), tx);
            sent
        }
    }

    /// Publish a rendered RSX [`Node`] as a DOM swap frame to a named channel.
    pub fn publish_swap(&self, channel: &str, target: &str, swap: &str, node: &Node) -> usize {
        self.publish(channel, ws_swap_frame(target, swap, node))
    }

    /// List all currently registered channel names.
    pub fn channel_names(&self) -> Vec<String> {
        let channels = self.channels.read().unwrap_or_else(|e| e.into_inner());
        channels.keys().cloned().collect()
    }

    /// Remove a channel and drop all its subscribers.
    pub fn remove_channel(&self, channel: &str) -> bool {
        let mut channels = self.channels.write().unwrap_or_else(|e| e.into_inner());
        channels.remove(channel).is_some()
    }

    /// Return the number of active subscribers on a channel.
    pub fn subscriber_count(&self, channel: &str) -> usize {
        let channels = self.channels.read().unwrap_or_else(|e| e.into_inner());
        channels
            .get(channel)
            .map(|tx| tx.receiver_count())
            .unwrap_or(0)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Pure-Rust RFC 6455 WebSocket Handshake, Framing & Phoenix-Style Presence
// ─────────────────────────────────────────────────────────────────────────────

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// Maximum decoded incoming WebSocket frame size (1 MiB) to guard against OOM DoS.
pub const MAX_WS_FRAME_BYTES: usize = 1024 * 1024;

/// Pure-Rust FIPS 180-4 SHA-1 used exclusively for RFC 6455 `Sec-WebSocket-Accept` handshake.
#[must_use]
pub fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDCu32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

/// Compute the RFC 6455 `Sec-WebSocket-Accept` header value from `Sec-WebSocket-Key`.
#[must_use]
pub fn compute_ws_accept(sec_websocket_key: &str) -> String {
    use base64::Engine;
    let combined = format!("{}{}", sec_websocket_key.trim(), WS_GUID);
    let hash = sha1_digest(combined.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(hash)
}

/// RFC 6455 frame opcodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsOpcode {
    Text = 0x1,
    Binary = 0x2,
    Close = 0x8,
    Ping = 0x9,
    Pong = 0xA,
}

/// A decoded RFC 6455 WebSocket frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsFrame {
    pub opcode: WsOpcode,
    pub payload: Vec<u8>,
}

/// Encode an unmasked server-to-client RFC 6455 frame.
#[must_use]
pub fn encode_ws_frame(opcode: WsOpcode, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.push(0x80 | (opcode as u8));
    let len = payload.len();
    if len < 126 {
        out.push(len as u8);
    } else if len <= u16::MAX as usize {
        out.push(126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(payload);
    out
}

/// Decode one RFC 6455 frame from a slice, returning `(frame, bytes_consumed)`.
/// Enforces [`MAX_WS_FRAME_BYTES`] and unmasks client-masked payloads.
pub fn decode_ws_frame(buf: &[u8]) -> Result<Option<(WsFrame, usize)>, &'static str> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let opcode = match buf[0] & 0x0F {
        0x1 => WsOpcode::Text,
        0x2 => WsOpcode::Binary,
        0x8 => WsOpcode::Close,
        0x9 => WsOpcode::Ping,
        0xA => WsOpcode::Pong,
        _ => return Err("Unsupported WebSocket opcode"),
    };
    let masked = (buf[1] & 0x80) != 0;
    let len_code = (buf[1] & 0x7F) as usize;
    let mut pos = 2usize;
    let payload_len = if len_code < 126 {
        len_code
    } else if len_code == 126 {
        if buf.len() < pos + 2 {
            return Ok(None);
        }
        let v = u16::from_be_bytes([buf[pos], buf[pos + 1]]) as usize;
        pos += 2;
        v
    } else {
        if buf.len() < pos + 8 {
            return Ok(None);
        }
        let v = u64::from_be_bytes([
            buf[pos],
            buf[pos + 1],
            buf[pos + 2],
            buf[pos + 3],
            buf[pos + 4],
            buf[pos + 5],
            buf[pos + 6],
            buf[pos + 7],
        ]);
        pos += 8;
        if v > MAX_WS_FRAME_BYTES as u64 {
            return Err("WebSocket frame exceeds MAX_WS_FRAME_BYTES");
        }
        v as usize
    };
    if payload_len > MAX_WS_FRAME_BYTES {
        return Err("WebSocket frame exceeds MAX_WS_FRAME_BYTES");
    }
    let mask = if masked {
        if buf.len() < pos + 4 {
            return Ok(None);
        }
        let m = [buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]];
        pos += 4;
        Some(m)
    } else {
        None
    };
    if buf.len() < pos + payload_len {
        return Ok(None);
    }
    let mut payload = buf[pos..pos + payload_len].to_vec();
    if let Some(m) = mask {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= m[i & 3];
        }
    }
    Ok(Some((WsFrame { opcode, payload }, pos + payload_len)))
}

/// Build an RFC 6455 HTTP `101 Switching Protocols` upgrade response after validating
/// Origin/Bearer headers via [`validate_ws_handshake`].
pub fn build_ws_upgrade_response(
    headers: &axum::http::HeaderMap,
    allowed_origins: &[&str],
    expected_bearer: Option<&str>,
) -> Result<axum::response::Response, axum::http::StatusCode> {
    validate_ws_handshake(headers, allowed_origins, expected_bearer)
        .map_err(|_| axum::http::StatusCode::FORBIDDEN)?;
    let key = headers
        .get("sec-websocket-key")
        .and_then(|v| v.to_str().ok())
        .ok_or(axum::http::StatusCode::BAD_REQUEST)?;
    let accept = compute_ws_accept(key);
    axum::response::Response::builder()
        .status(axum::http::StatusCode::SWITCHING_PROTOCOLS)
        .header(axum::http::header::UPGRADE, "websocket")
        .header(axum::http::header::CONNECTION, "Upgrade")
        .header("sec-websocket-accept", accept)
        .body(axum::body::Body::empty())
        .map_err(|_| axum::http::StatusCode::INTERNAL_SERVER_ERROR)
}

type PresenceTopics = HashMap<String, HashMap<String, HashMap<String, serde_json::Value>>>;

/// Phoenix-Presence-style active session tracker keyed by `(topic, user_id, conn_id)`.
#[derive(Clone, Debug, Default)]
pub struct WsPresence {
    topics: Arc<RwLock<PresenceTopics>>,
}

impl WsPresence {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn track(&self, topic: &str, user_id: &str, conn_id: &str, meta: serde_json::Value) {
        let mut guard = self.topics.write().unwrap_or_else(|e| e.into_inner());
        guard
            .entry(topic.to_string())
            .or_default()
            .entry(user_id.to_string())
            .or_default()
            .insert(conn_id.to_string(), meta);
    }

    pub fn untrack(&self, topic: &str, user_id: &str, conn_id: &str) {
        let mut guard = self.topics.write().unwrap_or_else(|e| e.into_inner());
        if let Some(users) = guard.get_mut(topic) {
            if let Some(conns) = users.get_mut(user_id) {
                conns.remove(conn_id);
                if conns.is_empty() {
                    users.remove(user_id);
                }
            }
            if users.is_empty() {
                guard.remove(topic);
            }
        }
    }

    /// Return all online user IDs and their active tab metadata for `topic`.
    #[must_use]
    pub fn list(&self, topic: &str) -> HashMap<String, Vec<serde_json::Value>> {
        let guard = self.topics.read().unwrap_or_else(|e| e.into_inner());
        guard
            .get(topic)
            .map(|users| {
                users
                    .iter()
                    .map(|(uid, conns)| (uid.clone(), conns.values().cloned().collect()))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[must_use]
    pub fn online_count(&self, topic: &str) -> usize {
        let guard = self.topics.read().unwrap_or_else(|e| e.into_inner());
        guard.get(topic).map(HashMap::len).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yav_core::Element;

    #[test]
    fn test_ws_broadcast_and_swap_frame() {
        let hub = WsBroadcast::new(16);
        let mut rx = hub.subscribe();

        let node = Node::Element(Element::new("span").child(Node::text("Live 42")));
        let sent = hub.send_swap("#counter", "innerHTML", &node);
        assert_eq!(sent, 1);

        let frame = rx.try_recv().unwrap();
        assert!(frame.contains(r##""target":"#counter""##));
        assert!(frame.contains(r#""swap":"innerHTML""#));
        assert!(frame.contains("<span>Live 42</span>"));
    }

    #[test]
    fn test_ws_channels_pub_sub() {
        let hub = WsChannels::new();
        let mut rx1 = hub.subscribe("chat:lobby");
        let mut rx2 = hub.subscribe("chat:lobby");
        let mut rx_other = hub.subscribe("chat:private");

        let count = hub.publish("chat:lobby", "Hello!");
        assert_eq!(count, 2);

        assert_eq!(rx1.try_recv().unwrap(), "Hello!");
        assert_eq!(rx2.try_recv().unwrap(), "Hello!");
        assert!(rx_other.try_recv().is_err()); // different channel

        assert_eq!(hub.subscriber_count("chat:lobby"), 2);
        assert!(hub.channel_names().contains(&"chat:lobby".to_string()));
    }

    #[test]
    fn test_ws_channels_remove() {
        let hub = WsChannels::new();
        let _rx = hub.subscribe("temp");
        assert!(hub.remove_channel("temp"));
        assert!(!hub.remove_channel("temp"));
        assert_eq!(hub.subscriber_count("temp"), 0);
    }

    #[test]
    fn test_ws_broadcast_receiver_count() {
        let hub = WsBroadcast::new(16);
        assert_eq!(hub.receiver_count(), 0);
        let _rx1 = hub.subscribe();
        assert_eq!(hub.receiver_count(), 1);
        let _rx2 = hub.subscribe();
        assert_eq!(hub.receiver_count(), 2);
    }

    #[test]
    fn test_validate_ws_handshake_origin_and_bearer() {
        let mut hdrs = axum::http::HeaderMap::new();
        hdrs.insert(
            axum::http::header::ORIGIN,
            "https://app.example.com".parse().unwrap(),
        );
        hdrs.insert(
            axum::http::header::AUTHORIZATION,
            "Bearer s3cr3t".parse().unwrap(),
        );
        assert!(validate_ws_handshake(&hdrs, &["https://app.example.com"], Some("s3cr3t")).is_ok());
        assert!(validate_ws_handshake(&hdrs, &["https://evil.example"], Some("s3cr3t")).is_err());
        assert!(validate_ws_handshake(&hdrs, &["https://app.example.com"], Some("wrong")).is_err());
    }

    #[test]
    fn test_rfc6455_ws_accept_and_frame_roundtrip() {
        // Official RFC 6455 Section 4.2.2 test vector
        assert_eq!(
            compute_ws_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );

        let frame = encode_ws_frame(WsOpcode::Text, b"hello yav");
        let (decoded, consumed) = decode_ws_frame(&frame).unwrap().unwrap();
        assert_eq!(consumed, frame.len());
        assert_eq!(decoded.opcode, WsOpcode::Text);
        assert_eq!(decoded.payload, b"hello yav");

        // Masked client -> server frame
        let mask = [0x37u8, 0xfa, 0x21, 0x3d];
        let mut masked = vec![0x81, 0x80 | 5];
        masked.extend_from_slice(&mask);
        for (i, &b) in b"Hello".iter().enumerate() {
            masked.push(b ^ mask[i & 3]);
        }
        let (unmasked, _) = decode_ws_frame(&masked).unwrap().unwrap();
        assert_eq!(unmasked.payload, b"Hello");
    }

    #[test]
    fn test_ws_presence_tracking() {
        let presence = WsPresence::new();
        presence.track(
            "room:1",
            "alice",
            "tab-a",
            serde_json::json!({"device": "desktop"}),
        );
        presence.track(
            "room:1",
            "alice",
            "tab-b",
            serde_json::json!({"device": "mobile"}),
        );
        assert_eq!(presence.online_count("room:1"), 1);
        assert_eq!(presence.list("room:1")["alice"].len(), 2);
        presence.untrack("room:1", "alice", "tab-a");
        assert_eq!(presence.list("room:1")["alice"].len(), 1);
        presence.untrack("room:1", "alice", "tab-b");
        assert_eq!(presence.online_count("room:1"), 0);
    }
}
