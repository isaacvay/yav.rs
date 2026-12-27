//! Built-in offline documentation command (`yav guide [topic]`).
//!
//! Embeds concise, up-to-date Yav.rs guides directly inside the CLI binary so
//! developers and automated agents can inspect conventions without network access.

use serde::Serialize;

use crate::output;

/// Single embedded guide entry.
#[derive(Debug, Clone, Serialize)]
pub struct GuideTopic {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub body: &'static str,
}

const TOPICS: &[GuideTopic] = &[
    GuideTopic {
        id: "overview",
        title: "Yav.rs Overview",
        summary: "Architecture, Zero-JS default, workspace crates, and first commands.",
        body: "\
Yav.rs is a Rust-first full-stack web framework built on Axum, Tokio, and Tower.\n\
\n\
Core principles:\n\
- Server-Side Rendering (SSR) and Zero-JS by default; interactive runtimes are tree-shaken.\n\
- File-system routing with a single-pass Radix Trie matcher.\n\
- Strict security defaults: CSRF protection, CSP nonces, XSS-safe escaping, HSTS.\n\
- Standalone Tailwind CSS v3/v4 runner with SHA-256 verification (no Node.js required).\n\
\n\
Common commands:\n\
  yav new my-app --template minimal --check\n\
  yav dev\n\
  yav --json routes\n\
  yav --json check --affected\n\
  yav test --affected\n\
  yav guide <topic>   (overview, routing, server, ui, security, testing, cli, integrations)",
    },
    GuideTopic {
        id: "routing",
        title: "File-System Routing",
        summary: "Conventions under src/routes/, dynamic segments, layouts, and middlewares.",
        body: "\
Route files live under src/routes/ (.rs, .yav, or .rsx):\n\
  index.rs          -> /\n\
  about.rs          -> /about\n\
  users/[id].rs     -> /users/:id\n\
  docs/[...slug].rs -> /docs/*slug\n\
  shop/[[cat]].rs   -> /shop and /shop/:cat\n\
  _layout.rs        -> wrapping layout for sibling and nested routes\n\
  _middleware.rs    -> route-scoped middleware chain\n\
\n\
Inspect resolved routes, HTTP methods, and chains with:\n\
  yav routes\n\
  yav --json routes",
    },
    GuideTopic {
        id: "server",
        title: "Server Actions, Adapters & Concurrency",
        summary: "YavApp, #[server], async adapters, and structured concurrency.",
        body: "\
Use YavApp to configure routes, middleware, static assets, caching, and graceful shutdown.\n\
Server actions via #[server] support json, auth = \"role\", rate_limit, and cache_tag.\n\
\n\
Typed async infrastructure traits live in yav_server::async_adapters:\n\
  AsyncDatabaseAdapter, AsyncCacheAdapter, AsyncLockBackend, AsyncStorageAdapter, AsyncMailAdapter.\n\
\n\
Structured concurrency helpers live in yav_server::concurrency:\n\
  all_bounded(futs, max_concurrency)\n\
  try_all_bounded(futs, max_concurrency)\n\
  race_ok(futs, per_task_timeout)",
    },
    GuideTopic {
        id: "ui",
        title: "RSX, Components & Styling",
        summary: "rsx!, #[component], yav-ui feature groups, and Tailwind CSS v4.",
        body: "\
Author markup with rsx! and reusable components with #[component].\n\
Prefer local compiled /styles.css over external CDN links to satisfy strict CSP.\n\
\n\
yav-ui additive feature groups (default = [\"full\"]):\n\
  core, forms, data, charts, editors, saas, experimental-3d, full.\n\
\n\
Client micro-actions (tree-shaken when unused):\n\
  yav:boost, yav:prefetch, yav:get, yav:post, yav:swap, yav:toggle, yav:state, yav:ws.",
    },
    GuideTopic {
        id: "security",
        title: "Security & Refined Domain Types",
        summary: "CSRF, CSP nonces, sanitizers, refined types, and secret handling.",
        body: "\
Security defaults enabled out of the box:\n\
- CSRF verification on state-changing requests (pair forms with csrf_field()).\n\
- Per-request CSP nonces via CspNonce.\n\
- Context-aware escaping: escape_html, escape_attribute, escape_url (blocks // and /\\).\n\
- Production mode masks internal error payloads in HTTP 500/400 responses.\n\
- Secrets wipe on drop via zeroize; crypto salts fail closed on CSPRNG errors.\n\
\n\
Validated domain newtypes in yav_core::refined:\n\
  BoundedI64<MIN, MAX>, NonEmptyString, Slug, EmailAddr, SafeRelativePath, Percentage.\n\
\n\
HTML fragment sanitization: yav_build::sanitize_html5 (feature `a11y` or `ammonia`).",
    },
    GuideTopic {
        id: "testing",
        title: "Testing, Simulation & Flow Verification",
        summary: "TestClient, SimClock/FaultInjector, BFS model checking, and E2E.",
        body: "\
Layered verification built into Yav.rs:\n\
1. HTTP integration: yav_server::testing::{TestClient, DomAssert}.\n\
2. Deterministic simulation: yav_server::sim::{SimClock, SimRng, SimFs, FaultPlan, FaultInjectingDatabase}.\n\
3. State-machine model checking & shrinking: yav_server::verify::{FlowModel, explore_bounded, check_random_sequences}.\n\
4. Targeted runs: yav check --affected, yav test --affected.\n\
5. Browser E2E: e2e/ (Playwright Chromium) and fuzz/ (5 cargo-fuzz targets).",
    },
    GuideTopic {
        id: "cli",
        title: "CLI & Codemods",
        summary: "Automation flags (--json, --affected), rewrite passes, and LSP.",
        body: "\
Global automation flag:\n\
  --json   Emit structured JSON on supported commands (guide, routes, doctor, check, rewrite).\n\
\n\
Maintenance & editor commands:\n\
  yav rewrite --pass all --check        # audit CSP CDNs, execCommand, escape_url\n\
  yav rewrite --pass no-cdn-csp --write # apply safe idempotent cleanups\n\
  yav lsp                               # built-in stdio JSON-RPC 2.0 LSP\n\
  yav lsp --tower                       # tower-lsp-server backend (feature lsp-tower)\n\
\n\
Output styling automatically disables ANSI codes when piped, in CI, or with NO_COLOR / TERM=dumb.",
    },
    GuideTopic {
        id: "integrations",
        title: "Opt-In Ecosystem Integrations",
        summary: "Optional Cargo features kept off by default for lean builds.",
        body: "\
Default `yav` stays lean. Enable integrations selectively via Cargo features:\n\
  sqlite, postgres, durable-jobs-sqlite, durable-jobs-postgres, tagged-cache,\n\
  validation, schema-codegen, smtp, argon2, oauth, otel-sdk, object-storage,\n\
  http-llm, redis-tls, redis-fred, avif, webp-lossy, webauthn, svg-raster,\n\
  ttf-fonts, html5-sanitizer, a11y, ammonia, tantivy-search, markdown, i18n-advanced.\n\
\n\
See docs/opt-in-integrations.md for exact APIs and boundaries.",
    },
];

/// Return all embedded guide topics.
#[cfg(test)]
#[must_use]
pub fn list_topics() -> &'static [GuideTopic] {
    TOPICS
}

/// Look up a guide topic by case-insensitive identifier.
#[must_use]
pub fn find_topic(name: &str) -> Option<&'static GuideTopic> {
    let key = name.trim().to_ascii_lowercase();
    TOPICS.iter().find(|t| t.id == key)
}

/// Execute `yav guide [topic]`.
pub fn run(topic: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    match topic {
        None => {
            if output::is_json_mode() {
                return output::print_json(&serde_json::json!({
                    "version": env!("CARGO_PKG_VERSION"),
                    "topics": TOPICS.iter().map(|t| serde_json::json!({
                        "id": t.id,
                        "title": t.title,
                        "summary": t.summary,
                    })).collect::<Vec<_>>(),
                }));
            }
            println!(
                "\n  {} {}\n",
                output::style("1;36", "yav guide"),
                output::style("90", "— Offline Yav.rs Documentation")
            );
            for t in TOPICS {
                println!(
                    "  {:<15} {}  {}",
                    output::style("1", t.id),
                    t.title,
                    output::style("90", t.summary)
                );
            }
            println!(
                "\n  {}\n",
                output::style("90", "Run `yav guide <topic>` to read a section.")
            );
            Ok(())
        }
        Some(name) => {
            let Some(found) = find_topic(name) else {
                let valid = TOPICS.iter().map(|t| t.id).collect::<Vec<_>>().join(", ");
                return Err(format!("Unknown guide topic '{name}'. Available: {valid}").into());
            };
            if output::is_json_mode() {
                return output::print_json(found);
            }
            println!(
                "\n  {} — {}\n\n{}\n",
                output::style("1;36", found.title),
                output::style("90", found.summary),
                found.body
            );
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_contains_core_topics() {
        assert!(list_topics().len() >= 8);
        assert!(find_topic("overview").is_some());
        assert!(find_topic("SECURITY").is_some());
        assert!(find_topic("testing").is_some());
        assert!(find_topic("does-not-exist").is_none());
    }
}
