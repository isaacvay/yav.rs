//! Affected workspace crate and route analysis (`yav check --affected`, `yav test --affected`).
//!
//! Maps modified files (from `git diff --name-only`) to the minimal set of
//! impacted workspace crates so local and CI loops only re-check or re-test what changed.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde::Serialize;

/// Computed impact graph from a list of changed repository-relative paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AffectedPlan {
    pub changed_files: Vec<String>,
    pub affected_crates: Vec<String>,
    pub fallback_to_workspace: bool,
}

/// Ordered reverse-dependency map across Yav's internal workspace crates.
fn dependents_of(crate_name: &str) -> &'static [&'static str] {
    match crate_name {
        "yav-core" => &[
            "yav-core",
            "yav-router",
            "yav-ui",
            "yav-server",
            "yav",
            "yav-cli",
        ],
        "yav-icons" => &["yav-icons", "yav-ui", "yav", "yav-cli"],
        "yav-macros" => &["yav-macros", "yav"],
        "yav-router" => &["yav-router", "yav-server", "yav", "yav-cli"],
        "yav-build" => &["yav-build", "yav-server", "yav", "yav-cli"],
        "yav-ui" => &["yav-ui", "yav", "yav-cli"],
        "yav-server" => &["yav-server", "yav", "yav-cli"],
        "yav" => &["yav"],
        "yav-cli" => &["yav-cli"],
        _ => &[],
    }
}

/// Collect modified paths relative to `root` via `git status --porcelain` and
/// optionally `git diff --name-only <base_ref>...HEAD`.
pub fn detect_changed_files(root: &Path, base_ref: Option<&str>) -> Vec<String> {
    let mut files = BTreeSet::new();

    if let Ok(out) = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(root)
        .output()
    {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if line.len() >= 4 {
                    let path_part = line[3..].trim();
                    let final_path = path_part.rsplit(" -> ").next().unwrap_or(path_part);
                    if !final_path.is_empty() {
                        files.insert(final_path.replace('\\', "/"));
                    }
                }
            }
        }
    }

    if let Some(base) = base_ref {
        if let Ok(out) = Command::new("git")
            .args(["diff", "--name-only", &format!("{base}...HEAD")])
            .current_dir(root)
            .output()
        {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let t = line.trim();
                    if !t.is_empty() {
                        files.insert(t.replace('\\', "/"));
                    }
                }
            }
        }
    }

    files.into_iter().collect()
}

/// Map a list of changed repository-relative file paths to impacted crates.
#[must_use]
pub fn compute_affected_plan(changed_files: &[String]) -> AffectedPlan {
    let mut crates = BTreeSet::new();
    let mut fallback = false;

    for raw in changed_files {
        let p = raw.replace('\\', "/");
        if p == "Cargo.toml" || p == "Cargo.lock" || p == "rustfmt.toml" || p == "clippy.toml" {
            fallback = true;
            break;
        }
        if let Some(rest) = p.strip_prefix("crates/") {
            if let Some((crate_name, _)) = rest.split_once('/') {
                let deps = dependents_of(crate_name);
                if deps.is_empty() {
                    fallback = true;
                    break;
                }
                for d in deps {
                    crates.insert((*d).to_string());
                }
            }
        }
    }

    if changed_files.is_empty() {
        fallback = false;
    }

    AffectedPlan {
        changed_files: changed_files.to_vec(),
        affected_crates: if fallback {
            Vec::new()
        } else {
            crates.into_iter().collect()
        },
        fallback_to_workspace: fallback,
    }
}

/// Convert an [`AffectedPlan`] into `-p <crate>` Cargo CLI arguments.
#[must_use]
pub fn cargo_package_args(plan: &AffectedPlan) -> Vec<String> {
    if plan.fallback_to_workspace || plan.affected_crates.is_empty() {
        return Vec::new();
    }
    let mut args = Vec::with_capacity(plan.affected_crates.len() * 2);
    for c in &plan.affected_crates {
        args.push("-p".to_string());
        args.push(c.clone());
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_single_crate_and_propagates_dependents() {
        let plan = compute_affected_plan(&["crates/yav-router/src/trie.rs".to_string()]);
        assert!(!plan.fallback_to_workspace);
        assert!(plan.affected_crates.contains(&"yav-router".to_string()));
        assert!(plan.affected_crates.contains(&"yav-server".to_string()));
        assert!(plan.affected_crates.contains(&"yav-cli".to_string()));
        assert!(!plan.affected_crates.contains(&"yav-icons".to_string()));
    }

    #[test]
    fn root_cargo_toml_falls_back_to_full_workspace() {
        let plan = compute_affected_plan(&["Cargo.toml".to_string()]);
        assert!(plan.fallback_to_workspace);
        assert!(cargo_package_args(&plan).is_empty());
    }

    #[test]
    fn docs_only_change_selects_zero_crates() {
        let plan = compute_affected_plan(&["docs/routing.md".to_string()]);
        assert!(!plan.fallback_to_workspace);
        assert!(plan.affected_crates.is_empty());
    }
}
