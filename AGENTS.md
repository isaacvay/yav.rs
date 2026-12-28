# AGENTS.md — Yav.rs Repository

> Guide for AI coding agents contributing to the **Yav.rs** monorepo (`v0.3.1`).
> See also `llms.txt` and `skills/yav/SKILL.md`.

## First Commands

```bash
cargo run -p yav-cli -- guide overview
cargo run -p yav-cli -- --json rewrite --pass all --check
```

## Workspace Map

- `crates/yav` — umbrella facade re-exporting core, macros, router, server, ui, icons, build.
- `crates/yav-core` — `Node`/`Element` SSR renderer, escaping, i18n, signals (`TrackedSignal`, `create_effect`), `refined`, `runtime/*.js`.
- `crates/yav-macros` — `rsx!`, `#[component]`, `#[server]`, `auto_routes!`, `#[derive(FromFormData, ApiSchema, Model)]`, `#[transactional]`.
- `crates/yav-router` — file-system router & `RouteTrie`.
- `crates/yav-server` — `YavApp`, middleware (CSRF, CSP nonces, HSTS), sessions, auth, Studio (`studio_protected`), `sim`, `verify`, `concurrency`, `async_adapters`, RFC 9457 errors.
- `crates/yav-ui` — 57 UI modules gated across `core`, `forms`, `data`, `charts`, `editors`, `saas`, `experimental-3d` (`default = ["full"]`).
- `crates/yav-icons` — compiled SVG families (`classic` default, `minimal`, `system`).
- `crates/yav-build` — `package.yavml`, Tailwind v3/v4 runner, `cache_store`, `html_sanitizer` (`ammonia`), `tantivy_search`, `a11y`.
- `crates/yav-cli` — `yav` binary (`new`, `dev`, `build`, `export`, `preview`, `check`, `test`, `guide`, `rewrite`, `lsp [--tower]`, `analyze`, `db`, `icon`, `update`, etc.).
- Excluded standalone projects: `examples/dashboard`, `examples/saas-tracker`, `test-app`, `fuzz`, `e2e`.

## Engineering Rules

- **Zero-CDN default CSP**: never introduce external CDN `<script>`, `<link>`, or CSS `@import url(...)` tags in examples, templates, or `test-app/`. Check with `yav --json rewrite --pass no-cdn-csp --check`.
- **Fail-closed security**: CSRF stays on by default; never fall back to predictable timestamps/PIDs when OS CSPRNG fails; never add `expect("Lock poisoned")` or silent error swallowing in production paths; never pass untrusted HTML to `Node::Raw(...)` without sanitization.
- **MSRV**: preserve **Rust 1.94** compatibility (`rust-version = "1.94"`).
- **Icons**: `crates/yav-icons/src/catalog/*.rs` is generated — do not hand-edit.
- **No Node toolchain**: framework runtime and examples must build and run purely with Cargo.
- **Docs**: keep Markdown links relative (no `file:///` URLs); sync versions with root `Cargo.toml`.

## Verification Loop

```bash
cargo fmt --all -- --check
cargo check -p yav-ui --no-default-features --features core --locked
cargo check -p yav-server --locked
cargo check -p yav-cli --features lsp-tower,dx-inspect --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo test --manifest-path examples/dashboard/Cargo.toml --locked
cargo test --manifest-path examples/saas-tracker/Cargo.toml --locked
cargo test --manifest-path test-app/Cargo.toml --locked
```
