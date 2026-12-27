//! Typed Content Collections (`yav::content` — Astro 5 Content Layer parity).
//!
//! Loads Markdown/MDX documents with YAML/TOML-style frontmatter, validates
//! metadata against any `serde::de::DeserializeOwned` schema, extracts headings
//! for a Table of Contents, estimates reading time, filters drafts, and emits
//! RSS 2.0 XML feeds.

use std::path::Path;

use serde::de::DeserializeOwned;
use yav_core::escape_html;

/// A single extracted Markdown heading (`#`..`######`) for TOC rendering.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TocHeading {
    pub level: u8,
    pub text: String,
    pub slug: String,
}

/// A validated content entry loaded from disk or parsed in memory.
#[derive(Debug, Clone)]
pub struct ContentEntry<T> {
    pub slug: String,
    pub frontmatter: T,
    pub body: String,
    pub html: String,
    pub headings: Vec<TocHeading>,
    pub reading_time_mins: u32,
}

/// Convert heading text into a stable URL anchor slug.
#[must_use]
pub fn slugify_heading(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Split a document into optional frontmatter (delimited by `---` or `+++`) and body.
#[must_use]
pub fn split_document_frontmatter(raw: &str) -> (Option<&str>, &str) {
    let norm = raw.trim_start_matches('\u{feff}');
    for delim in ["---", "+++"] {
        if let Some(after) = norm.strip_prefix(delim) {
            let after_nl = if let Some(rest) = after.strip_prefix("\r\n") {
                rest
            } else if let Some(rest) = after.strip_prefix('\n') {
                rest
            } else {
                continue;
            };
            let mut offset = 0usize;
            for line in after_nl.split_inclusive('\n') {
                if line.trim() == delim {
                    let fm = after_nl[..offset].trim();
                    let body = after_nl[offset + line.len()..].trim();
                    return (Some(fm), body);
                }
                offset += line.len();
            }
        }
    }
    (None, norm.trim())
}

/// Parse simple YAML-like `key: value` frontmatter lines into a `serde_json::Value` object.
///
/// Supports strings (quoted or bare), booleans, integers, floats, and inline arrays `[a, b]`.
#[must_use]
pub fn parse_frontmatter_json(frontmatter: &str) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for raw_line in frontmatter.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let sep = if line.contains(':') {
            ':'
        } else if line.contains('=') {
            '='
        } else {
            continue;
        };
        let Some((k, v)) = line.split_once(sep) else {
            continue;
        };
        let key = k.trim().to_string();
        let val = v.trim();
        let json_val = if val == "true" {
            serde_json::Value::Bool(true)
        } else if val == "false" {
            serde_json::Value::Bool(false)
        } else if val.starts_with('[') && val.ends_with(']') && val.len() >= 2 {
            let items: Vec<serde_json::Value> = val[1..val.len() - 1]
                .split(',')
                .map(|s| s.trim().trim_matches(['"', '\'']))
                .filter(|s| !s.is_empty())
                .map(|s| serde_json::Value::String(s.to_string()))
                .collect();
            serde_json::Value::Array(items)
        } else if let Ok(n) = val.parse::<i64>() {
            serde_json::Value::Number(n.into())
        } else if let Ok(f) = val.parse::<f64>() {
            serde_json::Number::from_f64(f)
                .map(serde_json::Value::Number)
                .unwrap_or_else(|| serde_json::Value::String(val.to_string()))
        } else {
            serde_json::Value::String(val.trim_matches(['"', '\'']).to_string())
        };
        map.insert(key, json_val);
    }
    serde_json::Value::Object(map)
}

/// Extract headings (`#`..`######`) ignoring fenced code blocks.
#[must_use]
pub fn extract_toc(markdown: &str) -> Vec<TocHeading> {
    let mut headings = Vec::new();
    let mut in_fence = false;
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
            let text = trimmed[hashes + 1..].trim().to_string();
            let slug = slugify_heading(&text);
            headings.push(TocHeading {
                level: hashes as u8,
                text,
                slug,
            });
        }
    }
    headings
}

/// Estimate reading time in minutes at ~200 words per minute (minimum 1 minute).
#[must_use]
pub fn estimate_reading_time_mins(text: &str) -> u32 {
    let words = text.split_whitespace().count();
    ((words as u32).div_ceil(200)).max(1)
}

#[cfg(not(feature = "markdown"))]
fn render_markdown_basic_escaped(md: &str) -> String {
    let mut out = String::with_capacity(md.len() + 64);
    let mut in_code = false;
    for line in md.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            if in_code {
                out.push_str("</code></pre>\n");
            } else {
                out.push_str("<pre><code>");
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push_str(&escape_html(line));
            out.push('\n');
            continue;
        }
        if t.is_empty() {
            continue;
        }
        let hashes = t.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) && t.as_bytes().get(hashes) == Some(&b' ') {
            let txt = t[hashes + 1..].trim();
            let slug = slugify_heading(txt);
            out.push_str(&format!(
                "<h{hashes} id=\"{slug}\">{}</h{hashes}>\n",
                escape_html(txt)
            ));
        } else {
            out.push_str(&format!("<p>{}</p>\n", escape_html(t)));
        }
    }
    if in_code {
        out.push_str("</code></pre>\n");
    }
    out
}

#[cfg(feature = "markdown")]
fn inject_heading_ids(html: &str, headings: &[TocHeading]) -> String {
    let mut out = String::with_capacity(html.len() + headings.len() * 24);
    let mut rest = html;
    let mut idx = 0usize;
    while let Some(pos) = rest.find("<h") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let bytes = after.as_bytes();
        if bytes.len() >= 4 && (b'1'..=b'6').contains(&bytes[2]) && bytes[3] == b'>' {
            if let Some(h) = headings.get(idx) {
                let lvl = bytes[2] as char;
                out.push_str(&format!("<h{lvl} id=\"{}\">", escape_html(&h.slug)));
                rest = &after[4..];
                idx += 1;
                continue;
            }
        }
        out.push_str("<h");
        rest = &after[2..];
    }
    out.push_str(rest);
    out
}

/// Parse a single Markdown document into a typed [`ContentEntry<T>`].
pub fn parse_content_entry<T: DeserializeOwned>(
    slug: impl Into<String>,
    raw: &str,
) -> Result<ContentEntry<T>, String> {
    let slug = slug.into();
    let (fm_opt, body) = split_document_frontmatter(raw);
    let fm_raw = fm_opt.ok_or_else(|| format!("Content '{slug}' is missing frontmatter"))?;
    let json_val = parse_frontmatter_json(fm_raw);
    let frontmatter: T = serde_json::from_value(json_val)
        .map_err(|e| format!("Invalid frontmatter schema in '{slug}': {e}"))?;
    let headings = extract_toc(body);
    let reading_time_mins = estimate_reading_time_mins(body);
    let html = {
        #[cfg(feature = "markdown")]
        {
            let rendered = yav_build::render_markdown(body);
            inject_heading_ids(&rendered, &headings)
        }
        #[cfg(not(feature = "markdown"))]
        {
            render_markdown_basic_escaped(body)
        }
    };
    Ok(ContentEntry {
        slug,
        frontmatter,
        body: body.to_string(),
        html,
        headings,
        reading_time_mins,
    })
}

/// Filter entries using a caller predicate (e.g. hiding drafts: `|e| !e.frontmatter.draft`).
#[must_use]
pub fn filter_entries<T>(
    entries: Vec<ContentEntry<T>>,
    predicate: impl Fn(&ContentEntry<T>) -> bool,
) -> Vec<ContentEntry<T>> {
    entries.into_iter().filter(predicate).collect()
}

/// Return a 1-based page slice `(items, total_pages)` of content entries.
#[must_use]
pub fn paginate_entries<T>(
    entries: &[ContentEntry<T>],
    page: usize,
    per_page: usize,
) -> (&[ContentEntry<T>], usize) {
    let size = per_page.max(1);
    let total_pages = entries.len().div_ceil(size).max(1);
    let idx = page.max(1).saturating_sub(1);
    let start = (idx * size).min(entries.len());
    let end = (start + size).min(entries.len());
    (&entries[start..end], total_pages)
}

/// Load and validate every `.md` / `.markdown` file inside `dir`.
pub fn load_collection<T: DeserializeOwned>(dir: &Path) -> Result<Vec<ContentEntry<T>>, String> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| matches!(ext, "md" | "markdown"))
        {
            paths.push(path);
        }
    }
    paths.sort();
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let slug = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("post")
            .to_string();
        let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        out.push(parse_content_entry(slug, &raw)?);
    }
    Ok(out)
}

/// Generate a valid RSS 2.0 XML feed from a slice of `(title, link, summary)` tuples.
#[must_use]
pub fn generate_rss_feed(
    channel_title: &str,
    site_url: &str,
    description: &str,
    items: &[(&str, &str, &str)],
) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\"><channel>\n",
    );
    xml.push_str(&format!("<title>{}</title>\n", escape_html(channel_title)));
    xml.push_str(&format!("<link>{}</link>\n", escape_html(site_url)));
    xml.push_str(&format!(
        "<description>{}</description>\n",
        escape_html(description)
    ));
    for (title, link, summary) in items {
        xml.push_str(&format!(
            "<item><title>{}</title><link>{}</link><description>{}</description></item>\n",
            escape_html(title),
            escape_html(link),
            escape_html(summary)
        ));
    }
    xml.push_str("</channel></rss>");
    xml
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Deserialize, PartialEq)]
    struct PostMeta {
        title: String,
        draft: bool,
        tags: Vec<String>,
    }

    #[test]
    fn test_parse_content_entry_and_toc() {
        let raw = "---\ntitle: Hello Yav\ndraft: false\ntags: [rust, ssr]\n---\n\n# Intro\n\nSome text here.\n\n```rust\n# not a heading\n```\n\n## Deep Dive!\n";
        let entry: ContentEntry<PostMeta> = parse_content_entry("hello-yav", raw).unwrap();
        assert_eq!(entry.frontmatter.title, "Hello Yav");
        assert!(!entry.frontmatter.draft);
        assert_eq!(entry.frontmatter.tags, vec!["rust", "ssr"]);
        assert_eq!(entry.headings.len(), 2);
        assert_eq!(entry.headings[1].slug, "deep-dive");
        assert!(entry.html.contains("<h2 id=\"deep-dive\">Deep Dive!</h2>"));
        assert!(entry.reading_time_mins >= 1);
    }

    #[test]
    fn test_generate_rss_feed_escapes_xml() {
        let xml = generate_rss_feed(
            "Blog & News",
            "https://example.com",
            "Updates",
            &[("Post <1>", "https://example.com/1", "Hello & bye")],
        );
        assert!(xml.contains("Blog &amp; News"));
        assert!(xml.contains("Post &lt;1&gt;"));
    }
}
