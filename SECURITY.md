# Security Policy

## Supported versions

| Version | Supported |
| --- | --- |
| `0.3.1` (current workspace version, published on crates.io) | Yes |
| `0.1.x` / `0.2.x` / `0.3.0` older releases | No — upgrade to 0.3.1 |
| Unreleased `main` | Best effort; not recommended for production |

Yav is pre-1.0. Security fixes land on `main` and are released as the next
`0.3.x` patch; there are no long-term support branches yet.

> **Historical metadata caveat:** the `0.1.5` artifact on crates.io declared
> `rust-version = 1.75`, while its locked dependency graph required **Rust
> 1.88**, so `cargo install yav-cli` on 1.75 was accepted and then failed to
> compile. `0.1.6` declared `rust-version = 1.88`, and the current release (`0.3.1`) requires **Rust 1.94**.

## Reporting a vulnerability

**Please do not open a public GitHub issue for security vulnerabilities.**

Send a private report to **isaacyavs@gmail.com** with the subject
`[SECURITY] yav.rs: <short summary>`. Include:

- the affected crate and version / commit,
- a minimal reproducer (request, payload, or code snippet),
- the impact you believe it has,
- whether you have already disclosed it anywhere.

Expected handling: acknowledgement within 5 business days, an assessment and
fix plan within 15 business days, and a coordinated disclosure once a fix is
available. If you do not hear back within 5 business days, please re-send —
do not escalate to a public issue without giving us that window.

Please do **not** run destructive tests against third-party deployments, and
do not include real credentials or personal data in the report.

## Security-relevant design notes

These are the controls currently implemented; they are also the areas where
regressions matter most.

- **Sessions**: AES-256-GCM encrypted cookies authenticated with HMAC.
  If `SESSION_SECRET` / `YAV_SECRET` is unset, the process generates **one**
  ephemeral CSPRNG secret, logs a warning and starts. Sessions are then
  invalidated on every restart and are **not** shared between instances — set
  the variable for any multi-instance deployment. Generated systemd/Docker
  units require it explicitly. Flash cookies follow the same behaviour (no
  startup panic), and legacy flash payloads without an expiry are rejected.
- **Passwords**: PBKDF2-HMAC-SHA256 hashing (one reused HMAC instance per
  derivation). Login is a synchronous CPU-bound operation; put a rate limiter
  in front of it.
- **JWT**: `JwtManager::verify_with_config` / `verify_at` enforce `alg`, `exp`,
  `nbf`, optional `iss`/`aud`, optional future-`iat` rejection and configurable
  clock leeway. The legacy `verify()` keeps its permissive behaviour for
  backwards compatibility — **use the config-aware API for new code**.
- **CSRF**: `CsrfConfig` + `csrf_middleware` enforce a session-bound token on
  POST/PUT/PATCH/DELETE, via the `x-csrf-token` header or the `_csrf` form
  field, with constant-time comparison and configurable path exemptions.
  It is **enabled by default** (`CsrfConfig::default().enabled == true`).
  Disable it explicitly with `CsrfConfig::disabled()` for bearer-token-only
  JSON APIs, or customise it via `YavApp::csrf_protection(...)`.
- **CSP**: per-response nonces injected into `<script>` tags. Keep inline
  handlers out of components; use `yav:*` declarative attributes.
- **WebAuthn / passkeys**: built-in ES256 (P-256) signature verification with a
  COSE_Key CBOR decoder (rejects empty/tampered assertions), plus optional
  `webauthn-rs 0.6` (`webauthn` feature) for full attestation, resident keys,
  and conditional UI.
- **Web Push**: real ES256 ECDSA VAPID JWTs (`p256 0.14`) and RFC 8291 `aes128gcm`
  payload encryption. Keep the VAPID private key out of source control.
- **Escaping & Refined Types**: `Node::text` and `Element::attr` escape by default;
  `escape_url` blocks protocol-relative `//` and `/\` bypasses. `Node::raw` is only
  safe for static trusted markup. Validated domain types live in `yav_core::refined`
  (`NonEmptyString`, `Slug`, `EmailAddr`, `Percentage`, `BoundedI64`, `SafeRelativePath`).
- **Trusted Types & DOM Safety**: `micro_actions.js` installs a `yav-html` Trusted Types
  policy; `ws.js` and `signals.js` sanitize fragments via inert `DOMParser`; `turbo_stream.rs`,
  `motion.js`, and `reload.rs` avoid `innerHTML` assignments.
- **CSPRNG Fail-Closed & Zeroization**: `try_generate_crypto_salt_16`,
  `CspNonce::try_generate`, `MemoryStorageAdapter::try_default`,
  `try_csprng_hex_lock`, and `CsrfToken::try_random_seed` fail closed on OS CSPRNG
  errors; secret buffers wipe on `Drop` via `zeroize`.
- **CLI & Cache Hardening**: user arguments are shell-escaped; `yav_build::cache_store`
  enforces `YAV_CACHE_DIR` / `YAV_CACHE_MAX_GB`, refuses symlinks, writes atomically via
  `create_new`, and verifies SHA-256 digests in constant time (`sha256_file_hex`,
  `verify_digest_hex_constant_time`). Tailwind standalone binaries (`3.4.17`, `4.3.5`)
  are streamed to disk and rejected without a matching SHA-256 pin. `update_cmd::verify_sha256sums_manifest`
  is ready for future precompiled CLI release downloads.
- **Studio & Error Masking**: `YavApp::studio_protected` mandates an authorization
  predicate before mounting `/_yav/studio`. Production mode masks internal details in
  both HTML (`YavError::into_response`) and RFC 9457 JSON (`into_problem_response`).
- **Zero-CDN Default CSP**: `yav export` and `yav new` emit strict CSP without
  external Google Fonts or Tailwind CDN origins; enforced in CI via
  `yav rewrite --pass no-cdn-csp --check`.
- **Fuzzing, E2E & Policy Audits**: 5 `cargo-fuzz` targets (`fuzz/`), Playwright
  Chromium E2E (`e2e/`), `cargo audit`, and `cargo deny check` (`deny.toml`).
- **Markdown preview & HTML5 sanitization**: `MarkdownEditor::preview_html` runs an allowlist
  sanitizer; `yav_build::sanitize_html5` uses `ammonia 4.2` (feature `ammonia`) or
  `html5ever`/`scraper` (feature `a11y`). Raw caller HTML is only emitted through the
  explicit `preview_html_trusted()` escape hatch.

## Known gaps

Known limitations that affect the security posture: CSRF is enabled
by default but session revocation still requires configuring a
`SessionRevocationList`; rate limiting is optional and must be enabled explicitly;
the default built-in passkey verifier (without feature `webauthn`) does not validate
attestation chains. Web Push endpoints are validated by an SSRF guard (https-only,
no userinfo, no private/loopback/link-local hosts, no redirects), but applications
should still keep their own allowlist of trusted push services.

The default CSP uses a per-response nonce plus `'strict-dynamic'`; it no
longer permits arbitrary HTTPS scripts, and the nonce-less fallback policy
allows `script-src 'self'` only. Applications needing a CDN must add the
exact origin through a custom policy.
