//! Test runner (`yav test`).
//!
//! Invokes `cargo test` with project configuration and displays test outcomes.
//! Any extra arguments are forwarded verbatim to `cargo test`, allowing
//! filters, package selectors, and test-binary flags:
//!
//! ```text
//! yav test                       # run all tests
//! yav test my_test               # filter by test name
//! yav test -p yav-core           # test a specific package
//! yav test -- --nocapture        # pass flags to the test binary
//! yav test -p yav-core -- --nocapture
//! yav test --e2e                 # end-to-end browser tests
//! yav test --visual              # screenshot regression tests
//! yav test --coverage            # coverage report (HTML)
//! yav test --snapshot            # snapshot tests via insta
//! ```

/// Testing mode derived from CLI flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestMode {
    /// Standard `cargo test`.
    Unit,
    /// End-to-end browser tests (headless).
    E2e,
    /// Visual / screenshot regression tests.
    Visual,
    /// Coverage-instrumented run producing an HTML report.
    Coverage,
    /// Snapshot tests via `insta`.
    Snapshot,
}

/// Parse known yav-specific flags, returning `(mode, cargo_args)`.
fn parse_test_flags(args: &[String]) -> (TestMode, Vec<String>) {
    let mut mode = TestMode::Unit;
    let mut cargo_args = Vec::new();
    let mut affected = false;
    let mut base_ref: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--e2e" => mode = TestMode::E2e,
            "--visual" => mode = TestMode::Visual,
            "--coverage" => mode = TestMode::Coverage,
            "--snapshot" => mode = TestMode::Snapshot,
            "--affected" => affected = true,
            "--base" => {
                if let Some(next) = args.get(i + 1) {
                    base_ref = Some(next.clone());
                    i += 1;
                }
            }
            other => {
                if let Some(val) = other.strip_prefix("--base=") {
                    base_ref = Some(val.to_string());
                } else {
                    cargo_args.push(other.to_string());
                }
            }
        }
        i += 1;
    }

    if affected {
        let changed =
            crate::affected::detect_changed_files(std::path::Path::new("."), base_ref.as_deref());
        let plan = crate::affected::compute_affected_plan(&changed);
        let pkg_args = crate::affected::cargo_package_args(&plan);
        if !pkg_args.is_empty() {
            let mut combined = pkg_args;
            combined.extend(cargo_args);
            cargo_args = combined;
        }
    }

    (mode, cargo_args)
}

/// Executes the `yav test` command, forwarding `args` to `cargo test`.
pub async fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (mode, cargo_args) = parse_test_flags(args);

    let banner = match mode {
        TestMode::Unit => "RUNNING YAV TESTS",
        TestMode::E2e => "RUNNING E2E TESTS",
        TestMode::Visual => "RUNNING VISUAL REGRESSION TESTS",
        TestMode::Coverage => "RUNNING TESTS WITH COVERAGE",
        TestMode::Snapshot => "RUNNING SNAPSHOT TESTS",
    };

    if crate::output::is_json_mode() {
        let mode_str = match mode {
            TestMode::Unit => "unit",
            TestMode::E2e => "e2e",
            TestMode::Visual => "visual",
            TestMode::Coverage => "coverage",
            TestMode::Snapshot => "snapshot",
        };
        let res = match mode {
            TestMode::Unit => run_unit_tests(&cargo_args).await,
            TestMode::E2e => run_e2e_tests(&cargo_args).await,
            TestMode::Visual => run_visual_tests(&cargo_args).await,
            TestMode::Coverage => run_coverage_tests(&cargo_args).await,
            TestMode::Snapshot => run_snapshot_tests(&cargo_args).await,
        };
        crate::output::print_json(&serde_json::json!({
            "mode": mode_str,
            "ok": res.is_ok(),
            "cargo_args": cargo_args,
            "error": res.as_ref().err().map(ToString::to_string),
        }))?;
        return res;
    }

    println!("\x1b[1;36m╔═══════════════════════════════════════════════════╗\x1b[0m");
    println!("\x1b[1;36m║  {banner:^47}  ║\x1b[0m");
    println!("\x1b[1;36m╚═══════════════════════════════════════════════════╝\x1b[0m\n");

    match mode {
        TestMode::Unit => run_unit_tests(&cargo_args).await,
        TestMode::E2e => run_e2e_tests(&cargo_args).await,
        TestMode::Visual => run_visual_tests(&cargo_args).await,
        TestMode::Coverage => run_coverage_tests(&cargo_args).await,
        TestMode::Snapshot => run_snapshot_tests(&cargo_args).await,
    }
}

async fn run_unit_tests(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let json_mode = crate::output::is_json_mode();
    if !json_mode && !args.is_empty() {
        let display: Vec<&str> = args.iter().map(String::as_str).collect();
        println!("\x1b[90m  cargo test {}\x1b[0m\n", display.join(" "));
    }

    let status = tokio::process::Command::new("cargo")
        .arg("test")
        .args(args)
        .stdout(if json_mode {
            std::process::Stdio::null()
        } else {
            std::process::Stdio::inherit()
        })
        .status()
        .await?;

    if status.success() {
        if !json_mode {
            println!("\n\x1b[1;32m✔ All tests passed successfully!\x1b[0m");
        }
        Ok(())
    } else {
        Err(format!(
            "Tests failed with exit code: {}",
            status.code().unwrap_or(-1)
        )
        .into())
    }
}

async fn run_e2e_tests(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    println!("  \x1b[90mLooking for E2E tests in tests/e2e ...\x1b[0m\n");

    let e2e_file = std::path::Path::new("tests/e2e.rs");
    let e2e_main = std::path::Path::new("tests/e2e/main.rs");
    let e2e_dir = std::path::Path::new("tests/e2e");

    if !e2e_file.is_file() && !e2e_dir.is_dir() {
        println!("\x1b[33m⚠ No tests/e2e.rs or tests/e2e/ directory found.\x1b[0m");
        println!("  Create tests/e2e.rs (or tests/e2e/main.rs) with #[tokio::test] functions.");
        println!("  Use `TestClient` for HTTP assertions.\n");
        return Ok(());
    }

    let mut cmd_args = if e2e_file.is_file() || e2e_main.is_file() {
        vec!["--test".to_string(), "e2e".to_string()]
    } else {
        // Folder tests/e2e/*.rs without main.rs: run Cargo test filtered by `e2e`
        vec!["e2e".to_string()]
    };
    cmd_args.extend_from_slice(args);

    let status = tokio::process::Command::new("cargo")
        .arg("test")
        .args(&cmd_args)
        .status()
        .await?;

    if status.success() {
        println!("\n\x1b[1;32m✔ E2E tests passed!\x1b[0m");
        Ok(())
    } else {
        Err("E2E tests failed".into())
    }
}

async fn run_visual_tests(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    println!("  \x1b[90mLooking for visual regression tests ...\x1b[0m\n");

    let snapshot_dir = std::path::Path::new("tests/snapshots");
    if !snapshot_dir.exists() {
        std::fs::create_dir_all(snapshot_dir)?;
        println!("\x1b[33m⚠ Created tests/snapshots/ directory.\x1b[0m");
        println!("  Visual tests compare rendered HTML output against stored snapshots.");
        println!("  Use `insta::assert_snapshot!()` in your tests.\n");
    }

    let has_visual_feature = std::fs::read_to_string("Cargo.toml")
        .map(|s| s.contains("visual-tests"))
        .unwrap_or(false);

    let mut cmd_args = if has_visual_feature {
        vec!["--features".to_string(), "visual-tests".to_string()]
    } else {
        println!("  \x1b[90mNo `visual-tests` feature in Cargo.toml; filtering tests matching `visual`...\x1b[0m");
        if args.iter().any(|a| !a.starts_with('-')) {
            Vec::new()
        } else {
            vec!["visual".to_string()]
        }
    };
    cmd_args.extend_from_slice(args);

    let status = tokio::process::Command::new("cargo")
        .arg("test")
        .args(&cmd_args)
        .env("INSTA_UPDATE", "no")
        .status()
        .await?;

    if status.success() {
        println!("\n\x1b[1;32m✔ Visual regression tests passed!\x1b[0m");
        Ok(())
    } else {
        println!(
            "\n\x1b[33m⚠ Snapshots differ. Run `cargo insta review` to accept changes.\x1b[0m"
        );
        Err("Visual tests failed — snapshot mismatch".into())
    }
}

async fn run_coverage_tests(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    println!("  \x1b[90mRunning tests with coverage instrumentation...\x1b[0m\n");

    let llvm_cov = tokio::process::Command::new("cargo")
        .args(["llvm-cov", "--version"])
        .output()
        .await;

    if llvm_cov.is_ok_and(|o| o.status.success()) {
        let mut cmd_args = vec![
            "llvm-cov".to_string(),
            "--html".to_string(),
            "--output-dir".to_string(),
            "coverage".to_string(),
        ];
        cmd_args.extend_from_slice(args);

        let status = tokio::process::Command::new("cargo")
            .args(&cmd_args)
            .status()
            .await?;

        if status.success() {
            println!("\n\x1b[1;32m✔ Coverage report generated: coverage/html/index.html\x1b[0m");
            Ok(())
        } else {
            Err("Coverage run failed".into())
        }
    } else {
        eprintln!("  \x1b[31m✖ cargo-llvm-cov is not installed in PATH.\x1b[0m");
        eprintln!("    Install it with: cargo install cargo-llvm-cov");
        Err("`cargo-llvm-cov` is required for `yav test --coverage`".into())
    }
}

async fn run_snapshot_tests(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    println!("  \x1b[90mRunning snapshot tests via insta...\x1b[0m\n");

    let mut cmd_args = args.to_vec();
    // Filter to only snapshot tests if no filter given
    if !cmd_args.iter().any(|a| !a.starts_with('-')) {
        cmd_args.push("snapshot".to_string());
    }

    let status = tokio::process::Command::new("cargo")
        .arg("test")
        .args(&cmd_args)
        .env("INSTA_UPDATE", "no")
        .status()
        .await?;

    if status.success() {
        println!("\n\x1b[1;32m✔ Snapshot tests passed!\x1b[0m");
        Ok(())
    } else {
        println!("\n\x1b[33m⚠ Snapshots differ. Review with: cargo insta review\x1b[0m");
        Err("Snapshot tests failed".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_test_flags_unit() {
        let args: Vec<String> = vec![];
        let (mode, rest) = parse_test_flags(&args);
        assert_eq!(mode, TestMode::Unit);
        assert!(rest.is_empty());
    }

    #[test]
    fn test_parse_test_flags_e2e() {
        let args: Vec<String> = vec!["--e2e".into(), "--nocapture".into()];
        let (mode, rest) = parse_test_flags(&args);
        assert_eq!(mode, TestMode::E2e);
        assert_eq!(rest, vec!["--nocapture"]);
    }

    #[test]
    fn test_parse_test_flags_coverage() {
        let args: Vec<String> = vec!["--coverage".into(), "-p".into(), "yav-core".into()];
        let (mode, rest) = parse_test_flags(&args);
        assert_eq!(mode, TestMode::Coverage);
        assert_eq!(rest, vec!["-p", "yav-core"]);
    }

    #[test]
    fn test_parse_test_flags_affected_base_consumed() {
        let args: Vec<String> = vec!["--affected".into(), "--base".into(), "HEAD~1".into()];
        let (mode, rest) = parse_test_flags(&args);
        assert_eq!(mode, TestMode::Unit);
        assert!(!rest.iter().any(|a| a == "--base" || a == "HEAD~1"));
    }
}
