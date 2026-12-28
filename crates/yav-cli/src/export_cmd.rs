//! Static site generation (SSG) command (`yav export`).
//!
//! Orchestrates a complete production static export into `dist/` (or custom directory):
//! - Respects `package.yavml` (`[build]`, `[tailwind]`, `[assets]`, `[pwa]`)
//! - Optional safe clean (`--clean`), `--release` SSR compilation, and bounded concurrency (`--jobs`)
//! - Tailwind CSS JIT build -> `AssetPipeline` fingerprinting, CSS/HTML minification, `.gz` precompression,
//!   and `asset-manifest.json` generation *before* SSR prerendering so HTML references fingerprinted assets
//! - Method-aware route discovery + JSON `ExportReport` handoff from `YavApp::export_static_with_options`
//! - Native Yav SEO enrichment (`canonical`, OpenGraph, Twitter Cards, `sitemap.xml`, `robots.txt`, `404.html`)
//! - Target-aware static CDN hosting configs (`_headers` with SHA-256 CSP script hashes, `_redirects`,
//!   `.nojekyll`, `vercel.json`)
//! - Post-export static audit (broken internal links, skipped dynamic routes, `.gz` savings)

use clap::ValueEnum;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;
use yav_build::{
    generate_service_worker, precompress_asset, AssetManifest, AssetPipeline, PackageYav,
    PwaConfig, TailwindManager,
};
use yav_router::FileSystemRouter;
use yav_server::seo::{
    enrich_seo_head_tags, extract_base_subpath, normalize_canonical_url, rewrite_subpath_urls,
    RobotsTxt, Sitemap, SitemapEntry,
};
use yav_server::{compute_inline_script_csp_hashes, ExportReport, TrailingSlashMode};

/// Static hosting provider target for `yav export --target`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportTarget {
    #[default]
    Generic,
    Cloudflare,
    Netlify,
    #[value(name = "github-pages", alias = "gh-pages")]
    GithubPages,
    Vercel,
    S3,
}

/// Trailing slash / HTML filename layout flag for `yav export`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportTrailingSlash {
    /// Emit `/about` -> `dist/about/index.html`
    #[default]
    Dir,
    /// Emit `/about` -> `dist/about.html`
    File,
}

impl From<ExportTrailingSlash> for TrailingSlashMode {
    fn from(value: ExportTrailingSlash) -> Self {
        match value {
            ExportTrailingSlash::Dir => TrailingSlashMode::Directory,
            ExportTrailingSlash::File => TrailingSlashMode::File,
        }
    }
}

/// Full configuration options for `yav export`.
#[derive(Debug, Clone)]
pub struct ExportCliOptions {
    pub output: Option<String>,
    pub base_url: String,
    pub release: bool,
    pub clean: bool,
    pub target: ExportTarget,
    pub trailing_slash: ExportTrailingSlash,
    pub jobs: usize,
    pub no_sitemap: bool,
    pub no_robots: bool,
    pub no_minify: bool,
    pub no_fingerprint: bool,
    pub strict: bool,
}

impl Default for ExportCliOptions {
    fn default() -> Self {
        Self {
            output: None,
            base_url: "https://example.com".to_string(),
            release: false,
            clean: false,
            target: ExportTarget::Generic,
            trailing_slash: ExportTrailingSlash::Dir,
            jobs: 8,
            no_sitemap: false,
            no_robots: false,
            no_minify: false,
            no_fingerprint: false,
            strict: false,
        }
    }
}

/// Tracks the outcome of the SSR export subprocess.
enum SsrExportStatus {
    NotAttempted,
    Succeeded,
    Failed(Option<i32>),
    LaunchFailed(String),
}

/// Executes static site export with full CLI options.
pub async fn run_with_options(opts: &ExportCliOptions) -> Result<(), Box<dyn std::error::Error>> {
    let json_mode = crate::output::is_json_mode();
    if !json_mode {
        println!("\n  \x1b[1;36myav export\x1b[0m \x1b[90m— Static Site & SEO Generator\x1b[0m\n");
    }

    let start_time = Instant::now();
    let manifest = PackageYav::discover_in(Path::new(".")).unwrap_or_default();

    let resolved_output = opts
        .output
        .clone()
        .unwrap_or_else(|| manifest.build.out_dir.clone());
    let out_path = Path::new(&resolved_output);
    let public_dir_str = if manifest.build.public_dir.trim().is_empty() {
        "public"
    } else {
        manifest.build.public_dir.as_str()
    };
    let public_dir = Path::new(public_dir_str);
    let minify = manifest.build.minify && !opts.no_minify;
    let fingerprint = manifest.build.fingerprint && !opts.no_fingerprint;
    let subpath = extract_base_subpath(&opts.base_url);

    // 0. Optional safe `--clean`
    if opts.clean && out_path.exists() {
        clean_export_dir_safely(out_path)?;
    }
    if !out_path.exists() {
        fs::create_dir_all(out_path)?;
    }

    if !json_mode {
        println!(
            "  Target output directory : \x1b[1m{}\x1b[0m",
            out_path.display()
        );
        println!("  Canonical base URL      : {}", opts.base_url);
        println!(
            "  Pipeline flags          : minify={} fingerprint={} release={} jobs={}",
            minify,
            fingerprint,
            opts.release,
            opts.jobs.clamp(1, 64)
        );
    }

    // 1. JIT Tailwind compilation if enabled in package.yavml
    if manifest.tailwind.enabled {
        let input_css = Path::new(&manifest.tailwind.input);
        let output_css = Path::new(&manifest.tailwind.output);
        if input_css.is_file() {
            if !json_mode {
                println!(
                    "  Compiling Tailwind CSS JIT (v{})...",
                    manifest.tailwind.version
                );
            }
            let mgr = TailwindManager::new(&manifest.tailwind.version);
            let content_paths = vec![Path::new("src").to_path_buf(), public_dir.to_path_buf()];
            match mgr
                .run_build(input_css, output_css, &content_paths, minify)
                .await
            {
                Ok(()) => {
                    if !json_mode {
                        println!(
                            "    \x1b[32m[OK]\x1b[0m Compiled Tailwind CSS ➜ {}",
                            output_css.display()
                        );
                    }
                }
                Err(e) => {
                    eprintln!("    \x1b[33m! Warning: Tailwind JIT compilation failed: {e}\x1b[0m")
                }
            }
        }
    }

    // 2. Purge stale manifest, then process public/ and [assets].static_dirs BEFORE SSR export
    //    so `HtmlPage` / `resolve_asset_path()` resolves fingerprinted asset URLs into exported HTML.
    let stale_manifest = out_path.join("asset-manifest.json");
    if stale_manifest.is_file() {
        let _ = fs::remove_file(&stale_manifest);
    }

    let mut merged_manifest = AssetManifest::new();
    let mut source_asset_dirs: Vec<PathBuf> = Vec::new();
    if public_dir.is_dir() {
        source_asset_dirs.push(public_dir.to_path_buf());
    }
    for extra in &manifest.assets.static_dirs {
        let p = PathBuf::from(extra);
        if p.is_dir() && p != public_dir {
            source_asset_dirs.push(p);
        }
    }

    if !source_asset_dirs.is_empty() {
        if !json_mode {
            println!("  Processing static assets (fingerprint={fingerprint}, minify={minify})...");
        }
        for dir in &source_asset_dirs {
            let sub_manifest =
                AssetPipeline::copy_dir_with_options(dir, out_path, fingerprint, minify)?;
            for (orig, resolved) in sub_manifest.entries() {
                merged_manifest.insert(orig.clone(), resolved.clone());
            }
            // Mirror into `dist/public/` so `/public/*` asset links resolve directly even on hosts without `_redirects`
            let target_public = out_path.join("public");
            fs::create_dir_all(&target_public)?;
            let _ = AssetPipeline::copy_dir_with_options(dir, &target_public, fingerprint, minify)?;
        }
        if !merged_manifest.is_empty() {
            merged_manifest.save(out_path.join("asset-manifest.json"))?;
        }
        if !json_mode {
            println!(
                "    \x1b[32m[OK]\x1b[0m Processed {} static asset(s) + companion .gz",
                merged_manifest.len()
            );
        }
    }

    // 3. Method-aware route discovery (skip POST-only, dynamic, internal, sitemap/robots files)
    let routes_dir = Path::new("src/routes");
    let router = if routes_dir.exists() {
        FileSystemRouter::scan_dir(routes_dir)?
    } else {
        FileSystemRouter::new()
    };

    let mut expected_get_routes: Vec<String> = Vec::new();
    let mut fs_dynamic_routes: Vec<String> = Vec::new();
    for route in router.routes() {
        let p = &route.path_pattern;
        if matches!(
            p.as_str(),
            "/health" | "/healthz" | "/readyz" | "/metrics" | "/sitemap.xml" | "/robots.txt"
        ) {
            continue;
        }
        let methods = crate::routes_cmd::detect_http_methods(&route.file_path);
        let has_get = methods.split(',').any(|m| m.trim() == "GET");
        if !has_get {
            continue;
        }
        if p.contains(':') || p.contains('*') || p.contains('{') {
            fs_dynamic_routes.push(p.clone());
            continue;
        }
        expected_get_routes.push(p.clone());
    }

    if expected_get_routes.is_empty() && !routes_dir.exists() {
        expected_get_routes.push("/".to_string());
    }
    expected_get_routes.sort();
    expected_get_routes.dedup();
    fs_dynamic_routes.sort();
    fs_dynamic_routes.dedup();

    if !json_mode {
        println!(
            "  Discovered {} static GET route(s) ({} dynamic pattern(s)):",
            expected_get_routes.len(),
            fs_dynamic_routes.len()
        );
        for route in &expected_get_routes {
            println!("    - {route}");
        }
    }

    // 4. Execute SSR export inside the user project binary (if executable project)
    let report_temp =
        std::env::temp_dir().join(format!("yav_export_report_{}.json", std::process::id()));
    let _ = fs::remove_file(&report_temp);

    let mut ssr_status = SsrExportStatus::NotAttempted;
    if !cfg!(test)
        && Path::new("package.yavml").is_file()
        && Path::new("Cargo.toml").is_file()
        && Path::new("src/main.rs").is_file()
    {
        if !json_mode {
            println!("  Rendering routes via Yav SSR export engine...");
        }
        let mut cmd = tokio::process::Command::new("cargo");
        cmd.arg("run");
        if opts.release {
            cmd.arg("--release");
        }
        cmd.arg("--quiet")
            .env("YAV_EXPORT_DIR", out_path.as_os_str())
            .env("YAV_EXPORT_BASE_URL", &opts.base_url)
            .env("YAV_EXPORT_MINIFY", if minify { "1" } else { "0" })
            .env(
                "YAV_EXPORT_TRAILING_SLASH",
                match opts.trailing_slash {
                    ExportTrailingSlash::Dir => "dir",
                    ExportTrailingSlash::File => "file",
                },
            )
            .env("YAV_EXPORT_JOBS", opts.jobs.clamp(1, 64).to_string())
            .env(
                "YAV_EXPORT_NO_SITEMAP",
                if opts.no_sitemap { "1" } else { "0" },
            )
            .env("YAV_EXPORT_REPORT", &report_temp);

        if opts.release {
            cmd.env("YAV_ENV", "production");
        }

        match cmd.status().await {
            Ok(status) if status.success() => ssr_status = SsrExportStatus::Succeeded,
            Ok(status) => ssr_status = SsrExportStatus::Failed(status.code()),
            Err(e) => ssr_status = SsrExportStatus::LaunchFailed(e.to_string()),
        }
    }

    let ssr_report: Option<ExportReport> = fs::read_to_string(&report_temp)
        .ok()
        .and_then(|raw| serde_json::from_str::<ExportReport>(&raw).ok());
    let _ = fs::remove_file(&report_temp);

    // 5. Verify SSR routes or generate clean SEO-ready fallback HTML + 404.html
    let mut exported_count = 0usize;
    let mut exported_routes: Vec<String> = Vec::new();
    let mut missing_routes: Vec<String> = Vec::new();

    if let Some(ref rep) = ssr_report {
        exported_count = rep.exported_count;
        exported_routes = rep.exported_routes.clone();
        if !json_mode {
            for route in &rep.exported_routes {
                println!("    \x1b[32m✔\x1b[0m Prerendered {route}");
            }
            for (skipped, reason) in &rep.skipped_routes {
                println!("    \x1b[33m!\x1b[0m Skipped {skipped} ({reason})");
            }
            for warn in &rep.warnings {
                println!("    \x1b[33m! Warning:\x1b[0m {warn}");
            }
        }
    } else {
        for route in &expected_get_routes {
            let target_file = match resolve_cli_html_target(out_path, route, opts.trailing_slash) {
                Some(p) => p,
                None => continue,
            };

            if target_file.is_file()
                && fs::metadata(&target_file)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false)
            {
                exported_count += 1;
                exported_routes.push(route.clone());
                if !json_mode {
                    println!(
                        "    \x1b[32m✔\x1b[0m Prerendered {} ➜ {}",
                        route,
                        target_file.display()
                    );
                }
                continue;
            }

            match &ssr_status {
                SsrExportStatus::Failed(code) => {
                    missing_routes.push(route.clone());
                    eprintln!(
                        "    \x1b[31m✗\x1b[0m SSR failed to render {route} (exit code: {code:?})"
                    );
                }
                SsrExportStatus::LaunchFailed(msg) => {
                    missing_routes.push(route.clone());
                    eprintln!("    \x1b[31m✗\x1b[0m Could not launch SSR for {route}: {msg}");
                }
                SsrExportStatus::Succeeded => {
                    missing_routes.push(route.clone());
                    eprintln!("    \x1b[31m✗\x1b[0m Route {route} was not produced by SSR engine");
                }
                SsrExportStatus::NotAttempted => {
                    if let Some(parent) = target_file.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let html =
                        build_fallback_html(route, &opts.base_url, subpath.as_deref(), minify);
                    fs::write(&target_file, html)?;
                    exported_count += 1;
                    exported_routes.push(route.clone());
                    if !json_mode {
                        println!(
                            "    \x1b[33m~\x1b[0m Placeholder {} ➜ {} (no SSR binary)",
                            route,
                            target_file.display()
                        );
                    }
                }
            }
        }

        if matches!(ssr_status, SsrExportStatus::NotAttempted)
            && !out_path.join("404.html").is_file()
        {
            let html_404 = build_fallback_404_html(&opts.base_url, subpath.as_deref(), minify);
            fs::write(out_path.join("404.html"), html_404)?;
        }
    }

    if !missing_routes.is_empty() {
        let duration = start_time.elapsed();
        eprintln!("\n\x1b[1;31m✗ Static site export FAILED in {duration:.2?}\x1b[0m");
        eprintln!("  • Missing route(s): {}", missing_routes.join(", "));
        return Err(format!(
            "SSR export failed for {} route(s): {}",
            missing_routes.len(),
            missing_routes.join(", ")
        )
        .into());
    }

    // 6. Sitemap & Robots generation without clobbering custom routes or custom `public/robots.txt`
    let custom_sitemap = ssr_report
        .as_ref()
        .is_some_and(|r| r.custom_sitemap_written);
    let custom_robots = ssr_report.as_ref().is_some_and(|r| r.custom_robots_written);

    if !opts.no_sitemap && !custom_sitemap && !exported_routes.is_empty() {
        let mut sorted = exported_routes.clone();
        sorted.sort();
        sorted.dedup();
        let mut sitemap = Sitemap::new();
        for r in &sorted {
            let full = normalize_canonical_url(&opts.base_url, r);
            let prio = if r == "/" { 1.0 } else { 0.8 };
            sitemap = sitemap.add(SitemapEntry::new(full).changefreq("weekly").priority(prio));
        }
        fs::write(out_path.join("sitemap.xml"), sitemap.to_xml())?;
    }

    if !opts.no_robots && !custom_robots {
        let sitemap_url = format!("{}/sitemap.xml", opts.base_url.trim_end_matches('/'));
        let custom_public_robots = public_dir.join("robots.txt");
        let robots_content = if custom_public_robots.is_file() {
            let existing = fs::read_to_string(&custom_public_robots).unwrap_or_default();
            if existing.to_ascii_lowercase().contains("sitemap:") {
                existing
            } else {
                format!("{}\nSitemap: {sitemap_url}\n", existing.trim_end())
            }
        } else {
            RobotsTxt::new().allow_all().sitemap(sitemap_url).to_txt()
        };
        fs::write(out_path.join("robots.txt"), robots_content)?;
    }

    // 7. PWA Service Worker precache manifest if enabled in package.yavml
    if manifest.pwa.enabled {
        let mut pwa_cfg = PwaConfig::new(
            if manifest.pwa.name.is_empty() {
                &manifest.package.name
            } else {
                &manifest.pwa.name
            },
            if manifest.pwa.short_name.is_empty() {
                &manifest.package.name
            } else {
                &manifest.pwa.short_name
            },
        )
        .colors(&manifest.pwa.theme_color, &manifest.pwa.background_color);
        pwa_cfg.display = manifest.pwa.display.clone();
        pwa_cfg.start_url = manifest.pwa.start_url.clone();

        let mut precache: Vec<String> = exported_routes.iter().take(64).cloned().collect();
        for resolved in merged_manifest.entries().values() {
            precache.push(format!("/{}", resolved.trim_start_matches('/')));
        }
        let precache_refs: Vec<&str> = precache.iter().map(String::as_str).collect();
        let sw_js = generate_service_worker(&pwa_cfg, &precache_refs);
        fs::write(out_path.join("sw.js"), sw_js)?;
    }

    // 8. Collect CSP hashes of exported inline scripts & audit static HTML
    let audit = audit_and_precompress_export(out_path, &exported_routes)?;

    // 9. Target-specific deployment artifacts at `dist/` root ONLY (never inside `dist/public/`)
    emit_hosting_configs(out_path, opts.target, &audit.inline_script_hashes)?;

    // 10. Precompress newly written metadata/config files if applicable
    for extra_file in ["sitemap.xml", "robots.txt", "404.html"] {
        let p = out_path.join(extra_file);
        if p.is_file() {
            let _ = precompress_asset(&p);
        }
    }

    let duration = start_time.elapsed();
    let status_label = match &ssr_status {
        SsrExportStatus::Succeeded => "✔ Static site export completed",
        SsrExportStatus::NotAttempted => "✔ Static site export completed (no SSR build)",
        SsrExportStatus::Failed(_) | SsrExportStatus::LaunchFailed(_) => {
            "✗ Static site export completed with errors"
        }
    };

    let strict_failed =
        opts.strict && (!audit.warnings.is_empty() || !fs_dynamic_routes.is_empty());
    if crate::output::is_json_mode() {
        crate::output::print_json(&serde_json::json!({
            "status": if strict_failed { "failed" } else { "ok" },
            "out_dir": out_path.display().to_string(),
            "base_url": opts.base_url,
            "exported_count": exported_count,
            "exported_routes": exported_routes,
            "assets_processed": merged_manifest.len(),
            "raw_bytes": audit.raw_bytes,
            "gz_bytes": audit.gz_bytes,
            "warnings": audit.warnings,
            "dynamic_routes": fs_dynamic_routes,
            "duration_ms": duration.as_millis() as u64,
        }))?;
        if strict_failed {
            return Err(
                "Strict static export check failed due to audit warnings or dynamic routes".into(),
            );
        }
        return Ok(());
    }

    println!("\n\x1b[1;32m{status_label} in {duration:.2?}\x1b[0m");
    println!("  • Prerendered HTML pages : {exported_count}");
    println!("  • Static assets processed: {}", merged_manifest.len());
    println!(
        "  • Total size (raw / gz)  : {} B / {} B (.gz companions)",
        audit.raw_bytes, audit.gz_bytes
    );
    println!("  • Export directory       : {}", out_path.display());

    if !audit.warnings.is_empty() {
        println!("\n  \x1b[1;33mStatic Integrity Audit:\x1b[0m");
        for w in &audit.warnings {
            println!("    \x1b[33m!\x1b[0m {w}");
        }
    }

    if opts.strict && (!audit.warnings.is_empty() || !fs_dynamic_routes.is_empty()) {
        return Err(
            "Strict static export check failed due to audit warnings or dynamic routes".into(),
        );
    }

    println!(
        "\n  \x1b[1mNext:\x1b[0m run `yav preview --dir {}` to inspect locally before deploy.\n",
        out_path.display()
    );
    Ok(())
}

fn clean_export_dir_safely(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let cwd = std::env::current_dir()?.canonicalize()?;
    let meta = fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "Refusing to --clean symlink export path '{}'",
            dir.display()
        )
        .into());
    }
    let canon = dir.canonicalize()?;
    // Never delete filesystem roots, drive roots, or cwd itself (or ancestors of cwd).
    if canon.parent().is_none() || canon == cwd || cwd.starts_with(&canon) {
        return Err(format!(
            "Refusing to --clean unsafe export path '{}' (resolved: '{}')",
            dir.display(),
            canon.display()
        )
        .into());
    }
    // Never delete well-known project source directories.
    let blocked_names = [
        "src", "crates", "editors", "docs", ".git", "target", "public",
    ];
    if canon.parent() == Some(cwd.as_path()) {
        if let Some(name) = canon.file_name().and_then(|n| n.to_str()) {
            if blocked_names.contains(&name) {
                return Err(format!(
                    "Refusing to --clean protected directory '{}'",
                    dir.display()
                )
                .into());
            }
        }
    }
    // Ensure a relative export path never escapes cwd via `foo/../../bar`.
    if dir.is_relative() && !canon.starts_with(&cwd) {
        return Err(format!(
            "Refusing to --clean relative path '{}' escaping working directory",
            dir.display()
        )
        .into());
    }
    fs::remove_dir_all(&canon)?;
    Ok(())
}

fn resolve_cli_html_target(
    out_path: &Path,
    route: &str,
    mode: ExportTrailingSlash,
) -> Option<PathBuf> {
    if route == "/" || route.is_empty() {
        return Some(out_path.join("index.html"));
    }
    let clean = route.trim_matches('/');
    if clean.is_empty() || clean.contains("..") || clean.contains(':') {
        return None;
    }
    match mode {
        ExportTrailingSlash::Dir => Some(out_path.join(clean).join("index.html")),
        ExportTrailingSlash::File => Some(out_path.join(format!("{clean}.html"))),
    }
}

fn build_fallback_html(route: &str, base_url: &str, subpath: Option<&str>, minify: bool) -> String {
    let clean_title = if route == "/" {
        "Home"
    } else {
        route.trim_start_matches('/')
    };
    let raw_title = format!("{} — Yav Application", clean_title.replace('/', " — "));
    let title = yav_core::escape_html(&raw_title);
    let body = format!(
        r#"<main class="min-h-screen bg-slate-950 text-white flex flex-col items-center justify-center p-8">
  <div class="max-w-xl text-center space-y-4">
    <h1 class="text-3xl font-bold tracking-tight">{}</h1>
    <p class="text-slate-400">This page was generated by yav export without an SSR build. Configure src/main.rs with YAV_EXPORT_DIR support for full prerendering.</p>
    <a href="/" class="inline-block mt-4 px-4 py-2 bg-indigo-600 rounded-lg text-sm font-semibold hover:bg-indigo-500">Back Home</a>
  </div>
</main>"#,
        yav_core::escape_html(clean_title)
    );
    let doc = yav_core::document_shell(&title, "", &body, "");
    let mut enriched = enrich_seo_head_tags(&doc, route, base_url, None);
    if let Some(sub) = subpath {
        enriched = rewrite_subpath_urls(&enriched, sub);
    }
    if minify {
        yav_build::minify_html(&enriched)
    } else {
        enriched
    }
}

fn build_fallback_404_html(base_url: &str, subpath: Option<&str>, minify: bool) -> String {
    let body = r#"<main class="min-h-screen bg-slate-950 text-white flex flex-col items-center justify-center p-8">
  <div class="max-w-md text-center space-y-4">
    <h1 class="text-3xl font-bold tracking-tight">404 — Page Not Found</h1>
    <a href="/" class="inline-block mt-4 px-4 py-2 bg-indigo-600 rounded-lg text-sm font-semibold">Back Home</a>
  </div>
</main>"#;
    let head = r#"<meta name="robots" content="noindex, nofollow" />"#;
    let doc = yav_core::document_shell("404 — Not Found", head, body, "");
    let mut enriched = enrich_seo_head_tags(&doc, "/404", base_url, None);
    if let Some(sub) = subpath {
        enriched = rewrite_subpath_urls(&enriched, sub);
    }
    if minify {
        yav_build::minify_html(&enriched)
    } else {
        enriched
    }
}

struct ExportAuditResult {
    raw_bytes: u64,
    gz_bytes: u64,
    inline_script_hashes: Vec<String>,
    warnings: Vec<String>,
}

fn audit_and_precompress_export(
    out_path: &Path,
    exported_routes: &[String],
) -> Result<ExportAuditResult, Box<dyn std::error::Error>> {
    let mut hashes: BTreeSet<String> = BTreeSet::new();
    let mut warnings = Vec::new();
    let mut raw_bytes = 0u64;
    let mut gz_bytes = 0u64;

    let mut stack = vec![out_path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "gz" {
                gz_bytes += size;
                continue;
            }
            raw_bytes += size;

            if ext == "html" {
                if let Ok(html) = fs::read_to_string(&path) {
                    for h in compute_inline_script_csp_hashes(&html) {
                        hashes.insert(h);
                    }
                    let rel = path.strip_prefix(out_path).unwrap_or(&path);
                    if html.contains("/_yav/image") {
                        warnings.push(format!(
                            "{} references dynamic endpoint `/_yav/image` (not available on pure static hosts)",
                            rel.display()
                        ));
                    }
                    if html.contains("href=\"/health\"")
                        && !exported_routes.iter().any(|r| r == "/health")
                    {
                        warnings.push(format!(
                            "{} links to `/health` which is excluded from static export",
                            rel.display()
                        ));
                    }
                    if html.contains("yav:post")
                        || html.contains("yav:delete")
                        || html.contains("yav:put")
                    {
                        warnings.push(format!(
                            "{} uses server mutation directives (`yav:post`/`put`/`delete`) that require an active API backend",
                            rel.display()
                        ));
                    }
                }
                if let Ok(Some(gz)) = precompress_asset(&path) {
                    gz_bytes += fs::metadata(gz).map(|m| m.len()).unwrap_or(0);
                }
            }
        }
    }

    Ok(ExportAuditResult {
        raw_bytes,
        gz_bytes,
        inline_script_hashes: hashes.into_iter().collect(),
        warnings,
    })
}

fn emit_hosting_configs(
    out_path: &Path,
    target: ExportTarget,
    inline_hashes: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    let script_src = if inline_hashes.is_empty() {
        "'self'".to_string()
    } else {
        format!("'self' {}", inline_hashes.join(" "))
    };
    let csp = format!(
        "default-src 'self'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; script-src {script_src}; style-src 'self' 'unsafe-inline'; font-src 'self' data:; img-src 'self' data: https:; manifest-src 'self'"
    );

    if matches!(
        target,
        ExportTarget::Generic | ExportTarget::Cloudflare | ExportTarget::Netlify
    ) {
        let headers = format!(
            r#"# Static CDN Security & Cache Headers (generated by yav export)
/*
  X-Content-Type-Options: nosniff
  X-Frame-Options: DENY
  Referrer-Policy: strict-origin-when-cross-origin
  Permissions-Policy: camera=(), microphone=(), geolocation=()
  Content-Security-Policy: {csp}

/*.css
  Cache-Control: public, max-age=31536000, immutable
  Content-Type: text/css; charset=utf-8

/public/*.css
  Cache-Control: public, max-age=31536000, immutable
  Content-Type: text/css; charset=utf-8

/*.js
  Cache-Control: public, max-age=31536000, immutable

/public/*.js
  Cache-Control: public, max-age=31536000, immutable

/*.svg
  Cache-Control: public, max-age=31536000, immutable

/public/*.svg
  Cache-Control: public, max-age=31536000, immutable

/*.png
  Cache-Control: public, max-age=31536000, immutable

/public/*.png
  Cache-Control: public, max-age=31536000, immutable

/*.html
  Cache-Control: public, max-age=0, must-revalidate
"#
        );
        fs::write(out_path.join("_headers"), headers)?;

        let redirects = r#"# Static CDN Rewrite Rules
/public/*  /:splat  200
"#;
        fs::write(out_path.join("_redirects"), redirects)?;
    }

    if matches!(target, ExportTarget::Generic | ExportTarget::GithubPages) {
        fs::write(out_path.join(".nojekyll"), "")?;
    }

    if target == ExportTarget::Vercel {
        let vercel = serde_json::json!({
            "cleanUrls": true,
            "trailingSlash": false,
            "headers": [
                {
                    "source": "/(.*)",
                    "headers": [
                        { "key": "X-Content-Type-Options", "value": "nosniff" },
                        { "key": "X-Frame-Options", "value": "DENY" },
                        { "key": "Referrer-Policy", "value": "strict-origin-when-cross-origin" },
                        { "key": "Content-Security-Policy", "value": csp }
                    ]
                },
                {
                    "source": "/public/(.*)",
                    "headers": [
                        { "key": "Cache-Control", "value": "public, max-age=31536000, immutable" }
                    ]
                }
            ]
        });
        fs::write(
            out_path.join("vercel.json"),
            serde_json::to_string_pretty(&vercel)?,
        )?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_export_cmd_run_seo_headers_and_targets() {
        let temp_dir = std::env::temp_dir().join(format!("yav_export_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);

        let opts = ExportCliOptions {
            output: Some(temp_dir.to_string_lossy().into_owned()),
            base_url: "https://example.com/subsite".to_string(),
            clean: true,
            target: ExportTarget::Generic,
            ..Default::default()
        };
        let res = run_with_options(&opts).await;
        assert!(res.is_ok(), "export failed: {:?}", res.err());

        assert!(temp_dir.join("index.html").is_file());
        assert!(temp_dir.join("404.html").is_file());
        assert!(temp_dir.join("index.html.gz").is_file());
        assert!(temp_dir.join("sitemap.xml").is_file());
        assert!(temp_dir.join("robots.txt").is_file());
        assert!(temp_dir.join("_headers").is_file());
        assert!(temp_dir.join("_redirects").is_file());
        assert!(temp_dir.join(".nojekyll").is_file());
        assert!(!temp_dir.join("public/_headers").exists());
        assert!(!temp_dir.join("public/_redirects").exists());

        let index = fs::read_to_string(temp_dir.join("index.html")).unwrap();
        assert!(index.contains(r#"<link rel="canonical" href="https://example.com/subsite/" />"#));
        assert!(index.contains(r#"href="/subsite/"#));

        let headers = fs::read_to_string(temp_dir.join("_headers")).unwrap();
        assert!(headers.contains("Content-Security-Policy:"));

        let sitemap = fs::read_to_string(temp_dir.join("sitemap.xml")).unwrap();
        assert!(sitemap.contains("https://example.com/subsite/"));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn test_export_cmd_vercel_and_file_mode() {
        let temp_dir =
            std::env::temp_dir().join(format!("yav_export_vercel_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);

        let opts = ExportCliOptions {
            output: Some(temp_dir.to_string_lossy().into_owned()),
            base_url: "https://acme.vercel.app".to_string(),
            target: ExportTarget::Vercel,
            trailing_slash: ExportTrailingSlash::File,
            ..Default::default()
        };
        run_with_options(&opts).await.unwrap();
        assert!(temp_dir.join("vercel.json").is_file());
        assert!(!temp_dir.join("_headers").exists());

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
