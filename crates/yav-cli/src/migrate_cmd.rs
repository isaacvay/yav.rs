//! Project migration analyzer and scaffolding assistant (`yav migrate`).
//!
//! Scans an existing Next.js, Leptos, or Actix-web codebase and produces
//! a concrete route/component migration report alongside a starter `package.yavml`.

use clap::{Args, ValueEnum};
use std::fs;
use std::path::{Path, PathBuf};

/// Supported source frameworks for `yav migrate`.
#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFramework {
    Nextjs,
    Leptos,
    Actix,
    Auto,
}

#[derive(Args, Debug, Clone)]
pub struct MigrateArgs {
    /// Optional positional source framework (`nextjs`, `leptos`, `actix`, or `auto`)
    #[arg(value_enum)]
    pub source: Option<SourceFramework>,

    /// Source framework (`nextjs`, `leptos`, `actix`, or `auto`)
    #[arg(long, value_enum, default_value_t = SourceFramework::Auto)]
    pub from: SourceFramework,

    /// Path to the existing project directory to analyze (defaults to `.`)
    #[arg(short, long, default_value = ".")]
    pub path: PathBuf,

    /// Write starter `package.yavml` and `src/routes/` stubs without overwriting existing files
    #[arg(long)]
    pub apply: bool,
}

#[derive(Debug, Clone)]
pub struct MigrationReport {
    pub detected: SourceFramework,
    pub routes_found: Vec<(String, String)>,
    pub recommendations: Vec<String>,
}

/// Detect the source framework in `root`.
pub fn detect_framework(root: &Path) -> SourceFramework {
    if root.join("next.config.js").exists()
        || root.join("next.config.mjs").exists()
        || root.join("next.config.ts").exists()
        || root.join("package.json").exists()
    {
        return SourceFramework::Nextjs;
    }
    if let Ok(cargo) = fs::read_to_string(root.join("Cargo.toml")) {
        if cargo.contains("leptos") {
            return SourceFramework::Leptos;
        }
        if cargo.contains("actix-web") {
            return SourceFramework::Actix;
        }
    }
    SourceFramework::Auto
}

/// Scan a directory for source files and extract candidate routes/handlers.
pub fn analyze_migration(root: &Path, requested: SourceFramework) -> MigrationReport {
    let detected = if requested == SourceFramework::Auto {
        detect_framework(root)
    } else {
        requested
    };

    let mut routes_found = Vec::new();
    let mut recommendations = Vec::new();

    match detected {
        SourceFramework::Nextjs => {
            for base in ["app", "src/app", "pages", "src/pages"] {
                let dir = root.join(base);
                if dir.is_dir() {
                    scan_next_routes(&dir, &dir, &mut routes_found);
                }
            }
            recommendations.push(
                "Map `page.tsx`/`page.jsx` files into `src/routes/*.rs` returning `Node`.".into(),
            );
            recommendations
                .push("Convert `'use server'` actions to Yav `#[server]` functions.".into());
            recommendations.push(
                "Replace Next `<Image>` / `<Link>` with `yav_ui::Image` & `<a yav:boost>`. ".into(),
            );
        }
        SourceFramework::Leptos => {
            scan_rust_markers(&root.join("src"), "#[component]", &mut routes_found);
            recommendations.push("Convert `view! { ... }` macros to `rsx! { ... }`.".into());
            recommendations
                .push("Replace `leptos::server` with `yav::server` typed RPC actions.".into());
            recommendations
                .push("Use `create_signal` / `yav:state` for SSR-hydrated reactivity.".into());
        }
        SourceFramework::Actix => {
            scan_rust_markers(&root.join("src"), "#[get(", &mut routes_found);
            scan_rust_markers(&root.join("src"), "#[post(", &mut routes_found);
            recommendations.push(
                "Replace `actix_web::HttpServer` with `YavApp::new().get(...).serve()`.".into(),
            );
            recommendations.push(
                "Replace `HttpResponse::Ok().body(...)` with `html_response` / `json_response`."
                    .into(),
            );
            recommendations.push("Migrate extractors (`web::Data`, `web::Json`) to `YavApp::state` and Axum extractors.".into());
        }
        SourceFramework::Auto => {
            recommendations.push("Could not auto-detect Next.js, Leptos, or Actix-web; pass `--from nextjs|leptos|actix`.".into());
        }
    }

    MigrationReport {
        detected,
        routes_found,
        recommendations,
    }
}

fn scan_next_routes(base: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            scan_next_routes(base, &p, out);
        } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if matches!(
                name,
                "page.tsx" | "page.jsx" | "page.ts" | "page.js" | "route.ts" | "route.js"
            ) || (p.extension().is_some_and(|e| e == "tsx" || e == "jsx")
                && base.ends_with("pages"))
            {
                let rel = p
                    .strip_prefix(base)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                let cleaned = rel
                    .trim_end_matches(name)
                    .trim_end_matches('/')
                    .split('/')
                    .filter(|seg| !seg.is_empty() && !(seg.starts_with('(') && seg.ends_with(')')))
                    .collect::<Vec<_>>()
                    .join("/");
                let route = if cleaned.is_empty() {
                    "/".to_string()
                } else {
                    format!("/{cleaned}")
                };
                out.push((route, rel));
            }
        }
    }
}

fn scan_rust_markers(dir: &Path, marker: &str, out: &mut Vec<(String, String)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            scan_rust_markers(&p, marker, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            if let Ok(content) = fs::read_to_string(&p) {
                let count = content.matches(marker).count();
                if count > 0 {
                    out.push((
                        format!("{count}x {marker}"),
                        p.to_string_lossy().replace('\\', "/"),
                    ));
                }
            }
        }
    }
}

fn route_to_yav_rel_path(route: &str) -> String {
    let trimmed = route.trim_matches('/');
    if trimmed.is_empty() {
        "page.rs".to_string()
    } else {
        format!("{trimmed}.rs")
    }
}

/// Execute `yav migrate`.
pub fn run(args: &MigrateArgs) -> Result<(), Box<dyn std::error::Error>> {
    let root = &args.path;
    let requested = args.source.unwrap_or(args.from);
    let report = analyze_migration(root, requested);

    println!("\n  \x1b[1;36myav migrate\x1b[0m \x1b[90m— Framework Migration Analyzer\x1b[0m\n");
    println!(
        "  ● Detected framework: \x1b[1;33m{:?}\x1b[0m",
        report.detected
    );
    println!("  ● Candidates found:   {}\n", report.routes_found.len());

    for (route, file) in &report.routes_found {
        println!("    • {route:<28} ← {file}");
    }
    if !report.recommendations.is_empty() {
        println!("\n  \x1b[1;34mMigration Plan:\x1b[0m");
        for rec in &report.recommendations {
            println!("    → {rec}");
        }
    }

    if args.apply {
        let out_root = Path::new(".");
        let yavml = out_root.join("package.yavml");
        if !yavml.exists() {
            fs::write(
                &yavml,
                "[package]\nname = \"migrated-yav-app\"\nversion = \"0.1.0\"\n\n[server]\nhost = \"127.0.0.1\"\nport = 3000\n",
            )?;
            println!("\n  \x1b[32m✔ Created package.yavml\x1b[0m");
        }
        let routes_base = out_root.join("src").join("routes");
        fs::create_dir_all(&routes_base)?;
        if report.detected == SourceFramework::Nextjs && !report.routes_found.is_empty() {
            for (route, src_rel) in &report.routes_found {
                let rel_file = route_to_yav_rel_path(route);
                let target = routes_base.join(&rel_file);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                if !target.exists() {
                    fs::write(
                        &target,
                        format!(
                            "// Migrated route from Next.js `{src_rel}`\nuse yav::prelude::*;\n\npub async fn get() -> HtmlPage {{\n    HtmlPage::new(rsx! {{ <main><h1>\"{route}\"</h1></main> }})\n        .title(\"{route}\")\n}}\n"
                        ),
                    )?;
                    println!("  \x1b[32m✔ Created src/routes/{rel_file}\x1b[0m");
                }
            }
        } else {
            let stub = routes_base.join("page.rs");
            if !stub.exists() {
                fs::write(
                    &stub,
                    "use yav::prelude::*;\n\npub fn page() -> Node {\n    rsx! { <main><h1>\"Migrated to Yav.rs\"</h1></main> }\n}\n",
                )?;
                println!("  \x1b[32m✔ Created starter src/routes/page.rs\x1b[0m");
            }
        }
    }

    println!();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_migration_detect_nextjs_and_actix() {
        let tmp = std::env::temp_dir().join(format!("yav_test_mig_{}", std::process::id()));
        let next_app = tmp.join("next_proj");
        fs::create_dir_all(next_app.join("app/blog")).unwrap();
        fs::write(next_app.join("next.config.mjs"), "export default {}").unwrap();
        fs::write(
            next_app.join("app/page.tsx"),
            "export default function Page(){}",
        )
        .unwrap();
        fs::write(
            next_app.join("app/blog/page.tsx"),
            "export default function Blog(){}",
        )
        .unwrap();

        let rep = analyze_migration(&next_app, SourceFramework::Auto);
        assert_eq!(rep.detected, SourceFramework::Nextjs);
        assert_eq!(rep.routes_found.len(), 2);

        let actix_app = tmp.join("actix_proj");
        fs::create_dir_all(actix_app.join("src")).unwrap();
        fs::write(
            actix_app.join("Cargo.toml"),
            "[dependencies]\nactix-web = \"4\"\n",
        )
        .unwrap();
        fs::write(
            actix_app.join("src/main.rs"),
            "#[get(\"/\")] async fn idx() -> &'static str { \"ok\" }",
        )
        .unwrap();
        let rep2 = analyze_migration(&actix_app, SourceFramework::Auto);
        assert_eq!(rep2.detected, SourceFramework::Actix);
        assert_eq!(rep2.routes_found.len(), 1);

        let _ = fs::remove_dir_all(&tmp);
    }
}
