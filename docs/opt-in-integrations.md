# Opt-in integrations

Status: shipped in `v0.3.1` (published on crates.io), off by default.  
Date: 2026-12-28.

The default `yav` build still links only the small dependency set needed for
server-rendered HTML. The integrations added from the
[competitive roadmap](competitive-roadmap.md) are compiled only when their
Cargo feature is enabled. None of them activate themselves at runtime, and
none of them pretend a service is available when it is not configured.

## Enabling them

Features can be enabled on the facade crate. `all-integrations` is a convenience
bundle for validation and CI, not a recommended production default.

```toml
[dependencies]
yav = { version = "0.3.1", features = ["sqlite", "validation", "smtp"] }
```

```bash
# Compile and run every gated test
cargo test --workspace --all-features --locked
```

The underlying modules are always reachable through
`yav::server::roadmap::<module>` (or `yav_server::roadmap::<module>` when
depending on `yav-server` directly). A submodule exists only if its feature is
enabled; the `roadmap` module itself is always present and may be empty.

## Server features

| Feature | Module | Main entry points | What it actually does |
|---|---|---|---|
| `sqlite` | `roadmap::persistence` | `SqliteDatabaseAdapter::connect` | Real pooled `sqlx` SQLite connection; `execute`, `query_rows` and `health_check` run SQL. |
| `postgres` | `roadmap::persistence` (`yav_server::spawn_postgres_notify_bridge` re-export) | `PostgresDatabaseAdapter::connect`, `spawn_postgres_notify_bridge` | Same adapter contract against PostgreSQL plus multi-node `LISTEN/NOTIFY` live-query bridge. |
| — | `roadmap::persistence` | `Migrator::apply_all_with`, `Migrator::rollback_last_with_adapter` | Executes discovered SQL migrations through any `DatabaseAdapter`, verifies checksums and journals applied versions. Available without a Cargo feature. |
| `tagged-cache` | `roadmap::persistence` | `MokaCacheAdapter::new` | Bounded `moka` cache with per-entry TTL and tag-based invalidation. Process-local. |
| `durable-jobs` | `roadmap::jobs` (`yav_server::AsyncJobQueue` re-export) | `AsyncJobQueue`, `SqliteJobQueue::{ensure_schema, enqueue, try_claim, ack, retry}` | SQL-backed `yav_jobs` / `yav_jobs_v2` tables with attempts, `run_at`, claim ownership, and native `BIGINT`/`INTEGER` indexing. Errors are propagated, never swallowed. |
| `validation` | `roadmap::validation` | `validate_with_garde`, `ValidatedForm` | Converts a `garde::Report` into the existing `FormErrors` type. |
| `schema-codegen` | `roadmap::schema` | `json_schema`, `ts_type`, `ts_declarations` | Emits JSON Schema and TypeScript declarations for a Rust type. Helpers only; no automatic type discovery. |
| `smtp` | `roadmap::email` | `SmtpMailAdapter::new`, `from_env` | Real `lettre` SMTP delivery over implicit TLS (465) or STARTTLS. Reads `YAV_SMTP_RELAY`, `YAV_SMTP_PORT`, `YAV_SMTP_FROM`, `YAV_SMTP_USERNAME`, `YAV_SMTP_PASSWORD`. |
| `argon2` | `roadmap::security` | `Argon2Hasher::{hash_password, verify_password}` | Argon2id PHC strings. |
| `oauth` | `roadmap::oauth` | `OAuthTokenClient::{new, authorization_url, exchange_code, userinfo}` | Authorization URL with CSRF state and PKCE S256, real token exchange, and a Bearer-authenticated userinfo call. |
| `otel-sdk` | `roadmap::otel` | `otlp_exporter`, `tracer_provider`, `install_propagator` | OTLP/HTTP span exporter, batch tracer provider with `service.name`, and the W3C Trace Context propagator. |
| `object-storage` | `roadmap::storage` | `ObjectStoreAdapter::new` | Wraps a caller-supplied `object_store::ObjectStore` for `put`/`get`/`delete`. |
| `http-llm` | `roadmap::llm` | `HttpLlmAdapter::new`, `from_env` | Calls an OpenAI-compatible `/v1/chat/completions` or `/v1/embeddings` endpoint through the existing `reqwest` dependency. Requires `YAV_LLM_API_KEY` (`YAV_LLM_BASE_URL` optional). |
| `redis-tls` | `redis` | `RedisConfig::parse_url("rediss://...")`, `RedisPool` | Native `tokio-rustls` + `webpki-roots` TLS support for `RedisClient`, `RedisPool`, and `RedisPubSub`. |
| `redis-fred` | `redis_fred` | `FredRedisAdapter` | Pooled `fred 10.1` Redis client with `rustls-ring`, cluster/sentinel, RESP3, and `AsyncCacheAdapter` / `AsyncLockBackend`. |
| `avif` | `image_opt`, `image_pipeline` | `OutputFormat::Avif`, `encode_avif_rgba` | Pure-Rust AVIF encoding powered by `ravif 0.13` (`rav1e`) with automatic `Accept: image/avif` negotiation. |
| `webp-lossy` | `image_opt` | `OutputFormat::WebP` | Lossy WebP encoding via `webp 0.3` (`libwebp`) when `quality < 100`, lossless at `quality == 100`. |
| `webauthn` | `passkeys_webauthn` | `WebAuthnRelyingParty` | Full W3C WebAuthn Level 2/3 attestation, discoverable/resident keys, and conditional UI via `webauthn-rs 0.6`. |
| `svg-raster` | `og` | `render_svg_to_png` | Full SVG-to-PNG rasterization via `resvg 0.51` (`usvg` + `tiny-skia` + system `fontdb`). |
| `ttf-fonts` | `og` | `draw_text_ttf` | Anti-aliased TrueType/OpenType text rendering onto RGBA buffers via `ab_glyph 0.2`. |
| `html5-sanitizer` | `federation` | `sanitize_upstream_fragment` | Delegates fragment sanitization to `yav_build::sanitize_html5` (`ammonia 4.2` + `html5ever`/`scraper` fallback). |
| `markdown` | `content` | `parse_content_entry`, `load_collection` | Renders Content Collections with `pulldown-cmark` GFM instead of the zero-dep fallback renderer. |
| `durable-jobs-sqlite` / `durable-jobs-postgres` | `roadmap::jobs` | `AsyncJobQueue`, `SqliteJobQueue`, `PgJobQueue` | Split backend features so PostgreSQL deployments no longer pull `sqlx/sqlite`; `AsyncJobQueue` uses native `BIGINT`/`INTEGER` columns and direct B-tree indexing. |

## Build, core, icons and CLI features

| Feature | Crate | Main entry points | What it actually does |
|---|---|---|---|
| `a11y` | `yav-build` | `lint_html`, `lint_report_html`, `sanitize_html5` | Static HTML checks for `img-alt`, `button-name`, `input-label`, `link-name`, `html-lang`, plus iterative HTML5 sanitizer fallback. |
| `ammonia` | `yav-build` | `sanitize_html5` | Switches `sanitize_html5` to the `ammonia 4.2` browser-grade HTML sanitizer. |
| `tantivy-search` | `yav-build` | `TantivySearchIndex` | Full-text BM25 inverted search engine (in-memory or on-disk) powered by `tantivy 0.27`. |
| `markdown` | `yav-build` | `render_markdown`, `highlight_code` | GFM rendering through `pulldown-cmark` with raw HTML disabled, plus `syntect` highlighting. |
| `i18n-advanced` | `yav-core` | `FluentCatalog::{new, format}`, `choose_plural` | Fluent message catalogs with typed arguments; minimal plural rules for en/fr/de/es. |
| `icon-minify` | `yav-icons` | `allowed_icon_names`, `is_allowed` | Deterministic build-time allowlist hook exposed by `build.rs`. |
| `dx-inspect` | `yav-cli` | `dx::workspace_summary` | Prints a `cargo metadata` workspace summary at CLI startup. |
| `lsp-tower` | `yav-cli` | `yav lsp --tower` | Async `tower-lsp-server 0.23` (`tower 0.5`) LSP transport reusing core completions, hover, `textDocument/definition`, and diagnostics. |

## `yav-ui` additive feature groups

`yav-ui` defaults to `full` for backwards compatibility. Downstream crates can opt into minimal builds via `--no-default-features --features core` and add only the families they render (every module and re-export in `crates/yav-ui/src/lib.rs` is gated by `#[cfg(feature = "...")]`):

| Feature | Enables | Included module families |
|---|---|---|
| `core` | `[]` | `button`, `card`, `command`, `cookie_consent`, `cursor`, `devtools`, `feedback`, `floating`, `font`, `image`, `islands`, `layout`, `meta`, `motion`, `navigation`, `overlay`, `spotlight_tour`, `stepper`, `theme`, `toast` (`utils` is always available) |
| `forms` | `core` | `form`, `form_builder`, `input`, `signature_pad`, `widgets` |
| `data` | `core` | `ai_filter_bar`, `calendar`, `carousel`, `code_block`, `data`, `datagrid`, `image_compare`, `json_tree`, `kanban`, `log_viewer`, `pdf_viewer`, `spreadsheet`, `terminal`, `timeline`, `virtual_list` |
| `charts` | `core` | `audio_waveform`, `charts`, `charts_advanced`, `flow_canvas`, `gantt_chart`, `hex_grid`, `org_chart`, `vector_map` |
| `editors` | `core` | `code_playground`, `markdown_editor`, `media_diff`, `media_recorder`, `rich_editor`, `whiteboard` |
| `saas` | `core`, `forms`, `data` | `saas` (16 workspace/billing/productivity components & props) |
| `experimental-3d` | `core` | `model_viewer_3d` |
| `full` *(default)* | all above | Every `yav-ui` module |

## Boundaries that still apply

- **`object-storage` does not construct a backend for you.** `yav-server`
  declares `object_store` with `default-features = false`, so cloud and `fs`
  features must be enabled in the application crate, which then passes an
  `Arc<dyn ObjectStore>` to `ObjectStoreAdapter::new`. `from_url` returns an
  explicit error instead of inventing a URL. `presign_put` fails explicitly on
  backends that cannot presign.
- **`otel-sdk` is not full auto-instrumentation.** It installs the propagator
  and builds a provider. The application must still register the provider
  globally, attach a `tracing_opentelemetry` layer to its subscriber, and bridge
  the existing `traceparent` middleware into SDK span contexts. The zero-SDK
  helpers in `yav::server::otel` remain unchanged.
- **`tagged-cache` is process-local.** It is not a distributed cache and does
  not coordinate invalidation across nodes.
- **`oauth` & OIDC:** In addition to OAuth2 token exchange, full OIDC discovery and `id_token` verification (`ES256`/`HS256`) is built into `yav_server::auth::validate_oidc_id_token`.
- **`icon-minify` performs compile-time allowlist pruning** when
  `YAV_ICON_ALLOWLIST` is non-empty, omitting unlisted icons from the compiled
  `IconData` slices.
- **`schema-codegen` + `yav generate`** emit `schemars` / `ts-rs` schemas in
  application code and scan `#[derive(Serialize/Deserialize/ApiSchema/TS/JsonSchema)]`
  structs into `types.d.ts` and `openapi.json` via `yav generate`.
- **`a11y` is a static rule set**, not an automated WCAG audit or a keyboard
  test runner. `i18n-advanced` wraps `fluent-bundle`, while the built-in
  `yav_core::i18n` covers CLDR cardinal plural rules (`en`, `de`, `es`, `it`,
  `pt`, `nl`, `fr`, `ja`, `zh`, `ko`, `pl`, `ru`, `uk`, `ar`), Swiss/Indian
  number grouping, 3-decimal ISO currencies, and ordinal suffixes.
- **`http-llm` needs network access and a key.** With no key it returns an
  error; there is no mock model.

For the reasoning and dependency versions behind these additions, see the
[competitive roadmap](competitive-roadmap.md).

## Built-in Zero-Dependency & Already-Locked Capabilities

The following capabilities ship directly inside the workspace without adding uncached external crates to `Cargo.lock`:

- **Memory zeroization & key rotation**: `zeroize = "1.9.2"` (already locked) wipes secret buffers on `Drop` in `SessionSecret`, `SecretKeyring`, `JwtManager`, `OAuthConfig`, `Totp`, `VapidSigner`, `PresignedUrlSigner`, `AwsSigV4Signer`, and `RedisConfig`. `SessionConfig::partitioned(true)` emits CHIPS `Partitioned` cookies alongside `Secure`.
- **Rate limiting, LRU cache & PPR single-flight**: `GcraRateLimiter` (O(1) memory per client), doubly-linked O(1) LRU `SsrCache`, and `ComponentCache::get_or_render_async` single-flight coalescing.
- **PDF & PKI**: Multi-page A4 pagination with optional zlib `FlateDecode` (`PdfDocument::to_bytes_compressed`, using already-locked `flate2`), pure-Rust RFC 5652 CMS/PKCS#7 PAdES-B signing, `PadesSigner::verify_pdf_with_chain`, and RFC 3161 `build_rfc3161_timestamp_req` / `parse_rfc3161_timestamp_resp`.
- **Storage**: Pure-Rust `AwsSigV4Signer` (`AWS4-HMAC-SHA256`) query-string presigned URLs compatible with S3, R2, MinIO, and B2.
- **Redis (RESP2)**: `yav_server::redis` pure-Rust async client (`RedisClient`, `RedisCacheAdapter`, `RedisRevocationList`, `RedisDistributedLock`, `RedisRateLimiter`) over `tokio::net::TcpStream` with timeouts, single reconnect, and bounded frame parsing.
- **Durable jobs & Cron**: `PgJobQueue` (`FOR UPDATE SKIP LOCKED`, `enqueue_at`, `yav_jobs_dlq` DLQ + replay), pure-Rust 5-field UTC `CronSchedule`, and `render_jobs_dashboard_html` / `jobs_dashboard_response`.
- **Observability & OpenAPI**: Atomic Prometheus histogram buckets (`yav_otel_span_duration_milliseconds_bucket`, `_sum`, `_count`), `OtelTracer::p95_ms`, `prometheus_handler`, `OpenApiSpec::from_routes`, and zero-CDN CSP-nonce interactive `openapi_explorer_html`.
- **Search, i18n, WebSocket & CLI**: Inverted-index Okapi BM25 ranking with HTML-escaped snippets (`FuzzySearchIndex::search_bm25`), CLDR cardinal plural rules + locale number/currency/ISO-date formatting (`cldr_plural_category`, `plural_cldr`, `format_number`, `format_currency`, `format_date_iso`), tree-shaken `YAV_WS_RUNTIME_SCRIPT` with exponential backoff/jitter reconnect + heartbeat, `validate_ws_handshake` Origin/Bearer guard, and `yav dev --check-only`.

## Remaining Transitive Upstream Dependency Notes

All v0.3.0 opt-in crates (`ammonia 4.2`, `fred 10.1`, `ravif 0.13`, `webp 0.3`, `webauthn-rs 0.6`, `resvg 0.51`, `ab_glyph 0.2`, `tantivy 0.27`, `tower-lsp-server 0.23`), the `p256 0.14` (`crypto-bigint 0.7`) upgrade, Tailwind CSS `v4.3.5` SHA-256 pins, Playwright E2E (`e2e/`), and `cargo-fuzz` targets (`fuzz/`) are now integrated in the workspace. Two transitive dependencies remain pinned solely by upstream crates:

- **`bincode 1.3.3`**: pulled optionally by `syntect 5.3.0` (`dump-load`) when the `markdown` feature is enabled; `syntect 5.3.0` is the latest release on crates.io and does not yet support `bincode 2`.
- **`chrono 0.4.46`**: dev-dependency only, pulled transitively by `expect-json 1.11` → `axum-test 21.1`.
- **`object_store` backend sub-features** (`aws`, `gcp`, `azure`, `fs`, `http`) remain opted in by the downstream application crate.
