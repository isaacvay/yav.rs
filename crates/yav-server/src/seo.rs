//! Sitemap, `robots.txt`, and site-wide native Yav SEO orchestration.
//!
//! Provides pure-Rust builders and Axum response handlers for:
//! - [`SiteSeo`] — application-wide metadata policy (`canonical`, OpenGraph, Twitter Cards, Schema.org, verification)
//! - [`Sitemap`] & [`SitemapIndex`] — compliant XML sitemaps with `xhtml:link` alternates and `image:image` tags
//! - [`RobotsTxt`] — crawler directives (`Allow`, `Disallow`, `Crawl-delay`, `Host`, `Sitemap`)
//! - [`enrich_seo_head_tags`] & [`rewrite_subpath_urls`] — automatic HTML `<head>` enrichment for SSR & SSG

use axum::{
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};
use std::collections::BTreeSet;
use yav_core::{
    apply_title_template, escape_attribute, escape_html, escape_url, JsonLd, RobotsMeta,
};

/// Normalize a canonical base URL + route path into a clean canonical URL.
#[must_use]
pub fn normalize_canonical_url(base_url: &str, route_path: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    let clean_path = route_path.split(['?', '#']).next().unwrap_or(route_path);
    if clean_path.is_empty() || clean_path == "/" {
        if base.is_empty() {
            "/".to_string()
        } else {
            format!("{base}/")
        }
    } else if clean_path.starts_with('/') {
        format!("{base}{clean_path}")
    } else {
        format!("{base}/{clean_path}")
    }
}

/// Resolve an asset or route URL against an origin/base URL if it is root-relative (`/...`).
#[must_use]
pub fn resolve_absolute_seo_url(base_url: &str, target: &str) -> String {
    let trimmed = target.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_string();
    }
    let origin = extract_origin(base_url);
    if trimmed.starts_with('/') {
        format!("{origin}{trimmed}")
    } else {
        format!("{}/{trimmed}", base_url.trim_end_matches('/'))
    }
}

/// Extract origin (`https://host[:port]`) from a base URL, falling back cleanly if empty.
#[must_use]
pub fn extract_origin(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        if !host.is_empty() {
            return format!("{scheme}://{host}");
        }
    }
    trimmed.to_string()
}

/// Extract non-root base path from `--base-url` (e.g. `https://user.github.io/repo` -> `Some("/repo")`).
#[must_use]
pub fn extract_base_subpath(base_url: &str) -> Option<String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    let (_, rest) = trimmed.split_once("://")?;
    let (_, path) = rest.split_once('/')?;
    let clean = path.trim_matches('/');
    if clean.is_empty() {
        None
    } else {
        Some(format!("/{clean}"))
    }
}

/// Application-wide SEO configuration registered via [`crate::YavApp::seo`].
#[derive(Debug, Clone)]
pub struct SiteSeo {
    /// Canonical production base URL (e.g. `"https://yav.rs"` or `"https://user.github.io/repo"`).
    pub base_url: String,
    /// Public brand / site name for `og:site_name`.
    pub site_name: Option<String>,
    /// Optional title template with `%s` placeholder (e.g. `"%s — Yav.rs"`).
    pub title_template: Option<String>,
    /// Fallback `<meta name="description" ...>` when a page does not define one.
    pub default_description: Option<String>,
    /// Fallback `og:image` / `twitter:image` URL (absolute or root-relative).
    pub default_og_image: Option<String>,
    /// Fallback `og:image:alt` text.
    pub default_og_image_alt: Option<String>,
    /// Default Twitter site handle (e.g. `"@yav_rs"`).
    pub twitter_site: Option<String>,
    /// Default Twitter creator handle.
    pub twitter_creator: Option<String>,
    /// Default OpenGraph locale (e.g. `"en_US"`, `"fr_FR"`).
    pub locale: Option<String>,
    /// Default robots directive applied when a page does not specify its own.
    pub robots: Option<RobotsMeta>,
    /// Google Search Console verification token.
    pub verification_google: Option<String>,
    /// Bing Webmaster verification token.
    pub verification_bing: Option<String>,
    /// Automatically inject `<link rel="canonical">` when missing (default: `true`).
    pub auto_canonical: bool,
    /// Automatically synthesize `og:*` and `twitter:*` tags from page title/description (default: `true`).
    pub auto_open_graph: bool,
    /// Automatically emit default `/_yav/og?...&format=png` social cards when no `og:image` exists.
    pub auto_og_image: bool,
    /// Site-wide JSON-LD blocks emitted on the landing page (`/`).
    pub home_json_ld: Vec<String>,
    /// Route patterns to omit from generated `sitemap.xml` (e.g. `"/admin"`, `"/dashboard"`).
    pub sitemap_excludes: Vec<String>,
}

impl Default for SiteSeo {
    fn default() -> Self {
        Self {
            base_url: "https://example.com".to_string(),
            site_name: None,
            title_template: None,
            default_description: None,
            default_og_image: None,
            default_og_image_alt: None,
            twitter_site: None,
            twitter_creator: None,
            locale: None,
            robots: Some(RobotsMeta::index_follow()),
            verification_google: None,
            verification_bing: None,
            auto_canonical: true,
            auto_open_graph: true,
            auto_og_image: false,
            home_json_ld: Vec::new(),
            sitemap_excludes: Vec::new(),
        }
    }
}

impl SiteSeo {
    /// Create a site-wide SEO policy anchored at `base_url`.
    #[must_use]
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            ..Default::default()
        }
    }

    /// Set site brand name (`og:site_name`).
    #[must_use]
    pub fn site_name(mut self, name: impl Into<String>) -> Self {
        self.site_name = Some(name.into());
        self
    }

    /// Set global title template (e.g. `"%s | Acme"`).
    #[must_use]
    pub fn title_template(mut self, template: impl Into<String>) -> Self {
        self.title_template = Some(template.into());
        self
    }

    /// Set default meta description fallback.
    #[must_use]
    pub fn default_description(mut self, desc: impl Into<String>) -> Self {
        self.default_description = Some(desc.into());
        self
    }

    /// Set default OpenGraph image fallback.
    #[must_use]
    pub fn default_og_image(mut self, url: impl Into<String>) -> Self {
        self.default_og_image = Some(url.into());
        self
    }

    /// Set default OpenGraph image alt text.
    #[must_use]
    pub fn default_og_image_alt(mut self, alt: impl Into<String>) -> Self {
        self.default_og_image_alt = Some(alt.into());
        self
    }

    /// Set Twitter `@site` handle.
    #[must_use]
    pub fn twitter_site(mut self, handle: impl Into<String>) -> Self {
        self.twitter_site = Some(handle.into());
        self
    }

    /// Set Twitter `@creator` handle.
    #[must_use]
    pub fn twitter_creator(mut self, handle: impl Into<String>) -> Self {
        self.twitter_creator = Some(handle.into());
        self
    }

    /// Set OpenGraph locale (`"fr_FR"`, `"en_US"`).
    #[must_use]
    pub fn locale(mut self, locale: impl Into<String>) -> Self {
        self.locale = Some(locale.into());
        self
    }

    /// Set default robots policy.
    #[must_use]
    pub fn robots(mut self, robots: RobotsMeta) -> Self {
        self.robots = Some(robots);
        self
    }

    /// Set Google Search Console verification code.
    #[must_use]
    pub fn verification_google(mut self, token: impl Into<String>) -> Self {
        self.verification_google = Some(token.into());
        self
    }

    /// Set Bing Webmaster verification code.
    #[must_use]
    pub fn verification_bing(mut self, token: impl Into<String>) -> Self {
        self.verification_bing = Some(token.into());
        self
    }

    /// Enable automatic fallback `/_yav/og?format=png&title=...` social cards on pages without an explicit `og:image`.
    #[must_use]
    pub fn auto_og_image(mut self, enabled: bool) -> Self {
        self.auto_og_image = enabled;
        self
    }

    /// Add a Schema.org [`JsonLd`] block emitted on `/`.
    #[must_use]
    pub fn with_home_json_ld(mut self, ld: &JsonLd) -> Self {
        self.home_json_ld.push(ld.to_json_string());
        self
    }

    /// Exclude a route path prefix from generated sitemaps.
    #[must_use]
    pub fn exclude_from_sitemap(mut self, path_prefix: impl Into<String>) -> Self {
        self.sitemap_excludes.push(path_prefix.into());
        self
    }
}

/// Extract text inside `<title>...</title>` if present.
fn extract_title_text(html: &str) -> Option<(usize, usize, String)> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let gt = lower[start..].find('>')? + start + 1;
    let end = lower[gt..].find("</title>")? + gt;
    Some((gt, end, html[gt..end].trim().to_string()))
}

/// Extract the `content="..."` attribute value from the first `<meta name="{name}" ...>` or `<meta property="{name}" ...>`.
fn extract_meta_content(html: &str, key: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let needle_name = format!("name=\"{}\"", key.to_ascii_lowercase());
    let needle_prop = format!("property=\"{}\"", key.to_ascii_lowercase());
    let pos = lower
        .find(&needle_name)
        .or_else(|| lower.find(&needle_prop))?;
    let tag_start = lower[..pos].rfind("<meta")?;
    let tag_end = lower[pos..].find('>')? + pos;
    let tag = &html[tag_start..=tag_end];
    let tag_lower = &lower[tag_start..=tag_end];
    let c_idx = tag_lower.find("content=\"")?;
    let after = &tag[c_idx + 9..];
    let end_q = after.find('"')?;
    Some(after[..end_q].to_string())
}

fn unescape_basic_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Automatically enrich a rendered HTML5 document `<head>` with missing canonical, OpenGraph,
/// Twitter Card, robots, title template, and JSON-LD metadata — without ever duplicating existing tags.
#[must_use]
pub fn enrich_seo_head_tags(
    html: &str,
    route_path: &str,
    base_url: &str,
    site_seo: Option<&SiteSeo>,
) -> String {
    let effective_base = site_seo
        .map(|s| s.base_url.as_str())
        .filter(|b| !b.is_empty() && !base_url.is_empty() && base_url == "https://example.com")
        .unwrap_or(base_url);

    let Some(head_close) = html.to_ascii_lowercase().find("</head>") else {
        return html.to_string();
    };

    let mut working = html.to_string();
    if let Some(seo) = site_seo {
        if let Some(ref tpl) = seo.title_template {
            if let Some((start, end, current_title)) = extract_title_text(&working) {
                let plain = unescape_basic_entities(&current_title);
                let formatted = apply_title_template(&plain, Some(tpl));
                if formatted != plain {
                    let escaped = escape_html(&formatted);
                    working.replace_range(start..end, &escaped);
                }
            }
        }
    }

    let Some(head_end) = working.to_ascii_lowercase().find("</head>") else {
        return working;
    };
    let head_lower = working[..head_end].to_ascii_lowercase();
    let head_slice = &working[..head_end];

    let canonical_href = normalize_canonical_url(effective_base, route_path);
    let page_title = extract_title_text(head_slice)
        .map(|(_, _, t)| unescape_basic_entities(&t))
        .unwrap_or_else(|| "Yav.rs Application".to_string());
    let page_desc = extract_meta_content(head_slice, "description")
        .map(|d| unescape_basic_entities(&d))
        .or_else(|| site_seo.and_then(|s| s.default_description.clone()));

    let mut inject = String::new();

    // 1. Canonical URL
    let want_canonical = site_seo.map(|s| s.auto_canonical).unwrap_or(true);
    if want_canonical && !head_lower.contains("rel=\"canonical\"") && !effective_base.is_empty() {
        if let Some(safe_canon) = escape_url(&canonical_href) {
            inject.push_str(&format!(r#"<link rel="canonical" href="{safe_canon}" />"#));
        }
    }

    // 2. Fallback description
    if !head_lower.contains("name=\"description\"") {
        if let Some(ref desc) = page_desc {
            inject.push_str(&format!(
                r#"<meta name="description" content="{}" />"#,
                escape_attribute(desc)
            ));
        }
    }

    // 3. Fallback robots
    if !head_lower.contains("name=\"robots\"") {
        if let Some(robots) = site_seo.and_then(|s| s.robots.as_ref()) {
            inject.push_str(&format!(
                r#"<meta name="robots" content="{}" />"#,
                escape_attribute(&robots.to_directive_string())
            ));
        }
    }

    // 4. OpenGraph & Twitter Cards
    let want_og = site_seo.map(|s| s.auto_open_graph).unwrap_or(true);
    if want_og {
        if !head_lower.contains("property=\"og:type\"") {
            inject.push_str(r#"<meta property="og:type" content="website" />"#);
        }
        if !head_lower.contains("property=\"og:url\"") && !effective_base.is_empty() {
            if let Some(safe_url) = escape_url(&canonical_href) {
                inject.push_str(&format!(
                    r#"<meta property="og:url" content="{safe_url}" />"#
                ));
            }
        }
        if !head_lower.contains("property=\"og:title\"") && !page_title.is_empty() {
            inject.push_str(&format!(
                r#"<meta property="og:title" content="{}" />"#,
                escape_attribute(&page_title)
            ));
        }
        if !head_lower.contains("property=\"og:description\"") {
            if let Some(ref desc) = page_desc {
                inject.push_str(&format!(
                    r#"<meta property="og:description" content="{}" />"#,
                    escape_attribute(desc)
                ));
            }
        }
        if let Some(seo) = site_seo {
            if !head_lower.contains("property=\"og:site_name\"") {
                if let Some(ref sn) = seo.site_name {
                    inject.push_str(&format!(
                        r#"<meta property="og:site_name" content="{}" />"#,
                        escape_attribute(sn)
                    ));
                }
            }
            if !head_lower.contains("property=\"og:locale\"") {
                if let Some(ref loc) = seo.locale {
                    inject.push_str(&format!(
                        r#"<meta property="og:locale" content="{}" />"#,
                        escape_attribute(loc)
                    ));
                }
            }
            if !head_lower.contains("property=\"og:image\"") {
                let fallback_img = seo.default_og_image.clone().or_else(|| {
                    seo.auto_og_image.then(|| {
                        crate::og::og_image_png_url(
                            &page_title,
                            page_desc.as_deref(),
                            seo.site_name.as_deref(),
                        )
                    })
                });
                if let Some(ref img_url) = fallback_img {
                    let abs_img = resolve_absolute_seo_url(effective_base, img_url);
                    if let Some(safe_img) = escape_url(&abs_img) {
                        inject.push_str(&format!(
                            r#"<meta property="og:image" content="{safe_img}" />"#
                        ));
                    }
                    if !head_lower.contains("property=\"og:image:alt\"") {
                        let alt = seo.default_og_image_alt.as_deref().unwrap_or(&page_title);
                        inject.push_str(&format!(
                            r#"<meta property="og:image:alt" content="{}" />"#,
                            escape_attribute(alt)
                        ));
                    }
                }
            }
        }

        // Twitter Cards
        if !head_lower.contains("name=\"twitter:card\"") {
            inject.push_str(r#"<meta name="twitter:card" content="summary_large_image" />"#);
        }
        if !head_lower.contains("name=\"twitter:title\"") && !page_title.is_empty() {
            inject.push_str(&format!(
                r#"<meta name="twitter:title" content="{}" />"#,
                escape_attribute(&page_title)
            ));
        }
        if !head_lower.contains("name=\"twitter:description\"") {
            if let Some(ref desc) = page_desc {
                inject.push_str(&format!(
                    r#"<meta name="twitter:description" content="{}" />"#,
                    escape_attribute(desc)
                ));
            }
        }
        if let Some(seo) = site_seo {
            if !head_lower.contains("name=\"twitter:site\"") {
                if let Some(ref tw_s) = seo.twitter_site {
                    inject.push_str(&format!(
                        r#"<meta name="twitter:site" content="{}" />"#,
                        escape_attribute(tw_s)
                    ));
                }
            }
            if !head_lower.contains("name=\"twitter:creator\"") {
                if let Some(ref tw_c) = seo.twitter_creator {
                    inject.push_str(&format!(
                        r#"<meta name="twitter:creator" content="{}" />"#,
                        escape_attribute(tw_c)
                    ));
                }
            }
            if !head_lower.contains("name=\"twitter:image\"") {
                if let Some(ref img_url) = seo.default_og_image {
                    let abs_img = resolve_absolute_seo_url(effective_base, img_url);
                    if let Some(safe_img) = escape_url(&abs_img) {
                        inject.push_str(&format!(
                            r#"<meta name="twitter:image" content="{safe_img}" />"#
                        ));
                    }
                }
            }
        }
    }

    // 5. Verification & Home JSON-LD
    if let Some(seo) = site_seo {
        if !head_lower.contains("name=\"google-site-verification\"") {
            if let Some(ref vg) = seo.verification_google {
                inject.push_str(&format!(
                    r#"<meta name="google-site-verification" content="{}" />"#,
                    escape_attribute(vg)
                ));
            }
        }
        if !head_lower.contains("name=\"msvalidate.01\"") {
            if let Some(ref vb) = seo.verification_bing {
                inject.push_str(&format!(
                    r#"<meta name="msvalidate.01" content="{}" />"#,
                    escape_attribute(vb)
                ));
            }
        }
        if route_path == "/" || route_path.is_empty() {
            for ld in &seo.home_json_ld {
                if !working.contains(ld.as_str()) {
                    let safe = ld
                        .replace('<', "\\u003c")
                        .replace('>', "\\u003e")
                        .replace('&', "\\u0026");
                    inject.push_str(&format!(
                        r#"<script type="application/ld+json">{safe}</script>"#
                    ));
                }
            }
        }
    }

    let _ = head_close;
    if inject.is_empty() {
        return working;
    }

    inject.push('\n');
    working.insert_str(head_end, &inject);
    working
}

/// Prefix root-relative URLs (`href="/..."`, `src="/..."`, `content="/..."`) with a base subpath
/// such as `"/my-repo"` for subdirectory static hosting (e.g. GitHub Pages project sites).
#[must_use]
pub fn rewrite_subpath_urls(html: &str, subpath: &str) -> String {
    let prefix = format!("/{}", subpath.trim_matches('/'));
    if prefix == "/" {
        return html.to_string();
    }
    let already_prefixed = format!("{prefix}/");
    let mut out = String::with_capacity(html.len() + 64);
    let lower = html.to_ascii_lowercase();
    let mut pos = 0usize;
    // Skip `<script>...</script>` and `<style>...</style>` rawtext bodies so inline JS/CSS strings aren't rewritten.
    while pos < html.len() {
        let next_script = lower[pos..].find("<script").map(|i| pos + i);
        let next_style = lower[pos..].find("<style").map(|i| pos + i);
        let next_raw = match (next_script, next_style) {
            (Some(a), Some(b)) => Some((a.min(b), if a < b { "</script>" } else { "</style>" })),
            (Some(a), None) => Some((a, "</script>")),
            (None, Some(b)) => Some((b, "</style>")),
            (None, None) => None,
        };
        let (chunk_end, resume_after_raw) = if let Some((raw_start, close_tag)) = next_raw {
            let after_raw = lower[raw_start..]
                .find(close_tag)
                .map(|i| raw_start + i + close_tag.len())
                .unwrap_or(html.len());
            (raw_start, Some(after_raw))
        } else {
            (html.len(), None)
        };
        let mut segment = html[pos..chunk_end].to_string();
        for attr in [
            "href=\"/",
            "src=\"/",
            "action=\"/",
            "poster=\"/",
            "href='/",
            "src='/",
            "action='/",
            "poster='/",
        ] {
            let mut rebuilt = String::with_capacity(segment.len() + 32);
            let mut cursor = 0usize;
            while let Some(rel) = segment[cursor..].find(attr) {
                let abs = cursor + rel;
                rebuilt.push_str(&segment[cursor..abs]);
                let after_slash = abs + attr.len();
                let rest = &segment[after_slash..];
                if rest.starts_with('/')
                    || segment[abs + attr.len() - 1..].starts_with(&already_prefixed)
                {
                    rebuilt.push_str(attr);
                } else {
                    rebuilt.push_str(&attr[..attr.len() - 1]);
                    rebuilt.push_str(&prefix);
                    rebuilt.push('/');
                }
                cursor = after_slash;
            }
            rebuilt.push_str(&segment[cursor..]);
            segment = rebuilt;
        }
        out.push_str(&segment);
        if let Some(after_raw) = resume_after_raw {
            out.push_str(&html[chunk_end..after_raw]);
            pos = after_raw;
        } else {
            break;
        }
    }
    out
}

/// A single URL entry in an XML sitemap.
#[derive(Debug, Clone, PartialEq)]
pub struct SitemapEntry {
    /// Full URL location (e.g., `"https://example.com/about"`).
    pub loc: String,
    /// Last modification date (YYYY-MM-DD or ISO 8601).
    pub lastmod: Option<String>,
    /// Expected change frequency (`"always"`, `"hourly"`, `"daily"`, `"weekly"`, `"monthly"`, `"yearly"`, `"never"`).
    pub changefreq: Option<String>,
    /// Priority relative to other URLs on your site (0.0 to 1.0).
    pub priority: Option<f32>,
    /// Alternate language links (`(hreflang, href)` for `<xhtml:link>`).
    pub alternates: Vec<(String, String)>,
    /// Associated image URLs for Google Image Sitemap `<image:image>`.
    pub images: Vec<String>,
}

impl SitemapEntry {
    /// Create a new sitemap entry for the given location.
    pub fn new(loc: impl Into<String>) -> Self {
        Self {
            loc: loc.into(),
            lastmod: None,
            changefreq: None,
            priority: None,
            alternates: Vec::new(),
            images: Vec::new(),
        }
    }

    /// Set last modified date.
    pub fn lastmod(mut self, lastmod: impl Into<String>) -> Self {
        self.lastmod = Some(lastmod.into());
        self
    }

    /// Set change frequency.
    pub fn changefreq(mut self, freq: impl Into<String>) -> Self {
        self.changefreq = Some(freq.into());
        self
    }

    /// Set priority between 0.0 and 1.0.
    pub fn priority(mut self, priority: f32) -> Self {
        if priority.is_finite() {
            self.priority = Some(priority.clamp(0.0, 1.0));
        }
        self
    }

    /// Add an alternate language URL (`<xhtml:link rel="alternate" hreflang="..." href="..." />`).
    pub fn alternate(mut self, lang: impl Into<String>, href: impl Into<String>) -> Self {
        self.alternates.push((lang.into(), href.into()));
        self
    }

    /// Attach an image URL (`<image:image><image:loc>...</image:loc></image:image>`).
    pub fn image(mut self, url: impl Into<String>) -> Self {
        self.images.push(url.into());
        self
    }
}

/// An XML Sitemap collection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sitemap {
    entries: Vec<SitemapEntry>,
}

impl Sitemap {
    /// Create an empty sitemap.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an entry to the sitemap.
    #[allow(clippy::should_implement_trait)]
    pub fn add(mut self, entry: SitemapEntry) -> Self {
        self.entries.push(entry);
        self
    }

    /// Add an entry to the sitemap (alias for `add`).
    pub fn add_entry(self, entry: SitemapEntry) -> Self {
        self.add(entry)
    }

    /// Add multiple entries.
    pub fn extend(mut self, entries: impl IntoIterator<Item = SitemapEntry>) -> Self {
        self.entries.extend(entries);
        self
    }

    /// Render the XML document conforming to the sitemaps.org standard.
    pub fn to_xml(&self) -> String {
        let has_xhtml = self.entries.iter().any(|e| !e.alternates.is_empty());
        let has_images = self.entries.iter().any(|e| !e.images.is_empty());

        let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        xml.push_str("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\"");
        if has_xhtml {
            xml.push_str(" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\"");
        }
        if has_images {
            xml.push_str(" xmlns:image=\"http://www.google.com/schemas/sitemap-image/1.1\"");
        }
        xml.push_str(">\n");

        let mut seen = BTreeSet::new();
        for entry in &self.entries {
            if !seen.insert(entry.loc.clone()) {
                continue;
            }
            xml.push_str("  <url>\n");
            xml.push_str(&format!("    <loc>{}</loc>\n", xml_escape(&entry.loc)));
            if let Some(ref lm) = entry.lastmod {
                xml.push_str(&format!("    <lastmod>{}</lastmod>\n", xml_escape(lm)));
            }
            if let Some(ref cf) = entry.changefreq {
                xml.push_str(&format!(
                    "    <changefreq>{}</changefreq>\n",
                    xml_escape(cf)
                ));
            }
            if let Some(p) = entry.priority {
                xml.push_str(&format!("    <priority>{:.1}</priority>\n", p));
            }
            for (lang, href) in &entry.alternates {
                xml.push_str(&format!(
                    "    <xhtml:link rel=\"alternate\" hreflang=\"{}\" href=\"{}\" />\n",
                    xml_escape(lang),
                    xml_escape(href)
                ));
            }
            for img in &entry.images {
                xml.push_str(&format!(
                    "    <image:image><image:loc>{}</image:loc></image:image>\n",
                    xml_escape(img)
                ));
            }
            xml.push_str("  </url>\n");
        }

        xml.push_str("</urlset>\n");
        xml
    }

    /// Convert into an Axum [`Response`] with `Content-Type: application/xml`.
    pub fn into_response(&self) -> Response {
        let body = self.to_xml();
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
            body,
        )
            .into_response()
    }
}

impl IntoResponse for Sitemap {
    fn into_response(self) -> Response {
        Sitemap::into_response(&self)
    }
}

/// Entry inside a `<sitemapindex>` for multi-sitemap scaling (>50,000 URLs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SitemapIndexEntry {
    pub loc: String,
    pub lastmod: Option<String>,
}

/// Collection of sitemap references rendered as `<sitemapindex>`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SitemapIndex {
    sitemaps: Vec<SitemapIndexEntry>,
}

impl SitemapIndex {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn add(mut self, loc: impl Into<String>, lastmod: Option<String>) -> Self {
        self.sitemaps.push(SitemapIndexEntry {
            loc: loc.into(),
            lastmod,
        });
        self
    }

    #[must_use]
    pub fn to_xml(&self) -> String {
        let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        xml.push_str("<sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
        for sm in &self.sitemaps {
            xml.push_str("  <sitemap>\n");
            xml.push_str(&format!("    <loc>{}</loc>\n", xml_escape(&sm.loc)));
            if let Some(ref lm) = sm.lastmod {
                xml.push_str(&format!("    <lastmod>{}</lastmod>\n", xml_escape(lm)));
            }
            xml.push_str("  </sitemap>\n");
        }
        xml.push_str("</sitemapindex>\n");
        xml
    }

    pub fn into_response(&self) -> Response {
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
            self.to_xml(),
        )
            .into_response()
    }
}

impl IntoResponse for SitemapIndex {
    fn into_response(self) -> Response {
        SitemapIndex::into_response(&self)
    }
}

/// Builder for `robots.txt` configuration.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RobotsTxt {
    user_agents: Vec<RobotsRule>,
    sitemaps: Vec<String>,
    host: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct RobotsRule {
    user_agent: String,
    allow: Vec<String>,
    disallow: Vec<String>,
    crawl_delay: Option<u32>,
}

impl RobotsTxt {
    /// Create a new robots.txt configuration with standard `User-agent: *` allowing all.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add directives for a specific User-Agent.
    pub fn user_agent(
        mut self,
        user_agent: impl Into<String>,
        allow: impl IntoIterator<Item = impl Into<String>>,
        disallow: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.user_agents.push(RobotsRule {
            user_agent: user_agent.into(),
            allow: allow.into_iter().map(Into::into).collect(),
            disallow: disallow.into_iter().map(Into::into).collect(),
            crawl_delay: None,
        });
        self
    }

    /// Allow all user-agents on all paths.
    pub fn allow_all(mut self) -> Self {
        self.user_agents.push(RobotsRule {
            user_agent: "*".into(),
            allow: vec!["/".into()],
            disallow: vec![],
            crawl_delay: None,
        });
        self
    }

    /// Disallow all robots everywhere (e.g. for staging/preview environments).
    pub fn disallow_all(mut self) -> Self {
        self.user_agents.push(RobotsRule {
            user_agent: "*".into(),
            allow: vec![],
            disallow: vec!["/".into()],
            crawl_delay: None,
        });
        self
    }

    /// Attach a `Crawl-delay: N` directive to the most recently added user-agent rule.
    pub fn crawl_delay(mut self, seconds: u32) -> Self {
        if let Some(last) = self.user_agents.last_mut() {
            last.crawl_delay = Some(seconds);
        } else {
            self.user_agents.push(RobotsRule {
                user_agent: "*".into(),
                allow: vec!["/".into()],
                disallow: vec![],
                crawl_delay: Some(seconds),
            });
        }
        self
    }

    /// Set canonical `Host:` directive.
    pub fn host(mut self, host: impl Into<String>) -> Self {
        self.host = Some(host.into());
        self
    }

    /// Add a Sitemap index/URL declaration.
    pub fn sitemap(mut self, url: impl Into<String>) -> Self {
        self.sitemaps.push(url.into());
        self
    }

    /// Render standard robots.txt text format.
    pub fn to_txt(&self) -> String {
        let sanitize =
            |s: &str| -> String { s.chars().filter(|&c| c != '\r' && c != '\n').collect() };
        let mut out = String::new();

        if self.user_agents.is_empty() {
            out.push_str("User-agent: *\nAllow: /\n\n");
        } else {
            for rule in &self.user_agents {
                out.push_str(&format!("User-agent: {}\n", sanitize(&rule.user_agent)));
                for allow in &rule.allow {
                    out.push_str(&format!("Allow: {}\n", sanitize(allow)));
                }
                for disallow in &rule.disallow {
                    out.push_str(&format!("Disallow: {}\n", sanitize(disallow)));
                }
                if let Some(delay) = rule.crawl_delay {
                    out.push_str(&format!("Crawl-delay: {delay}\n"));
                }
                out.push('\n');
            }
        }

        if let Some(ref host) = self.host {
            out.push_str(&format!("Host: {}\n", sanitize(host)));
        }

        for sitemap in &self.sitemaps {
            out.push_str(&format!("Sitemap: {}\n", sanitize(sitemap)));
        }

        out
    }

    /// Convert into an Axum [`Response`] with `Content-Type: text/plain`.
    pub fn into_response(&self) -> Response {
        let body = self.to_txt();
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            body,
        )
            .into_response()
    }
}

impl IntoResponse for RobotsTxt {
    fn into_response(self) -> Response {
        RobotsTxt::into_response(&self)
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sitemap_xml() {
        let sitemap = Sitemap::new()
            .add(
                SitemapEntry::new("https://example.com/")
                    .priority(1.0)
                    .changefreq("daily")
                    .alternate("fr", "https://example.com/fr/")
                    .image("https://example.com/og.png"),
            )
            .add(SitemapEntry::new("https://example.com/about").priority(0.8));

        let xml = sitemap.to_xml();
        assert!(xml.contains("xmlns:xhtml=\"http://www.w3.org/1999/xhtml\""));
        assert!(xml.contains("xmlns:image=\"http://www.google.com/schemas/sitemap-image/1.1\""));
        assert!(xml.contains("<loc>https://example.com/</loc>"));
        assert!(xml.contains("<priority>1.0</priority>"));
        assert!(xml.contains("<changefreq>daily</changefreq>"));
        assert!(xml.contains(
            "<xhtml:link rel=\"alternate\" hreflang=\"fr\" href=\"https://example.com/fr/\" />"
        ));
        assert!(xml.contains(
            "<image:image><image:loc>https://example.com/og.png</image:loc></image:image>"
        ));
        assert!(xml.contains("<loc>https://example.com/about</loc>"));
    }

    #[test]
    fn test_sitemap_index_and_robots() {
        let idx = SitemapIndex::new().add(
            "https://example.com/sitemap-posts.xml",
            Some("2026-12-01".into()),
        );
        let idx_xml = idx.to_xml();
        assert!(idx_xml.contains("<sitemapindex"));
        assert!(idx_xml.contains("<loc>https://example.com/sitemap-posts.xml</loc>"));

        let robots = RobotsTxt::new()
            .user_agent("*", vec!["/public"], vec!["/admin", "/private"])
            .crawl_delay(5)
            .host("https://example.com")
            .sitemap("https://example.com/sitemap.xml");

        let txt = robots.to_txt();
        assert!(txt.contains("User-agent: *"));
        assert!(txt.contains("Allow: /public"));
        assert!(txt.contains("Disallow: /admin"));
        assert!(txt.contains("Crawl-delay: 5"));
        assert!(txt.contains("Host: https://example.com"));
        assert!(txt.contains("Sitemap: https://example.com/sitemap.xml"));
    }

    #[test]
    fn test_enrich_seo_head_tags_and_subpath_rewrite() {
        let seo = SiteSeo::new("https://acme.rs/docs")
            .site_name("Acme Docs")
            .title_template("%s | Acme")
            .default_description("Rust full-stack guides")
            .default_og_image("/public/og-default.png")
            .twitter_site("@acme_rs");

        let raw = "<!DOCTYPE html><html><head><title>Getting Started</title><link rel=\"stylesheet\" href=\"/public/styles.css\" /></head><body><a href=\"/about\">About</a></body></html>";
        let enriched = enrich_seo_head_tags(raw, "/guide", "https://acme.rs/docs", Some(&seo));
        assert!(enriched.contains("<title>Getting Started | Acme</title>"));
        assert!(enriched.contains(r#"<link rel="canonical" href="https://acme.rs/docs/guide" />"#));
        assert!(
            enriched.contains(r#"<meta name="description" content="Rust full-stack guides" />"#)
        );
        assert!(enriched.contains(r#"<meta property="og:site_name" content="Acme Docs" />"#));
        assert!(enriched.contains(
            r#"<meta property="og:image" content="https://acme.rs/public/og-default.png" />"#
        ));
        assert!(enriched.contains(r#"<meta name="twitter:site" content="@acme_rs" />"#));

        let rewritten = rewrite_subpath_urls(&enriched, "/docs");
        assert!(rewritten.contains(r#"href="/docs/public/styles.css""#));
        assert!(rewritten.contains(r#"href="/docs/about""#));
    }
}
