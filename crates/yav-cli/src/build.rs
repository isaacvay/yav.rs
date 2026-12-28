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
    /// Emit edge deployment configs & proxy/static bundles (`cloudflare`, `deno`, `vercel`, `generic`)
    #[arg(long, value_name = "TARGET", num_args = 0..=1, default_missing_value = "generic")]
    pub edge: Option<String>,

    /// Cross-compile for an explicit Cargo target triple (e.g. `wasm32-wasip1`, `x86_64-unknown-linux-musl`)
    #[arg(long, value_name = "TRIPLE")]
    pub target: Option<String>,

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
    run_with_all_options(
        edge,
        args.target.clone(),
        args.size_opt,
        args.tree_shake_icons,
    )
    .await
}

async fn run_with_all_options(
    edge: Option<EdgeTarget>,
    target_triple: Option<String>,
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
    let json_mode = crate::output::is_json_mode();
    if !json_mode {
        println!("\n  \x1b[1;36myav build\x1b[0m \x1b[90m— {mode}\x1b[0m\n");
    }

    let pipeline = match BuildPipeline::from_root(".") {
        Ok(p) => p,
        Err(e) => {
            eprintln!("\x1b[1;31m✖ Build failed: invalid package.yavml:\x1b[0m\n  {e}\n");
            return Err(e.into());
        }
    };
    let config = pipeline.config();

    if !json_mode {
        println!(
            "  ● Project: \x1b[1m{}\x1b[0m v{}",
            config.project.name, config.project.version
        );

        if let Some(ref target) = edge {
            println!("  ● Edge target: \x1b[1;33m{target}\x1b[0m");
        }
        if let Some(ref triple) = target_triple {
            println!("  ● Target triple: \x1b[1;33m{triple}\x1b[0m");
        }
        if size_opt {
            println!(
                "  ● Size optimization: \x1b[32mon\x1b[0m (LTO=fat, opt-level=z, strip=symbols)"
            );
        }
        if tree_shake_icons {
            let icons = scan_used_icons(std::path::Path::new("src"));
            println!(
                "  ● Icon tree-shaking: \x1b[32m{} icon(s) allowlisted\x1b[0m",
                icons.len()
            );
        }
        println!("  Compiling release target and optimizing assets...\n");
    }

    let opts = BuildOptions {
        size_opt,
        tree_shake_icons,
        // Do NOT force `wasm32-unknown-unknown` on standard axum/tokio binaries;
        // edge builds emit proxy/static worker bundles paired with the native SSR binary
        // unless `--target <triple>` is explicitly requested.
        target_triple: target_triple.clone(),
    };

    let summary = pipeline.run_prod_build_with_options(&opts).await?;

    if size_opt {
        let bin_name = &config.project.name;
        let target_base = std::env::var("CARGO_TARGET_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::path::PathBuf::from("target"));
        let release_dir = match target_triple.as_deref() {
            Some(triple) if !triple.is_empty() => target_base.join(triple).join("release"),
            _ => target_base.join("release"),
        };
        let is_win_exe = target_triple
            .as_deref()
            .map(|t| t.contains("windows"))
            .unwrap_or(cfg!(windows));
        let exe_path = release_dir.join(if is_win_exe {
            format!("{bin_name}.exe")
        } else {
            bin_name.clone()
        });
        if exe_path.is_file() {
            match tokio::process::Command::new("upx")
                .args(["--best", "--lzma"])
                .arg(&exe_path)
                .status()
                .await
            {
                Ok(st) if st.success() => {
                    if !json_mode {
                        println!("  • UPX compression applied to {}", exe_path.display());
                    }
                }
                Ok(_) => {
                    if !json_mode {
                        println!("  \x1b[33m! UPX compression skipped (non-zero exit)\x1b[0m");
                    }
                }
                Err(_) => {
                    if !json_mode {
                        println!("  \x1b[90m• UPX not installed in PATH — LTO/strip optimizations still applied\x1b[0m");
                    }
                }
            }
        }
    }

    // Edge-specific post-processing: generate real deployment configs & entry shims in out_dir
    if let Some(ref target) = edge {
        if !json_mode {
            println!("  • Edge adapter: {target}");
        }
        let out_root = std::path::Path::new(&config.build.out_dir);
        let generated_files = emit_edge_artifacts(*target, out_root, &config.project.name)?;
        if !json_mode {
            for path in &generated_files {
                println!("  • Generated edge artifact: {}", path.display());
            }
            println!("  \x1b[90mℹ Set ORIGIN_URL on your edge provider to proxy SSR routes to the compiled Rust binary.\x1b[0m");
        }
    }

    if crate::output::is_json_mode() {
        return crate::output::print_json(&serde_json::json!({
            "project": config.project.name,
            "version": config.project.version,
            "mode": mode,
            "edge": edge.as_ref().map(ToString::to_string),
            "target": target_triple,
            "size_opt": size_opt,
            "tree_shake_icons": tree_shake_icons,
            "tailwind_built": summary.tailwind_built,
            "assets_copied": summary.assets_copied,
            "manifest_path": summary.manifest_path.as_ref().map(|p| p.display().to_string()),
            "out_dir": config.build.out_dir,
            "duration_ms": summary.duration.as_millis() as u64,
        }));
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
                    "name = \"{safe_name}\"\nmain = \"worker.mjs\"\ncompatibility_date = \"2025-01-01\"\n\n[assets]\ndirectory = \".\"\nbinding = \"ASSETS\"\n"
                ),
            )?;
            let worker = out_dir.join("worker.mjs");
            std::fs::write(
                &worker,
                r#"export default {
  async fetch(request, env) {
    if (env.ASSETS) {
      const assetRes = await env.ASSETS.fetch(request);
      if (assetRes && assetRes.status !== 404) {
        return assetRes;
      }
    }
    if (env.ORIGIN_URL) {
      const url = new URL(request.url);
      const target = new URL(url.pathname + url.search, env.ORIGIN_URL);
      const headers = new Headers(request.headers);
      headers.set("x-forwarded-host", url.host);
      return fetch(target.toString(), {
        method: request.method,
        headers,
        body: request.method === "GET" || request.method === "HEAD" ? undefined : request.body,
        redirect: "manual",
      });
    }
    return new Response(
      "Yav Edge Worker: configure ORIGIN_URL secret or run `yav export` for pure static hosting.",
      { status: 503, headers: { "content-type": "text/plain; charset=utf-8" } }
    );
  }
};
"#,
            )?;
            created.push(wrangler);
            created.push(worker);
        }
        EdgeTarget::DenoDeploy => {
            let deno_cfg = out_dir.join("deno.json");
            std::fs::write(&deno_cfg, "{\n  \"tasks\": {\n    \"start\": \"deno run --allow-net --allow-env --allow-read main.ts\"\n  }\n}\n")?;
            let main_ts = out_dir.join("main.ts");
            std::fs::write(
                &main_ts,
                r#"import { serveDir } from "jsr:@std/http/file-server";

const origin = Deno.env.get("ORIGIN_URL");

Deno.serve(async (req: Request) => {
  const staticRes = await serveDir(req, { fsRoot: ".", quiet: true });
  if (staticRes.status !== 404) {
    return staticRes;
  }
  if (origin) {
    const url = new URL(req.url);
    const target = new URL(url.pathname + url.search, origin);
    const headers = new Headers(req.headers);
    headers.set("x-forwarded-host", url.host);
    return fetch(target, {
      method: req.method,
      headers,
      body: req.method === "GET" || req.method === "HEAD" ? undefined : req.body,
      redirect: "manual",
    });
  }
  return new Response(
    "Yav Deno Edge: set ORIGIN_URL env var for SSR routes or pre-export with `yav export`.",
    { status: 503 }
  );
});
"#,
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
                "{\n  \"version\": 2,\n  \"rewrites\": [{ \"source\": \"/((?!public/|favicon\\\\.ico|robots\\\\.txt|sitemap\\\\.xml|.*\\\\.(?:css|js|svg|png|jpg|jpeg|webp|woff2?|ico)).*)\", \"destination\": \"/api/index.mjs\" }]\n}\n",
            )?;
            let handler = api_dir.join("index.mjs");
            std::fs::write(
                &handler,
                r#"export const config = { runtime: "edge" };

export default async function handler(request) {
  const origin = typeof process !== "undefined" ? process.env?.ORIGIN_URL : undefined;
  if (origin) {
    const url = new URL(request.url);
    const target = new URL(url.pathname + url.search, origin);
    const headers = new Headers(request.headers);
    headers.set("x-forwarded-host", url.host);
    return fetch(target.toString(), {
      method: request.method,
      headers,
      body: request.method === "GET" || request.method === "HEAD" ? undefined : request.body,
      redirect: "manual",
    });
  }
  return new Response(
    "Yav Vercel Edge: set ORIGIN_URL env var or run `yav export --target vercel` for pure static hosting.",
    { status: 503 }
  );
}
"#,
            )?;
            created.push(vercel);
            created.push(handler);
        }
        EdgeTarget::Generic => {
            let manifest = out_dir.join("edge-manifest.json");
            std::fs::write(
                &manifest,
                format!(
                    "{{\n  \"framework\": \"yav\",\n  \"project\": \"{safe_name}\",\n  \"mode\": \"ssr-proxy-with-static-assets\",\n  \"nativeBinaryRequired\": true\n}}\n"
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
