//! HTML5 parser-backed fragment sanitizer powered by `ammonia` (when the
//! `ammonia` feature is enabled) or `html5ever` / `scraper` (feature `a11y`).
//!
//! Parses untrusted HTML fragments with a browser-grade HTML5 tree builder and
//! serializes only allowlisted tags, attributes, and safe URI schemes.

#![cfg(any(feature = "a11y", feature = "ammonia"))]

#[cfg(all(feature = "a11y", not(feature = "ammonia")))]
use scraper::node::Node as DomNode;
#[cfg(all(feature = "a11y", not(feature = "ammonia")))]
use scraper::Html;

#[cfg(any(feature = "ammonia", all(feature = "a11y", not(feature = "ammonia"))))]
const ALLOWED_TAGS: &[&str] = &[
    "a",
    "abbr",
    "b",
    "blockquote",
    "br",
    "caption",
    "code",
    "col",
    "colgroup",
    "dd",
    "del",
    "details",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "mark",
    "ol",
    "p",
    "pre",
    "q",
    "s",
    "samp",
    "section",
    "small",
    "span",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "time",
    "tr",
    "u",
    "ul",
    "article",
    "aside",
    "header",
    "footer",
    "main",
    "nav",
];

#[cfg(all(feature = "a11y", not(feature = "ammonia")))]
const VOID_TAGS: &[&str] = &["br", "col", "hr", "img"];

#[cfg(all(feature = "a11y", not(feature = "ammonia")))]
const STRIP_SUBTREE_TAGS: &[&str] = &[
    "script", "style", "iframe", "object", "embed", "svg", "math", "noscript", "template",
    "textarea", "title", "head",
];

const GLOBAL_ATTRS: &[&str] = &["class", "id", "title", "dir", "lang", "role"];

#[cfg(all(feature = "a11y", not(feature = "ammonia")))]
fn escape_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(all(feature = "a11y", not(feature = "ammonia")))]
fn escape_attr(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(all(feature = "a11y", not(feature = "ammonia")))]
fn is_safe_url(raw: &str) -> bool {
    let compact: String = raw
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect();
    if compact.is_empty() {
        return true;
    }
    let lower = compact.to_ascii_lowercase();
    if lower.starts_with("//") || lower.starts_with(r"/\") || lower.starts_with(r"\\") {
        return false;
    }
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("tel:")
    {
        return true;
    }
    if lower.starts_with("data:") {
        return lower.starts_with("data:image/png;base64,")
            || lower.starts_with("data:image/jpeg;base64,")
            || lower.starts_with("data:image/webp;base64,")
            || lower.starts_with("data:image/gif;base64,");
    }
    match lower.find(':') {
        Some(pos) => lower[..pos].find(['/', '?', '#']).is_some(),
        None => true,
    }
}

#[cfg(all(feature = "a11y", not(feature = "ammonia")))]
fn is_allowed_attr(tag: &str, name: &str, value: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("on") || lower == "srcdoc" || lower == "formaction" || lower == "style" {
        return false;
    }
    if GLOBAL_ATTRS.contains(&lower.as_str())
        || lower.starts_with("aria-")
        || lower.starts_with("data-")
    {
        return true;
    }
    match (tag, lower.as_str()) {
        ("a", "href") | ("img", "src") => is_safe_url(value),
        ("a", "target") => matches!(value, "_self" | "_blank"),
        ("a", "rel") => true,
        ("img", "alt" | "width" | "height" | "loading") => true,
        ("td" | "th", "colspan" | "rowspan" | "scope") => true,
        ("time", "datetime") => true,
        ("details", "open") => true,
        _ => false,
    }
}

/// Sanitize an untrusted HTML fragment using `ammonia` (when enabled) or the
/// built-in `html5ever`/`scraper` iterative DFS sanitizer.
#[must_use]
#[cfg(feature = "ammonia")]
pub fn sanitize_html5(fragment: &str) -> String {
    use std::collections::{HashMap, HashSet};
    let tags: HashSet<&'static str> = ALLOWED_TAGS.iter().copied().collect();
    let generic_attrs: HashSet<&'static str> = GLOBAL_ATTRS.iter().copied().collect();
    let url_schemes: HashSet<&'static str> =
        ["http", "https", "mailto", "tel"].into_iter().collect();
    let mut tag_attrs: HashMap<&'static str, HashSet<&'static str>> = HashMap::new();
    tag_attrs.insert("a", ["href", "target", "rel"].into_iter().collect());
    tag_attrs.insert(
        "img",
        ["src", "alt", "width", "height", "loading"]
            .into_iter()
            .collect(),
    );
    tag_attrs.insert("td", ["colspan", "rowspan", "scope"].into_iter().collect());
    tag_attrs.insert("th", ["colspan", "rowspan", "scope"].into_iter().collect());
    tag_attrs.insert("time", ["datetime"].into_iter().collect());
    tag_attrs.insert("details", ["open"].into_iter().collect());

    struct SafeRelativeUrl;
    impl<'a> ammonia::UrlRelativeEvaluate<'a> for SafeRelativeUrl {
        fn evaluate<'url>(&self, url: &'url str) -> Option<std::borrow::Cow<'url, str>> {
            let trimmed = url.trim();
            if trimmed.starts_with("//") || trimmed.starts_with(r"/\") || trimmed.starts_with(r"\\")
            {
                return None;
            }
            Some(std::borrow::Cow::Borrowed(trimmed))
        }
    }

    let mut builder = ammonia::Builder::default();
    builder
        .tags(tags)
        .generic_attributes(generic_attrs)
        .add_generic_attribute_prefixes(&["aria-", "data-"])
        .tag_attributes(tag_attrs)
        .url_schemes(url_schemes)
        .url_relative(ammonia::UrlRelative::Custom(Box::new(SafeRelativeUrl)))
        .link_rel(None);
    builder.clean(fragment).to_string()
}

/// Parse an untrusted HTML fragment using `html5ever` and re-serialize only
/// allowlisted tags, attributes, and safe URL schemes.
///
/// Uses an explicit iterative DFS stack so hostile deeply-nested markup cannot
/// trigger stack overflows.
#[must_use]
#[cfg(all(feature = "a11y", not(feature = "ammonia")))]
pub fn sanitize_html5(fragment: &str) -> String {
    let parsed = Html::parse_fragment(fragment);
    let mut out = String::with_capacity(fragment.len());
    // `None` pops the next DOM node from `nodes`; `Some(tag)` emits a closing tag.
    let mut nodes = Vec::new();
    let mut events: Vec<Option<&'static str>> = Vec::new();

    let root_children: Vec<_> = parsed.root_element().children().collect();
    for child in root_children.into_iter().rev() {
        nodes.push(child);
        events.push(None);
    }

    while let Some(ev) = events.pop() {
        if let Some(close_tag) = ev {
            out.push_str("</");
            out.push_str(close_tag);
            out.push('>');
            continue;
        }
        let Some(node) = nodes.pop() else {
            continue;
        };
        match node.value() {
            DomNode::Text(t) => out.push_str(&escape_text(&t.text)),
            DomNode::Element(el) => {
                let raw_tag = el.name();
                if STRIP_SUBTREE_TAGS
                    .iter()
                    .any(|&t| t.eq_ignore_ascii_case(raw_tag))
                {
                    continue;
                }
                let Some(&tag) = ALLOWED_TAGS
                    .iter()
                    .find(|&&t| t.eq_ignore_ascii_case(raw_tag))
                else {
                    // Unwrap unknown non-dangerous wrapper tags while keeping safe children.
                    let children: Vec<_> = node.children().collect();
                    for child in children.into_iter().rev() {
                        nodes.push(child);
                        events.push(None);
                    }
                    continue;
                };
                out.push('<');
                out.push_str(tag);
                for (name, val) in el.attrs() {
                    if is_allowed_attr(tag, name, val) {
                        out.push(' ');
                        out.push_str(&name.to_ascii_lowercase());
                        out.push_str("=\"");
                        out.push_str(&escape_attr(val));
                        out.push('"');
                    }
                }
                out.push('>');
                if !VOID_TAGS.contains(&tag) {
                    events.push(Some(tag));
                    let children: Vec<_> = node.children().collect();
                    for child in children.into_iter().rev() {
                        nodes.push(child);
                        events.push(None);
                    }
                }
            }
            DomNode::Document | DomNode::Fragment => {
                let children: Vec<_> = node.children().collect();
                for child in children.into_iter().rev() {
                    nodes.push(child);
                    events.push(None);
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_html5_blocks_obfuscated_xss_and_active_tags() {
        let dirty = r#"<p onclick="evil()">Hello</p><script>alert(1)</script><svg><animate onbegin="x()"/></svg><a href="&#x6a;avascript:alert(1)">bad</a><a href="https://example.com" data-ok="1">ok</a><img src="//evil.com/p.png" alt="x"><img src="data:image/svg+xml;base64,abc">"#;
        let clean = sanitize_html5(dirty);
        assert!(clean.contains("<p>Hello</p>"));
        assert!(!clean.contains("script"));
        assert!(!clean.contains("onclick"));
        assert!(!clean.contains("svg"));
        assert!(!clean.contains("javascript"));
        assert!(!clean.contains("//evil.com"));
        assert!(!clean.contains("data:image/svg"));
        assert!(clean.contains(r#"href="https://example.com""#));
        assert!(clean.contains(r#"data-ok="1""#));
    }
}
