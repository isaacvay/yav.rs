//! Idempotent source rewrite and audit passes (`yav rewrite --pass <name>`).
//!
//! Helps Yav.rs applications migrate cleanly across versions and enforce strict
//! CSP / DOM safety conventions without external Node.js codemod runners.

use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, ValueEnum};
use serde::Serialize;

use crate::output;

/// Available idempotent codemod/audit passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum RewritePass {
    /// Detect (and with `--write`, comment out) external CDN tags incompatible with strict CSP
    NoCdnCsp,
    /// Flag deprecated `document.execCommand(` calls in favor of the Selection/Range API
    SafeDom,
    /// Audit explicit `escape_url_allow_protocol_relative` usages
    EscapeUrlStrict,
    /// Run every available pass
    All,
}

impl RewritePass {
    fn as_str(self) -> &'static str {
        match self {
            Self::NoCdnCsp => "no-cdn-csp",
            Self::SafeDom => "safe-dom",
            Self::EscapeUrlStrict => "escape-url-strict",
            Self::All => "all",
        }
    }
}

/// CLI arguments for `yav rewrite`.
#[derive(Args, Debug, Clone)]
pub struct RewriteArgs {
    /// Pass to execute
    #[arg(long, value_enum, default_value_t = RewritePass::All)]
    pub pass: RewritePass,

    /// Fail with a non-zero exit code if findings exist (default in CI)
    #[arg(long)]
    pub check: bool,

    /// Apply safe, deterministic, idempotent edits in place
    #[arg(long, conflicts_with = "check")]
    pub write: bool,

    /// Target directory to scan (defaults to `.`)
    #[arg(long, default_value = ".")]
    pub path: PathBuf,
}

/// Single finding emitted by a rewrite pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RewriteFinding {
    pub pass: &'static str,
    pub file: String,
    pub line: usize,
    pub message: String,
    pub auto_fixable: bool,
}

/// Outcome of running [`scan_and_rewrite`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct RewriteReport {
    pub findings: Vec<RewriteFinding>,
    pub files_modified: usize,
}

fn should_skip_dir(name: &str) -> bool {
    matches!(
        name,
        ".git" | "target" | "node_modules" | "dist" | ".yav" | "playwright-report" | "test-results"
    )
}

fn is_scannable_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("rs" | "yav" | "rsx" | "html" | "js" | "css")
    )
}

fn collect_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !should_skip_dir(&name) {
                    stack.push(p);
                }
            } else if meta.is_file() && is_scannable_file(&p) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn passes_for(pass: RewritePass) -> &'static [RewritePass] {
    match pass {
        RewritePass::NoCdnCsp => &[RewritePass::NoCdnCsp],
        RewritePass::SafeDom => &[RewritePass::SafeDom],
        RewritePass::EscapeUrlStrict => &[RewritePass::EscapeUrlStrict],
        RewritePass::All => &[
            RewritePass::NoCdnCsp,
            RewritePass::SafeDom,
            RewritePass::EscapeUrlStrict,
        ],
    }
}

fn is_external_cdn_line(line: &str) -> bool {
    let t = line.trim();
    if t.starts_with("//") || t.starts_with("<!--") || t.starts_with("/*") || t.starts_with('*') {
        return false;
    }
    let has_tag = t.contains("<script") || t.contains("<link") || t.contains("@import");
    has_tag
        && (t.contains("https://cdn.tailwindcss.com")
            || t.contains("https://fonts.googleapis.com")
            || t.contains("https://fonts.gstatic.com"))
}

/// Scan `root` using `pass`, optionally applying safe idempotent rewrites when `write` is `true`.
pub fn scan_and_rewrite(root: &Path, pass: RewritePass, write: bool) -> RewriteReport {
    let mut report = RewriteReport::default();
    let active = passes_for(pass);
    for file in collect_files(root) {
        let Ok(content) = fs::read_to_string(&file) else {
            continue;
        };
        let rel = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        let is_self_file =
            rel.ends_with("rewrite_cmd.rs") || rel.ends_with("lsp.rs") || rel.ends_with("SKILL.md");
        if is_self_file {
            continue;
        }
        let mut new_lines: Vec<String> = Vec::new();
        let mut modified = false;

        for (idx, line) in content.lines().enumerate() {
            let line_no = idx + 1;
            let mut updated_line = line.to_string();

            for &p in active {
                match p {
                    RewritePass::NoCdnCsp => {
                        if is_external_cdn_line(line) {
                            report.findings.push(RewriteFinding {
                                pass: p.as_str(),
                                file: rel.clone(),
                                line: line_no,
                                message: "External CDN asset tag may violate Yav's strict default CSP; prefer local `/styles.css`.".to_string(),
                                auto_fixable: true,
                            });
                            if write {
                                let indent_len = line.len() - line.trim_start().len();
                                let indent = &line[..indent_len];
                                let trimmed = line.trim();
                                if file.extension().and_then(|e| e.to_str()) == Some("html") {
                                    updated_line = format!("{indent}<!-- yav-rewrite(no-cdn-csp): removed external CDN tag -->");
                                } else if file.extension().and_then(|e| e.to_str()) == Some("css") {
                                    updated_line = format!("{indent}/* yav-rewrite(no-cdn-csp): removed external CDN @import */");
                                } else {
                                    updated_line = format!(
                                        "{indent}// yav-rewrite(no-cdn-csp): removed external CDN tag: {trimmed}"
                                    );
                                }
                                modified = true;
                            }
                        }
                    }
                    RewritePass::SafeDom => {
                        if line.contains("document.execCommand(")
                            && !line.trim_start().starts_with("//")
                            && !line.trim_start().starts_with('*')
                        {
                            report.findings.push(RewriteFinding {
                                pass: p.as_str(),
                                file: rel.clone(),
                                line: line_no,
                                message: "`document.execCommand` is deprecated; migrate to the Selection/Range API.".to_string(),
                                auto_fixable: false,
                            });
                        }
                    }
                    RewritePass::EscapeUrlStrict => {
                        if line.contains("escape_url_allow_protocol_relative(")
                            && !line.trim_start().starts_with("//")
                            && !line.trim_start().starts_with("pub fn ")
                        {
                            report.findings.push(RewriteFinding {
                                pass: p.as_str(),
                                file: rel.clone(),
                                line: line_no,
                                message: "Verify `escape_url_allow_protocol_relative` is strictly required; prefer `escape_url`.".to_string(),
                                auto_fixable: false,
                            });
                        }
                    }
                    RewritePass::All => {}
                }
            }
            new_lines.push(updated_line);
        }

        if write && modified {
            let mut out = new_lines.join("\n");
            if content.ends_with('\n') {
                out.push('\n');
            }
            if fs::write(&file, out).is_ok() {
                report.files_modified += 1;
            }
        }
    }
    report
}

/// Execute `yav rewrite`.
pub fn run(args: &RewriteArgs) -> Result<(), Box<dyn std::error::Error>> {
    let report = scan_and_rewrite(&args.path, args.pass, args.write);

    if output::is_json_mode() {
        output::print_json(&serde_json::json!({
            "pass": args.pass.as_str(),
            "check": args.check,
            "write": args.write,
            "files_modified": report.files_modified,
            "findings": report.findings,
        }))?;
    } else if report.findings.is_empty() {
        println!(
            "  {} No issues found for pass `{}`.",
            output::style("32", "✔"),
            args.pass.as_str()
        );
    } else {
        for f in &report.findings {
            println!(
                "  {} [{}] {}:{} — {}",
                output::style("33", "!"),
                f.pass,
                f.file,
                f.line,
                f.message
            );
        }
        if args.write {
            println!(
                "\n  {} Updated {} file(s).",
                output::style("32", "✔"),
                report.files_modified
            );
        } else {
            println!(
                "\n  {} {} finding(s) reported.",
                output::style("33", "!"),
                report.findings.len()
            );
        }
    }

    if args.check && !report.findings.is_empty() {
        return Err(format!("yav rewrite found {} issue(s)", report.findings.len()).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_cdn_csp_rewrite_is_idempotent_and_safe_dom_flags_exec_command() {
        let dir = std::env::temp_dir().join(format!(
            "yav_rewrite_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("layout.rs");
        fs::write(
            &file,
            "<script src=\"https://cdn.tailwindcss.com\"></script>\ndocument.execCommand(\"bold\");\n",
        )
        .unwrap();
        let css_file = dir.join("app.css");
        fs::write(
            &css_file,
            "@import url('https://fonts.googleapis.com/css2?family=Inter&display=swap');\nbody { color: white; }\n",
        )
        .unwrap();

        let first = scan_and_rewrite(&dir, RewritePass::All, false);
        assert_eq!(first.findings.len(), 3);
        assert!(first.findings.iter().any(|f| f.file == "app.css"));

        let applied = scan_and_rewrite(&dir, RewritePass::NoCdnCsp, true);
        assert_eq!(applied.files_modified, 2);

        let second = scan_and_rewrite(&dir, RewritePass::NoCdnCsp, true);
        assert_eq!(second.files_modified, 0);
        assert!(second.findings.is_empty());

        let css_after = fs::read_to_string(&css_file).unwrap();
        assert!(css_after.contains("/* yav-rewrite(no-cdn-csp): removed external CDN @import */"));
        assert!(!css_after.contains("fonts.googleapis.com"));

        let _ = fs::remove_dir_all(&dir);
    }
}
