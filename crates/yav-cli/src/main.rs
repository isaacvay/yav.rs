//! # YAV CLI
//!
//! Command-line interface for the Yav web framework.
//!
//! Provides project scaffolding (`yav new`), development server with live reload (`yav dev`),
//! production builds (`yav build`), project validation (`yav check`), and test execution (`yav test`).

mod add;
mod affected;
mod analyze;
mod bench_cmd;
mod build;
mod check;
mod db_cmd;
mod deploy;
mod dev;
mod docker;
mod docs_cmd;
mod doctor;
#[cfg(feature = "dx-inspect")]
mod dx;
mod export_cmd;
mod ext;
mod generate;
mod guide_cmd;
mod icon_cmd;
mod lsp;
#[cfg(feature = "lsp-tower")]
mod lsp_tower;
mod migrate_cmd;
mod new;
mod output;
mod preview_cmd;
mod pwa;
mod reload;
mod rewrite_cmd;
mod routes_cmd;
mod run_cmd;
mod sitemap_cmd;
mod spinner;
mod tailwind_setup;
mod test_cmd;
mod update_cmd;
mod workspace_cmd;

use clap::{CommandFactory, Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "yav",
    version,
    disable_version_flag = true,
    about = "The Yav web framework CLI — High-performance full-stack web framework for Rust",
    long_about = "The Yav web framework CLI.\nFast, type-safe full-stack web development with compiled Rust, built-in Tailwind CSS, and zero Node.js dependencies."
)]
struct Cli {
    /// Print version information (-v, -V, or --version)
    #[arg(short = 'v', short_alias = 'V', long = "version", action = clap::ArgAction::Version)]
    _version: Option<bool>,

    /// Emit machine-readable JSON output on supported commands (disables ANSI colors)
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Create a new Yav project
    New {
        name: String,
        /// Verify the generated project with `cargo check` before reporting success
        #[arg(long)]
        check: bool,
        /// Starter template (`minimal`, `saas`, `ai-rag`, `docs`)
        #[arg(long, value_enum, default_value_t = new::ProjectTemplate::Minimal)]
        template: new::ProjectTemplate,
    },
    /// Add a styled UI component or block (e.g. auth-card, stat-grid, data-table, pricing-table, navbar)
    Add {
        component: String,
        /// Overwrite component file if it already exists
        #[arg(short, long)]
        force: bool,
    },
    /// Generate a route, component, or layout (alias: g)
    #[command(alias = "g")]
    Generate {
        #[command(subcommand)]
        target: generate::GenerateTarget,
    },
    /// Explore and search the built-in icon catalog (Classic/Lucide, Minimal/MynaUI, System/Phosphor)
    Icon {
        #[command(subcommand)]
        action: icon_cmd::IconAction,
    },
    /// Manage database initialization and SQL migrations
    Db {
        #[command(subcommand)]
        action: db_cmd::DbAction,
    },
    /// Generate production Dockerfile and docker-compose.yml
    Docker {
        #[arg(short, long)]
        force: bool,
    },
    /// Scaffold cloud deployment configurations (Fly.io, Shuttle, Railway, Systemd)
    Deploy {
        #[command(subcommand)]
        target: deploy::DeployTarget,
    },
    /// Generate static sitemap.xml and robots.txt in public/
    Sitemap {
        #[arg(short, long, default_value = "https://example.com")]
        base_url: String,
        /// Overwrite existing custom robots.txt
        #[arg(short, long)]
        force: bool,
    },
    /// Start the development server
    Dev {
        #[arg(short, long, default_value = "3000")]
        port: u16,
        /// Validate manifest, Tailwind CSS, and run `cargo check --workspace --all-targets` without binding a port
        #[arg(long)]
        check_only: bool,
    },
    /// Generate TypeScript interfaces or OpenAPI specifications
    Codegen {
        /// Generate TypeScript definitions
        #[arg(long)]
        ts: bool,
        /// Generate OpenAPI JSON specification
        #[arg(long)]
        openapi: bool,
        /// Output file path
        #[arg(short, long)]
        output: Option<String>,
    },
    /// Analyze project assets, bundle sizes, routes, dependencies, and SBOM
    Analyze(analyze::AnalyzeArgs),
    /// Run automated SSR, escaping, and router benchmarks
    Bench(bench_cmd::BenchArgs),
    /// Launch interactive documentation & component Storybook gallery
    Docs(docs_cmd::DocsArgs),
    /// Scaffold Progressive Web App (PWA) manifest, service worker, and offline page
    Pwa {
        /// Force overwrite existing PWA assets
        #[arg(short, long)]
        force: bool,
    },
    /// Build for production (supports `--edge`, `--size-opt`, `--tree-shake-icons`)
    Build(build::BuildArgs),
    /// Check the project for errors
    Check {
        /// Fail if static/public routes contain raw `<script` or client-JS directives
        #[arg(long)]
        zero_js: bool,
        /// Scope `cargo check` only to crates impacted by current git changes
        #[arg(long)]
        affected: bool,
        /// Optional git base ref for `--affected` (e.g. `origin/main`)
        #[arg(long)]
        base: Option<String>,
    },
    /// Manage monorepo workspaces (`init`, `list`, `build`, `check`)
    Workspace {
        #[command(subcommand)]
        action: workspace_cmd::WorkspaceAction,
    },
    /// Analyze & scaffold migration from Next.js, Leptos, or Actix-web (alias: import)
    #[command(alias = "import")]
    Migrate(migrate_cmd::MigrateArgs),
    /// Run tests with optional filters and cargo test arguments
    Test {
        /// Arguments and filters to pass through to cargo test (e.g. `yav test my_test -- --nocapture`)
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Run a named script defined in package.yavml (like `npm run <script>`)
    Run {
        /// Name of the script to execute (e.g. dev, build, test)
        script: String,
        /// Additional arguments to pass through to the command
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Manage IDE editor extensions (VS Code, Cursor)
    Ext {
        #[command(subcommand)]
        action: ext::ExtAction,
    },
    /// Export website to standalone static HTML & SEO bundle for CDN/Pages hosting (SSG)
    Export {
        /// Target output directory (defaults to `package.yavml` `[build].out_dir` or `dist`)
        #[arg(short, long)]
        output: Option<String>,
        /// Base canonical URL (supports subpaths, e.g. `https://user.github.io/repo`)
        #[arg(short, long, default_value = "https://example.com")]
        base_url: String,
        /// Compile & run the SSR exporter in `--release` (`YAV_ENV=production`)
        #[arg(long)]
        release: bool,
        /// Remove existing export artifacts before regenerating
        #[arg(long)]
        clean: bool,
        /// Tailor deployment config (`generic`, `cloudflare`, `netlify`, `github-pages`, `vercel`, `s3`)
        #[arg(long, value_enum, default_value_t = export_cmd::ExportTarget::Generic)]
        target: export_cmd::ExportTarget,
        /// Output HTML filename style (`dir`: `/about/index.html`, `file`: `/about.html`)
        #[arg(long, value_enum, default_value_t = export_cmd::ExportTrailingSlash::Dir)]
        trailing_slash: export_cmd::ExportTrailingSlash,
        /// Maximum concurrent route prerender workers
        #[arg(short, long, default_value_t = 8)]
        jobs: usize,
        /// Skip `sitemap.xml` generation
        #[arg(long)]
        no_sitemap: bool,
        /// Skip `robots.txt` generation
        #[arg(long)]
        no_robots: bool,
        /// Disable HTML/CSS minification
        #[arg(long)]
        no_minify: bool,
        /// Disable asset filename fingerprinting
        #[arg(long)]
        no_fingerprint: bool,
        /// Fail export if static integrity audit detects warnings or dynamic routes
        #[arg(long)]
        strict: bool,
    },
    /// Serve an exported static site locally (`_headers`, `_redirects`, `404.html`, `.gz`)
    Preview {
        /// Static directory to serve
        #[arg(short, long, default_value = "dist")]
        dir: String,
        /// Host address to bind
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// Port number to listen on
        #[arg(short, long, default_value_t = 4173)]
        port: u16,
    },
    /// Update the Yav CLI binary and current project dependencies (aliases: up, upgrade)
    #[command(alias = "up", alias = "upgrade")]
    Update(update_cmd::UpdateArgs),
    /// Diagnose environment, Rust toolchain, manifest, security audit, and Tailwind CSS setup
    Doctor {
        /// Automatically create missing project directories and default manifest
        #[arg(long)]
        fix: bool,
    },
    /// Inspect discovered file-system routes, HTTP methods, layouts, and middlewares
    Routes,
    /// Show offline Yav.rs guides embedded in the CLI binary
    Guide {
        /// Optional topic (`overview`, `routing`, `server`, `ui`, `security`, `testing`, `cli`, `integrations`)
        topic: Option<String>,
    },
    /// Run idempotent source audit and rewrite passes (`no-cdn-csp`, `safe-dom`, `escape-url-strict`, `all`)
    Rewrite(rewrite_cmd::RewriteArgs),
    /// Run the built-in JSON-RPC 2.0 LSP server for `.yav` and `.rs` `rsx!` files over stdio
    Lsp {
        /// Use the `tower-lsp-server` async backend (requires `--features lsp-tower`)
        #[arg(long)]
        tower: bool,
    },
}

/// Derive a separate OpenAPI output path when `--ts --openapi --output X` is used.
fn sibling_openapi_output(output: &str) -> String {
    let path = std::path::Path::new(output);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("openapi");
    path.with_file_name(format!("{stem}.openapi.json"))
        .to_string_lossy()
        .into_owned()
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();

    #[cfg(feature = "dx-inspect")]
    if let Ok(summary) = dx::workspace_summary() {
        tracing::debug!("{summary}");
    }

    let cli = Cli::parse();
    output::set_json_mode(cli.json);

    let command = match cli.command {
        Some(cmd) => cmd,
        None => {
            let _ = Cli::command().print_help();
            println!();
            return Ok(());
        }
    };

    match command {
        Commands::New {
            name,
            check,
            template,
        } => {
            new::run(&name, check, template).await?;
        }
        Commands::Add { component, force } => {
            add::run_with_force(&component, force)?;
        }
        Commands::Generate { target } => {
            generate::run(&target)?;
        }
        Commands::Icon { action } => {
            icon_cmd::run(&action)?;
        }
        Commands::Db { action } => {
            db_cmd::run(&action)?;
        }
        Commands::Docker { force } => {
            docker::run(force)?;
        }
        Commands::Deploy { target } => {
            deploy::run(&target)?;
        }
        Commands::Sitemap { base_url, force } => {
            sitemap_cmd::run_with_options(&base_url, force)?;
        }
        Commands::Dev { port, check_only } => {
            if check_only {
                dev::run_check_only().await?;
            } else {
                dev::run(port).await?;
            }
        }
        Commands::Codegen {
            ts,
            openapi,
            output,
        } => {
            let root = std::path::PathBuf::from(".");
            if openapi && ts {
                // Both generators must not write to the same `--output`: the
                // second one would silently overwrite the first. Keep the
                // TypeScript file at the requested path and derive a sibling
                // `<stem>.openapi.json` for the specification.
                let openapi_output = output.as_deref().map(sibling_openapi_output);
                generate::generate_typescript(&root, output)?;
                generate::generate_openapi(&root, openapi_output)?;
            } else if openapi {
                generate::generate_openapi(&root, output)?;
            } else {
                // Default or --ts: generate TypeScript
                generate::generate_typescript(&root, output)?;
            }
        }
        Commands::Analyze(args) => {
            analyze::run_with_args(&args)?;
        }
        Commands::Bench(args) => {
            bench_cmd::run(&args).await?;
        }
        Commands::Docs(args) => {
            docs_cmd::run(&args).await?;
        }
        Commands::Pwa { force } => {
            pwa::run(force)?;
        }
        Commands::Build(args) => {
            build::run(&args).await?;
        }
        Commands::Check {
            zero_js,
            affected,
            base,
        } => {
            check::run_with_options(zero_js, affected, base.as_deref()).await?;
        }
        Commands::Workspace { action } => {
            workspace_cmd::run(&action).await?;
        }
        Commands::Migrate(args) => {
            migrate_cmd::run(&args)?;
        }
        Commands::Test { args } => {
            test_cmd::run(&args).await?;
        }
        Commands::Run { script, args } => {
            run_cmd::run(&script, &args)?;
        }
        Commands::Ext { action } => {
            ext::run(&action)?;
        }
        Commands::Export {
            output,
            base_url,
            release,
            clean,
            target,
            trailing_slash,
            jobs,
            no_sitemap,
            no_robots,
            no_minify,
            no_fingerprint,
            strict,
        } => {
            let opts = export_cmd::ExportCliOptions {
                output,
                base_url,
                release,
                clean,
                target,
                trailing_slash,
                jobs,
                no_sitemap,
                no_robots,
                no_minify,
                no_fingerprint,
                strict,
            };
            export_cmd::run_with_options(&opts).await?;
        }
        Commands::Preview { dir, host, port } => {
            preview_cmd::run(&dir, &host, port).await?;
        }
        Commands::Update(args) => {
            update_cmd::run(&args).await?;
        }
        Commands::Doctor { fix } => {
            doctor::run(fix)?;
        }
        Commands::Routes => {
            routes_cmd::run()?;
        }
        Commands::Guide { topic } => {
            guide_cmd::run(topic.as_deref())?;
        }
        Commands::Rewrite(args) => {
            rewrite_cmd::run(&args)?;
        }
        Commands::Lsp { tower } => {
            if tower {
                #[cfg(feature = "lsp-tower")]
                {
                    lsp_tower::run_tower_lsp().await;
                }
                #[cfg(not(feature = "lsp-tower"))]
                {
                    return Err(
                        "yav lsp --tower requires rebuilding yav-cli with `--features lsp-tower`"
                            .into(),
                    );
                }
            } else {
                lsp::run()?;
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn codegen_output_paths_never_collide() {
        assert_eq!(sibling_openapi_output("api.gen"), "api.openapi.json");
        // Compare paths, not strings: Windows renders the separator as `\`.
        assert_eq!(
            Path::new(&sibling_openapi_output("dist/types.d.ts")),
            Path::new("dist").join("types.d.openapi.json")
        );
        assert_eq!(
            Path::new(&sibling_openapi_output("out/generated")),
            Path::new("out").join("generated.openapi.json")
        );
    }

    #[test]
    fn test_command_parses_arguments() {
        let cli = Cli::try_parse_from(["yav", "test"]).unwrap();
        match cli.command {
            Some(Commands::Test { args }) => assert!(args.is_empty()),
            _ => panic!("Expected Commands::Test"),
        }

        let cli = Cli::try_parse_from(["yav", "test", "my_filter", "--", "--nocapture"]).unwrap();
        match cli.command {
            Some(Commands::Test { args }) => {
                assert_eq!(args, vec!["my_filter", "--", "--nocapture"]);
            }
            _ => panic!("Expected Commands::Test with arguments"),
        }

        let cli = Cli::try_parse_from(["yav", "test", "-p", "yav-core"]).unwrap();
        match cli.command {
            Some(Commands::Test { args }) => {
                assert_eq!(args, vec!["-p", "yav-core"]);
            }
            _ => panic!("Expected Commands::Test with package flag"),
        }
    }
}
