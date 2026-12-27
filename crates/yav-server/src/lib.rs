//! # YAV Server
//!
//! HTTP server, server-side rendering (SSR) engine, and middleware for the
//! Yav web framework.
//!
//! Built on top of [Axum](https://docs.rs/axum), [Tokio](https://tokio.rs),
//! and [Tower](https://docs.rs/tower).
//!
//! ## Quick Start
//!
//! ```no_run
//! use yav_server::{YavApp, html_response, StatusCode};
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let app = YavApp::new()
//!         .port(3000)
//!         .static_dir("public")
//!         .get("/", |_req| async {
//!             html_response(StatusCode::OK, "<h1>Welcome to Yav</h1>")
//!         });
//!
//!     app.serve().await?;
//!     Ok(())
//! }
//! ```
//!
//! ## Modules
//! - [`app`] — [`YavApp`] builder, routing, static export (`export_static`), state, and server configuration
//! - [`cache`] — [`SsrCache`] and route-level caching (`get_cached`, `route_cached`)
//! - [`forms`] — [`FormData`], [`FormErrors`], [`FromFormData`] typed validation, and [`CsrfToken`] with CSPRNG salting
//! - [`ws`] — [`WsBroadcast`] real-time HTML fragment swapping over WebSockets
//! - [`session`] — [`Session`] cryptographically signed HMAC-SHA256 sessions
//! - [`flash`] — [`Flash`] one-time signed notification cookies
//! - [`rate_limit`] — [`RateLimiter`] sliding-window DDoS protection
//! - [`handler`] — Request handler helpers, [`HtmlPage`], and [`HtmlFragment`]
//! - [`middleware`] — Security headers, CSRF, and request logging
//! - [`openapi`] — OpenAPI 3.1 specification generation, Scalar and Swagger UI endpoints
//! - [`static_files`] — Static asset resolution, pre-compressed Brotli/Gzip serving, and cache headers
//! - [`streaming`] — Streaming HTML and async chunk transfer
//! - [`error`] — [`YavError`] and HTML error page rendering

pub mod action;
pub mod adapters;
pub mod ai;
pub mod app;
mod app_export;
pub mod async_adapters;
pub mod auth;
pub mod barcode;
pub mod billing;
pub mod cache;
pub mod concurrency;
pub mod content;
pub mod db;
pub mod distributed_cache;
pub mod distributed_lock;
pub mod email;
pub mod error;
pub mod event_sourcing;
pub mod export_docs;
pub mod federation;
pub mod flags;
pub mod flash;
pub mod forms;
pub mod geo;
pub mod geo_ip;
pub mod graphql;
pub mod handler;
pub mod health;
pub mod image_opt;
pub mod image_pipeline;
pub mod jobs;
pub mod live_query;
pub mod mcp;
pub mod metrics_dashboard;
pub mod middleware;
pub mod og;
mod og_glyphs;
pub mod openapi;
pub mod otel;
pub mod outbox;
pub mod passkeys;
#[cfg(feature = "webauthn")]
pub mod passkeys_webauthn;
pub mod pdf_signer;
pub mod plugin;
pub mod ppr;
pub mod rate_limit;
pub mod rebac;
pub mod redis;
#[cfg(feature = "redis-fred")]
pub mod redis_fred;
pub mod replica_pool;
pub mod resilience;
pub mod resumable_upload;
pub mod roadmap;
pub mod security_audit;
pub mod seo;
pub mod session;
pub mod shield;
pub mod sim;
pub mod sse;
pub mod static_files;
pub mod storage;
pub mod streaming;
pub mod studio;
pub mod suspense;
pub mod telemetry;
pub mod testing;
pub mod turbo_stream;
pub mod verify;
pub mod web_push;
pub mod ws;

// Route Context, Loaders & Actions
pub use action::{ActionValidatorFn, BoxLoaderFn, FormAction, Loader, RouteContext};

// Pluggable Infrastructure Adapters (Database, Cache, Storage, LLM, Mail)
#[allow(deprecated)] // legacy compatibility aliases are intentionally re-exported
pub use adapters::{
    CacheAdapter, DatabaseAdapter, EmbeddedDatabaseAdapter, LlmAdapter, LocalLlmAdapter,
    MailAdapter, MemoryCacheAdapter, MemoryMailAdapter, MemoryStorageAdapter, ScopedTxSession,
    ServiceAdapters, StorageAdapter, TxSession,
};

// AI SDK, Streaming UI, Tool Calling & Hybrid RAG
pub use ai::{
    cosine_similarity, reciprocal_rank_fusion, rerank_hybrid, stream_text_sse, stream_ui_fragment,
    AiTool, ChatMessage, ChatRole, CitedAnswer, Conversation, Embedder, LocalHashEmbedder,
    SemanticChunker, SourceCitation, TextChunk, ToolRegistry, VectorIndex,
};

// Core YavApp types
pub use app::{
    dispatch_router, static_param, AppRoute, BoxedHandler, ExportOptions, ExportReport,
    InProcessResponse, IntoBoxedHandler, StaticParamsMap, StaticPathsProvider, TrailingSlashMode,
    YavApp,
};

// Authentication, JWT, OAuth2/PKCE, Password Hashing & TOTP 2FA
pub use auth::{
    base64url_decode, base64url_encode, constant_time_eq, try_generate_crypto_salt_16,
    validate_oidc_id_token, AuthConfig, AuthStrategy, AuthUser, Es256JwtSigner, JwtClaims,
    JwtManager, JwtValidation, OAuthConfig, OAuthProvider, OidcDiscovery, OidcIdTokenClaims,
    OidcJwk, OidcJwkSet, OidcValidation, PasswordHasher, RecommendedPasswordHasher, Totp,
    UserRateLimiter,
};

// Billing, Exact Money, Webhook Verifier & Idempotency
pub use billing::{
    Currency, IdempotencyStore, IdempotentRecord, Money, UsageMeter, WebhookVerifier,
};

// Enterprise Feature Flags, Multi-Tenancy, ABAC Policies & Hash-Chained Audit Log
pub use flags::{
    AuditEvent, AuditTrail, FeatureFlag, FlagEngine, PolicyEngine, PolicyResource, PolicySubject,
    TenantContext,
};

// Geospatial, Geofencing & Spatial Indexing
pub use geo::{GeoPoint, GeoPolygon, SpatialIndex, SpatialMatch};

// Object Storage & Presigned Upload URLs
pub use storage::{ObjectMeta, ObjectStorage, PresignedUrlSigner};

// SSR Cache & ISR
pub use cache::{CacheEntry, CachePolicy, CacheStats, SsrCache};

// Database Migrator, Parameterized Query Builder & Embedded Store
pub use db::{
    AppliedMigration, DbBackend, EmbeddedStore, FromDbValue, Migration, MigrationStatus, Migrator,
    Order, PoolConfig, QueryBuilder,
};

// Transactional Email Engine (RSX -> HTML + Plain Text)
pub use email::{extract_plain_text_from_node, EmailMessage, Mailer};

// Dynamic Image Optimization Endpoint (`/_yav/image`)
pub use image_opt::{
    compute_compact_color_hash, generate_blur_placeholder_from_bytes, generate_blur_svg_data_uri,
    generate_blur_svg_document_from_bytes, image_optimizer_handler, optimize_image_bytes,
    optimized_image_url, render_compact_color_hash_css, resolve_safe_asset_path, ImageDiskCacheDir,
    ImageOptParams, ImageOptRequest, ImageOptimizerConfig, OutputFormat,
};

// Background Job Queue & Cron Scheduler
pub use jobs::{JobId, JobInfo, JobQueue, JobStatus, PersistentJobQueue, PersistentJobRecord};
#[cfg(feature = "durable-jobs")]
pub use roadmap::jobs::AsyncJobQueue;

// WebSockets & Real-time Fragment Broadcasting
pub use ws::{
    build_ws_upgrade_response, compute_ws_accept, decode_ws_frame, encode_ws_frame,
    validate_ws_handshake, ws_node_frame, ws_swap_frame, WsBroadcast, WsChannels, WsFrame,
    WsOpcode, WsPresence,
};

// Structured concurrency helpers (cancellation-on-drop fan-out and racing)
pub use concurrency::{all_bounded, race_ok, try_all_bounded, with_timeout};

// Deterministic simulation & fault-injection adapters
pub use sim::{
    Clock, FaultInjectingCache, FaultInjectingDatabase, FaultInjectingStorage, FaultPlan, SimClock,
    SimFs, SimRng, SystemClock,
};

// Bounded flow model checking & counterexample shrinking
pub use verify::{
    check_random_sequences, explore_bounded, shrink_sequence, ExploreConfig, FlowModel, Verdict,
    VerificationReport,
};

// Native async typed infrastructure adapters (v0.3+)
pub use async_adapters::{
    run_migrations_async, AsyncCacheAdapter, AsyncDatabaseAdapter, AsyncLlmAdapter,
    AsyncLockBackend, AsyncMailAdapter, AsyncStorageAdapter, AsyncTxSession, BoxAsync, SqlRow,
    SqlValue,
};

// Typed Content Collections & RSS 2.0
pub use content::{
    estimate_reading_time_mins, extract_toc, filter_entries, generate_rss_feed, load_collection,
    paginate_entries, parse_content_entry, slugify_heading, ContentEntry, TocHeading,
};

// Integrated LiveDashboard & Read-Only DB Studio
pub use studio::{
    is_safe_table_identifier, render_studio_html, studio_router, studio_router_with_slow_queries,
    SlowQueryEntry, SlowQueryLog, StudioQuery, StudioSnapshot,
};

// Error types
pub use error::{render_error_page, YavError};

// Flash messages
pub use flash::{Flash, FlashLevel, FlashMessage, FLASH_COOKIE_NAME};

// Form validation & server actions
pub use forms::{
    csrf_field, flash_form_errors, provide_form_feedback, restore_form_errors,
    restore_form_feedback, verify_csrf_token, ActionResponse, ActionResult, CsrfToken, FormData,
    FormErrors, FromFormData, MultipartForm, UploadedFile, ValidatedForm, CSRF_FIELD_NAME,
    CSRF_HEADER_NAME,
};

// Response and handler helpers
pub use handler::{
    html_response, is_allowlisted_redirect, is_local_redirect_path, is_safe_redirect_target,
    json_response, not_found, redirect, redirect_allowlisted, robots_response, safe_redirect,
    sitemap_response, HtmlFragment, HtmlPage, HtmxRequest,
};

// Health checks and server telemetry
pub use health::{healthz, metrics_handler, readyz, HealthStatus, MetricsSnapshot, ServerMetrics};

// Middleware
pub use middleware::{
    apply_default_security_headers, compute_etag, compute_inline_script_csp_hashes,
    csrf_middleware, etag_matches, etag_middleware, inject_nonce_into_html_response,
    request_logger_middleware, security_headers_middleware, CspNonce, CsrfConfig,
    SecurityHeadersConfig, DEFAULT_CONTENT_SECURITY_POLICY, FALLBACK_CONTENT_SECURITY_POLICY,
    STREAMING_NONCE_HEADER,
};

// OpenAPI & API documentation
pub use openapi::{scalar_ui_handler, swagger_ui_handler, ApiEndpoint, OpenApiSpec};

// Plugin system
pub use plugin::{PluginInfo, PluginRegistry, YavPlugin};

// Rate limiting & security
pub use rate_limit::{RateLimitConfig, RateLimitStatus, RateLimiter};

// SEO & search engine compliance
pub use seo::{
    enrich_seo_head_tags, extract_base_subpath, extract_origin, normalize_canonical_url,
    resolve_absolute_seo_url, rewrite_subpath_urls, RobotsTxt, SiteSeo, Sitemap, SitemapEntry,
    SitemapIndex, SitemapIndexEntry,
};

// Cryptographically signed sessions
pub use session::{
    compute_hmac_sha256, extract_session_from_cookie, session_middleware, SameSite, Session,
    SessionConfig, SessionSecret, SESSION_COOKIE_NAME,
};

// Server-Sent Events (SSE)
pub use sse::{sse_channel, sse_response, SseMsg, SseStream};

// Static file utilities
pub use static_files::{
    mime_type_for_path, parse_range_header, resolve_static_path, serve_static_file,
    serve_static_file_with_range, static_router,
};

// Streaming SSR & Suspense
pub use streaming::{streaming_html, StreamingHtml};
pub use suspense::Suspense;

// OpenGraph dynamic SVG & PNG image generation
#[cfg(feature = "ttf-fonts")]
pub use og::draw_text_ttf;
#[cfg(feature = "svg-raster")]
pub use og::render_svg_to_png;
pub use og::{
    generate_og_png, generate_og_svg, og_image_handler, og_image_png_url, og_image_url,
    OgImageParams,
};

// Real-time Core Web Vitals telemetry
pub use telemetry::{
    classify_rating, global_vitals, vitals_handler, vitals_summary_handler, yav_vitals_script,
    MetricStats, VitalsCollector, VitalsSummary, WebVitalMetric,
};

// Partial Prerendering (PPR) & Component-Level Caching
pub use ppr::{global_component_cache, ppr_placeholder, ComponentCache, PprPage, PprSlot};

// WebAuthn / Passkeys Biometric Authentication
pub use passkeys::{
    yav_passkey_script, PasskeyAuthOptions, PasskeyCredential, PasskeyManager,
    PasskeyRegistrationOptions,
};
#[cfg(feature = "webauthn")]
pub use passkeys_webauthn::WebAuthnRelyingParty;
#[cfg(feature = "redis-fred")]
pub use redis_fred::FredRedisAdapter;

// OpenTelemetry (OTLP) Distributed Tracing & W3C traceparent
pub use otel::{global_tracer, otel_tracing_middleware, OtelTracer, SpanRecord, TraceParent};

// Full-Stack E2E TestClient & DOM Assertions
pub use testing::{DomAssert, DomTag, TestClient, TestResponse};

// Model Context Protocol (MCP) Server
pub use mcp::{JsonRpcError, JsonRpcRequest, JsonRpcResponse, McpPrompt, McpResource, McpServer};

// Vector PDF 1.4 & RFC 4180 CSV/TSV Document Exporters
pub use export_docs::{csv_response, pdf_response, CsvBuilder, PdfDocument, PdfTableRow};

// Real-Time Live Queries & CDC Server-Push
#[cfg(feature = "postgres")]
pub use live_query::spawn_postgres_notify_bridge;
pub use live_query::{
    global_live_queries, live_query_sse_handler, spawn_redis_bridge, LiveEvent, LiveQueryManager,
    LiveQueryStreamParams,
};

// Cryptographic Proof-of-Work Anti-Bot & Honeypot
pub use shield::{pow_client_script, Honeypot, PowChallenge, PowShield};

// Zero-Dependency GraphQL Schema & Playground
pub use graphql::{
    graphiql_html, graphql_handler, parse_sdl, schema_from_sdl, sdl_type_to_graphql, DataLoader,
    FieldResolver, GraphQlError, GraphQlField, GraphQlObject, GraphQlRequest, GraphQlResponse,
    GraphQlSchema, GraphQlSubscription, GraphQlSubscriptions, GraphQlType, SdlFieldDef, SdlTypeDef,
    SubscriptionResolver,
};

// Geolocation, Currency & European VAT Engine
pub use geo_ip::{extract_geo_context, GeoIpContext, TaxBreakdown, VatRule};

// Micro-Frontends & Module Federation Gateway
pub use federation::{FederationGateway, FederationRoute, FederationSlot};

// Pure Rust Vector Barcode & QR Code Generator
pub use barcode::{Barcode128, QrCode};

// Automated Security Auditor & CSP Violation Telemetry
pub use security_audit::{
    csp_report_handler, global_csp_reporter, CspReporter, CspViolation, SecurityAuditReport,
    SecurityAuditor, SecurityGrade,
};

// Circuit Breaker, Bulkhead & Adaptive Concurrency Limiting
pub use resilience::{
    AdaptiveConcurrencyLimiter, BreakerState, Bulkhead, CircuitBreaker, CircuitBreakerConfig,
    ConcurrencyGuard,
};

// Transactional Outbox Pattern & Reliable Event Bus
pub use outbox::{OutboxMessage, OutboxStats, OutboxStatus, TransactionalOutbox};

// Multi-Region Database Replica Pool & Router
pub use replica_pool::{DbReplicaPool, ReplicaNode, RouteTarget};

// Pure-Rust WebP / AVIF & Image Pipeline
pub use image_pipeline::{
    detect_image_format, parse_image_metadata, ImageFormat, ImageMetadata, RawRgbImage, WebPEncoder,
};

// Zero-Dependency Vector PDF Signer & Watermarking
pub use pdf_signer::{PadesSignature, PadesSigner, PdfSignature, PdfSigner, PdfWatermark};

// Multi-Tier Distributed Cache & XFetch
pub use distributed_cache::{CacheItem, DistributedCache, MemoryL1Store};

// Distributed Mutex Locks & Leader Election
pub use distributed_lock::{DistributedLock, LeaderElector, LockCoordinator};

// Relationship-Based Access Control (ReBAC)
pub use rebac::{RebacGraph, RelationshipTuple};

// Metrics Dashboard & Monitoring Visualizer
pub use metrics_dashboard::{metrics_dashboard_handler, render_metrics_dashboard_html};

// TurboStream Multi-Zone DOM Mutations
pub use turbo_stream::{TurboAction, TurboMessage, TurboStream, YAV_TURBO_STREAM_SCRIPT};

// Event Sourcing & CQRS Projections
pub use event_sourcing::{DomainEvent, EventStore, EventStoreError, Projection};

// Resumable Uploads & Tus Protocol v1.0.0
pub use resumable_upload::{
    parse_tus_metadata, ChunkedUploader, ImageTransform, ImageTransformPipeline,
    LocalStorageBackend, TusError, UploadProgress, UploadSession, UploadStorageBackend,
    TUS_RESUMABLE_VERSION, UPLOAD_PROGRESS_SCRIPT,
};

// WebPush & VAPID Authorization
pub use web_push::{PushSubscription, VapidSigner, WebPushNotification};

// Axum re-exports for framework convenience
pub use axum;
pub use axum::{
    extract::{Path, Query, Request},
    http::{HeaderMap, Method, StatusCode},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{delete, get, patch, post, put, Router},
};

/// Convenience prelude module bringing common server types into scope.
pub mod prelude {
    pub use crate::action::{ActionValidatorFn, BoxLoaderFn, FormAction, Loader, RouteContext};
    #[allow(deprecated)] // legacy compatibility aliases are intentionally re-exported
    pub use crate::adapters::{
        CacheAdapter, DatabaseAdapter, EmbeddedDatabaseAdapter, LlmAdapter, LocalLlmAdapter,
        MailAdapter, MemoryCacheAdapter, MemoryMailAdapter, MemoryStorageAdapter, ScopedTxSession,
        ServiceAdapters, StorageAdapter, TxSession,
    };
    pub use crate::ai::{
        cosine_similarity, reciprocal_rank_fusion, rerank_hybrid, stream_text_sse,
        stream_ui_fragment, AiTool, ChatMessage, ChatRole, CitedAnswer, Conversation, Embedder,
        LocalHashEmbedder, SemanticChunker, SourceCitation, TextChunk, ToolRegistry, VectorIndex,
    };
    pub use crate::app::{static_param, ExportOptions, ExportReport, TrailingSlashMode};
    pub use crate::app::{AppRoute, BoxedHandler, YavApp};
    pub use crate::auth::{
        validate_oidc_id_token, AuthConfig, AuthStrategy, AuthUser, JwtClaims, JwtManager,
        JwtValidation, OAuthConfig, OAuthProvider, OidcDiscovery, OidcIdTokenClaims, OidcJwk,
        OidcJwkSet, OidcValidation, PasswordHasher, Totp, UserRateLimiter,
    };
    pub use crate::barcode::{Barcode128, QrCode};
    pub use crate::billing::{
        Currency, IdempotencyStore, IdempotentRecord, Money, UsageMeter, WebhookVerifier,
    };
    pub use crate::cache::{CacheEntry, CachePolicy, CacheStats, SsrCache};
    pub use crate::concurrency::{all_bounded, race_ok, try_all_bounded, with_timeout};
    pub use crate::db::{
        DbBackend, EmbeddedStore, FromDbValue, Migration, Migrator, Order, PoolConfig, QueryBuilder,
    };
    pub use crate::distributed_cache::{CacheItem, DistributedCache, MemoryL1Store};
    pub use crate::distributed_lock::{DistributedLock, LeaderElector, LockCoordinator};
    pub use crate::email::{EmailMessage, Mailer};
    pub use crate::error::YavError;
    pub use crate::event_sourcing::{DomainEvent, EventStore, EventStoreError, Projection};
    pub use crate::export_docs::{
        csv_response, pdf_response, CsvBuilder, PdfDocument, PdfTableRow,
    };
    pub use crate::federation::{FederationGateway, FederationRoute, FederationSlot};
    pub use crate::flags::{
        AuditEvent, AuditTrail, FeatureFlag, FlagEngine, PolicyEngine, PolicyResource,
        PolicySubject, TenantContext,
    };
    pub use crate::flash::{Flash, FlashLevel, FlashMessage};
    pub use crate::forms::{
        flash_form_errors, provide_form_feedback, restore_form_errors, restore_form_feedback,
        ActionResponse, ActionResult, CsrfToken, FormData, FormErrors, MultipartForm, UploadedFile,
        ValidatedForm,
    };
    pub use crate::geo::{GeoPoint, GeoPolygon, SpatialIndex, SpatialMatch};
    pub use crate::geo_ip::{extract_geo_context, GeoIpContext, TaxBreakdown, VatRule};
    pub use crate::graphql::{
        graphiql_html, graphql_handler, parse_sdl, schema_from_sdl, DataLoader, GraphQlError,
        GraphQlField, GraphQlObject, GraphQlRequest, GraphQlResponse, GraphQlSchema,
        GraphQlSubscriptions, GraphQlType, SdlFieldDef, SdlTypeDef,
    };
    pub use crate::handler::{
        html_response, json_response, not_found, redirect, safe_redirect, HtmlFragment, HtmlPage,
        HtmxRequest,
    };
    pub use crate::health::{healthz, readyz, ServerMetrics};
    pub use crate::image_opt::{
        generate_blur_placeholder_from_bytes, generate_blur_svg_data_uri,
        generate_blur_svg_document_from_bytes, image_optimizer_handler, optimize_image_bytes,
        optimized_image_url, OutputFormat,
    };
    pub use crate::image_pipeline::{
        detect_image_format, parse_image_metadata, ImageFormat, ImageMetadata, RawRgbImage,
        WebPEncoder,
    };
    pub use crate::jobs::{JobId, JobQueue, JobStatus, PersistentJobQueue, PersistentJobRecord};
    pub use crate::live_query::{
        global_live_queries, live_query_sse_handler, LiveEvent, LiveQueryManager,
        LiveQueryStreamParams,
    };
    pub use crate::mcp::{
        JsonRpcError, JsonRpcRequest, JsonRpcResponse, McpPrompt, McpResource, McpServer,
    };
    pub use crate::metrics_dashboard::{metrics_dashboard_handler, render_metrics_dashboard_html};
    pub use crate::middleware::{CsrfConfig, SecurityHeadersConfig};
    pub use crate::og::{
        generate_og_png, generate_og_svg, og_image_handler, og_image_png_url, og_image_url,
        OgImageParams,
    };
    pub use crate::openapi::{scalar_ui_handler, swagger_ui_handler, OpenApiSpec};
    pub use crate::otel::{
        global_tracer, otel_tracing_middleware, OtelTracer, SpanRecord, TraceParent,
    };
    pub use crate::outbox::{OutboxMessage, OutboxStats, OutboxStatus, TransactionalOutbox};
    pub use crate::passkeys::{
        yav_passkey_script, PasskeyAuthOptions, PasskeyCredential, PasskeyManager,
        PasskeyRegistrationOptions,
    };
    pub use crate::pdf_signer::{
        PadesSignature, PadesSigner, PdfSignature, PdfSigner, PdfWatermark,
    };
    pub use crate::plugin::{PluginInfo, PluginRegistry, YavPlugin};
    pub use crate::ppr::{
        global_component_cache, ppr_placeholder, ComponentCache, PprPage, PprSlot,
    };
    pub use crate::rate_limit::{GcraRateLimiter, RateLimitConfig, RateLimiter};
    pub use crate::rebac::{RebacGraph, RelationshipTuple};
    pub use crate::redis::{
        RedisCacheAdapter, RedisClient, RedisConfig, RedisDistributedLock, RedisRateLimiter,
        RedisRevocationList,
    };
    pub use crate::replica_pool::{DbReplicaPool, ReplicaNode, RouteTarget};
    pub use crate::resilience::{
        AdaptiveConcurrencyLimiter, BreakerState, Bulkhead, CircuitBreaker, CircuitBreakerConfig,
        ConcurrencyGuard,
    };
    pub use crate::resumable_upload::{
        parse_tus_metadata, ChunkedUploader, ImageTransform, ImageTransformPipeline,
        LocalStorageBackend, TusError, UploadProgress, UploadSession, UploadStorageBackend,
        TUS_RESUMABLE_VERSION, UPLOAD_PROGRESS_SCRIPT,
    };
    pub use crate::security_audit::{
        csp_report_handler, global_csp_reporter, CspReporter, CspViolation, SecurityAuditReport,
        SecurityAuditor, SecurityGrade,
    };
    pub use crate::seo::{
        RobotsTxt, SiteSeo, Sitemap, SitemapEntry, SitemapIndex, SitemapIndexEntry,
    };
    pub use crate::session::{SameSite, Session, SessionConfig, SessionSecret};
    pub use crate::shield::{pow_client_script, Honeypot, PowChallenge, PowShield};
    pub use crate::sim::{
        Clock, FaultInjectingCache, FaultInjectingDatabase, FaultInjectingStorage, FaultPlan,
        SimClock, SimFs, SimRng, SystemClock,
    };
    pub use crate::sse::{sse_channel, sse_response, SseMsg};
    pub use crate::static_files::{mime_type_for_path, resolve_static_path, serve_static_file};
    pub use crate::storage::{ObjectMeta, ObjectStorage, PresignedUrlSigner};
    pub use crate::streaming::{streaming_html, StreamingHtml};
    pub use crate::suspense::Suspense;
    pub use crate::telemetry::{
        classify_rating, global_vitals, vitals_handler, vitals_summary_handler, yav_vitals_script,
        MetricStats, VitalsCollector, VitalsSummary, WebVitalMetric,
    };
    pub use crate::testing::{DomAssert, DomTag, TestClient, TestResponse};
    pub use crate::turbo_stream::{
        TurboAction, TurboMessage, TurboStream, YAV_TURBO_STREAM_SCRIPT,
    };
    pub use crate::verify::{
        check_random_sequences, explore_bounded, shrink_sequence, ExploreConfig, FlowModel,
        Verdict, VerificationReport,
    };
    pub use crate::web_push::{PushSubscription, VapidSigner, WebPushNotification};
    pub use crate::ws::{ws_node_frame, ws_swap_frame, WsBroadcast, WsChannels};

    pub use axum::{
        extract::{Path, Query, Request},
        http::{HeaderMap, Method, StatusCode},
        response::{Html, IntoResponse, Redirect, Response},
        routing::{delete, get, patch, post, put, Router},
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_prelude_exports() {
        use prelude::*;

        let app = YavApp::new().port(4000);
        assert_eq!(app.port, 4000);

        let resp = html_response(StatusCode::OK, "<p>Hi</p>");
        assert_eq!(resp.status(), StatusCode::OK);

        let err = YavError::NotFound;
        assert_eq!(err.to_string(), "404 Not Found");
    }
}
