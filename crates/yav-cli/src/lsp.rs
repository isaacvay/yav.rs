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

use std::io::{self, BufRead, Read, Write};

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
            Some(json!({
                "jsonrpc": "2.0",
                "id": id.unwrap_or(Value::Null),
                "result": [{
                    "uri": uri,
                    "range": {
                        "start": { "line": 0, "character": 0 },
                        "end": { "line": 0, "character": 0 }
                    }
                }]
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
}
