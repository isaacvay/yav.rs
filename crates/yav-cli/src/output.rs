//! Adaptive terminal styling and structured `--json` output helpers for `yav-cli`.
//!
//! Honors `--json`, `NO_COLOR`, `CI`, `TERM=dumb`, and non-interactive stdout/stderr
//! pipes so scripts, CI pipelines, and automated agents always receive clean output.

use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

static JSON_MODE: AtomicBool = AtomicBool::new(false);

/// Enable or disable global `--json` output mode for the current CLI invocation.
pub fn set_json_mode(enabled: bool) {
    JSON_MODE.store(enabled, Ordering::Relaxed);
}

/// Returns `true` when `--json` was supplied on the command line.
#[must_use]
pub fn is_json_mode() -> bool {
    JSON_MODE.load(Ordering::Relaxed)
}

/// Determine whether ANSI colors should be emitted for an interactive terminal.
#[must_use]
pub fn should_use_color() -> bool {
    if is_json_mode() || !std::io::stdout().is_terminal() {
        return false;
    }
    if std::env::var_os("NO_COLOR").is_some() {
        return false;
    }
    if std::env::var("CI").is_ok_and(|v| !v.is_empty() && v != "0" && v != "false") {
        return false;
    }
    if std::env::var("TERM").is_ok_and(|t| t.eq_ignore_ascii_case("dumb")) {
        return false;
    }
    true
}

/// Wrap `text` in an ANSI style sequence only when interactive color output is allowed.
#[must_use]
pub fn style(code: &str, text: &str) -> String {
    if should_use_color() {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// Emit a JSON value cleanly to stdout (pretty-printed for readability).
pub fn print_json<T: Serialize>(value: &T) -> Result<(), Box<dyn std::error::Error>> {
    let encoded = serde_json::to_string_pretty(value)?;
    println!("{encoded}");
    Ok(())
}

/// Check pure color-policy logic without depending on process TTY state (unit-testable).
#[cfg(test)]
fn color_allowed(
    json: bool,
    is_tty: bool,
    no_color: bool,
    ci: Option<&str>,
    term: Option<&str>,
) -> bool {
    if json || !is_tty || no_color {
        return false;
    }
    if ci.is_some_and(|v| !v.is_empty() && v != "0" && v != "false") {
        return false;
    }
    if term.is_some_and(|t| t.eq_ignore_ascii_case("dumb")) {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_policy_respects_json_no_color_ci_term_and_tty() {
        assert!(color_allowed(
            false,
            true,
            false,
            None,
            Some("xterm-256color")
        ));
        assert!(!color_allowed(
            true,
            true,
            false,
            None,
            Some("xterm-256color")
        ));
        assert!(!color_allowed(
            false,
            false,
            false,
            None,
            Some("xterm-256color")
        ));
        assert!(!color_allowed(
            false,
            true,
            true,
            None,
            Some("xterm-256color")
        ));
        assert!(!color_allowed(
            false,
            true,
            false,
            Some("true"),
            Some("xterm")
        ));
        assert!(color_allowed(
            false,
            true,
            false,
            Some("false"),
            Some("xterm")
        ));
        assert!(!color_allowed(false, true, false, None, Some("dumb")));
    }
}
