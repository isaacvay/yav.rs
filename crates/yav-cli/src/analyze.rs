//! Project analysis and performance audit command (`yav analyze`).
//!
//! Inspects routes, components, CSS bundle size, static assets, binary footprint,
//! caching, SEO, and PWA readiness, printing a comprehensive report.

use clap::Args;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use yav_build::manifest::PackageYav;

/// Command-line flags for `yav analyze`.
#[derive(Args, Debug, Clone, Default)]
pub struct AnalyzeArgs {
    /// Inspect compiled target artifacts and per-crate bundle breakdown
    #[arg(long)]
    pub bundle: bool,

    /// Display dependency tree summary, duplicate versions, and unvetted source warnings
    #[arg(long)]
    pub deps: bool,

    /// Generate a CycloneDX 1.5 Software Bill of Materials (`sbom.cdx.json`) from `Cargo.lock`
    #[arg(long)]
    pub sbom: bool,

    /// Destination path for `--sbom` output (default: `sbom.cdx.json`)
    #[arg(short, long)]
    pub output: Option<String>,
}

/// Formats a byte count into human-readable string (B, KB, MB).
pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Information gathered during analysis.
#[derive(Debug, Default, serde::Serialize)]
pub struct AnalysisReport {
    pub package_name: String,
    pub package_version: String,
    pub route_count: usize,
    pub dynamic_route_count: usize,
    pub component_count: usize,
    pub css_size_bytes: Option<u64>,
    pub total_asset_count: usize,
    pub total_asset_size_bytes: u64,
    pub large_unoptimized_images: Vec<(String, u64)>,
    pub binary_size_bytes: Option<u64>,
    pub has_sitemap: bool,
    pub has_robots: bool,
    pub has_favicon: bool,
    pub has_manifest: bool,
    pub has_service_worker: bool,
    pub motion_enabled: bool,
    pub etag_enabled: bool,
}

/// Recursively scans a directory collecting files and calculating sizes.
fn scan_dir_files(dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut files = Vec::new();
    if !dir.exists() || !dir.is_dir() {
        return files;
    }

    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                files.extend(scan_dir_files(&path));
            } else if path.is_file() {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                files.push((path, size));
            }
        }
    }
    files
}

/// Analyzes the project at the given root directory.
pub fn analyze_project(root: &Path) -> Result<AnalysisReport, Box<dyn std::error::Error>> {
    let mut report = AnalysisReport::default();

    // 1. Manifest
    let (public_rel, css_output_rel) = if let Ok(manifest) = PackageYav::discover_in(root) {
        report.package_name = manifest.package.name;
        report.package_version = manifest.package.version;
        report.motion_enabled = manifest.motion.enabled;
        let pub_dir = manifest.build.public_dir;
        let tw_out = manifest.tailwind.output;
        // Detect honest ETag / middleware usage in main.rs if present
        report.etag_enabled = fs::read_to_string(root.join("src/main.rs"))
            .map(|s| s.contains("YavApp") || s.contains("ETag") || s.contains("etag"))
            .unwrap_or(false);
        (pub_dir, tw_out)
    } else {
        report.package_name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("app")
            .to_string();
        report.package_version = "0.1.0".to_string();
        report.motion_enabled = true;
        report.etag_enabled = fs::read_to_string(root.join("src/main.rs"))
            .map(|s| s.contains("YavApp") || s.contains("ETag") || s.contains("etag"))
            .unwrap_or(false);
        ("public".to_string(), "public/styles.css".to_string())
    };

    // 2. Routes
    let routes_dir = root.join("src/routes");
    let route_files = scan_dir_files(&routes_dir);
    for (path, _) in &route_files {
        let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if filename.ends_with(".rs") || filename.ends_with(".yav") || filename.ends_with(".rsx") {
            report.route_count += 1;
            if filename.contains('[') || filename.contains(':') || filename.contains('{') {
                report.dynamic_route_count += 1;
            }
        }
    }

    // 3. Components
    let components_dir = root.join("src/components");
    let component_files = scan_dir_files(&components_dir);
    for (path, _) in &component_files {
        let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if (filename.ends_with(".rs") || filename.ends_with(".yav")) && filename != "mod.rs" {
            report.component_count += 1;
        }
    }

    // 4. CSS
    let css_file = root.join(&css_output_rel);
    if css_file.exists() {
        report.css_size_bytes = fs::metadata(&css_file).map(|m| m.len()).ok();
    }

    // 5. Assets in configured public_dir (default public/)
    let public_dir = root.join(&public_rel);
    let asset_files = scan_dir_files(&public_dir);
    report.total_asset_count = asset_files.len();
    for (path, size) in &asset_files {
        report.total_asset_size_bytes += size;
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();

        // Check for large unoptimized PNG or JPG (> 250 KB)
        if (filename.ends_with(".png") || filename.ends_with(".jpg") || filename.ends_with(".jpeg"))
            && *size > 250 * 1024
        {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .to_string();
            report.large_unoptimized_images.push((rel, *size));
        }

        if filename == "sitemap.xml" {
            report.has_sitemap = true;
        }
        if filename == "robots.txt" {
            report.has_robots = true;
        }
        if filename == "favicon.ico" || filename == "favicon.svg" || filename == "favicon-flat.svg"
        {
            report.has_favicon = true;
        }
        if filename == "manifest.json" || filename == "manifest.webmanifest" {
            report.has_manifest = true;
        }
        if filename == "sw.js" {
            report.has_service_worker = true;
        }
    }

    // 6. Binary size (respects CARGO_TARGET_DIR)
    let target_root = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("target"));
    let target_release = target_root
        .join("release")
        .join(format!("{}.exe", report.package_name));
    let target_release_unix = target_root.join("release").join(&report.package_name);
    let target_debug = target_root
        .join("debug")
        .join(format!("{}.exe", report.package_name));
    let target_debug_unix = target_root.join("debug").join(&report.package_name);

    if target_release.exists() {
        report.binary_size_bytes = fs::metadata(&target_release).map(|m| m.len()).ok();
    } else if target_release_unix.exists() {
        report.binary_size_bytes = fs::metadata(&target_release_unix).map(|m| m.len()).ok();
    } else if target_debug.exists() {
        report.binary_size_bytes = fs::metadata(&target_debug).map(|m| m.len()).ok();
    } else if target_debug_unix.exists() {
        report.binary_size_bytes = fs::metadata(&target_debug_unix).map(|m| m.len()).ok();
    }

    Ok(report)
}

/// Runs the `yav analyze` command with parsed [`AnalyzeArgs`].
pub fn run_with_args(args: &AnalyzeArgs) -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(".");
    let report = analyze_project(&root)?;

    if crate::output::is_json_mode() {
        let sbom_path = if args.sbom {
            let out_path = args.output.as_deref().unwrap_or("sbom.cdx.json");
            generate_sbom(&root, Path::new(out_path))?;
            Some(out_path.to_string())
        } else {
            None
        };
        return crate::output::print_json(&serde_json::json!({
            "report": report,
            "sbom_path": sbom_path,
        }));
    }

    println!();
    println!("  \x1b[1;36mYav Project Analysis & Performance Audit\x1b[0m");
    println!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
    println!(
        "  ● Project:      \x1b[1m{}\x1b[0m (v{})",
        report.package_name, report.package_version
    );
    println!(
        "  ● Routes:       {} ({} dynamic)",
        report.route_count, report.dynamic_route_count
    );
    println!(
        "  ● Components:   {} custom components",
        report.component_count
    );

    // CSS analysis
    if let Some(css) = report.css_size_bytes {
        let status = if css < 50 * 1024 {
            "\x1b[32m✔ Excellent (< 50 KB)\x1b[0m"
        } else if css < 150 * 1024 {
            "\x1b[33m✔ Good (< 150 KB)\x1b[0m"
        } else {
            "\x1b[31m! Large (> 150 KB, consider purging)\x1b[0m"
        };
        println!("  ● CSS Bundle:   {} - {}", format_size(css), status);
    } else {
        println!(
            "  ● CSS Bundle:   \x1b[33mNot yet generated (run `yav build` or `yav dev`)\x1b[0m"
        );
    }

    // Static assets
    println!(
        "  ● Assets:       {} files ({})",
        report.total_asset_count,
        format_size(report.total_asset_size_bytes)
    );

    // Binary
    if let Some(bin) = report.binary_size_bytes {
        println!("  ● Binary Size:  {}", format_size(bin));
    }

    println!();
    println!("  \x1b[1;34mReadiness & Best Practices Scorecard\x1b[0m");
    println!("────────────────────────────────────────────────────────────");

    print_check(
        "Motion Engine (yav-motion)",
        report.motion_enabled,
        "Enabled in package.yavml (WAAPI hardware-accelerated)",
    );
    print_check(
        "HTTP ETag Caching",
        report.etag_enabled,
        "304 Not Modified conditional responses active",
    );
    print_check(
        "Favicon (`public/favicon.ico`)",
        report.has_favicon,
        "Provides browser tab branding",
    );
    print_check(
        "SEO Sitemap (`public/sitemap.xml`)",
        report.has_sitemap,
        "Run `yav sitemap` to generate",
    );
    print_check(
        "Robots Directive (`public/robots.txt`)",
        report.has_robots,
        "Run `yav sitemap` to generate",
    );
    print_check(
        "PWA Web Manifest (`public/manifest.json`)",
        report.has_manifest,
        "Run `yav pwa` to scaffold",
    );
    print_check(
        "PWA Service Worker (`public/sw.js`)",
        report.has_service_worker,
        "Run `yav pwa` to scaffold",
    );

    // Warnings / Recommendations
    if !report.large_unoptimized_images.is_empty() {
        println!();
        println!("⚠️  \x1b[1;33mAsset Optimization Recommendations:\x1b[0m");
        for (img, size) in &report.large_unoptimized_images {
            println!(
                "   - {} ({}) -> Consider converting to .webp or .avif",
                img,
                format_size(*size)
            );
        }
    }

    println!();
    if args.bundle {
        print_bundle_breakdown(&root);
    }
    if args.deps {
        print_deps_review(&root);
    }
    if args.sbom {
        let out_path = args.output.as_deref().unwrap_or("sbom.cdx.json");
        generate_sbom(&root, Path::new(out_path))?;
    }

    println!(
        "✨ \x1b[32mAudit complete! Your Yav application is running with native SSR speed.\x1b[0m"
    );
    println!();

    Ok(())
}

/// A parsed dependency package from `Cargo.lock`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedPackage {
    pub name: String,
    pub version: String,
    pub source: Option<String>,
    pub checksum: Option<String>,
}

/// Parse `Cargo.lock` into locked package entries.
pub fn parse_cargo_lock(root: &Path) -> Vec<LockedPackage> {
    let lock_path = root.join("Cargo.lock");
    let Ok(raw) = fs::read_to_string(lock_path) else {
        return Vec::new();
    };
    let Ok(val) = toml::from_str::<toml::Value>(&raw) else {
        return Vec::new();
    };
    let Some(pkgs) = val.get("package").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    pkgs.iter()
        .filter_map(|p| {
            let name = p.get("name")?.as_str()?.to_string();
            let version = p.get("version")?.as_str()?.to_string();
            let source = p
                .get("source")
                .and_then(|s| s.as_str())
                .map(ToString::to_string);
            let checksum = p
                .get("checksum")
                .and_then(|s| s.as_str())
                .map(ToString::to_string);
            Some(LockedPackage {
                name,
                version,
                source,
                checksum,
            })
        })
        .collect()
}

/// Inspect `target/release/deps` or `target/debug/deps` to show largest compiled `.rlib`/`.rmeta` crates.
fn print_bundle_breakdown(root: &Path) {
    println!("  \x1b[1;34mCrate Bundle Footprint Breakdown\x1b[0m");
    println!("────────────────────────────────────────────────────────────");
    let target_root = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("target"));
    let deps_dir = if target_root.join("release/deps").is_dir() {
        target_root.join("release/deps")
    } else {
        target_root.join("debug/deps")
    };

    let mut by_crate: BTreeMap<String, u64> = BTreeMap::new();
    for (path, size) in scan_dir_files(&deps_dir) {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if matches!(ext, "rlib" | "dll" | "so" | "dylib") {
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let crate_name = extract_crate_name_from_artifact_stem(stem);
            *by_crate.entry(crate_name).or_insert(0) += size;
        }
    }

    if by_crate.is_empty() {
        println!("  \x1b[90mNo compiled .rlib artifacts found in target/. Run `cargo build` first.\x1b[0m\n");
        return;
    }

    let mut sorted: Vec<(String, u64)> = by_crate.into_iter().collect();
    sorted.sort_by_key(|a| std::cmp::Reverse(a.1));
    let total: u64 = sorted.iter().map(|(_, s)| *s).sum();

    for (name, size) in sorted.iter().take(15) {
        let pct = if total > 0 {
            (*size as f64 / total as f64) * 100.0
        } else {
            0.0
        };
        println!("  • {:<26} {:>10}  ({pct:>4.1}%)", name, format_size(*size));
    }
    println!(
        "  Total archived crates: {} ({})\n",
        sorted.len(),
        format_size(total)
    );
}

/// Inspect `Cargo.lock` for dependency count, duplicate crate versions, and unvetted git/path sources.
fn print_deps_review(root: &Path) {
    println!("  \x1b[1;34mDependency Tree & Security Review\x1b[0m");
    println!("────────────────────────────────────────────────────────────");
    let pkgs = parse_cargo_lock(root);
    if pkgs.is_empty() {
        println!("  \x1b[90mNo Cargo.lock found in current workspace.\x1b[0m\n");
        return;
    }

    let mut versions_by_name: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut non_registry = Vec::new();
    for p in &pkgs {
        versions_by_name
            .entry(p.name.as_str())
            .or_default()
            .push(p.version.as_str());
        if let Some(ref src) = p.source {
            if !src.starts_with("registry+") {
                non_registry.push((&p.name, &p.version, src.as_str()));
            }
        }
    }

    let duplicates: Vec<(&&str, &Vec<&str>)> = versions_by_name
        .iter()
        .filter(|(_, vs)| vs.len() > 1)
        .collect();

    println!("  ● Total locked packages:  {}", pkgs.len());
    println!("  ● Duplicate versions:     {}", duplicates.len());
    println!("  ● Non-registry sources:   {}", non_registry.len());

    for (name, vs) in duplicates.iter().take(10) {
        println!("    \x1b[33m!\x1b[0m {name}: {}", vs.join(", "));
    }
    for (name, ver, src) in &non_registry {
        println!("    \x1b[33m⚠\x1b[0m {name} v{ver} from non-crates.io source: {src}");
    }
    println!();
}

/// Generate a CycloneDX 1.5 JSON SBOM file from `Cargo.lock`.
pub fn generate_sbom(root: &Path, out_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let pkgs = parse_cargo_lock(root);
    let components: Vec<serde_json::Value> = pkgs
        .iter()
        .map(|p| {
            let mut obj = serde_json::json!({
                "type": "library",
                "name": p.name,
                "version": p.version,
                "purl": format!("pkg:cargo/{}@{}", p.name, p.version),
            });
            if let Some(ref hash) = p.checksum {
                obj["hashes"] = serde_json::json!([
                    { "alg": "SHA-256", "content": hash }
                ]);
            }
            obj
        })
        .collect();

    let sbom = serde_json::json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "tools": [{ "name": "yav-cli", "version": env!("CARGO_PKG_VERSION") }]
        },
        "components": components,
    });

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(out_path, serde_json::to_string_pretty(&sbom)?)?;
    println!(
        "  \x1b[32m✔ Generated CycloneDX 1.5 SBOM:\x1b[0m {} ({} components)\n",
        out_path.display(),
        pkgs.len()
    );
    Ok(())
}

/// Extracts the crate name from a Cargo artifact stem (e.g. `libyav_core-a1b2c3d4e5f60718` -> `yav_core`).
pub fn extract_crate_name_from_artifact_stem(stem: &str) -> String {
    let without_lib = stem.strip_prefix("lib").unwrap_or(stem);
    if let Some((prefix, hash)) = without_lib.rsplit_once('-') {
        if hash.len() >= 8 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return prefix.to_string();
        }
    }
    without_lib.to_string()
}

fn print_check(name: &str, passed: bool, hint: &str) {
    if passed {
        println!("  \x1b[32m✔\x1b[0m {:<32} \x1b[90m{}\x1b[0m", name, hint);
    } else {
        println!("  \x1b[33m○\x1b[0m {:<32} \x1b[33m{}\x1b[0m", name, hint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cargo_lock_and_sbom_generation() {
        let tmp = std::env::temp_dir().join(format!("yav_test_sbom_{}", std::process::id()));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(
            tmp.join("Cargo.lock"),
            r#"
[[package]]
name = "yav-core"
version = "0.2.0"

[[package]]
name = "serde"
version = "1.0.200"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "abcdef123456"
"#,
        )
        .unwrap();

        let pkgs = parse_cargo_lock(&tmp);
        assert_eq!(pkgs.len(), 2);
        let sbom_path = tmp.join("sbom.cdx.json");
        generate_sbom(&tmp, &sbom_path).unwrap();
        let sbom_raw = fs::read_to_string(&sbom_path).unwrap();
        assert!(sbom_raw.contains("\"bomFormat\": \"CycloneDX\""));
        assert!(sbom_raw.contains("pkg:cargo/serde@1.0.200"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_extract_crate_name_preserves_hyphenated_crates() {
        assert_eq!(
            extract_crate_name_from_artifact_stem("libyav_core-a1b2c3d4e5f60718"),
            "yav_core"
        );
        assert_eq!(
            extract_crate_name_from_artifact_stem("libserde-json-0123456789abcdef"),
            "serde-json"
        );
    }
}
