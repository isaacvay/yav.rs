# Yav Architecture

## Overview

Yav is organized as a Rust workspace with clear crate boundaries. Each crate has a well-defined responsibility and minimal coupling to other crates.

## Crate Dependency Graph

```
yav (umbrella re-exports)
├── yav-core (12 pub mod + 6 runtime/*.js files: Node, Element, Signals, TrackedSignal, StateMachine, CRDTs, Local-First Sync, Wasm Islands, LexoRank, Refined Types, URL Utils, DOM morphing)
├── yav-macros (proc macros: rsx!, #[component], #[server], #[derive(FromFormData, ApiSchema, Model)], #[transactional], auto_routes!, typed_routes!)
├── yav-router (5 pub mod: file-based routing, O(L) Radix RouteTrie, parallel slots @slot, intercepting routes (.), optional catch-all [[...slug]])
│   └── yav-core
├── yav-server (68 pub mod: Axum HTTP server, SSR, SsrCache ISR, PPR & component cache, async adapters, simulation/verification, structured concurrency, Studio, Content Collections, passkeys/WebAuthn, OTel tracing, Resilience, Outbox, GeoReplicas, Image Pipeline, PAdES CMS/PKCS#7 PDF Signer, TestClient, MCP, auth, billing, AI SDK, jobs, Tus uploads, TurboStream, Event Sourcing, ReBAC, WebPush, Redis RESP2/RESP3/fred)
│   ├── yav-core
│   ├── yav-build
│   └── yav-router
├── yav-icons (3 pub mod: ~1,900 Classic icons by default, ~13,600 variants with full-icons: Lucide Classic, MynaUI Minimal, Phosphor System)
│   └── yav-core
├── yav-ui (57 pub mod, 123 builder fns gated across core/forms/data/charts/editors/saas/experimental-3d; default = ["full"])
│   ├── yav-core
│   └── yav-icons
├── yav-build (17 pub mod: package.yavml manifest, Tailwind v3/v4 CLI with SHA-256 pins, cache_store, asset pipeline, minifier, search/tantivy, html_sanitizer/ammonia, a11y, mock_server, i18n_lint, PWA generator)
└── yav-cli (29 subcommands + global --json: new, dev, build, export, preview, codegen, db, routes, doctor, analyze, guide, rewrite, lsp [--tower], bench, docs, workspace, migrate/import, test, run, pwa, deploy, ext, update)
    ├── yav-core
    ├── yav-server
    ├── yav-build
    ├── yav-router
    ├── yav-ui
    └── yav-icons
```

## Rendering Pipeline

```
HTTP Request
    │
    ▼
Route Resolution (yav-router)
    │
    ▼
Handler Execution (yav-server)
    │ calls component functions
    ▼
Component Tree (yav-core::Node)
    │ rsx! macro expands at compile time
    ▼
HTML Rendering (yav-core::render_to_string)
    │ escaping, attribute serialization
    ▼
Document Shell (yav-core::document_shell)
    │ wraps in <!DOCTYPE html>, injects CSS/JS
    ▼
HTTP Response (axum::Response)
```

## Key Design Decisions

### 1. Server-Side Rendering First

All pages render to HTML on the server. No WebAssembly is required for basic
pages. This ensures fast initial loads and works without JavaScript.

### 2. Proc Macro for RSX (not a custom compiler)

The `rsx!` macro is a standard Rust procedural macro. This means:
- Works with any Rust editor/IDE
- Standard Rust error messages
- No custom build step
- No `.rsx` file format

The grammar is a restricted but well-documented subset of JSX that can be
parsed from Rust's token stream.

### 3. Tailwind CSS via Standalone CLI

Yav manages the official Tailwind CSS standalone binary. This avoids:
- Node.js dependency
- npm/npx/package.json
- Complex JavaScript toolchain setup

The binary is downloaded once, cached, and version-pinned.

### 4. Progressive Enhancement

The framework works without any client-side JavaScript. For interactivity:
1. HTML forms and links (always work)
2. Small framework-managed JS snippets (optional)
3. Future: partial HTML updates via server-sent events

### 5. Axum as the HTTP Foundation

Axum provides a mature, well-tested HTTP framework. Yav wraps it with
higher-level abstractions but doesn't hide it. Developers can use Axum
types directly when needed.

## Desktop Extensibility

The `Node` type and component model are platform-independent. The rendering
pipeline (`render_to_string`) is specific to HTML output. A future desktop
adapter could:

1. Implement an alternative renderer for `Node` trees
2. Use a WebView to display the HTML output
3. Add desktop-specific component variants

The UI component library uses design tokens that could map to native controls.

## Security Model

- All text content is HTML-escaped by default (`escape_html`)
- Attribute values are escaped (`escape_attribute`)
- URLs are validated against `javascript:` and `data:` schemes
- `Node::Raw` is explicitly opt-in for trusted HTML
- HMAC-SHA256 cryptographically signed session cookies (`Session`)
- Sliding-window in-memory rate limiting against brute-force and DDoS (`RateLimiter`)
- Automatic security headers via middleware (`Content-Security-Policy`, `X-Content-Type-Options`, `X-Frame-Options`)
- Path traversal prevention in static file serving with content-hashed immutable caching

## Advanced Full-Stack Architecture

### 1. Streaming SSR & Chunked Transfer (`StreamingHtml`)
Flushes document `<head>`, CSS, and layout skeleton in under 5ms, streaming dynamic HTML fragments asynchronously over HTTP chunked transfer and swapping placeholders in-place via micro-templates.

### 2. Real-Time Primitives (`SseStream` / `SseMsg`)
Lightweight Server-Sent Events channel abstractions with standard event protocol serialization, reconnection timers, and native compatibility with EventSource and HTMX `hx-ext="sse"`.

### 3. OpenAPI 3.1 & Embedded Interactive Documentation
Automated schema generation for hybrid SSR and REST API applications, with embedded Scalar and Swagger UI endpoints served directly at `/api/docs`.

### 4. Database Scaffolding & Migrations (`yav db`)
CLI workflow for forward and rollback SQL migrations with timestamping and environment configuration.

### 5. Motion Engine Architecture & Spring Solver
Server-side declarative animations compiled to compact HTML5 datasets, powered on the client by the browser's native **Web Animations API** (WAAPI).
- **Physical Spring Solver**: Accurate harmonic oscillator solver (`solveSpring(stiffness, damping, mass)`) generating natural springs without bulky JS dependencies.
- **Micro-Script Hydration**: Viewport reveal staggering, scroll-spy, animated counters (`CountUp`), expanding gauges (`AnimatedBar`), and syntax-preserving typewriter code blocks.
- **Compile-Time Anti-FOUC**: `yav:initial="opacity:0, y:24"` is pre-compiled directly into inline HTML `style="opacity: 0; transform: translate3d(0px, 24px, 0);"` during SSR to prevent flash of unstyled content before script execution.

### 6. SSR Tree-Shaking Runtimes (`append_tree_shaken_runtimes`)
During HTML document serialization, `yav-core` inspects the DOM string and **tree-shakes client runtimes**:
- Micro-actions runtime is injected only if `yav:toggle`, `yav:copy`, `yav:filter`, etc. are present.
- Cursor tracking runtime is injected only if `yav:cursor`, `<CursorSpotlight>`, `<TiltPlate>`, etc. are present.
- Motion physics runtime is injected only if `yav:animate`, `<Motion>`, `<CountUp>`, etc. are present.
- Signals runtime is injected only if `yav:state`, `yav:bind`, `yav:text` are present.
Pure static pages emit **zero** JavaScript bytes.

### 7. Static VDOM Folding & Zero-Allocation Rendering (`Node::Static`)
Compile-time static chunk folding in the `rsx!` procedural macro identifies immutable DOM subtrees and packs them into `Node::Static(&'static str)`. During SSR rendering, these branches bypass dynamic attribute serialization and string allocations, writing directly to pooled string buffers.

### 8. Automatic HTTP ETag & Conditional Requests (`compute_etag`)
Built-in caching middleware (`YavApp::etag(true)`) computes deterministic SHA-256 ETags over rendered responses. When incoming requests include `If-None-Match`, Yav immediately halts pipeline execution and returns `304 Not Modified`, saving server bandwidth and client battery life.

### 9. View Transitions API & Progressive Client Routing
The client navigation engine (`client_router_script()`) integrates the browser's modern **View Transitions API** (`document.startViewTransition()`):
- **Predictive Prefetching**: Prefetches target HTML over `<Link prefetch=true>` via hover or `IntersectionObserver`.
- **Morphing Page Swaps**: Smooth cross-fades and shared element animations across page changes.
- **100% Graceful Degradation**: Fallback to instant DOM swapping or standard MPA page reloads if JavaScript or View Transitions are unsupported.

### 10. Real-Time WebSockets Live Swap (`WsBroadcast`)
In-memory broadcast channel allowing async server events, background tasks, or pub/sub messages to push HTML fragments directly into client DOM selectors without hand-written client WebSocket handlers.

### 11. Fine-Grained Reactive Signals, Statecharts & CRDT Collaboration (`yav-core`)
- **Reactive Signals (`signals.rs`)**: `Signal<T>`, `ReadSignal<T>`, `WriteSignal<T>`, `Computed<T>`, and `SignalScope` paired with non-destructive DOM morphing (`window.__yavMorph`) and CSP-safe expression evaluation.
- **Statecharts & Saga Workflows (`state_machine.rs`)**: Deterministic `StateMachine<S, E, C>` with guards, actions, and transition audit logs, plus `SagaWorkflow<C>` with automatic reverse-order compensating rollbacks.
- **CRDTs, Presence & LexoRank (`collab.rs`)**: Conflict-free `LwwRegister<T>` and `LwwMap<K, V>`, multiplayer `PresenceRoom` cursor/selection tracking, and `LexoRank` $O(1)$ fractional indexing.

### 12. Enterprise SaaS, AI SDK, Fintech Billing & Pluggable Adapters (`yav-server`)
- **Auth & Security (`auth.rs`)**: PBKDF2-SHA256 password hashing, HS256 `JwtManager`, OAuth2 PKCE (`OAuthConfig`), RFC 6238 `Totp` 2FA, and RBAC `AuthUser`.
- **Feature Flags, Multi-Tenancy, ABAC & Audit (`flags.rs`)**: Deterministic SHA-256 percentage rollouts (`FlagEngine`), B2B `TenantContext`, attribute-based `PolicyEngine`, and tamper-evident SHA-256 hash-chained `AuditTrail`.
- **AI SDK & Hybrid RAG (`ai.rs`)**: `Conversation`, JSON-Schema `ToolRegistry`, `stream_ui_fragment` & `stream_text_sse` SSE streaming, cosine `VectorIndex`, and `reciprocal_rank_fusion`.
- **Billing, Storage & Geospatial (`billing.rs`, `storage.rs`, `geo.rs`)**: Exact integer `Money` with penny-preserving `allocate`, Stripe/Svix `WebhookVerifier`, `IdempotencyStore`, `UsageMeter`, S3/R2 `PresignedUrlSigner`, and Haversine `GeoPolygon` / `SpatialIndex`.
- **Pluggable Infrastructure Adapters (`adapters.rs`)**: `DatabaseAdapter`, `CacheAdapter`, `StorageAdapter`, `LlmAdapter`, `MailAdapter`, and `ServiceAdapters` for connecting Postgres/SQLite, Redis, S3/R2, OpenAI/Anthropic, and SMTP/Resend.

### 13. Dynamic Image Optimization & Blur LQIP (`image_opt.rs` & `Image`)
- Server-side endpoint `GET /_yav/image` with path traversal sanitization, SHA-256 content hashes, and `Cache-Control: public, max-age=31536000, immutable`.
- In-memory generation of lightweight SVG Gaussian blur LQIP data URIs (`generate_blur_svg_data_uri`) for instantaneous zero-CLS loading states.
- Client component `Image` with automatic URL rewriting (`.optimize(true)`), responsive `srcset`, and inline blur background integration (`.blur_placeholder(true)`).

### 14. Automated CSP Nonce Injection into Shell Scripts
- Cryptographic CSP nonces (`CspNonce`) generated per request or extracted from upstream proxy headers (`x-nonce`, `csp-nonce`).
- Injected automatically onto all `<script>` tags across the entire rendered document shell (`HtmlPage::render`), securing micro-actions and tree-shaken runtimes under strict `Content-Security-Policy` policies without `unsafe-inline`.

### 15. Server Actions & Compile-Time RPC Auto-Wiring (`yav-macros`)
- `#[server]` transforms async functions into dual-purpose constructs: directly invokable Rust functions in SSR code, and mountable HTTP `POST` endpoints.
- `auto_routes!(app)` automatically scans route files and wires all `#[server]` functions onto the application router without manual routing boilerplate.
- Declarative validation via `#[derive(FromFormData)]` and OpenAPI schema derivation via `#[derive(ApiSchema)]`.

### 16. Multi-Format Request Body Deserialization (`FormData`)
- Transparent ingestion of `application/json`, `multipart/form-data`, and `application/x-www-form-urlencoded` request bodies into a unified typed dictionary.
- Enables single endpoint handlers to serve HTML forms, mobile JSON clients, and file uploads simultaneously.

### 17. Real-Time Node Graph Rerouting (`FlowCanvas` & Runtime)
- Visual workflow builder with interactive pointer-dragged nodes (`FlowNode`) and cubic Bézier curved edges (`FlowEdge`).
- Embedded client runtime listens for node dragging and continuously recomputes SVG path definitions `M x1 y1 C cx1 y1, cx2 y2, x2 y2` and edge label coordinates in real time.

### 18. Optimistic UI Mutations & Automatic Rollbacks (`yav-core`)
- Instant 0ms perceived latency: user clicks (e.g. `yav:optimistic-toggle`, `yav:optimistic-inc`, `yav:optimistic-set`) trigger immediate client DOM mutations.
- The previous state (classes, innerHTML) is stored in a data snapshot on the DOM node.
- If the background fetch request fails (HTTP 4xx/5xx or network drop), the mutation automatically rolls back and an optional toast notification (`yav:rollback-toast`) is displayed.

### 19. Reactive Live Queries & CDC Server-Push (`yav::server::live_query`)
- High-throughput broadcast channels dispatch table-level and row-level invalidations across server instances.
- Connected clients stream CDC events over Server-Sent Events (`GET /_yav/live`) and selectively trigger DOM morphing or component re-rendering without full-page reloads.

### 20. Cryptographic PoW Anti-Bot Shield & Invisible Honeypots (`yav::server::shield`)
- Client-side Proof-of-Work puzzle solving via Web Workers prevents DDoS, credential stuffing, and bot scrapers.
- Invisible trap fields (`Honeypot::render_input`) silently catch and reject automated spam bots.

### 21. Zero-Dependency GraphQL Engine & GraphiQL Explorer (`yav::server::graphql`)
- Fully typed GraphQL schema definition in pure Rust with synchronous and asynchronous field resolvers.
- A small self-contained, hand-written HTML playground (`graphiql_html`) with no
  CDN assets or external JavaScript. It is **not** the GraphiQL 3.x IDE.

### 22. Geolocation Context & European Union VAT Engine (`yav::server::geo_ip`)
- Automatic edge proxy header resolution (`cf-ipcountry`, `x-country-code`, `x-geo-country`).
- Exact penny-rounded multi-currency tax calculation across all 27 EU member states with standard rates.

### 23. Micro-Frontends & Module Federation Gateway (`yav::server::federation`)
- Declarative upstream route mapping with automatic path stripping and authentication forwarding.
- Real HTTP reverse proxying (`proxy_request`) with per-request timeouts and an explicit upstream host allowlist, plus slot stitching with fallback HTML for resilient multi-team architectures. `fetch_and_stitch_slots(&[FederationSlot])` fetches all fragments in parallel via `join_all` and stitches them in declaration order; `fetch_and_stitch_slot` remains the single-slot entry point. Stitching itself is ordered string replacement, not DOM/`<head>` merging.

### 24. Pure Rust Vector Barcode & QR Code Engine (`yav::server::barcode`)
- Full ISO/IEC 18004 QR code generation with automatic version selection, Reed–Solomon error correction and mask optimisation (via the `qrcode` crate), plus Code 128 (Subset B) barcode generation.
- Emits lightweight vector SVGs with zero native C dependencies.

### 25. Automated Security Auditor & W3C CSP Reporting (`yav::server::security_audit`)
- Real-time OWASP compliance scoring and letter grading (A+ to F) for HTTP response headers.
- Built-in CSP violation collector endpoint (`POST /_yav/csp-report`) with in-memory ring buffer telemetry.

### 26. Next-Generation UI Widgets (`yav-ui`)
- **Web ANSI Terminal (`terminal.rs`)**: High-performance browser terminal emulator with 16-color ANSI SGR formatting and live log streaming.
- **Dynamic Form Builder (`form_builder.rs`)**: Runtime generation of accessible, styled forms directly from JSON Schema.
- **Dual-Pane Markdown Editor (`markdown_editor.rs`)**: Split-view editor with live preview, word count, and comprehensive formatting toolbar.
- **Advanced SVG Charts (`charts_advanced.rs`)**: Calendar activity Heatmaps, Sankey flow diagrams, and multi-metric Radar/Spider charts.

### 27. Local-First & Offline Sync Protocol (`yav-core::local_first`)
- Client mutations are queued immediately in browser storage (`IndexedDB` / `localStorage`) via `OfflineMutation`.
- Optimistic client-side application of changes gives 0ms perceived latency even completely offline.
- When network connectivity resumes, the client emits a `SyncBatch` containing queued mutations with logical timestamps.
- The server processes mutations sequentially, resolving conflicts using Last-Write-Wins (LWW) or custom CRDT merge strategies, and returns a `SyncResponse` with applied or rejected identifiers.

### 28. Zero-Overhead WebAssembly Client Islands (`yav-core::wasm`, `<WasmIsland />`)
- Declarative WebAssembly hydration islands embedded directly into Server-Side Rendered HTML:
  ```rust
  use yav::ui::WasmIsland;
  rsx! {
      <WasmIsland 
          module_url="/wasm/image_filter.wasm" 
          container_id="wasm-canvas" 
          export_fn="init_filter" 
          props_json=r#"{"radius": 5}"# 
      />
  }
  ```
- Uses native browser `WebAssembly.instantiateStreaming` with zero JavaScript bundlers or webpack glue code required.
- Falls back gracefully to server-rendered static HTML placeholders if WebAssembly is unsupported.

### 29. Proactive Resilience: Circuit Breaker, Bulkhead & Concurrency Limiting (`yav-server::resilience`)
- **Circuit Breaker (`CircuitBreaker`)**: Three-state state machine (`Closed`, `Open`, `HalfOpen`) tracking consecutive downstream failures and latency spikes. Trips open automatically to fail fast and prevent thread pool exhaustion, gradually recovering during half-open probes.
- **Bulkhead Isolation (`Bulkhead`)**: Partitions available server execution slots across critical services (e.g. payment processing vs. public analytics), guaranteeing that a degradation in non-critical endpoints cannot starve vital operations.
- **Adaptive Concurrency Limiter (`AdaptiveConcurrencyLimiter`)**: Dynamically scales in-flight request limits according to measured round-trip time (RTT) feedback, preventing queue saturation and latency degradation.

### 30. Transactional Outbox Pattern & Event Bus (`yav-server::outbox`)
- Solves the dual-write problem across distributed databases and message brokers (Kafka, RabbitMQ, Redis).
- State mutations and corresponding domain events are written atomically within the same database transaction into an `outbox` table.
- A background worker (`OutboxProcessor`) continuously polls pending outbox entries, publishes them to the message broker with exponential backoff retries, and marks successfully acknowledged messages as dispatched.

### 31. Multi-Region Database Replica Pool & Sticky Router (`yav-server::replica_pool`)
- Transparent connection routing between a single primary database (writes) and multiple geographically distributed read replicas:
  ```rust
  use yav_server::replica_pool::{DbReplicaPool, ReplicaRole};
  let pool = DbReplicaPool::new(primary_connection_string)
      .add_replica("replica-us-east", us_east_conn)
      .add_replica("replica-eu-west", eu_west_conn);
  ```
- **Read-Your-Own-Writes Consistency**: Automatically pins a user session to the primary writer for a configurable time window (e.g. 5 seconds) after any `POST`/`PUT`/`DELETE` mutation, preventing stale read artifacts.

### 32. Pure-Rust Image Pipeline & Opt-In AVIF / Lossy WebP (`yav-server::image_pipeline`, `image_opt`)
- Default build decodes PNG/JPEG/WebP, sniffs PNG/JPEG/GIF/WebP/AVIF metadata, resizes with Lanczos3/bilinear, and encodes lossless WebP/JPEG/PNG in pure Rust.
- **Opt-in modern codecs**: enable `avif` (`ravif 0.13` / `rav1e`) for pure-Rust AVIF encoding with automatic `Accept: image/avif` negotiation, and `webp-lossy` (`webp 0.3`) for lossy WebP when `quality < 100`.
- **Disk caching**: `YavApp::image_disk_cache(dir)` persists variants via `yav_build::cache_store` (atomic `create_new` writes, symlink rejection, oldest-first pruning).

### 33. Zero-Dependency Vector PDF Signer & Watermarking (`yav-server::pdf_signer`)
- Stamping digital signatures and visual watermarks directly onto PDF 1.4 byte structures:
  ```rust
  use yav_server::pdf_signer::{PdfSigner, PdfWatermark};
  let signed_pdf = PdfSigner::new("Acme Corp")
      .with_reason("Contract Approval")
      .sign_document(&pdf_bytes, &private_hmac_key)?;
  ```
- Embeds tamper-evident SHA-256 content hashes, RFC 3339 timestamps, and diagonal vector watermark overlays (`CONFIDENTIAL`, `DRAFT`) with zero external C dependencies. See section 50 below for detached RFC 5652 CMS/PKCS#7 PAdES-B signing with X.509 v3 certificates (`PadesSigner`).

### 34. Multi-Tier Distributed Cache & XFetch Stampede Mitigation (`yav-server::distributed_cache`)
- Combines ultra-fast in-memory L1 cache (`MemoryL1Store`) with pluggable distributed L2 cache (Redis, Memcached).
- **XFetch Probabilistic Early Expiration**:
  $$\Delta t \cdot \beta \cdot \ln(\text{random}()) > (\text{expiry} - \text{now})$$
  As an item nears expiration, concurrent readers probabilistically trigger background recomputation before the cache actually expires, completely eliminating cache stampedes and dogpiling under massive concurrent load.

### 35. Distributed Lock & Leader Election Protocol (`yav-server::distributed_lock`)
- Cluster-wide atomic leases (`DistributedLock`) with millisecond TTL and automatic heartbeat renewal.
- Dynamic leader election (`LeaderElector`) ensuring only a single cluster instance executes singleton background workers (e.g. cron schedulers, billing synchronizations).
- Resilient heartbeat leases with automatic failover if the current leader experiences network partition or node failure.

### 36. ReBAC / Zanzibar Relationship-Based Access Control (`yav-server::rebac`)
- Fine-grained graph authorization inspired by Google Zanzibar:
  ```rust
  use yav_server::rebac::RebacGraph;
  let mut graph = RebacGraph::new();
  graph.add_relation("doc:1", "editor", "user:alice");
  graph.add_relation("doc:1", "viewer", "team:marketing");
  graph.add_relation("team:marketing", "member", "user:bob");
  
  // Transitive resolution:
  assert!(graph.check("user:bob", "viewer", "doc:1"));
  ```
- Supports direct assignments, transitive implications, role inheritance, and cycle-safe graph traversals.

### 37. Prometheus Metrics & Grafana-Ready Dashboard (`yav-server::metrics_dashboard`)
- Built-in metrics collection tracking request throughput, SSR render latencies (p50, p95, p99), memory usage, and active SSE/WebSocket streams.
- Live in-app telemetry dashboard served at `/_yav/metrics/dashboard` with responsive SVG gauges, throughput bar charts, and percentile latency distributions with zero external monitoring dependencies required.

### 38. Phonetic & Typo-Tolerant Fuzzy Search (`yav-build::fuzzy_search`)
- Intelligent typo-tolerant indexing supporting:
  - **Damerau-Levenshtein Distance**: Handles character insertions, deletions, substitutions, and adjacent transpositions.
  - **American Soundex**: Phonetic encoding grouping phonetically similar names and words (e.g. "Smith" and "Smyth").
  - **Query Suggestions**: Generates "Did you mean?" suggestions when search queries yield low direct scores.

### 39. Streaming TurboStream Multi-Zone DOM Mutations (`yav-server::turbo_stream`)
- Hotwire-compatible multi-zone DOM updates streamed over HTTP chunked responses or Server-Sent Events.
- Supports 7 atomic actions (`append`, `prepend`, `replace`, `update`, `remove`, `before`, `after`) targeting specific DOM container IDs:
  ```rust
  use yav_server::turbo_stream::{TurboStream, TurboAction};
  let mutation = TurboStream::new(TurboAction::Update, "notification-badge", "<span class='badge'>3</span>");
  ```

### 40. Event Sourcing & CQRS Aggregate Engine (`yav-server::event_sourcing`)
- Immutable append-only domain event streams (`DomainEvent`, `EventStore`).
- State rehydration of domain aggregates with strict optimistic version concurrency checks.
- Asynchronous read-model projections (`Projection`) generating optimized query views decoupled from write models.

### 41. Resumable Chunked Uploads (Tus Protocol v1.0.0 with Disk Spooling) (`yav-server::resumable_upload`)
- Full implementation of the open Tus v1.0.0 protocol:
  - `POST /files` to initialize an upload session with `Upload-Length` and metadata.
  - `PATCH /files/{id}` to send partial byte chunks with `Upload-Offset`.
  - `HEAD /files/{id}` to query current server offset for network resume after disconnects.
- **Disk Spooling**: Chunks are streamed directly to temporary files on disk (`with_spool_dir`), protecting server memory against OOM DoS when handling gigabyte-scale file uploads.

### 42. RFC 8291/8292 WebPush Protocol & VAPID Authorization (`yav-server::web_push`)
- Native browser push notification dispatching with zero external npm or C dependencies:
  - Generates ECDSA-signed VAPID authorization JWT tokens (`VapidSigner`).
  - Encrypts notification payloads using AES-128-GCM framing per RFC 8291.
  - Directly dispatches HTTP/2 push requests to browser push services (Mozilla, Google FCM, Apple APNs).

### 43. Mock API Server & Realistic Data Faker (`yav-build::mock_server`)
- Embedded mock server for rapid prototyping, frontend development, and E2E test fixtures:
  - Declarative route registration with path pattern matching and method filtering.
  - Configurable synthetic latency and failure rates to simulate edge network conditions.
  - Deterministic fake data generator (`MockFaker`) producing realistic names, emails, addresses, UUIDs, dates, and currency values.

### 44. Static i18n Key Extractor & Translation Linter (`yav-build::i18n_lint`)
- Static analysis engine scanning Rust source files for `t!("...")` macro invocations:
  - Identifies missing translation keys across language catalogs (`en.json`, `fr.json`, etc.).
  - Detects dead or orphaned translation keys present in dictionaries but never referenced in code.
  - Generates comprehensive compliance reports and warning tallies for CI/CD pipelines.

### 45. $O(L)$ Radix Route Trie & Dynamic Route Resolution (`yav-router::trie`)
- High-performance Radix Prefix Tree (`RouteTrieNode`, `RouteTrie`) replacing linear route scanning.
- Route lookup complexity is $O(L)$ where $L$ is the number of path segments, completely independent of the total number of registered routes ($N$).
- Deterministic match precedence:
  1. **Static segments** (`/users/profile`)
  2. **Dynamic parameter segments** (`/users/:id`)
  3. **Catch-all wildcard segments** (`/docs/*slug`)
- Dynamic parameters and wildcards are extracted directly during trie traversal with minimal string allocations.

### 46. Database Scaffolding CLI with SQLite & Postgres Runners (`yav-cli::db_cmd`)
- Built-in migration engine supporting both SQLite and PostgreSQL:
  - Reads connection strings directly from `.env` (`DATABASE_URL`).
  - Applies forward migrations (`yav db migrate`) and rolls back previous steps (`yav db rollback`).
  - Computes and verifies SHA-256 checksums in the `_yav_migrations` journal table to guarantee migration history immutability.

### 47. Targeted Hot Module Replacement & Incremental Recompilation (`yav-cli::dev`, `reload`)
- Sub-second hot-reload developer experience:
  - Per-crate change detection (`detect_crate_from_path()`) targeting `cargo check -p <crate>` before restarting the server.
  - Client reload runtime restores cursor selection, synchronizes dynamic `<meta>` tags, and applies smooth morph opacity transitions without losing DOM focus.

### 48. Typed Server Actions & Client-Side Fetch Generator (`yav-macros`, `yav-server::action`)
- `#[server]` functions automatically emit companion JavaScript client fetchers (`{fn_name}_fetch_js()`):
  - Provides type-safe async remote procedure calls from client-side scripts.
  - Progressive enhancement fallback: functions transparently accept standard HTML form POST submissions when JavaScript is disabled.

### 49. Declarative ORM & QueryBuilder (`yav-macros::model_derive`, `yav-server::db`)
- `#[derive(Model)]` macro generates CRUD execution methods (`migrate_up`, `find_by_id`, `find_all`, `count`, `insert`, `update`, `delete`, `delete_by_id`), DDL (`create_table_sql()`), and parameterized query builders:
  - Model attributes: `#[model(table = "users")]`, `#[model(primary_key)]`, `#[model(column = "...")]`, `#[model(unique)]`, `#[model(default)]`, `#[model(skip)]`, `#[model(has_many = "Post")]`, `#[model(belongs_to = "User")]`, and `#[model(many_to_many = "Tag", through = "post_tags")]`.
  - Parameterized `{Struct}QueryBuilder`: `User::select().where_param("status", "active").limit(10).fetch_all(&db)`.
  - `#[transactional]` wraps functions/handlers accepting a `&dyn DatabaseAdapter` (`SqliteDatabaseAdapter`, `PostgresDatabaseAdapter`, or request context `Arc<dyn DatabaseAdapter>`) in a pinned single-connection transaction (`begin_tx` / `commit` / RAII `rollback`).

### 50. Cryptographic PDF Digital Signatures (`yav-server::pdf_signer`)
- Pure-Rust RFC 5652 CMS/PKCS#7 PAdES-B PDF signing over `/ByteRange`:
  - `PadesSigner::sign_pdf_with_certificate` and `verify_pdf_with_chain` emit and verify detached `SignedData` (`/SubFilter /ETSI.CAdES.detached`, `SigningCertificateV2`) with embedded X.509 v3 P-256 certificates (self-signed or caller-supplied CA chain).
  - Includes RFC 3161 TSA helpers (`build_rfc3161_timestamp_req` / `parse_rfc3161_timestamp_resp`) alongside legacy HMAC-SHA256 `PdfSigner`.

### 51. Enterprise OIDC & Unified Authentication Middleware (`yav-server::auth`)
- Modern plug-and-play authentication layer:
  - Flexible strategy pipeline (`AuthConfig`, `AuthStrategy`): session cookies, JWT Bearer tokens, and OAuth2/OIDC.
  - Per-user sliding-window rate limiting (`UserRateLimiter`) distinct from IP-based rate limiting.
  - OpenID Connect discovery and cryptographic `id_token` verification (`validate_oidc_id_token` supporting `ES256` and `HS256`).

### 52. WebSocket Pub/Sub Topic Channels (`yav-server::ws`)
- High-throughput named pub/sub channels (`WsChannels`):
  - Real-time topic subscription (`subscribe`, `publish`, `remove`).
  - Instant server-to-client live HTML swapping via TurboStream frames over WebSockets.

### 53. Advanced GraphQL Engine & SDL Parsing (`yav-server::graphql`)
- Schema Definition Language (SDL) first-class parser (`parse_sdl`, `schema_from_sdl`).
- Real-time GraphQL Subscriptions (`GraphQlSubscriptions`) streaming `event: next` / `event: complete` updates over Server-Sent Events (`graphql-sse`) directly from `graphql_handler`.
- `DataLoader<K, V>` pattern with batching queue (`PendingBatch`) to eliminate N+1 database queries.

### 54. Resumable Uploads & On-the-Fly Image Transformation (`yav-server::resumable_upload`)
- Disk-spooled chunked upload backend with real-time progress callbacks (`UploadProgress`).
- Pure-Rust `ImageTransformPipeline` performing responsive downsampling, cropping, and format conversion directly during upload processing.

### 55. Modular Plugin System (`yav-server::plugin`)
- Pluggable extension framework via `YavPlugin` and `PluginRegistry`:
  - Lifecycle hooks: `on_startup`, `on_shutdown`, `on_request`, `on_response`, and `on_error`.
  - Seamlessly mounted directly on `YavApp::plugin()`.

### 56. Design Tokens & Multi-Theme System (`yav-core::theme`)
- Unified `DesignTokens` data structure generating standard CSS custom properties.
- Automatic dark-mode overrides and client toggle script (`THEME_TOGGLE_SCRIPT`).
- Scoped component styling (`ScopedStyle`) and variants builder (`ComponentVariants`).

### 57. Complete Internationalization (i18n) Suite (`yav-core::i18n`)
- URL locale prefixing and detection (`i18n_path()`, `extract_locale_from_path()`).
- Automatic text direction classification (`is_rtl_locale()`, `locale_dir()`) for Arabic/Hebrew scripts.
- ICU pluralization formatting (`plural_icu()`) and static key extraction from RSX templates.

### 58. Integrated Browser DevTools Bridge (`yav-ui::devtools`)
- In-browser debugging interface accessible via `window.__YAV_DEVTOOLS__`.
- Real-time inspection of route resolutions, signal scopes, active islands, and performance metrics.

### 59. AI RAG Pipeline & Semantic Chunking (`yav-server::ai`)
- Intelligent document chunking (`SemanticChunker`) with paragraph boundaries and character overlap.
- Zero-external-dependency local embeddings (`LocalHashEmbedder`) using 128-dimensional locality-sensitive hashing.
- Reciprocal Rank Fusion hybrid reranking (`rerank_hybrid`) and verified source attribution (`CitedAnswer`).
- Client streaming response consumer (`yav:ai-stream`).

### 60. Cross-Platform Deployments & Native Runners (`yav-cli::deploy`)
- Universal deployment generator:
  - Multi-stage Dockerfile and Docker Compose stacks.
  - Serverless AWS Lambda SAM templates and Cloudflare Workers.
  - Native desktop scaffolding for Tauri v2 (`src-tauri/`).
  - Native mobile WebView bridge (`mobile/`).
  - High-performance Terminal UI (TUI) runner using Ratatui (`src/bin/tui.rs`).

### 61. v0.3.0 Reliability, Verification & Developer Experience Modules
- **Refined Domain Types (`yav-core::refined`)**: `NonEmptyString`, `Slug`, `EmailAddr`, `Percentage`, `BoundedI64`, and `SafeRelativePath`, bridged into `FormData::parse_refined`.
- **Auto-Tracked Reactive Graph (`yav-core::signals`)**: `TrackedSignal` and `create_effect` with automatic dependency tracking.
- **Hardened Local Cache (`yav-build::cache_store`)**: Unified `YAV_CACHE_DIR` / `YAV_CACHE_MAX_GB`, atomic `create_new` writes, symlink-refusing reads/hashes (`sha256_file_hex`), constant-time SHA-256 verification, and oldest-first pruning — wired into `TailwindManager` (streaming download) and `/_yav/image` disk caching.
- **Online Ecosystem Integrations (`yav-build` & `yav-server`)**: `html_sanitizer` (`ammonia`), `tantivy_search` (`tantivy`), `redis_fred` (`fred`), `passkeys_webauthn` (`webauthn-rs`), lossy `webp` & `avif` (`ravif`) encoding, `resvg` SVG rasterization & `ab_glyph` TTF text rendering in `og.rs`.
- **Structured Concurrency (`yav-server::concurrency`)**: `all_bounded`, `try_all_bounded`, `race_ok`, and `with_timeout`, used by `FederationGateway::fetch_and_stitch_slots` and `PprPage::render_complete`.
- **Deterministic Simulation & Bounded Verification (`yav-server::sim`, `yav-server::verify`)**: `SimClock`, `SimRng`, `SimFs`, fault-injecting adapters, `explore_bounded`, and counterexample shrinking.
- **Yav Studio (`yav-server::studio`)**: Zero-CDN, CSP-nonce-safe LiveDashboard and read-only DB browser with `SlowQueryLog` and mandatory auth guard via `YavApp::studio_protected`.
- **Async Adapters (`yav-server::async_adapters`)**: Native async database, cache, storage, LLM, mail, and lock traits plus `AsyncJobQueue` (`durable-jobs`) and `spawn_postgres_notify_bridge` (`postgres`).
- **RFC 9457 Errors (`yav-server::error`)**: `YavError::into_problem_response` and `into_negotiated_response` emitting `application/problem+json` for JSON clients while keeping HTML error pages as the default.
- **CLI & Editor Tooling (`yav-cli`)**: `yav lsp --tower` (`tower-lsp-server` with completion, hover, and `textDocument/definition`), `yav rewrite --pass` (including `no-cdn-csp`), `yav guide [topic]`, global `--json` output, and `yav check/test --affected --base <ref>`.
- **Composable `yav-ui` Feature Groups**: `core`, `forms`, `data`, `charts`, `editors`, `saas`, and `experimental-3d` are now gated with `#[cfg(feature = "...")]` (`default = ["full"]`).




