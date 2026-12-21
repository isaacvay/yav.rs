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
}
