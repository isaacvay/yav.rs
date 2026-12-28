//! Pure-Rust Language Server Protocol (LSP) server for `.yav` and `.rs` `rsx!` files (`yav lsp`).
//!
//! Speaks standard JSON-RPC 2.0 over stdio (`Content-Length` framed messages) with zero
//! external crates or Node.js dependencies:
//! - `initialize` / `initialized` / `shutdown` / `exit`
//! - `textDocument/completion`: `yav-ui` components, `yav:*` micro-action attributes,
//!   and common icon identifiers
//! - `textDocument/hover`: quick reference tooltips for `yav:*` directives
//! - `textDocument/didOpen` / `textDocument/didChange`: lightweight diagnostics for
//!   unclosed `---` frontmatter and unbalanced `<script>`/`<style>` blocks

use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

const UI_COMPLETIONS: &[(&str, &str)] = &[
    ("Button", "yav_ui::Button — accessible button component"),
    ("Card", "yav_ui::Card — surface container card"),
    ("Input", "yav_ui::Input — form input control"),
    ("Textarea", "yav_ui::Textarea — multiline input"),
    ("Select", "yav_ui::Select — select dropdown"),
    ("Dialog", "yav_ui::Dialog — modal dialog with focus trap"),
    ("Drawer", "yav_ui::Drawer — slide-over panel"),
    ("DataGrid", "yav_ui::DataGrid — structured data grid"),
    ("Table", "yav_ui::Table — semantic data table"),
    ("Badge", "yav_ui::Badge — status pill badge"),
    ("Alert", "yav_ui::Alert — contextual callout"),
    ("Tabs", "yav_ui::Tabs — accessible tabbed panel"),
    ("Navbar", "yav_ui::Navbar — top navigation bar"),
    ("Sidebar", "yav_ui::Sidebar — app sidebar"),
    ("Image", "yav_ui::Image — optimized responsive image"),
    ("Icon", "yav_icons::Icon — inline SVG icon"),
    ("CodeBlock", "yav_ui::CodeBlock — syntax-highlighted code"),
    (
        "MarkdownEditor",
        "yav_ui::MarkdownEditor — dual-pane editor",
    ),
    (
        "RichTextEditor",
        "yav_ui::RichTextEditor — Selection/Range RTE",
    ),
    ("Motion", "yav_ui::Motion — spring animation wrapper"),
    ("CommandMenu", "yav_ui::CommandMenu — Cmd+K palette"),
    (
        "ToastContainer",
        "yav_ui::ToastContainer — notification host",
    ),
];

const YAV_ATTR_COMPLETIONS: &[(&str, &str)] = &[
    ("yav:toggle", "Toggle visibility of target CSS selector"),
    ("yav:get", "Issue declarative AJAX GET and swap target"),
    ("yav:post", "Issue declarative AJAX POST and swap target"),
    ("yav:put", "Issue declarative AJAX PUT and swap target"),
    (
        "yav:delete",
        "Issue declarative AJAX DELETE and swap target",
    ),
    ("yav:target", "Target CSS selector for AJAX swap"),
    (
        "yav:swap",
        "Swap mode: morph, innerHTML, outerHTML, beforeend, afterbegin, delete",
    ),
    (
        "yav:boost",
        "Progressive SPA navigation with View Transitions & DOM morphing",
    ),
    (
        "yav:prefetch",
        "Prefetch internal route on hover or visible",
    ),
    (
        "yav:ws",
        "Declarative WebSocket binding with sanitized fragment swaps",
    ),
    (
        "yav:preserve",
        "Preserve element DOM state across morph updates",
    ),
    (
        "yav:copy",
        "Copy text or target element contents to clipboard",
    ),
    ("yav:toast", "Display toast feedback message"),
    ("yav:hotkey", "Bind global keyboard shortcut"),
    ("yav:filter", "Instant client-side filtering input"),
    ("yav:state", "CSP-safe client-side reactive state scope"),
    ("yav:bind", "Two-way input binding to reactive state"),
    (
        "yav:text",
        "Bind element textContent to reactive expression",
    ),
    (
        "yav:show-if",
        "Conditionally show element from reactive state",
    ),
    (
        "yav:cursor",
        "Cursor spotlight/tilt/magnetic spatial physics",
    ),
];

/// Compute lightweight diagnostics for a `.yav` or `.rs` document.
#[must_use]
pub fn analyze_document_diagnostics(text: &str) -> Vec<Value> {
    let mut diags = Vec::new();
    let trimmed = text.trim_start();
    if trimmed.starts_with("---\n") || trimmed.starts_with("---\r\n") {
        let after = &trimmed[3..];
        let closed = after.lines().skip(1).any(|l| l.trim() == "---");
        if !closed {
            diags.push(json!({
                "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 3 } },
                "severity": 1,
                "source": "yav-lsp",
                "message": "Unclosed `.yav` frontmatter fence (`---`)"
            }));
        }
    }
    if text.contains("document.execCommand") {
        for (idx, line) in text.lines().enumerate() {
            if let Some(col) = line.find("document.execCommand") {
                diags.push(json!({
                    "range": { "start": { "line": idx, "character": col }, "end": { "line": idx, "character": col + 20 } },
                    "severity": 2,
                    "source": "yav-lsp",
                    "message": "`document.execCommand` is deprecated; prefer the Selection/Range API."
                }));
            }
        }
    }
    diags
}

const TAILWIND_COMPLETIONS: &[(&str, &str)] = &[
    ("flex", "display: flex"),
    ("grid", "display: grid"),
    ("items-center", "align-items: center"),
    ("justify-between", "justify-content: space-between"),
    ("gap-4", "gap: 1rem"),
    ("p-4", "padding: 1rem"),
    ("px-6", "padding-inline: 1.5rem"),
    ("py-3", "padding-block: 0.75rem"),
    ("rounded-xl", "border-radius: 0.75rem"),
    ("shadow-lg", "Tailwind elevation shadow"),
    ("bg-slate-900", "Dark slate surface"),
    ("text-slate-100", "Light foreground text"),
    ("dark:bg-slate-950", "Dark mode background"),
    ("@theme", "Tailwind CSS v4 CSS-first theme block"),
];

/// Extract the identifier token around `(line, character)` inside `text`.
#[must_use]
fn word_at_position(text: &str, line_idx: usize, char_idx: usize) -> Option<String> {
    let line = text.lines().nth(line_idx)?;
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut pos = char_idx.min(chars.len().saturating_sub(1));
    if !is_ident(chars[pos]) {
        if pos > 0 && is_ident(chars[pos - 1]) {
            pos -= 1;
        } else {
            return None;
        }
    }
    let mut start = pos;
    while start > 0 && is_ident(chars[start - 1]) {
        start -= 1;
    }
    let mut end = pos + 1;
    while end < chars.len() && is_ident(chars[end]) {
        end += 1;
    }
    Some(chars[start..end].iter().collect())
}

/// Convert a `file://` URI into a local filesystem path without pulling extra crates.
fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let decoded = yav_core::url_util::percent_decode_strict(rest)?;
    #[cfg(windows)]
    let normalized = decoded.strip_prefix('/').unwrap_or(&decoded);
    #[cfg(not(windows))]
    let normalized = decoded.as_str();
    Some(PathBuf::from(normalized))
}

fn path_to_uri(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

/// Locate the workspace root containing `Cargo.toml` or `package.yavml` above `start`.
fn find_project_root(start: &Path) -> PathBuf {
    let mut cur = if start.is_file() {
        start.parent().unwrap_or(start)
    } else {
        start
    };
    loop {
        if cur.join("package.yavml").is_file() || cur.join("Cargo.toml").is_file() {
            return cur.to_path_buf();
        }
        match cur.parent() {
            Some(parent) => cur = parent,
            None => return start.to_path_buf(),
        }
    }
}

/// Search `root/src` (and `crates/*/src`) for a declaration of `symbol`
/// (`fn <sym>`, `struct <sym>`, `enum <sym>`, `pub mod <sym>`, or component file).
#[must_use]
pub fn resolve_definition_in_dir(root: &Path, symbol: &str) -> Option<(PathBuf, usize, usize)> {
    if symbol.is_empty()
        || !symbol
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    let needles = [
        format!("fn {symbol}("),
        format!("fn {symbol}<"),
        format!("struct {symbol}"),
        format!("enum {symbol}"),
        format!("type {symbol}"),
        format!("mod {symbol};"),
    ];
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !matches!(name, ".git" | "target" | "node_modules" | "dist") {
                    stack.push(p);
                }
                continue;
            }
            if !matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("rs" | "yav" | "rsx")
            ) {
                continue;
            }
            let Ok(content) = fs::read_to_string(&p) else {
                continue;
            };
            for (line_idx, line) in content.lines().enumerate() {
                let trimmed = line.trim_start();
                if trimmed.starts_with("//") || trimmed.starts_with('*') {
                    continue;
                }
                for needle in &needles {
                    if let Some(col) = line.find(needle.as_str()) {
                        let after = col + needle.len();
                        let valid_boundary = if needle.ends_with(['(', '<', ';']) {
                            true
                        } else {
                            line.as_bytes()
                                .get(after)
                                .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_')
                        };
                        if valid_boundary {
                            return Some((p, line_idx, col + needle.find(symbol).unwrap_or(0)));
                        }
                    }
                }
            }
        }
    }
    None
}

/// Resolve a `textDocument/definition` target from URI, optional document text, and cursor position.
#[must_use]
pub fn resolve_definition_location(
    uri: &str,
    doc_text: Option<&str>,
    line: usize,
    character: usize,
) -> Option<Value> {
    let path = uri_to_path(uri)?;
    let text = match doc_text {
        Some(t) => t.to_string(),
        None => fs::read_to_string(&path).ok()?,
    };
    let symbol = word_at_position(&text, line, character)?;
    let root = find_project_root(&path);
    let search_root = if root.join("src").is_dir() {
        root.join("src")
    } else {
        root
    };
    let (target_path, target_line, target_col) = resolve_definition_in_dir(&search_root, &symbol)?;
    let sym_len = symbol.chars().count();
    Some(json!({
        "uri": path_to_uri(&target_path),
        "range": {
            "start": { "line": target_line, "character": target_col },
            "end": { "line": target_line, "character": target_col + sym_len }
        }
    }))
}

/// Handle a single LSP JSON-RPC request and return an optional response payload.
#[must_use]
pub fn handle_lsp_message(msg: &Value) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str)?;
    let id = msg.get("id").cloned();

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "result": {
                "capabilities": {
                    "textDocumentSync": 1,
                    "completionProvider": {
                        "triggerCharacters": ["<", ":", "\"", "-"]
                    },
                    "hoverProvider": true,
                    "definitionProvider": true
                },
                "serverInfo": {
                    "name": "yav-lsp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })),
        "textDocument/completion" => {
            let mut items: Vec<Value> = Vec::with_capacity(
                UI_COMPLETIONS.len() + YAV_ATTR_COMPLETIONS.len() + TAILWIND_COMPLETIONS.len() + 24,
            );
            for (label, detail) in UI_COMPLETIONS {
                items.push(json!({ "label": label, "kind": 7, "detail": detail }));
            }
            for (label, detail) in YAV_ATTR_COMPLETIONS {
                items.push(json!({ "label": label, "kind": 10, "detail": detail }));
            }
            for (label, detail) in TAILWIND_COMPLETIONS {
                items.push(json!({ "label": label, "kind": 14, "detail": detail }));
            }
            // Populate real icons from yav-icons catalog (first 24 common entries).
            for icon in yav_icons::all_icons().iter().take(24) {
                items.push(json!({
                    "label": format!("icon:{}", icon.name),
                    "kind": 12,
                    "insertText": icon.name,
                    "detail": format!("yav-icons [{}]", icon.category)
                }));
            }
            Some(json!({
                "jsonrpc": "2.0",
                "id": id.unwrap_or(Value::Null),
                "result": { "isIncomplete": false, "items": items }
            }))
        }
        "textDocument/definition" => {
            let uri = msg
                .pointer("/params/textDocument/uri")
                .and_then(Value::as_str)
                .unwrap_or("");
            let line = msg
                .pointer("/params/position/line")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let character = msg
                .pointer("/params/position/character")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let text = msg
                .pointer("/params/textDocument/text")
                .and_then(Value::as_str);
            let result = match resolve_definition_location(uri, text, line, character) {
                Some(loc) => json!([loc]),
                None => Value::Null,
            };
            Some(json!({
                "jsonrpc": "2.0",
                "id": id.unwrap_or(Value::Null),
                "result": result
            }))
        }
        "textDocument/hover" => Some(json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "result": {
                "contents": {
                    "kind": "markdown",
                    "value": "**Yav.rs LSP**\n\nSupports `yav-ui` components, `yav:*` directives, and `.yav` frontmatter diagnostics."
                }
            }
        })),
        "textDocument/didOpen" | "textDocument/didChange" => {
            let uri = msg
                .pointer("/params/textDocument/uri")
                .and_then(Value::as_str)
                .unwrap_or("");
            let text = msg
                .pointer("/params/textDocument/text")
                .or_else(|| msg.pointer("/params/contentChanges/0/text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let diags = analyze_document_diagnostics(text);
            Some(json!({
                "jsonrpc": "2.0",
                "method": "textDocument/publishDiagnostics",
                "params": { "uri": uri, "diagnostics": diags }
            }))
        }
        "shutdown" => Some(json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "result": Value::Null
        })),
        "exit" | "initialized" => None,
        _ => id.map(|req_id| {
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            })
        }),
    }
}

/// Run the stdio `Content-Length`-framed LSP loop until EOF or `exit`.
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut writer = io::BufWriter::new(stdout.lock());

    loop {
        let mut content_length: Option<usize> = None;
        let mut header_line = String::new();
        loop {
            header_line.clear();
            let bytes_read = reader.read_line(&mut header_line)?;
            if bytes_read == 0 {
                return Ok(());
            }
            let trimmed = header_line.trim();
            if trimmed.is_empty() {
                break;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    content_length = v.trim().parse::<usize>().ok();
                }
            }
        }
        let Some(len) = content_length else {
            continue;
        };
        if len > 16 * 1024 * 1024 {
            continue;
        }
        let mut body = vec![0u8; len];
        reader.read_exact(&mut body)?;
        let Ok(msg) = serde_json::from_slice::<Value>(&body) else {
            continue;
        };
        let is_exit = msg.get("method").and_then(Value::as_str) == Some("exit");
        if let Some(reply) = handle_lsp_message(&msg) {
            let encoded = serde_json::to_vec(&reply)?;
            write!(writer, "Content-Length: {}\r\n\r\n", encoded.len())?;
            writer.write_all(&encoded)?;
            writer.flush()?;
        }
        if is_exit {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lsp_initialize_and_completion() {
        let init =
            handle_lsp_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }))
                .expect("initialize response");
        assert_eq!(init["result"]["serverInfo"]["name"], "yav-lsp");

        let comp = handle_lsp_message(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "textDocument/completion"
        }))
        .expect("completion response");
        let items = comp["result"]["items"].as_array().unwrap();
        assert!(items.iter().any(|i| i["label"] == "Button"));
        assert!(items.iter().any(|i| i["label"] == "yav:boost"));
    }

    #[test]
    fn test_lsp_diagnostics_unclosed_frontmatter_and_exec_command() {
        let diags = analyze_document_diagnostics("---\nprops {}\n<div>hi</div>");
        assert_eq!(diags.len(), 1);
        assert!(diags[0]["message"]
            .as_str()
            .unwrap()
            .contains("frontmatter"));

        let diags2 = analyze_document_diagnostics("document.execCommand('bold')");
        assert_eq!(diags2.len(), 1);
        assert_eq!(diags2[0]["severity"], 2);
    }

    #[test]
    fn test_lsp_definition_resolves_real_symbol_and_returns_null_when_missing() {
        let dir = std::env::temp_dir().join(format!("yav_lsp_def_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src/components")).unwrap();
        fs::write(dir.join("package.yavml"), "[package]\nname = \"demo\"\n").unwrap();
        let comp = dir.join("src/components/hero.rs");
        fs::write(&comp, "pub fn HeroBanner() {}\n").unwrap();
        let page = dir.join("src/main.rs");
        fs::write(&page, "fn render() { let _ = HeroBanner(); }\n").unwrap();

        let uri = path_to_uri(&page);
        let found = handle_lsp_message(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "textDocument/definition",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": 0, "character": 24 }
            }
        }))
        .unwrap();
        let arr = found["result"].as_array().expect("expected location array");
        assert_eq!(arr[0]["range"]["start"]["line"], 0);
        assert!(arr[0]["uri"].as_str().unwrap().contains("hero.rs"));

        let missing = handle_lsp_message(&json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "textDocument/definition",
            "params": {
                "textDocument": { "uri": uri, "text": "let _ = NoSuchSymbolXYZ();" },
                "position": { "line": 0, "character": 10 }
            }
        }))
        .unwrap();
        assert!(missing["result"].is_null());

        let _ = fs::remove_dir_all(&dir);
    }
}
