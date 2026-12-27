//! Project validation runner (`yav check`).
//!
//! Validates project configuration, required directories and files,
//! and runs `cargo check` to verify code correctness.

use std::path::Path;
use yav_build::PackageYav;

/// Result of project structure and configuration validation.
#[derive(Debug, Default)]
pub struct ValidationResult {
    /// Errors found during checks.
    pub errors: Vec<String>,
    /// Warnings found during checks.
    pub warnings: Vec<String>,
}

impl ValidationResult {
    /// Returns true if no errors were encountered.
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Validates project directories and manifest configuration without invoking external tools.
pub fn validate_project_structure(root: &Path) -> ValidationResult {
    let mut result = ValidationResult::default();

    if !root.join("Cargo.toml").is_file() {
        result
            .errors
            .push("Missing Cargo.toml in project root".to_string());
    }

    match PackageYav::discover_in(root) {
        Ok(manifest) => {
            if manifest.package.name.trim().is_empty() {
                result
                    .errors
                    .push("Project name in manifest cannot be empty".to_string());
            }
            if manifest.server.port == 0 {
                result
                    .errors
                    .push("Server port in manifest cannot be 0".to_string());
            }
            if manifest.tailwind.enabled {
                let input = root.join(&manifest.tailwind.input);
                if !input.is_file() {
                    result.warnings.push(format!(
                        "Tailwind is enabled, but input CSS '{}' was not found",
                        input.display()
                    ));
                }
            }
        }
        Err(e) => {
            result
                .errors
                .push(format!("Failed to parse project manifest: {e}"));
        }
    }

    if !root.join("src").is_dir() {
        result
            .errors
            .push("Missing required directory: src/".to_string());
    }

    if !root.join("src/main.rs").is_file() {
        result
            .errors
            .push("Missing required file: src/main.rs".to_string());
    }

    result
}

/// Audits `src/routes/` (errors) and `src/components/` (warnings) for client-side JavaScript
/// markers when `--zero-js` is enabled, ignoring comments.
pub fn validate_zero_js_routes(root: &Path) -> ValidationResult {
    let mut result = ValidationResult::default();
    let routes_dir = root.join("src").join("routes");
    let components_dir = root.join("src").join("components");
    let forbidden_markers = [
        "<script",
        "yav:on-",
        "yav:on:",
        "yav:toggle",
        "yav:filter",
        "yav:hotkey",
        "yav:state",
        "yav:bind",
        "yav:text",
        "yav:show",
        "yav:class",
        "yav:model",
        "yav:boost",
        "yav:post",
        "yav:get",
        "yav:put",
        "yav:delete",
        "yav:patch",
        "yav:island",
    ];

    for (base_dir, as_error) in [(&routes_dir, true), (&components_dir, false)] {
        if !base_dir.exists() {
            continue;
        }
        let mut stack = vec![base_dir.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if matches!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("rs") | Some("yav") | Some("rsx")
                ) {
                    if let Ok(content) = std::fs::read_to_string(&path) {
                        let stripped = strip_rust_comments(&content);
                        for marker in forbidden_markers {
                            if stripped.contains(marker) {
                                let msg = format!(
                                    "--zero-js violation in {}: contains `{marker}`",
                                    path.display()
                                );
                                if as_error {
                                    result.errors.push(msg);
                                } else {
                                    result.warnings.push(msg);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    result
}

fn strip_rust_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut in_line = false;
    let mut in_block = false;
    while i < chars.len() {
        let ch = chars[i];
        let next = chars.get(i + 1).copied();
        if in_line {
            if ch == '\n' {
                in_line = false;
                out.push('\n');
            }
            i += 1;
        } else if in_block {
            if ch == '*' && next == Some('/') {
                in_block = false;
                i += 2;
            } else {
                i += 1;
            }
        } else if ch == '/' && next == Some('/') {
            in_line = true;
            i += 2;
        } else if ch == '/' && next == Some('*') {
            in_block = true;
            i += 2;
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

/// Executes `yav check` with optional `--affected` scoping and `--json` output.
pub async fn run_with_options(
    zero_js: bool,
    affected_only: bool,
    base_ref: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let json = crate::output::is_json_mode();
    if !json {
        println!(
            "\n  {} {}\n",
            crate::output::style("1;36", "yav check"),
            crate::output::style("90", "— Project Verification")
        );
    }

    let root = Path::new(".");
    let mut val = validate_project_structure(root);
    if zero_js {
        let zjs = validate_zero_js_routes(root);
        val.errors.extend(zjs.errors);
        val.warnings.extend(zjs.warnings);
    }

    let affected_plan = if affected_only {
        let changed = crate::affected::detect_changed_files(root, base_ref);
        Some(crate::affected::compute_affected_plan(&changed))
    } else {
        None
    };

    if !json {
        for warn in &val.warnings {
            println!(
                "{}",
                crate::output::style("33", &format!("! Warning: {warn}"))
            );
        }
        for err in &val.errors {
            eprintln!("{}", crate::output::style("31", &format!("✖ Error: {err}")));
        }
    }

    if !val.is_ok() {
        if json {
            crate::output::print_json(&serde_json::json!({
                "ok": false,
                "errors": val.errors,
                "warnings": val.warnings,
                "affected": affected_plan,
            }))?;
        }
        return Err("Project validation failed with errors".into());
    }

    let mut cargo_args: Vec<String> = vec!["check".to_string()];
    if let Some(ref plan) = affected_plan {
        let pkg_args = crate::affected::cargo_package_args(plan);
        if !plan.fallback_to_workspace && !plan.changed_files.is_empty() && pkg_args.is_empty() {
            if json {
                crate::output::print_json(&serde_json::json!({
                    "ok": true,
                    "skipped_cargo_check": true,
                    "errors": val.errors,
                    "warnings": val.warnings,
                    "affected": plan,
                }))?;
            } else {
                println!(
                    "{}",
                    crate::output::style(
                        "32",
                        "✔ No Rust workspace crates impacted by current changes."
                    )
                );
            }
            return Ok(());
        }
        cargo_args.extend(pkg_args);
    }

    if !json {
        println!(
            "{}",
            crate::output::style("32", "✔ Project structure and configuration are valid")
        );
        println!(
            "{}\n",
            crate::output::style("34", &format!("Running cargo {}...", cargo_args.join(" ")))
        );
    }

    let status = tokio::process::Command::new("cargo")
        .args(&cargo_args)
        .status()
        .await?;

    let ok = status.success();
    if json {
        crate::output::print_json(&serde_json::json!({
            "ok": ok,
            "cargo_args": cargo_args,
            "exit_code": status.code(),
            "errors": val.errors,
            "warnings": val.warnings,
            "affected": affected_plan,
        }))?;
    }

    if ok {
        if !json {
            println!(
                "\n{}",
                crate::output::style("1;32", "✔ All project checks passed successfully!")
            );
        }
        Ok(())
    } else {
        Err(format!(
            "cargo check failed with exit code: {}",
            status.code().unwrap_or(-1)
        )
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_empty_dir() {
        let temp_dir =
            std::env::temp_dir().join(format!("yav_test_check_empty_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(&temp_dir);

        let res = validate_project_structure(&temp_dir);
        assert!(!res.is_ok());
        assert!(res.errors.iter().any(|e| e.contains("Cargo.toml")));
        assert!(res.errors.iter().any(|e| e.contains("src/")));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_validate_valid_dir() {
        let temp_dir =
            std::env::temp_dir().join(format!("yav_test_check_valid_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(temp_dir.join("src"));

        std::fs::write(temp_dir.join("Cargo.toml"), "[package]\nname = \"foo\"").unwrap();
        std::fs::write(temp_dir.join("src/main.rs"), "fn main() {}").unwrap();

        let res = validate_project_structure(&temp_dir);
        assert!(res.is_ok());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_validate_zero_js_routes_detects_script_and_directives() {
        let temp_dir = std::env::temp_dir().join(format!(
            "yav_test_zero_js_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(temp_dir.join("src/routes")).unwrap();

        std::fs::write(
            temp_dir.join("src/routes/clean.rs"),
            "pub fn view() -> &'static str { \"<div>Pure SSR</div>\" }",
        )
        .unwrap();
        assert!(validate_zero_js_routes(&temp_dir).is_ok());

        std::fs::write(
            temp_dir.join("src/routes/dirty.rs"),
            "pub fn view() -> &'static str { \"<script>alert(1)</script>\" }",
        )
        .unwrap();
        let res = validate_zero_js_routes(&temp_dir);
        assert!(!res.is_ok());
        assert!(res.errors.iter().any(|e| e.contains("--zero-js violation")));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
