//! Development server (`yav dev`).
//!
//! Runs the application with live reload, watches source code and static assets,
//! and orchestrates incremental Tailwind CSS and Cargo recompilations.
//!
//! ## Incremental HMR
//!
//! When a `.rs` file changes, `yav dev` runs a single incremental `cargo build`
//! (avoiding redundant `cargo check` + `cargo build` + `cargo run` passes) and
//! sends a graceful shutdown signal before restarting the server binary. The
//! reload script uses **DOM morphing** instead of a full page reload, preserving
//! scroll position, focus state, and form inputs.

use crate::reload::ReloadServer;

use std::path::{Path, PathBuf};
use yav_build::{PackageYav, TailwindManager};

/// Classified file system change types.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    /// Rust source code or build configuration changed.
    pub rust_changed: bool,
    /// CSS stylesheets changed.
    pub css_changed: bool,
    /// Public static assets changed.
    pub public_changed: bool,
    /// The specific crate name that changed (if determinable from file path).
    pub changed_crate: Option<String>,
}

/// Classifies a list of changed file paths into reload/rebuild actions using default `public` dirs.
#[cfg_attr(not(test), allow(dead_code))]
pub fn classify_changes<'a>(paths: impl IntoIterator<Item = &'a Path>) -> ChangeSet {
    let default_public = [Path::new("public")];
    classify_changes_with_dirs(paths, &default_public, Path::new("public/styles.css"))
}

/// Classifies changed paths honoring configured static/public directories and CSS output path.
pub fn classify_changes_with_dirs<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    static_dirs: &[&Path],
    css_output: &Path,
) -> ChangeSet {
    let mut set = ChangeSet::default();
    let css_out_norm = css_output.to_string_lossy().replace('\\', "/");
    for path in paths {
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let path_norm = path.to_string_lossy().replace('\\', "/");
        let in_static_dir = static_dirs.iter().any(|dir| {
            let dir_name = dir.file_name().and_then(|s| s.to_str()).unwrap_or("");
            path.starts_with(dir)
                || (!dir_name.is_empty() && path.components().any(|c| c.as_os_str() == dir_name))
        });
        let is_generated_css =
            path_norm.ends_with(&css_out_norm) || (in_static_dir && file_name == "styles.css");

        if ext == "rs"
            || ext == "yavml"
            || ext == "yav"
            || ext == "rsx"
            || file_name == "Cargo.toml"
            || file_name == "Cargo.lock"
            || file_name == "package.yavml"
            || file_name == "package.yav"
            || file_name == "yav.toml"
        {
            set.rust_changed = true;
            // Detect which crate was modified from path components
            if set.changed_crate.is_none() {
                set.changed_crate = detect_crate_from_path(path);
            }
        } else if ext == "css" && !is_generated_css {
            set.css_changed = true;
        } else if in_static_dir && !is_generated_css {
            set.public_changed = true;
        }
    }
    set
}

/// Detect the workspace crate name from a changed file path.
///
/// Looks for patterns like `crates/<name>/src/...` or `src/...` (root crate).
fn detect_crate_from_path(path: &Path) -> Option<String> {
    let components: Vec<&str> = path
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .collect();
    // Pattern: crates/<crate-name>/src/...
    for (i, comp) in components.iter().enumerate() {
        if *comp == "crates" && i + 2 < components.len() && components[i + 2] == "src" {
            return Some(components[i + 1].to_string());
        }
    }
    // Pattern: src/... in root crate — use Cargo.toml package name
    if components.contains(&"src") {
        if let Ok(content) = std::fs::read_to_string("Cargo.toml") {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("name =") {
                    if let Some(val) = trimmed.split('=').nth(1) {
                        return Some(val.trim().trim_matches('"').trim_matches('\'').to_string());
                    }
                }
            }
        }
    }
    None
}

fn spawn_server(port: u16, reload_port: u16) -> std::io::Result<tokio::process::Child> {
    let mut cmd = tokio::process::Command::new("cargo");
    cmd.arg("run")
        .env("PORT", port.to_string())
        .env("YAV_DEV", "1")
        .env("YAV_RELOAD_PORT", reload_port.to_string());

    #[cfg(unix)]
    {
        cmd.process_group(0);
    }

    cmd.spawn()
}

async fn kill_server_child(mut child: tokio::process::Child) {
    #[cfg(windows)]
    {
        if let Some(pid) = child.id() {
            // Under Windows, cargo run spawns target\debug\app.exe as a child process.
            // Using taskkill /PID {pid} /T /F terminates the entire process tree so port 3000 is cleanly released.
            let _ = tokio::process::Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .output()
                .await;
        }
    }

    #[cfg(unix)]
    {
        if let Some(pid) = child.id() {
            // On Unix (Linux and macOS), cargo run spawns target/debug/app as a child process.
            // Sending signals to the negative PID (-pid) signals the entire process group,
            // ensuring both cargo and the compiled server process terminate cleanly so port 3000 is released.
            let _ = tokio::process::Command::new("kill")
                .args(["-TERM", &format!("-{}", pid)])
                .output()
                .await;
            let _ = tokio::process::Command::new("pkill")
                .args(["-TERM", "-P", &pid.to_string()])
                .output()
                .await;
            let timeout_ms: u64 = std::env::var("YAV_DEV_SHUTDOWN_TIMEOUT_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(2_000)
                .clamp(100, 30_000);
            let deadline =
                tokio::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
            loop {
                if let Ok(Some(_)) = child.try_wait() {
                    return;
                }
                if tokio::time::Instant::now() >= deadline {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            let _ = tokio::process::Command::new("kill")
                .args(["-9", &format!("-{}", pid)])
                .output()
                .await;
            let _ = tokio::process::Command::new("pkill")
                .args(["-9", "-P", &pid.to_string()])
                .output()
                .await;
        }
    }

    let _ = child.kill().await;
}

fn is_port_available(host: &str, port: u16) -> bool {
    let check_host = if host == "0.0.0.0" { "127.0.0.1" } else { host };
    std::net::TcpListener::bind((check_host, port)).is_ok()
}

fn find_available_port(host: &str, start_port: u16) -> (u16, bool) {
    if is_port_available(host, start_port) {
        return (start_port, false);
    }
    for offset in 1..=20u16 {
        // Use checked_add to avoid overflow panic when start_port is near u16::MAX
        let Some(candidate) = start_port.checked_add(offset) else {
            break;
        };
        if is_port_available(host, candidate) {
            return (candidate, true);
        }
    }
    (start_port, false)
}

async fn wait_for_server_ready(port: u16, max_duration: std::time::Duration) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed() < max_duration {
        if tokio::net::TcpStream::connect(format!("127.0.0.1:{port}"))
            .await
            .is_ok()
        {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
    false
}

/// Validate `package.yavml`, Tailwind CSS (if enabled), and run `cargo check --all-targets`
/// without starting the live-reload server or binding an HTTP port.
pub async fn run_check_only() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = match PackageYav::discover() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("\n\x1b[1;31m✖ Error in package.yavml:\x1b[0m\n  {e}\n");
            return Err(format!("package.yavml validation failed: {e}").into());
        }
    };
    let config = manifest.to_config();
    println!("\n  \x1b[1;36myav dev --check-only\x1b[0m \x1b[90m— Static Verification\x1b[0m\n");
    println!("\x1b[32m  ✓ package.yavml valid\x1b[0m");

    if config.tailwind.enabled {
        let input_css = Path::new(&config.tailwind.input_css);
        let output_css = Path::new(&config.tailwind.output_css);
        if input_css.is_file() {
            let mgr = TailwindManager::new(&config.tailwind.version);
            if mgr.is_cached() {
                let mut content_paths: Vec<&Path> = vec![Path::new("src")];
                let public_dir = PathBuf::from(&config.build.public_dir);
                content_paths.push(public_dir.as_path());
                mgr.run_build(input_css, output_css, &content_paths, false)
                    .await
                    .map_err(|e| format!("Tailwind check failed: {e}"))?;
                println!(
                    "\x1b[32m  ✓ Tailwind CSS compiled ({})\x1b[0m",
                    output_css.display()
                );
            } else {
                println!("\x1b[33m  ! Tailwind binary not cached; skipped CSS check\x1b[0m");
            }
        }
    }

    let status = tokio::process::Command::new("cargo")
        .args(["check", "--workspace", "--all-targets"])
        .status()
        .await
        .map_err(|e| format!("Failed to invoke cargo check: {e}"))?;
    if !status.success() {
        return Err(format!("cargo check failed with status {status}").into());
    }
    println!("\x1b[32m  ✓ cargo check --workspace --all-targets passed\x1b[0m\n");
    Ok(())
}

/// Executes the `yav dev` command.
pub async fn run(cli_port: u16) -> Result<(), Box<dyn std::error::Error>> {
    // 1. Load configuration from package.yavml (or package.yav / yav.toml)
    let manifest = match PackageYav::discover() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("\n\x1b[1;31m✖ Error in package.yavml:\x1b[0m\n  {e}\n");
            return Err(
                format!("Cannot start dev server: package.yavml has syntax errors: {e}").into(),
            );
        }
    };
    let config = manifest.to_config();

    let mut server_port = if cli_port != 3000 {
        cli_port
    } else {
        config.server.port
    };

    let initial_port = server_port;
    let (available_port, changed) = find_available_port(&config.server.host, initial_port);
    if changed {
        println!("\x1b[33m  ! Port {initial_port} is in use, switched to {available_port}\x1b[0m");
        server_port = available_port;
    }

    println!("\n  \x1b[1;36myav dev\x1b[0m \x1b[90m— Development Server\x1b[0m\n");

    // Passive, non-blocking update check (caches for 24h, never auto-updates)
    tokio::spawn(async {
        if let Some(notice) = check_for_update_notification().await {
            println!("{notice}");
        }
    });

    // 2. Start Live Reload SSE Server. Keep an explicit cloneable shutdown
    // handle so the main loop can stop it without owning the whole server.
    let (reload_server, reload_port) = ReloadServer::start(35729).await?;
    let reload_shutdown = reload_server.shutdown_handle();
    println!("\x1b[90m  ● Live reload active (port {reload_port})\x1b[0m");

    let mut watch_static_dirs: Vec<PathBuf> = vec![PathBuf::from(&config.build.public_dir)];
    for d in &manifest.assets.static_dirs {
        let p = PathBuf::from(d);
        if !watch_static_dirs.contains(&p) {
            watch_static_dirs.push(p);
        }
    }

    // 3. Initial Tailwind compile if enabled
    let tailwind_mgr = if config.tailwind.enabled {
        let mgr = TailwindManager::new(&config.tailwind.version);
        let input_css = Path::new(&config.tailwind.input_css);
        let output_css = Path::new(&config.tailwind.output_css);

        if input_css.is_file() {
            match crate::tailwind_setup::ensure_tailwind_in_dev(&mgr).await {
                Ok(true) => {}
                Ok(false) | Err(_) => {
                    eprintln!("\x1b[33m  ! Tailwind CSS binary unavailable. CSS will not be compiled.\x1b[0m");
                    eprintln!("\x1b[90m    The server will start without Tailwind. Fix the error above to enable CSS.\x1b[0m");
                }
            }
            if mgr.is_cached() {
                let spinner = crate::spinner::Spinner::start("Compiling initial Tailwind CSS");
                let start = std::time::Instant::now();
                let mut content_paths: Vec<&Path> = vec![Path::new("src")];
                for dir in &watch_static_dirs {
                    content_paths.push(dir.as_path());
                }
                if let Err(e) = mgr
                    .run_build(input_css, output_css, &content_paths, false)
                    .await
                {
                    spinner.finish_with_warning(format!("Tailwind initial build warning: {e}"));
                } else {
                    spinner.finish_with_success(format!(
                        "Initial CSS compiled to {} in {:.0?}",
                        output_css.display(),
                        start.elapsed()
                    ));
                }
            }
        }
        Some(mgr)
    } else {
        None
    };

    // 4. Start child application server
    println!("\x1b[34m  ● Building & starting application server (port {server_port})...\x1b[0m\n");
    let mut server_child: Option<tokio::process::Child> = match spawn_server(
        server_port,
        reload_port,
    ) {
        Ok(child) => {
            let ready_host = config.server.host.clone();
            tokio::spawn(async move {
                let addr = format!("{ready_host}:{server_port}");
                for _ in 0..600 {
                    if tokio::net::TcpStream::connect(&addr).await.is_ok() {
                        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                        println!();
                        println!(
                            "  \x1b[1;32m┌──────────────────────────────────────────────┐\x1b[0m"
                        );
                        println!(
                                "  \x1b[1;32m│\x1b[0m  Server ready! Open in your browser:         \x1b[1;32m│\x1b[0m"
                            );
                        println!("  \x1b[1;32m│\x1b[0m  ➜  \x1b[1;36mhttp://{addr}\x1b[0m");
                        println!(
                            "  \x1b[1;32m└──────────────────────────────────────────────┘\x1b[0m"
                        );
                        println!();
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                }
            });
            Some(child)
        }
        Err(e) => {
            eprintln!("\x1b[31m✖ Failed to spawn cargo run: {e}\x1b[0m");
            None
        }
    };

    // 5. Setup file system watcher
    let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<PathBuf>>();
    let mut debouncer = notify_debouncer_mini::new_debouncer(
        std::time::Duration::from_millis(300),
        move |res: notify_debouncer_mini::DebounceEventResult| {
            if let Ok(events) = res {
                let paths: Vec<PathBuf> = events.into_iter().map(|e| e.path).collect();
                let _ = event_tx.send(paths);
            }
        },
    )?;

    if Path::new("src").is_dir() {
        debouncer
            .watcher()
            .watch(Path::new("src"), notify::RecursiveMode::Recursive)?;
        println!("\x1b[90m  ● Watching src/ for changes\x1b[0m");
    }
    for dir in &watch_static_dirs {
        if dir.is_dir() {
            debouncer
                .watcher()
                .watch(dir, notify::RecursiveMode::Recursive)?;
            println!("\x1b[90m  ● Watching {}/ for changes\x1b[0m", dir.display());
        }
    }
    if Path::new("package.yavml").is_file() {
        debouncer.watcher().watch(
            Path::new("package.yavml"),
            notify::RecursiveMode::NonRecursive,
        )?;
    } else if Path::new("package.yav").is_file() {
        debouncer.watcher().watch(
            Path::new("package.yav"),
            notify::RecursiveMode::NonRecursive,
        )?;
    } else if Path::new("yav.toml").is_file() {
        debouncer
            .watcher()
            .watch(Path::new("yav.toml"), notify::RecursiveMode::NonRecursive)?;
    }

    // Watch Cargo.toml and Cargo.lock for dependency changes
    if Path::new("Cargo.toml").is_file() {
        debouncer
            .watcher()
            .watch(Path::new("Cargo.toml"), notify::RecursiveMode::NonRecursive)?;
    }
    if Path::new("Cargo.lock").is_file() {
        debouncer
            .watcher()
            .watch(Path::new("Cargo.lock"), notify::RecursiveMode::NonRecursive)?;
    }

    println!("\x1b[90m(Press Ctrl+C to terminate development server)\x1b[0m\n");

    // 6. Main async event loop
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                println!("\n\x1b[33m  Shutting down dev server...\x1b[0m");
                if !reload_shutdown.is_shutdown() {
                    reload_shutdown.shutdown();
                }
                if let Some(child) = server_child.take() {
                    kill_server_child(child).await;
                }
                break;
            }
            changed_paths = event_rx.recv() => {
                let paths = match changed_paths {
                    Some(p) => p,
                    None => break,
                };

                let ref_paths: Vec<&Path> = paths.iter().map(|p| p.as_path()).collect();
                let static_refs: Vec<&Path> = watch_static_dirs.iter().map(PathBuf::as_path).collect();
                let changes = classify_changes_with_dirs(
                    ref_paths,
                    &static_refs,
                    Path::new(&config.tailwind.output_css),
                );

                if changes.rust_changed {
                    let is_manifest_change = paths.iter().any(|p| {
                        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                        fname == "package.yavml" || fname == "package.yav" || fname == "yav.toml"
                    });

                    if is_manifest_change {
                        match PackageYav::discover() {
                            Ok(_) => {
                                println!("\x1b[32m✔ package.yavml is valid\x1b[0m");
                                reload_server.notify_clear_error();
                            }
                            Err(e) => {
                                eprintln!("\n\x1b[1;31m✖ Syntax error in package.yavml:\x1b[0m\n  {e}\n");
                                reload_server.notify_error(format!("package.yavml syntax error:\n{e}"));
                                continue;
                            }
                        }
                    }

                    // Rebuild Tailwind CSS only when template/source files changed and input CSS exists
                    let has_template_or_code_edit = paths.iter().any(|p| {
                        matches!(
                            p.extension().and_then(|s| s.to_str()),
                            Some("rs" | "yav" | "rsx" | "html")
                        )
                    });
                    if has_template_or_code_edit {
                        if let Some(ref mgr) = tailwind_mgr {
                            let input_css = Path::new(&config.tailwind.input_css);
                            if input_css.is_file() {
                                let output_css = Path::new(&config.tailwind.output_css);
                                let mut content_paths: Vec<&Path> = vec![Path::new("src")];
                                for dir in &watch_static_dirs {
                                    content_paths.push(dir.as_path());
                                }
                                if let Err(e) =
                                    mgr.run_build(input_css, output_css, &content_paths, false).await
                                {
                                    eprintln!("\x1b[33m! Tailwind compilation warning: {e}\x1b[0m");
                                }
                            }
                        }
                    }

                    println!("\x1b[33m  ➜  Code modified. Building...\x1b[0m");

                    // Run a single `cargo build` (avoiding redundant `cargo check` + `cargo build` + `cargo run`)
                    // and propagate build failures instead of restarting a stale binary.
                    let build_result = tokio::process::Command::new("cargo")
                        .args(["build", "--color=never"])
                        .output()
                        .await;
                    match build_result {
                        Ok(build_out) if build_out.status.success() => {}
                        Ok(build_out) => {
                            let stderr = String::from_utf8_lossy(&build_out.stderr).trim().to_string();
                            eprintln!("\n\x1b[31m✖ Compiler error:\x1b[0m\n{stderr}\n");
                            reload_server.notify_error(stderr);
                            continue;
                        }
                        Err(e) => {
                            eprintln!("\n\x1b[31m✖ Failed to invoke cargo build:\x1b[0m {e}\n");
                            reload_server.notify_error(format!("Failed to invoke cargo build: {e}"));
                            continue;
                        }
                    }

                    if let Some(old) = server_child.take() {
                        kill_server_child(old).await;
                    }

                    match spawn_server(server_port, reload_port) {
                        Ok(new_child) => {
                            server_child = Some(new_child);
                            if wait_for_server_ready(server_port, std::time::Duration::from_secs(90)).await {
                                println!("\x1b[32m✔ Server ready!\x1b[0m");
                                reload_server.notify_clear_error();
                                reload_server.notify_reload();
                            } else {
                                eprintln!("\x1b[33m! Server did not respond within 90s\x1b[0m");
                            }
                        }
                        Err(e) => {
                            eprintln!("\x1b[31m✖ Failed to restart server: {e}\x1b[0m");
                            reload_server.notify_error(format!("Failed to spawn cargo run: {e}"));
                        }
                    }
                } else if changes.css_changed {
                    if let Some(ref mgr) = tailwind_mgr {
                        let spinner = crate::spinner::Spinner::start("Stylesheet modified. Rebuilding Tailwind CSS");
                        let input_css = Path::new(&config.tailwind.input_css);
                        let output_css = Path::new(&config.tailwind.output_css);
                        let mut content_paths: Vec<&Path> = vec![Path::new("src")];
                        for dir in &watch_static_dirs {
                            content_paths.push(dir.as_path());
                        }
                        match mgr.run_build(input_css, output_css, &content_paths, false).await {
                            Ok(()) => {
                                spinner.finish_with_success("Tailwind CSS rebuilt! Hot swapping stylesheets...");
                                reload_server.notify_clear_error();
                                reload_server.notify_css_reload(&config.tailwind.output_css);
                            }
                            Err(e) => {
                                spinner.finish_with_error(format!("Tailwind build failed: {e}"));
                                reload_server.notify_error(format!("Tailwind build error: {e}"));
                            }
                        }
                    }
                } else if changes.public_changed {
                    println!("\x1b[35m  ➜  Static asset modified. Reloading browser...\x1b[0m");
                    reload_server.notify_reload();
                }
            }
            status = async {
                match server_child.as_mut() {
                    Some(child) => child.wait().await,
                    None => std::future::pending().await,
                }
            } => {
                server_child = None;
                match status {
                    Ok(exit_status) => {
                        eprintln!("\x1b[33m! Application server exited with: {exit_status}\x1b[0m");
                        if !exit_status.success() {
                            reload_server.notify_error(format!("Application process exited with status: {exit_status}"));
                        }
                        println!("\x1b[90mWaiting for file changes to restart...\x1b[0m");
                    }
                    Err(e) => {
                        eprintln!("\x1b[31m✖ Error in child server process: {e}\x1b[0m");
                    }
                }
            }
        }
    }

    Ok(())
}

const UPDATE_CHECK_TTL_SECS: u64 = 24 * 60 * 60;

fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn update_cache_path() -> Option<PathBuf> {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));

    home.map(|h| {
        PathBuf::from(h)
            .join(".yav")
            .join("cache")
            .join("update-check.json")
    })
}

fn parse_cached_update_json(raw: &str, now_secs: u64) -> Option<String> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let checked_at = val.get("checked_at")?.as_u64()?;
    if now_secs.saturating_sub(checked_at) > UPDATE_CHECK_TTL_SECS {
        return None;
    }
    let latest = val.get("latest")?.as_str()?.trim();
    if latest.is_empty() {
        return None;
    }
    Some(latest.to_string())
}

fn write_cached_update_json(path: &Path, latest: &str, now_secs: u64) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = serde_json::json!({
        "checked_at": now_secs,
        "latest": latest,
    });
    if let Ok(serialized) = serde_json::to_string(&payload) {
        let _ = std::fs::write(path, serialized);
    }
}

fn format_update_notice(current: &str, latest: &str) -> String {
    format!(
        "\x1b[33m  ℹ Update available:\x1b[0m yav-cli \x1b[90m{current}\x1b[0m → \x1b[1;32m{latest}\x1b[0m \x1b[90m(run `yav update` to upgrade)\x1b[0m"
    )
}

fn update_notifier_disabled() -> bool {
    std::env::var_os("CI").is_some()
        || std::env::var("YAV_NO_UPDATE_NOTIFIER")
            .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// Checks crates.io at most once every 24h and formats a passive update notice if newer.
async fn check_for_update_notification() -> Option<String> {
    if update_notifier_disabled() {
        return None;
    }

    let now = now_unix_secs();
    let cache_path = update_cache_path();
    let cached = cache_path
        .as_deref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| parse_cached_update_json(&raw, now));

    let latest = match cached {
        Some(ver) => ver,
        None => {
            let fetched = crate::update_cmd::fetch_latest_crate_version("yav-cli").await?;
            if let Some(ref path) = cache_path {
                write_cached_update_json(path, &fetched, now);
            }
            fetched
        }
    };

    if crate::update_cmd::is_newer_version(crate::update_cmd::CURRENT_CLI_VERSION, &latest) {
        Some(format_update_notice(
            crate::update_cmd::CURRENT_CLI_VERSION,
            &latest,
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_classify_changes() {
        let rs_path = Path::new("src/main.rs");
        let toml_path = Path::new("yav.toml");
        let css_path = Path::new("src/styles/app.css");
        let public_img = Path::new("public/img/logo.png");

        let c1 = classify_changes([rs_path]);
        assert!(c1.rust_changed);
        assert!(!c1.css_changed);
        assert!(!c1.public_changed);

        let c2 = classify_changes([css_path]);
        assert!(!c2.rust_changed);
        assert!(c2.css_changed);
        assert!(!c2.public_changed);

        let c3 = classify_changes([public_img]);
        assert!(!c3.rust_changed);
        assert!(!c3.css_changed);
        assert!(c3.public_changed);

        let c4 = classify_changes([toml_path]);
        assert!(c4.rust_changed);

        // Generated Tailwind output in public/styles.css must NOT trigger css_changed loop
        let generated_css = Path::new("public/styles.css");
        let c5 = classify_changes([generated_css]);
        assert!(!c5.css_changed);
        assert!(!c5.public_changed);
    }

    #[test]
    fn test_detect_crate_from_path() {
        let path = Path::new("crates/yav-server/src/app.rs");
        assert_eq!(detect_crate_from_path(path), Some("yav-server".to_string()));

        let path2 = Path::new("crates/yav-core/src/lib.rs");
        assert_eq!(detect_crate_from_path(path2), Some("yav-core".to_string()));

        // Public assets should return None
        let path3 = Path::new("public/logo.png");
        assert_eq!(detect_crate_from_path(path3), None);
    }

    #[test]
    fn test_classify_changes_detects_crate() {
        let path = Path::new("crates/yav-ui/src/components/button.rs");
        let changes = classify_changes([path]);
        assert!(changes.rust_changed);
        assert_eq!(changes.changed_crate, Some("yav-ui".to_string()));
    }

    #[test]
    fn test_update_cache_freshness_and_notice_formatting() {
        let now = 1_700_000_000u64;
        let fresh = format!(r#"{{"checked_at":{},"latest":"0.9.9"}}"#, now - 3600);
        assert_eq!(
            parse_cached_update_json(&fresh, now),
            Some("0.9.9".to_string())
        );

        let stale = format!(
            r#"{{"checked_at":{},"latest":"0.9.9"}}"#,
            now - UPDATE_CHECK_TTL_SECS - 10
        );
        assert_eq!(parse_cached_update_json(&stale, now), None);

        let notice = format_update_notice("0.2.2", "0.2.3");
        assert!(notice.contains("Update available"));
        assert!(notice.contains("0.2.2"));
        assert!(notice.contains("0.2.3"));
        assert!(notice.contains("yav update"));
    }
}
