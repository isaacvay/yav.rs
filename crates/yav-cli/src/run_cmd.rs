//! `yav run <script>` — Execute custom named scripts defined in `package.yavml`.
//!
//! Provides the equivalent of `npm run <script>` or `cargo run --bin` for Yav projects.

use std::process::{Command, ExitStatus};
use yav_build::manifest::PackageYav;

fn load_dotenv_vars() -> Vec<(String, String)> {
    let mut vars = Vec::new();
    let Ok(content) = std::fs::read_to_string(".env") else {
        return vars;
    };
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let clean_line = trimmed.strip_prefix("export ").unwrap_or(trimmed).trim();
        if let Some((key, raw_val)) = clean_line.split_once('=') {
            let k = key.trim();
            if k.is_empty() || std::env::var_os(k).is_some() {
                continue;
            }
            let valid_key = k.bytes().enumerate().all(|(i, b)| {
                b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit())
            });
            if !valid_key {
                continue;
            }
            let v_trim = raw_val.trim();
            let val = if let Some(q) = v_trim.chars().next().filter(|&c| c == '"' || c == '\'') {
                if let Some(end) = v_trim[q.len_utf8()..].find(q) {
                    v_trim[q.len_utf8()..q.len_utf8() + end].to_string()
                } else {
                    v_trim.to_string()
                }
            } else {
                v_trim
                    .split('#')
                    .next()
                    .unwrap_or(v_trim)
                    .trim()
                    .to_string()
            };
            vars.push((k.to_string(), val));
        }
    }
    vars
}

/// Execute a named script defined in `package.yavml`.
///
/// **Security:** The script template from `package.yavml` is executed via the
/// system shell (`sh -c` on Unix, `cmd /C` on Windows). User-provided `args`
/// are shell-escaped before being appended to prevent command injection.
/// Only the script template itself (which is trusted, being part of the
/// project manifest) is passed unescaped to the shell.
pub fn run(script: &str, args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let manifest = PackageYav::discover().unwrap_or_default();

    if let Some(cmd_template) = manifest.scripts.get(script) {
        #[cfg(target_os = "windows")]
        for arg in args {
            validate_windows_arg(arg).map_err(|msg| -> Box<dyn std::error::Error> {
                format!("Refusing unsafe argument for cmd.exe ({msg}): {arg}").into()
            })?;
        }
        // Shell-escape user-provided args to prevent injection.
        // Each arg is quoted so shell metacharacters are treated literally.
        let escaped_args: Vec<String> = args.iter().map(|a| shell_escape_arg(a)).collect();
        let display_args = escaped_args.join(" ");

        println!("\x1b[36m> {} {}\x1b[0m", cmd_template, display_args);

        let full_cmd = if escaped_args.is_empty() {
            cmd_template.clone()
        } else {
            format!("{} {}", cmd_template, display_args)
        };
        let dotenv = load_dotenv_vars();

        #[cfg(target_os = "windows")]
        let status = Command::new("cmd")
            .args(["/C", &full_cmd])
            .envs(dotenv)
            .status()?;

        #[cfg(not(target_os = "windows"))]
        let status = Command::new("sh")
            .args(["-c", &full_cmd])
            .envs(dotenv)
            .status()?;

        handle_exit_status(status);
        Ok(())
    } else {
        eprintln!("\n\x1b[1;31m❌ Script not found: \"{}\"\x1b[0m\n", script);
        if manifest.scripts.is_empty() {
            eprintln!("No scripts configured in [scripts] section of package.yavml.");
        } else {
            eprintln!("Available scripts in package.yavml:");
            for (name, command) in &manifest.scripts {
                eprintln!("  \x1b[1;32m{:<12}\x1b[0m \x1b[90m{}\x1b[0m", name, command);
            }
            eprintln!();
        }
        std::process::exit(1);
    }
}

/// Reject arguments containing `cmd.exe` metacharacters that cannot be safely
/// neutralized inside double quotes (`^` is literal inside `"..."` in `cmd.exe`,
/// and `%VAR%` / `!VAR!` are still expanded).
#[cfg(any(target_os = "windows", test))]
fn validate_windows_arg(arg: &str) -> Result<(), &'static str> {
    if arg.chars().any(|c| {
        matches!(
            c,
            '"' | '%' | '!' | '^' | '&' | '|' | '<' | '>' | '\r' | '\n' | '\0'
        )
    }) {
        return Err("contains disallowed cmd.exe metacharacter");
    }
    Ok(())
}

/// Shell-escape a single argument so it is treated literally by `sh -c` / `cmd /C`.
///
/// On Unix: wraps in single quotes and escapes any embedded single quotes
/// via the standard `'\''` sequence.
///
/// On Windows: pairs with [`validate_windows_arg`] (which rejects quotes,
/// `%`/`!` expansion, `^`, `&`, `|`, `<`, `>`, CR/LF, and NUL) and wraps
/// remaining arguments in double quotes.
fn shell_escape_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".to_string();
    }

    // If the arg contains no shell metacharacters, it's safe unquoted.
    let safe_chars = arg
        .chars()
        .all(|c| c.is_alphanumeric() || c == '-' || c == '_' || c == '.' || c == '/' || c == '\\');
    if safe_chars {
        return arg.to_string();
    }

    #[cfg(target_os = "windows")]
    {
        // `run()` validates Windows args before invoking cmd.exe; strip any
        // residual control/quote characters so direct callers cannot break out.
        let sanitized: String = arg
            .chars()
            .filter(|&c| {
                !matches!(
                    c,
                    '"' | '%' | '!' | '^' | '&' | '|' | '<' | '>' | '\r' | '\n' | '\0'
                )
            })
            .collect();
        format!("\"{sanitized}\"")
    }

    #[cfg(not(target_os = "windows"))]
    {
        // Unix sh: wrap in single quotes, escape embedded single quotes.
        let escaped = arg.replace('\'', "'\\''");
        format!("'{escaped}'")
    }
}

fn handle_exit_status(status: ExitStatus) {
    if !status.success() {
        if let Some(code) = status.code() {
            std::process::exit(code);
        } else {
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_script_resolution_from_manifest() {
        let manifest = PackageYav::default();
        assert!(manifest.scripts.contains_key("dev"));
        assert!(manifest.scripts.contains_key("build"));
        assert!(manifest.scripts.contains_key("test"));
    }

    #[test]
    fn test_shell_escape_arg_safe_chars() {
        assert_eq!(shell_escape_arg("hello"), "hello");
        assert_eq!(shell_escape_arg("file.txt"), "file.txt");
        assert_eq!(shell_escape_arg("src/main.rs"), "src/main.rs");
    }

    #[test]
    fn test_shell_escape_arg_empty() {
        assert_eq!(shell_escape_arg(""), "\"\"");
    }

    #[test]
    fn test_shell_escape_arg_injection_attempt() {
        // This payload would break out of the command if not properly escaped.
        let payload = "foo; rm -rf /";
        let escaped = shell_escape_arg(payload);
        // On Unix, the entire payload should be inside single quotes.
        #[cfg(not(target_os = "windows"))]
        {
            assert!(escaped.starts_with('\''));
            assert!(escaped.ends_with('\''));
            assert!(!escaped.contains("; rm"));
        }
        // On Windows, it should be inside double quotes.
        #[cfg(target_os = "windows")]
        {
            assert!(escaped.starts_with('"'));
            assert!(escaped.ends_with('"'));
        }
    }

    #[test]
    fn test_shell_escape_arg_backticks() {
        let payload = "`whoami`";
        let escaped = shell_escape_arg(payload);
        // The backticks must be inside quotes, not bare.
        assert!(
            escaped.starts_with('\'') || escaped.starts_with('"'),
            "Backticks should be quoted: got {escaped}"
        );
    }
}
