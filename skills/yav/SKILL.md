---
name: yav
description: Build, verify, secure, and test full-stack Rust web applications with Yav.rs (v0.3.1). Use when working in a repository that depends on `yav`, `yav-core`, `yav-server`, or contains `package.yavml`.
---

# Yav.rs Engineering Skill

## First Commands

Inspect the project before editing:

```bash
yav guide overview
yav --json routes
yav --json doctor
```

## Non-Negotiable Conventions

1. **Zero-JS & Strict CSP by default**
   - Do not add external CDN scripts or stylesheets (`cdn.tailwindcss.com`, `fonts.googleapis.com`) to layouts; serve compiled local `/styles.css` so the default CSP (`style-src 'self' 'unsafe-inline'`) stays clean with zero browser console errors.
   - Pass `CspNonce` to any inline `<script>` block that cannot be avoided.
   - Never use `document.execCommand`; use the Selection/Range API.
2. **Security defaults**
   - Keep CSRF protection enabled on state-changing routes and include `{csrf_field(...)}` inside forms.
   - Validate user input using `FromFormData` and `yav_core::refined::{NonEmptyString, Slug, EmailAddr, SafeRelativePath, BoundedI64, Percentage}`.
   - Escape dynamic strings with `yav_core::{escape_html, escape_attribute, escape_url}`; never pass untrusted HTML into `Node::raw(...)` without sanitizing (`yav_build::sanitize_html5` when `a11y`/`ammonia` is enabled).
   - Never swallow errors silently or leak internal database/filesystem details in HTTP 500/400 responses.
3. **Macros & Routing**
   - File-system routes live under `src/routes/` (`index.rs`, `_id_.rs` recommended or `[id].rs` with `#[path]`, `[...slug].rs`, `[[...slug]].rs`, `_layout.rs` / `layout.rs`, `_middleware.rs` / `middleware.rs`).
   - Use `rsx!` for markup, `#[component]` for reusable UI, and `#[server]` for server actions (`json`, `auth = "role"`, `rate_limit`, `cache_tag`).
4. **Testing & Fault Resilience**
   - Test HTTP flows in-process with `yav_server::testing::{TestClient, DomAssert}` (cookie jar + CSRF persistence).
   - Use `yav_server::sim::{SimClock, SimRng, SimFs, FaultPlan, FaultInjectingDatabase}` for deterministic expiration/retry/rollback tests without `sleep` or mock frameworks.
   - Use `yav_server::verify::{FlowModel, explore_bounded, check_random_sequences}` to check auth/CSRF/idempotence invariants and shrink counterexamples.
   - Use `yav_server::concurrency::{all_bounded, try_all_bounded, race_ok}` when fanning out across upstream fragments, replicas, or LLM providers.

## Verification Loop After Every Edit

```bash
yav --json rewrite --pass all --check
yav --json check --affected
yav test --affected
```

For full verification before release:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```
