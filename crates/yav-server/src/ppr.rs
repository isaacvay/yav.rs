//! Partial Prerendering (PPR) & Component-Level Caching (`"use cache"` parity).
//!
//! Combines the sub-millisecond TTFB of static site generation with dynamic
//! server-rendered holes streamed in over the same HTTP response:
//! - [`PprPage`] caches the static HTML shell containing `<template data-yav-ppr-slot="id">`
//!   fallback placeholders.
//! - Dynamic [`PprSlot`] futures are resolved **concurrently**. The streaming
//!   path uses `FuturesUnordered` and flushes each swap script as soon as its
//!   slot completes (out of declaration order); the non-streaming
//!   [`PprPage::render_complete`] path uses `join_all` and emits the composed
//!   document in declaration order.
//! - [`ComponentCache`] provides fine-grained per-component memoization with TTL and
//!   tag-based invalidation (`revalidate_tag`).

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use yav_core::{render_to_string, Element, IntoNode, Node};

/// A boxed async future returning a rendered [`Node`] for a dynamic PPR slot.
pub type BoxSlotFuture = Pin<Box<dyn Future<Output = Node> + Send + 'static>>;

/// A dynamic hole inside a Partially Prerendered page.
pub struct PprSlot {
    /// Unique slot identifier (e.g. `"cart-badge"`, `"user-recommendations"`).
    pub id: String,
    /// Static fallback skeleton rendered inside the cached shell.
    pub fallback: Node,
    /// Asynchronous producer that resolves the personalized dynamic content.
    pub resolver: BoxSlotFuture,
}

impl PprSlot {
    /// Create a new dynamic PPR slot with a fallback skeleton and an async resolver.
    pub fn new<F, Fut>(id: impl Into<String>, fallback: Node, resolver: F) -> Self
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Node> + Send + 'static,
    {
        Self {
            id: id.into(),
            fallback,
            resolver: Box::pin(resolver()),
        }
    }
}

/// Emit a placeholder container in RSX that marks where a [`PprSlot`] will be hydrated/swapped.
#[must_use]
pub fn ppr_placeholder(id: &str, fallback: Node) -> Node {
    Element::new("div")
        .attr("id", format!("yav-ppr-{id}"))
        .attr("data-yav-ppr-slot", id)
        .child(fallback)
        .into_node()
}

/// Partial Prerendering page builder.
pub struct PprPage {
    /// Route key used to cache the static shell.
    pub cache_key: String,
    /// Page title.
    pub title: String,
    /// Static shell node tree containing `ppr_placeholder(...)` markers.
    pub shell: Node,
    /// Dynamic slots to resolve per request.
    pub slots: Vec<PprSlot>,
}

type ShellCacheMap = (std::collections::VecDeque<String>, HashMap<String, String>);

/// Global LRU cache for pre-rendered static shells.
static SHELL_CACHE: OnceLock<Mutex<ShellCacheMap>> = OnceLock::new();

fn shell_cache() -> &'static Mutex<ShellCacheMap> {
    SHELL_CACHE.get_or_init(|| Mutex::new((std::collections::VecDeque::new(), HashMap::new())))
}

fn escape_template_closing_tag(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    if !lower.contains("</template") {
        return html.to_string();
    }
    let mut out = String::with_capacity(html.len() + 8);
    let mut last = 0;
    for (idx, _) in lower.match_indices("</template") {
        out.push_str(&html[last..idx]);
        out.push_str("&lt;/template");
        last = idx + "</template".len();
    }
    out.push_str(&html[last..]);
    out
}

impl PprPage {
    /// Create a new Partially Prerendered page.
    #[must_use]
    pub fn new(cache_key: impl Into<String>, title: impl Into<String>, shell: Node) -> Self {
        Self {
            cache_key: cache_key.into(),
            title: title.into(),
            shell,
            slots: Vec::new(),
        }
    }

    /// Register a dynamic slot to be resolved and streamed into the pre-rendered shell.
    #[must_use]
    pub fn slot<F, Fut>(mut self, id: impl Into<String>, fallback: Node, resolver: F) -> Self
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Node> + Send + 'static,
    {
        self.slots.push(PprSlot::new(id, fallback, resolver));
        self
    }

    /// Retrieve or build the pre-rendered static HTML shell.
    #[must_use]
    pub fn get_or_build_shell(&self) -> (String, bool) {
        let full_key = format!("{}\0{}", self.cache_key, self.title);
        let mut lock = shell_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = lock.1.get(&full_key).cloned() {
            lock.0.retain(|k| k != &full_key);
            lock.0.push_back(full_key);
            return (cached, true);
        }
        let body_html = render_to_string(&self.shell);
        let full_shell = format!(
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\" />\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n<title>{}</title>\n</head>\n<body>\n{}",
            yav_core::escape_html(&self.title),
            body_html
        );
        if lock.0.len() >= 1024 {
            if let Some(oldest) = lock.0.pop_front() {
                lock.1.remove(&oldest);
            }
        }
        lock.0.push_back(full_key.clone());
        lock.1.insert(full_key, full_shell.clone());
        (full_shell, false)
    }

    /// Clear a cached static shell by key (or all shells if `None`).
    pub fn invalidate_shell(cache_key: Option<&str>) {
        let mut lock = shell_cache().lock().unwrap_or_else(|e| e.into_inner());
        match cache_key {
            Some(k) => {
                let prefix = format!("{k}\0");
                lock.0.retain(|key| key != k && !key.starts_with(&prefix));
                lock.1
                    .retain(|key, _| key != k && !key.starts_with(&prefix));
            }
            None => {
                lock.0.clear();
                lock.1.clear();
            }
        }
    }

    /// Render the static shell immediately and resolve all dynamic slots concurrently into a complete HTML string
    /// (useful for testing and non-streaming environments).
    pub async fn render_complete(self) -> String {
        let (shell_html, _) = self.get_or_build_shell();
        let nonce = yav_core::use_context::<crate::middleware::CspNonce>()
            .map(|n| n.0.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| crate::middleware::CspNonce::generate().0);
        // Only stamp nonces onto the static shell's trusted scripts; dynamic slot
        // swap scripts receive `safe_nonce` explicitly below so an untrusted
        // `</template><script>` inside a slot can never acquire a valid nonce.
        let mut out = crate::handler::inject_csp_nonce_into_scripts(&shell_html, &nonce);
        let safe_nonce = yav_core::escape_attribute(&nonce);

        let slot_ids: Vec<String> = self.slots.iter().map(|s| s.id.clone()).collect();
        let resolvers: Vec<_> = self.slots.into_iter().map(|s| s.resolver).collect();
        let max_concurrency = slot_ids.len().clamp(1, 16);
        let resolved_nodes = crate::concurrency::all_bounded(resolvers, max_concurrency).await;
        for (id, resolved_node) in slot_ids.into_iter().zip(resolved_nodes) {
            let resolved_html = render_to_string(&resolved_node);
            let safe_template_html = escape_template_closing_tag(&resolved_html);
            let safe_id = yav_core::escape_attribute(&id);
            let safe_js_id = yav_core::escape_js_str(&id);
            // Single-payload PPR swap: move parsed nodes directly from `<template>` without duplicating HTML in JS.
            out.push_str(&format!(
                "\n<template id=\"yav-tpl-{safe_id}\" data-ppr-target=\"yav-ppr-{safe_id}\">{safe_template_html}</template><script nonce=\"{safe_nonce}\">(function(){{var t=document.getElementById('yav-ppr-{safe_js_id}'),p=document.getElementById('yav-tpl-{safe_js_id}');if(t&&p){{t.replaceChildren(p.content.cloneNode(true));p.remove();}}}})();</script>"
            ));
        }
        out.push_str("\n</body>\n</html>");
        out
    }

    /// Convert into a streaming HTTP response that flushes the cached static shell on frame 0
    /// and streams each resolved dynamic slot concurrently as soon as each completes (out-of-order).
    pub fn into_streaming_response(self) -> Response {
        let (raw_shell_html, is_hit) = self.get_or_build_shell();
        let slots = self.slots;
        let slot_count = slots.len();

        let nonce = yav_core::use_context::<crate::middleware::CspNonce>()
            .map(|n| n.0.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| crate::middleware::CspNonce::generate().0);
        let shell_html = crate::handler::inject_csp_nonce_into_scripts(&raw_shell_html, &nonce);

        let (tx, rx) = tokio::sync::mpsc::channel::<String>(slot_count.max(1));
        let nonce_task = nonce.clone();

        tokio::spawn(async move {
            use futures_util::stream::FuturesUnordered;
            use futures_util::StreamExt;

            let mut tasks = FuturesUnordered::new();
            for slot in slots {
                let id = slot.id;
                let resolver = slot.resolver;
                tasks.push(async move {
                    let node = resolver.await;
                    (id, node)
                });
            }

            let safe_nonce = yav_core::escape_attribute(&nonce_task);
            while let Some((id, resolved_node)) = tasks.next().await {
                let resolved_html = render_to_string(&resolved_node);
                let safe_template_html = escape_template_closing_tag(&resolved_html);
                let safe_id = yav_core::escape_attribute(&id);
                let safe_js_id = yav_core::escape_js_str(&id);
                let chunk = format!(
                    "\n<template id=\"yav-tpl-{safe_id}\" data-ppr-target=\"yav-ppr-{safe_id}\">{safe_template_html}</template><script nonce=\"{safe_nonce}\">(function(){{var t=document.getElementById('yav-ppr-{safe_js_id}'),p=document.getElementById('yav-tpl-{safe_js_id}');if(t&&p){{t.replaceChildren(p.content.cloneNode(true));p.remove();}}}})();</script>"
                );
                if tx.send(chunk).await.is_err() {
                    break;
                }
            }
        });

        let stream = futures_util::stream::unfold(
            (Some(shell_html), rx, false),
            |(mut init_shell, mut rx_chan, done)| async move {
                if done {
                    return None;
                }
                if let Some(shell) = init_shell.take() {
                    return Some((
                        Ok::<_, std::convert::Infallible>(shell),
                        (None, rx_chan, false),
                    ));
                }
                if let Some(chunk) = rx_chan.recv().await {
                    return Some((Ok(chunk), (None, rx_chan, false)));
                }
                Some((Ok("\n</body>\n</html>".to_string()), (None, rx_chan, true)))
            },
        );

        let mut resp = Response::new(Body::from_stream(stream));
        *resp.status_mut() = StatusCode::OK;
        resp.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );
        resp.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-cache, no-transform"),
        );
        resp.headers_mut().insert(
            HeaderName::from_static("x-accel-buffering"),
            HeaderValue::from_static("no"),
        );
        resp.headers_mut().insert(
            HeaderName::from_static(crate::middleware::STREAMING_NONCE_HEADER),
            HeaderValue::from_str(&nonce).unwrap_or(HeaderValue::from_static("")),
        );
        resp.headers_mut().insert(
            HeaderName::from_static("x-yav-ppr"),
            HeaderValue::from_static(if is_hit { "SHELL-HIT" } else { "SHELL-MISS" }),
        );
        resp
    }
}

use axum::http::HeaderName;

impl IntoResponse for PprPage {
    fn into_response(self) -> Response {
        self.into_streaming_response()
    }
}

/// Entry in the component-level cache (`"use cache"` equivalent).
#[derive(Debug, Clone)]
struct CachedComponentEntry {
    html: String,
    created_at: Instant,
    ttl: Duration,
    tags: HashSet<String>,
}

type ComponentCacheMap = (
    std::collections::VecDeque<String>,
    HashMap<String, CachedComponentEntry>,
);

/// Fine-grained component-level HTML cache with TTL, true LRU eviction,
/// tag invalidation, and async single-flight request coalescing.
#[derive(Debug, Clone)]
pub struct ComponentCache {
    entries: Arc<Mutex<ComponentCacheMap>>,
    in_flight: Arc<Mutex<HashMap<String, Arc<tokio::sync::watch::Sender<bool>>>>>,
    max_capacity: usize,
}

impl Default for ComponentCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ComponentCache {
    /// Create a new component-level cache with default capacity (1024 entries).
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(1024)
    }

    /// Create a new component-level cache with a custom maximum capacity.
    #[must_use]
    pub fn with_capacity(max_capacity: usize) -> Self {
        Self {
            entries: Arc::new(Mutex::new((
                std::collections::VecDeque::new(),
                HashMap::new(),
            ))),
            in_flight: Arc::new(Mutex::new(HashMap::new())),
            max_capacity: max_capacity.max(16),
        }
    }

    /// Render a component tree or return its cached HTML if fresh (updating LRU recency).
    pub fn get_or_render<F>(&self, key: &str, ttl: Duration, tags: &[&str], render_fn: F) -> Node
    where
        F: FnOnce() -> Node,
    {
        {
            let mut lock = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = lock.1.get(key) {
                if entry.created_at.elapsed() < entry.ttl {
                    let html = entry.html.clone();
                    lock.0.retain(|k| k != key);
                    lock.0.push_back(key.to_string());
                    return Node::raw(html);
                }
            }
        }

        let node = render_fn();
        let html = render_to_string(&node);
        let tag_set: HashSet<String> = tags.iter().map(|t| (*t).to_string()).collect();

        let mut lock = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let (order, map) = &mut *lock;
        if !map.contains_key(key) && map.len() >= self.max_capacity {
            map.retain(|_, entry| entry.created_at.elapsed() < entry.ttl);
            order.retain(|k| map.contains_key(k));
            while map.len() >= self.max_capacity {
                if let Some(oldest_key) = order.pop_front() {
                    map.remove(&oldest_key);
                } else {
                    break;
                }
            }
        }

        order.retain(|k| k != key);
        order.push_back(key.to_string());
        map.insert(
            key.to_string(),
            CachedComponentEntry {
                html: html.clone(),
                created_at: Instant::now(),
                ttl,
                tags: tag_set,
            },
        );

        Node::raw(html)
    }

    /// Async cache lookup with single-flight coalescing: concurrent misses for the
    /// same `key` execute `render_fn` only once and share the rendered HTML snapshot.
    /// Waiters are guaranteed to wake even if the leader task is cancelled or panics.
    pub async fn get_or_render_async<F, Fut>(
        &self,
        key: &str,
        ttl: Duration,
        tags: &[&str],
        render_fn: F,
    ) -> Node
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Node>,
    {
        struct FlightGuard<'a> {
            map: &'a Mutex<HashMap<String, Arc<tokio::sync::watch::Sender<bool>>>>,
            key: String,
            tx: Arc<tokio::sync::watch::Sender<bool>>,
        }
        impl Drop for FlightGuard<'_> {
            fn drop(&mut self) {
                let mut flights = self.map.lock().unwrap_or_else(|e| e.into_inner());
                flights.remove(&self.key);
                let _ = self.tx.send(true);
            }
        }

        // Wait at most a few rounds in case a leader is cancelled without populating cache.
        for _ in 0..8 {
            {
                let mut lock = self.entries.lock().unwrap_or_else(|e| e.into_inner());
                let (order, map) = &mut *lock;
                if let Some(entry) = map.get(key) {
                    if entry.created_at.elapsed() < entry.ttl {
                        let html = entry.html.clone();
                        order.retain(|k| k != key);
                        order.push_back(key.to_string());
                        return Node::raw(html);
                    }
                }
            }

            enum Role {
                Leader(Arc<tokio::sync::watch::Sender<bool>>),
                Follower(tokio::sync::watch::Receiver<bool>),
            }

            let role = {
                let mut flights = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(existing) = flights.get(key) {
                    Role::Follower(existing.subscribe())
                } else {
                    let (tx, _rx) = tokio::sync::watch::channel(false);
                    let tx = Arc::new(tx);
                    flights.insert(key.to_string(), Arc::clone(&tx));
                    Role::Leader(tx)
                }
            };

            match role {
                Role::Follower(mut rx) => {
                    let _ = rx.changed().await;
                }
                Role::Leader(tx) => {
                    let _guard = FlightGuard {
                        map: &self.in_flight,
                        key: key.to_string(),
                        tx,
                    };
                    let node = render_fn().await;
                    let html = render_to_string(&node);
                    let tag_set: HashSet<String> = tags.iter().map(|t| (*t).to_string()).collect();

                    let mut lock = self.entries.lock().unwrap_or_else(|e| e.into_inner());
                    let (order, map) = &mut *lock;
                    if map.len() >= self.max_capacity {
                        map.retain(|_, entry| entry.created_at.elapsed() < entry.ttl);
                        order.retain(|k| map.contains_key(k));
                        while map.len() >= self.max_capacity {
                            if let Some(oldest_key) = order.pop_front() {
                                map.remove(&oldest_key);
                            } else {
                                break;
                            }
                        }
                    }
                    order.retain(|k| k != key);
                    order.push_back(key.to_string());
                    map.insert(
                        key.to_string(),
                        CachedComponentEntry {
                            html: html.clone(),
                            created_at: Instant::now(),
                            ttl,
                            tags: tag_set,
                        },
                    );
                    return Node::raw(html);
                }
            }
        }

        // Fallback if repeated leader cancellations occurred: compute directly without stalling.
        let node = render_fn().await;
        Node::raw(render_to_string(&node))
    }

    /// Invalidate all cached components associated with a given tag.
    pub fn revalidate_tag(&self, tag: &str) -> usize {
        let mut lock = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let (order, map) = &mut *lock;
        let before = map.len();
        map.retain(|_, entry| !entry.tags.contains(tag));
        order.retain(|k| map.contains_key(k));
        before - map.len()
    }

    /// Clear all cached components.
    pub fn clear(&self) {
        let mut lock = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        lock.0.clear();
        lock.1.clear();
    }
}

/// Global singleton component cache for ergonomic `"use cache"` usage in components.
pub fn global_component_cache() -> &'static ComponentCache {
    static CACHE: OnceLock<ComponentCache> = OnceLock::new();
    CACHE.get_or_init(ComponentCache::new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn test_ppr_page_shell_caching_and_slot_resolution() {
        PprPage::invalidate_shell(Some("/shop/item"));

        let shell = Element::new("main")
            .child(Element::new("h1").child(Node::text("Static Product Header")))
            .child(ppr_placeholder(
                "stock",
                Element::new("span")
                    .child(Node::text("Checking stock..."))
                    .into_node(),
            ))
            .into_node();

        let page = PprPage::new("/shop/item", "Product Page", shell).slot(
            "stock",
            Node::text("Loading..."),
            || async {
                Element::new("span")
                    .attr("class", "text-emerald-500")
                    .child(Node::text("In Stock (14 units)"))
                    .into_node()
            },
        );

        let html = page.render_complete().await;
        assert!(html.contains("Static Product Header"));
        assert!(html.contains("id=\"yav-ppr-stock\""));
        assert!(html.contains("In Stock (14 units)"));
    }

    /// Proves that `render_complete` polls every slot future concurrently.
    /// Each resolver waits on a two-party barrier: if slots were awaited one
    /// after another, the first would block forever waiting for a second party
    /// that is never polled, and the outer timeout would fire.
    #[tokio::test]
    async fn test_render_complete_resolves_slots_concurrently() {
        use std::sync::Arc as StdArc;
        use tokio::sync::Barrier;
        use tokio::time::{timeout, Duration};

        PprPage::invalidate_shell(Some("/concurrent/render"));
        let barrier = StdArc::new(Barrier::new(2));
        let shell = Element::new("main").into_node();

        let b1 = StdArc::clone(&barrier);
        let b2 = StdArc::clone(&barrier);
        let page = PprPage::new("/concurrent/render", "Concurrent", shell)
            .slot("first", Node::text("loading"), move || {
                let b = StdArc::clone(&b1);
                async move {
                    b.wait().await;
                    Node::text("first done")
                }
            })
            .slot("second", Node::text("loading"), move || {
                let b = StdArc::clone(&b2);
                async move {
                    b.wait().await;
                    Node::text("second done")
                }
            });

        let html = timeout(Duration::from_secs(2), page.render_complete())
            .await
            .expect("slots were resolved sequentially: the barrier never completed");
        assert!(html.contains("first done"));
        assert!(html.contains("second done"));
    }

    /// The streaming path uses `FuturesUnordered`, so a fast slot must be able
    /// to complete while a slow slot is still pending. The barrier again makes
    /// the property deterministic rather than timing-dependent.
    #[tokio::test]
    async fn test_streaming_response_resolves_slots_concurrently() {
        use std::sync::Arc as StdArc;
        use tokio::sync::Barrier;
        use tokio::time::{timeout, Duration};

        PprPage::invalidate_shell(Some("/concurrent/stream"));
        let barrier = StdArc::new(Barrier::new(2));
        let shell = Element::new("main").into_node();

        let b1 = StdArc::clone(&barrier);
        let b2 = StdArc::clone(&barrier);
        let page = PprPage::new("/concurrent/stream", "Concurrent", shell)
            .slot("first", Node::text("loading"), move || {
                let b = StdArc::clone(&b1);
                async move {
                    b.wait().await;
                    Node::text("first done")
                }
            })
            .slot("second", Node::text("loading"), move || {
                let b = StdArc::clone(&b2);
                async move {
                    b.wait().await;
                    Node::text("second done")
                }
            });

        let resp = page.into_streaming_response();
        let bytes = timeout(
            Duration::from_secs(2),
            axum::body::to_bytes(resp.into_body(), usize::MAX),
        )
        .await
        .expect("streaming slots were resolved sequentially")
        .expect("body collection failed");
        let html = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(html.contains("first done"));
        assert!(html.contains("second done"));
    }

    #[test]
    fn test_component_cache_memoization_and_tag_invalidation() {
        let cache = ComponentCache::new();
        let counter = Arc::new(AtomicUsize::new(0));

        let c1 = counter.clone();
        let node1 = cache.get_or_render(
            "pricing-table:pro",
            Duration::from_secs(60),
            &["pricing", "plans"],
            move || {
                c1.fetch_add(1, Ordering::SeqCst);
                Element::new("div").child(Node::text("$29/mo")).into_node()
            },
        );

        let c2 = counter.clone();
        let node2 = cache.get_or_render(
            "pricing-table:pro",
            Duration::from_secs(60),
            &["pricing", "plans"],
            move || {
                c2.fetch_add(1, Ordering::SeqCst);
                Element::new("div").child(Node::text("$99/mo")).into_node()
            },
        );

        assert_eq!(counter.load(Ordering::SeqCst), 1);
        assert_eq!(render_to_string(&node1), "<div>$29/mo</div>");
        assert_eq!(render_to_string(&node2), "<div>$29/mo</div>");

        // Invalidate by tag
        let evicted = cache.revalidate_tag("pricing");
        assert_eq!(evicted, 1);

        let c3 = counter.clone();
        let node3 = cache.get_or_render(
            "pricing-table:pro",
            Duration::from_secs(60),
            &["pricing"],
            move || {
                c3.fetch_add(1, Ordering::SeqCst);
                Element::new("div").child(Node::text("$39/mo")).into_node()
            },
        );
        assert_eq!(counter.load(Ordering::SeqCst), 2);
        assert_eq!(render_to_string(&node3), "<div>$39/mo</div>");
    }

    #[tokio::test]
    async fn test_render_complete_escapes_script_breakout_and_injects_nonce() {
        PprPage::invalidate_shell(Some("/xss/complete"));
        let shell = Element::new("main")
            .child(Node::text("static shell"))
            .into_node();
        let page = PprPage::new("/xss/complete", "XSS", shell).slot(
            "slot",
            Node::text("loading"),
            || async { Node::raw("</script><img src=x onerror=alert(1)>") },
        );

        let html = page.render_complete().await;

        // The inline swap script carries the CSP nonce and never embeds slot HTML directly;
        // it clones the inert `<template id="yav-tpl-...">` node instead (single-payload PPR).
        assert!(html.contains("nonce=\""));
        assert!(html.contains("<template id=\"yav-tpl-slot\""));
        assert!(html.contains("t.replaceChildren(p.content.cloneNode(true))"));

        // Isolate the inline <script> body: it must contain no attacker markup or breakout.
        let start = html.find("<script").unwrap();
        let gt = html[start..].find('>').unwrap() + start;
        let end = html[gt..].find("</script>").unwrap() + gt;
        let body = &html[gt + 1..end];
        assert!(!body.contains("</script>"));
        assert!(!body.contains("onerror"));
    }

    #[tokio::test]
    async fn test_streaming_slots_escape_script_breakout() {
        PprPage::invalidate_shell(Some("/xss/stream"));
        let shell = Element::new("main")
            .child(Node::text("static shell"))
            .into_node();
        let page = PprPage::new("/xss/stream", "XSS", shell).slot(
            "slot",
            Node::text("loading"),
            || async { Node::raw("</script><img src=x onerror=alert(1)>") },
        );

        let resp = page.into_streaming_response();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let html = String::from_utf8(bytes.to_vec()).unwrap();

        assert!(html.contains("<template id=\"yav-tpl-slot\""));
        assert!(html.contains("t.replaceChildren(p.content.cloneNode(true))"));
        let start = html.find("<script").unwrap();
        let gt = html[start..].find('>').unwrap() + start;
        let end = html[gt..].find("</script>").unwrap() + gt;
        let body = &html[gt + 1..end];
        assert!(!body.contains("</script>"));
        assert!(!body.contains("onerror"));
    }

    #[tokio::test]
    async fn test_component_cache_single_flight_coalescing() {
        let cache = Arc::new(ComponentCache::new());
        let calls = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let cache_c = Arc::clone(&cache);
            let calls_c = Arc::clone(&calls);
            handles.push(tokio::spawn(async move {
                let node = cache_c
                    .get_or_render_async(
                        "shared-widget",
                        Duration::from_secs(60),
                        &["widgets"],
                        move || async move {
                            calls_c.fetch_add(1, Ordering::SeqCst);
                            tokio::time::sleep(Duration::from_millis(25)).await;
                            Element::new("p").child(Node::text("Coalesced")).into_node()
                        },
                    )
                    .await;
                render_to_string(&node)
            }));
        }
        for h in handles {
            assert_eq!(h.await.unwrap(), "<p>Coalesced</p>");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
