//! HTML rendering engine.
//!
//! Converts a [`Node`] tree into a valid HTML string with proper escaping,
//! attribute serialization, and void element handling.

use crate::escape::{escape_attribute, escape_html};
use crate::node::{AttributeValue, Node};
use std::collections::HashSet;

#[derive(Default)]
struct RenderState {
    seen_scoped_styles: HashSet<String>,
}

/// Render a [`Node`] tree to an HTML string.
///
/// All text content is automatically HTML-escaped. Attribute values are
/// attribute-escaped. Void elements are self-closed. Boolean attributes
/// that are `false` are omitted.
///
/// # Examples
/// ```
/// use yav_core::{Element, Node, render_to_string};
///
/// let node = Node::Element(
///     Element::new("div")
///         .attr("class", "container")
///         .child(Node::text("Hello, world!"))
/// );
/// assert_eq!(render_to_string(&node), r#"<div class="container">Hello, world!</div>"#);
/// ```
pub fn render_to_string(node: &Node) -> String {
    let capacity = estimate_node_size(node).min(1024 * 1024);
    let mut buf = String::with_capacity(capacity);
    render_node(node, &mut buf);
    buf
}

/// Estimate the rendered byte size of a node tree for pre-allocation.
fn estimate_node_size(node: &Node) -> usize {
    match node {
        Node::Text(t) => t.len() + 8, // possible escaping overhead
        Node::Raw(r) => r.len(),
        Node::Static(s) => s.len(),
        Node::Element(el) => {
            let tag_overhead = el.tag.len() * 2 + 5; // <tag></tag>
            let attr_size: usize = el
                .attributes
                .iter()
                .map(|a| a.name.len() + 10) // name="value" estimate
                .sum();
            let children_size: usize = el.children.iter().map(estimate_node_size).sum();
            tag_overhead + attr_size + children_size
        }
        Node::Fragment(children) => children.iter().map(estimate_node_size).sum(),
        Node::Empty => 0,
    }
}

const MAX_RENDER_DEPTH: usize = 512;

/// Render a [`Node`] tree into an existing buffer.
pub fn render_to_buf(node: &Node, buf: &mut String) {
    let mut state = RenderState::default();
    render_node_depth(node, buf, 0, &mut state);
}

fn render_node(node: &Node, buf: &mut String) {
    let mut state = RenderState::default();
    render_node_depth(node, buf, 0, &mut state);
}

fn render_node_depth(node: &Node, buf: &mut String, depth: usize, state: &mut RenderState) {
    if depth > MAX_RENDER_DEPTH {
        buf.push_str("<!-- yav: render depth limit exceeded -->");
        return;
    }
    match node {
        Node::Element(el) => render_element_depth(el, buf, depth + 1, state),
        Node::Text(text) => buf.push_str(&escape_html(text)),
        Node::Raw(html) => buf.push_str(html),
        Node::Static(s) => buf.push_str(s),
        Node::Fragment(children) => {
            for child in children {
                render_node_depth(child, buf, depth + 1, state);
            }
        }
        Node::Empty => {}
    }
}

fn is_url_attribute(name: &str) -> bool {
    const URL_ATTRS: &[&str] = &[
        "href",
        "src",
        "action",
        "formaction",
        "xlink:href",
        "poster",
        "data",
        "cite",
        "background",
        "ping",
        "form",
        "usemap",
    ];
    URL_ATTRS.iter().any(|attr| name.eq_ignore_ascii_case(attr))
}

fn is_valid_tag_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut chars = name.chars();
    let first = match chars.next() {
        Some(c) => c,
        None => return false,
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ':')
}

fn is_valid_attribute_name(name: &str) -> bool {
    !name.is_empty()
        && !name.chars().any(|c| {
            c.is_ascii_whitespace()
                || c.is_control()
                || c == '"'
                || c == '\''
                || c == '<'
                || c == '>'
                || c == '/'
                || c == '='
        })
}

// Render a dynamic `AttributeValue::String` with context-aware escaping.
// `srcdoc`, `srcset` and `style` are not plain URLs and need dedicated helpers;
// URL attributes keep going through `escape_url`. A rejected srcset/URL simply
// yields nothing, so the attribute is omitted. Static attributes are untouched.
fn render_dynamic_string_attribute(name: &str, val: &str, buf: &mut String) {
    let safe: Option<String> = if name.eq_ignore_ascii_case("srcdoc") {
        Some(crate::escape::escape_srcdoc(val))
    } else if name.eq_ignore_ascii_case("srcset") {
        crate::escape::escape_srcset(val)
    } else if name.eq_ignore_ascii_case("style") {
        Some(crate::escape::escape_style(val))
    } else if is_url_attribute(name) {
        crate::escape::escape_url(val)
    } else {
        Some(escape_attribute(val).into_owned())
    };

    if let Some(safe) = safe {
        buf.push(' ');
        buf.push_str(name);
        buf.push_str("=\"");
        buf.push_str(&safe);
        buf.push('"');
    }
}

fn should_skip_duplicate_scoped_style(el: &crate::node::Element, state: &mut RenderState) -> bool {
    if !el.tag.eq_ignore_ascii_case("style") {
        return false;
    }
    if let Some(attr) = el.attributes.iter().find(|a| a.name == "data-yav-scoped") {
        let scope_id = match &attr.value {
            AttributeValue::Static(s) => Some(*s),
            AttributeValue::String(s) => Some(s.as_str()),
            _ => None,
        };
        if let Some(id) = scope_id {
            return !state.seen_scoped_styles.insert(id.to_string());
        }
    }
    false
}

fn render_element_depth(
    el: &crate::node::Element,
    buf: &mut String,
    depth: usize,
    state: &mut RenderState,
) {
    let safe_tag = if is_valid_tag_name(&el.tag) {
        el.tag.as_ref()
    } else {
        "div"
    };

    if should_skip_duplicate_scoped_style(el, state) {
        return;
    }

    // Opening tag
    buf.push('<');
    buf.push_str(safe_tag);

    // Attributes
    for attr in &el.attributes {
        if !is_valid_attribute_name(&attr.name) {
            continue;
        }
        match &attr.value {
            AttributeValue::String(val) => {
                render_dynamic_string_attribute(&attr.name, val, buf);
            }
            AttributeValue::Static(val) => {
                render_dynamic_string_attribute(&attr.name, val, buf);
            }
            AttributeValue::Bool(true) => {
                buf.push(' ');
                buf.push_str(&attr.name);
            }
            AttributeValue::Bool(false) => {
                // Omit false boolean attributes entirely
            }
            AttributeValue::None => {
                buf.push(' ');
                buf.push_str(&attr.name);
            }
        }
    }

    if el.self_closing && crate::node::is_void_element(safe_tag) {
        buf.push_str(" />");
        return;
    }

    buf.push('>');

    // Children
    let is_script = safe_tag.eq_ignore_ascii_case("script");
    let is_style = safe_tag.eq_ignore_ascii_case("style");

    for child in &el.children {
        if is_script {
            render_rawtext_child(child, buf, "</script", "<\\/script", depth + 1);
        } else if is_style {
            render_rawtext_child(child, buf, "</style", "<\\/style", depth + 1);
        } else {
            render_node_depth(child, buf, depth + 1, state);
        }
    }

    // Closing tag
    buf.push_str("</");
    buf.push_str(safe_tag);
    buf.push('>');
}

fn replace_case_insensitive(input: &str, target: &str, replacement: &str) -> String {
    let lower_input = input.to_ascii_lowercase();
    let lower_target = target.to_ascii_lowercase();
    if !lower_input.contains(&lower_target) {
        return input.to_string();
    }
    let mut result = String::with_capacity(input.len());
    let mut last = 0;
    for (idx, _) in lower_input.match_indices(&lower_target) {
        result.push_str(&input[last..idx]);
        result.push_str(replacement);
        last = idx + target.len();
    }
    result.push_str(&input[last..]);
    result
}

fn render_rawtext_child(
    node: &Node,
    buf: &mut String,
    close_tag: &str,
    replacement: &str,
    depth: usize,
) {
    if depth > MAX_RENDER_DEPTH {
        buf.push_str("/* yav: render depth limit exceeded */");
        return;
    }
    match node {
        Node::Text(text) => {
            let sanitized = replace_case_insensitive(text, close_tag, replacement);
            buf.push_str(&sanitized);
        }
        Node::Raw(raw) => {
            let sanitized = replace_case_insensitive(raw, close_tag, replacement);
            buf.push_str(&sanitized);
        }
        Node::Static(s) => {
            let sanitized = replace_case_insensitive(s, close_tag, replacement);
            buf.push_str(&sanitized);
        }
        Node::Fragment(children) => {
            for child in children {
                render_rawtext_child(child, buf, close_tag, replacement, depth + 1);
            }
        }
        Node::Element(el) => {
            let mut inner = String::new();
            let mut tmp_state = RenderState::default();
            render_element_depth(el, &mut inner, depth + 1, &mut tmp_state);
            let sanitized = replace_case_insensitive(&inner, close_tag, replacement);
            buf.push_str(&sanitized);
        }
        Node::Empty => {}
    }
}

/// Ultra-compact, dependency-free client micro-actions runtime with non-destructive DOM Morphing.
///
/// Handles:
/// - `yav:toggle`, `yav:show`, `yav:hide`, `yav:click-outside="close"`, `yav:escape="close"`, `yav:group`, `yav:close-on-resize`
/// - Declarative AJAX mutations: `yav:get`, `yav:post`, `yav:put`, `yav:delete` with `yav:target` and `yav:swap` (`morph`, `innerHTML`, `outerHTML`, `beforeend`, `afterbegin`)
/// - Non-destructive DOM morphing (`morphEl`): preserves `[yav:preserve]`, focused `<input>`/`<textarea>` values & selection ranges
/// - SPA-like navigation & prefetching: `yav:boost` (with View Transitions API & DOM morphing) and `yav:prefetch="hover"`
/// - Native clipboard copy & toast feedback: `yav:copy`, `yav:copy-label`, `yav:toast`
/// - Multi-pane synchronized tabs: `yav:tab-group`, `yav:tab`, `yav:tab-panel`
/// - Instant client-side filtering: `yav:filter`, `yav:filter-empty`, `yav:filter-target`, `yav:filter-attr`, `yav:filter-value`
/// - Client-side i18n switching: `yav:set-lang`, `#yav-i18n-payload`, `[data-i18n]`
/// - Active nav link matching: `yav:nav-active`, `[data-nav]`, and global hotkeys `yav:hotkey`
/// - WAI-ARIA modal dialog focus traps and roving arrow-key menu navigation
///
/// ## Extended UI component actions (CSP-safe, delegated)
///
/// The companion `YAV_UI_ACTIONS_SCRIPT` handles component-level actions that
/// cannot be expressed with core `yav:*` attributes alone:
/// - `[data-dismiss="toast"]` – remove the closest `[data-toast]` ancestor
/// - `[data-theme-toggle]` – toggle `dark` class on `<html>` and persist to `localStorage`
/// - `[data-copy-code]` – copy the text content of the nearest code block (strips line-number spans)
/// - `[data-seek-seconds]` – seek the nearest `<video>` to the specified second and play
pub const YAV_MICRO_ACTIONS_SCRIPT: &str = include_str!("../runtime/micro_actions.js");

/// CSP-safe delegated handlers for Yav UI components that cannot be expressed
/// with core `yav:*` attributes alone. Always tree-shaken in alongside the
/// micro-actions script; uses only `addEventListener` (no inline event handlers).
///
/// Handles:
/// - `[data-dismiss="toast"]` – remove the closest `[data-toast]` ancestor
/// - `[data-theme-toggle]`   – toggle `dark` on `<html>`, persist to `localStorage`
/// - `[data-copy-code]`      – copy code block text (stripping line-number spans)
/// - `[data-seek-seconds]`   – seek nearest `<video>` to N seconds and play
pub const YAV_UI_ACTIONS_SCRIPT: &str = include_str!("../runtime/ui_actions.js");

/// Modular cursor & spatial physics runtime (`yav:cursor="vars|spotlight|tilt|magnetic|follower"`, `yav:cursor-global`).
/// Auto-injected by SSR tree-shaking only when cursor attributes are present in the document.
pub const YAV_CURSOR_RUNTIME_SCRIPT: &str = include_str!("../runtime/cursor.js");

/// Modular motion, harmonic spring physics, scroll-spy, count-up, bar animation & typewriter runtime.
/// Auto-injected by SSR tree-shaking when motion/scroll/counter/typewriter attributes are present.
pub const YAV_MOTION_RUNTIME_SCRIPT: &str = include_str!("../runtime/motion.js");

/// Modular client-side reactive signals & complex widget runtime (`yav:state`, `yav:bind`, `yav:text`, `yav:show`, `yav:on-click`, `yav:style-width`, `KanbanBoard`, `FlowCanvas`, `VirtualList`, `RichTextEditor`, `AiChat`).
/// CSP-safe expression evaluator — does NOT use `new Function()` or `eval()`,
/// so it works under strict `Content-Security-Policy` without `unsafe-eval`.
/// Auto-injected by SSR tree-shaking only when reactive state or complex widget attributes are present.
pub const YAV_SIGNALS_RUNTIME_SCRIPT: &str = include_str!("../runtime/signals.js");

/// Returns `true` if `html_context` uses any declarative `yav:*` micro-action,
/// DOM morphing (`__yavMorph` / `<turbo-stream>`), accessible dialog/menu behavior,
/// active nav sync, client i18n switching, or explicitly opts in via `data-yav-micro-actions`.
#[must_use]
pub fn html_needs_micro_actions(html_context: &str) -> bool {
    const TRIGGERS: &[&str] = &[
        "yav:toggle",
        "data-yav-toggle",
        "yav:show=",
        "data-yav-show=",
        "yav:hide",
        "data-yav-hide",
        "yav:group",
        "data-yav-group",
        "yav:click-outside",
        "data-yav-click-outside",
        "yav:escape",
        "data-yav-escape",
        "yav:close-on-resize",
        "data-yav-close-on-resize",
        "yav:focus-trap",
        "data-yav-focus-trap",
        "role=\"menu\"",
        "role=\"dialog\"",
        "<dialog",
        "yav:get",
        "data-yav-get",
        "yav:post",
        "data-yav-post",
        "yav:put",
        "data-yav-put",
        "yav:delete",
        "data-yav-delete",
        "yav:target",
        "data-yav-target",
        "yav:swap",
        "data-yav-swap",
        "yav:preserve",
        "data-yav-preserve",
        "yav:optimistic-",
        "data-yav-optimistic-",
        "yav:rollback-toast",
        "data-yav-rollback-toast",
        "yav:boost",
        "data-yav-boost",
        "yav:prefetch",
        "data-yav-prefetch",
        "yav:copy",
        "data-yav-copy",
        "yav:toast=",
        "data-yav-toast",
        "yav:tab",
        "data-yav-tab",
        "yav:filter",
        "data-yav-filter",
        "yav:set-lang",
        "data-yav-set-lang",
        "yav-i18n-payload",
        "data-i18n",
        "yav:nav-active",
        "data-yav-nav-active",
        "data-nav",
        "yav:hotkey",
        "data-yav-hotkey",
        "__yavMorph",
        "turbo-stream",
        "data-yav-micro-actions",
    ];
    TRIGGERS.iter().any(|marker| html_context.contains(marker))
}

/// Inspect rendered HTML to determine which optional micro-runtime modules should be tree-shaken in.
fn append_tree_shaken_runtimes(html_context: &str, out: &mut String) {
    if html_needs_micro_actions(html_context) && !html_context.contains("id=\"yav-micro-actions\"")
    {
        out.push_str(YAV_MICRO_ACTIONS_SCRIPT);
    }

    // Inject UI component actions (dismiss, theme toggle, copy code, seek video)
    let needs_ui_actions = html_context.contains("data-dismiss")
        || html_context.contains("data-theme-toggle")
        || html_context.contains("data-copy-code")
        || html_context.contains("data-seek-seconds");
    if needs_ui_actions && !html_context.contains("id=\"yav-ui-actions\"") {
        out.push_str(YAV_UI_ACTIONS_SCRIPT);
    }

    let needs_cursor = html_context.contains("yav:cursor")
        || html_context.contains("data-yav-cursor")
        || html_context.contains("yav:tilt-max")
        || html_context.contains("yav:magnetic-strength");
    if needs_cursor && !html_context.contains("id=\"yav-cursor-runtime\"") {
        out.push_str(YAV_CURSOR_RUNTIME_SCRIPT);
    }

    let needs_motion = html_context.contains("data-motion")
        || html_context.contains("yav:animate")
        || html_context.contains("yav:hover")
        || html_context.contains("yav:tap")
        || html_context.contains("yav:spring")
        || html_context.contains("yav:reveal")
        || html_context.contains("data-yav-reveal")
        || html_context.contains("yav:scroll-class")
        || html_context.contains("data-yav-scroll-class")
        || html_context.contains("yav:scroll-progress")
        || html_context.contains("data-scroll-progress")
        || html_context.contains("yav:scroll-spy")
        || html_context.contains("data-yav-scroll-spy")
        || html_context.contains("yav:count-to")
        || html_context.contains("data-count=")
        || html_context.contains("yav:bar-to")
        || html_context.contains("yav:typewriter")
        || html_context.contains("data-yav-typewriter")
        || html_context.contains("yav:replay")
        || html_context.contains("data-yav-replay")
        || html_context.contains("class=\"reveal")
        || html_context.contains("class=\"toc");
    if needs_motion
        && !html_context.contains("id=\"yav-motion-runtime\"")
        && !html_context.contains("__YAV_MOTION_INSTALLED__")
    {
        out.push_str(YAV_MOTION_RUNTIME_SCRIPT);
    }

    let needs_signals = html_context.contains("yav:state")
        || html_context.contains("data-yav-state")
        || html_context.contains("yav:bind")
        || html_context.contains("data-yav-bind")
        || html_context.contains("yav:on-click")
        || html_context.contains("data-yav-on-click")
        || html_context.contains("yav:text")
        || html_context.contains("data-yav-text")
        || html_context.contains("yav:style-width")
        || html_context.contains("data-yav-style-width")
        || html_context.contains("yav:show-if")
        || html_context.contains("data-yav-show-if")
        || html_context.contains("yav-kanban")
        || html_context.contains("yav-flow-canvas")
        || html_context.contains("yav-virtual-list")
        || html_context.contains("yav-rich-editor")
        || html_context.contains("yav-spreadsheet")
        || html_context.contains("yav:ai-stream");
    if needs_signals && !html_context.contains("id=\"yav-signals-runtime\"") {
        out.push_str(YAV_SIGNALS_RUNTIME_SCRIPT);
    }

    let needs_local_first = html_context.contains("yav:local-store")
        || html_context.contains("yav:offline-sync")
        || html_context.contains("yav:offline-queue");
    if needs_local_first && !html_context.contains("yav_local_first_db") {
        out.push_str(crate::local_first::YAV_LOCAL_FIRST_SCRIPT);
    }

    let needs_ws = html_context.contains("yav:ws=") || html_context.contains("data-yav-ws=");
    if needs_ws && !html_context.contains("id=\"yav-ws-runtime\"") {
        out.push_str(YAV_WS_RUNTIME_SCRIPT);
    }
}

/// Return only the tree-shaken client runtime `<script>` tags required by `html_context`.
#[must_use]
pub fn select_runtime_scripts(html_context: &str) -> String {
    let mut out = String::new();
    append_tree_shaken_runtimes(html_context, &mut out);
    out
}

/// Optional tree-shaken WebSocket micro-runtime for declarative `yav:ws="/ws"` targets.
///
/// Features exponential backoff reconnection with random jitter, periodic heartbeat
/// pings, same-origin validation, and safe fragment swapping (`innerHTML`, `outerHTML`,
/// `beforeend`, `afterbegin`).
pub const YAV_WS_RUNTIME_SCRIPT: &str = include_str!("../runtime/ws.js");

fn is_head_portal_element(el: &crate::node::Element) -> bool {
    el.tag == "template" && el.attributes.iter().any(|a| a.name == "data-yav-head")
}

fn collect_head_elements<'a>(
    node: &'a Node,
    head_children: &mut Vec<&'a Node>,
    last_title: &mut Option<String>,
) {
    match node {
        Node::Element(el) => {
            if is_head_portal_element(el) {
                for child in &el.children {
                    if let Node::Element(child_el) = child {
                        if child_el.tag.eq_ignore_ascii_case("title") {
                            let mut t_buf = String::new();
                            let mut t_state = RenderState::default();
                            for tc in &child_el.children {
                                render_node_depth(tc, &mut t_buf, 0, &mut t_state);
                            }
                            *last_title = Some(t_buf);
                            continue;
                        }
                    }
                    head_children.push(child);
                }
            } else {
                for child in &el.children {
                    collect_head_elements(child, head_children, last_title);
                }
            }
        }
        Node::Fragment(children) => {
            for child in children {
                collect_head_elements(child, head_children, last_title);
            }
        }
        _ => {}
    }
}

fn render_node_skipping_heads(
    node: &Node,
    buf: &mut String,
    depth: usize,
    state: &mut RenderState,
) {
    if depth > MAX_RENDER_DEPTH {
        buf.push_str("<!-- yav: render depth limit exceeded -->");
        return;
    }
    match node {
        Node::Element(el) => {
            if is_head_portal_element(el) {
                return;
            }
            if should_skip_duplicate_scoped_style(el, state) {
                return;
            }
            let safe_tag = if is_valid_tag_name(&el.tag) {
                el.tag.as_ref()
            } else {
                "div"
            };
            buf.push('<');
            buf.push_str(safe_tag);
            for attr in &el.attributes {
                if !is_valid_attribute_name(&attr.name) {
                    continue;
                }
                match &attr.value {
                    AttributeValue::String(val) => {
                        render_dynamic_string_attribute(&attr.name, val.as_str(), buf);
                    }
                    AttributeValue::Static(val) => {
                        render_dynamic_string_attribute(&attr.name, val, buf);
                    }
                    AttributeValue::Bool(true) | AttributeValue::None => {
                        buf.push(' ');
                        buf.push_str(&attr.name);
                    }
                    AttributeValue::Bool(false) => {}
                }
            }
            if el.self_closing && crate::node::is_void_element(safe_tag) {
                buf.push_str(" />");
                return;
            }
            buf.push('>');
            let is_script = safe_tag.eq_ignore_ascii_case("script");
            let is_style = safe_tag.eq_ignore_ascii_case("style");
            for child in &el.children {
                if is_script {
                    render_rawtext_child(child, buf, "</script", "<\\/script", depth + 1);
                } else if is_style {
                    render_rawtext_child(child, buf, "</style", "<\\/style", depth + 1);
                } else {
                    render_node_skipping_heads(child, buf, depth + 1, state);
                }
            }
            buf.push_str("</");
            buf.push_str(safe_tag);
            buf.push('>');
        }
        Node::Text(text) => buf.push_str(&escape_html(text)),
        Node::Raw(html) => buf.push_str(html),
        Node::Static(s) => buf.push_str(s),
        Node::Fragment(children) => {
            for child in children {
                render_node_skipping_heads(child, buf, depth + 1, state);
            }
        }
        Node::Empty => {}
    }
}

/// Zero-clone, single-allocation HTML5 document renderer directly from a [`Node`] tree.
///
/// Traverses `body` by reference to hoist `<Head>` elements into `<head>` without cloning
/// the Virtual DOM or allocating intermediate body buffers.
pub fn render_node_document_with_lang(
    title: &str,
    head_extra: &str,
    body: &Node,
    body_end: &str,
    lang: &str,
) -> String {
    let mut head_nodes = Vec::new();
    let mut extracted_title = None;
    collect_head_elements(body, &mut head_nodes, &mut extracted_title);

    let est_body = estimate_node_size(body).min(1024 * 1024);
    let mut out = String::with_capacity(est_body + head_extra.len() + body_end.len() + 2048);

    out.push_str("<!DOCTYPE html>\n<html lang=\"");
    out.push_str(&escape_attribute(lang));
    out.push_str("\">\n<head>\n<meta charset=\"utf-8\" />\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n<title>");
    match extracted_title {
        Some(ref t) => out.push_str(t),
        None => out.push_str(&escape_html(title)),
    }
    out.push_str("</title>\n");
    out.push_str(head_extra);
    let mut doc_state = RenderState::default();
    let mut rendered_head_nodes = String::new();
    for hn in head_nodes {
        let mut single = String::new();
        render_node_depth(hn, &mut single, 0, &mut doc_state);
        if single.starts_with("<link ")
            && single.contains("rel=\"stylesheet\"")
            && (head_extra.contains(&single) || rendered_head_nodes.contains(&single))
        {
            continue;
        }
        rendered_head_nodes.push_str(&single);
    }
    out.push_str(&rendered_head_nodes);
    out.push_str("</head>\n<body>\n");
    render_node_skipping_heads(body, &mut out, 0, &mut doc_state);
    out.push('\n');
    out.push_str(body_end);
    let mut runtime_tail = String::new();
    append_tree_shaken_runtimes(&out, &mut runtime_tail);
    out.push_str(&runtime_tail);
    out.push_str("</body>\n</html>");

    // Also handle any raw `<template data-yav-head>` that might have been injected via Node::Raw
    if out.contains("<template data-yav-head") {
        let (cleaned, raw_title, raw_heads) = extract_head_templates(&out);
        let mut final_doc = cleaned;
        if let Some(rt) = raw_title {
            if let (Some(ts), Some(te)) = (final_doc.find("<title>"), final_doc.find("</title>")) {
                if ts + 7 <= te {
                    final_doc.replace_range(ts + 7..te, &rt);
                }
            }
        }
        if !raw_heads.is_empty() {
            if let Some(he) = final_doc.find("</head>") {
                final_doc.insert_str(he, &raw_heads);
            }
        }
        return final_doc;
    }

    out
}

/// Extract hoisted `<Head>` tags (`<template data-yav-head...>...</template>`) from rendered body HTML.
/// Returns `(clean_body, extracted_title, extracted_head_tags)`.
pub fn extract_head_templates(body: &str) -> (String, Option<String>, String) {
    let tag_open = "<template data-yav-head";
    if !body.contains(tag_open) {
        return (body.to_string(), None, String::new());
    }

    let mut clean_body = String::with_capacity(body.len());
    let mut last_idx = 0;
    let mut final_title = None;
    let mut head_tags = String::new();

    while let Some(start) = body[last_idx..].find(tag_open) {
        let abs_start = last_idx + start;
        clean_body.push_str(&body[last_idx..abs_start]);

        if let Some(open_tag_end) = body[abs_start..].find('>') {
            let content_start = abs_start + open_tag_end + 1;
            if let Some(close_tag_start) = body[content_start..].find("</template>") {
                let abs_close = content_start + close_tag_start;
                let inner = &body[content_start..abs_close];

                let mut rem = inner;
                loop {
                    let lower_rem = rem.to_ascii_lowercase();
                    // Find earliest of <title, <script, or <!-- so <title> inside scripts/comments is ignored.
                    let t_pos = lower_rem.find("<title");
                    let s_pos = lower_rem.find("<script");
                    let c_pos = lower_rem.find("<!--");
                    let next = [
                        t_pos.map(|p| (p, 0u8)),
                        s_pos.map(|p| (p, 1u8)),
                        c_pos.map(|p| (p, 2u8)),
                    ]
                    .into_iter()
                    .flatten()
                    .min_by_key(|(p, _)| *p);
                    let Some((pos, kind)) = next else {
                        break;
                    };
                    if kind == 2 {
                        let end_comment = rem[pos + 4..].find("-->").map(|e| pos + 4 + e + 3);
                        let skip_to = end_comment.unwrap_or(rem.len());
                        head_tags.push_str(&rem[..skip_to]);
                        rem = &rem[skip_to..];
                        continue;
                    }
                    if kind == 1 {
                        let after_s = lower_rem.as_bytes().get(pos + 7).copied();
                        if !matches!(
                            after_s,
                            Some(b'>')
                                | Some(b' ')
                                | Some(b'\t')
                                | Some(b'\n')
                                | Some(b'\r')
                                | Some(b'/')
                        ) {
                            head_tags.push_str(&rem[..pos + 7]);
                            rem = &rem[pos + 7..];
                            continue;
                        }
                        let skip_to = lower_rem[pos + 7..]
                            .find("</script>")
                            .map(|e| pos + 7 + e + 9)
                            .unwrap_or(rem.len());
                        head_tags.push_str(&rem[..skip_to]);
                        rem = &rem[skip_to..];
                        continue;
                    }
                    let t_start = pos;
                    let after_name = lower_rem.as_bytes().get(t_start + 6).copied();
                    if !matches!(
                        after_name,
                        Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r')
                    ) {
                        head_tags.push_str(&rem[..t_start + 6]);
                        rem = &rem[t_start + 6..];
                        continue;
                    }
                    let Some(open_end_rel) = rem[t_start..].find('>') else {
                        break;
                    };
                    let title_body_start = t_start + open_end_rel + 1;
                    if let Some(t_end_rel) = lower_rem[title_body_start..].find("</title>") {
                        let title_content = &rem[title_body_start..title_body_start + t_end_rel];
                        final_title = Some(title_content.to_string());
                        head_tags.push_str(&rem[..t_start]);
                        rem = &rem[title_body_start + t_end_rel + 8..];
                    } else {
                        break;
                    }
                }
                head_tags.push_str(rem);

                last_idx = abs_close + "</template>".len();
            } else {
                last_idx = abs_start + tag_open.len();
            }
        } else {
            last_idx = abs_start + tag_open.len();
        }
    }
    clean_body.push_str(&body[last_idx..]);

    (clean_body, final_title, head_tags)
}

pub fn document_shell(title: &str, head_extra: &str, body: &str, body_end: &str) -> String {
    document_shell_with_lang(title, head_extra, body, body_end, "en")
}

/// Wrap rendered body content in a full HTML5 document shell with custom `lang` attribute.
///
/// Automatically hoists any `<Head>` blocks from the body into `<head>`, updating `<title>`
/// and injecting `<meta>`, `<link>`, and other tags. Injects the lightweight Yav micro-actions runtime.
///
/// # Arguments
/// * `title` — the default `<title>` content
/// * `head_extra` — additional HTML to inject into `<head>` (CSS links, meta tags, etc.)
/// * `body` — the body content (already rendered HTML)
/// * `body_end` — scripts or other content to inject before `</body>`
/// * `lang` — the language code (e.g. `"en"`, `"fr"`, `"es"`)
pub fn document_shell_with_lang(
    title: &str,
    head_extra: &str,
    body: &str,
    body_end: &str,
    lang: &str,
) -> String {
    let (clean_body, extracted_title, extracted_head_tags) = extract_head_templates(body);

    let doc_title = match extracted_title {
        Some(t) => t,
        None => escape_html(title).into_owned(),
    };

    let effective_head = if extracted_head_tags.is_empty() {
        head_extra.to_string()
    } else {
        format!("{head_extra}{extracted_head_tags}")
    };

    let mut effective_body_end = body_end.to_string();
    let combined_check = format!("{effective_head}{clean_body}{body_end}");
    append_tree_shaken_runtimes(&combined_check, &mut effective_body_end);

    format!(
        r#"<!DOCTYPE html>
<html lang="{lang}">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{doc_title}</title>
{effective_head}</head>
<body>
{clean_body}
{effective_body_end}</body>
</html>"#,
        lang = escape_attribute(lang),
        doc_title = doc_title,
        effective_head = effective_head,
        clean_body = clean_body,
        effective_body_end = effective_body_end,
    )
}

/// Pre-render an entire [`Node`] subtree into a single flat [`Node::Raw`] string.
///
/// Useful for caching invariant components or build-time static fragments so
/// subsequent SSR passes require zero tree traversal or allocations.
#[must_use]
pub fn pre_render_node(node: &Node) -> Node {
    match node {
        Node::Static(_) | Node::Raw(_) | Node::Empty => node.clone(),
        _ => Node::raw(render_to_string(node)),
    }
}

/// Visual emphasis level for TUI (terminal/Ratatui) rendering of [`Node`] trees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuiEmphasis {
    Normal,
    Heading,
    Strong,
    Muted,
    Link,
    Code,
}

/// A styled line produced from a [`Node`] tree for terminal / Ratatui consumption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuiLine {
    pub text: String,
    pub emphasis: TuiEmphasis,
    pub indent: usize,
}

/// Convert a Yav [`Node`] component tree into structured terminal lines suitable
/// for CLI/TUI backends such as `ratatui`.
#[must_use]
pub fn render_to_tui_lines(node: &Node) -> Vec<TuiLine> {
    let mut lines = Vec::new();
    collect_tui_lines(node, &mut lines, 0, TuiEmphasis::Normal);
    lines
}

/// Render a Yav [`Node`] component tree directly to plain UTF-8 text for terminal display.
#[must_use]
pub fn render_to_tui_text(node: &Node) -> String {
    render_to_tui_lines(node)
        .into_iter()
        .map(|l| format!("{}{}", "  ".repeat(l.indent), l.text))
        .collect::<Vec<_>>()
        .join("\n")
}

fn collect_tui_lines(node: &Node, out: &mut Vec<TuiLine>, indent: usize, emp: TuiEmphasis) {
    match node {
        Node::Empty | Node::Static(_) | Node::Raw(_) => {}
        Node::Text(t) => {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                out.push(TuiLine {
                    text: trimmed.to_string(),
                    emphasis: emp,
                    indent,
                });
            }
        }
        Node::Fragment(children) => {
            for c in children {
                collect_tui_lines(c, out, indent, emp);
            }
        }
        Node::Element(el) => {
            let next_emp = match el.tag.as_ref() {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => TuiEmphasis::Heading,
                "strong" | "b" => TuiEmphasis::Strong,
                "a" => TuiEmphasis::Link,
                "code" | "pre" => TuiEmphasis::Code,
                "small" | "figcaption" => TuiEmphasis::Muted,
                _ => emp,
            };
            let next_indent = match el.tag.as_ref() {
                "li" | "blockquote" => indent + 1,
                _ => indent,
            };
            for c in &el.children {
                collect_tui_lines(c, out, next_indent, next_emp);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::{Element, Node};

    #[test]
    fn head_template_hoisting_test() {
        let body = r#"<main><h1>Hello</h1><template data-yav-head><title>Custom Page Title</title><meta name="description" content="A great page" /><link rel="canonical" href="https://example.com" /></template><p>Body text</p></main>"#;
        let html = document_shell_with_lang("Default Title", "", body, "", "en");
        assert!(html.contains("<title>Custom Page Title</title>"));
        assert!(html.contains(r#"<meta name="description" content="A great page" />"#));
        assert!(html.contains(r#"<link rel="canonical" href="https://example.com" />"#));
        assert!(!html.contains("data-yav-head"));
        assert!(html.contains("<main><h1>Hello</h1><p>Body text</p></main>"));
    }

    #[test]
    fn render_text() {
        let node = Node::text("Hello <world>");
        assert_eq!(render_to_string(&node), "Hello &lt;world&gt;");
    }

    #[test]
    fn render_raw() {
        let node = Node::raw("<b>bold</b>");
        assert_eq!(render_to_string(&node), "<b>bold</b>");
    }

    #[test]
    fn render_static() {
        let node = Node::static_str(r#"<div class="hero">Static Content</div>"#);
        assert_eq!(
            render_to_string(&node),
            r#"<div class="hero">Static Content</div>"#
        );
    }

    #[test]
    fn render_empty() {
        let node = Node::empty();
        assert_eq!(render_to_string(&node), "");
    }

    #[test]
    fn render_simple_element() {
        let node = Node::Element(Element::new("div"));
        assert_eq!(render_to_string(&node), "<div></div>");
    }

    #[test]
    fn render_element_with_text() {
        let node = Node::Element(Element::new("p").child(Node::text("Hello")));
        assert_eq!(render_to_string(&node), "<p>Hello</p>");
    }

    #[test]
    fn render_element_with_attributes() {
        let node = Node::Element(
            Element::new("a")
                .attr("href", "/about")
                .attr("class", "link"),
        );
        assert_eq!(
            render_to_string(&node),
            r#"<a href="/about" class="link"></a>"#
        );
    }

    #[test]
    fn render_void_element() {
        let node = Node::Element(Element::new("br"));
        assert_eq!(render_to_string(&node), "<br />");
    }

    #[test]
    fn render_non_void_element_marked_self_closing() {
        let mut button = Element::new("button");
        button.self_closing = true;
        assert_eq!(
            render_to_string(&Node::Element(button)),
            "<button></button>"
        );

        let mut div = Element::new("div");
        div.self_closing = true;
        assert_eq!(render_to_string(&Node::Element(div)), "<div></div>");
    }

    #[test]
    fn render_document_shell_with_lang_test() {
        let html = document_shell_with_lang("Titre", "", "<p>Bonjour</p>", "", "fr");
        assert!(html.contains(r#"<html lang="fr">"#));
        assert!(html.contains("<title>Titre</title>"));
    }

    #[test]
    fn render_input_with_attrs() {
        let node = Node::Element(
            Element::new("input")
                .attr("type", "text")
                .attr("name", "query")
                .bool_attr("required", true),
        );
        assert_eq!(
            render_to_string(&node),
            r#"<input type="text" name="query" required />"#
        );
    }

    #[test]
    fn render_bool_attr_false_omitted() {
        let node = Node::Element(Element::new("input").bool_attr("disabled", false));
        assert_eq!(render_to_string(&node), "<input />");
    }

    #[test]
    fn render_nested_elements() {
        let node = Node::Element(
            Element::new("div")
                .attr("class", "outer")
                .child(Node::Element(
                    Element::new("span").child(Node::text("inner")),
                )),
        );
        assert_eq!(
            render_to_string(&node),
            r#"<div class="outer"><span>inner</span></div>"#
        );
    }

    #[test]
    fn render_fragment() {
        let node = Node::Fragment(vec![Node::text("one"), Node::text(" "), Node::text("two")]);
        assert_eq!(render_to_string(&node), "one two");
    }

    #[test]
    fn render_attribute_escaping() {
        let node = Node::Element(Element::new("div").attr("data-value", r#"say "hello" & 'bye'"#));
        assert_eq!(
            render_to_string(&node),
            r#"<div data-value="say &quot;hello&quot; &amp; &#x27;bye&#x27;"></div>"#
        );
    }

    #[test]
    fn render_xss_prevention() {
        let node =
            Node::Element(Element::new("p").child(Node::text("<script>alert('xss')</script>")));
        let html = render_to_string(&node);
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn render_document_shell() {
        let html = document_shell(
            "My App",
            r#"<link rel="stylesheet" href="/style.css" />"#,
            "<h1>Hello</h1>",
            "",
        );
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("<title>My App</title>"));
        assert!(html.contains("style.css"));
        assert!(html.contains("<h1>Hello</h1>"));
    }

    #[test]
    fn render_complex_tree() {
        let node = Node::Element(
            Element::new("main")
                .attr("class", "container")
                .child(Node::Element(
                    Element::new("nav")
                        .child(Node::Element(
                            Element::new("a")
                                .attr("href", "/")
                                .child(Node::text("Home")),
                        ))
                        .child(Node::Element(
                            Element::new("a")
                                .attr("href", "/about")
                                .child(Node::text("About")),
                        )),
                ))
                .child(Node::Element(
                    Element::new("section")
                        .child(Node::Element(
                            Element::new("h1").child(Node::text("Welcome")),
                        ))
                        .child(Node::Element(
                            Element::new("p").child(Node::text("Build with Rust.")),
                        )),
                )),
        );

        let html = render_to_string(&node);
        assert!(html.starts_with(r#"<main class="container">"#));
        assert!(html.contains(r#"<a href="/">Home</a>"#));
        assert!(html.contains("<h1>Welcome</h1>"));
        assert!(html.ends_with("</main>"));
    }

    #[test]
    fn test_render_src_xss_protection() {
        let node = Node::Element(Element::new("iframe").attr("src", "javascript:alert(1)"));
        let html = render_to_string(&node);
        assert_eq!(html, r#"<iframe></iframe>"#);

        let safe_img = Node::Element(
            Element::new("img")
                .attr("src", "https://example.com/logo.png")
                .attr("alt", "Logo"),
        );
        let safe_html = render_to_string(&safe_img);
        assert_eq!(
            safe_html,
            r#"<img src="https://example.com/logo.png" alt="Logo" />"#
        );
    }

    #[test]
    fn test_render_multimedia_and_svg_url_protection() {
        // xlink:href on SVG <a>
        let svg_link = Node::Element(
            Element::new("a")
                .attr("xlink:href", "javascript:alert('svg')")
                .child(Node::text("SVG link")),
        );
        let html1 = render_to_string(&svg_link);
        assert_eq!(html1, r#"<a>SVG link</a>"#);

        // video poster
        let video =
            Node::Element(Element::new("video").attr("poster", "javascript:alert('poster')"));
        let html2 = render_to_string(&video);
        assert_eq!(html2, r#"<video></video>"#);

        // object data
        let obj = Node::Element(Element::new("object").attr("data", "javascript:alert('data')"));
        let html3 = render_to_string(&obj);
        assert_eq!(html3, r#"<object></object>"#);

        // Invalid attribute names with injection attempts must be dropped
        let injected_attr =
            Node::Element(Element::new("div").attr("foo\" onfocus=\"alert(1)", "bar"));
        let html4 = render_to_string(&injected_attr);
        assert_eq!(html4, "<div></div>");

        // Invalid tag names with injection attempts must fall back to <div>
        let injected_tag = Node::Element(
            Element::new("\"><script>alert(1)</script><div foo=\"").child(Node::text("test")),
        );
        let html5 = render_to_string(&injected_tag);
        assert_eq!(html5, "<div>test</div>");

        // Case-insensitive URL attributes (HREF, Src, formAction) must also be filtered
        let upper_href = Node::Element(
            Element::new("a")
                .attr("HREF", "javascript:alert('upper')")
                .child(Node::text("link")),
        );
        assert_eq!(render_to_string(&upper_href), "<a>link</a>");

        let mixed_formaction = Node::Element(
            Element::new("button")
                .attr("formAction", "javascript:alert('fa')")
                .child(Node::text("btn")),
        );
        assert_eq!(render_to_string(&mixed_formaction), "<button>btn</button>");
    }

    #[test]
    fn test_tree_shaken_signals_and_complex_widgets_runtime() {
        let kanban_body = Node::Element(Element::new("div").attr("class", "yav-kanban"));
        let doc = document_shell("Kanban", "", &render_to_string(&kanban_body), "");
        assert!(doc.contains("id=\"yav-signals-runtime\""));
        assert!(!doc.contains("id=\"yav-micro-actions\""));
        assert!(doc.contains("yav-kanban-card"));
        assert!(doc.contains("yav-flow-node"));
        assert!(doc.contains("yav-virtual-list"));
        assert!(doc.contains("yav-rte-surface"));
        assert!(doc.contains("yav:ai-stream"));

        // Plain static page emits literally zero <script> tags
        let static_doc = document_shell("Static", "", "<main><h1>Hello</h1></main>", "");
        assert!(!static_doc.contains("<script"));
        assert!(!static_doc.contains("id=\"yav-micro-actions\""));

        // Micro-actions runtime is injected when any declarative yav:* action is used
        let opt_doc = document_shell(
            "Actions",
            "",
            r##"<button yav:post="/like" yav:optimistic-toggle="liked" yav:optimistic-inc="#cnt">Like</button>"##,
            "",
        );
        assert!(opt_doc.contains("id=\"yav-micro-actions\""));
        assert!(opt_doc.contains("yav:optimistic-toggle"));
        assert!(opt_doc.contains("yav:optimistic-inc"));

        // Explicit __yavMorph or TurboStream consumers also receive the morph helper
        let morph_doc = document_shell(
            "Turbo",
            "",
            "<div id=\"feed\"></div>",
            "<script>if (window.__yavMorph) {}</script>",
        );
        assert!(morph_doc.contains("id=\"yav-micro-actions\""));

        // Exhaustive check across all micro-action triggers
        for trigger in [
            r##"<button yav:toggle="#m">M</button>"##,
            r##"<button yav:show="#m">S</button>"##,
            r##"<button yav:hide="#m">H</button>"##,
            r#"<div yav:click-outside="close">C</div>"#,
            r#"<a href="/next" yav:boost="true">Next</a>"#,
            r#"<button yav:copy="hello">Copy</button>"#,
            r#"<button yav:tab="tab1">Tab</button>"#,
            r#"<input yav:filter=".row" />"#,
            r#"<button yav:set-lang="en">EN</button>"#,
            r#"<a href="/" data-nav="home">Home</a>"#,
            r#"<button yav:hotkey="cmd+k">CmdK</button>"#,
            r#"<dialog open>Dialog</dialog>"#,
            r#"<ul role="menu"><li>Item</li></ul>"#,
            r#"<div data-yav-micro-actions="true">OptIn</div>"#,
        ] {
            let d = document_shell("Test", "", trigger, "");
            assert!(
                d.contains("id=\"yav-micro-actions\""),
                "Expected micro-actions for trigger: {trigger}"
            );
        }

        // yav:show-if alone only needs signals runtime, NOT 15KB micro-actions
        let show_if_doc = document_shell(
            "Signals",
            "",
            r#"<div yav:state="ok:true"><span yav:show-if="ok">Yes</span></div>"#,
            "",
        );
        assert!(show_if_doc.contains("id=\"yav-signals-runtime\""));
        assert!(!show_if_doc.contains("id=\"yav-micro-actions\""));

        // Reactive Spreadsheet triggers live client formula evaluator inside signals runtime
        let sheet_doc = document_shell(
            "Sheet",
            "",
            r#"<div class="yav-spreadsheet"><td data-cell="A1">10</td><td data-cell="A2" data-formula="=A1*2">20</td></div>"#,
            "",
        );
        assert!(sheet_doc.contains("id=\"yav-signals-runtime\""));
        assert!(sheet_doc.contains("recalcSheet"));
    }

    #[test]
    fn render_srcdoc_xss_protection() {
        let node =
            Node::Element(Element::new("iframe").attr("srcdoc", "<script>alert(1)</script>"));
        let html = render_to_string(&node);
        assert!(!html.contains("<script>"));
        assert!(!html.contains("srcdoc=\"<script"));
        // Double-escaped: entities are re-escaped so the browser's attribute
        // decoding cannot resurrect them into live markup inside srcdoc.
        assert!(html.contains("srcdoc=\"&amp;lt;script"));
    }

    #[test]
    fn render_srcset_xss_protection() {
        let node = Node::Element(Element::new("img").attr("srcset", "javascript:alert(1) 1x"));
        let html = render_to_string(&node);
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("srcset"));
    }

    #[test]
    fn render_style_xss_protection() {
        let node =
            Node::Element(Element::new("div").attr("style", "background:url(javascript:alert(1))"));
        let html = render_to_string(&node);
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("url(javascript"));
        // The dangerous value is refused (neutralised to an empty string).
        assert!(html.contains("style=\"\""));
    }

    #[test]
    fn render_special_attributes_preserve_safe_values() {
        let node = Node::Element(
            Element::new("img")
                .attr("srcset", "a.png 1x, b.png 2x")
                .attr("style", "color: red;"),
        );
        let html = render_to_string(&node);
        assert!(html.contains("srcset=\"a.png 1x, b.png 2x\""));
        assert!(html.contains("style=\"color: red;\""));
    }

    #[test]
    fn render_form_and_usemap_url_protection() {
        let input = Node::Element(Element::new("input").attr("form", "javascript:alert(1)"));
        assert!(!render_to_string(&input).contains("javascript:"));

        let map = Node::Element(Element::new("img").attr("usemap", "javascript:alert(1)"));
        assert!(!render_to_string(&map).contains("javascript:"));

        let safe = Node::Element(Element::new("img").attr("usemap", "#my-map"));
        assert!(render_to_string(&safe).contains("usemap=\"#my-map\""));
    }

    #[test]
    fn test_pre_render_and_tui_adapter() {
        let tree = Node::Element(
            Element::new("section")
                .child(Node::Element(
                    Element::new("h1").child(Node::text("Dashboard")),
                ))
                .child(Node::Element(Element::new("ul").child(Node::Element(
                    Element::new("li").child(Node::text("Item A")),
                )))),
        );
        let pre = pre_render_node(&tree);
        assert_eq!(
            render_to_string(&pre),
            "<section><h1>Dashboard</h1><ul><li>Item A</li></ul></section>"
        );
        let lines = render_to_tui_lines(&tree);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].emphasis, TuiEmphasis::Heading);
        assert_eq!(lines[1].indent, 1);
        assert!(render_to_tui_text(&tree).contains("  Item A"));
    }

    #[test]
    fn test_scoped_style_is_deduplicated_across_instances() {
        let card = || {
            Node::Fragment(vec![
                Node::Element(
                    Element::new("style")
                        .attr("data-yav-scoped", "yav-s-abc123")
                        .child(Node::Raw(".yav-s-abc123 .card { color: red; }".into())),
                ),
                Node::Element(Element::new("div").attr("class", "yav-s-abc123")),
            ])
        };
        let page = Node::Fragment(vec![card(), card(), card()]);
        let html = render_to_string(&page);
        assert_eq!(
            html.matches("<style data-yav-scoped=\"yav-s-abc123\">")
                .count(),
            1
        );
        assert_eq!(html.matches("class=\"yav-s-abc123\"").count(), 3);
    }
}
