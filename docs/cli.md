# Yav CLI Documentation

The `yav` CLI is the developer toolbelt for creating, developing, scaffolding, and deploying Yav web applications.

> **Global Flag:** Pass `--json` to emit machine-readable JSON output on supported commands (`guide`, `routes`, `doctor`, `check`, `rewrite`, `bench`). ANSI styling is automatically disabled when `--json` is set, when `NO_COLOR` / `CI` / `TERM=dumb` is active, or when output is piped.

---

## Commands Reference

### 1. `yav new <name> [--check] [--template <minimal|saas|ai-rag|docs>]`
Scaffolds a new Yav web project with Tailwind CSS, file-based routes, recommended configuration, and a root `AGENTS.md` guide for AI coding agents (offline `yav guide` commands, strict CSP/CSRF conventions, common pitfalls, template routes, and verification loop).

Without `--check`, the command reports the project as created but **not compiled**. Pass `--check` to run `cargo check` inside the generated directory before reporting success; it exits non-zero if the project does not build. Verification is opt-in because a fresh scaffold resolves its `yav` dependency from the registry and may need network access.

Pass `--template` to choose a starter layout: `minimal` (default), `saas`, `ai-rag`, or `docs`.

```bash
yav new my-app
cd my-app

# Scaffold a SaaS starter or AI/RAG starter:
yav new my-saas --template saas
yav new my-rag --template ai-rag

# or verify the generated project immediately:
yav new my-app --check
```

---

### 2. `yav dev [--port 3000] [--check-only]`
Starts the development server with:
- **Instant Hot Live Reload** via SSE and WebSocket.
- **Incremental Tailwind CSS compilation** (including an auto-generated `yav-ui-safelist.html` inside `$YAV_CACHE_DIR/tailwind` so `yav-ui` component classes are always preserved).
- **Browser Error Overlay** (Trusted-Types-safe glassmorphism dark-mode modal built via `createElement` + `textContent`, displaying compiler error traces directly on the page with automatic recovery upon saving the fix).
- **Passive Update Notifier** (checks crates.io at most once every 24h in a background task and prints a non-blocking notice when a newer `yav-cli` release is available, without modifying files).
- **`--check-only`**: Validates manifest, Tailwind CSS, and runs `cargo check --workspace --all-targets` without binding a port.

```bash
yav dev
# Or custom port:
yav dev --port 8080
```

---

### 3. `yav add <component> [--force]`
Adds production-ready, styled UI components directly to your `src/components/` directory (similar to shadcn/ui). The generated code is 100% yours to customize and modify. Pass `--force` (`-f`) to overwrite an existing component file.

```bash
yav add auth-card        # Login / Register card with validation inputs
yav add stat-grid        # 4-card responsive KPI metric grid
yav add data-table       # Searchable, paginated table with status badges
yav add pricing-table    # 3-tier pricing plans with features checklist
yav add navbar           # Responsive sticky navbar with logo and links
yav add drawer           # Sliding drawer / sheet overlay component
yav add command-menu     # Spotlight / Command palette modal with shortcuts
yav add stat-card        # KPI metric card with trend indicator and badge
yav add carousel         # Responsive media carousel with swipe and dots
yav add theme-selector   # Multi-theme dropdown & instant theme switcher (8 themes)
yav add motion           # Spring-physics motion container & gestures
yav add cursor-spotlight # Radial glow mouse-follower plate with CSS coordinates
yav add charts           # Server-rendered SVG Line/Bar/Donut/Sparkline charts panel
yav add data-grid        # Searchable, sortable, selectable enterprise DataGrid
yav add date-picker      # Accessible calendar DatePicker field
yav add input-otp        # Multi-digit 2FA/TOTP InputOtp verification block
yav add kanban-board     # Multi-column drag-and-drop Kanban board with LexoRank
yav add flow-canvas      # Interactive SVG node-graph and workflow builder canvas
yav add virtual-list     # 100,000+ row virtualized scroll container
yav add rich-editor      # Notion/TipTap-style rich text editor with toolbar
yav add ai-chat          # Streaming SSE AI chat interface
```

Once added, the component is automatically declared in `src/components/mod.rs` and can be imported immediately:

```rust
use crate::components::AuthCard;

rsx! {
    <AuthCard 
        title="Sign In" 
        subtitle="Access your member dashboard" 
        submit_label="Log In" 
    />
}
```

---

### 4. `yav build`
Builds your project for production:
- Compiles minified Tailwind CSS with full purging.
- Applies asset fingerprinting (`styles.[hash].css`) and pre-compresses `.gz` assets in a single in-memory pass.
- Generates `dist/asset-manifest.json`.
- Compiles the optimized Rust release binary.

```bash
# Standard production build
yav build

# Generate Cloudflare Containers wrangler.toml (`[[containers]]`), or Workers proxy+assets with `yav build --edge cloudflare`
yav deploy cloudflare

# Generate release binary and edge reverse-proxy/static bundle into `dist/`
# (`cloudflare`: wrangler.toml + worker.mjs, `deno`: deno.json + main.ts, `vercel`: vercel.json + api/index.mjs)
yav build --edge cloudflare
yav build --edge deno

# Optional explicit cross-compilation target triple:
yav build --target x86_64-unknown-linux-musl

# Aggressive binary size optimization (LTO, opt-level="z", strip, optional UPX compression)
yav build --size-opt

# Scan source code and tree-shake unused SVG icons at build time
yav build --tree-shake-icons
```

---

### 5. `yav update` (aliases: `yav up`, `yav upgrade`)
Checks crates.io, rebuilds the `yav` CLI and upgrades Yav dependencies in the current project. The CLI is built into a temporary directory and then swapped into place atomically, so the command also works on Windows where a running `yav.exe` cannot be overwritten in place. **Restart your shell after a CLI update** to use the new binary; there are no prebuilt release binaries yet, so the rebuild compiles from source and can take several minutes.

```bash
# Update both the yav CLI and the current project (if inside a Yav project)
yav update

# Display upstream changelog highlights and breaking changes before updating
yav update --changelog

# Only check for available updates without modifying files or installing
yav update --check

# Only update the yav CLI binary itself
yav update --self

# Only update the current project's manifests and Cargo.lock
yav update --project

# Build yav-cli from the official GitHub repository (main branch) instead of crates.io
yav update --git

# Force reinstallation of the CLI even if already up to date
yav update --force
```

Project updates rewrite Yav dependency versions in `package.yavml`, `package.yav`, `yav.toml` and `Cargo.toml`, preserving path/git dependencies and never downgrading a newer local version. Only the Yav crates that changed are refreshed in `Cargo.lock` (`cargo update -p <crate>`); unrelated dependencies are left untouched. The Tailwind standalone compiler is only downloaded when its pinned version is missing from the cache — `yav update` does not upgrade Tailwind itself. If crates.io cannot be reached, the project phase is skipped and the command exits non-zero instead of silently claiming success. `--self` and `--git` cannot be combined with `--project`; `--check` is always read-only.

If your installed CLI is `0.1.6` or older on Windows, its self-update still tries to overwrite its own running executable and fails. Upgrade once manually from a shell where `yav` is not running:

```bash
cargo install yav-cli --force
```

After that, subsequent `yav update` calls use the atomic replacement described above. The same applies to a `0.1.6` CLI built from crates.io: the self-update fix ships in the next published version, so a first manual install (or `cargo install --git https://github.com/isaacvay/yav.rs yav-cli`) is required to obtain it.

---

### 6. `yav check [--zero-js] [--affected] [--base <ref>]`
Verifies project configuration (`package.yavml`, legacy `package.yav`, or `yav.toml`), ensures Tailwind assets exist, and performs a fast `cargo check`.
- `--zero-js`: Audits `src/` for `<script` tags and client-side `yav:*` directives.
- `--affected`: Uses the reverse-dependency planner to scope `cargo check` only to crates impacted by current git changes.
- `--base <ref>`: Optional git base ref for `--affected` (e.g. `origin/main`).

```bash
yav check
yav check --zero-js
yav --json check --affected --base origin/main
```

---

### 7. `yav generate` (alias: `yav g`)
Scaffolds boilerplate for routes, functional components, layouts, administration dashboards, or AI-generated pages:

```bash
# Generate a new route handler in src/routes/
yav g route /dashboard
yav g route /blog/[slug]

# Generate a new component in src/components/
yav g component StatCard
yav g component user-profile

# Generate a layout wrapper in src/layouts/
yav g layout AdminLayout

# Scaffold a full admin CRUD panel with DataGrid, search, pagination, and modals
yav g admin
yav g admin --models User,Product,Order

# AI-assisted page scaffolding from natural-language descriptions
yav g page "dashboard with 3 KPI cards, a monthly revenue chart and a summary table" --route /analytics
```

---

### 8. `yav icon`
Explores, searches, and inspects the built-in 13,000+ SVG icons catalog (Classic/Lucide, Minimal/MynaUI, and System/Phosphor):

```bash
# Search icons by keyword
yav icon search user
yav icon search arrow

# List all icons or filter by category
yav icon list
yav icon list --category navigation

# Inspect code snippet and details for an icon
yav icon info home
```

---

### 9. `yav docker`
Generates an ultra-optimized, multi-stage production Docker deployment:

```bash
# Generate Dockerfile, docker-compose.yml, and .dockerignore
yav docker

# Overwrite existing docker files if needed
yav docker --force
```
* **Multi-Stage Build**: Caches cargo dependencies and compiles a standalone, statically linked binary.
* **Minimal Footprint**: Deploys on an Alpine/Distroless container with non-root security (`appuser`) and automated `/healthz` health checks, resulting in a production image under 30MB!

---

### 10. `yav sitemap`
Scans your `src/routes/` directory to generate standard `sitemap.xml` and `robots.txt` inside `[build].public_dir` (`public/` by default). Existing custom `robots.txt` rules are preserved unless `--force` is passed:

```bash
# Generate static search engine discovery files (preserves custom robots.txt)
yav sitemap --base-url https://example.com

# Overwrite custom robots.txt as well
yav sitemap --base-url https://example.com --force
```

### 11. `yav db`
Manages database initialization, schema versioning, and migration execution for SQLite and PostgreSQL:

```bash
# Initialize migrations/ directory and .env configuration
yav db init

# Create a new timestamped migration (e.g. migrations/1730000000_add_user_profiles.sql)
yav db new add_user_profiles

# Inspect live SQLite/migrations schema and generate CREATE TABLE / ALTER TABLE / INDEX diff migrations
yav db diff

# List existing migrations, applied state, and checksum verification
yav db status

# Apply pending Up SQL migrations against SQLite or PostgreSQL database
yav db migrate

# Roll back the most recently applied Down SQL migration (or N migrations with --steps)
yav db rollback
yav db rollback --steps 2

# Execute database seed data (migrations/seed.sql)
yav db seed
```

* **Automated Native Runner Execution**: Reads `DATABASE_URL` directly from `.env` or the environment. If targeting SQLite (`sqlite://app.db` or a file path), it executes migrations natively in Rust via `SqliteDatabaseAdapter` (`yav-cli` uses `default = ["sqlite"]`, while `yav` / `yav-server` keep `sqlite` opt-in); if targeting PostgreSQL (`postgres://...`), it executes natively via `PostgresDatabaseAdapter` when the `postgres` feature is enabled (falling back to `psql` otherwise).
* **Tamper-Evident SHA-256 Checksums**: Every applied migration records its cryptographic hash in the `_yav_migrations` journal table. If past migration files are altered or corrupted, `yav db status` flags the discrepancy immediately.
* **Up / Down Delimiters**: Each generated `.sql` file contains `-- Up` and `-- Down` sections for clean, reversible schema changes.

---

### 12. `yav codegen`
Generates client-side TypeScript interfaces from Rust models/DTOs or exports OpenAPI 3.1 specifications:

```bash
# Generate TypeScript definitions for frontend clients (types.d.ts by default)
yav codegen --ts
yav codegen --ts --output frontend/src/types.ts

# Generate OpenAPI 3.1 specification (openapi.json by default)
yav codegen --openapi
yav codegen --openapi --output docs/api.json
```
* **Full Route & Server Action Discovery**: Automatically discovers all file-based routes (`src/routes/`) as well as all RPC Server Actions decorated with `#[server]` across `src/`, generating typed endpoint unions (`YavServerEndpoints`) in TypeScript and `POST` operations with schemas in `openapi.json`.
* **Type-Safety across the Wire**: Ensures client-side forms and API fetchers stay in sync with Rust structs and enum types.
* **OpenAPI 3.1 Ecosystem**: Export specifications directly to Postman, Insomnia, or client SDK generators.

---

### 13. `yav analyze`
Audits your Yav application performance, bundle sizes, static assets, dependencies, and readiness scorecard:

```bash
# Standard project audit
yav analyze

# Inspect compiled target artifacts and per-crate bundle size breakdown
yav analyze --bundle

# Display dependency tree summary, duplicate versions, and unvetted source warnings
yav analyze --deps

# Generate a CycloneDX 1.5 Software Bill of Materials (sbom.cdx.json)
yav analyze --sbom
yav analyze --sbom --output target/sbom.json
```
* **Route & Component Inventory**: Counts pages, dynamic parameters, and custom components.
* **Asset & CSS Inspection**: Analyzes stylesheet size and flags unoptimized large images (> 250 KB PNG/JPG vs WebP/AVIF).
* **Readiness Scorecard**: Verifies ETag caching, Motion runtime status, sitemap/robots, and PWA setup.
* **Supply Chain Security**: Emits compliant CycloneDX 1.5 JSON SBOMs directly from `Cargo.lock`.

---

### 14. `yav pwa`
Scaffolds a complete Progressive Web App (PWA) setup into `[build].public_dir` (`public/` by default) with installable app manifests (`manifest.webmanifest` and `manifest.json`), offline caching (`sw.js`), and fallback pages (`offline.html`):

```bash
# Generate manifest.json, sw.js (Service Worker), and offline.html
yav pwa

# Overwrite existing PWA assets
yav pwa --force
```
* **Offline-Ready Service Worker**: Automatically caches static assets (cache-first) and provides an offline fallback page for document navigations (network-first).
* **Web App Manifest**: Configures app name, icons (192px and 512px SVG), splash background color, and standalone display.

---

### 15. `yav test`
Runs the test suite across the workspace or a specific package, with full argument passthrough to `cargo test` and integrated testing flags:

```bash
# Run all tests in the workspace
yav test

# Run tests matching a specific name filter
yav test my_test_name

# Target a specific crate / package
yav test -p yav-core
yav test -p yav-server

# Pass flags directly to the test binary (e.g. show stdout output, run ignored tests)
yav test -- --nocapture
yav test -- --ignored

# Integrated testing flags
yav test --e2e              # Run end-to-end headless browser tests
yav test --visual           # Visual regression and pixel diff tests
yav test --coverage         # Generate HTML code coverage reports
yav test --snapshot         # Update/verify HTML output snapshots via insta
yav test --affected         # Scope cargo test to crates impacted by git changes
yav test --affected --base origin/main
```
* **Seamless Argument Forwarding**: All trailing arguments and options are forwarded directly to `cargo test`.
* **Visual Status Banner**: Prints formatted summary headers and clear success/failure indicators.

---

### 16. `yav run <script>`
Executes a custom script defined in the `[scripts]` section of `package.yavml` (similar to `npm run <script>`):

```bash
yav run dev
yav run lint
```

---

### 17. `yav deploy <target>`
Scaffolds production deployment configurations for cloud platforms, containers, serverless, and native cross-platform targets:

```bash
# Cloud PaaS & Containers
yav deploy fly          # Generates fly.toml for Fly.io
yav deploy shuttle      # Generates Shuttle.toml for Shuttle.rs
yav deploy railway      # Generates railway.json for Railway.app
yav deploy render       # Generates render.yaml for Render.com
yav deploy systemd      # Generates hardened <app>.service unit for Linux Systemd
yav deploy caddy        # Generates production Caddyfile reverse proxy
yav deploy docker       # Multi-stage Dockerfile with Cargo layer caching
yav deploy compose      # docker-compose.yml with Postgres & Redis services

# Serverless (AWS Lambda & Cloudflare Workers)
yav deploy serverless --provider lambda      # AWS Lambda SAM template (template.yaml)
yav deploy serverless --provider cloudflare  # Cloudflare Worker config (wrangler.toml)

# Native Desktop, Mobile & Terminal
yav deploy tauri        # Scaffolds Tauri v2 desktop application (src-tauri/)
yav deploy mobile       # Scaffolds native Mobile WebView bridge (mobile/)
yav deploy tui          # Scaffolds a Ratatui-based Terminal UI runner (src/bin/tui.rs)
```

---

### 18. `yav ext`
Installs or checks the status of the official Yav syntax highlighting and snippets extension across VS Code, Cursor, VS Code Insiders, and VSCodium:

```bash
yav ext install
yav ext status
```

---

### 19. `yav doctor`
Diagnoses your local environment, Rust toolchains, project health, security vulnerabilities, and runtime dependencies:
- **Rust Toolchain**: Verifies `rustc` and `cargo` versions in `PATH`.
- **Manifest Health**: Validates `package.yavml` structure, package name, version, and server bindings.
- **Standalone Tailwind CSS**: Checks whether the cached standalone binary is present or ready for download.
- **Routes Directory**: Audits `src/routes/` for root `index.rs` or `page.rs`, layouts, and missing route endpoints.
- **Port Availability**: Checks if the configured HTTP port (e.g. `3000`) is free or currently bound by another process.
- **Security Audit**: Runs `cargo audit` in the background to detect vulnerable dependency advisories.
- **Automatic Repair (`--fix`)**: Creates missing project directories and initializes a default manifest automatically.

```bash
# Diagnostic report
yav doctor

# Diagnostic report with automated repair of missing directories and manifest
yav doctor --fix
```

---

### 20. `yav routes`
Inspects all file-based routes discovered under `src/routes/` and displays a formatted table in the terminal:
- **HTTP Methods**: Automatically detects `GET`, `POST`, `PUT`, `DELETE` handlers defined in each route file.
- **URL Pattern**: Displays the final URL route pattern, including dynamic segments (`/users/:id`, `/docs/*slug`).
- **Source File**: Links directly to the underlying file path (`src/routes/users/_id_.rs`).
- **Active Layouts & Middlewares**: Lists the hierarchical chain of `_layout.rs` and `_middleware.rs` files wrapping each route.

```bash
yav routes
```

---

### 21. `yav export`
Performs **Static Site Generation (SSG)** and full-site SEO packaging into `dist/` (or `--output` / `[build].out_dir`):
- **Method-Aware Route Rendering**: Renders all static `GET` routes plus dynamic routes registered with `.static_paths(...)` concurrently (`--jobs`), while safely skipping `POST`-only actions, non-HTML API endpoints, and redirect/error status codes.
- **Asset Pipeline Integration**: Runs Tailwind JIT compilation and `AssetPipeline` (fingerprinting, CSS/HTML minification, `.gz` precompression, and `dist/asset-manifest.json`) *before* prerendering HTML so pages reference hashed production assets.
- **Native SEO & `--base-url`**: Applies `SiteSeo`, auto-canonical URLs, OpenGraph, Twitter Cards, subpath rewriting (`https://user.github.io/repo`), `404.html`, `sitemap.xml`, and `robots.txt` (preserving custom `public/robots.txt` and `src/routes/sitemap.rs`/`robots.rs`).
- **Hosting Targets & CSP**: Emits host-tailored configs (`_headers` with SHA-256 CSP script hashes, `_redirects`, `.nojekyll`, or `vercel.json`), `.gz` precompressed HTML/XML, and runs a static integrity audit (`--strict`).

```bash
# Export to dist/ with production optimization
yav export --output dist --base-url https://my-site.com --release --clean

# Target Vercel with flat .html URLs
yav export --target vercel --trailing-slash file --base-url https://my-site.vercel.app

# Local static CDN preview (serves clean URLs, 404.html, .gz, _headers, and _redirects)
yav preview --dir dist --port 4173
```

---

### 22. `yav bench`
Runs automated performance benchmarks covering SSR rendering throughput, HTML entity escaping, and router radix trie resolution:

```bash
# Run the complete benchmark suite
yav bench

# Target specific benchmark suites, loopback HTTP, or JSON output
yav bench --ssr
yav bench --router
yav bench --escaping
yav bench --http --json
```

---

### 23. `yav docs`
Launches the interactive component documentation server and live code playground:
- **Component Storybook**: Interactive gallery featuring all built-in UI components with live prop controls and code copy.
- **Live RSX Playground**: Client-side interactive editor for prototyping RSX markup and theme tokens.

```bash
# Launch documentation server (default: port 4000)
yav docs --serve
yav docs --serve --port 8080
```

---

### 24. `yav workspace`
Provides first-class Cargo monorepo workspace orchestration for multi-app repositories:

```bash
# Initialize a new workspace manifest
yav workspace init my-workspace

# List all discovered member applications and packages
yav workspace list

# Build all workspace applications in parallel
yav workspace build

# Check all workspace crates simultaneously
yav workspace check
```

---

### 25. `yav migrate` (alias: `yav import`)
Analyzes legacy frontend codebases and scaffolds automatic migration paths to Yav:
- **Supported Frameworks**: Next.js (App Router & Pages Router), Leptos, and Actix-web.
- **Route Translation**: Automatically converts file-based routes (e.g. `app/[slug]/page.tsx`) to Yav route conventions (`src/routes/[slug].rs`).
- **Dependency & Component Mapping**: Maps React/Leptos components to corresponding `yav-ui` primitives.

```bash
# Analyze a Next.js project and output migration recommendations
yav migrate nextjs --path ./next-app

# Scaffold starter routes & package.yavml in the current directory from an existing project
yav migrate --from nextjs --path ./next-app --apply

# Migrate from Leptos or Actix-web
yav migrate leptos --path ./leptos-app
yav migrate actix --path ./actix-app
```

---

### 26. `yav preview [--dir dist] [--host 127.0.0.1] [--port 4173]`
Serves an exported static site locally while honoring `_headers`, `_redirects`, `404.html`, clean URLs, and pre-compressed `.gz` assets:

```bash
yav preview --dir dist --port 4173
```

---

### 27. `yav guide [topic]`
Displays concise, offline Yav.rs guides embedded directly inside the `yav` binary (ideal for developers offline and coding agents):

```bash
# List all available topics
yav guide

# Read a specific guide (overview, routing, server, ui, security, testing, cli, integrations)
yav guide security
yav --json guide overview
```

---

### 28. `yav rewrite --pass <pass> [--check|--write] [--path <dir>]`
Runs idempotent source audit and rewrite passes for strict CSP and DOM safety:
- `no-cdn-csp`: flags/removes external CDN `<script>`/`<link>` tags incompatible with strict default CSP.
- `safe-dom`: flags unsafe DOM APIs such as deprecated `document.execCommand`.
- `escape-url-strict`: checks URL escaping usage.
- `all`: runs every pass together.

```bash
yav --json rewrite --pass no-cdn-csp --check --path examples
yav rewrite --pass all --check
```

---

### 29. `yav lsp [--tower]`
Starts the built-in stdio JSON-RPC 2.0 Language Server for `.yav` and `.rs` `rsx!` files (completions for `yav-ui` components, `yav:*` attributes, Tailwind utilities, and real icons; hover tooltips; `textDocument/definition`; diagnostics for unclosed frontmatter and `document.execCommand`):

```bash
# Built-in zero-extra-dep stdio LSP
yav lsp

# Async tower-lsp-server backend (requires compiling yav-cli with --features lsp-tower)
yav lsp --tower
```

Starter editor configurations live under `editors/` (`vscode`, `zed`, `neovim`, `sublime`).

---

### Note on `yav update` Checksum Verification
`yav update` currently compiles from source via `cargo install --locked`. The CLI also includes `update_cmd::verify_download_sha256` and `update_cmd::verify_sha256sums_manifest` ready for future precompiled binary updates alongside the multi-OS matrix in `.github/workflows/release-audit.yml`.
