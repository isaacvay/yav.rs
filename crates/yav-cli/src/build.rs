//! Production build runner (`yav build`).
//!
//! Orchestrates release compilation, minified Tailwind CSS generation,
//! asset fingerprinting, and manifest generation via `yav_build::BuildPipeline`.
//! Supports `--edge` mode for Cloudflare Workers / Deno Deploy / Vercel Edge
//! and `--size-opt` for LTO + strip + optional UPX binary size optimization.

use clap::Args;
use yav_build::{scan_used_icons, BuildOptions, BuildPipeline};

/// Command-line flags for `yav build`.
#[derive(Args, Debug, Clone, Default)]
pub struct BuildArgs {
    /// Compile for an edge runtime (`cloudflare`, `deno`, `vercel`, `generic`)
    #[arg(long, value_name = "TARGET", num_args = 0..=1, default_missing_value = "generic")]
    pub edge: Option<String>,

    /// Enable aggressive binary size optimization (LTO, opt-level="z", strip, optional UPX)
    #[arg(long)]
    pub size_opt: bool,

    /// Scan `src/` for used icon names and emit `YAV_ICON_ALLOWLIST` for tree-shaking
    #[arg(long)]
    pub tree_shake_icons: bool,
}

/// Edge runtime target for `yav build --edge`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeTarget {
    CloudflareWorkers,
    DenoDeploy,
    VercelEdge,
    Generic,
}

impl EdgeTarget {
    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "cloudflare" | "cf" | "workers" => Self::CloudflareWorkers,
            "deno" | "deno-deploy" => Self::DenoDeploy,
            "vercel" | "vercel-edge" => Self::VercelEdge,
            _ => Self::Generic,
        }
    }
}

impl std::fmt::Display for EdgeTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CloudflareWorkers => write!(f, "Cloudflare Workers"),
            Self::DenoDeploy => write!(f, "Deno Deploy"),
            Self::VercelEdge => write!(f, "Vercel Edge"),
            Self::Generic => write!(f, "Generic Edge"),
        }
    }
}

/// Executes the `yav build` command with parsed [`BuildArgs`].
pub async fn run(args: &BuildArgs) -> Result<(), Box<dyn std::error::Error>> {
    let edge = args.edge.as_deref().map(EdgeTarget::parse);
    run_with_options(edge, args.size_opt, args.tree_shake_icons).await
}

/// Executes `yav build` with explicit options.
pub async fn run_with_options(
    edge: Option<EdgeTarget>,
    size_opt: bool,
    tree_shake_icons: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let mode = if edge.is_some() {
        "Edge Build"
    } else if size_opt {
        "Size-Optimized Production Build"
    } else {
        "Production Build"
    };
    println!("\n  \x1b[1;36myav build\x1b[0m \x1b[90m— {mode}\x1b[0m\n");

    let pipeline = match BuildPipeline::from_root(".") {
        Ok(p) => p,
        Err(e) => {
            eprintln!("\x1b[1;31m✖ Build failed: invalid package.yavml:\x1b[0m\n  {e}\n");
            return Err(e.into());
        }
    };
    let config = pipeline.config();

    println!(
        "  ● Project: \x1b[1m{}\x1b[0m v{}",
        config.project.name, config.project.version
    );

    if let Some(ref target) = edge {
        println!("  ● Edge target: \x1b[1;33m{target}\x1b[0m");
    }
    if size_opt {
        println!("  ● Size optimization: \x1b[32mon\x1b[0m (LTO=fat, opt-level=z, strip=symbols)");
    }
    if tree_shake_icons {
        let icons = scan_used_icons(std::path::Path::new("src"));
        println!(
            "  ● Icon tree-shaking: \x1b[32m{} icon(s) allowlisted\x1b[0m",
            icons.len()
        );
    }
    println!("  Compiling release target and optimizing assets...\n");

    let opts = BuildOptions {
        size_opt,
        tree_shake_icons,
        target_triple: edge.map(|_| "wasm32-unknown-unknown".to_string()),
    };

    let summary = pipeline.run_prod_build_with_options(&opts).await?;

    if size_opt {
        let bin_name = &config.project.name;
        let exe_path = std::path::Path::new("target/release").join(if cfg!(windows) {
            format!("{bin_name}.exe")
        } else {
            bin_name.clone()
        });
        if exe_path.is_file() {
            let upx = tokio::process::Command::new("upx")
                .args(["--best", "--lzma"])
                .arg(&exe_path)
                .status()
                .await;
            if let Ok(st) = upx {
                if st.success() {
                    println!("  • UPX compression applied to {}", exe_path.display());
                }
            }
        }
    }

    // Edge-specific post-processing: generate real deployment configs & entry shims in out_dir
    if let Some(ref target) = edge {
        println!("  • Edge adapter: {target}");
        let out_root = std::path::Path::new(&config.build.out_dir);
        let generated_files = emit_edge_artifacts(*target, out_root, &config.project.name)?;
        for path in &generated_files {
            println!("  • Generated edge artifact: {}", path.display());
        }
    }

    println!(
        "\n\x1b[1;32m✔ Build finished successfully in {:.2?}\x1b[0m",
        summary.duration
    );
    println!(
        "  • Tailwind CSS minified: {}",
        if summary.tailwind_built {
            "\x1b[32m✔ Yes\x1b[0m"
        } else {
            "\x1b[90m— Skipped/Disabled\x1b[0m"
        }
    );
    println!("  • Static assets processed: {}", summary.assets_copied);
    if let Some(ref manifest) = summary.manifest_path {
        println!("  • Asset manifest written to: {}", manifest.display());
    }
    println!("  • Output directory: {}", config.build.out_dir);
    println!("\n\x1b[1;32m✔ {} ready for deployment\x1b[0m", mode);

    Ok(())
}

/// Generate concrete edge runtime configuration & entrypoint artifacts inside `out_dir`.
pub fn emit_edge_artifacts(
    target: EdgeTarget,
    out_dir: &std::path::Path,
    project_name: &str,
) -> Result<Vec<std::path::PathBuf>, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;
    let safe_name: String = project_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let mut created = Vec::new();

    match target {
        EdgeTarget::CloudflareWorkers => {
            let wrangler = out_dir.join("wrangler.toml");
            std::fs::write(
                &wrangler,
                format!(
                    "name = \"{safe_name}\"\nmain = \"worker.mjs\"\ncompatibility_date = \"2025-01-01\"\n\n[assets]\ndirectory = \"./assets\"\n"
                ),
            )?;
            let worker = out_dir.join("worker.mjs");
            std::fs::write(
                &worker,
                "export default {\n  async fetch(request, env) {\n    if (env.ORIGIN_URL) {\n      const url = new URL(request.url);\n      const target = new URL(url.pathname + url.search, env.ORIGIN_URL);\n      return fetch(target.toString(), request);\n    }\n    return env.ASSETS ? env.ASSETS.fetch(request) : new Response(\"Yav Edge Worker Ready\", { status: 200 });\n  }\n};\n",
            )?;
            created.push(wrangler);
            created.push(worker);
        }
        EdgeTarget::DenoDeploy => {
            let deno_cfg = out_dir.join("deno.json");
            std::fs::write(&deno_cfg, "{\n  \"tasks\": {\n    \"start\": \"deno run --allow-net --allow-env main.ts\"\n  }\n}\n")?;
            let main_ts = out_dir.join("main.ts");
            std::fs::write(
                &main_ts,
                "const origin = Deno.env.get(\"ORIGIN_URL\");\nDeno.serve(async (req: Request) => {\n  if (origin) {\n    const url = new URL(req.url);\n    return fetch(new URL(url.pathname + url.search, origin), req);\n  }\n  return new Response(\"Yav Deno Edge Ready\", { status: 200 });\n});\n",
            )?;
            created.push(deno_cfg);
            created.push(main_ts);
        }
        EdgeTarget::VercelEdge => {
            let api_dir = out_dir.join("api");
            std::fs::create_dir_all(&api_dir)?;
            let vercel = out_dir.join("vercel.json");
            std::fs::write(
                &vercel,
                "{\n  \"version\": 2,\n  \"rewrites\": [{ \"source\": \"/(.*)\", \"destination\": \"/api/index.mjs\" }]\n}\n",
            )?;
            let handler = api_dir.join("index.mjs");
            std::fs::write(
                &handler,
                "export const config = { runtime: 'edge' };\nexport default async function handler(request) {\n  return new Response('Yav Vercel Edge Ready', { status: 200 });\n}\n",
            )?;
            created.push(vercel);
            created.push(handler);
        }
        EdgeTarget::Generic => {
            let manifest = out_dir.join("edge-manifest.json");
            std::fs::write(
                &manifest,
                format!(
                    "{{\n  \"framework\": \"yav\",\n  \"project\": \"{safe_name}\",\n  \"target\": \"wasm32-unknown-unknown\"\n}}\n"
                ),
            )?;
            created.push(manifest);
        }
    }

    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_emit_edge_artifacts_writes_real_files() {
        let dir = std::env::temp_dir().join(format!("yav_edge_test_{}", std::process::id()));
        let files = emit_edge_artifacts(EdgeTarget::CloudflareWorkers, &dir, "My App").unwrap();
        assert_eq!(files.len(), 2);
        assert!(dir.join("wrangler.toml").is_file());
        assert!(dir.join("worker.mjs").is_file());
        let toml = std::fs::read_to_string(dir.join("wrangler.toml")).unwrap();
        assert!(toml.contains("name = \"my-app\""));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
