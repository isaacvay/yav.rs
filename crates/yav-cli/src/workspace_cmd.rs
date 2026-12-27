//! Monorepo and multi-app workspace tooling (`yav workspace`).
//!
//! Manages multiple Yav applications and shared UI libraries from a single
//! `yav.toml` / `Cargo.toml` workspace, with content-hash build caching
//! (Turborepo-style skip when sources are unchanged) and parallel build execution.

use clap::Subcommand;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use yav_build::hash_bytes;

#[derive(Subcommand, Debug, Clone)]
pub enum WorkspaceAction {
    /// Initialize a multi-app Yav monorepo (`apps/web`, `packages/shared-ui`, `yav.toml`)
    Init {
        /// Workspace name
        #[arg(default_value = "yav-monorepo")]
        name: String,
    },
    /// List discovered workspace apps and shared packages
    List,
    /// Build all workspace apps in parallel with content-hash caching
    Build {
        /// Bypass `.yav-cache/workspace.json` and force rebuild all apps
        #[arg(long)]
        no_cache: bool,
    },
    /// Run `cargo check` across all workspace members
    Check,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
struct WorkspaceCache {
    hashes: BTreeMap<String, String>,
}

/// Discover member directories under `apps/` and `packages/`, or `[workspace].members` in `Cargo.toml`.
pub fn discover_members(root: &Path) -> Vec<PathBuf> {
    let mut members = Vec::new();
    for dir in ["apps", "packages"] {
        let base = root.join(dir);
        if let Ok(entries) = fs::read_dir(&base) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir()
                    && (p.join("Cargo.toml").is_file() || p.join("package.yavml").is_file())
                {
                    members.push(p);
                }
            }
        }
    }
    if members.is_empty() {
        if let Ok(raw) = fs::read_to_string(root.join("Cargo.toml")) {
            if let Ok(val) = toml::from_str::<toml::Value>(&raw) {
                if let Some(arr) = val
                    .get("workspace")
                    .and_then(|w| w.get("members"))
                    .and_then(|m| m.as_array())
                {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            if let Some(prefix) = s.strip_suffix("/*") {
                                if let Ok(sub) = fs::read_dir(root.join(prefix)) {
                                    for e in sub.flatten() {
                                        let p = e.path();
                                        if p.is_dir()
                                            && (p.join("Cargo.toml").is_file()
                                                || p.join("package.yavml").is_file())
                                        {
                                            members.push(p);
                                        }
                                    }
                                }
                            } else {
                                let p = root.join(s);
                                if p.is_dir() {
                                    members.push(p);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    members.sort();
    members
}

/// Compute a deterministic content hash over all `.rs`, `.toml`, and `.yavml` files in `dir`.
pub fn hash_member_sources(dir: &Path) -> String {
    let mut files = Vec::new();
    collect_source_files(dir, &mut files);
    files.sort();

    let mut combined = Vec::new();
    for f in files {
        let rel = f.strip_prefix(dir).unwrap_or(&f).to_string_lossy();
        combined.extend_from_slice(rel.as_bytes());
        if let Ok(bytes) = fs::read(&f) {
            combined.extend_from_slice(&bytes);
        }
    }
    hash_bytes(&combined)
}

fn collect_source_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == "target" || name == ".git" || name == ".yav-cache" {
            continue;
        }
        if p.is_dir() {
            collect_source_files(&p, out);
        } else if matches!(
            p.extension().and_then(|e| e.to_str()),
            Some("rs" | "toml" | "yavml" | "rsx" | "yav")
        ) {
            out.push(p);
        }
    }
}

pub async fn run(action: &WorkspaceAction) -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(".");
    match action {
        WorkspaceAction::Init { name } => init_workspace(root, name),
        WorkspaceAction::List => list_workspace(root),
        WorkspaceAction::Build { no_cache } => build_workspace(root, *no_cache).await,
        WorkspaceAction::Check => check_workspace(root).await,
    }
}

fn init_workspace(root: &Path, name: &str) -> Result<(), Box<dyn std::error::Error>> {
    let apps_web = root.join("apps").join("web").join("src");
    let shared_ui = root.join("packages").join("shared-ui").join("src");
    fs::create_dir_all(&apps_web)?;
    fs::create_dir_all(&shared_ui)?;

    if !root.join("yav.toml").exists() {
        fs::write(
            root.join("yav.toml"),
            format!(
                "[workspace]\nname = \"{name}\"\nmembers = [\"apps/web\", \"packages/shared-ui\"]\nshared_components = \"packages/shared-ui\"\n"
            ),
        )?;
    }

    if !root.join("Cargo.toml").exists() {
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nresolver = \"2\"\nmembers = [\"apps/web\", \"packages/shared-ui\"]\n",
        )?;
    }

    let cli_ver = env!("CARGO_PKG_VERSION");
    let shared_cargo = root.join("packages").join("shared-ui").join("Cargo.toml");
    if !shared_cargo.exists() {
        fs::write(
            shared_cargo,
            format!(
                "[package]\nname = \"shared-ui\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nyav = \"{cli_ver}\"\n"
            ),
        )?;
        fs::write(
            shared_ui.join("lib.rs"),
            "use yav::prelude::*;\n\npub fn shared_banner(title: &str) -> Node {\n    rsx! { <header class=\"p-4 bg-slate-900 text-white\"><h1>{title}</h1></header> }\n}\n",
        )?;
    }

    let web_cargo = root.join("apps").join("web").join("Cargo.toml");
    if !web_cargo.exists() {
        fs::write(
            web_cargo,
            format!(
                "[package]\nname = \"web\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nyav = \"{cli_ver}\"\nshared-ui = {{ path = \"../../packages/shared-ui\" }}\ntokio = {{ version = \"1\", features = [\"full\"] }}\n"
            ),
        )?;
        fs::write(
            root.join("apps").join("web").join("package.yavml"),
            "[package]\nname = \"web\"\nversion = \"0.1.0\"\n\n[server]\nhost = \"127.0.0.1\"\nport = 3000\n",
        )?;
        fs::write(
            apps_web.join("main.rs"),
            "use yav::prelude::*;\n\n#[tokio::main]\nasync fn main() -> Result<(), Box<dyn std::error::Error>> {\n    let app = YavApp::new().get(\"/\", |_req| async {\n        html_response(StatusCode::OK, render_to_string(&shared_ui::shared_banner(\"Monorepo Web App\")))\n    });\n    app.serve().await?;\n    Ok(())\n}\n",
        )?;
    }

    println!("\x1b[32m✔ Initialized Yav monorepo '{name}'\x1b[0m (apps/web + packages/shared-ui)");
    Ok(())
}

fn list_workspace(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let members = discover_members(root);
    println!(
        "\n  \x1b[1;36myav workspace\x1b[0m — {} member(s)\n",
        members.len()
    );
    for m in &members {
        let hash = hash_member_sources(m);
        let short = &hash[..hash.len().min(12)];
        println!("  • {:<30} [hash: {short}]", m.display());
    }
    println!();
    Ok(())
}

fn root_lockfile_fingerprint(root: &Path) -> String {
    let mut combined = Vec::new();
    for name in ["Cargo.toml", "Cargo.lock", "yav.toml"] {
        if let Ok(bytes) = fs::read(root.join(name)) {
            combined.extend_from_slice(&bytes);
        }
    }
    hash_bytes(&combined)
}

fn read_cargo_pkg_name(member: &Path) -> Option<String> {
    let raw = fs::read_to_string(member.join("Cargo.toml")).ok()?;
    let val = toml::from_str::<toml::Value>(&raw).ok()?;
    val.get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .map(ToString::to_string)
}

async fn build_workspace(root: &Path, no_cache: bool) -> Result<(), Box<dyn std::error::Error>> {
    let members = discover_members(root);
    if members.is_empty() {
        println!("\x1b[33m⚠ No workspace members found.\x1b[0m Run `yav workspace init` first.");
        return Ok(());
    }

    let cache_dir = root.join(".yav-cache");
    let cache_file = cache_dir.join("workspace.json");
    let mut cache: WorkspaceCache = if !no_cache {
        fs::read_to_string(&cache_file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    } else {
        WorkspaceCache::default()
    };

    let target_dir = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join("target"));
    let target_debug_exists = target_dir.join("debug").is_dir();

    // Include root lockfile + shared packages hashes so shared crate edits invalidate dependent apps
    let root_fp = root_lockfile_fingerprint(root);
    let mut shared_hashes = String::new();
    for m in &members {
        if m.to_string_lossy().replace('\\', "/").contains("packages/") {
            shared_hashes.push_str(&hash_member_sources(m));
        }
    }
    let shared_fp = hash_bytes(shared_hashes.as_bytes());

    let mut dirty_members: Vec<(String, String, PathBuf, Option<String>)> = Vec::new();
    let mut skipped = 0usize;

    for member in members {
        let key = member.to_string_lossy().to_string();
        let member_hash = hash_member_sources(&member);
        let effective_hash = hash_bytes(format!("{member_hash}:{root_fp}:{shared_fp}").as_bytes());
        let has_artifacts = target_debug_exists || member.join("target/debug").is_dir();

        if !no_cache && has_artifacts && cache.hashes.get(&key) == Some(&effective_hash) {
            println!(
                "  \x1b[90m⚡ Cache HIT (skipped):\x1b[0m {}",
                member.display()
            );
            skipped += 1;
            continue;
        }
        let pkg_name = read_cargo_pkg_name(&member);
        dirty_members.push((key, effective_hash, member, pkg_name));
    }

    let mut built = 0usize;
    if root.join("Cargo.toml").is_file() && dirty_members.iter().all(|(_, _, _, p)| p.is_some()) {
        // Build all stale workspace crates in one Cargo invocation so Cargo parallelizes units without lock contention
        let mut cmd = tokio::process::Command::new("cargo");
        cmd.arg("build").current_dir(root);
        for (_, _, _, pkg) in &dirty_members {
            if let Some(name) = pkg {
                cmd.args(["-p", name]);
            }
        }
        let status = cmd.status().await?;
        if !status.success() {
            return Err("Workspace cargo build failed".into());
        }
        for (key, hash, _, _) in dirty_members {
            cache.hashes.insert(key.clone(), hash);
            built += 1;
            println!("  \x1b[32m✔ Built:\x1b[0m {key}");
        }
    } else {
        for (key, hash, member, _) in dirty_members {
            let status = tokio::process::Command::new("cargo")
                .arg("build")
                .current_dir(&member)
                .status()
                .await?;
            if !status.success() {
                return Err(format!("Workspace build failed for {key}").into());
            }
            cache.hashes.insert(key.clone(), hash);
            built += 1;
            println!("  \x1b[32m✔ Built:\x1b[0m {key}");
        }
    }

    fs::create_dir_all(&cache_dir)?;
    fs::write(&cache_file, serde_json::to_string_pretty(&cache)?)?;
    println!("\n  \x1b[1;32m✔ Workspace build done:\x1b[0m {built} built, {skipped} cached.\n");
    Ok(())
}

async fn check_workspace(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let status = tokio::process::Command::new("cargo")
        .args(["check", "--workspace"])
        .current_dir(root)
        .status()
        .await?;
    if status.success() {
        println!("\x1b[32m✔ Workspace check passed!\x1b[0m");
        Ok(())
    } else {
        Err("Workspace check failed".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_workspace_hash_and_discovery() {
        let tmp = std::env::temp_dir().join(format!("yav_test_ws_{}", std::process::id()));
        let app_dir = tmp.join("apps").join("api");
        fs::create_dir_all(app_dir.join("src")).unwrap();
        fs::write(app_dir.join("Cargo.toml"), "[package]\nname=\"api\"\n").unwrap();
        fs::write(app_dir.join("src/main.rs"), "fn main() {}\n").unwrap();

        let members = discover_members(&tmp);
        assert_eq!(members.len(), 1);
        let h1 = hash_member_sources(&app_dir);
        assert!(!h1.is_empty());

        fs::write(
            app_dir.join("src/main.rs"),
            "fn main() { println!(\"x\"); }\n",
        )
        .unwrap();
        let h2 = hash_member_sources(&app_dir);
        assert_ne!(h1, h2);

        let _ = fs::remove_dir_all(&tmp);
    }
}
