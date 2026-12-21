//! Environment and project health diagnostic command (`yav doctor`).
//!
//! Verifies Rust toolchain (`rustc`, `cargo`), project manifest (`package.yavml`),
//! standalone Tailwind CSS binary cache, route directory (`src/routes`), and port availability.

use std::path::Path;
use std::process::Command;
use yav_build::{PackageYav, TailwindManager};

/// Diagnostic check result item.
#[derive(Debug, Clone)]
pub struct DoctorCheck {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
}

/// Run all `yav doctor` diagnostics and return the list of check results.
pub fn collect_checks(root: &Path) -> Vec<DoctorCheck> {
    let mut checks = Vec::new();

    // 1. rustc
    let rustc_out = Command::new("rustc").arg("--version").output();
    match rustc_out {
        Ok(o) if o.status.success() => {
            let ver = String::from_utf8_lossy(&o.stdout).trim().to_string();
            checks.push(DoctorCheck {
                name: "Rust Compiler (rustc)",
                ok: true,
                detail: ver,
            });
        }
        _ => {
            checks.push(DoctorCheck {
                name: "Rust Compiler (rustc)",
                ok: false,
                detail: "rustc not found in PATH (install via https://rustup.rs)".to_string(),
            });
        }
    }

    // 2. cargo
    let cargo_out = Command::new("cargo").arg("--version").output();
    match cargo_out {
        Ok(o) if o.status.success() => {
            let ver = String::from_utf8_lossy(&o.stdout).trim().to_string();
            checks.push(DoctorCheck {
                name: "Cargo Package Manager",
                ok: true,
                detail: ver,
            });
        }
        _ => {
            checks.push(DoctorCheck {
                name: "Cargo Package Manager",
                ok: false,
                detail: "cargo not found in PATH".to_string(),
            });
        }
    }

    // 3. package.yavml / project manifest
    let yavml = root.join("package.yavml");
    let cargo_toml = root.join("Cargo.toml");
    let discovered_manifest = PackageYav::discover_in(root).ok();
    if yavml.is_file() {
        match PackageYav::load(&yavml) {
            Ok(pkg) => {
                checks.push(DoctorCheck {
                    name: "Manifest (package.yavml)",
                    ok: true,
                    detail: format!(
                        "{} v{} (port {})",
                        pkg.package.name, pkg.package.version, pkg.server.port
                    ),
                });
            }
            Err(e) => {
                checks.push(DoctorCheck {
                    name: "Manifest (package.yavml)",
                    ok: false,
                    detail: format!("Syntax error: {e}"),
                });
            }
        }
    } else if cargo_toml.is_file() {
        checks.push(DoctorCheck {
            name: "Manifest (Cargo.toml)",
            ok: true,
            detail: "Rust workspace / crate detected".to_string(),
        });
    } else {
        checks.push(DoctorCheck {
            name: "Project Manifest",
            ok: false,
            detail: "No package.yavml or Cargo.toml in current directory".to_string(),
        });
    }

    // 4. Standalone Tailwind CSS binary & input stylesheet
    let tw_version = discovered_manifest
        .as_ref()
        .map(|m| m.tailwind.version.as_str())
        .unwrap_or("3.4.17");
    let mgr = TailwindManager::new(tw_version);
    if let Ok(bin_path) = mgr.binary_path() {
        if bin_path.is_file() {
            checks.push(DoctorCheck {
                name: "Tailwind CSS Engine",
                ok: true,
                detail: format!("v{tw_version} cached at {}", bin_path.display()),
            });
        } else {
            checks.push(DoctorCheck {
                name: "Tailwind CSS Engine",
                ok: true,
                detail: format!(
                    "v{tw_version} will auto-download on next `yav dev` or `yav build`"
                ),
            });
        }
    } else {
        checks.push(DoctorCheck {
            name: "Tailwind CSS Engine",
            ok: true,
            detail: format!("v{tw_version} will auto-download on next `yav dev` or `yav build`"),
        });
    }

    // 4b. Port Availability check
    if let Some(ref pkg) = discovered_manifest {
        let host = if pkg.server.host == "0.0.0.0" {
            "127.0.0.1"
        } else {
            pkg.server.host.as_str()
        };
        let port = pkg.server.port;
        let port_free = std::net::TcpListener::bind((host, port)).is_ok();
        checks.push(DoctorCheck {
            name: "Server Port",
            ok: true,
            detail: if port_free {
                format!("{host}:{port} is available")
            } else {
                format!(
                    "{host}:{port} is currently in use (`yav dev` will auto-pick next free port)"
                )
            },
        });
    }

    // 5. Routes directory
    let routes_dir = root.join("src").join("routes");
    if routes_dir.is_dir() {
        let count = yav_router::fs_router::FileSystemRouter::scan_dir(&routes_dir)
            .map(|r| r.routes().len())
            .unwrap_or(0);
        checks.push(DoctorCheck {
            name: "File-System Routes",
            ok: true,
            detail: format!("{} route(s) discovered in src/routes/", count),
        });
    } else {
        checks.push(DoctorCheck {
            name: "File-System Routes",
            ok: true,
            detail: "No src/routes/ directory (programmatic routing active)".to_string(),
        });
    }

    // 6. Security Audit (`cargo audit`)
    let audit_version = Command::new("cargo").args(["audit", "--version"]).output();
    match audit_version {
        Ok(o) if o.status.success() => {
            let audit_out = Command::new("cargo")
                .args(["audit", "--quiet"])
                .current_dir(root)
                .output();
            match audit_out {
                Ok(res) if res.status.success() => {
                    checks.push(DoctorCheck {
                        name: "Security Audit",
                        ok: true,
                        detail: "cargo audit: 0 known vulnerabilities".to_string(),
                    });
                }
                Ok(res) => {
                    let stderr = String::from_utf8_lossy(&res.stderr);
                    let stdout = String::from_utf8_lossy(&res.stdout);
                    let summary = stdout
                        .lines()
                        .chain(stderr.lines())
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("vulnerabilities detected");
                    checks.push(DoctorCheck {
                        name: "Security Audit",
                        ok: false,
                        detail: format!("cargo audit reported issues: {summary}"),
                    });
                }
                Err(e) => {
                    checks.push(DoctorCheck {
                        name: "Security Audit",
                        ok: true,
                        detail: format!("cargo audit skipped ({e})"),
                    });
                }
            }
        }
        _ => {
            checks.push(DoctorCheck {
                name: "Security Audit",
                ok: true,
                detail: "cargo-audit not installed (recommended: `cargo install cargo-audit`)"
                    .to_string(),
            });
        }
    }

    checks
}

/// Attempt to automatically repair common missing project directories and starter files.
pub fn apply_fixes(root: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let mut actions = Vec::new();

    let public_dir = root.join("public");
    if !public_dir.exists() {
        std::fs::create_dir_all(&public_dir)?;
        actions.push("Created missing public/ directory".to_string());
    }

    let routes_dir = root.join("src").join("routes");
    if root.join("src").is_dir() && !routes_dir.exists() {
        std::fs::create_dir_all(&routes_dir)?;
        actions.push("Created missing src/routes/ directory".to_string());
    }

    let yavml = root.join("package.yavml");
    let cargo_toml = root.join("Cargo.toml");
    if !yavml.exists() && cargo_toml.exists() && !root.join("crates").is_dir() {
        let raw_name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("yav-app");
        let name: String = raw_name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let name = if name.is_empty() {
            "yav-app".to_string()
        } else {
            name
        };
        let default_yavml = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n[server]\nhost = \"127.0.0.1\"\nport = 3000\n"
        );
        std::fs::write(&yavml, default_yavml)?;
        actions.push("Generated default package.yavml manifest".to_string());
    }

    Ok(actions)
}

/// Execute `yav doctor`.
pub fn run(fix: bool) -> Result<(), Box<dyn std::error::Error>> {
    println!("\n  \x1b[1;38;2;224;89;47m//\x1b[0m \x1b[1myav doctor\x1b[0m \x1b[90m— Environment & Project Diagnostics\x1b[0m\n");
    if fix {
        let actions = apply_fixes(Path::new("."))?;
        if actions.is_empty() {
            println!(
                "  \x1b[90mAuto-fix: no missing project directories/manifests to repair.\x1b[0m\n"
            );
        } else {
            for act in actions {
                println!("  \x1b[32m✔ [fix]\x1b[0m {act}");
            }
            println!();
        }
    }
    let checks = collect_checks(Path::new("."));
    let mut all_ok = true;
    let mut critical_failures = 0;

    for check in &checks {
        if check.ok {
            println!(
                "  \x1b[32m✔\x1b[0m \x1b[1m{:<26}\x1b[0m \x1b[90m{}\x1b[0m",
                check.name, check.detail
            );
        } else {
            all_ok = false;
            critical_failures += 1;
            println!(
                "  \x1b[31m✖\x1b[0m \x1b[1m{:<26}\x1b[0m \x1b[31m{}\x1b[0m",
                check.name, check.detail
            );
        }
    }

    println!();
    if all_ok {
        println!("  \x1b[1;32m✔ All checks passed. Your Yav environment is ready.\x1b[0m\n");
    } else {
        println!(
            "  \x1b[1;31m✖ {critical_failures} check(s) failed. Fix the issues above before continuing.\x1b[0m\n"
        );
        return Err(format!("{critical_failures} doctor check(s) failed").into());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_doctor_collect_checks() {
        let checks = collect_checks(Path::new("."));
        assert!(checks.len() >= 4);
        assert!(checks.iter().any(|c| c.name.contains("rustc")));
    }
}
