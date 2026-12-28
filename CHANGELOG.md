# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.3.1] - 2026-12-28

### Security & Hardening

- **Fail-Closed Session Rotation (`yav-server::session`)**: Added `Session::try_rotate_id() -> Result<String, String>` and delegated `rotate_id()` to it, removing the predictable timestamp/PID fallback when the OS CSPRNG fails. `cookie_header_with_config` now returns `None` instead of emitting a session without a CSPRNG-backed `session_id`.
- **Zero-CDN CSS Enforcement (`examples/`, `test-app/`, `yav-cli`)**: Removed external Google Fonts `@import url('https://fonts.googleapis.com/...')` rules from `examples/saas-tracker/public/styles.css`, `examples/saas-tracker/src/styles/app.css`, and `test-app/src/styles/app.css`. Extended `yav rewrite --pass no-cdn-csp` to scan `.css` files, detect `@import` CDN URLs, skip CSS `/*` comments, and rewrite them cleanly to CSS comments under `--write`.

### Fixed

- **Production Panics Eliminated (`yav-build`, `yav-core`, `yav-macros`, `yav-router`, `yav-server`, `yav-cli`)**: Replaced 3 `.expect("Lock poisoned")` calls in `yav-build/src/mock_server.rs` with poison-recovering `.unwrap_or_else(|e| e.into_inner())`, removed the remaining 8 production `.unwrap()` calls (`graphql.rs`, `component.rs`, `yav-router/src/lib.rs`, `image_pipeline.rs`, `routes_macro.rs`, `file_component.rs`), and updated `yav new` starter `main()` to return `Result<(), std::io::Error>` instead of panicking with `.unwrap()`.
- **Real Workspace `textDocument/definition` (`yav lsp`, `yav lsp --tower`)**: Implemented real symbol definition resolution across the workspace (`word_at_position`, `uri_to_path`, `path_to_uri`, `find_project_root`, `resolve_definition_in_dir`, `resolve_definition_location`), returning `null` / `None` when a symbol is not found.

### Added

- **Agent Onboarding (`AGENTS.md`)**: Added root `AGENTS.md` to the repository and updated `yav new` (`render_agents_md`) to generate `AGENTS.md` for all 4 starter templates (`minimal`, `saas`, `ai-rag`, `docs`).
- **Expanded CLI `--json` Support (`yav-cli`)**: Added `output::is_json_mode()` structured output to `yav analyze`, `yav icon`, `yav db status`, `yav build`, `yav export`, and `yav test` (suppressing progress banners on stdout in `build` and `export` when `--json` is set).
- **CI, E2E & Fuzzing Hardening**: Tracked `e2e/package-lock.json` and switched `.github/workflows/e2e.yml` to `npm ci`; updated `e2e/playwright.config.ts` to prefer pre-built dashboard binaries; added CSRF rejection and multi-route CSP console-error specs in `e2e/tests/yav.spec.ts`; added a `fuzz-check` job on push/PR in `.github/workflows/fuzz.yml`; added `cargo check -p yav-cli --features lsp-tower,dx-inspect --locked` to `.github/workflows/ci.yml`; wired `cargo semver-checks` (with `git diff --stat` fallback) into `.github/workflows/release-audit.yml`.
- **Tests & Docs Sync**: Added `crates/yav/tests/v031_wiring_test.rs` (covering `studio_protected`, `FormData::parse_refined`, `TrackedSignal`/`create_effect`, `Session::try_rotate_id`, and RFC 9457 responses), OTLP exporter test in `roadmap/otel.rs`, `Session::try_rotate_id` unit test, and CSS `@import` rewrite assertions in `rewrite_cmd.rs`. Synchronized 25 documentation files, `deny.toml` (`chrono 0.4.46`), `package.yavml` example manifests, and VS Code extension metadata to `0.3.1`.

## [0.3.0] - 2026-12-27

### Security & Hardening

- **Inline Client JS Runtimes (`yav-core/runtime/*.js`)**:
  - Extracted all 6 client micro-runtimes out of raw single-line strings in `render.rs` into maintainable `crates/yav-core/runtime/*.js` files embedded via `include_str!`, and exposed `select_runtime_scripts()`.
  - Fixed DOM XSS in virtual-list fetch rendering (`signals.js`) by parsing untrusted HTML with inert `DOMParser` and stripping active tags (`script`, `style`, `iframe`, `object`, `embed`, `svg`, `math`, `form`, `base`, `meta`, `link`), `on*`/`srcdoc`/`formaction`, and dangerous URI schemes (`javascript:`, `vbscript:`, `data:text/html`, protocol-relative `//`) before inserting fragments.
  - Hardened `ws.js` with strict swap mode allowlisting and inert `DOMParser` sanitization (explicit opt-in `data-yav-ws-trusted` for trusted server markup).
  - Hardened `micro_actions.js` with a CSP **Trusted Types** policy (`yav-html`), strict swap mode allowlist, and attribute filtering inside `morphEl`.
  - Replaced deprecated `document.execCommand` in `RichTextEditor` (`signals.js`) with the standard Selection/Range API.
- **URL Escaping & Fail-Closed CSPRNG (`yav-core`, `yav-server`)**:
  - `escape_url` now rejects protocol-relative URLs (`//evil.com`) and backslash obfuscation (`/\evil.com`) by default; added `escape_url_allow_protocol_relative`.
  - Replaced predictable timestamp/PID fallbacks in `generate_crypto_salt_16` and `CspNonce::generate` with fail-closed `try_generate_crypto_salt_16` / `CspNonce::try_generate`.
  - Added startup `session::try_validate_runtime_secrets()` invoked by `YavApp::serve_with_shutdown`.
  - Hardened `federation::sanitize_upstream_fragment` against HTML-entity-obfuscated URI schemes (`&#x6a;avascript:`), `vbscript:`, `data:text/html`, `expression(`, and active embedding elements (`<svg>`, `<math>`, `<form>`, `<base>`, `<meta>`, `<link>`, `<style>`).

### Added

- **Native Async Typed Infrastructure Adapters (`yav-server::async_adapters`)**:
  - Added `SqlValue` (preserving `Null` vs empty `Text`, `Bool`, `I64`, `F64`, `Bytes`, `Json`, `TimestampEpochMs`), `SqlRow`, `AsyncDatabaseAdapter`, `AsyncTxSession`, `AsyncCacheAdapter`, `AsyncLockBackend`, `AsyncStorageAdapter`, `AsyncMailAdapter`, `AsyncLlmAdapter`, `AsyncSqliteAdapter`, `AsyncPostgresAdapter`, and transactional `run_migrations_async` (with optional PostgreSQL advisory locks) — running directly on the caller's Tokio runtime without `block_on_shared`.
- **Pooled Redis + Pub/Sub + RESP3 (`yav-server::redis`)**:
  - Added bounded `RedisPool` (concurrent semaphore-backed pool eliminating single-mutex serialization), `HELLO 3` opt-in negotiation (`with_resp3`), dedicated `RedisPubSub` streaming subscriber, and `AsyncCacheAdapter` + `AsyncLockBackend` implementations for `RedisPool`.
- **Pure-Rust RFC 6455 WebSocket Engine & Phoenix-Style Presence (`yav-server::ws`)**:
  - Added FIPS 180-4 SHA-1 `sha1_digest`, `compute_ws_accept`, `WsOpcode`, `WsFrame`, `encode_ws_frame`, `decode_ws_frame` (with unmasking & 1 MiB cap), `build_ws_upgrade_response`, and multi-tab `WsPresence`.
- **Native Redis TLS (`rediss://`), HTML5 Sanitizer, Multi-Node Live Queries & Native BIGINT Jobs (`yav-server`, `yav-build`)**:
  - Added opt-in `redis-tls` feature using already-locked `tokio-rustls`, `rustls`, `webpki-roots`, and `rustls-pki-types` across `RedisClient`, `RedisPool`, and `RedisPubSub`.
  - Added `yav_build::sanitize_html5` (`html5ever` / `scraper` behind `a11y` / `yav-server/html5-sanitizer`) wired into `federation::sanitize_upstream_fragment`.
  - Added `live_query::spawn_redis_bridge` and `spawn_postgres_notify_bridge` (`LISTEN/NOTIFY` under `postgres`).
  - Added `roadmap::jobs::AsyncJobQueue` using native `BIGINT`/`INTEGER` columns (`yav_jobs_v2`) so `(status, run_at)` indexes are hit directly without `CAST(...)`.
  - Added true LRU eviction to `ComponentCache` in `ppr.rs`, persistent disk cache (`ImageDiskCacheDir`) and 24-byte compact color-hash gradient LQIP (`compute_compact_color_hash`, `render_compact_color_hash_css`) in `image_opt.rs`, GFM rendering + `filter_entries`/`paginate_entries` in `content.rs`, `SlowQueryLog` + live SSE `/events` stream in `studio.rs`, auto-tracked `TrackedSignal` + `create_effect` in `yav-core::signals`, soft-delete & cursor pagination SQL helpers in `#[derive(Model)]`, `rate_limit`/`cache_tag` + OpenAPI/TS helpers in `#[server]`, `RecommendedPasswordHasher` alias in `auth.rs`, Tailwind/icon completions + `textDocument/definition` in `yav lsp`, `yav import` alias for `yav migrate`, additive `yav-ui` feature groups (`core`, `forms`, `data`, `charts`, `editors`, `saas`, `experimental-3d`, `full`), extracted `app_tests.rs` from `app.rs`, and new unit tests in `yav-macros/src/{codegen,schema_derive,server_macro}.rs`.
- **Agent-First DX, Simulation, Flow Verification, Refined Types & Structured Concurrency (`yav-core`, `yav-server`, `yav-build`, `yav-cli`)**:
  - Added root `llms.txt`, `skills/yav/SKILL.md`, offline embedded `yav guide [topic]`, and global `--json` + adaptive terminal styling (`NO_COLOR`, `CI`, `TERM=dumb`, non-TTY) in `yav-cli`.
  - Added `yav_server::sim` (`Clock`, `SystemClock`, `SimClock`, `SimRng`, `FaultPlan`, `SimFs`, `FaultInjectingDatabase`, `FaultInjectingCache`, `FaultInjectingStorage`).
  - Added `yav_server::verify` (`FlowModel`, `ExploreConfig`, `Verdict`, `VerificationReport`, BFS `explore_bounded`, `shrink_sequence`, `check_random_sequences`).
  - Added `yav_core::refined` (`BoundedI64<MIN, MAX>`, `Percentage`, `NonEmptyString`, `Slug`, `EmailAddr`, `SafeRelativePath`, `RefinedType`, `RefinedConstraint`) with `serde` validation and OpenAPI constraint metadata.
  - Added `yav_server::concurrency` (`with_timeout`, `all_bounded`, `try_all_bounded`, `race_ok`).
  - Added `yav rewrite --pass <no-cdn-csp|safe-dom|escape-url-strict|all> [--check|--write]`, `yav check --affected` / `yav test --affected` reverse-dependency planner, `yav_build::cache_store` (`YAV_CACHE_DIR`, `YAV_CACHE_MAX_GB`, exclusive atomic writes, symlink-refusing reads, SHA-256 verification, oldest-first pruning), and `update_cmd::verify_download_sha256`.
  - Added starter LSP configs for Zed, Neovim, and Sublime Text under `editors/`, `.github/workflows/release-audit.yml` (`SHA256SUMS.txt`, `api-diff.txt`, `UPGRADE.md`), and `docs/benchmarks.md` reproducible benchmark methodology.
- **Asymmetric ES256 JWT & JWKS Exporter (`yav-server::auth`)**:
  - Added `Es256JwtSigner` (P-256 `ES256` sign/verify with `kid`) and RFC 7517 `export_jwks_json()`.
- **Integrated LiveDashboard & Read-Only DB Studio (`yav-server::studio`)**:
  - Added zero-CDN CSP-nonce `render_studio_html`, `StudioSnapshot`, `is_safe_table_identifier`, and `studio_router` (metrics p50/p95/p99, cache hit rate, jobs/DLQ, routes, feature flags, and safe read-only SQL table browser).
- **Typed Content Collections & RSS 2.0 (`yav-server::content`)**:
  - Added `load_collection`, `parse_content_entry`, frontmatter schema validation via `serde`, `extract_toc`, `estimate_reading_time_mins`, and XML-escaped `generate_rss_feed`.
- **Built-in LSP Server (`yav lsp` in `yav-cli`)**:
  - Added stdio JSON-RPC 2.0 `yav lsp` server providing completions (`yav-ui` components & `yav:*` attributes), hover tooltips, and diagnostics (unclosed `.yav` frontmatter fences, deprecated `document.execCommand`).
- **Upgraded `#[server]` Macro, `.yav` CRLF Support, MCP 2025-06-18 & i18n (`yav-macros`, `yav-server`, `yav-core`, `yav-build`)**:
  - `#[server]` now supports `json` multi-argument `serde` JSON RPC and `auth = "role"` guards.
  - `yav_component!` normalizes CRLF and injects slot `children` fields independent of indentation/whitespace.
  - Replaced all 13 production `.unwrap()` calls in `yav-macros/src/parser.rs` with structured `syn::Error` diagnostics.
  - Upgraded `McpServer` to negotiate `2025-06-18` (with `2025-03-26` / `2024-11-05` fallback), emit `Mcp-Session-Id`, and support JSON-RPC batch arrays.
  - Added `is_tailwind_v4_css` detection in `yav-build::tailwind` and comment-stripping in `scan_used_icons`.
  - Added Swiss (`de-CH`), Indian (`en-IN`), 3-decimal ISO currency (`BHD`/`KWD`/`OMR`/`TND`/`JOD`), and `format_ordinal` formatting in `yav-core::i18n`.
  - Added `ChannelAuthorizer` + `live_query_sse_handler_authorized` in `yav-server::live_query`.
- **Extended Opt-In Ecosystem Integrations, E2E & Fuzzing (`yav-build`, `yav-server`, `yav-cli`, `e2e/`, `fuzz/`)**:
  - Upgraded `p256` to `0.14` (`crypto-bigint 0.7+`) and added opt-in integrations: `ammonia 4.2` (`html_sanitizer`), `tantivy 0.27` (`tantivy_search`), `fred 10.1` (`redis-fred`), `ravif 0.13` (`avif`), `webp 0.3` (`webp-lossy`), `webauthn-rs 0.6` (`webauthn`), `resvg 0.51` (`svg-raster`), `ab_glyph 0.2` (`ttf-fonts`), and `tower-lsp-server 0.23` (`lsp-tower`).
  - Added Playwright E2E suite (`e2e/`, `.github/workflows/e2e.yml`), 5 `cargo-fuzz` targets (`fuzz/`, `.github/workflows/fuzz.yml`), and Tailwind CSS `v4.3.5` SHA-256 binary pins.
- **Audit Remediation (`v0.3.0` final hardening)**:
  - Removed external CDN links from `yav export` CSP default, `yav new` starter templates, and `test-app/`; replaced `innerHTML` usage in `turbo_stream.rs`, `motion.js`, and `reload.rs` with Trusted-Types-safe DOM APIs.
  - Wired `yav_build::cache_store` (streaming `sha256_file_hex`, constant-time verification, atomic `create_new` writes, symlink rejection, pruning) into `TailwindManager` and `/_yav/image` disk caching; added `verify_sha256sums_manifest` in `update_cmd.rs`.
  - Eliminated remaining production `.unwrap()` panics (`resumable_upload.rs`, `charts.rs`, `trie.rs`, `escape.rs`, `middleware.rs`) and added fallible `try_*` CSPRNG constructors (`adapters.rs`, `distributed_lock.rs`, `forms.rs`).
  - Re-exported `AsyncJobQueue`, `spawn_postgres_notify_bridge`, `cache_store`, `refined`, `concurrency`, `sim`, `verify`, `TrackedSignal`, and `create_effect`; added `FormData::parse_refined`, `YavApp::{image_disk_cache, slow_query_log, studio_protected}`, RFC 9457 `YavError::{into_problem_response, into_negotiated_response}`, `yav test --affected --base <ref>`, and `goto_definition` in `lsp_tower`.
  - Gated all 7 `yav-ui` feature groups (`core`, `forms`, `data`, `charts`, `editors`, `saas`, `experimental-3d`) with real `#[cfg(feature = "...")]` attributes (`default = ["full"]`).
  - Upgraded `toml` from `0.8` to `1.2` (migrating `.parse::<toml::Value>()` calls to `toml::from_str`), split `og_glyphs.rs` and `app_export.rs`, removed 7 unused CLI compatibility wrappers, expanded `release-audit.yml` to a 3-OS matrix, and updated `README.md` / `docs/architecture.md` / example versions to `0.3.0`.

### Fixed & Performance

- **HTTP `304 Not Modified` (`static_files.rs`, `image_opt.rs`)**: Added `etag_matches_if_none_match` and short-circuit `304` responses before reading static assets or serving cached image variants; added bounded LRU variant cache (`256` entries) to `/_yav/image` and removed `Vec` allocation in `is_fingerprinted`.
- **PPR (`ppr.rs`)**: Eliminated duplicate HTML payloads in `<script>` blocks via `<template>` cloning, removed duplicate `inject_csp_nonce_into_scripts` pass, and switched `SHELL_CACHE` (and `MemoryL1Store` in `distributed_cache.rs`) to LRU eviction.
- **Jobs, Billing, Outbox, Event Store & Migrations**:
  - Fixed unbounded `JobQueue::enqueue_with_retry` tracking map leak (`MAX_TRACKED_JOBS`), split `durable-jobs-sqlite` / `durable-jobs-postgres` features, and added a functional PostgreSQL `BIGINT` index hint in `PgJobQueue`.
  - Fixed `i128` overflow risk in `Money::allocate`.
  - Added `EventStore::with_max_events` retention cap and `TransactionalOutbox::prune_delivered` + `OUTBOX_TABLE_SQL`.
  - Parameterized migration journal queries (`$1/$2/$3`), wrapped migration up/down in `begin_tx()`/`commit()`/`rollback()`, and hoisted `dollar_tag` `Vec<char>` allocation outside the `split_sql_statements` loop.
- **Router (`yav-router`)**: Eliminated redundant `match_route` call in `RouteTrie::resolve` and registered base routes for optional `[[id]]` params in `FileSystemRouter::populate_table`.
- **Deduplication & DX**: Consolidated 7 duplicate `percent_decode` helpers into `yav_core::url_util`; switched `navigation.rs` fallback from `document.body.innerHTML` to `window.__yavMorph`; increased Unix graceful `SIGTERM` wait before `SIGKILL` in `yav dev` (`YAV_DEV_SHUTDOWN_TIMEOUT_MS`); added tests for `code_block.rs`, `add.rs`, `ext.rs`, `icon_cmd.rs`, `pwa.rs`, `lsp.rs`, `studio.rs`, `content.rs`, `async_adapters.rs`, ES256 JWT, and RFC 6455 WS/Presence; synced `deny.toml`, `graphql.rs`, `dev.rs`, `docs/`, and `README.md`.

## [0.2.6] - 2026-12-21

### Added

- **Pure-Rust RFC 5652 CMS/PKCS#7 PAdES-B, X.509 Chain Verification & RFC 3161 TSA (`yav-server`)**:
  - Replaced placeholder markers with a strict ASN.1 DER encoder/decoder, self-signed RFC 5280 X.509 v3 P-256 certificate generator, detached CMS `SignedData` (`/SubFilter /ETSI.CAdES.detached`, `SigningCertificateV2`), `PadesSigner::sign_pdf_with_certificate`, `PadesSigner::verify_pdf_with_chain`, and RFC 3161 `build_rfc3161_timestamp_req` / `parse_rfc3161_timestamp_resp`.
- **Anti-Aliased SDF Vector Glyph Rendering for OG Images (`yav-server`)**:
  - Replaced placeholder title bars in `og::generate_og_png` with a pure-Rust anti-aliased SDF vector stroke font renderer covering ASCII, Latin-1 diacritics, ligatures, measured word wrapping, rounded pill badges, shadows, and footer branding.
- **Secret Zeroization, Key Rotation & CHIPS Cookies (`yav-server`)**:
  - Wired already-locked `zeroize = "1.9.2"` to wipe secret buffers on `Drop` in `SessionSecret`, `SecretKeyring`, `JwtManager`, `OAuthConfig`, `Totp`, `VapidSigner`, `PresignedUrlSigner`, `AwsSigV4Signer`, and `RedisConfig`.
  - Added `SecretKeyring` (`SESSION_SECRET_PREVIOUS`) for zero-downtime session secret rotation and `SessionConfig::partitioned(true)` emitting CHIPS `; Partitioned` cookies alongside `; Secure`.
- **Performance, PDF Compression, SigV4 & Async Redis RESP2 (`yav-server`)**:
  - Added O(1)-memory-per-client `GcraRateLimiter`, doubly-linked O(1) LRU `SsrCache`, and `ComponentCache::get_or_render_async` single-flight coalescing.
  - Added multi-page A4 PDF pagination and zlib `/Filter /FlateDecode` (`PdfDocument::to_bytes_compressed` using already-locked `flate2`).
  - Added pure-Rust `AwsSigV4Signer` (`AWS4-HMAC-SHA256`) query-string presigned URLs for S3, R2, MinIO, and B2.
  - Added new 61st server module `yav_server::redis` (async RESP2 client over `tokio::net::TcpStream` with timeouts, single reconnect, `RedisCacheAdapter`, `RedisRevocationList`, `RedisDistributedLock`, and `RedisRateLimiter`).
- **Durable PostgreSQL Jobs, Cron, DLQ Dashboard & Observability (`yav-server`)**:
  - Added `PgJobQueue` (`FOR UPDATE SKIP LOCKED`, `enqueue_at`, `retry_or_dlq`, `yav_jobs_dlq`, `replay_dlq`), 5-field UTC `CronSchedule`, and CSP-safe `render_jobs_dashboard_html` / `jobs_dashboard_response` under `durable-jobs`.
  - Added atomic Prometheus latency histogram buckets (`yav_otel_span_duration_milliseconds_{bucket,sum,count}`), `OtelTracer::p95_ms`, `prometheus_handler`, `OpenApiSpec::from_routes`, and zero-CDN CSP-nonce `openapi_explorer_html`.
- **BM25 Search, CLDR Plurals & Formatting, WebSocket Reconnect & CLI Check (`yav-build`, `yav-core`, `yav-server`, `yav-cli`)**:
  - Added inverted-index Okapi BM25 ranking with HTML-escaped `<mark>` snippets (`FuzzySearchIndex::search_bm25`).
  - Added `PluralCategory`, `cldr_plural_category`, `I18n::plural_cldr`, `format_number`, `format_currency`, and `format_date_iso`.
  - Added tree-shaken `YAV_WS_RUNTIME_SCRIPT` (exponential backoff, jitter, heartbeat) and `validate_ws_handshake` (`Origin` + constant-time Bearer check).
  - Added `yav dev --check-only` to validate `package.yavml`, Tailwind CSS, and `cargo check --workspace --all-targets` without binding a port.

### Fixed

- Completed full P0–P3 workspace security, correctness, CSP nonce (`render_with_nonce`), error-handling, and docs audit fixes across 139+ files.
- Fixed Windows `sqlite:///C:/...` path stripping in `yav db diff` (`sqlite_url_to_fs_path`).
- Hardened `escape_style` and `Image::blur_data_url` to allow only strictly validated base64 raster data URIs (blocking SVG/HTML data URIs) and switched `Image::blur_placeholder(true)` to a CSS gradient.
- Restored `#[model(primary_key)]` field attribute support and `#[transactional]` context fallback in `yav-macros`, fixed `clippy::needless_bool` in `codegen.rs` (Rust 1.100), and cleared all workspace Clippy warnings under `-D warnings`.

### Changed

- Applied Dependabot updates from PR #7 (`actions/upload-artifact@v7` in `.github/workflows/ci.yml`) and PR #10 (`clap 4.6.10`, `hyper 1.13.1`, `serde 1.0.230`, `serde_json 1.0.157`, `tokio 1.55.0`, `sqlx 0.9.1`, `lettre 0.11.26`, `uuid 1.29.3`, `trybuild 1.0.128`), plus security/yank patches `cookie 0.18.4` (`RUSTSEC-2026-0594`), `url 2.5.9` (`RUSTSEC-2026-0592`), `libsqlite3-sys 0.40.0` (`RUSTSEC-2026-0459`), and `pin-project-lite 0.2.19`.

## [0.2.5] - 2026-12-14

### Added

- **Forms, Multipart Uploads, Auto-Binding & Session Fixation Protection (`yav-core`, `yav-ui`, `yav-server`, `yav`)**:
  - Implemented `axum::extract::FromRequest` for `MultipartForm` (preserving binary `UploadedFile` metadata and byte payloads up to 10 MB) and re-exported it in `yav_server` and `yav::prelude`.
  - Added `yav_core::FormFeedback`, `yav_server::{restore_form_feedback, provide_form_feedback}`, and `yav_ui::form::{FormGroup::bind, FormGroup::bound_input}` for automatic SSR inline field errors, `aria-invalid`, and preserved input values after PRG redirects.
  - Added `Session::rotate_id`, `Session::login_user`, and `Session::logout` to regenerate session IDs and mitigate session fixation attacks.
- **Database Introspection, Native PostgreSQL Runner, Eager Loading & LiveQuery Hooks (`yav-cli`, `yav-macros`)**:
  - Added `postgres` feature in `yav-cli` for native Rust execution via `PostgresDatabaseAdapter` in `yav db migrate` / `rollback` / `seed` (keeping `psql` fallback when disabled).
  - Upgraded `yav db diff` with live SQLite `PRAGMA table_info` schema introspection, automatic `UNIQUE INDEX` / `belongs_to` foreign-key & index generation, and advisory comments for orphan columns.
  - Added batch `Model::eager_load_<relation>` (`WHERE fk IN (...)` avoiding N+1 queries) and `LiveQuery` mutation hooks (`notify_table_change`, `notify_row_change`, `insert_live`, `update_live`, `delete_live`) to `#[derive(Model)]`.
- **Advanced `.yav` Routes, Automatic Streaming `loading.rs` & Diagnostics (`yav-macros`, `yav-server`)**:
  - `.yav` route frontmatter now registers `post` / `put` / `delete` / `patch` handlers directly in `auto_routes!`.
  - Added scoped `loading.rs` / `_loading.rs` streaming fallbacks via `BoxedHandler::with_streaming_loading` (`StreamingHtml` swap chunks).
  - Improved `.yav` macro compile errors with exact frontmatter/template starting line numbers via `split_frontmatter_with_lines`.
- **Asset Manifest Head Helper & CI Template Verification (`yav-build`, CI)**:
  - Added `AssetManifest::head_links_html` and `preload_links_html` for `<Head>` inclusion of fingerprinted production assets.
  - Expanded `.github/workflows/ci.yml` smoke test to check all starter templates (`minimal`, `saas`, `ai-rag`, `docs`).
- **Production-Grade SSG (`yav export`), Static Preview (`yav preview`) & Native Yav SEO Engine (`yav-core`, `yav-server`, `yav-build`, `yav-cli`)**:
  - Added native `RobotsMeta`, `ArticleMeta`, typed Schema.org `JsonLd` builders (`Organization`, `WebSite`, `WebPage`, `Article`, `BreadcrumbList`, `FAQPage`, `SoftwareApplication`), `SiteSeo` (`YavApp::seo`), fluent SEO helpers on `HtmlPage`, auto-canonical/OpenGraph/Twitter enrichment (`enrich_seo_head_tags`), crawler-ready PNG social card generation (`/_yav/og?format=png`, `generate_og_png`), `Sitemap` `xhtml:link` alternates & `image:image` tags, and `SitemapIndex`.
  - Fixed `YavApp::export_static` and added `export_static_with_options`, `ExportOptions`, `ExportReport`, `TrailingSlashMode`, and `.static_paths(...)` dynamic route expansion with bounded concurrency, full `Session`/`CsrfToken`/`State`/`Extension` injection (including `not_found_handler`), `/sitemap.xml` & `/robots.txt` file handling without directory collisions, and HTTP status / `Content-Type` filtering.
  - Upgraded `yav export` (`--release`, `--clean`, `--target generic|cloudflare|netlify|github-pages|vercel|s3`, `--trailing-slash dir|file`, `--jobs`, `--no-sitemap`, `--no-robots`, `--no-minify`, `--no-fingerprint`, `--strict`), running `AssetPipeline` before SSR export, computing SHA-256 CSP inline-script hashes for `_headers` / `vercel.json`, supporting `--base-url` subpaths, generating `.gz` precompressed HTML/XML, auditing broken links/runtime hazards, and updating `yav new` templates with native SEO defaults.
  - Added `yav preview` local static CDN server supporting clean URLs, `404.html`, `.gz` negotiation, `_headers`, and `_redirects`.
- **Full CLI Audit Fixes & Developer Experience Hardening (`yav-cli`, `yav-server`, `yav-build`)**:
  - `yav bench`: converted benchmark suite and `--http` loopback runner to native `async` inside `#[tokio::main]` (eliminating nested Tokio runtime panic) and implemented `--ssr`, `--router`, and `--escaping` flags.
  - `yav build --edge`: stopped forcing `--target wasm32-unknown-unknown` on standard `axum`/`tokio` apps, added explicit `--target <triple>`, implemented real proxy/asset edge shims, and honored `[build].public_dir` + `[assets].static_dirs` in `BuildPipeline`.
  - `yav docker` & `yav deploy`: replaced broken `/dev/tcp` Debian healthchecks with `curl`, compiled Tailwind in `deploy docker`, created `/app/data` owned by non-root user, removed weak `changeme-in-production` fallback, added `build.rs` + `tauri-build` to `deploy tauri`, and protected existing `docker-compose.yml` / `.dockerignore` with `--force`.
  - `yav db`: shared comment/dollar-quote/trigger-aware SQL splitter (`split_sql_statements`), added `_yav_migrations` DB-table sync for `status`/`migrate`/`rollback`, `--steps` on `rollback`, idempotent `seed.sql`, and nested-paren schema parsing in `diff`.
  - `yav routes`, `yav sitemap`, `yav check`, `yav pwa`, `yav dev`, `yav analyze`, `yav add`, `yav generate`, `yav doctor`, `yav test`, `yav workspace`, `yav migrate`, `yav run`, `yav ext`, and `yav docs`: AST (`syn`) method/model scanning, `--force` flags, `package.yavml` path awareness, `yav migrate <framework> --path` CLI parity, monorepo shared-package cache invalidation, and `docs/cli.md` alignment.

## [0.2.4] - 2026-12-07

### Added

- **Native SQLite CLI Migrations & Incremental AST `yav db diff` (`yav-cli`)**:
  - `yav db migrate`, `rollback`, and `seed` now execute SQLite SQL natively in Rust via `SqliteDatabaseAdapter` (`default = ["sqlite"]` feature in `yav-cli`), eliminating external `sqlite3` CLI dependencies.
  - `yav db diff` now parses `#[derive(Model)]` structs with `syn` (`#[model(table = "...")]`, `#[table("...")]`, `#[model(skip/unique/column)]`) and diffs against existing `migrations/*.sql` to emit incremental `ALTER TABLE ... ADD COLUMN ...` statements.
- **Full `yav new --template` Starters (`yav-cli`)**:
  - Upgraded `saas` (`CommandPalette`, `FormModal`, PRG `ValidatedForm`, `semantic_tokens_style()`), `ai-rag` (`SemanticChunker`, `VectorIndex`, `stream_text_sse`), and `docs` (`parse_markdown`, `SearchIndex`) into real compilable starter routes registered in `src/routes/mod.rs`.
- **Route Error Boundaries, `.yav` Middlewares & ORM Pagination (`yav-macros`, `yav-server`)**:
  - `auto_routes!` now supports scoped `error.rs` / `_error.rs` directory error boundaries (`BoxedHandler::with_error_boundary`) and wires folder middlewares/error boundaries onto `.yav` / `.rsx` route files.
  - Added `Model::paginate_query(page, per_page)` and `Model::paginate(db, page, per_page)` helpers to `#[derive(Model)]`.
- **Transport-Agnostic Dispatch & PRG Form Workflows (`yav-server`, `yav`)**:
  - Added `YavApp::dispatch_in_process` / `dispatch_router` (`InProcessResponse`) for zero-socket HTTP dispatch.
  - Added Post/Redirect/Get validation helpers (`ActionResponse::redirect_with_errors`, `flash_form_errors`, `restore_form_errors`).
- **Scoped Style Deduplication (`yav-core`)**:
  - `render_to_string` / `render_to_buf` now deduplicate `<style data-yav-scoped="...">` tags automatically when a `.yav` component renders multiple times on the same page.

## [0.2.3] - 2026-12-07

### Added

- **`.yav` Single-File Component Ergonomics (`yav-macros`)**:
  - Auto-import `yav::ui::prelude::*` (`*Props`) when importing `"yav/ui"` in `.yav` frontmatter, `<slot />` / `<slot></slot>` expansion to `{props.children.clone()}` (with auto-injected `children: Vec<Node>`), and `<style scoped>` deterministic `.yav-s-<hash>` namespacing.
- **Server Extractors & Persistent Jobs (`yav-server`)**:
  - Added `ValidatedForm<T>` (`FromRequest` using `FromFormData`), `CsrfToken` (`FromRequestParts` bound to `Session` + `SessionSecret`), and `PersistentJobQueue` / `PersistentJobRecord` backed by `DatabaseAdapter` with retry and dead-letter lifecycle.
- **UI Tokens & Interactive Composites (`yav-ui`)**:
  - Added `semantic_tokens_style()` (`--yav-surface`, `--yav-border`, `--yav-accent`, `--yav-fg`, `--yav-muted` for light & `.dark`), `CommandPalette` (`yav:hotkey="ctrl+k"`, `yav:toggle`, `yav:filter`), and `FormModal`.
- **Automatic `yav-ui` Tailwind Safelist (`yav-build`)**:
  - `TailwindManager::run_build` and `run_watch` now auto-generate `.yav/cache/yav-ui-safelist.html` so external `yav new` apps retain all `yav-ui` utility classes.
- **Developer Experience & CLI Commands (`yav-cli`)**:
  - `yav dev`: passive 24-hour crates.io update notifier (non-blocking, notifies without auto-updating) and browser error overlay on compilation failures (`notify_error` / `notify_clear_error`).
  - `yav db diff`: scans `src/**/*.rs` for `#[derive(Model)]` + `#[table("...")]` structs to generate timestamped `-- Up` / `-- Down` SQL migrations.
  - `yav check --zero-js`: enforces zero client-side JavaScript markers in `src/`.
  - `yav new --template <minimal|saas|ai-rag|docs>`: starter templates for new projects.

## [0.2.2] - 2026-12-02

### Improved

- **Isolated Ready URL Banner in `yav dev`**:
  - `yav dev` now probes the local application TCP port after spawning `cargo run` and prints the clickable `http://...` URL on its own clearly framed line only once the server is listening, preventing confusion with build logs.
- **SaaS Tracker Full-Bleed Dashboard Polish (`examples/saas-tracker`)**:
  - Streamlined `WorkspaceLayout` to a dedicated full-bleed left sidebar rail + clean top bar (removing duplicate desktop navigation) and added scoped `.yav-*` adaptive light/dark styling in `src/styles/app.css` without modifying `yav-ui`.

## [0.2.1] - 2026-12-02

### Added

- **SaaS & Enterprise UI Suite (`yav_ui::saas`)**:
  - 14 new accessible, dark-mode-ready server-rendered components with `rsx!` `<Tag />` JSX adapters (`*Props` + PascalCase constructors): `AvatarGroup`, `StatusDot`, `QuotaBar`, `KeyValueList`, `CopyField`, `TagInput`, `ColorPicker`, `AnnouncementBanner`, `NotificationCenter`, `ActivityFeed`, `PricingTable`, `TreeView`, `SplitButton`, and `Countdown` (bringing `yav-ui` to 117+ `Component` implementations across 58 modules).
- **Full-Stack SaaS Demo (`examples/saas-tracker`)**:
  - Scaffolded via `yav new saas-tracker` with `auto_routes!`, `.yav` Single-File Components (`LandingHero.yav`, `StackSpecs.yav`), `#[derive(FromFormData)]`, SQLite `#[derive(Model)]` + `#[transactional]`, Kanban LexoRank board, interactive Spreadsheet, CSV/PDF exports, GraphQL + SSE, and CSRF-enabled E2E coverage.
- **ORM, Server & CLI Completions**:
  - Real SQLite (`sqlx`) and PostgreSQL query execution for `#[derive(Model)]` (`find_by_id`, `find_all`, `insert`, `update`, `delete`, `count`, `QueryBuilder`) and real SQLite/Postgres transaction management in `#[transactional]`.
  - Real `ImageTransformPipeline::apply()` resizing/format conversion, GraphQL SSE subscriptions (`graphql_handler`), `PluginRegistry::on_error`, client-side `Spreadsheet` formula recalculation (`recalcSheet`), `yav build --edge`, `yav bench --http`, and `yav docs --serve`.

### Fixed

- **True 0 B JS Tree-Shaking (`YAV_MICRO_ACTIONS_SCRIPT`)**: Static SSR pages without `yav:*` micro-actions or UI actions now emit strictly `0 B` of client JavaScript.
- **Automatic `X-CSRF-Token` Forwarding**: `YAV_MICRO_ACTIONS_SCRIPT` (`yav:post`/`put`/`delete`) and `YAV_SIGNALS_RUNTIME_SCRIPT` (Kanban `yav:drop-url`) now automatically attach `X-CSRF-Token` from `<meta name="csrf-token">` or `input[name="_csrf"]`.
- **Cleaner `yav dev` Output**: Removed premature `Local:` URL before `cargo run` finishes compiling and replaced clickable `Live reload: http://...` with a non-clickable status indicator.

## [0.2.0] - 2026-11-29

### Added

- **HMR & Dev Engine**:
  - Smart incremental re-compilation with per-crate change detection (`detect_crate_from_path()`, targeting `cargo check -p`).
  - Enhanced Hot Module Replacement: cursor & selection save/restore, `<meta>` tag live synchronization, and smooth DOM morph opacity transitions.
- **Typed Server Actions & Model Macros**:
  - `#[server]` macro now automatically emits client-side JS fetch wrappers (`{fn_name}_fetch_js()`) for transparent type-safe server function calls.
  - `#[derive(Model)]` macro for declarative ORM models supporting `#[table]`, `#[primary_key]`, `#[has_many]`, `#[belongs_to]`, and `#[many_to_many]` relations with generated `{Struct}QueryBuilder`.
  - `#[transactional]` macro attribute for declarative database transaction management.
- **Auth & Enterprise Security**:
  - Unified authentication layer with `AuthConfig`, `AuthStrategy` (Session, JWT, Bearer), per-user rate limiting (`UserRateLimiter`), and fluent `AuthUser` builder.
  - Full OpenID Connect (OIDC) discovery and token verification (`validate_oidc_id_token` with `ES256`/`HS256`).
  - Cryptographic PAdES PDF digital signatures (`PadesSigner`, `PadesSignature` with ECDSA P-256 over `/ByteRange` tables conforming to ISO 32000).
- **Deployment & Multiplatform**:
  - `yav deploy` multi-target generators: Multi-stage production Dockerfiles, Docker Compose stacks, and AWS Lambda SAM serverless templates.
  - Multiplatform scaffolding for Tauri v2 desktop apps (`src-tauri/`), Mobile WebView bridges (`mobile/`), and Terminal UI runner (`src/bin/tui.rs`).
- **Real-Time, GraphQL & Resumable Uploads**:
  - Named topic WebSocket pub/sub broadcasting via `WsChannels`.
  - GraphQL engine enhancements: `GraphQlSubscriptions` for real-time data feeds, `DataLoader<K, V>` with `PendingBatch` for N+1 query elimination, and SDL schema parsing (`parse_sdl`, `schema_from_sdl`).
  - Resumable disk-spooled chunked uploads with `LocalStorageBackend`, `ImageTransformPipeline`, progress callbacks, and client-side upload script.
  - Modular plugin architecture with `YavPlugin` trait and `PluginRegistry` lifecycle integration in `YavApp`.
- **Frontend, Theming & i18n**:
  - Lazy hydration for WASM islands (`lazy()`), IntersectionObserver trigger directives, and inter-island event bus.
  - Design tokens and theme system: CSS custom properties emission, dark mode overrides, `ScopedStyle`, `ComponentVariants`, and `THEME_TOGGLE_SCRIPT`.
  - Complete internationalization suite: URL locale prefixing (`i18n_path()`, `extract_locale_from_path()`), RTL/LTR layout direction detection, ICU plural formatting, and source key extraction.
  - SSE streaming reader via `yav:ai-stream`, pre-rendering (`pre_render_node()`), and terminal UI rendering (`render_to_tui_lines()`, `render_to_tui_text()`).
  - Built-in Browser DevTools bridge via `__YAV_DEVTOOLS__`.
  - AI & RAG enhancements: `SemanticChunker`, `LocalHashEmbedder`, reciprocal rank fusion reranking (`rerank_hybrid`), and `CitedAnswer`.
- **CLI & Ecosystem Tooling**:
  - `yav generate admin`: Generates complete CRUD administration panel from scanned models.
  - `yav generate page --prompt <PROMPT> --route <ROUTE>`: AI-assisted page scaffolding.
  - `yav build`: New flags `--edge` (Wasm targets), `--size-opt` (binary size reduction), and `--tree-shake-icons` (prunes unused SVG icons at build time).
  - `yav analyze`: New `--bundle` size inspection, `--deps` visualization, and `--sbom` CycloneDX 1.5 JSON generation.
  - `yav doctor --fix`: Automated diagnosis with auto-fixing and `cargo audit` security scan integration.
  - `yav update --changelog`: Version upgrade changelog diff viewer.
  - `yav test`: Integrated testing flags `--e2e`, `--visual`, `--coverage`, and `--snapshot`.
  - `yav bench`: Automated SSR rendering and routing performance benchmarking suite.
  - `yav docs --serve`: Interactive component documentation server and live code playground.
  - `yav workspace`: First-class Cargo monorepo workspace orchestration (`init`, `list`, `build`, `check`).
  - `yav migrate`: Migration analyzer for Next.js, Leptos, and Actix-web projects.
  - CI Workflow: Added benchmark tracking and CycloneDX SBOM artifact publishing.

## [0.1.8] - 2026-11-28

### Fixed

- **HTML minifier**: moved tag detection before whitespace collapsing so `<pre>`
  content is preserved correctly.
- **`SignalScope::render()`**: replaced non-deterministic `serde_json::Map` with
  insertion-ordered `Vec` serialization for stable JSON output.
- **WASM island escaping**: `escape_script_json` now consistently uses `\u003C`
  escaping; test assertions accept both escape styles.
- **CSP handler**: fixed `csp_report_handler` import path from `middleware` to
  `security_audit`.
- **CSRF in dashboard example**: fixed `CsrfToken` construction (private field)
  by using the proper `from_session` API.
- **VS Code extension icon**: corrected reference from deleted
  `yav-document.png` to `yavml.png`.
- **`export_cmd.rs`**: fixed temporary value borrow lifetime issue.
- **Clippy**: removed redundant closure in `mount_mcp`, unused `escape_html`
  imports in `code_playground.rs` and `cookie_consent.rs`, renamed
  `router_script_with_nonce` to match the actual function name.

### Changed

- **Inline event handlers removed**: all built-in UI components now use
  delegated `data-*` attributes instead of inline `onclick` handlers, making
  the framework fully compatible with strict CSP policies.
- **`yav-icons` tests**: gated `minimal` and `system` family tests behind
  `#[cfg(feature)]` so default-features builds pass cleanly.
- **Dashboard CSRF test**: now performs a full round-trip (GET extracts session
  cookie + CSRF token → POST with real token succeeds).

### Removed

- `docs/limitations.md` and all references to it.
- `AUDIT-2026-11-13.md` and `IMPLEMENTATION-2026-11-15.md` (temporary reports).
- Large duplicate/unnecessary assets: full-resolution PNGs (SVGs retained),
  local Python scripts, `preview.html`, `ATTRIBUTION.md`, `requirements.txt`.
- `.workbuddy-ai/` directory.

### Documentation

- Updated all version references from `0.1.7` to `0.1.8`.
- Rewrote `README.md` documentation table (removed broken links).
- Updated `docs/icons.md`, `docs/opt-in-integrations.md`,
  `docs/seo-and-metadata.md`, `docs/production.md` to reflect current state.
- `CONTRIBUTING.md`: simplified documentation guidelines.

## [0.1.7] - 2026-11-20

### Fixed

- **`yav update` on Windows**: the CLI no longer tries to overwrite its own
  running `yav.exe`. It builds into a temporary Cargo root and atomically
  replaces the executable via `self_replace`; restart the shell to pick up the
  new binary. Cargo output is streamed instead of captured, so the multi-minute
  source build is no longer silent.
- A failed CLI install no longer aborts the project-dependency phase, and a
  second (identical) Git build is only attempted when the registry itself was
  unreachable — not when compilation failed.
- Offline behaviour: the framework version check no longer falls back to the
  CLI version and is honestly reported as skipped; `--force` can no longer
  downgrade project dependencies, and an unparsable remote version is rejected.
  Manifest updates never downgrade and now understand `[dependencies.yav]`,
  `[target.'cfg(...)'.dependencies]` and `yav.toml`.
- Project updates now refresh only changed Yav crates (`cargo update -p`) instead
  of bumping every dependency with a blanket `cargo update`; project detection
  parses `Cargo.toml` rather than searching for the substring `yav`.
- Unparsable registry versions no longer count as available updates, single-quoted
  TOML strings and quoted `[dependencies.'yav']` tables are handled, and Clap now
  rejects `--self`/`--git` combined with `--project` instead of silently doing
  nothing.
- CLI contract tests: the stale hardcoded `0.1.5` version expectation is gone,
  and new tests cover update flags/aliases, conflicting scopes and offline,
  read-only `--check`.
- **HTTP integration tests proxy isolation**: `crates/yav-server/tests/http_integration.rs`
  now configures `.no_proxy()` on the test client, preventing spurious `400 Bad Request`
  failures caused by environment/system HTTP proxies intercepting loopback connections.
- **Rustdoc intra-doc links**: Cleaned up ambiguous and unresolved links in
  `yav-build`, `yav-icons`, `yav-macros`, `yav-server`, and `yav` facade.

### Changed

- Bump workspace and crate versions to `0.1.7`.
- Synchronized `examples/dashboard/Cargo.lock` and `test-app/Cargo.lock` with workspace dependencies.
- `docs/cli.md`, `docs/getting-started.md` now describe
  the real self-update flow, its build time, the absence of prebuilt binaries and
  the one-time manual install required for `0.1.5`/`0.1.6` binaries on Windows.
- `SECURITY.md` now lists `0.1.7` as the supported version and records the
  `rust-version` metadata fix as historical rather than pending.

## [0.1.6] - 2026-11-17

Audit remediation release.

### Security

- **WASM Island CSP Nonce**: `WasmIsland` now supports CSP nonces via
  `.with_nonce(...)`, generating `<script nonce="...">` tags to comply with
  strict Content-Security-Policy rules without requiring `unsafe-inline`.
- **Federation Proxy Hardening**: `FederationGateway::proxy_request` client
  builder now configures `.no_proxy()` to prevent local proxy environments from
  intercepting internal microservice calls. `fetch_and_stitch_slot` detects
  upstream HTTP error codes (`status >= 400`) and properly triggers the slot's
  fallback HTML.
- **PPR Memory Bounds**: Added hard capacity limits and automatic eviction to
  `SHELL_CACHE` (1024 shells) and `ComponentCache` (`with_capacity(1024)`),
  preventing unbounded memory growth under high concurrency.
- **PPR XSS**: PPR swap scripts now serialise slot HTML through
  `streaming::escape_js_string_literal` and `render_complete` injects the
  request CSP nonce, matching the streaming path. Regression tests cover
  `</script>` breakout in both paths.
- **Web Push SSRF**: `send_notification` now rejects unsafe endpoints before
  signing (https-only, no userinfo/fragment/control chars, no private,
  loopback, link-local or multicast hosts, DNS results checked), disables
  redirects and applies a 10 s timeout. VAPID claims are built with
  `serde_json::json!` instead of `format!`.
- **RFC 8291**: two-stage HKDF derivation now binds the 16-byte salt, uses the
  correct empty context for CEK/nonce expansion and the RFC 8188 `0x02`
  last-record delimiter. Previously the salt was written to the header but
  never used, making the payload undecryptable by real push services.
- **CSP**: removed the scheme-wide `https:` script source and hardened the
  nonce-less fallback to `script-src 'self'` only.
- **WebAuthn**: `finish_authentication` (no signature verification) is no
  longer public; only `finish_authentication_with_signature` is exposed.
- **Federation**: `forward_auth` defaults to `false`, upstream hosts require an
  explicit allowlist, and stitched fragments are sanitized by default.
- **Escaping**: `srcdoc` is double-escaped, `srcset` is validated URL-by-URL,
  `style` is filtered, and JSON-LD data blocks encode `<`, `>`, `&` and JS
  line separators. `org_chart` now uses `escape_url` for `img src`.
- **Flash cookies**: legacy payloads without an expiry are rejected; flash
  secret resolution mirrors `YavApp` (one ephemeral CSPRNG secret, no panic).
- **CSRF**: production no longer silently falls back to the hardcoded
  development secret when `SESSION_SECRET` is missing.
- **OpenAPI docs**: the Scalar/Swagger pages are now genuinely self-contained
  static HTML (no CDN bundles, no JavaScript).
- **GraphQL playground**: `graphiql_html(endpoint)` no longer interpolates the
  endpoint directly into `fetch('…')`. It is now serialised through
  `streaming::escape_js_string_literal` (JSON string literal with `<`, `>`,
  `&`, `/` and U+2028/U+2029 escaped), preventing `</script>` breakout and JS
  injection. Regression tests cover both a normal and a hostile endpoint; the
  module docs now say it is a hand-written page, not GraphiQL 3.x.

### Changed

- **Concurrent federation slots**: `FederationGateway::fetch_and_stitch_slots`
  fetches all upstream fragments in parallel with `join_all` and stitches them
  in declaration order. `fetch_fragment` was extracted from
  `fetch_and_stitch_slot` so both paths share identical fallback and
  sanitization semantics. Verified by a barrier-based test against a local TCP
  server: a sequential implementation would time out.
- **Opt-in automatic HTTP tracing**: `YavApp::otel(true)` layers
  `otel_tracing_middleware` outermost, producing one `SERVER` span per request
  in `global_tracer()` and echoing W3C `traceparent`. Off by default, so no
  existing application gains headers. Covered by real-TCP integration tests
  for both the enabled and default states. DB, AI and outbound calls still
  require explicit spans.
- **Dev server shutdown handle**: the cloneable `ReloadShutdown` handle
  (`ReloadServer::shutdown_handle()`) stops the SSE listener via a `watch`
  channel; `yav dev` invokes it on Ctrl+C and the port is released.
  Covered by a test that rebinds the port after shutdown.
- **`yav new --check`**: verifies the generated project with `cargo check`
  before reporting success and exits non-zero on failure. Without the flag the
  success message now says "(not compiled)" instead of implying the project
  builds. Opt-in because scaffolding resolves `yav` from the registry.
- **PPR documentation corrected**: the `ppr.rs` module doc still claimed slots
  resolve sequentially; it now describes the concurrent `join_all` /
  `FuturesUnordered` behaviour that has shipped since 0.1.6. Two barrier-based
  tests prove concurrency on both the composed and streaming paths.
- **CLI `yav test` Passthrough Arguments**: `yav test` now accepts trailing arguments and filters (`#[arg(trailing_var_arg = true, allow_hyphen_values = true)]`), forwarding them verbatim to `cargo test` (e.g. `yav test my_filter`, `yav test -p yav-core`, `yav test -- --nocapture`). Previously, `Commands::Test` took zero arguments and rejected any options or filters with `unexpected argument`.
- **PPR Concurrent & Out-of-Order Slot Resolution**: `render_complete` now
  resolves dynamic slots concurrently in parallel via
  `futures_util::future::join_all`. `into_streaming_response` resolves and
  streams dynamic slots concurrently and out-of-order via `FuturesUnordered` +
  bounded `mpsc::channel`, swapping dynamic slots on the client as each one
  completes without blocking on slower sibling slots.
- **AI Real-time Token Streaming & Bounded RAG**: `stream_text_channel` and
  `stream_text_stream` in `yav-server::ai` now stream tokens in real-time
  directly from asynchronous LLM channels or streams (OpenAI, Anthropic, Ollama)
  without pre-buffering all chunks into memory. `VectorIndex` now supports
  `with_capacity` bounding and uses $O(N + K \log K)$ partial selection search.
- **Truthfulness**: `EmbeddedDatabaseAdapter` / `LocalLlmAdapter` are now
  `MockDatabaseAdapter` / `MockLlmAdapter` (deprecated aliases kept); they
  return explicit errors instead of fake `Ok(1)` / fabricated completions.
  The metrics dashboard reads real counters from `global_tracer()`; values
  that are not instrumented are `0`, never invented. `MockServer::delay_ms`
  is actually applied. VAT now covers all 27 EU states with exact integer
  arithmetic. `ImagePipeline` and `AppState` now exist as documented.
- **Build**: `reqwest` uses `default-features = false` (no OpenSSL/native-tls
  beside rustls); unused `hyper`/`tracing-subscriber` deps, the duplicate
  `serde` feature and the no-op `full` feature were removed;
  `futures-util` is centralised; `panic = "abort"` removed from release.
- **CI**: `--locked` / `--all-targets` everywhere, all-features tests, doc
  tests, `cargo doc --lib` (Linux runner only, see Fixed), a check that icon
  licenses are packaged, an MSRV metadata check, `cargo-audit --locked`,
  plus `rustfmt.toml`, `clippy.toml`, `deny.toml` and Dependabot config.
- **Documentation**: README rewritten as a plain, developer-facing document
  with no emoji and no marketing superlatives, but with a real pitch and five
  Mermaid diagrams (maturity tiers, five-step mental model, request lifecycle,
  RSX compile/render path, crate map). Added a short "why this exists"
  section, a side-by-side comparison with bare Axum / typical JS full-stack,
  an explicit target audience and non-audience, an annotated Quick Start, and
  a concrete RSX-to-escaped-HTML example. It states feature maturity
  explicitly and keeps the crates.io metadata caveat; all Rust snippets were
  compile-checked against `examples/dashboard`. `SECURITY.md`,
  `CONTRIBUTING.md`, `CHANGELOG.md` and `docs/security.md` no longer claim
  CSRF is opt-in or that `SESSION_SECRET` aborts startup; API examples use
  real signatures; false GraphiQL/AVIF/multi-region claims corrected.
  Restored the sense of scale the earlier
  draft lost: the README now opens with a real screenshot of
  `examples/dashboard` and, under "What else is in the box", states the shipped
  footprint — 82 UI components across 56 modules, 8 themes, a ~1,900-icon
  classic set (~13,600 behind `full-icons`), and 57 server modules — followed
  by a grouped catalogue that names all 82 `yav-ui` components by category. All
  counts were verified against the source; no emoji or marketing superlatives
  were reintroduced.

### Fixed

- Both Clippy `-D warnings` failures (`render.rs` doc-comment blank line,
  `overlay.rs` redundant reference) and three new lints introduced by the
  security work.
- `docs/cli.md` duplicate section number, `docs/production.md` obsolete
  "parallel slot hydration", `docs/architecture.md` crate attribution,
  VS Code extension URL/version, and hardcoded Windows paths in asset scripts.
- **Doctests**: the 10 previously ignored examples in `yav` are now
  `rust,no_run` and compiled by CI (15 compiling doctests in that crate). Two
  that did not compile were repaired instead of hidden: `TiltPlate` used a
  non-existent `glare` prop (real field: `spotlight`), and the
  `export_static` snippet was an uncontextualised fragment (now a full
  `#[tokio::main]` example with real handlers). The 11 `yav-macros` examples
  remain explicitly `ignore`d with the structural reason documented in the
  crate docs: a proc-macro crate cannot resolve the
  `yav` facade or the consuming project's template/route files from its own
  doctest environment. Real compiled macro coverage lives in `yav`'s docs.
- **rustdoc**: fixed the unresolved `CsrfConfig::disabled` link introduced by
  the CSRF documentation update. `cargo doc` now runs with `--lib` and only on
  the Linux CI runner: the `yav` bin/lib name collision plus `Card`/`card`
  style UI pairs produce case-only filename collisions on Windows/macOS.
- `test-app` release profile no longer uses `panic = "abort"` (aligned with
  the workspace profile).
- The `examples/dashboard` test now reflects CSRF being enabled by default:
  an unprotected `POST /settings` is asserted to return `403`, while the same
  handler returns `200` when `CsrfConfig::disabled()` is applied explicitly.
  `examples/dashboard/Cargo.lock` and `test-app/Cargo.lock` were regenerated
  offline so both demo projects build with `--locked`.
- Stale claims removed from `docs/architecture.md` and `docs/production.md`
  (GraphiQL 3.x, AVIF output, parallel federation slots) and from the 0.1.5
  changelog entry (CSRF described as "opt-in").

## [0.1.5] - 2026-11-08

Security-hardening, "truthfulness" and feature-completeness release. The
guiding rule for this version was rule 12 of the specification: **a command or
feature must never report success when it did not actually do the work.**

### Added

- Opt-in roadmap integrations in `yav_server::roadmap`: real SQLite/PostgreSQL
  adapters and executable migrations (`sqlite`, `postgres`), Moka tagged cache
  (`tagged-cache`), durable SQL-backed job queue (`durable-jobs`), SMTP transport
  (`smtp`), object-storage adapter (`object-storage`), OpenAI-compatible HTTP
  LLM client (`http-llm`), Garde validation (`validation`), JSON Schema/TypeScript
  helpers (`schema-codegen`), OAuth2 token exchange with PKCE (`oauth`),
  Argon2id hashing (`argon2`), OTel SDK exporter (`otel-sdk`), plus build-side
  accessibility linting, advanced Markdown rendering and Fluent i18n.
- Every shipped integration is now reachable from the `yav` facade: the
  `sqlite`, `postgres`, `durable-jobs`, `tagged-cache`, `validation`,
  `schema-codegen`, `smtp`, `argon2`, `oauth`, `otel-sdk`, `object-storage`,
  `http-llm`, `a11y`, `markdown`, `i18n-advanced` and `icon-minify` features
  are forwarded to their owning crates, with `all-integrations` as a CI bundle.
  `yav::server::roadmap` is re-exported. Unused optional dependencies
  (`scraper`/`syntect`/`pulldown-cmark` in `yav-server`, `cargo_metadata` in
  `yav-build`, `openidconnect`, `tracing-opentelemetry`) were removed so no
  feature links a crate it does not use.
- [`docs/opt-in-integrations.md`](docs/opt-in-integrations.md): feature names,
  real entry points, required configuration and the exact boundaries of each
  opt-in integration.
- First-party contract tests: HTTP snapshots with `axum-test`/`insta`, CLI
  process tests with `assert_cmd`, property-based escaping test with `proptest`,
  and a `trybuild` pass fixture.
- [`docs/competitive-roadmap.md`](docs/competitive-roadmap.md): code-based
  inventory of current capabilities, prioritized feature gaps, concrete Rust
  dependency candidates with checked versions, and opt-in Cargo feature layout.
- Real ES256 / P-256 WebAuthn assertion verification, including a COSE_Key
  CBOR decoder (including negative integer labels) in `yav-server::passkeys`.
- Real ES256 ECDSA VAPID signing and **RFC 8291 `aes128gcm` payload encryption**
  in `yav-server::web_push`, plus actual HTTP delivery of push messages via
  `reqwest` (respecting `410 Gone` / `404` subscription expiry).
- Real HTTP reverse proxying in `yav-server::federation`
  (`proxy_request`, `fetch_and_stitch_slot`) with per-request timeouts and
  fallback HTML.
- Real OTLP/HTTP JSON export to a collector in `yav-server::otel`
  (`export_otlp_http`), in addition to the existing OTLP JSON payload builder
  and Prometheus exposition.
- `Web Push`, federation and OTLP documentation now states exactly what is
  implemented; GraphQL and AI/RAG modules are explicitly labelled as
  lightweight / experimental in their module docs.
- Icon licensing: `crates/yav-icons/LICENSE-LUCIDE` (ISC),
  `LICENSE-MYNAUI` (MIT), `LICENSE-PHOSPHOR` (MIT) and `NOTICE.md` are now
  shipped with the published crate.
- `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`.
- `.env.example` documenting the environment variables used by the framework,
  and `.gitignore` entries for large local artifacts (`promo-video/`,
  `assets/logos/`, raw upstream icon downloads).
- **JWT claim validation**: `JwtValidation` plus `JwtManager::verify_with_config`
  and `verify_at` now enforce `nbf`, `iss`, `aud`, optional future-`iat`
  rejection and configurable leeway (`JwtClaims` gained `nbf`/`iss`/`aud`).
- **CSRF middleware**: enabled-by-default `CsrfConfig` / `csrf_middleware` /
  `YavApp::csrf_protection` validate a session-bound token on unsafe methods,
  from the `x-csrf-token` header or the `_csrf` URL-encoded form field, with
  constant-time comparison, safe-method pass-through and path exemptions.
- `MarkdownEditor::preview_html` now sanitizes caller HTML with a tag/attribute/
  URL-scheme allowlist; `preview_html_trusted()` is the explicit raw escape hatch.
- Negative security tests for JWT claims, CSRF rejection, static-export path
  traversal (percent-encoded, backslash, drive-letter, reserved device names)
  and Markdown preview injection.
- **Real CLI integration tests** in `crates/yav-cli/tests/cli_integration.rs`:
  they spawn the built `yav` binary and assert exit codes and generated files
  (`--version`, help, unknown subcommand, `doctor` failure, `db seed` without
  `DATABASE_URL`, `--ts --openapi` codegen, `icon info`, route traversal).
  Uses only `std::process::Command` so the suite works offline.
- **Macro expansion-level negative tests** in `yav-macros` (`parser`,
  `component`, `form_derive`): mismatched/unclosed RSX tags, `self` receivers,
  destructured props, tuple structs and enums are asserted to produce
  `compile_error!`-equivalent errors, without a `trybuild` dependency.
- **Real end-to-end HTTP integration tests** in
  `crates/yav-server/tests/http_integration.rs`: a live Axum server on an
  ephemeral loopback port plus `reqwest` requests, verifying security headers
  and resolved CSP nonces, ETag / `If-None-Match` → 304, CSRF rejection of
  missing/wrong tokens, CSRF acceptance with the form body preserved, and the
  built-in health endpoints.

### Changed

- **Icon feature gates**: `yav` now compiles only the Classic family by
  default (~1,900 variants) instead of all ~13,600. Added `full-icons` plus
  the existing `minimal-icons` / `system-icons` switches; the dashboard and
  `test-app` examples opt into `full-icons` so their three-family demos keep
  working. `ICON_COUNT` now reflects the compiled feature set.
- `yav-cli` explicitly enables all three `yav-icons` families, so `yav icon
  search|list|info` works when the CLI is built/published on its own rather
  than silently shipping an empty catalog.
- **CLI commands now fail honestly**: `yav export` propagates SSR failures
  instead of emitting a placeholder page; `yav db` errors when `DATABASE_URL`
  or the DB client is missing and `yav db seed` actually executes the seed
  SQL; `yav doctor` exits non-zero when a critical tool is missing;
  `yav update` reports network/checksum failures instead of printing
  "up to date".
- `yav generate` respects `--ts`, can emit TypeScript and OpenAPI in one run,
  and generates **OpenAPI 3.1** documents. `yav codegen --ts --openapi
  --output X` now writes X (TypeScript) plus `X.openapi.json` instead of
  letting OpenAPI silently overwrite the TypeScript file.
- Hardcoded `v0.1.4` / `0.1.4` strings removed from crate doc headers, the
  generated starter page (now injected from `CARGO_PKG_VERSION`), OTLP scope
  version, and documentation examples.
- **MSRV corrected to Rust 1.88** (was a fictional `1.75`) and enforced by a
  new CI job. Verified with `cargo +1.88.0 check --workspace --locked`;
  `Cargo.lock` v4 and the locked `image` / `icu` / `encoding_rs` releases make
  1.75, 1.78 and 1.85 impossible without pinning older dependencies.
  `docs/getting-started.md` and `CONTRIBUTING.md` now state the real floor.
- `yav run` shell-escapes user arguments (prevents command injection).
- `yav dev` uses checked port arithmetic, watches `Cargo.toml`, `Cargo.lock`
  and Tailwind config, and propagates Tailwind download failures.
- Tailwind binary downloads now verify a SHA-256 checksum; a missing
  checksum is an error, not a warning, and versions are strictly validated.
- Generated deployment units (systemd / Docker) no longer contain a
  hardcoded `SESSION_SECRET`.
- `yav-core::wasm::with_params` validates its parameter as JSON and escapes
  `</script` sequences before embedding it in inline JS.
- Production error responses no longer leak internal messages or disk paths.
- Documentation: all 22 `file:///` links replaced with relative links,
  version references unified on 0.1.5, incorrect "Blake3 ETag",
  "QR Version 2 / 25x25" and "parallel federation slots" claims corrected.

### Fixed

- CBOR negative-integer decoding (`-1 - arg`, not `arg - 1`) for COSE keys.
- QR code generation is now backed by the `qrcode` crate (full ISO/IEC 18004
  with error correction) and image optimisation by the `image` crate.
- Code playground no longer fabricates a "simulated successful execution"
  result when no run endpoint is configured.
- Session cookies, CSP nonces, open redirects and header injection handling
  hardened across the server middleware stack.
- `export_static` no longer "sanitizes" paths with `replace("..", "")`; it
  decodes percent-escapes, normalises Windows separators and **rejects**
  unsafe route paths outright.
- PBKDF2 now reuses a single HMAC instance (`finalize_reset()`) instead of
  rebuilding the key schedule on every iteration.

## [0.1.4] - Previous

- 8 built-in themes, zero-JS interaction attributes, view transitions,
  streaming SSR and the initial `yav-ui` component set.

## [0.1.0] - Initial

- First public workspace: `yav`, `yav-core`, `yav-macros`, `yav-router`,
  `yav-server`, `yav-ui`, `yav-icons`, `yav-cli`, `yav-build`.
